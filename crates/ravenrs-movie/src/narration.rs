//! A film's narration recorded ahead of time: nobody who watches needs a voice model, or
//! a good system voice. Each text is kept once, compressed to a quarter of its size.

use std::collections::HashMap;
use std::ops::Deref;
use std::sync::Arc;

use ravenrs_widgets::SoundClip;

use crate::movie::Movie;

/// The mark of a voice package, and then the version of its format.
const MAGIC: &[u8; 4] = b"RVN1";
const HEADER: usize = 12;
const ENTRY: usize = 16;
/// The rate it is kept at: enough for a voice.
const RATE: u32 = 16_000;
/// How loud every recording ends up, so that a film does not change volume.
const LEVEL: f32 = 0.12;
const LOUDEST: f32 = 0.95;

const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88,
    97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658,
    724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660,
    4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818,
    18500, 20350, 22385, 24623, 27086, 29794, 32767,
];
const STEP_CHANGE: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

/// Where the ADPCM decoder stands. The encoder follows the same path.
#[derive(Default)]
struct Adpcm {
    sample: i32,
    step: i32,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Adpcm {
    fn take(&mut self, code: u8) -> i32 {
        let step = STEPS[self.step as usize];
        let mut change = step >> 3;
        if code & 4 != 0 {
            change += step;
        }
        if code & 2 != 0 {
            change += step >> 1;
        }
        if code & 1 != 0 {
            change += step >> 2;
        }
        self.sample += if code & 8 != 0 { -change } else { change };
        self.sample = self.sample.clamp(-32768, 32767);
        self.step = (self.step + STEP_CHANGE[code as usize]).clamp(0, 88);
        self.sample
    }

    fn code_for(&self, sample: i32) -> u8 {
        let mut step = STEPS[self.step as usize];
        let difference = sample - self.sample;
        let mut code = if difference < 0 { 8 } else { 0 };
        let mut left = difference.abs();
        for bit in [4, 2, 1] {
            if left >= step {
                code |= bit;
                left -= step;
            }
            step >>= 1;
        }
        code
    }
}

fn encode(samples: &[f32]) -> Vec<u8> {
    let mut state = Adpcm::default();
    let mut out = vec![0_u8; samples.len().div_ceil(2)];
    for (index, sample) in samples.iter().enumerate() {
        let wanted = (sample.clamp(-1.0, 1.0) * 32767.0) as i32;
        let code = state.code_for(wanted);
        state.take(code);
        out[index / 2] |= if index % 2 == 0 { code } else { code << 4 };
    }
    out
}

fn decode(bytes: &[u8], samples: usize) -> Vec<f32> {
    let mut state = Adpcm::default();
    (0..samples)
        .map(|index| {
            let byte = bytes.get(index / 2).copied().unwrap_or(0);
            let code = if index % 2 == 0 { byte & 15 } else { byte >> 4 };
            state.take(code) as f32 / 32768.0
        })
        .collect()
}

/// `samples` at the rate kept, filtered first so that nothing above it folds back.
fn resampled(samples: &[f32], rate: u32) -> Vec<f32> {
    const REACH: isize = 12;
    if rate == RATE || samples.is_empty() {
        return samples.to_vec();
    }
    let ratio = f64::from(rate) / f64::from(RATE);
    let cutoff = (f64::from(RATE) / f64::from(rate)).min(1.0) * 0.95;
    let length = (samples.len() as f64 / ratio) as usize;
    (0..length)
        .map(|index| {
            let center = index as f64 * ratio;
            let nearest = center.round() as isize;
            let mut sum = 0.0;
            let mut weights = 0.0;
            for offset in -REACH..=REACH {
                let place = nearest + offset;
                let Some(sample) = usize::try_from(place).ok().and_then(|place| samples.get(place)) else {
                    continue;
                };
                let distance = place as f64 - center;
                let angle = std::f64::consts::PI * distance * cutoff;
                let sinc = if angle.abs() < 1e-9 { 1.0 } else { angle.sin() / angle };
                let window = 0.5 + 0.5 * (std::f64::consts::PI * distance / (REACH as f64 + 1.0)).cos();
                sum += f64::from(*sample) * sinc * window;
                weights += sinc * window;
            }
            if weights.abs() < 1e-9 { 0.0 } else { (sum / weights) as f32 }
        })
        .collect()
}

/// `samples` at the level kept, without clipping.
fn leveled(samples: &[f32]) -> Vec<f32> {
    let energy: f32 = samples.iter().map(|sample| sample * sample).sum();
    let level = (energy / samples.len().max(1) as f32).sqrt();
    let peak = samples.iter().fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    if level <= f32::EPSILON || peak <= f32::EPSILON {
        return samples.to_vec();
    }
    let gain = (LEVEL / level).min(LOUDEST / peak);
    samples.iter().map(|sample| sample * gain).collect()
}

/// The same number on every run and every machine, for finding a text.
fn key_of(text: &str) -> u64 {
    text.bytes()
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

/// Why the bytes of a voice package could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum NarrationError {
    /// The bytes are not a voice package.
    NotNarration,
    /// It is in a version of the format this one does not read: the version it says.
    UnknownVersion(String),
    /// Its recordings are at a rate this version does not play, in samples a second.
    UnknownRate(u32),
    /// The package was cut short, or says something that cannot be.
    Damaged(String),
}

impl std::fmt::Display for NarrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotNarration => f.write_str("these bytes are not a voice package"),
            Self::UnknownVersion(version) => {
                write!(f, "the voice package is of version {version}, which this version does not read")
            }
            Self::UnknownRate(rate) => {
                write!(f, "the voice package is at {rate} samples a second, which this version does not play")
            }
            Self::Damaged(why) => write!(f, "the voice package is damaged: {why}"),
        }
    }
}

impl std::error::Error for NarrationError {}

/// The bytes of a package: part of the program, or shared by the narrations cloned from one
/// and freed with the last of them.
#[derive(Clone, Debug)]
enum PackageBytes {
    Embedded(&'static [u8]),
    Shared(Arc<[u8]>),
}

impl Deref for PackageBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Embedded(bytes) => bytes,
            Self::Shared(bytes) => bytes,
        }
    }
}

/// Where each recording is, by the key of its text: how many samples, and its first byte.
type Entries = HashMap<u64, (usize, usize)>;

/// Recordings of what films say, each found by its text. It shares the bytes, so
/// cloning it is cheap. Give it to [`MoviePlayer::narration`](crate::MoviePlayer::narration).
///
/// A package the program carries goes to [`Narration::new`]; one read or made while it runs
/// goes to [`Narration::from_bytes`], which says what is wrong with it and frees it when no
/// one uses it any more.
///
/// ```
/// use ravenrs_movie::Narration;
///
/// let package = Narration::pack(&[("Hi. There".to_owned(), vec![0.1; 1_600])], 16_000);
/// let narration = Narration::from_bytes(package)?;
/// assert_eq!(narration.seconds("Hi. There"), Some(0.1));
/// // Another take of one text: the others stay as they are.
/// let narration = narration.updated(&[("Bye. Now".to_owned(), vec![0.1; 3_200])], 16_000);
/// assert_eq!(narration.len(), 2);
/// # Ok::<(), ravenrs_movie::NarrationError>(())
/// ```
#[derive(Clone, Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Narration {
    bytes: PackageBytes,
    entries: Arc<Entries>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Narration {
    /// Reads what [`Narration::pack`] wrote, for a package the program carries. Bytes it does
    /// not understand hold no recordings, and the films use the system's voice;
    /// [`Narration::from_bytes`] says why instead.
    pub fn new(bytes: &'static [u8]) -> Self {
        Self {
            bytes: PackageBytes::Embedded(bytes),
            entries: Arc::new(entries_of(bytes).unwrap_or_default()),
        }
    }

    /// Reads what [`Narration::pack`] wrote from bytes it keeps: a `Vec<u8>`, or an
    /// `Arc<[u8]>` to share them. They are freed with the last clone. A package that was cut
    /// short, or that this version does not read, is an error.
    pub fn from_bytes(bytes: impl Into<Arc<[u8]>>) -> Result<Self, NarrationError> {
        let bytes: Arc<[u8]> = bytes.into();
        let entries = entries_of(&bytes)?;
        let recordings = HEADER + entries.len() * ENTRY;
        if entries
            .values()
            .any(|(samples, start)| *start < recordings || body_of(&bytes, *samples, *start).is_none())
        {
            return Err(NarrationError::Damaged("a recording was cut".to_owned()));
        }
        Ok(Self { bytes: PackageBytes::Shared(bytes), entries: Arc::new(entries) })
    }

    /// The package, as [`Narration::pack`] wrote it, for a file.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The same narration with `recordings` added, at `rate` a second, or in place of the ones
    /// of the same texts. The others stay exactly as they were, as in [`Narration::pack_onto`].
    #[must_use]
    pub fn updated(&self, recordings: &[(String, Vec<f32>)], rate: u32) -> Self {
        let bytes: Arc<[u8]> = Self::pack_onto(&self.bytes, recordings, rate).into();
        let entries = entries_of(&bytes).unwrap_or_default();
        Self { bytes: PackageBytes::Shared(bytes), entries: Arc::new(entries) }
    }

    /// What `movie` says that has no recording here, in the order it says it and each once:
    /// the texts to record and give to [`Narration::updated`].
    pub fn missing(&self, movie: &Movie) -> Vec<String> {
        let mut missing: Vec<String> = Vec::new();
        for line in movie.spoken_lines() {
            let text = line.said();
            if self.recording(&text).is_none() && !missing.contains(&text) {
                missing.push(text);
            }
        }
        missing
    }

    /// The compressed recording of `text` and how many samples it has.
    fn recording(&self, text: &str) -> Option<(&[u8], usize)> {
        let (samples, start) = *self.entries.get(&key_of(text))?;
        Some((body_of(&self.bytes, samples, start)?, samples))
    }

    /// The recording of `text`, if there is one.
    pub fn clip(&self, text: &str) -> Option<SoundClip> {
        let (body, samples) = self.recording(text)?;
        Some(SoundClip::new(decode(body, samples), RATE))
    }

    /// How long the recording of `text` lasts, in seconds, without decoding it.
    pub fn seconds(&self, text: &str) -> Option<f64> {
        let (samples, _) = *self.entries.get(&key_of(text))?;
        Some(samples as f64 / f64::from(RATE))
    }

    /// How many recordings it has.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether it has none.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Packs recordings: each text with its samples, at `rate` a second.
    pub fn pack(recordings: &[(String, Vec<f32>)], rate: u32) -> Vec<u8> {
        Self::pack_onto(b"", recordings, rate)
    }

    /// What [`Narration::pack`] wrote in `bytes`, with `recordings` added. What is in
    /// `bytes` stays exactly as it was, so that adding a few texts after a film changed
    /// keeps the takes chosen before; a text in both is the new recording. Bytes it does
    /// not understand count as no recordings.
    pub fn pack_onto(bytes: &[u8], recordings: &[(String, Vec<f32>)], rate: u32) -> Vec<u8> {
        let mut entries: Vec<(u64, usize, Vec<u8>)> = recordings
            .iter()
            .map(|(text, samples)| {
                let samples = leveled(&resampled(samples, rate));
                (key_of(text), samples.len(), encode(&samples))
            })
            .collect();
        for (key, (samples, start)) in entries_of(bytes).unwrap_or_default() {
            let new = entries.iter().any(|entry| entry.0 == key);
            if let Some(body) = body_of(bytes, samples, start).filter(|_| !new) {
                entries.push((key, samples, body.to_vec()));
            }
        }
        // In a fixed order, so that a text that did not change stays the same in the file.
        entries.sort_by_key(|entry| entry.0);
        entries.dedup_by_key(|entry| entry.0);
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&RATE.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        let mut start = HEADER + entries.len() * ENTRY;
        for (key, samples, body) in &entries {
            out.extend_from_slice(&key.to_le_bytes());
            out.extend_from_slice(&(*samples as u32).to_le_bytes());
            out.extend_from_slice(&(start as u32).to_le_bytes());
            start += body.len();
        }
        for (_, _, body) in &entries {
            out.extend_from_slice(body);
        }
        out
    }
}

/// The bytes of a recording of `samples` samples from `start`, if they are all there.
fn body_of(bytes: &[u8], samples: usize, start: usize) -> Option<&[u8]> {
    bytes.get(start..start.checked_add(samples.div_ceil(2))?)
}

fn number_at(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..)?.first_chunk().map(|number| u32::from_le_bytes(*number))
}

fn entries_of(bytes: &[u8]) -> Result<Entries, NarrationError> {
    let cut = || NarrationError::Damaged("it was cut short".to_owned());
    if !bytes.starts_with(&MAGIC[..3]) {
        return Err(NarrationError::NotNarration);
    }
    let version = *bytes.get(3).ok_or_else(cut)?;
    if version != MAGIC[3] {
        return Err(NarrationError::UnknownVersion(char::from(version).to_string()));
    }
    let rate = number_at(bytes, 4).ok_or_else(cut)?;
    if rate != RATE {
        return Err(NarrationError::UnknownRate(rate));
    }
    let count = number_at(bytes, 8).ok_or_else(cut)? as usize;
    // Before making room for them: a wrong count asks for gigabytes.
    let table = count
        .checked_mul(ENTRY)
        .and_then(|length| length.checked_add(HEADER))
        .and_then(|end| bytes.get(HEADER..end))
        .ok_or_else(cut)?;
    let mut entries = HashMap::with_capacity(count);
    for entry in table.as_chunks::<ENTRY>().0 {
        let key = entry.first_chunk().map(|key| u64::from_le_bytes(*key)).ok_or_else(cut)?;
        let samples = number_at(entry, 8).ok_or_else(cut)? as usize;
        let start = number_at(entry, 12).ok_or_else(cut)? as usize;
        entries.insert(key, (samples, start));
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A voice-like tone: a low note with a higher one on it.
    fn tone(rate: u32, seconds: f32) -> Vec<f32> {
        (0..(rate as f32 * seconds) as usize)
            .map(|index| {
                let time = index as f32 / rate as f32;
                let turn = std::f32::consts::TAU * time;
                0.3 * (turn * 180.0).sin() + 0.1 * (turn * 1200.0).sin()
            })
            .collect()
    }

    #[test]
    fn a_recording_comes_back_close_to_what_went_in() {
        let bytes = Narration::pack(&[("Oi".to_owned(), tone(24_000, 1.0))], 24_000);
        let narration = Narration::from_bytes(bytes).expect("a package");
        let clip = narration.clip("Oi").expect("the recording");
        assert_eq!(narration.seconds("Oi"), Some(1.0));
        assert_eq!(narration.seconds("Tchau"), None);
        assert_eq!(clip.rate(), RATE);
        assert_eq!(clip.samples().len(), RATE as usize);
        let wanted = leveled(&tone(RATE, 1.0));
        let noise: f32 = clip.samples().iter().zip(&wanted).skip(800).map(|(a, b)| (a - b).powi(2)).sum();
        let signal: f32 = wanted.iter().skip(800).map(|a| a * a).sum();
        assert!(noise / signal < 0.02, "{}", noise / signal);
    }

    #[test]
    fn adding_keeps_what_was_there_byte_for_byte() {
        let before = Narration::pack(
            &[("Oi".to_owned(), tone(RATE, 0.5)), ("Tchau".to_owned(), tone(RATE, 0.2))],
            RATE,
        );
        let after = Narration::pack_onto(&before, &[("Novo".to_owned(), tone(RATE, 0.3))], RATE);
        let (old, new) = (
            Narration::from_bytes(before.clone()).expect("the first package"),
            Narration::from_bytes(after).expect("the second package"),
        );
        assert_eq!(new.len(), 3);
        for text in ["Oi", "Tchau"] {
            assert_eq!(
                new.clip(text).map(|clip| clip.samples().to_vec()),
                old.clip(text).map(|clip| clip.samples().to_vec())
            );
        }
        assert_eq!(new.seconds("Novo"), Some(0.3));
        let again = Narration::pack_onto(&before, &[("Oi".to_owned(), tone(RATE, 1.0))], RATE);
        let again = Narration::from_bytes(again).expect("a package");
        assert_eq!((again.len(), again.seconds("Oi")), (2, Some(1.0)), "a new take replaces the old one");
        assert_eq!(Narration::pack_onto(b"junk", &[], RATE), Narration::pack(&[], RATE));
    }

    #[test]
    fn it_takes_a_quarter_of_the_space_of_plain_samples() {
        let bytes = Narration::pack(&[("Oi".to_owned(), tone(RATE, 1.0))], RATE);
        assert!(bytes.len() <= (RATE as usize) / 2 + HEADER + ENTRY + 1);
    }

    #[test]
    fn a_text_with_no_recording_has_none() {
        let bytes = Narration::pack(&[("Oi".to_owned(), tone(RATE, 0.1))], RATE);
        let narration = Narration::from_bytes(bytes).expect("a package");
        assert_eq!(narration.len(), 1);
        assert!(narration.clip("Tchau").is_none());
    }

    #[test]
    fn bytes_it_does_not_understand_hold_nothing() {
        assert!(Narration::new(b"not a narration").is_empty());
        assert!(Narration::new(b"").is_empty());
    }

    #[test]
    fn the_same_recordings_make_the_same_file() {
        let list = |first: &str, second: &str| {
            Narration::pack(
                &[(first.to_owned(), tone(RATE, 0.1)), (second.to_owned(), tone(RATE, 0.1))],
                RATE,
            )
        };
        assert_eq!(list("a", "b"), list("b", "a"));
    }

    /// The bytes a package keeps for `text`.
    fn kept<'a>(narration: &'a Narration, text: &str) -> &'a [u8] {
        narration.recording(text).expect("the recording").0
    }

    #[test]
    fn a_hundred_packages_loaded_and_dropped_leave_nothing_behind() {
        let bytes = Narration::pack(&[("Oi".to_owned(), tone(RATE, 0.1))], RATE);
        let mut loaded = Vec::new();
        for _ in 0..100 {
            let shared: Arc<[u8]> = bytes.clone().into();
            loaded.push(Arc::downgrade(&shared));
            let narration = Narration::from_bytes(shared).expect("a package");
            let copy = narration.clone();
            drop(narration);
            assert!(copy.clip("Oi").is_some(), "a clone keeps the bytes");
        }
        assert!(loaded.iter().all(|bytes| bytes.upgrade().is_none()), "the last clone frees them");
    }

    #[test]
    fn a_package_cut_anywhere_is_an_error() {
        let bytes = Narration::pack(
            &[("Oi".to_owned(), tone(RATE, 0.01)), ("Tchau".to_owned(), tone(RATE, 0.01))],
            RATE,
        );
        for length in 0..bytes.len() {
            assert!(Narration::from_bytes(&bytes[..length]).is_err(), "cut to {length} of {}", bytes.len());
        }
        assert!(Narration::from_bytes(bytes).is_ok());
        let nothing = Narration::pack(&[], RATE);
        assert!(Narration::from_bytes(nothing).is_ok_and(|narration| narration.is_empty()));
    }

    #[test]
    fn an_error_says_what_is_wrong_with_the_package() {
        assert_eq!(Narration::from_bytes(*b"not a narration").err(), Some(NarrationError::NotNarration));
        let mut newer = Narration::pack(&[("Oi".to_owned(), tone(RATE, 0.01))], RATE);
        newer[3] = b'2';
        assert_eq!(
            Narration::from_bytes(newer.clone()).err(),
            Some(NarrationError::UnknownVersion("2".to_owned()))
        );
        newer[3] = MAGIC[3];
        newer[4..8].copy_from_slice(&48_000_u32.to_le_bytes());
        assert_eq!(Narration::from_bytes(newer.clone()).err(), Some(NarrationError::UnknownRate(48_000)));
        newer[4..8].copy_from_slice(&RATE.to_le_bytes());
        newer[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(
            matches!(Narration::from_bytes(newer), Err(NarrationError::Damaged(_))),
            "too many recordings"
        );
    }

    #[test]
    fn updating_one_text_keeps_the_others_byte_for_byte() {
        let before = Narration::from_bytes(Narration::pack(
            &[("Oi".to_owned(), tone(RATE, 0.5)), ("Tchau".to_owned(), tone(RATE, 0.2))],
            RATE,
        ))
        .expect("a package");
        let after = before.updated(&[("Oi".to_owned(), tone(RATE, 0.3))], RATE);
        assert_eq!((after.len(), after.seconds("Oi")), (2, Some(0.3)));
        assert_eq!(kept(&after, "Tchau"), kept(&before, "Tchau"));
        assert_eq!(before.seconds("Oi"), Some(0.5), "the one it came from stays as it was");
        let read = Narration::from_bytes(after.as_bytes()).expect("what it keeps is a package");
        assert_eq!(kept(&read, "Oi"), kept(&after, "Oi"));
    }

    #[test]
    fn it_goes_to_a_worker() {
        fn can_go<T: Send + Sync>() {}
        can_go::<Narration>();
    }
}
