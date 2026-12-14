//! Things along time, on tracks: the timeline of a video or audio editor, and of
//! anything else planned in milliseconds, minutes or hours, such as a work session or a day.

use std::cell::Cell;
use std::rc::Rc;

use ravenrs_core::{Border, CursorIcon, Insets, PathFill, Rect, Role};
use ravenrs_layout::{Align, Axis, Justify, LayoutStyle};
use ravenrs_style::{Semantic, TextStyle, Theme};

use crate::context::{BuildCx, Drag, DragPhase, NodeId, Paint, PaintCx, QuadPaint, Semantics};
use crate::{AnyView, Icon, IconName, ScrollView, Text, Tone, Tooltip, View, ViewExt, util};

const RULER_HEIGHT: f32 = 26.0;
const HANDLE: f32 = 8.0;
const MARKER: f32 = 10.0;
/// How thick the line of a mark on a track is.
const MARK_LINE: f32 = 2.0;
/// How wide a mark on a track is to the pointer, around its line.
const MARK_HIT: f32 = 10.0;
/// Labels on the ruler stay at least this far apart, in logical pixels.
const TICK_ROOM: f32 = 56.0;
/// The steps of the ruler below a second, for [`TimeUnit::Millis`].
const SUB_SECOND_STEPS: [u64; 4] = [100, 200, 250, 500];
/// The steps of the ruler, in milliseconds: from a second to six hours.
const TICK_STEPS: [u64; 15] = [
    1_000, 2_000, 5_000, 10_000, 15_000, 30_000, 60_000, 120_000, 300_000, 600_000, 900_000, 1_800_000,
    3_600_000, 7_200_000, 21_600_000,
];
/// The step when none of [`TICK_STEPS`] leaves room: twelve hours.
const LONGEST_TICK: u64 = 43_200_000;
/// The narrowest a second may be, in logical pixels: a day fits in about 43.
const MIN_PIXELS_PER_SECOND: f32 = 0.0005;
/// What [`Timeline::fit`] leaves free after the end, so the last block's border shows.
const FIT_END_ROOM: f32 = 6.0;
/// Space between a block and its label when the label sits outside it.
const OUTSIDE_GAP: f32 = 4.0;

/// How a [`Timeline`] writes time on its ruler and at its playhead. Blocks are always given in
/// milliseconds; the unit only chooses the steps of the ruler and how they read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum TimeUnit {
    /// Steps down to a tenth of a second, written `0:01.50`: audio and animation.
    Millis,
    /// Steps of seconds and minutes, written `2:05` (minutes and seconds): video.
    #[default]
    Seconds,
    /// Steps of minutes and hours, written `1:30` (hours and minutes): a session, a shift, a day.
    Minutes,
}

/// `ms` as the ruler writes it in `unit`, for a ruler that steps `step` milliseconds.
fn stamp(ms: u64, unit: TimeUnit, step: u64) -> String {
    match unit {
        TimeUnit::Minutes => {
            let minutes = ms / 60_000;
            format!("{}:{:02}", minutes / 60, minutes % 60)
        }
        TimeUnit::Millis if !step.is_multiple_of(1_000) => {
            let seconds = ms / 1_000;
            format!("{}:{:02}.{:02}", seconds / 60, seconds % 60, (ms % 1_000) / 10)
        }
        TimeUnit::Millis | TimeUnit::Seconds => {
            let seconds = ms / 1_000;
            format!("{}:{:02}", seconds / 60, seconds % 60)
        }
    }
}

/// The step of the ruler: the shortest the unit allows whose labels stay [`TICK_ROOM`] apart.
fn tick_step(unit: TimeUnit, pixels_per_second: f32) -> u64 {
    let wide_enough = |step: &u64| *step as f32 / 1_000.0 * pixels_per_second >= TICK_ROOM;
    let sub = if unit == TimeUnit::Millis { &SUB_SECOND_STEPS[..] } else { &[] };
    let least = if unit == TimeUnit::Minutes { 60_000 } else { 0 };
    sub.iter()
        .chain(&TICK_STEPS)
        .copied()
        .filter(|step| *step >= least)
        .find(wide_enough)
        .unwrap_or(LONGEST_TICK)
}

/// One block on a [`TimelineTrack`].
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct TimelineItem {
    id: u64,
    start_ms: u64,
    duration_ms: u64,
    label: String,
    tone: Tone,
    color: Option<Semantic>,
    selected: bool,
    movable: bool,
    trimmable: bool,
    planned: bool,
    progress: Option<f32>,
    tooltip: Option<String>,
    leading: Option<AnyView>,
}

impl std::fmt::Debug for TimelineItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TimelineItem")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("planned", &self.planned)
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl TimelineItem {
    /// A block known to the app as `id`, from `start_ms` for `duration_ms`.
    pub fn new(id: u64, start_ms: u64, duration_ms: u64, label: impl Into<String>) -> Self {
        Self {
            id,
            start_ms,
            duration_ms,
            label: label.into(),
            tone: Tone::Neutral,
            color: None,
            selected: false,
            movable: false,
            trimmable: false,
            planned: false,
            progress: None,
            tooltip: None,
            leading: None,
        }
    }

    /// Its color, among the five tones.
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    /// Its color, as any role of the theme, for colors the five tones do not have (such as
    /// `FocusRing` or `InkMuted`). It wins over [`tone`](Self::tone).
    pub fn color(mut self, color: Semantic) -> Self {
        self.color = Some(color);
        self
    }

    /// Marks it as the selected one.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// It can be dragged along its track.
    pub fn movable(mut self) -> Self {
        self.movable = true;
        self
    }

    /// Its ends can be dragged.
    pub fn trimmable(mut self) -> Self {
        self.trimmable = true;
        self
    }

    /// Only planned, not done: drawn as a dashed outline with no fill, and screen readers
    /// hear "planned" after its name. For what is expected to happen, such as the steps still
    /// ahead of a session at their average length.
    pub fn planned(mut self) -> Self {
        self.planned = true;
        self
    }

    /// How much of it is done, from 0 to 1: that part fills in more strongly, and screen
    /// readers hear the percentage. A value that is not a number shows no progress.
    pub fn progress(mut self, fraction: f32) -> Self {
        self.progress = fraction.is_finite().then(|| fraction.clamp(0.0, 1.0));
        self
    }

    /// A text shown while the pointer is over it, such as the whole name and the times, and
    /// heard by screen readers after its name.
    pub fn tooltip(mut self, text: impl Into<String>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    /// Something before its label, such as a thumbnail.
    pub fn leading(mut self, view: impl View + 'static) -> Self {
        self.leading = Some(Box::new(view));
        self
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose(part = "part1"))]
impl TimelineItem {
    fn tint(&self, theme: &Theme) -> ravenrs_core::Color {
        self.color.map_or_else(|| self.tone.color(theme), |role| theme.color(role))
    }

    fn end_ms(&self) -> u64 {
        self.start_ms.saturating_add(self.duration_ms)
    }
}

/// A row of a [`Timeline`].
#[derive(Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct TimelineTrack {
    label: String,
    height: f32,
    items: Vec<TimelineItem>,
    icon: Option<(IconName, Tone)>,
    marks: Vec<TimelineMarker>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl TimelineTrack {
    /// A track named `label`, `height` logical pixels tall.
    pub fn new(label: impl Into<String>, height: f32, items: Vec<TimelineItem>) -> Self {
        Self { label: label.into(), height, items, icon: None, marks: Vec::new() }
    }

    /// An icon before its name, in the color of `tone`: what the row is, or how it is doing.
    pub fn icon(mut self, icon: IconName, tone: Tone) -> Self {
        self.icon = Some((icon, tone));
        self
    }

    /// Moments with no length on this track, each a thin line at its exact time with its title in
    /// a tooltip, such as the click of each change of slide. A click on one moves the playhead
    /// there, as a marker of the ruler does. The blocks of the track are drawn as before.
    pub fn marks(mut self, marks: Vec<TimelineMarker>) -> Self {
        self.marks = marks;
        self
    }
}

/// A stretch of time shaded behind the tracks of a [`Timeline`], such as working hours, a
/// break, or what has already passed.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct TimelineRange {
    /// Where it starts.
    pub from_ms: u64,
    /// Where it ends.
    pub to_ms: u64,
    /// Its color, faint behind the blocks and solid as a strip under the ruler.
    pub tone: Tone,
    /// What it is, for screen readers.
    pub title: String,
}

/// A named moment: on the ruler of a [`Timeline`], or on one of its tracks with
/// [`TimelineTrack::marks`].
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct TimelineMarker {
    /// When.
    pub at_ms: u64,
    /// Its name.
    pub title: String,
}

/// What someone did to a block, for the app to apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum TimelineEdit {
    /// A drag began on this block: the moves that follow are one gesture.
    Began {
        /// The block.
        id: u64,
    },
    /// A block should now start here.
    Moved {
        /// The block.
        id: u64,
        /// Its new start.
        start_ms: u64,
    },
    /// A block's start moved by this much.
    TrimmedStart {
        /// The block.
        id: u64,
        /// How much, negative for earlier.
        by_ms: i64,
    },
    /// A block's end moved by this much.
    TrimmedEnd {
        /// The block.
        id: u64,
        /// How much, negative for earlier.
        by_ms: i64,
    },
}

/// Things along time, on named tracks, under a ruler with markers and a playhead.
///
/// It holds nothing: the app gives it what is there and where the playhead is,
/// and gets back what people do. Blocks are buttons, so they work with the
/// keyboard. Dragging the ruler moves the playhead, dragging a
/// [movable](TimelineItem::movable) block moves it, and the ends of a
/// [trimmable](TimelineItem::trimmable) one change its length.
///
/// It is made for a video editor by default (seconds, scrolling sideways), and serves time in
/// minutes and hours too: [`unit`](Self::unit) chooses how the ruler reads, and
/// [`fit`](Self::fit) puts the whole span in the width it gets, without scrolling. A block too
/// short for its label shows the label beside it, where there is room.
///
/// ```
/// use ravenrs_widgets::{Timeline, TimelineItem, TimelineTrack, Tone};
///
/// let timeline = Timeline::new(vec![
///     TimelineTrack::new("Notes", 34.0, vec![TimelineItem::new(1, 2_000, 3_000, "Callout").movable()]),
///     TimelineTrack::new("Film", 56.0, vec![TimelineItem::new(2, 0, 10_000, "Take 1").tone(Tone::Accent)]),
/// ])
/// .position_ms(4_000)
/// .on_seek(|ms| println!("{ms}"));
/// ```
///
/// A work session of an hour, in the width of a panel:
///
/// ```
/// use ravenrs_widgets::{TimeUnit, Timeline, TimelineItem, TimelineTrack, Tone};
///
/// const MIN: u64 = 60_000;
/// let session = Timeline::new(vec![
///     TimelineTrack::new("Read the issue", 30.0, vec![TimelineItem::new(1, 0, 12 * MIN, "12 min").tone(Tone::Success)]),
///     TimelineTrack::new("Write the code", 30.0, vec![TimelineItem::new(2, 12 * MIN, 30 * MIN, "30 min").progress(0.6)]),
///     TimelineTrack::new("Open the PR", 30.0, vec![TimelineItem::new(3, 42 * MIN, 8 * MIN, "~8 min").planned()]),
/// ])
/// .unit(TimeUnit::Minutes)
/// .fit()
/// .grid(true)
/// .position_ms(30 * MIN)
/// .playhead_label(true);
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Timeline {
    tracks: Vec<TimelineTrack>,
    markers: Vec<TimelineMarker>,
    ranges: Vec<TimelineRange>,
    position_ms: u64,
    pixels_per_second: f32,
    heads_width: f32,
    unit: TimeUnit,
    fit: bool,
    until_ms: Option<u64>,
    grid: bool,
    striped: bool,
    playhead: bool,
    playhead_label: bool,
    on_seek: Option<Rc<dyn Fn(u64)>>,
    on_select: Option<Rc<dyn Fn(u64)>>,
    on_edit: Option<Rc<dyn Fn(TimelineEdit)>>,
}

impl std::fmt::Debug for Timeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Timeline").field("tracks", &self.tracks).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Timeline {
    /// A timeline of these tracks, top to bottom.
    pub fn new(tracks: Vec<TimelineTrack>) -> Self {
        Self {
            tracks,
            markers: Vec::new(),
            ranges: Vec::new(),
            position_ms: 0,
            pixels_per_second: 28.0,
            heads_width: 112.0,
            unit: TimeUnit::Seconds,
            fit: false,
            until_ms: None,
            grid: false,
            striped: false,
            playhead: true,
            playhead_label: false,
            on_seek: None,
            on_select: None,
            on_edit: None,
        }
    }

    /// The named moments on its ruler.
    pub fn markers(mut self, markers: Vec<TimelineMarker>) -> Self {
        self.markers = markers;
        self
    }

    /// Stretches of time shaded behind the tracks, such as working hours or what has passed.
    pub fn ranges(mut self, ranges: Vec<TimelineRange>) -> Self {
        self.ranges = ranges;
        self
    }

    /// Where the playhead is.
    pub fn position_ms(mut self, ms: u64) -> Self {
        self.position_ms = ms;
        self
    }

    /// How wide a second is, in logical pixels (28 by default). Less than one is fine, for
    /// minutes and hours; zero, a negative number or one that is not a number takes the
    /// narrowest there is. [`fit`](Self::fit) overrides it.
    pub fn pixels_per_second(mut self, pixels: f32) -> Self {
        self.pixels_per_second =
            if pixels.is_finite() { pixels.max(MIN_PIXELS_PER_SECOND) } else { MIN_PIXELS_PER_SECOND };
        self
    }

    /// The width of the column of track names (112 by default). A name wider than it is cut
    /// with `…`, and shows whole in a tooltip and to screen readers.
    pub fn heads_width(mut self, width: f32) -> Self {
        self.heads_width = width;
        self
    }

    /// How the ruler and the playhead write time: `m:ss` by default, `h:mm` with
    /// [`TimeUnit::Minutes`], down to hundredths with [`TimeUnit::Millis`].
    pub fn unit(mut self, unit: TimeUnit) -> Self {
        self.unit = unit;
        self
    }

    /// Fits everything from the start to the end in the width it gets, without scrolling: the
    /// end is the last block, the playhead, or [`until_ms`](Self::until_ms), whichever is later.
    pub fn fit(mut self) -> Self {
        self.fit = true;
        self
    }

    /// Shows time at least until here, even with no block that far, such as the planned end of
    /// a session.
    pub fn until_ms(mut self, ms: u64) -> Self {
        self.until_ms = Some(ms);
        self
    }

    /// Faint vertical lines at each step of the ruler, across the tracks.
    pub fn grid(mut self, grid: bool) -> Self {
        self.grid = grid;
        self
    }

    /// Every other track on a faint band, for long lists of rows.
    pub fn striped(mut self, striped: bool) -> Self {
        self.striped = striped;
        self
    }

    /// Whether the playhead shows (it does by default).
    pub fn playhead(mut self, show: bool) -> Self {
        self.playhead = show;
        self
    }

    /// The time at the playhead, on the ruler, written in the [`unit`](Self::unit).
    pub fn playhead_label(mut self, show: bool) -> Self {
        self.playhead_label = show;
        self
    }

    /// Runs when someone moves the playhead.
    pub fn on_seek(mut self, handler: impl Fn(u64) + 'static) -> Self {
        self.on_seek = Some(Rc::new(handler));
        self
    }

    /// Runs when someone selects a block.
    pub fn on_select(mut self, handler: impl Fn(u64) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    /// Runs when someone moves or trims a block.
    pub fn on_edit(mut self, handler: impl Fn(TimelineEdit) + 'static) -> Self {
        self.on_edit = Some(Rc::new(handler));
        self
    }

    /// The whole height: the ruler and every track.
    pub fn total_height(&self) -> f32 {
        RULER_HEIGHT + self.tracks.iter().map(|track| track.height).sum::<f32>()
    }

    fn end_ms(&self) -> u64 {
        let blocks = self.tracks.iter().flat_map(|track| &track.items).map(TimelineItem::end_ms);
        let marks = self.tracks.iter().flat_map(|track| &track.marks).map(|mark| mark.at_ms);
        blocks.chain(marks).max().unwrap_or(0)
    }

    /// Where [`fit`](Self::fit) ends: the last block, the playhead or `until_ms`.
    fn span_ms(&self) -> u64 {
        self.end_ms().max(self.position_ms).max(self.until_ms.unwrap_or(0)).max(1)
    }
}

/// The column of track names.
struct Heads<'a>(&'a Timeline);

impl View for Heads<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let attrs = util::attrs(&theme, TextStyle::Callout, None);
        let mut children = vec![cx.container(
            LayoutStyle { height: Some(RULER_HEIGHT), ..LayoutStyle::stack(Axis::Vertical) },
            &[],
            Paint::None,
        )];
        for track in &self.0.tracks {
            let icon_room = track.icon.map_or(0.0, |_| 16.0 + theme.spacing.s2);
            let room = self.0.heads_width - theme.spacing.s3 * 2.0 - icon_room;
            let text = Text::new(track.label.clone()).style(TextStyle::Callout).truncate().grow(1.0);
            // A cut name shows whole under the pointer.
            let label = if cx.measure_text(&track.label, &attrs).width > room {
                cx.child(&Tooltip::new(text, track.label.clone()).open_delay(0.4))
            } else {
                cx.child(&text)
            };
            let mut row = Vec::new();
            if let Some((icon, tone)) = track.icon {
                let icon = cx.child(&Icon::new(icon).size(16.0).color(tone.color(&theme)));
                cx.semantics(icon, Semantics::hidden());
                row.push(icon);
            }
            row.push(label);
            let line = cx.container(
                LayoutStyle {
                    spacing: theme.spacing.s2,
                    align: Align::Center,
                    min_width: Some(0.0),
                    ..LayoutStyle::stack(Axis::Horizontal)
                },
                &row,
                Paint::None,
            );
            children.push(cx.container(
                LayoutStyle {
                    height: Some(track.height),
                    padding: Insets::symmetric(0.0, theme.spacing.s3),
                    justify: Justify::Center,
                    align: Align::Stretch,
                    overflow_hidden: true,
                    ..LayoutStyle::stack(Axis::Vertical)
                },
                &[line],
                Paint::None,
            ));
        }
        cx.container(
            LayoutStyle { width: Some(self.0.heads_width), ..LayoutStyle::stack(Axis::Vertical) },
            &children,
            Paint::None,
        )
    }
}

/// One end of a block.
struct Handle {
    x: f32,
    height: f32,
    id: u64,
    at_start: bool,
    per_ms: f32,
    on_edit: Rc<dyn Fn(TimelineEdit)>,
}

impl View for Handle {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let node = cx.container(
            LayoutStyle {
                absolute: Some((self.x, 0.0)),
                width: Some(HANDLE),
                height: Some(self.height),
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &[],
            Paint::None,
        );
        let (id, at_start, per_ms, on_edit) = (self.id, self.at_start, self.per_ms, self.on_edit.clone());
        let last = cx.use_state(|| Rc::new(Cell::new(0.0_f32))).get();
        cx.on_drag(
            node,
            Rc::new(move |drag: Drag| {
                if drag.phase == DragPhase::Start {
                    last.set(drag.position.x);
                    on_edit(TimelineEdit::Began { id });
                    return;
                }
                let by_ms = ((drag.position.x - last.get()) / per_ms) as i64;
                if by_ms != 0 {
                    // Only what was used: the fractions stay for the next move.
                    last.set(last.get() + by_ms as f32 * per_ms);
                    on_edit(if at_start {
                        TimelineEdit::TrimmedStart { id, by_ms }
                    } else {
                        TimelineEdit::TrimmedEnd { id, by_ms }
                    });
                }
            }),
        );
        cx.cursor(node, CursorIcon::ColResize);
        cx.semantics(node, Semantics::hidden());
        node
    }
}

/// A marker on the ruler, which moves the playhead to it when the app listens.
struct Marker<'a> {
    marker: &'a TimelineMarker,
    per_ms: f32,
    on_seek: Option<Rc<dyn Fn(u64)>>,
}

impl View for Marker<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let marker = self.marker;
        let node = cx.container(
            LayoutStyle {
                absolute: Some((
                    marker.at_ms as f32 * self.per_ms - MARKER / 2.0,
                    RULER_HEIGHT - MARKER / 2.0,
                )),
                width: Some(MARKER),
                height: Some(MARKER),
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &[],
            Paint::Quad(QuadPaint {
                corner_radius: MARKER / 2.0,
                ..QuadPaint::new(theme.color(Semantic::Warning))
            }),
        );
        cx.semantics(node, Semantics::new(Role::Button).name(marker.title.clone()));
        if let Some(seek) = self.on_seek.clone() {
            let at = marker.at_ms;
            cx.on_click(node, Rc::new(move || seek(at)));
            cx.focusable(node, MARKER / 2.0);
            cx.cursor(node, CursorIcon::Pointer);
        }
        node
    }
}

/// A block.
struct Block<'a> {
    item: &'a TimelineItem,
    frame: Rect,
    per_ms: f32,
    /// Whether it sits where `frame` says (false inside a tooltip, which is placed for it).
    placed: bool,
    /// Whether its label is inside it (false when it shows beside it).
    label_inside: bool,
    on_select: Option<Rc<dyn Fn(u64)>>,
    on_edit: Option<Rc<dyn Fn(TimelineEdit)>>,
}

impl View for Block<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let item = self.item;
        let tint = item.tint(&theme);
        let (width, height) = (self.frame.width().max(4.0), self.frame.height());
        let mut children = Vec::new();
        if let (Some(done), false) = (item.progress, item.planned) {
            children.push(cx.container(
                LayoutStyle {
                    absolute: Some((0.0, 0.0)),
                    width: Some(width * done),
                    height: Some(height),
                    ..LayoutStyle::leaf()
                },
                &[],
                Paint::Quad(QuadPaint::new(tint.faded(0.3))),
            ));
        }
        let mut row = Vec::new();
        if let Some(leading) = &item.leading {
            row.push(cx.child(leading));
        }
        if self.label_inside {
            row.push(cx.child(&Text::new(item.label.clone()).style(TextStyle::Caption).truncate().grow(1.0)));
        }
        children.push(cx.container(
            LayoutStyle {
                spacing: theme.spacing.s2,
                padding: Insets::symmetric(0.0, HANDLE + 2.0),
                align: Align::Center,
                height: Some(height),
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &row,
            Paint::None,
        ));
        if let (true, Some(on_edit)) = (item.trimmable, &self.on_edit) {
            let handle = |x: f32, at_start: bool| Handle {
                x,
                height,
                id: item.id,
                at_start,
                per_ms: self.per_ms,
                on_edit: on_edit.clone(),
            };
            children.push(cx.child(&handle(0.0, true)));
            children.push(cx.child(&handle((width - HANDLE).max(0.0), false)));
        }
        let edge = if item.selected { theme.color(Semantic::FocusRing) } else { tint };
        let stroke = if item.selected { 2.0 } else { 1.0 };
        let paint = if item.planned {
            let radius = theme.radii.sm;
            Paint::Rich(Rc::new(move |frame: Rect, paint: &mut PaintCx<'_>| {
                let outline = util::dashed_outline(frame, radius, stroke, 4.0, 3.0);
                paint.scene.push_path(PathFill::solid(outline, edge));
            }))
        } else {
            Paint::Quad(QuadPaint {
                fill: tint.faded(if item.selected { 0.34 } else { 0.18 }).into(),
                corner_radius: theme.radii.sm,
                border: Some(Border { width: stroke, color: edge }),
                shadow: None,
            })
        };
        let node = cx.container(
            LayoutStyle {
                absolute: self.placed.then_some((self.frame.x(), self.frame.y())),
                width: Some(width),
                height: Some(height),
                overflow_hidden: true,
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &children,
            paint,
        );
        cx.clip(node);
        // Found by its id, wherever the timeline has it.
        cx.test_id(node, &format!("item:{}", item.id));
        let mut semantics = Semantics::new(Role::Button).name(item.label.clone());
        if item.selected {
            semantics = semantics.selected(true);
        }
        if item.planned {
            semantics = semantics.value(cx.labels().timeline_planned.clone());
        } else if let Some(done) = item.progress {
            semantics = semantics.value(format!("{}%", (done * 100.0).round()));
        }
        if let Some(tip) = &item.tooltip {
            semantics = semantics.description(tip.clone());
        }
        cx.semantics(node, semantics);
        if let Some(select) = &self.on_select {
            let (select, id) = (select.clone(), item.id);
            cx.on_click(node, Rc::new(move || select(id)));
            cx.focusable(node, theme.radii.sm);
            cx.cursor(node, CursorIcon::Pointer);
        }
        if let (true, Some(on_edit)) = (item.movable, self.on_edit.clone()) {
            let (id, per_ms) = (item.id, self.per_ms);
            let grab = cx.use_state(|| Rc::new(Cell::new(0.0_f32))).get();
            cx.on_drag(
                node,
                Rc::new(move |drag: Drag| {
                    if drag.phase == DragPhase::Start {
                        grab.set(drag.position.x - drag.frame.x());
                        on_edit(TimelineEdit::Began { id });
                        return;
                    }
                    let x = (drag.position.x - grab.get() - drag.container.x()).max(0.0);
                    on_edit(TimelineEdit::Moved { id, start_ms: (x / per_ms) as u64 });
                }),
            );
        }
        node
    }
}

/// A moment on a track: a thin line at its time, wider to the pointer, with its title in a tooltip.
struct Mark<'a> {
    mark: &'a TimelineMarker,
    height: f32,
    on_seek: Option<Rc<dyn Fn(u64)>>,
}

impl View for Mark<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let hovered = cx.is_hovered();
        let ink = theme.color(Semantic::Ink).faded(if hovered { 0.95 } else { 0.7 });
        let line = cx.container(
            LayoutStyle {
                absolute: Some(((MARK_HIT - MARK_LINE) / 2.0, 0.0)),
                width: Some(MARK_LINE),
                height: Some(self.height),
                ..LayoutStyle::leaf()
            },
            &[],
            Paint::Quad(QuadPaint { corner_radius: MARK_LINE / 2.0, ..QuadPaint::new(ink) }),
        );
        cx.semantics(line, Semantics::hidden());
        let node = cx.container(
            LayoutStyle {
                width: Some(MARK_HIT),
                height: Some(self.height),
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &[line],
            Paint::None,
        );
        cx.test_id(node, &format!("mark:{}", self.mark.at_ms));
        cx.semantics(node, Semantics::new(Role::Button).name(self.mark.title.clone()));
        if let Some(seek) = self.on_seek.clone() {
            let at = self.mark.at_ms;
            cx.on_click(node, Rc::new(move || seek(at)));
            cx.focusable(node, MARK_HIT / 2.0);
            cx.cursor(node, CursorIcon::Pointer);
        }
        node
    }
}

/// A plain box at `(x, y)`, for lines and bands.
fn band(cx: &mut BuildCx<'_>, frame: Rect, color: ravenrs_core::Color) -> NodeId {
    let node = cx.container(
        LayoutStyle {
            absolute: Some((frame.x(), frame.y())),
            width: Some(frame.width()),
            height: Some(frame.height()),
            ..LayoutStyle::leaf()
        },
        &[],
        Paint::Quad(QuadPaint::new(color)),
    );
    cx.semantics(node, Semantics::hidden());
    node
}

/// A text at `(x, y)` that screen readers skip: what they hear is said elsewhere.
fn note(cx: &mut BuildCx<'_>, text: Text, x: f32, y: f32) -> NodeId {
    let label = cx.child(&text);
    cx.semantics(label, Semantics::hidden());
    cx.container(
        LayoutStyle { absolute: Some((x, y)), ..LayoutStyle::stack(Axis::Vertical) },
        &[label],
        Paint::None,
    )
}

/// The ruler, the rows and the playhead, wider than the view when they have to be.
struct Rows<'a> {
    timeline: &'a Timeline,
    pixels_per_second: f32,
    /// The width to fill exactly, with [`Timeline::fit`].
    fit_width: Option<f32>,
}

impl View for Rows<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let timeline = self.timeline;
        let unit = timeline.unit;
        let pps = self.pixels_per_second;
        let per_ms = pps / 1000.0;
        let width = match self.fit_width {
            Some(width) => width,
            None => (timeline.end_ms() as f32 * per_ms + 200.0).max(cx.viewport().width),
        };
        let height = timeline.total_height();
        let ruler_attrs = util::attrs(&theme, TextStyle::Callout, None);
        let caption_attrs = util::attrs(&theme, TextStyle::Caption, None);
        let mut children = Vec::new();

        // The shaded stretches, behind everything.
        for range in &timeline.ranges {
            let (from, to) = (range.from_ms.min(range.to_ms), range.from_ms.max(range.to_ms));
            let (x, w) = (from as f32 * per_ms, (to - from) as f32 * per_ms);
            let tint = range.tone.color(&theme);
            children.push(band(cx, Rect::new(x, RULER_HEIGHT, w, height - RULER_HEIGHT), tint.faded(0.1)));
            let strip = band(cx, Rect::new(x, RULER_HEIGHT - 3.0, w, 3.0), tint.faded(0.7));
            if !range.title.is_empty() {
                cx.semantics(strip, Semantics::new(Role::Label).name(range.title.clone()));
            }
            children.push(strip);
        }

        // Every other track on a faint band.
        if timeline.striped {
            let mut y = RULER_HEIGHT;
            for (index, track) in timeline.tracks.iter().enumerate() {
                if index % 2 == 1 {
                    let ink = theme.color(Semantic::Ink).faded(0.035);
                    children.push(band(cx, Rect::new(0.0, y, width, track.height), ink));
                }
                y += track.height;
            }
        }

        // The ruler, under the blocks so that blocks and marks take their clicks.
        let every = tick_step(unit, pps);
        let mut ticks = Vec::new();
        let mut grid = Vec::new();
        let mut ms = 0_u64;
        let last = if self.fit_width.is_some() { width + 0.5 } else { width - 0.5 };
        while (ms as f32 * per_ms) <= last {
            let x = ms as f32 * per_ms;
            let text = stamp(ms, unit, every);
            let text_width = cx.measure_text(&text, &ruler_attrs).width.ceil();
            // Fitted, a label sits over its step and inside the edges; scrolling, after it.
            let at = if self.fit_width.is_some() {
                (x - text_width / 2.0).clamp(0.0, (width - text_width).max(0.0))
            } else {
                x + 4.0
            };
            let label = Text::new(text).style(TextStyle::Callout).foreground(Semantic::InkMuted);
            ticks.push(note(cx, label, at, 4.0));
            if timeline.grid && ms > 0 {
                let line = theme.color(Semantic::Border).faded(0.6);
                grid.push(band(
                    cx,
                    Rect::new(x.min(width - 1.0), RULER_HEIGHT, 1.0, height - RULER_HEIGHT),
                    line,
                ));
            }
            ms += every;
        }
        let ruler = cx.container(
            LayoutStyle {
                absolute: Some((0.0, 0.0)),
                width: Some(width),
                height: Some(RULER_HEIGHT),
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &ticks,
            Paint::None,
        );
        if let Some(seek) = timeline.on_seek.clone() {
            cx.on_drag(
                ruler,
                Rc::new(move |drag: Drag| {
                    let x = (drag.position.x - drag.frame.x()).max(0.0);
                    seek((x / per_ms) as u64);
                }),
            );
            cx.cursor(ruler, CursorIcon::Pointer);
        }
        children.push(ruler);
        children.extend(grid);

        let mut y = RULER_HEIGHT;
        for track in &timeline.tracks {
            children.push(band(cx, Rect::new(0.0, y, width, 1.0), theme.color(Semantic::Border)));
            let mut order: Vec<&TimelineItem> = track.items.iter().collect();
            order.sort_by_key(|item| item.start_ms);
            for (index, item) in order.iter().enumerate() {
                let frame = Rect::new(
                    item.start_ms as f32 * per_ms,
                    y + 4.0,
                    item.duration_ms as f32 * per_ms - 2.0,
                    track.height - 8.0,
                );
                // A label that does not fit goes beside the block, after it or before it,
                // where the track has room; with none, it stays inside, cut.
                let label = cx.measure_text(&item.label, &caption_attrs);
                let needs = label.width + (HANDLE + 2.0) * 2.0;
                let mut label_inside = true;
                if item.leading.is_none() && !item.label.is_empty() && frame.width().max(4.0) < needs {
                    let next = order.get(index + 1).map_or(width, |n| n.start_ms as f32 * per_ms);
                    let previous = index.checked_sub(1).map_or(0.0, |p| order[p].end_ms() as f32 * per_ms);
                    let after = next - frame.max_x() - OUTSIDE_GAP * 2.0;
                    let before = frame.x() - previous - OUTSIDE_GAP * 2.0;
                    let ty = y + (track.height - label.height) / 2.0;
                    let text = || {
                        Text::new(item.label.clone()).style(TextStyle::Caption).foreground(item.tint(&theme))
                    };
                    if label.width <= after {
                        children.push(note(cx, text(), frame.max_x() + OUTSIDE_GAP, ty));
                        label_inside = false;
                    } else if label.width <= before {
                        children.push(note(cx, text(), frame.x() - OUTSIDE_GAP - label.width, ty));
                        label_inside = false;
                    }
                }
                let block = |placed: bool| Block {
                    item,
                    frame,
                    per_ms,
                    placed,
                    label_inside,
                    on_select: timeline.on_select.clone(),
                    on_edit: timeline.on_edit.clone(),
                };
                match &item.tooltip {
                    None => children.push(cx.child(&block(true))),
                    Some(tip) => {
                        let tipped = cx.child(&Tooltip::new(block(false), tip.clone()).open_delay(0.3));
                        children.push(cx.container(
                            LayoutStyle {
                                absolute: Some((frame.x(), frame.y())),
                                ..LayoutStyle::stack(Axis::Vertical)
                            },
                            &[tipped],
                            Paint::None,
                        ));
                    }
                }
            }
            // The moments of the track, over its blocks so that each takes its own pointer.
            for mark in &track.marks {
                let x = mark.at_ms as f32 * per_ms - MARK_HIT / 2.0;
                let view = Mark { mark, height: track.height - 8.0, on_seek: timeline.on_seek.clone() };
                let tipped = cx.child(&Tooltip::new(view, mark.title.clone()).open_delay(0.3));
                children.push(cx.container(
                    LayoutStyle { absolute: Some((x, y + 4.0)), ..LayoutStyle::stack(Axis::Vertical) },
                    &[tipped],
                    Paint::None,
                ));
            }
            y += track.height;
        }

        // Each marker is a view of its own, so each has a focus of its own and Tab walks them in
        // turn; containers made in this loop would all share the identity of the rows.
        for marker in &timeline.markers {
            children.push(cx.child(&Marker { marker, per_ms, on_seek: timeline.on_seek.clone() }));
        }

        // The playhead, with the time where it can be read.
        if timeline.playhead {
            let x = timeline.position_ms as f32 * per_ms;
            let danger = theme.color(Semantic::Danger);
            children.push(band(cx, Rect::new(x - 1.0, 0.0, 2.0, height), danger));
            if timeline.playhead_label {
                let text =
                    stamp(timeline.position_ms, unit, if unit == TimeUnit::Millis { 10 } else { 1_000 });
                let size = cx.measure_text(&text, &caption_attrs);
                let pad = theme.spacing.s1 + 2.0;
                let (w, h) = (size.width.ceil() + pad * 2.0, size.height.ceil() + 2.0);
                let left = (x - w / 2.0).clamp(0.0, (width - w).max(0.0));
                let label = Text::new(text.clone()).style(TextStyle::Caption).foreground(Semantic::OnAccent);
                let label = cx.child(&label);
                let pill = cx.container(
                    LayoutStyle {
                        absolute: Some((left, (RULER_HEIGHT - h) / 2.0)),
                        width: Some(w),
                        height: Some(h),
                        align: Align::Center,
                        justify: Justify::Center,
                        ..LayoutStyle::stack(Axis::Vertical)
                    },
                    &[label],
                    Paint::Quad(QuadPaint { corner_radius: h / 2.0, ..QuadPaint::new(danger) }),
                );
                cx.semantics(pill, Semantics::new(Role::Label).name(text));
                children.push(pill);
            }
        }

        cx.container(
            LayoutStyle { width: Some(width), height: Some(height), ..LayoutStyle::stack(Axis::Vertical) },
            &children,
            Paint::None,
        )
    }
}

impl View for Timeline {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let heads = cx.child(&Heads(self));
        let rows = if self.fit {
            // The room it got last time, less the names; the window's until the first layout.
            let whole = cx.scroll_viewport().map_or(cx.viewport().width, |size| size.width);
            let room = (whole - self.heads_width).max(1.0);
            let pixels = ((room - FIT_END_ROOM).max(1.0) / (self.span_ms() as f32 / 1_000.0))
                .max(MIN_PIXELS_PER_SECOND);
            let inner = cx.child(&Rows { timeline: self, pixels_per_second: pixels, fit_width: Some(room) });
            cx.container(
                LayoutStyle {
                    grow: 1.0,
                    min_width: Some(0.0),
                    overflow_hidden: true,
                    ..LayoutStyle::stack(Axis::Vertical)
                },
                &[inner],
                Paint::None,
            )
        } else {
            let rows = Rows { timeline: self, pixels_per_second: self.pixels_per_second, fit_width: None };
            cx.child(&ScrollView::new((rows,)).horizontal().grow(1.0))
        };
        let node = cx.container(
            LayoutStyle {
                align: Align::Stretch,
                align_self: Some(Align::Stretch),
                height: Some(self.total_height()),
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &[heads, rows],
            Paint::None,
        );
        if self.fit {
            cx.report_frame(node);
        }
        cx.semantics(node, Semantics::new(Role::Group));
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ruler_reads_hours_and_minutes_in_minutes() {
        assert_eq!(stamp(0, TimeUnit::Minutes, 900_000), "0:00");
        assert_eq!(stamp(45 * 60_000, TimeUnit::Minutes, 900_000), "0:45");
        assert_eq!(stamp(95 * 60_000, TimeUnit::Minutes, 900_000), "1:35");
        assert_eq!(stamp(125_000, TimeUnit::Seconds, 1_000), "2:05");
        assert_eq!(stamp(1_500, TimeUnit::Millis, 500), "0:01.50");
        assert_eq!(stamp(2_000, TimeUnit::Millis, 1_000), "0:02");
    }

    #[test]
    fn steps_follow_the_unit_and_the_scale() {
        // As before for video: at 28 pixels a second, two seconds are the 56 a label needs.
        assert_eq!(tick_step(TimeUnit::Seconds, 28.0), 2_000);
        assert_eq!(tick_step(TimeUnit::Seconds, 20.0), 5_000);
        // An hour in 280 pixels steps by fifteen minutes.
        assert_eq!(tick_step(TimeUnit::Minutes, 280.0 / 3_600.0), 900_000);
        // Minutes never step by less than a minute, millis go below a second.
        assert_eq!(tick_step(TimeUnit::Minutes, 1_000.0), 60_000);
        assert_eq!(tick_step(TimeUnit::Millis, 600.0), 100);
        // Narrower than anything: twelve hours.
        assert_eq!(tick_step(TimeUnit::Seconds, MIN_PIXELS_PER_SECOND), LONGEST_TICK);
    }

    #[test]
    fn any_scale_is_taken_without_panic() {
        let at = |pixels: f32| Timeline::new(Vec::new()).pixels_per_second(pixels).pixels_per_second;
        assert!((at(0.1) - 0.1).abs() < f32::EPSILON);
        for odd in [0.0, -3.0, f32::NAN, f32::NEG_INFINITY] {
            assert_eq!(at(odd), MIN_PIXELS_PER_SECOND);
        }
    }
}
