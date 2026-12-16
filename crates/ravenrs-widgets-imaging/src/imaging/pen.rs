//! The pen of an image editor: a path of points with Bézier handles drawn over a picture, made
//! by clicks (corners) and drags (curves), closed on its first point, and edited afterwards. It
//! gives the path in the units of the picture; making a selection of it is the app's.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use ravenrs_core::{CursorIcon, Key, PathElement, PathFill, Point, Quad, Rect, Role};
use ravenrs_reactive::{Binding, Observer};
use ravenrs_style::Semantic;

use super::overlays::{ContentMap, ContentSpace, OverlayBox, gesture_paint, overlay_builders, picture_inks};
use crate::View;
use crate::context::{BuildCx, DragPhase, NodeId, Semantics};
use crate::util::stroke_outline;

/// How near, in logical pixels, the pointer must be to take a point, a handle or a segment.
const GRAB: f32 = 7.0;
/// How far a press must be dragged, in logical pixels, before the new point gets handles.
const CURVE_AFTER: f32 = 3.0;
/// How many straight pieces draw one curved segment.
const PIECES: usize = 24;

/// One point of a [`PenPath`] and its handles, in the units of the picture. A point without
/// handles is a corner.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct PenPoint {
    /// Where the point is.
    pub at: Point,
    /// The handle the segment coming in pulls toward, if any.
    pub handle_in: Option<Point>,
    /// The handle the segment going out pulls toward, if any.
    pub handle_out: Option<Point>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl PenPoint {
    /// A corner at `at`.
    pub fn corner(at: Point) -> Self {
        Self { at, handle_in: None, handle_out: None }
    }

    /// A smooth point at `at`, its outgoing handle at `out` and the incoming one opposite.
    pub fn smooth(at: Point, out: Point) -> Self {
        Self { at, handle_in: Some(mirror(at, out)), handle_out: Some(out) }
    }

    /// Whether it has no handles.
    pub fn is_corner(&self) -> bool {
        self.handle_in.is_none() && self.handle_out.is_none()
    }

    fn moved(self, dx: f32, dy: f32) -> Self {
        let shift = |p: Point| Point::new(p.x + dx, p.y + dy);
        Self {
            at: shift(self.at),
            handle_in: self.handle_in.map(shift),
            handle_out: self.handle_out.map(shift),
        }
    }
}

/// One piece of a [`PenPath`] between two points, in the units of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum PenSegment {
    /// Straight, between two corners.
    Line(Point, Point),
    /// Curved: from, its two control points, to.
    Cubic(Point, Point, Point, Point),
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl PenSegment {
    /// The point at `t` (0 to 1) along it.
    pub fn at(&self, t: f32) -> Point {
        match *self {
            Self::Line(a, b) => lerp(a, b, t),
            Self::Cubic(a, c1, c2, b) => {
                let (ab, bc, cd) = (lerp(a, c1, t), lerp(c1, c2, t), lerp(c2, b, t));
                lerp(lerp(ab, bc, t), lerp(bc, cd, t), t)
            }
        }
    }
}

/// A path drawn with the pen: its points in order and whether the last joins the first.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct PenPath {
    /// The points, in the order they were drawn.
    pub points: Vec<PenPoint>,
    /// Whether the last point joins the first.
    pub closed: bool,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl PenPath {
    /// A path of these points.
    pub fn new(points: impl IntoIterator<Item = PenPoint>, closed: bool) -> Self {
        Self { points: points.into_iter().collect(), closed }
    }

    /// Whether it has no points.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Its pieces, in order: a straight one between two corners, a curved one when either end
    /// has a handle toward the other. A closed path has one more, from the last to the first.
    pub fn segments(&self) -> Vec<PenSegment> {
        let n = self.points.len();
        if n < 2 {
            return Vec::new();
        }
        let count = if self.closed { n } else { n - 1 };
        (0..count).map(|i| segment(&self.points[i], &self.points[(i + 1) % n])).collect()
    }

    /// The outline to fill or stroke, in the units of the picture.
    pub fn elements(&self) -> Vec<PathElement> {
        let mut out = Vec::new();
        let Some(first) = self.points.first() else { return out };
        out.push(PathElement::MoveTo(first.at));
        for piece in self.segments() {
            match piece {
                PenSegment::Line(_, b) => out.push(PathElement::LineTo(b)),
                PenSegment::Cubic(_, c1, c2, b) => out.push(PathElement::CubicTo(c1, c2, b)),
            }
        }
        if self.closed {
            out.push(PathElement::Close);
        }
        out
    }
}

fn lerp(a: Point, b: Point, t: f32) -> Point {
    Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

fn mirror(at: Point, handle: Point) -> Point {
    Point::new(2.0 * at.x - handle.x, 2.0 * at.y - handle.y)
}

fn distance(a: Point, b: Point) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn segment(from: &PenPoint, to: &PenPoint) -> PenSegment {
    match (from.handle_out, to.handle_in) {
        (None, None) => PenSegment::Line(from.at, to.at),
        (out, inn) => PenSegment::Cubic(from.at, out.unwrap_or(from.at), inn.unwrap_or(to.at), to.at),
    }
}

/// What a press takes hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    /// Empty ground.
    None,
    Point(usize),
    HandleIn(usize),
    HandleOut(usize),
    /// A segment from this point, at this place along it.
    Segment(usize, f32),
}

/// What is under `at` on screen: handles first, then points, then segments.
fn part_at(path: &PenPath, map: &ContentMap, at: Point) -> Part {
    for (i, p) in path.points.iter().enumerate().rev() {
        if p.handle_out.is_some_and(|h| distance(map.screen(h), at) <= GRAB) {
            return Part::HandleOut(i);
        }
        if p.handle_in.is_some_and(|h| distance(map.screen(h), at) <= GRAB) {
            return Part::HandleIn(i);
        }
    }
    for (i, p) in path.points.iter().enumerate().rev() {
        if distance(map.screen(p.at), at) <= GRAB {
            return Part::Point(i);
        }
    }
    for (i, piece) in path.segments().iter().enumerate() {
        let (mut best, mut near) = (0.0, f32::MAX);
        for k in 0..=PIECES * 2 {
            let t = k as f32 / (PIECES * 2) as f32;
            let off = distance(map.screen(piece.at(t)), at);
            if off < near {
                (best, near) = (t, off);
            }
        }
        if near <= GRAB / 2.0 + 1.0 {
            return Part::Segment(i, best);
        }
    }
    Part::None
}

/// The path with a point put on segment `i` at `t`, the curve keeping its shape: the segment
/// splits in two by de Casteljau.
fn split(path: &PenPath, i: usize, t: f32) -> PenPath {
    let n = path.points.len();
    let mut next = path.clone();
    let j = (i + 1) % n;
    match segment(&path.points[i], &path.points[j]) {
        PenSegment::Line(a, b) => next.points.insert(i + 1, PenPoint::corner(lerp(a, b, t))),
        PenSegment::Cubic(a, c1, c2, b) => {
            let (ab, bc, cd) = (lerp(a, c1, t), lerp(c1, c2, t), lerp(c2, b, t));
            let (abc, bcd) = (lerp(ab, bc, t), lerp(bc, cd, t));
            let mid = lerp(abc, bcd, t);
            next.points[i].handle_out = Some(ab);
            next.points[j].handle_in = Some(cd);
            next.points.insert(i + 1, PenPoint { at: mid, handle_in: Some(abc), handle_out: Some(bcd) });
        }
    }
    next
}

/// The path with point `i` turned from a corner into a smooth point, its handles a third of
/// the way to its neighbours, or back into a corner.
fn converted(path: &PenPath, i: usize) -> PenPath {
    let mut next = path.clone();
    let n = path.points.len();
    let p = path.points[i];
    if !p.is_corner() {
        next.points[i] = PenPoint::corner(p.at);
        return next;
    }
    let prev = if i > 0 || path.closed { Some(path.points[(i + n - 1) % n].at) } else { None };
    let after = if i + 1 < n || path.closed { Some(path.points[(i + 1) % n].at) } else { None };
    let (from, to) = match (prev, after) {
        (Some(a), Some(b)) => (a, b),
        (Some(a), None) => (a, mirror(p.at, a)),
        (None, Some(b)) => (mirror(p.at, b), b),
        (None, None) => (Point::new(p.at.x - 30.0, p.at.y), Point::new(p.at.x + 30.0, p.at.y)),
    };
    // Along the line from one neighbour to the other, as a smooth point would lie.
    let (dx, dy) = ((to.x - from.x) / 6.0, (to.y - from.y) / 6.0);
    next.points[i] = PenPoint {
        at: p.at,
        handle_in: Some(Point::new(p.at.x - dx, p.at.y - dy)),
        handle_out: Some(Point::new(p.at.x + dx, p.at.y + dy)),
    };
    next
}

/// The path without point `i`: with one point left it is open, with none it is empty.
fn removed(path: &PenPath, i: usize) -> PenPath {
    let mut next = path.clone();
    next.points.remove(i);
    if next.points.len() < 3 {
        next.closed = false;
    }
    next
}

/// The pen of an image editor over a picture, bound to the [`PenPath`] in the units of the
/// [space](Self::space).
///
/// While the path is open and drawing, a click on empty ground adds a corner and a drag adds a
/// smooth point whose handle follows the pointer; a click on the first point closes the path,
/// and Enter or Escape stop drawing and leave it open. Afterwards a drag on a point moves it with
/// its handles, a drag on a handle moves that handle alone, so only its segment changes, and a
/// press on a segment puts a point there without changing the curve. A double click on a point
/// turns a corner into a smooth point and back. The point last taken is chosen: Delete removes
/// it, and with the only point it removes the path.
///
/// ```
/// use ravenrs_core::Size;
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{ContentSpace, PathEditor, PenPath};
///
/// let path = State::new(PenPath::default());
/// let pen = PathEditor::new(path.binding())
///     .on_change(|path| println!("{} points", path.points.len()))
///     .space(ContentSpace::Fit(Size::new(6000.0, 4000.0)))
///     .size(600.0, 400.0);
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct PathEditor {
    path: Binding<PenPath>,
    frame: OverlayBox,
    on_change: Option<Rc<dyn Fn(PenPath)>>,
    disabled: bool,
    label: Option<String>,
}

impl fmt::Debug for PathEditor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PathEditor")
            .field("path", &self.path.get())
            .field("frame", &self.frame)
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl PathEditor {
    /// A pen bound to `path`, in the units of the [space](Self::space).
    pub fn new(path: Binding<PenPath>) -> Self {
        Self { path, frame: OverlayBox::default(), on_change: None, disabled: false, label: None }
    }

    /// Runs `handler` with the path when a click, a drag or a key is done: one step of history.
    pub fn on_change(mut self, handler: impl Fn(PenPath) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Takes no input while disabled, which leaves the pointer to what is underneath; the path
    /// still shows.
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

overlay_builders!(PathEditor, frame);

/// The press of a drag: what it took, where on screen, the path before it, the path right after
/// it (what each step of the drag starts from), and whether it added a point.
type Grab = (Part, Point, PenPath, PenPath, bool);

/// What the pen keeps between frames without building again.
#[derive(Default)]
struct PenMemory {
    grab: RefCell<Option<Grab>>,
    /// Where the last press was, on screen, for a double click.
    pressed: Cell<Option<Point>>,
    /// Whether clicks on empty ground still add points: until it is closed, or Enter.
    done: Cell<bool>,
    frame: Cell<Rect>,
}

impl View for PathEditor {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let live = cx.use_state(|| false);
        let is_live = live.get();
        // During a drag it paints from the binding on its own: reading it here too would make
        // every step of the drag a rebuild.
        let current = if is_live {
            Observer::untracked(|| self.path.get())
        } else {
            self.frame.space.watch();
            self.path.get()
        };
        let chosen = cx.use_state(|| None::<usize>);
        let memory = cx.use_state(|| Rc::new(PenMemory::default())).get();
        let (light, dark) = picture_inks(&theme);
        let accent = theme.color(Semantic::Accent);
        let (space, path, remembered, picked_now) =
            (self.frame.space.clone(), self.path.clone(), memory.clone(), chosen.clone());
        let paint = gesture_paint(is_live, move |frame, scene| {
            remembered.frame.set(frame);
            let map = space.map(frame);
            let now = path.get();
            let picked = picked_now.get();
            scene.push_clip(frame);
            // The path, flattened into short straight pieces.
            let mut line: Vec<Point> = now.points.first().map(|p| vec![map.screen(p.at)]).unwrap_or_default();
            for piece in now.segments() {
                line.extend((1..=PIECES).map(|k| map.screen(piece.at(k as f32 / PIECES as f32))));
            }
            if line.len() > 1 {
                scene.push_path(PathFill::solid(stroke_outline(&line, 3.0), dark.with_alpha(0.45)));
                scene.push_path(PathFill::solid(stroke_outline(&line, 1.25), light));
            }
            for (i, p) in now.points.iter().enumerate() {
                let at = map.screen(p.at);
                for handle in [p.handle_in, p.handle_out].into_iter().flatten() {
                    let h = map.screen(handle);
                    scene.push_path(PathFill::solid(stroke_outline(&[at, h], 1.0), accent.with_alpha(0.8)));
                    scene.push_quad(Quad::new(Rect::new(h.x - 3.5, h.y - 3.5, 7.0, 7.0), accent).radius(3.5));
                }
                let fill = if Some(i) == picked { accent } else { dark.with_alpha(0.6) };
                scene.push_quad(
                    Quad::new(Rect::new(at.x - 4.0, at.y - 4.0, 8.0, 8.0), fill).border(1.25, light),
                );
            }
            scene.pop_clip();
        });
        let (root, surface) = self.frame.build(cx, paint);
        let name = self.label.clone().unwrap_or_else(|| labels.pen_path.clone());
        let value = labels
            .pen_path_points
            .replace("{count}", &current.points.len().to_string())
            .replace("{state}", if current.closed { &labels.pen_path_closed } else { &labels.pen_path_open });
        cx.semantics(surface, Semantics::new(Role::Group).name(name).value(value).disabled(self.disabled));
        if self.disabled {
            return root;
        }
        cx.focusable(surface, 0.0);
        cx.cursor(surface, CursorIcon::Default);
        let (path, space, grabbed, on_change, dragging, choose) = (
            self.path.clone(),
            self.frame.space.clone(),
            memory.clone(),
            self.on_change.clone(),
            live.clone(),
            chosen.clone(),
        );
        cx.on_drag(
            surface,
            Rc::new(move |d| {
                let map = space.map(d.frame);
                match d.phase {
                    DragPhase::Start => {
                        grabbed.pressed.set(Some(d.position));
                        let before = path.get();
                        if before.is_empty() {
                            grabbed.done.set(false);
                        }
                        let part = part_at(&before, &map, d.position);
                        let drawing = !before.closed && !grabbed.done.get();
                        let (part, next, added) = match part {
                            // A click on the first point of an open path closes it.
                            Part::Point(0) if drawing && before.points.len() >= 2 => {
                                let mut next = before.clone();
                                next.closed = true;
                                grabbed.done.set(true);
                                (Part::Point(0), next, false)
                            }
                            Part::Segment(i, t) => {
                                let next = split(&before, i, t);
                                (Part::Point(i + 1), next, true)
                            }
                            Part::None if drawing => {
                                let mut next = before.clone();
                                next.points.push(PenPoint::corner(map.content(d.position)));
                                (Part::Point(next.points.len() - 1), next, true)
                            }
                            other => (other, before.clone(), false),
                        };
                        choose.set_if_changed(match part {
                            Part::Point(i) | Part::HandleIn(i) | Part::HandleOut(i) => Some(i),
                            _ => None,
                        });
                        if next != before {
                            path.set(next.clone());
                        }
                        *grabbed.grab.borrow_mut() = Some((part, d.position, before, next, added));
                        dragging.set_if_changed(true);
                    }
                    DragPhase::Move => {
                        let Some((part, pressed, _, start, added)) = grabbed.grab.borrow().clone() else {
                            return;
                        };
                        let mut next = start.clone();
                        let (from, to) = (map.content(pressed), map.content(d.position));
                        match part {
                            // A point just added at the end and dragged becomes smooth, its handle
                            // following the pointer.
                            Part::Point(i) if added && i + 1 == start.points.len() && !start.closed => {
                                if distance(pressed, d.position) < CURVE_AFTER {
                                    return;
                                }
                                next.points[i] = PenPoint::smooth(start.points[i].at, to);
                            }
                            Part::Point(i) if i < start.points.len() => {
                                next.points[i] = start.points[i].moved(to.x - from.x, to.y - from.y);
                            }
                            Part::HandleIn(i) if i < start.points.len() => {
                                next.points[i].handle_in = Some(to)
                            }
                            Part::HandleOut(i) if i < start.points.len() => {
                                next.points[i].handle_out = Some(to)
                            }
                            _ => return,
                        }
                        if next != path.get() {
                            path.set(next);
                        }
                    }
                    DragPhase::End => {
                        dragging.set_if_changed(false);
                        let Some((_, _, before, _, _)) = grabbed.grab.borrow_mut().take() else { return };
                        if let Some(handler) = &on_change
                            && path.get() != before
                        {
                            handler(path.get());
                        }
                    }
                    // The base may add more; they act as nothing here.
                    _ => {}
                }
            }),
        );
        let (path, space, pressed, choose, on_change) = (
            self.path.clone(),
            self.frame.space.clone(),
            memory.clone(),
            chosen.clone(),
            self.on_change.clone(),
        );
        cx.on_double_click(
            surface,
            Rc::new(move || {
                let Some(at) = pressed.pressed.get() else { return };
                let now = path.get();
                let map = space.map(pressed.frame.get());
                if let Part::Point(i) = part_at(&now, &map, at) {
                    let next = converted(&now, i);
                    choose.set_if_changed(Some(i));
                    path.set(next.clone());
                    if let Some(handler) = &on_change {
                        handler(next);
                    }
                }
            }),
        );
        let (path, on_change) = (self.path.clone(), self.on_change.clone());
        cx.on_key(
            surface,
            Rc::new(move |key, _| match key {
                Key::Escape if memory.grab.borrow().is_some() => {
                    if let Some((_, _, before, _, _)) = memory.grab.borrow_mut().take() {
                        path.set(before);
                        live.set_if_changed(false);
                    }
                    true
                }
                Key::Enter | Key::Escape
                    if !path.get().closed && !memory.done.get() && !path.get().is_empty() =>
                {
                    memory.done.set(true);
                    true
                }
                Key::Delete | Key::Backspace => {
                    let now = path.get();
                    let Some(i) = chosen.get().filter(|i| *i < now.points.len()) else { return false };
                    let next = removed(&now, i);
                    chosen.set(None);
                    path.set(next.clone());
                    if let Some(handler) = &on_change {
                        handler(next);
                    }
                    true
                }
                _ => false,
            }),
        );
        root
    }
}
