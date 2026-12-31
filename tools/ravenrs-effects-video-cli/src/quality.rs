//! The ruler of a finished video (#1441): what `check` measures on the file itself, decoded by
//! the embedded engine, and what it refuses. A video made with any tool is held to the same
//! numbers, so its quality does not depend on who made it remembering them.
//!
//! | Measure | How | The ruler |
//! |---|---|---|
//! | Flashes | linear luminance on a grid of 36 × 64 cells, 30 times a second; a flash is a rise and a fall of 10% or more with the dark side under 80%; counted per second where a quarter of the picture reaches | 3 a second at most (WCAG 2.3.1) |
//! | Loudness | integrated, ITU-R BS.1770-4: K weighting, blocks of 400 ms, gates at −70 LUFS and −10 LU | −15 to −13 LUFS |
//! | Peak | true peak, four times oversampled | −1 dB at most |
//! | Still picture | the longest stretch whose frames differ by less than 0.0002 on average | under 1.5 s |
//! | Sub-bass | the part of the energy under 60 Hz, read on the spectrum of the mono sound, 0.73 Hz a bin (#1443) | measured; judged only when asked |
//!
//! The measures are plain structs fed frame by frame and sample by sample ([`Light`], [`Meter`]),
//! so they are tested with no video at all; [`measure`] decodes a file into them and [`judge`]
//! holds what they found against the [`Limits`].

use std::collections::VecDeque;
use std::path::Path;

use ravenrs_effects::media::MediaPool;
use ravenrs_effects::project::ItemId;
use ravenrs_effects::render::FootageSource;
use ravenrs_effects::time::Tick;
use serde::Serialize;

/// How many times a second the picture is looked at, whatever the file's own rate.
pub const FPS: usize = 30;
/// The sample rate the sound is measured at.
pub const RATE: u32 = 48_000;

/// Cells on the short and on the long side of the grid the picture is averaged into.
const GRID: (usize, usize) = (36, 64);
/// A flash is a change of at least this much linear luminance, there and back.
const FLASH_STEP: f32 = 0.1;
/// The darker side of a flash is under this much.
const FLASH_DARK: f32 = 0.8;
/// Two frames whose cells differ by less than this on average are the same picture.
const SAME_PICTURE: f32 = 2e-4;
/// Sub-bass is what sounds under this many hertz.
const SUB_BASS_HZ: f64 = 60.0;
/// The sub-bass is read on the sound slowed to one sample in this many: 3 kHz.
const SLOW: usize = 16;
/// Samples of the low-pass that comes before the slowing.
const SLOW_TAPS: usize = 97;
/// Slow samples in one spectrum, a power of two: 0.73 Hz a bin.
const SPECTRUM: usize = 4096;
/// A new spectrum every this many slow samples. A quarter of the block: under the Hann window
/// every sample then weighs the same, wherever the blocks fall.
const SPECTRUM_HOP: usize = SPECTRUM / 4;
/// What the squares of the Hann window add up to over the four spectra each sample is in.
const HANN_OVERLAP: f64 = 1.5;

/// What a video is held to.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Limits {
    /// The most flashes a second, where a quarter of the picture reaches.
    pub flashes: f64,
    /// The integrated loudness, in LUFS: the least and the most.
    pub loudness: (f64, f64),
    /// The highest true peak, in dB.
    pub peak: f64,
    /// The longest the picture may stand still, in seconds; `None` does not judge it.
    pub still: Option<f64>,
    /// The most of the energy under 60 Hz, in percent; `None` does not judge it.
    pub sub_bass: Option<f64>,
    /// The video has no sound on purpose: a file with no sound track passes.
    pub silent: bool,
}

impl Default for Limits {
    /// The ruler of a video that goes to the social networks.
    fn default() -> Self {
        Self {
            flashes: 3.0,
            loudness: (-15.0, -13.0),
            peak: -1.0,
            still: Some(1.5),
            sub_bass: None,
            silent: false,
        }
    }
}

fn number(name: &str, text: &str) -> Result<f64, String> {
    text.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .ok_or_else(|| format!("{name}: número inválido ({text})"))
}

impl Limits {
    /// The default ruler changed by what `get` answers for `flashes`, `lufs` (`MIN..MAX`, or one
    /// target, which gives one LU to each side), `peak`, `still` (0 does not judge it) and
    /// `sub-bass`, as the CLI's options and the MCP tool's arguments name them.
    pub fn read(get: &dyn Fn(&str) -> Option<String>, silent: bool) -> Result<Self, String> {
        let mut limits = Self { silent, ..Self::default() };
        if let Some(text) = get("flashes") {
            limits.flashes = number("flashes", &text)?;
        }
        if let Some(text) = get("lufs") {
            limits.loudness = match text.split_once("..") {
                Some((least, most)) => (number("lufs", least)?, number("lufs", most)?),
                None => {
                    let target = number("lufs", &text)?;
                    (target - 1.0, target + 1.0)
                }
            };
            if limits.loudness.0 > limits.loudness.1 {
                return Err(format!("lufs: o mínimo vem antes do máximo ({text})"));
            }
        }
        if let Some(text) = get("peak") {
            limits.peak = number("peak", &text)?;
        }
        if let Some(text) = get("still") {
            let seconds = number("still", &text)?;
            limits.still = (seconds > 0.0).then_some(seconds);
        }
        if let Some(text) = get("sub-bass") {
            limits.sub_bass = Some(number("sub-bass", &text)?);
        }
        Ok(limits)
    }
}

/// The picture, frame by frame: how much it flashes and how long it stands still.
#[derive(Clone, Debug, Default)]
pub struct Light {
    /// Each cell's luminance where its last swing started or went furthest.
    reference: Vec<f32>,
    /// Which way each cell last swung: 1 up, -1 down, 0 not yet.
    side: Vec<i8>,
    /// The frame before.
    last: Vec<f32>,
    /// Which cells swung, in each of the last [`FPS`] frames.
    swings: VecDeque<Vec<bool>>,
    /// How many times each cell swung in those frames.
    counts: Vec<u16>,
    frames: usize,
    worst: Option<(f64, usize)>,
    run: usize,
    longest: (usize, usize),
}

impl Light {
    /// Takes the next frame: the linear luminance (0 to 1) of each cell, always as many.
    pub fn frame(&mut self, light: &[f32]) {
        if self.frames == 0 {
            self.reference = light.to_vec();
            self.side = vec![0; light.len()];
            self.counts = vec![0; light.len()];
            self.last = light.to_vec();
            self.swings.push_back(vec![false; light.len()]);
            self.frames = 1;
            return;
        }
        let mut swung = vec![false; light.len()];
        let mut moved = 0.0f64;
        for (cell, &now) in light.iter().enumerate().take(self.reference.len()) {
            let reference = self.reference[cell];
            let dark = now.min(reference) < FLASH_DARK;
            let up = now - reference >= FLASH_STEP && dark;
            let down = now - reference <= -FLASH_STEP && dark;
            let side = self.side[cell];
            swung[cell] = (up && side != 1) || (down && side != -1);
            if up {
                self.side[cell] = 1;
            } else if down {
                self.side[cell] = -1;
            }
            self.reference[cell] = if up || down {
                now
            } else if side == 1 {
                reference.max(now)
            } else if side == -1 {
                reference.min(now)
            } else {
                reference
            };
            moved += f64::from((now - self.last[cell]).abs());
        }
        for (count, &swing) in self.counts.iter_mut().zip(&swung) {
            *count += u16::from(swing);
        }
        self.swings.push_back(swung);
        if self.swings.len() > FPS
            && let Some(left) = self.swings.pop_front()
        {
            for (count, &swing) in self.counts.iter_mut().zip(&left) {
                *count -= u16::from(swing);
            }
        }
        if self.frames >= FPS {
            let now = self.quarter();
            if self.worst.is_none_or(|(worst, _)| now > worst) {
                self.worst = Some((now, self.frames));
            }
        }
        let same = moved / (light.len().max(1) as f64) < f64::from(SAME_PICTURE);
        self.run = if same { self.run + 1 } else { 0 };
        if self.run > self.longest.0 {
            self.longest = (self.run, self.frames);
        }
        let kept = self.last.len().min(light.len());
        self.last[..kept].copy_from_slice(&light[..kept]);
        self.frames += 1;
    }

    /// The flashes a quarter of the picture reaches in the frames kept: two swings are a flash.
    fn quarter(&self) -> f64 {
        let mut counts = self.counts.clone();
        if counts.is_empty() {
            return 0.0;
        }
        let at = (counts.len() / 4).min(counts.len() - 1);
        let (_, reached, _) = counts.select_nth_unstable_by(at, |a, b| b.cmp(a));
        f64::from(*reached) / 2.0
    }

    /// How many frames it took.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// The most flashes in one second, and the moment (seconds) that second ends.
    pub fn flashes(&self) -> (f64, f64) {
        match self.worst {
            Some((worst, frame)) => (worst, frame as f64 / FPS as f64),
            // Shorter than a second: the whole of it.
            None => (self.quarter(), self.frames.saturating_sub(1) as f64 / FPS as f64),
        }
    }

    /// The longest the picture stood still, in seconds, and the moment that stretch starts.
    pub fn still(&self) -> (f64, f64) {
        let (frames, end) = self.longest;
        (frames as f64 / FPS as f64, end.saturating_sub(frames) as f64 / FPS as f64)
    }
}

/// One second-order filter, in the transposed direct form II.
#[derive(Clone, Copy, Debug, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    const fn new(b: [f64; 3], a: [f64; 2]) -> Self {
        Self { b, a, z: [0.0; 2] }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// The K weighting of BS.1770 at 48 kHz: the shelf of the head, then the high-pass.
const K_WEIGHTING: [Biquad; 2] = [
    Biquad::new(
        [1.535_124_859_586_97, -2.691_696_189_406_38, 1.198_392_810_852_85],
        [-1.690_659_293_182_41, 0.732_480_774_215_85],
    ),
    Biquad::new([1.0, -2.0, 1.0], [-1.990_047_454_833_98, 0.990_072_250_366_21]),
];
/// Samples in a tenth of a second: a block of loudness is four of them, each starting one later.
const HOP: usize = RATE as usize / 10;
/// Samples each side of the one being interpolated, for the true peak.
const PEAK_REACH: usize = 6;

/// The product of two complex numbers, each as its real and its imaginary part.
fn times(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] * b[0] - a[1] * b[1], a[0] * b[1] + a[1] * b[0]]
}

/// The discrete Fourier transform, in place. The length is a power of two.
fn spectrum_of(wave: &mut [[f64; 2]]) {
    let length = wave.len();
    // Each sample goes to the place its index names when read backwards, bit by bit.
    let mut mirrored = 0;
    for index in 1..length {
        let mut bit = length >> 1;
        while mirrored & bit != 0 {
            mirrored ^= bit;
            bit >>= 1;
        }
        mirrored ^= bit;
        if index < mirrored {
            wave.swap(index, mirrored);
        }
    }
    let mut span = 2;
    while span <= length {
        let (sin, cos) = (-std::f64::consts::TAU / span as f64).sin_cos();
        for start in (0..length).step_by(span) {
            let mut turn = [1.0, 0.0];
            for place in start..start + span / 2 {
                let (even, odd) = (wave[place], times(wave[place + span / 2], turn));
                wave[place] = [even[0] + odd[0], even[1] + odd[1]];
                wave[place + span / 2] = [even[0] - odd[0], even[1] - odd[1]];
                turn = times(turn, [cos, sin]);
            }
        }
        span <<= 1;
    }
}

/// The energy of the sound under [`SUB_BASS_HZ`], read on its spectrum (#1443). A low-pass in
/// its place lets through much of what plays just above the limit: under a fourth-order one, a
/// bass note at 62 Hz counted as 43% sub-bass. The mono sound is slowed to 3 kHz and its
/// spectrum taken in blocks that overlap, so the sound is never held whole.
#[derive(Clone, Debug)]
struct Lows {
    /// The low-pass before the slowing: a sinc at 750 Hz under a Hann window.
    taps: Vec<f64>,
    /// The last [`SLOW_TAPS`] samples.
    recent: VecDeque<f64>,
    /// Samples taken since the last slow one.
    since: usize,
    /// The Hann window of one spectrum.
    window: Vec<f64>,
    /// The last [`SPECTRUM`] slow samples.
    block: VecDeque<f64>,
    /// Slow samples taken since the last spectrum.
    fresh: usize,
    /// What the bins under the limit added up to, in every spectrum so far.
    low: f64,
}

impl Default for Lows {
    fn default() -> Self {
        let middle = (SLOW_TAPS as f64 - 1.0) / 2.0;
        let mut taps: Vec<f64> = (0..SLOW_TAPS)
            .map(|tap| {
                let x = std::f64::consts::PI * (tap as f64 - middle) * 2.0 * 750.0 / f64::from(RATE);
                let window =
                    0.5 - 0.5 * (std::f64::consts::TAU * (tap as f64 + 0.5) / SLOW_TAPS as f64).cos();
                if x.abs() < 1e-12 { window } else { x.sin() / x * window }
            })
            .collect();
        let sum: f64 = taps.iter().sum();
        for tap in &mut taps {
            *tap /= sum;
        }
        Self {
            taps,
            recent: std::iter::repeat_n(0.0, SLOW_TAPS).collect(),
            since: 0,
            window: (0..SPECTRUM)
                .map(|place| 0.5 - 0.5 * (std::f64::consts::TAU * place as f64 / SPECTRUM as f64).cos())
                .collect(),
            block: std::iter::repeat_n(0.0, SPECTRUM).collect(),
            fresh: 0,
            low: 0.0,
        }
    }
}

impl Lows {
    /// Takes the next sample of the mono sound, at [`RATE`].
    fn push(&mut self, sample: f64) {
        self.recent.pop_front();
        self.recent.push_back(sample);
        self.since += 1;
        if self.since < SLOW {
            return;
        }
        self.since = 0;
        let slow: f64 = self.recent.iter().zip(&self.taps).map(|(sample, tap)| sample * tap).sum();
        self.block.pop_front();
        self.block.push_back(slow);
        self.fresh += 1;
        if self.fresh == SPECTRUM_HOP {
            self.fresh = 0;
            self.low += self.under_the_limit();
        }
    }

    /// What the bins under [`SUB_BASS_HZ`] add up to in the spectrum of the block as it is.
    fn under_the_limit(&self) -> f64 {
        let mut wave: Vec<[f64; 2]> =
            self.block.iter().zip(&self.window).map(|(sample, weight)| [sample * weight, 0.0]).collect();
        if wave.iter().all(|sample| sample[0] == 0.0) {
            return 0.0;
        }
        spectrum_of(&mut wave);
        let power = |bin: &[f64; 2]| bin[0] * bin[0] + bin[1] * bin[1];
        let hertz_a_bin = f64::from(RATE) / SLOW as f64 / SPECTRUM as f64;
        // Every bin but the first has a mirror above the middle, with the same power.
        let mirrored: f64 = wave[1..SPECTRUM / 2]
            .iter()
            .enumerate()
            .take_while(|(bin, _)| (*bin + 1) as f64 * hertz_a_bin < SUB_BASS_HZ)
            .map(|(_, bin)| power(bin))
            .sum();
        power(&wave[0]) + 2.0 * mirrored
    }

    /// The energy under the limit, in the unit of a sum of squared samples at [`RATE`].
    fn energy(&self) -> f64 {
        // Silence after the end, until the last sample has been in its four spectra.
        let mut ended = self.clone();
        for _ in 0..SLOW_TAPS + SLOW * SPECTRUM {
            ended.push(0.0);
        }
        SLOW as f64 * ended.low / (HANN_OVERLAP * SPECTRUM as f64)
    }
}

/// The sound, sample by sample: its loudness, its true peak and its sub-bass.
#[derive(Clone, Debug)]
pub struct Meter {
    weighting: [[Biquad; 2]; 2],
    /// The weighted energy of each channel in the tenth of a second being filled.
    hop: [f64; 2],
    hop_filled: usize,
    /// The weighted energy of both channels in each finished tenth of a second.
    hops: Vec<f64>,
    /// The interpolator's weights between two samples: three places, [`PEAK_REACH`] * 2 each.
    between: [[f64; PEAK_REACH * 2]; 3],
    recent: [VecDeque<f64>; 2],
    peak: f64,
    lows: Lows,
    energy: f64,
}

impl Default for Meter {
    fn default() -> Self {
        // A sinc under a Hann window, read a quarter, a half and three quarters of the way
        // between two samples.
        let mut between = [[0.0; PEAK_REACH * 2]; 3];
        for (place, weights) in between.iter_mut().enumerate() {
            let part = (place + 1) as f64 / 4.0;
            for (tap, weight) in weights.iter_mut().enumerate() {
                // The sample `tap` is this far from the point being read.
                let far = tap as f64 - (PEAK_REACH as f64 - 1.0) - part;
                let x = std::f64::consts::PI * far;
                let window = 0.5 + 0.5 * (x / PEAK_REACH as f64).cos();
                *weight = if x.abs() < 1e-12 { 1.0 } else { x.sin() / x * window };
            }
        }
        Self {
            weighting: [K_WEIGHTING; 2],
            hop: [0.0; 2],
            hop_filled: 0,
            hops: Vec::new(),
            between,
            recent: [VecDeque::new(), VecDeque::new()],
            peak: 0.0,
            lows: Lows::default(),
            energy: 0.0,
        }
    }
}

/// Energy as LUFS, the way BS.1770 writes it.
fn lufs(energy: f64) -> f64 {
    -0.691 + 10.0 * energy.log10()
}

impl Meter {
    /// Takes the next samples: stereo at [`RATE`], interleaved (L R L R …).
    pub fn push(&mut self, interleaved: &[f32]) {
        for &[left, right] in interleaved.as_chunks::<2>().0 {
            let both = [f64::from(left), f64::from(right)];
            for (channel, &sample) in both.iter().enumerate() {
                let mut weighted = sample;
                for stage in &mut self.weighting[channel] {
                    weighted = stage.run(weighted);
                }
                self.hop[channel] += weighted * weighted;
                self.peak = self.peak.max(sample.abs());
                let recent = &mut self.recent[channel];
                recent.push_back(sample);
                if recent.len() > PEAK_REACH * 2 {
                    recent.pop_front();
                }
                if recent.len() == PEAK_REACH * 2 {
                    for weights in &self.between {
                        let read: f64 = recent.iter().zip(weights).map(|(s, w)| s * w).sum();
                        self.peak = self.peak.max(read.abs());
                    }
                }
            }
            let mono = (both[0] + both[1]) / 2.0;
            self.lows.push(mono);
            self.energy += mono * mono;
            self.hop_filled += 1;
            if self.hop_filled == HOP {
                self.hops.push((self.hop[0] + self.hop[1]) / HOP as f64);
                self.hop = [0.0; 2];
                self.hop_filled = 0;
            }
        }
    }

    /// The integrated loudness, in LUFS; `None` when nothing is louder than −70 LUFS (silence,
    /// or less than 400 ms of sound).
    pub fn loudness(&self) -> Option<f64> {
        let blocks: Vec<f64> = self.hops.windows(4).map(|four| four.iter().sum::<f64>() / 4.0).collect();
        let mean = |blocks: &[f64]| blocks.iter().sum::<f64>() / blocks.len() as f64;
        let heard: Vec<f64> =
            blocks.into_iter().filter(|&energy| energy > 0.0 && lufs(energy) > -70.0).collect();
        if heard.is_empty() {
            return None;
        }
        let gate = lufs(mean(&heard)) - 10.0;
        let counted: Vec<f64> = heard.into_iter().filter(|&energy| lufs(energy) > gate).collect();
        (!counted.is_empty()).then(|| lufs(mean(&counted)))
    }

    /// The true peak, in dB of full scale; `None` when every sample is zero.
    pub fn peak(&self) -> Option<f64> {
        (self.peak > 0.0).then(|| 20.0 * self.peak.log10())
    }

    /// The part of the energy of the mono sound under 60 Hz, in percent.
    pub fn sub_bass(&self) -> f64 {
        if self.energy > 0.0 { (100.0 * self.lows.energy() / self.energy).min(100.0) } else { 0.0 }
    }
}

/// What the sound of a video measures.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Sound {
    /// The integrated loudness, in LUFS; `None` for silence.
    pub loudness: Option<f64>,
    /// The true peak, in dB; `None` for silence.
    pub peak: Option<f64>,
    /// The part of the energy under 60 Hz, in percent.
    pub sub_bass: f64,
}

/// What a video measures.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Measured {
    /// How long it runs, in seconds.
    pub seconds: f64,
    /// The most flashes in one second, where a quarter of the picture reaches.
    pub flashes: f64,
    /// The moment (seconds) that second ends.
    pub flashes_at: f64,
    /// The longest the picture stands still, in seconds.
    pub still: f64,
    /// The moment (seconds) that stretch starts.
    pub still_at: f64,
    /// Its sound; `None` when the file has no sound track.
    pub sound: Option<Sound>,
}

/// The grid for a picture of this size: the long side of the grid along the picture's.
fn grid(width: u32, height: u32) -> (usize, usize) {
    match width.cmp(&height) {
        std::cmp::Ordering::Less => GRID,
        std::cmp::Ordering::Greater => (GRID.1, GRID.0),
        std::cmp::Ordering::Equal => (48, 48),
    }
}

/// A value of an sRGB picture as linear light.
fn linear(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
}

/// The linear luminance of each cell of the grid over `image`.
fn cells(image: &ravenrs_effects::raster::Image, (columns, rows): (usize, usize), into: &mut [f32]) {
    let (width, height) = (image.width as usize, image.height as usize);
    // Up to four points a side in each cell: enough to average a picture already made small.
    let points = |cells: usize, size: usize| (size / cells).clamp(1, 4);
    let (across, down) = (points(columns, width), points(rows, height));
    for row in 0..rows {
        for column in 0..columns {
            let mut sum = [0.0f32; 3];
            for j in 0..down {
                let y = ((row * down + j) * height * 2 + height) / (rows * down * 2);
                for i in 0..across {
                    let x = ((column * across + i) * width * 2 + width) / (columns * across * 2);
                    let pixel = image.data[y.min(height - 1) * width + x.min(width - 1)];
                    for (total, value) in sum.iter_mut().zip(pixel) {
                        *total += value;
                    }
                }
            }
            let count = (across * down) as f32;
            into[row * columns + column] = 0.2126 * linear(sum[0] / count)
                + 0.7152 * linear(sum[1] / count)
                + 0.0722 * linear(sum[2] / count);
        }
    }
}

fn rounded(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Measures the video file `path`: every frame and every sample of it, decoded by the engine.
pub fn measure(path: &Path) -> Result<Measured, String> {
    let named = |why: String| format!("{}: {why}", path.display());
    let footage = ravenrs_effects::media::probe(path).map_err(|e| named(e.to_string()))?;
    if !footage.has_video || footage.width == 0 || footage.height == 0 {
        return Err(named("não é um vídeo".into()));
    }
    let pool = MediaPool::with_budget(256 << 20);
    let seconds = footage.duration.seconds();
    let grid = grid(footage.width, footage.height);
    // The engine hands a movie's frame already made small when asked for half its size or less.
    let small = ((grid.0 * 4) as u32, (grid.1 * 4) as u32);
    let small = (small.0 <= footage.width / 2 && small.1 <= footage.height / 2).then_some(small);
    let last = (footage.frame_rate.frame_at(footage.duration - Tick(1))).max(0);
    let mut light = Light::default();
    let mut luminance = vec![0.0f32; grid.0 * grid.1];
    let mut shown = None;
    for frame in 0..((seconds * FPS as f64).round() as usize).max(1) {
        let index =
            footage.frame_rate.frame_at(Tick::from_seconds_f64(frame as f64 / FPS as f64)).clamp(0, last);
        if shown != Some(index) {
            let at = footage.frame_rate.tick_of(index);
            let image = match small.and_then(|(w, h)| pool.frame_at_size(ItemId(0), &footage, at, w, h)) {
                Some(image) => image,
                None => pool.frame_at(&footage, at).map_err(|e| named(format!("quadro {index}: {e}")))?,
            };
            if image.is_empty() {
                return Err(named(format!("quadro {index} vazio")));
            }
            cells(&image, grid, &mut luminance);
            shown = Some(index);
        }
        light.frame(&luminance);
    }
    let sound = footage.has_audio.then(|| {
        let mut meter = Meter::default();
        let total = (seconds * f64::from(RATE)).round() as usize;
        let mut done = 0;
        while done < total {
            let take = (total - done).min(RATE as usize);
            let start = Tick::from_seconds_f64(done as f64 / f64::from(RATE));
            meter.push(&pool.audio_samples(&footage, start, take, RATE));
            done += take;
        }
        Sound {
            loudness: meter.loudness().map(rounded),
            peak: meter.peak().map(rounded),
            sub_bass: rounded(meter.sub_bass()),
        }
    });
    let ((flashes, flashes_at), (still, still_at)) = (light.flashes(), light.still());
    Ok(Measured {
        seconds: rounded(seconds),
        flashes,
        flashes_at: rounded(flashes_at),
        still: rounded(still),
        still_at: rounded(still_at),
        sound,
    })
}

/// One measure held against the ruler.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Verdict {
    /// Which measure: `clarões`, `som`, `volume`, `pico`, `subgrave`, `parado` or `duração`.
    pub name: &'static str,
    /// Whether it passed; `None` when the ruler does not judge it.
    pub ok: Option<bool>,
    /// What was measured, in words.
    pub said: String,
}

impl Verdict {
    /// The line `check` prints: `ok`, `NÃO` or, when it is not judged, a dot.
    pub fn line(&self) -> String {
        let mark = match self.ok {
            Some(true) => "ok  ",
            Some(false) => "NÃO ",
            None => "·   ",
        };
        format!("{mark}{}", self.said)
    }
}

/// A video held against the ruler.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Quality {
    /// Whether every measure the ruler judges passed.
    pub ok: bool,
    /// What the video measures.
    pub measured: Measured,
    /// The ruler it was held to.
    pub limits: Limits,
    /// Each measure, in the order `check` prints them.
    pub verdicts: Vec<Verdict>,
}

impl Quality {
    /// The lines `check` prints, one per measure.
    pub fn lines(&self) -> Vec<String> {
        self.verdicts.iter().map(Verdict::line).collect()
    }

    /// The measures that failed.
    pub fn failed(&self) -> Vec<&Verdict> {
        self.verdicts.iter().filter(|v| v.ok == Some(false)).collect()
    }
}

/// Holds what a video measures against `limits`.
pub fn judge(measured: &Measured, limits: &Limits) -> Quality {
    let mut verdicts = vec![Verdict {
        name: "clarões",
        ok: Some(measured.flashes <= limits.flashes),
        said: format!(
            "clarões: {:.1} por segundo no pior trecho ({:.1} s); a régua aceita até {}",
            measured.flashes, measured.flashes_at, limits.flashes
        ),
    }];
    match &measured.sound {
        None => verdicts.push(Verdict {
            name: "som",
            ok: Some(limits.silent),
            said: if limits.silent {
                "som: o vídeo não tem, de propósito".into()
            } else {
                "som: o vídeo não tem trilha de som (se é de propósito, diga silent)".into()
            },
        }),
        Some(sound) => {
            let (least, most) = limits.loudness;
            verdicts.push(match sound.loudness {
                Some(loudness) => Verdict {
                    name: "volume",
                    ok: Some((least..=most).contains(&loudness)),
                    said: format!("volume: {loudness:.1} LUFS; a régua vai de {least} a {most}"),
                },
                None => Verdict {
                    name: "volume",
                    ok: Some(limits.silent),
                    said: "volume: a trilha de som é só silêncio".into(),
                },
            });
            if let Some(peak) = sound.peak {
                verdicts.push(Verdict {
                    name: "pico",
                    ok: Some(peak <= limits.peak),
                    said: format!("pico: {peak:.1} dB; a régua aceita até {}", limits.peak),
                });
            }
            verdicts.push(Verdict {
                name: "subgrave",
                ok: limits.sub_bass.map(|most| sound.sub_bass <= most),
                said: match limits.sub_bass {
                    Some(most) => format!(
                        "subgrave: {:.0}% da energia abaixo de 60 Hz; a régua aceita até {most}%",
                        sound.sub_bass
                    ),
                    None => format!("subgrave: {:.0}% da energia abaixo de 60 Hz", sound.sub_bass),
                },
            });
        }
    }
    verdicts.push(Verdict {
        name: "parado",
        ok: limits.still.map(|most| measured.still < most),
        said: match limits.still {
            Some(most) => format!(
                "parado por {:.1} s, a partir de {:.1} s; a régua aceita menos de {most} s",
                measured.still, measured.still_at
            ),
            None => format!("parado por {:.1} s, a partir de {:.1} s", measured.still, measured.still_at),
        },
    });
    verdicts.push(Verdict { name: "duração", ok: None, said: format!("dura {:.1} s", measured.seconds) });
    Quality {
        ok: verdicts.iter().all(|v| v.ok != Some(false)),
        measured: *measured,
        limits: *limits,
        verdicts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `seconds` of a sine of `hz` peaking at `db` of full scale, the same in both channels.
    fn sine(hz: f64, db: f64, seconds: f64) -> Vec<f32> {
        let level = 10f64.powf(db / 20.0);
        (0..(seconds * f64::from(RATE)) as usize)
            .flat_map(|n| {
                let sample = (level * (std::f64::consts::TAU * hz * n as f64 / f64::from(RATE)).sin()) as f32;
                [sample, sample]
            })
            .collect()
    }

    fn metered(sound: &[f32]) -> Meter {
        let mut meter = Meter::default();
        // In pieces of an odd size, as a file's chunks never end on a block.
        for piece in sound.chunks(2 * 4_801) {
            meter.push(piece);
        }
        meter
    }

    #[test]
    fn a_tone_of_a_known_level_measures_that_loudness_and_that_peak() {
        // EBU Tech 3341, case 1: 1 kHz at -23 dBFS in both channels is -23.0 LUFS.
        let meter = metered(&sine(1000.0, -23.0, 20.0));
        let loudness = meter.loudness().unwrap();
        assert!((loudness + 23.0).abs() < 0.1, "{loudness}");
        let peak = meter.peak().unwrap();
        assert!((peak + 23.0).abs() < 0.1, "{peak}");
        // Case 2: -33 dBFS is -33.0 LUFS.
        let quiet = metered(&sine(1000.0, -33.0, 20.0)).loudness().unwrap();
        assert!((quiet + 33.0).abs() < 0.1, "{quiet}");
    }

    #[test]
    fn the_quiet_parts_around_the_programme_do_not_count() {
        // EBU Tech 3341, case 3: 10 s at -36, 60 s at -23, 10 s at -36 is -23.0 LUFS, because
        // the gate of -10 LU leaves the quiet ends out.
        let mut sound = sine(1000.0, -36.0, 10.0);
        sound.extend(sine(1000.0, -23.0, 60.0));
        sound.extend(sine(1000.0, -36.0, 10.0));
        let loudness = metered(&sound).loudness().unwrap();
        assert!((loudness + 23.0).abs() < 0.1, "{loudness}");
    }

    #[test]
    fn silence_has_no_loudness_and_no_peak() {
        let meter = metered(&vec![0.0; 2 * RATE as usize]);
        assert_eq!((meter.loudness(), meter.peak(), meter.sub_bass()), (None, None, 0.0));
        assert_eq!(metered(&sine(1000.0, -20.0, 0.2)).loudness(), None, "less than one block");
    }

    #[test]
    fn the_true_peak_is_found_between_the_samples() {
        // A quarter of the sample rate, 45 degrees off: every sample is 0.707 of the wave's top.
        let sound: Vec<f32> = (0..RATE as usize)
            .flat_map(|n| {
                let sample =
                    (std::f64::consts::FRAC_PI_2 * n as f64 + std::f64::consts::FRAC_PI_4).sin() as f32;
                [sample, sample]
            })
            .collect();
        let highest = sound.iter().fold(0.0f32, |top, s| top.max(s.abs()));
        assert!((highest - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.001, "{highest}");
        let peak = metered(&sound).peak().unwrap();
        assert!(peak > -0.3 && peak < 0.3, "the top of the wave is 0 dB, the samples say -3: {peak}");
    }

    #[test]
    fn the_sub_bass_is_the_part_of_the_energy_under_60_hz() {
        assert!(metered(&sine(30.0, -12.0, 5.0)).sub_bass() > 95.0);
        assert!(metered(&sine(1000.0, -12.0, 5.0)).sub_bass() < 1.0);
        // The same energy at 30 Hz and at 1 kHz: half of it.
        let both: Vec<f32> =
            sine(30.0, -12.0, 5.0).iter().zip(sine(1000.0, -12.0, 5.0)).map(|(a, b)| a + b).collect();
        let half = metered(&both).sub_bass();
        assert!((half - 50.0).abs() < 3.0, "{half}");
    }

    #[test]
    fn what_plays_just_above_60_hz_is_not_sub_bass() {
        // #1443: under a fourth-order low-pass, a bass note at 62 Hz read as 43% sub-bass.
        let above = metered(&sine(62.0, -12.0, 5.0)).sub_bass();
        assert!(above < 2.0, "{above}");
        let under = metered(&sine(58.0, -12.0, 5.0)).sub_bass();
        assert!(under > 95.0, "{under}");
    }

    #[test]
    fn the_sub_bass_weighs_every_moment_the_same() {
        // A second of 30 Hz inside two seconds of sound is half of the energy, wherever the
        // blocks of the spectrum fall on it.
        for before in [0.0, 0.1, 0.25, 0.6] {
            let mut sound = sine(1000.0, -12.0, before);
            sound.extend(sine(30.0, -12.0, 1.0));
            sound.extend(sine(1000.0, -12.0, 1.0 - before));
            let half = metered(&sound).sub_bass();
            assert!((half - 50.0).abs() < 3.0, "{before} s before: {half}");
        }
    }

    fn lit(frames: impl Iterator<Item = Vec<f32>>) -> Light {
        let mut light = Light::default();
        for frame in frames {
            light.frame(&frame);
        }
        light
    }

    const CELLS: usize = 36 * 64;

    #[test]
    fn black_and_white_frame_by_frame_is_fifteen_flashes_a_second() {
        let light = lit((0..90).map(|k| vec![(k % 2) as f32; CELLS]));
        assert_eq!(light.flashes().0, 15.0);
        // Three a second, the most the ruler takes: white for a frame every ten.
        let three = lit((0..90).map(|k| vec![if k % 10 == 0 { 1.0 } else { 0.0 }; CELLS]));
        assert_eq!(three.flashes().0, 3.0);
    }

    #[test]
    fn a_cut_or_a_fade_is_not_a_flash_and_a_small_flicker_is_none() {
        // One cut from dark to bright, held.
        let cut = lit((0..90).map(|k| vec![if k < 45 { 0.05 } else { 0.9 }; CELLS]));
        assert_eq!(cut.flashes().0, 0.5, "one swing is half a flash");
        // A slow fade up, a twentieth a frame, is one swing too.
        let fade = lit((0..90).map(|k| vec![(k as f32 / 20.0).min(1.0); CELLS]));
        assert_eq!(fade.flashes().0, 0.5);
        // A lamp that trembles by 4% never swings.
        let flicker = lit((0..90).map(|k| vec![0.5 + 0.04 * (k % 2) as f32; CELLS]));
        assert_eq!(flicker.flashes().0, 0.0);
        // Both sides brighter than 80%: not a flash either.
        let bright = lit((0..90).map(|k| vec![0.85 + 0.15 * (k % 2) as f32; CELLS]));
        assert_eq!(bright.flashes().0, 0.0);
    }

    #[test]
    fn a_flash_counts_only_where_a_quarter_of_the_picture_reaches() {
        let blinking = |part: usize| {
            lit((0..90).map(move |k| {
                (0..CELLS).map(|cell| if cell < CELLS / part { (k % 2) as f32 } else { 0.2 }).collect()
            }))
        };
        assert_eq!(blinking(5).flashes().0, 0.0, "a fifth of the picture");
        assert_eq!(blinking(3).flashes().0, 15.0, "a third of it");
    }

    #[test]
    fn the_longest_still_stretch_is_timed_and_placed() {
        // Moves for a second, stands for two, moves for one.
        let light = lit((0..120).map(|k| {
            let step = if k < 30 {
                k
            } else if k < 90 {
                30
            } else {
                k - 60
            };
            vec![step as f32 / 200.0; CELLS]
        }));
        let (still, at) = light.still();
        assert_eq!((still, at), (2.0, 1.0));
        assert_eq!(lit((0..60).map(|k| vec![k as f32 / 100.0; CELLS])).still().0, 0.0);
        // Shorter than a second: the whole of it is looked at.
        assert_eq!(lit((0..20).map(|k| vec![(k % 2) as f32; CELLS])).flashes().0, 9.5);
    }

    fn fine() -> Measured {
        Measured {
            seconds: 12.0,
            flashes: 0.5,
            flashes_at: 3.0,
            still: 0.4,
            still_at: 7.0,
            sound: Some(Sound { loudness: Some(-14.2), peak: Some(-1.6), sub_bass: 12.0 }),
        }
    }

    #[test]
    fn a_video_inside_the_ruler_passes_and_each_measure_outside_it_is_named() {
        let quality = judge(&fine(), &Limits::default());
        assert!(quality.ok, "{:?}", quality.lines());
        assert_eq!(
            quality.lines(),
            [
                "ok  clarões: 0.5 por segundo no pior trecho (3.0 s); a régua aceita até 3",
                "ok  volume: -14.2 LUFS; a régua vai de -15 a -13",
                "ok  pico: -1.6 dB; a régua aceita até -1",
                "·   subgrave: 12% da energia abaixo de 60 Hz",
                "ok  parado por 0.4 s, a partir de 7.0 s; a régua aceita menos de 1.5 s",
                "·   dura 12.0 s",
            ]
        );
        let failed = |measured: Measured, limits: Limits| -> Vec<&'static str> {
            judge(&measured, &limits).failed().iter().map(|v| v.name).collect()
        };
        let sound = |loudness, peak| Some(Sound { loudness, peak, sub_bass: 60.0 });
        assert_eq!(failed(Measured { flashes: 3.5, ..fine() }, Limits::default()), ["clarões"]);
        assert_eq!(failed(Measured { still: 1.5, ..fine() }, Limits::default()), ["parado"]);
        assert_eq!(
            failed(Measured { sound: sound(Some(-22.0), Some(-0.2)), ..fine() }, Limits::default()),
            ["volume", "pico"]
        );
        assert_eq!(failed(Measured { sound: sound(None, None), ..fine() }, Limits::default()), ["volume"]);
        assert_eq!(failed(Measured { sound: None, ..fine() }, Limits::default()), ["som"]);
        assert!(
            failed(Measured { sound: None, ..fine() }, Limits { silent: true, ..Limits::default() })
                .is_empty()
        );
        assert_eq!(
            failed(
                Measured { sound: sound(Some(-14.0), Some(-3.0)), ..fine() },
                Limits { sub_bass: Some(45.0), ..Limits::default() }
            ),
            ["subgrave"]
        );
        assert!(
            failed(Measured { still: 9.0, ..fine() }, Limits { still: None, ..Limits::default() }).is_empty()
        );
    }

    #[test]
    fn the_ruler_is_read_from_named_values_and_a_bad_one_is_refused() {
        let given = |pairs: &'static [(&'static str, &'static str)]| {
            Limits::read(&|name| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned()), false)
        };
        assert_eq!(given(&[]), Ok(Limits::default()));
        assert_eq!(
            given(&[
                ("flashes", "2"),
                ("lufs", "-24..-22"),
                ("peak", "-2,5"),
                ("still", "0"),
                ("sub-bass", "45")
            ]),
            Ok(Limits {
                flashes: 2.0,
                loudness: (-24.0, -22.0),
                peak: -2.5,
                still: None,
                sub_bass: Some(45.0),
                silent: false
            })
        );
        assert_eq!(given(&[("lufs", "-16")]).map(|l| l.loudness), Ok((-17.0, -15.0)));
        assert!(given(&[("lufs", "-13..-15")]).is_err());
        assert!(given(&[("peak", "alto")]).unwrap_err().contains("peak"));
    }

    #[test]
    fn the_grid_follows_the_picture_and_a_cell_is_its_linear_light() {
        assert_eq!((grid(1080, 1920), grid(1920, 1080), grid(1080, 1080)), ((36, 64), (64, 36), (48, 48)));
        // Left half white, right half the grey that is half of sRGB.
        let image = ravenrs_effects::raster::Image {
            width: 128,
            height: 72,
            data: (0..128 * 72).map(|i| if i % 128 < 64 { [1.0; 4] } else { [0.5, 0.5, 0.5, 1.0] }).collect(),
        };
        let mut light = vec![0.0; 64 * 36];
        cells(&image, (64, 36), &mut light);
        assert!((light[0] - 1.0).abs() < 1e-4);
        assert!((light[63] - 0.2140).abs() < 1e-3, "{}", light[63]);
    }
}
