//! The projector's sound, calculated: at each change of slide the motor winding, the ratchet of the
//! carousel turning and the clack of the latch; underneath, the fan and the gears of the drive. The engine makes no such sound (it only has `Tone`), so the CLI writes it as a
//! WAV, the same in every run: the noise comes from a fixed seed.

use std::path::Path;

/// Samples per second of the WAV.
pub const RATE: u32 = 48_000;

/// A small random generator of fixed seed, so the same gallery has the same sound.
#[derive(Clone, Debug)]
pub struct Noise(u64);

impl Noise {
    /// A generator starting at `seed`.
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// The next value, from -1 to 1.
    pub fn value(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }
}

/// The sound of a gallery of `length` seconds with a clack at each of `clacks` (seconds): the
/// clack's loudest sample falls on its moment, and the fan runs under it all. Mono, at [`RATE`].
pub fn projector_sound(length: f64, clacks: &[f64], fan: bool) -> Vec<f32> {
    let total = (length * f64::from(RATE)).ceil() as usize;
    let mut samples = vec![0.0f32; total];
    if fan {
        // The fan: brown noise, a 120 Hz hum of the motor and its overtone, low.
        let mut noise = Noise::new(7);
        let mut brown = 0.0f32;
        for (i, sample) in samples.iter_mut().enumerate() {
            brown = (brown + noise.value() * 0.02).clamp(-1.0, 1.0) * 0.998;
            let t = i as f32 / RATE as f32;
            let hum = (t * 120.0 * std::f32::consts::TAU).sin() * 0.012
                + (t * 240.0 * std::f32::consts::TAU).sin() * 0.005;
            *sample = brown * 0.05 + hum;
        }
        gears_turning(&mut samples);
    }
    for (k, &at) in clacks.iter().enumerate() {
        carousel_advance(&mut samples, at, k as u64);
        let mut noise = Noise::new(1000 + k as u64);
        let start = (at * f64::from(RATE)).round() as usize;
        // The latch: a burst of noise and a ring of metal at 2.4 kHz, at its loudest on the
        // first sample; then the slide falling in, softer, 70 ms later.
        for (offset, gain, ring, decay) in [(0usize, 0.9f32, 2400.0f32, 160.0f32), (3360, 0.35, 900.0, 90.0)]
        {
            for j in 0..(RATE as usize / 8) {
                let Some(sample) = samples.get_mut(start + offset + j) else { break };
                let t = j as f32 / RATE as f32;
                let envelope = (-t * decay).exp();
                let body = (t * ring * std::f32::consts::TAU).cos() * 0.6 + noise.value() * 0.4;
                *sample += gain * envelope * body;
            }
        }
    }
    for sample in &mut samples {
        *sample = sample.clamp(-1.0, 1.0);
    }
    samples
}

/// The gears of the drive under the fan, all the time: the teeth meshing (a soft click at 14 Hz,
/// a little off beat, ringing low) and the train rumbling with them.
fn gears_turning(samples: &mut [f32]) {
    let mut noise = Noise::new(31);
    let period = RATE as f32 / 14.2;
    let mut next = 0.0f32;
    let mut tooth = 0usize;
    while (next as usize) < samples.len() {
        let start = next as usize;
        // Every fourth tooth is the worn one, a little louder.
        let gain = if tooth.is_multiple_of(4) { 0.045 } else { 0.028 };
        for j in 0..(RATE as usize / 60) {
            let Some(sample) = samples.get_mut(start + j) else { break };
            let t = j as f32 / RATE as f32;
            let body = (t * 1300.0 * std::f32::consts::TAU).sin() * 0.5 + noise.value() * 0.5;
            *sample += gain * (-t * 520.0).exp() * body;
        }
        next += period * (1.0 + noise.value() * 0.06);
        tooth += 1;
    }
}

/// The carousel advancing around a change at `at` seconds: the motor winds up from 0.14 s before
/// it and down 0.3 s after, and the ratchet ticks while the tray turns. Quieter than the latch, so
/// the clack stays the loudest moment.
fn carousel_advance(samples: &mut [f32], at: f64, seed: u64) {
    let mut noise = Noise::new(5000 + seed);
    let (before, after) = (0.14f32, 0.30f32);
    let start = ((at - f64::from(before)).max(0.0) * f64::from(RATE)).round() as usize;
    let len = ((before + after) * RATE as f32) as usize;
    let mut phase = 0.0f32;
    for j in 0..len {
        let Some(sample) = samples.get_mut(start + j) else { break };
        let x = j as f32 / len as f32;
        // The motor: a buzzing whine that rises and falls in pitch with the load.
        let pitch = 150.0 + 90.0 * (x * std::f32::consts::PI).sin();
        phase += pitch / RATE as f32;
        let buzz = (phase.fract() * 2.0 - 1.0) * 0.6 + (phase * std::f32::consts::TAU * 2.0).sin() * 0.4;
        let envelope = (x * std::f32::consts::PI).sin().powf(0.6);
        *sample += 0.07 * envelope * buzz;
    }
    // The ratchet: a tick every 30 ms while the tray turns.
    let tick = (0.030 * RATE as f32) as usize;
    let mut at_tick = start;
    while at_tick < start + len {
        for j in 0..(RATE as usize / 100) {
            let Some(sample) = samples.get_mut(at_tick + j) else { break };
            let t = j as f32 / RATE as f32;
            let body = (t * 3100.0 * std::f32::consts::TAU).cos() * 0.5 + noise.value() * 0.5;
            *sample += 0.16 * (-t * 900.0).exp() * body;
        }
        at_tick += tick;
    }
}

/// Writes mono samples as a 16-bit WAV.
pub fn write_wav(path: &Path, samples: &[f32]) -> std::io::Result<()> {
    let data = (samples.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + data as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(RATE * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        bytes.extend_from_slice(&((sample * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, bytes)
}

/// Reads a mono 16-bit WAV written by [`write_wav`]: its samples and rate.
pub fn read_wav(path: &Path) -> std::io::Result<(Vec<f32>, u32)> {
    let bytes = std::fs::read(path)?;
    let bad = || std::io::Error::new(std::io::ErrorKind::InvalidData, "WAV que não é o deste CLI");
    let rate = u32::from_le_bytes(bytes.get(24..28).ok_or_else(bad)?.try_into().map_err(|_| bad())?);
    let samples = bytes
        .get(44..)
        .ok_or_else(bad)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| f32::from(i16::from_le_bytes(*b)) / 32767.0)
        .collect();
    Ok((samples, rate))
}

/// The moment (seconds) of the loudest sample between `from` and `to` seconds.
pub fn loudest_between(samples: &[f32], rate: u32, from: f64, to: f64) -> f64 {
    let (a, b) = ((from * f64::from(rate)) as usize, ((to * f64::from(rate)) as usize).min(samples.len()));
    let best = (a..b).max_by(|&x, &y| samples[x].abs().total_cmp(&samples[y].abs())).unwrap_or(a);
    best as f64 / f64::from(rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_clack_peaks_on_its_moment_and_the_sound_repeats() {
        let clacks = [0.0, 2.25, 4.5];
        let sound = projector_sound(6.75, &clacks, true);
        assert_eq!(sound, projector_sound(6.75, &clacks, true), "same gallery, same sound");
        for at in clacks {
            let peak = loudest_between(&sound, RATE, (at - 0.2).max(0.0), at + 0.2);
            assert!((peak - at).abs() < 0.002, "clack at {at} peaks at {peak}");
        }
    }
}
