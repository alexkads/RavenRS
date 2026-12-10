//! What an MP4 file holds, read from its boxes without decoding it: the duration, the size of
//! the picture, the frames per second and whether it has sound. `check_video` uses it to say a
//! video is ready only after looking at the file itself.

use std::path::Path;

use serde::Serialize;

/// What an MP4 holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct VideoFacts {
    /// How long it runs, in seconds.
    pub seconds: f64,
    /// The picture's width.
    pub width: u32,
    /// The picture's height.
    pub height: u32,
    /// Frames per second.
    pub fps: f64,
    /// How many frames.
    pub frames: u64,
    /// Whether it has a sound track.
    pub audio: bool,
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

/// The boxes directly inside `bytes`: each kind with its body.
fn boxes(bytes: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(size) = u32_at(bytes, at) {
        let Some(kind) = bytes.get(at + 4..at + 8).and_then(|k| <[u8; 4]>::try_from(k).ok()) else { break };
        let (header, size) = match size {
            1 => (16, u64_at(bytes, at + 8).unwrap_or(0) as usize),
            0 => (8, bytes.len() - at),
            n => (8, n as usize),
        };
        if size < header || at + size > bytes.len() {
            break;
        }
        found.push((kind, &bytes[at + header..at + size]));
        at += size;
    }
    found
}

fn child<'a>(bytes: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(bytes).into_iter().find(|(k, _)| k == kind).map(|(_, body)| body)
}

/// Reads an MP4's facts; `None` when it is not an MP4 with a video track.
pub fn probe_bytes(bytes: &[u8]) -> Option<VideoFacts> {
    let moov = child(bytes, b"moov")?;
    let mvhd = child(moov, b"mvhd")?;
    let (scale, duration) = if mvhd.first() == Some(&1) {
        (u32_at(mvhd, 20)?, u64_at(mvhd, 24)?)
    } else {
        (u32_at(mvhd, 12)?, u64::from(u32_at(mvhd, 16)?))
    };
    let mut facts =
        VideoFacts { seconds: duration as f64 / f64::from(scale.max(1)), ..VideoFacts::default() };
    for (kind, trak) in boxes(moov) {
        if &kind != b"trak" {
            continue;
        }
        let Some(mdia) = child(trak, b"mdia") else { continue };
        let handler = child(mdia, b"hdlr").and_then(|h| h.get(8..12));
        match handler {
            Some(b"soun") => facts.audio = true,
            Some(b"vide") => {
                let tkhd = child(trak, b"tkhd")?;
                let end = tkhd.len();
                facts.width = u32_at(tkhd, end - 8)? >> 16;
                facts.height = u32_at(tkhd, end - 4)? >> 16;
                let mdhd = child(mdia, b"mdhd")?;
                let track_scale =
                    if mdhd.first() == Some(&1) { u32_at(mdhd, 20)? } else { u32_at(mdhd, 12)? };
                let stts = child(child(child(mdia, b"minf")?, b"stbl")?, b"stts")?;
                let entries = u32_at(stts, 4)? as usize;
                let (mut frames, mut ticks) = (0u64, 0u64);
                for e in 0..entries {
                    let count = u64::from(u32_at(stts, 8 + e * 8)?);
                    let delta = u64::from(u32_at(stts, 12 + e * 8)?);
                    frames += count;
                    ticks += count * delta;
                }
                facts.frames = frames;
                if ticks > 0 {
                    facts.fps = frames as f64 * f64::from(track_scale) / ticks as f64;
                }
            }
            _ => {}
        }
    }
    (facts.width > 0).then_some(facts)
}

/// Reads the facts of the MP4 at `path`.
pub fn probe(path: &Path) -> Result<VideoFacts, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    probe_bytes(&bytes).ok_or_else(|| format!("{} não é um MP4 com vídeo", path.display()))
}

/// The times of a contact sheet of a video of `seconds`: `count` moments spread over it, away
/// from the very ends.
pub fn sheet_times(seconds: f64, count: usize) -> Vec<f64> {
    let count = count.max(1);
    (0..count).map(|i| ((i as f64 + 0.5) * seconds / count as f64 * 100.0).round() / 100.0).collect()
}
