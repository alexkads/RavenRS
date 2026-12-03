//! What a film says from start to end, in one place: the player says it, the soundtrack of a
//! video mixes it and the subtitles write it, so the three never disagree.

use crate::movie::{HotspotKind, Movie};
use crate::project::{CardLook, ClipKind, Place};

/// Something a film says: the words of a box, or of its opening or farewell card.
/// [`Movie::spoken_lines`] lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct SpokenLine {
    /// The title of the box or the card.
    pub title: String,
    /// What is under it.
    pub text: String,
    /// When it starts being said, in milliseconds of the timeline.
    pub from_ms: u64,
    /// When something else is said or its box or card goes away, in milliseconds.
    pub until_ms: u64,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl SpokenLine {
    /// The words as the voice says them, which is the text a
    /// [`Narration`](crate::Narration) finds its recording by.
    pub fn said(&self) -> String {
        words_of(&self.title, &self.text)
    }
}

/// The title and then the text, as the voice says them.
pub(crate) fn words_of(title: &str, text: &str) -> String {
    format!("{title}. {text}")
}

/// What is being said: the box of a hotspot, or the card that is a clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Said {
    Box(usize),
    Card(usize),
}

/// The spot a film explains at `at`: the most recent one that is on. With `stopping`, a
/// step that waits for a click is left out, since the player stops at it instead.
pub(crate) fn shown_at(movie: &Movie, at: u64, stopping: bool) -> Option<usize> {
    movie.hotspots().iter().rposition(|spot| {
        spot.from_ms <= at && at < spot.until_ms && !(stopping && spot.kind == HotspotKind::Stop)
    })
}

/// What a film says at `at`. A box goes before a card.
pub(crate) fn said_at(movie: &Movie, at: u64, stopping: bool) -> Option<Said> {
    shown_at(movie, at, stopping).map(Said::Box).or_else(|| card_at(movie, at).map(Said::Card))
}

/// The opening or farewell card at `at`, once its words are coming in.
fn card_at(movie: &Movie, at: u64) -> Option<usize> {
    let project = movie.project();
    let Some(Place::Title(index)) = project.place_at(at) else {
        return None;
    };
    let ClipKind::Title { look, .. } = &project.clips.get(index)?.kind else {
        return None;
    };
    let inside = at.saturating_sub(project.clip_start_ms(index));
    (*look != CardLook::Plain && inside >= look.speaks_from_ms()).then_some(index)
}

/// The title and the text of what is being said.
pub(crate) fn title_and_text(movie: &Movie, said: Said) -> Option<(&str, &str)> {
    match said {
        Said::Box(index) => {
            let spot = movie.hotspots().get(index)?;
            Some((spot.title.as_str(), spot.text.as_str()))
        }
        Said::Card(index) => match &movie.project().clips.get(index)?.kind {
            ClipKind::Title { title, subtitle, .. } => Some((title.as_str(), subtitle.as_str())),
            ClipKind::Film { .. } => None,
        },
    }
}

/// Everything `movie` says when it does not stop at its steps, in order.
pub(crate) fn lines_of(movie: &Movie) -> Vec<SpokenLine> {
    let end = movie.duration_ms();
    let project = movie.project();
    // What is said only changes at one of these.
    let mut moments: Vec<u64> =
        movie.hotspots().iter().flat_map(|spot| [spot.from_ms, spot.until_ms]).collect();
    for (index, clip) in project.clips.iter().enumerate() {
        if let ClipKind::Title { look, .. } = &clip.kind {
            let start = project.clip_start_ms(index);
            moments.extend([start + look.speaks_from_ms(), start + clip.duration_ms()]);
        }
    }
    moments.retain(|at| *at < end);
    moments.push(end);
    moments.sort_unstable();
    moments.dedup();
    let mut lines: Vec<SpokenLine> = Vec::new();
    let mut last = None;
    for (from, until) in moments.iter().zip(moments.iter().skip(1)) {
        let Some(said) = said_at(movie, *from, false) else { continue };
        if last == Some(said) {
            if let Some(line) = lines.last_mut() {
                line.until_ms = *until;
            }
            continue;
        }
        last = Some(said);
        if let Some((title, text)) = title_and_text(movie, said) {
            lines.push(SpokenLine {
                title: title.to_owned(),
                text: text.to_owned(),
                from_ms: *from,
                until_ms: *until,
            });
        }
    }
    lines
}
