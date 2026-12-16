//! Straight guides drawn over a picture, as the upright and the level of a perspective
//! correction: made with a drag, moved by their ends, removed with Delete. They tell the lines in
//! the units of the picture and straighten nothing: whoever develops the picture does.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use ravenrs_core::{Color, CursorIcon, ImageData, ImageQuad, Key, Point, Quad, Rect, Role};
use ravenrs_reactive::{Binding, Observer};

use super::overlays::{ContentMap, ContentSpace, OverlayBox, gesture_paint, overlay_builders, picture_inks};
use crate::View;
use crate::context::{BuildCx, DragPhase, NodeId, Semantics};
use crate::util::stroke_outline;

/// How near, in logical pixels, the pointer must be to take an end or a line.
const GRAB: f32 = 9.0;
/// How far a drag must go, in logical pixels, before it draws a new guide.
const CREATE_AFTER: f32 = 4.0;
/// The size of the loupe, in logical pixels, and how much larger it shows.
const LOUPE: f32 = 92.0;
const LOUPE_ZOOM: f32 = 3.0;

/// One guide: a straight line between two points of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct GuideLine {
    /// One end.
    pub start: Point,
    /// The other end.
    pub end: Point,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl GuideLine {
    /// A guide from `start` to `end`.
    pub fn new(start: Point, end: Point) -> Self {
        Self { start, end }
    }

    /// How far it leans from upright or from level, whichever is nearer, in degrees: what a
    /// perspective correction would undo.
    pub fn lean(&self) -> f32 {
        let degrees = (self.end.y - self.start.y).atan2(self.end.x - self.start.x).to_degrees();
        let from_level = ((degrees + 90.0).rem_euclid(180.0)) - 90.0;
        let from_upright = ((degrees).rem_euclid(180.0)) - 90.0;
        if from_level.abs() <= from_upright.abs() { from_level } else { from_upright }
    }
}

/// What a press takes hold of: an end of a guide, a guide whole, or nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    None,
    Start(usize),
    End(usize),
    Whole(usize),
}

fn distance(a: Point, b: Point) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// How far `at` is from the segment between `a` and `b`.
fn off_segment(at: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length = dx * dx + dy * dy;
    if length <= f32::EPSILON {
        return distance(at, a);
    }
    let t = (((at.x - a.x) * dx + (at.y - a.y) * dy) / length).clamp(0.0, 1.0);
    distance(at, Point::new(a.x + t * dx, a.y + t * dy))
}

fn part_at(lines: &[GuideLine], map: &ContentMap, at: Point) -> Part {
    // The newest is on top.
    for (i, line) in lines.iter().enumerate().rev() {
        let (a, b) = (map.screen(line.start), map.screen(line.end));
        if distance(at, a) <= GRAB {
            return Part::Start(i);
        }
        if distance(at, b) <= GRAB {
            return Part::End(i);
        }
    }
    for (i, line) in lines.iter().enumerate().rev() {
        if off_segment(at, map.screen(line.start), map.screen(line.end)) <= GRAB / 2.0 {
            return Part::Whole(i);
        }
    }
    Part::None
}

/// Straight guides over a picture, bound to the lines in the units of the
/// [space](Self::space). A drag on empty ground draws a new one, up to the [most](Self::max)
/// (4 by default); a drag on an end moves that end, and one on the line moves it whole. The
/// guide last taken is chosen: Delete removes it, the arrows move it a pixel at a time (ten with
/// Shift) and Escape lets it go.
///
/// With a [loupe](Self::loupe), the picture shows larger next to the end being dragged, to put
/// it exactly on an edge.
///
/// ```
/// use ravenrs_core::Size;
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{ContentSpace, GuideLine, GuideLines};
///
/// let guides = State::new(Vec::<GuideLine>::new());
/// let lines = GuideLines::new(guides.binding())
///     .max(4)
///     .on_change(|lines| println!("{} guides", lines.len()))
///     .space(ContentSpace::Fit(Size::new(6000.0, 4000.0)))
///     .size(600.0, 400.0);
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct GuideLines {
    lines: Binding<Vec<GuideLine>>,
    max: usize,
    frame: OverlayBox,
    loupe: Option<ImageData>,
    on_change: Option<Rc<dyn Fn(Vec<GuideLine>)>>,
    disabled: bool,
    label: Option<String>,
}

impl fmt::Debug for GuideLines {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GuideLines")
            .field("max", &self.max)
            .field("frame", &self.frame)
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl GuideLines {
    /// Guides bound to `lines`, in the units of the [space](Self::space).
    pub fn new(lines: Binding<Vec<GuideLine>>) -> Self {
        Self {
            lines,
            max: 4,
            frame: OverlayBox::default(),
            loupe: None,
            on_change: None,
            disabled: false,
            label: None,
        }
    }

    /// How many guides there may be (4 by default): past it, a drag on empty ground draws none.
    pub fn max(mut self, max: usize) -> Self {
        self.max = max;
        self
    }

    /// The picture under the guides, shown larger next to the end being dragged.
    pub fn loupe(mut self, picture: ImageData) -> Self {
        self.loupe = Some(picture);
        self
    }

    /// Runs `handler` with all the guides when a drag or a key is done: one step of history.
    pub fn on_change(mut self, handler: impl Fn(Vec<GuideLine>) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Takes no input while disabled, which leaves the pointer to what is underneath; the guides
    /// still show.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The name screen readers announce, instead of the one in [`Labels`](crate::Labels).
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

overlay_builders!(GuideLines, frame);

/// What the guides keep between frames without building again.
#[derive(Default)]
struct GuideMemory {
    /// What the press took, where it was on screen and the guides then.
    grab: std::cell::RefCell<Option<(Part, Point, Vec<GuideLine>)>>,
    /// The end being dragged, on screen, for the loupe.
    dragged_end: Cell<Option<Point>>,
    frame: Cell<Rect>,
}

impl View for GuideLines {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let live = cx.use_state(|| false);
        let is_live = live.get();
        // During a drag it paints from the binding on its own: reading it here too would make
        // every step of the drag a rebuild.
        let current = if is_live {
            Observer::untracked(|| self.lines.get())
        } else {
            self.frame.space.watch();
            self.lines.get()
        };
        let chosen = cx.use_state(|| None::<usize>);
        let picked = chosen.get().filter(|i| *i < current.len());
        let memory = cx.use_state(|| Rc::new(GuideMemory::default())).get();
        let (light, dark) = picture_inks(&theme);
        let accent = theme.color(ravenrs_style::Semantic::Accent);
        let (space, lines, remembered, loupe) =
            (self.frame.space.clone(), self.lines.clone(), memory.clone(), self.loupe.clone());
        let picked_now = chosen.clone();
        let paint = gesture_paint(is_live, move |frame, scene| {
            remembered.frame.set(frame);
            let map = space.map(frame);
            let picked = picked_now.get();
            scene.push_clip(frame);
            for (i, line) in lines.get().iter().enumerate() {
                let (a, b) = (map.screen(line.start), map.screen(line.end));
                let ink = if Some(i) == picked { accent } else { light };
                scene.push_path(ravenrs_core::PathFill::solid(
                    stroke_outline(&[a, b], 3.0),
                    dark.with_alpha(0.45),
                ));
                scene.push_path(ravenrs_core::PathFill::solid(stroke_outline(&[a, b], 1.5), ink));
                for at in [a, b] {
                    let rect = Rect::new(at.x - 4.0, at.y - 4.0, 8.0, 8.0);
                    scene.push_quad(Quad::new(rect, dark.with_alpha(0.5)).radius(4.0).border(1.5, ink));
                }
            }
            if let (Some(picture), Some(at)) = (&loupe, remembered.dragged_end.get()) {
                paint_loupe(scene, frame, &map, picture, at, light, dark);
            }
            scene.pop_clip();
        });
        let (root, surface) = self.frame.build(cx, paint);
        let name = self.label.clone().unwrap_or_else(|| labels.guide_lines.clone());
        let count = labels
            .guide_lines_count
            .replace("{count}", &current.len().to_string())
            .replace("{max}", &self.max.to_string());
        let value = match picked.and_then(|i| current.get(i)) {
            Some(line) => {
                format!("{count}, {:.1}°", line.lean()).replace('.', &labels.decimal_separator.to_string())
            }
            None => count,
        };
        cx.semantics(surface, Semantics::new(Role::Group).name(name).value(value).disabled(self.disabled));
        if self.disabled {
            return root;
        }
        cx.focusable(surface, 0.0);
        cx.cursor(surface, CursorIcon::Default);
        let (lines, space, grabbed, on_change, max) =
            (self.lines.clone(), self.frame.space.clone(), memory.clone(), self.on_change.clone(), self.max);
        let (dragging, choose) = (live.clone(), chosen.clone());
        cx.on_drag(
            surface,
            Rc::new(move |d| {
                let map = space.map(d.frame);
                match d.phase {
                    DragPhase::Start => {
                        let before = lines.get();
                        let part = part_at(&before, &map, d.position);
                        choose.set_if_changed(match part {
                            Part::Start(i) | Part::End(i) | Part::Whole(i) => Some(i),
                            Part::None => None,
                        });
                        *grabbed.grab.borrow_mut() = Some((part, d.position, before));
                        dragging.set_if_changed(true);
                    }
                    DragPhase::Move => {
                        let Some((part, pressed, before)) = grabbed.grab.borrow().clone() else { return };
                        let (from, to) = (map.content(pressed), map.content(d.position));
                        let (dx, dy) = (to.x - from.x, to.y - from.y);
                        let mut next = before.clone();
                        match part {
                            Part::None => {
                                if before.len() >= max || distance(pressed, d.position) < CREATE_AFTER {
                                    return;
                                }
                                next.push(GuideLine::new(from, to));
                                choose.set_if_changed(Some(next.len() - 1));
                                grabbed.dragged_end.set(Some(d.position));
                            }
                            Part::Start(i) => {
                                next[i].start = Point::new(before[i].start.x + dx, before[i].start.y + dy);
                                grabbed.dragged_end.set(Some(map.screen(next[i].start)));
                            }
                            Part::End(i) => {
                                next[i].end = Point::new(before[i].end.x + dx, before[i].end.y + dy);
                                grabbed.dragged_end.set(Some(map.screen(next[i].end)));
                            }
                            Part::Whole(i) => {
                                next[i] = GuideLine::new(
                                    Point::new(before[i].start.x + dx, before[i].start.y + dy),
                                    Point::new(before[i].end.x + dx, before[i].end.y + dy),
                                );
                            }
                        }
                        if next != lines.get() {
                            lines.set(next);
                        }
                    }
                    DragPhase::End => {
                        dragging.set_if_changed(false);
                        grabbed.dragged_end.set(None);
                        let Some((_, _, before)) = grabbed.grab.borrow_mut().take() else { return };
                        if let Some(handler) = &on_change
                            && lines.get() != before
                        {
                            handler(lines.get());
                        }
                    }
                    // The base may add more; they act as nothing here.
                    _ => {}
                }
            }),
        );
        let (lines, space, on_change) =
            (self.lines.clone(), self.frame.space.clone(), self.on_change.clone());
        cx.on_key(
            surface,
            Rc::new(move |key, modifiers| {
                if *key == Key::Escape {
                    if let Some((_, _, before)) = memory.grab.borrow_mut().take() {
                        lines.set(before);
                        live.set_if_changed(false);
                        return true;
                    }
                    return chosen.get().is_some() && {
                        chosen.set(None);
                        true
                    };
                }
                let all = lines.get();
                let Some(i) = chosen.get().filter(|i| *i < all.len()) else { return false };
                let far = (if modifiers.shift { 10.0 } else { 1.0 })
                    / space.map(memory.frame.get()).scale.max(f32::EPSILON);
                let mut next = all.clone();
                match key {
                    Key::Delete | Key::Backspace => {
                        next.remove(i);
                        chosen.set(None);
                    }
                    Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => {
                        let (dx, dy) = match key {
                            Key::ArrowLeft => (-far, 0.0),
                            Key::ArrowRight => (far, 0.0),
                            Key::ArrowUp => (0.0, -far),
                            _ => (0.0, far),
                        };
                        let line = all[i];
                        next[i] = GuideLine::new(
                            Point::new(line.start.x + dx, line.start.y + dy),
                            Point::new(line.end.x + dx, line.end.y + dy),
                        );
                    }
                    _ => return false,
                }
                lines.set(next.clone());
                if let Some(handler) = &on_change {
                    handler(next);
                }
                true
            }),
        );
        root
    }
}

/// The picture, larger, in a round loupe beside the end at `at` on screen, kept inside `frame`.
fn paint_loupe(
    scene: &mut ravenrs_core::Scene,
    frame: Rect,
    map: &ContentMap,
    picture: &ImageData,
    at: Point,
    light: Color,
    dark: Color,
) {
    let size = map.content;
    if size.width <= 0.0 || size.height <= 0.0 {
        return;
    }
    // Up and to the left of the end, or where it fits.
    let mut x = at.x - LOUPE - 16.0;
    let mut y = at.y - LOUPE - 16.0;
    if x < frame.x() {
        x = at.x + 16.0;
    }
    if y < frame.y() {
        y = at.y + 16.0;
    }
    let rect = Rect::new(x, y, LOUPE, LOUPE);
    let point = map.content(at);
    // How much of the picture fits in the loupe at its zoom, as a share of the whole.
    let (half_w, half_h) = (
        LOUPE / (2.0 * LOUPE_ZOOM * map.scale.max(f32::EPSILON)),
        LOUPE / (2.0 * LOUPE_ZOOM * map.scale.max(f32::EPSILON)),
    );
    let mut quad = ImageQuad::new(rect, picture.clone());
    quad.uv = [
        (point.x - half_w) / size.width,
        (point.y - half_h) / size.height,
        (point.x + half_w) / size.width,
        (point.y + half_h) / size.height,
    ];
    quad.corner_radii = [LOUPE / 2.0; 4];
    scene.push_quad(Quad::new(rect.inflate(2.0), dark).radius(LOUPE / 2.0 + 2.0));
    scene.push_image(quad);
    scene.push_quad(Quad::new(rect, Color::TRANSPARENT).radius(LOUPE / 2.0).border(1.5, light));
    // A cross where the end is.
    let c = rect.center();
    scene.push_quad(Quad::new(Rect::new(c.x - 6.0, c.y - 0.5, 12.0, 1.0), light));
    scene.push_quad(Quad::new(Rect::new(c.x - 0.5, c.y - 6.0, 1.0, 12.0), light));
}
