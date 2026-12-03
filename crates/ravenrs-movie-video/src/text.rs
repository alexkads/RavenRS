//! The words of a film as text files: subtitles and a list of chapters.

use ravenrs_movie::Movie;

/// The pace of the ready formats, which the subtitles and chapters of loose films follow.
const FPS: u32 = 30;

/// The first picture that shows the moment `ms`, and so how many pictures `ms` takes.
pub(crate) fn picture_at(ms: u64, fps: u32) -> u64 {
    (ms * u64::from(fps)).div_ceil(1000)
}

/// When `picture` shows in the video, in milliseconds.
pub(crate) fn shown_ms(picture: u64, fps: u32) -> u64 {
    picture * 1000 / u64::from(fps)
}

fn clock(ms: u64, separator: char) -> String {
    let (h, m, s, rest) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000);
    format!("{h:02}:{m:02}:{s:02}{separator}{rest:03}")
}

/// What `films`, one after the other, say and when, as SubRip subtitles (`.srt`), which
/// video sites take beside the video: a subtitle for each of their
/// [`spoken_lines`](Movie::spoken_lines), the opening and farewell cards included. The times
/// are those of the pictures of a video of 30 pictures a second, as the ready formats are;
/// [`Video::subtitles`](crate::Video::subtitles) follows the pace of its video.
pub fn subtitles(films: &[Movie]) -> String {
    subtitles_at(films, FPS)
}

pub(crate) fn subtitles_at(films: &[Movie], fps: u32) -> String {
    let mut out = String::new();
    let (mut number, mut offset) = (1, 0);
    for film in films {
        let pictures = picture_at(film.duration_ms(), fps);
        for line in film.spoken_lines() {
            // At least one picture, for a line that goes by between two of them.
            let from = picture_at(line.from_ms, fps).min(pictures.saturating_sub(1));
            let until = picture_at(line.until_ms, fps).max(from + 1);
            out.push_str(&format!(
                "{number}\n{} --> {}\n",
                clock(shown_ms(offset + from, fps), ','),
                clock(shown_ms(offset + until, fps), ',')
            ));
            // An empty line would end the subtitle.
            for words in [&line.title, &line.text].into_iter().flat_map(|words| words.lines()) {
                if !words.trim().is_empty() {
                    out.push_str(words);
                    out.push('\n');
                }
            }
            out.push('\n');
            number += 1;
        }
        offset += pictures;
    }
    out
}

/// The chapters of `films`, one after the other, as lines "0:00 Title" that video
/// sites turn into chapters when pasted in the description. The first one starts
/// at 0:00, which those sites require, even when the film opens on a title card. The times
/// are those of a video of 30 pictures a second, as in [`subtitles`].
pub fn chapters(films: &[Movie]) -> String {
    chapters_at(films, FPS)
}

pub(crate) fn chapters_at(films: &[Movie], fps: u32) -> String {
    let mut out = String::new();
    let mut offset = 0;
    for film in films {
        for chapter in film.chapters() {
            let at = if out.is_empty() {
                0
            } else {
                shown_ms(offset + picture_at(chapter.at_ms, fps), fps) / 1000
            };
            let stamp = if at >= 3600 {
                format!("{}:{:02}:{:02}", at / 3600, at / 60 % 60, at % 60)
            } else {
                format!("{}:{:02}", at / 60, at % 60)
            };
            out.push_str(&format!("{stamp} {}\n", chapter.title));
        }
        offset += picture_at(film.duration_ms(), fps);
    }
    out
}
