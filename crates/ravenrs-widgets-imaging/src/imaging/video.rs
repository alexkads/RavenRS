//! Plays the frames that someone else makes: a preview of a video being edited.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use ravenrs_core::{CursorIcon, ImageData, ImageQuad, Key, Quad, Rect, Role};
use ravenrs_layout::{Align, Axis, Justify, LayoutStyle};
use ravenrs_reactive::{Binding, State};
use ravenrs_style::Semantic;

use crate::context::{BuildCx, NodeId, Paint, Semantics};
use crate::view::View;
use crate::{ButtonSize, EmptyState, IconButton, IconName, Slider};

/// What makes the frame of a moment, in milliseconds from the start: `None` while it is not
/// ready yet, and the preview goes on showing the last one it had.
pub type FrameSource = Rc<dyn Fn(u64) -> Option<ImageData>>;

/// The default height of the stage, in logical pixels.
const STAGE_HEIGHT: f32 = 270.0;

/// `1:05.25`: minutes, seconds and hundredths.
fn stamp(ms: u64) -> String {
    let seconds = ms / 1_000;
    format!("{}:{:02}.{:02}", seconds / 60, seconds % 60, (ms % 1_000) / 10)
}

/// Plays the frames of a video that someone else makes, such as an engine of effects, a
/// slideshow being edited or a camera: it asks [`FrameSource`] for the frame of each moment and
/// draws it, fitted to the stage. It holds no video of its own and depends on no engine.
///
/// Space plays and pauses, ← and → go to the frame before and after (pausing), Home and End to
/// the ends, and the position under the stage is dragged; [`on_seek`](Self::on_seek) tells the
/// app where people took it. Every frame goes to one texture, written over frame after frame
/// ([`ImageData::next_frame`]), never one a frame; while the next frame is not ready the last one
/// stays on the stage, never an empty one. With no source, or none of length, it shows that there
/// is nothing to play.
///
/// ```
/// use ravenrs_core::{Color, ImageData};
/// use ravenrs_widgets::{VideoPreview, View};
///
/// // 48 frames at 24 a second: two seconds, each frame a shade of grey.
/// let preview = VideoPreview::new(2_000, |ms| {
///     let shade = ms as f32 / 2_000.0;
///     ImageData::from_fn(64, 36, move |_, _| Color::rgb(shade, shade, shade))
/// })
/// .frame_rate(24.0)
/// .on_seek(|ms| println!("{ms}"));
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct VideoPreview {
    source: Option<FrameSource>,
    duration_ms: u64,
    frame_rate: f32,
    playing: Option<Binding<bool>>,
    position: Option<Binding<u64>>,
    on_seek: Option<Rc<dyn Fn(u64)>>,
    looping: bool,
    label: Option<String>,
    height: f32,
}

impl fmt::Debug for VideoPreview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VideoPreview")
            .field("duration_ms", &self.duration_ms)
            .field("frame_rate", &self.frame_rate)
            .field("source", &self.source.is_some())
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl VideoPreview {
    /// A preview of `duration_ms` milliseconds whose frames `source` makes, asked by the moment
    /// each starts at. It returns `None` while a frame is not ready.
    pub fn new(duration_ms: u64, source: impl Fn(u64) -> Option<ImageData> + 'static) -> Self {
        Self { source: Some(Rc::new(source)), duration_ms, ..Self::empty() }
    }

    /// A preview with nothing to play yet: the stage says so, and the controls are off.
    pub fn empty() -> Self {
        Self {
            source: None,
            duration_ms: 0,
            frame_rate: 24.0,
            playing: None,
            position: None,
            on_seek: None,
            looping: false,
            label: None,
            height: STAGE_HEIGHT,
        }
    }

    /// How many frames a second (24 by default): the steps of the position and of ← and →.
    pub fn frame_rate(mut self, frames_per_second: f32) -> Self {
        self.frame_rate =
            if frames_per_second.is_finite() { frames_per_second.clamp(1.0, 240.0) } else { 24.0 };
        self
    }

    /// Whether it plays, to read and to change from outside; Space and the button change it too.
    pub fn playing(mut self, playing: Binding<bool>) -> Self {
        self.playing = Some(playing);
        self
    }

    /// Where it is, in milliseconds, to read and to change from outside: it moves while it plays.
    pub fn position_ms(mut self, position: Binding<u64>) -> Self {
        self.position = Some(position);
        self
    }

    /// Runs with the start of the frame people took it to, by dragging the position or with the
    /// keys, not while it plays.
    pub fn on_seek(mut self, handler: impl Fn(u64) + 'static) -> Self {
        self.on_seek = Some(Rc::new(handler));
        self
    }

    /// Starts again from the beginning when it reaches the end, instead of stopping there.
    pub fn looping(mut self, looping: bool) -> Self {
        self.looping = looping;
        self
    }

    /// What screen readers call it, instead of the name in [`Labels`](crate::Labels).
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The height of the stage, in logical pixels (270 by default); the frame is fitted in it.
    pub fn height(mut self, height: f32) -> Self {
        self.height = height.max(1.0);
        self
    }

    /// How long a frame lasts, in milliseconds.
    fn frame_ms(&self) -> f64 {
        1_000.0 / f64::from(self.frame_rate)
    }

    /// How many frames there are.
    fn frames(&self) -> u64 {
        ((self.duration_ms as f64 / self.frame_ms()).ceil() as u64).max(1)
    }

    /// The frame shown at `ms`.
    fn frame_at(&self, ms: u64) -> u64 {
        // Half a millisecond more: the start of a frame is rounded to a whole millisecond.
        (((ms as f64 + 0.5) / self.frame_ms()).floor() as u64).min(self.frames() - 1)
    }

    /// When frame `index` starts.
    fn start_of(&self, index: u64) -> u64 {
        (index as f64 * self.frame_ms()).round() as u64
    }
}

/// What the preview keeps between builds: the clock of the playback, and the one picture whose
/// frames go to the same texture, with the frame it holds.
struct Playback {
    /// The clock when the position was last moved on, and whether it was playing then.
    clock: Cell<(f64, bool)>,
    /// The picture on the stage, written over frame after frame.
    slot: RefCell<Option<ImageData>>,
    /// The frame the picture holds.
    shown: Cell<Option<u64>>,
}

/// The rectangle of a picture of `size` fitted inside `frame`, centered.
fn fitted(frame: Rect, width: f32, height: f32) -> Rect {
    let scale = (frame.width() / width.max(1.0)).min(frame.height() / height.max(1.0));
    let (w, h) = (width * scale, height * scale);
    Rect::new(frame.x() + (frame.width() - w) / 2.0, frame.y() + (frame.height() - h) / 2.0, w, h)
}

impl View for VideoPreview {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let now = cx.now();
        let own_playing: State<bool> = cx.use_state(|| false);
        let own_position: State<u64> = cx.use_state(|| 0);
        let playing = self.playing.clone().unwrap_or_else(|| own_playing.binding());
        let position = self.position.clone().unwrap_or_else(|| own_position.binding());
        let playback = cx
            .use_state(|| {
                Rc::new(Playback {
                    clock: Cell::new((now, false)),
                    slot: RefCell::new(None),
                    shown: Cell::new(None),
                })
            })
            .peek()
            .clone();
        let name = self.label.clone().unwrap_or_else(|| labels.video_preview.clone());

        let usable = self.source.is_some() && self.duration_ms > 0;
        let last = self.start_of(self.frames() - 1);
        let mut on = usable && playing.get();
        let mut at = position.get().min(last);
        // Moves on by the time that went by since the last build, while it plays.
        let (since, was_on) = playback.clock.get();
        if on && was_on {
            at += ((now - since).max(0.0) * 1_000.0) as u64;
            if at > last {
                if self.looping {
                    at %= self.duration_ms.max(1);
                } else {
                    at = last;
                    on = false;
                    playing.set(false);
                }
            }
            if at != position.get() {
                position.set(at);
            }
        }
        playback.clock.set((now, on));

        // The frame of this moment, from the source; the last one ready while it is not.
        let wanted = self.frame_at(at);
        if let (true, Some(source)) = (usable, &self.source)
            && playback.shown.get() != Some(wanted)
            && let Some(frame) = source(self.start_of(wanted))
        {
            let mut slot = playback.slot.borrow_mut();
            let next = slot
                .as_ref()
                .and_then(|held| held.next_frame(frame.shared_pixels()))
                .or_else(|| ImageData::streaming(frame.width(), frame.height(), frame.shared_pixels()));
            *slot = next;
            playback.shown.set(Some(wanted));
        }
        let picture = playback.slot.borrow().clone();
        // Again at the next frame while it plays, or while the frame asked for is not ready.
        if on || (usable && playback.shown.get() != Some(wanted)) {
            cx.wake_at(now + self.frame_ms() / 1_000.0);
        }

        let canvas = theme.color(Semantic::Canvas);
        let stage_children = match (&picture, usable) {
            (Some(_), _) => Vec::new(),
            (None, false) => {
                vec![cx.child(&EmptyState::new(labels.video_empty.clone()).icon(IconName::Video))]
            }
            // Waiting for its first frame: the stage stays dark.
            (None, true) => Vec::new(),
        };
        let stage = cx.container(
            LayoutStyle {
                height: Some(self.height),
                align: Align::Center,
                justify: Justify::Center,
                align_self: Some(Align::Stretch),
                overflow_hidden: true,
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &stage_children,
            Paint::Custom(Rc::new({
                let (picture, radius) = (picture.clone(), theme.radii.md);
                move |frame: Rect, scene: &mut ravenrs_core::Scene| {
                    scene.push_quad(Quad::new(frame, canvas).radius(radius));
                    if let Some(picture) = &picture {
                        let place = fitted(frame, picture.width() as f32, picture.height() as f32);
                        scene.push_image(ImageQuad::new(place, picture.clone()));
                    }
                }
            })),
        );
        cx.semantics(stage, Semantics::new(Role::Image).name(format!("{name}: {}", stamp(at))));
        cx.test_id(stage, "part:stage");

        // The controls: play or pause, the position, and the time.
        let toggle = {
            let playing = playing.clone();
            IconButton::new(if on { IconName::Pause } else { IconName::Play })
                .label(if on { labels.video_pause.clone() } else { labels.video_play.clone() })
                .size(ButtonSize::Small)
                .disabled(!usable)
                .on_click(move || playing.set(!playing.get()))
        };
        let toggle = cx.child(&toggle);
        cx.test_id(toggle, "part:play");
        let seek = self.on_seek.clone();
        let (frame_ms, frames) = (self.frame_ms(), self.frames());
        let snap = move |ms: f64| -> u64 {
            let index = ((ms / frame_ms).round().max(0.0) as u64).min(frames - 1);
            (index as f64 * frame_ms).round() as u64
        };
        let scrub = {
            let (read, write, seek) = (position.clone(), position.clone(), seek.clone());
            Binding::new(
                move || read.get() as f32,
                move |ms: f32| {
                    let to = snap(f64::from(ms));
                    write.set(to);
                    if let Some(seek) = &seek {
                        seek(to);
                    }
                },
            )
        };
        let total = stamp(self.duration_ms);
        let slider = Slider::new(scrub)
            .range(0.0, (self.duration_ms as f32).max(1.0))
            .step(frame_ms as f32)
            .label(labels.video_position.clone())
            // The time at the right of the track, and what screen readers hear: where and how long.
            .value_format(move |ms| format!("{} / {total}", stamp(ms.max(0.0) as u64)))
            .disabled(!usable);
        let slider = cx.child(&slider);
        let slider = cx.container(
            LayoutStyle { grow: 1.0, min_width: Some(0.0), ..LayoutStyle::stack(Axis::Vertical) },
            &[slider],
            Paint::None,
        );
        let controls = cx.container(
            LayoutStyle {
                spacing: theme.spacing.s2,
                align: Align::Center,
                align_self: Some(Align::Stretch),
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &[toggle, slider],
            Paint::None,
        );

        let root = cx.container(
            LayoutStyle {
                spacing: theme.spacing.s2,
                align: Align::Stretch,
                align_self: Some(Align::Stretch),
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &[stage, controls],
            Paint::None,
        );
        cx.semantics(root, Semantics::new(Role::Group).name(name));
        if usable {
            cx.focusable(root, theme.radii.md);
            cx.cursor(stage, CursorIcon::Pointer);
            let (playing, position) = (playing.clone(), position.clone());
            cx.on_key(
                root,
                Rc::new(move |key, _| {
                    let step = |by: i64| {
                        playing.set(false);
                        let index = ((position.get() as f64 / frame_ms).round() as i64 + by)
                            .clamp(0, frames as i64 - 1);
                        let to = (index as f64 * frame_ms).round() as u64;
                        position.set(to);
                        if let Some(seek) = &seek {
                            seek(to);
                        }
                    };
                    match key {
                        Key::Space => playing.set(!playing.get()),
                        Key::ArrowLeft => step(-1),
                        Key::ArrowRight => step(1),
                        Key::Home => step(-(frames as i64)),
                        Key::End => step(frames as i64),
                        _ => return false,
                    }
                    true
                }),
            );
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_follow_the_rate_and_stay_inside_the_length() {
        let preview = VideoPreview::new(2_000, |_| None).frame_rate(24.0);
        assert_eq!(preview.frames(), 48);
        assert_eq!(preview.frame_at(1_000), 24);
        assert_eq!(preview.frame_at(5_000), 47, "past the end, the last");
        assert_eq!(preview.start_of(24), 1_000);
        assert_eq!(preview.frame_at(preview.start_of(23)), 23, "958 ms, rounded, is still frame 23");
        assert_eq!(stamp(65_250), "1:05.25");
        assert_eq!(VideoPreview::empty().frame_rate(f32::NAN).frame_rate, 24.0);
    }

    #[test]
    fn a_frame_is_fitted_and_centered_in_the_stage() {
        let place = fitted(Rect::new(0.0, 0.0, 400.0, 100.0), 160.0, 90.0);
        assert!(
            (place.height() - 100.0).abs() < 0.01 && (place.x() - (400.0 - place.width()) / 2.0).abs() < 0.01
        );
    }
}
