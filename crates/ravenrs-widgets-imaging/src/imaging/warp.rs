//! The warp of an image editor (Edit › Transform › Warp): a grid over a layer whose points and
//! handles are dragged to bend it. It gives the mesh in the units of the picture; bending the
//! pixels is the engine's.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use ravenrs_core::{CursorIcon, Key, PathFill, Point, Quad, Rect, Role};
use ravenrs_reactive::{Binding, Observer};
use ravenrs_style::Semantic;

use super::overlays::{ContentMap, ContentSpace, OverlayBox, gesture_paint, overlay_builders, picture_inks};
use crate::View;
use crate::context::{BuildCx, DragPhase, NodeId, Semantics};
use crate::util::stroke_outline;

/// How near, in logical pixels, the pointer must be to take a point or a handle.
const GRAB: f32 = 7.0;
/// How many straight pieces draw one curved side of a cell.
const PIECES: usize = 16;

/// Which handle of a mesh point: toward the point on its left, right, above or below.
const LEFT: usize = 0;
const RIGHT: usize = 1;
const UP: usize = 2;
const DOWN: usize = 3;

/// A warp mesh: a grid of points, each with four handles toward its neighbours, in the units of
/// the picture. The sides of each cell are the curves from a point through its handles to the
/// next one.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct WarpMesh {
    /// How many cells across.
    pub columns: usize,
    /// How many cells down.
    pub rows: usize,
    /// The points, row by row from the top left: `(columns + 1) * (rows + 1)` of them.
    pub points: Vec<Point>,
    /// The handles of each point, in the same order: left, right, up and down.
    pub handles: Vec<[Point; 4]>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl WarpMesh {
    /// A flat mesh over `rect` with this many cells across and down (at least one each), its
    /// handles a third of the way to the neighbours.
    pub fn grid(rect: Rect, columns: usize, rows: usize) -> Self {
        let (columns, rows) = (columns.max(1), rows.max(1));
        let (w, h) = (rect.width() / columns as f32, rect.height() / rows as f32);
        let mut points = Vec::with_capacity((columns + 1) * (rows + 1));
        let mut handles = Vec::with_capacity(points.capacity());
        for r in 0..=rows {
            for c in 0..=columns {
                let at = Point::new(rect.x() + w * c as f32, rect.y() + h * r as f32);
                points.push(at);
                handles.push([
                    Point::new(at.x - w / 3.0, at.y),
                    Point::new(at.x + w / 3.0, at.y),
                    Point::new(at.x, at.y - h / 3.0),
                    Point::new(at.x, at.y + h / 3.0),
                ]);
            }
        }
        Self { columns, rows, points, handles }
    }

    /// The point at column `column` and row `row`, counted from the top left.
    pub fn point(&self, column: usize, row: usize) -> Option<Point> {
        (column <= self.columns && row <= self.rows).then(|| self.points[self.index(column, row)])
    }

    fn index(&self, column: usize, row: usize) -> usize {
        row * (self.columns + 1) + column
    }

    /// The same mesh with point `i` moved by `dx`, `dy`, its four handles with it.
    fn moved(&self, i: usize, dx: f32, dy: f32) -> Self {
        let mut next = self.clone();
        let at = self.points[i];
        next.points[i] = Point::new(at.x + dx, at.y + dy);
        next.handles[i] = self.handles[i].map(|p| Point::new(p.x + dx, p.y + dy));
        next
    }

    /// The curved sides of the cells, each as its four control points.
    fn sides(&self) -> Vec<[Point; 4]> {
        let mut out = Vec::new();
        for r in 0..=self.rows {
            for c in 0..=self.columns {
                let i = self.index(c, r);
                if c < self.columns {
                    let j = self.index(c + 1, r);
                    out.push([self.points[i], self.handles[i][RIGHT], self.handles[j][LEFT], self.points[j]]);
                }
                if r < self.rows {
                    let j = self.index(c, r + 1);
                    out.push([self.points[i], self.handles[i][DOWN], self.handles[j][UP], self.points[j]]);
                }
            }
        }
        out
    }
}

fn cubic(side: &[Point; 4], t: f32) -> Point {
    let lerp = |a: Point, b: Point| Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
    let [a, c1, c2, b] = *side;
    let (ab, bc, cd) = (lerp(a, c1), lerp(c1, c2), lerp(c2, b));
    lerp(lerp(ab, bc), lerp(bc, cd))
}

fn distance(a: Point, b: Point) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// What a press takes hold of: a point, a handle of a point, or nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    None,
    Point(usize),
    Handle(usize, usize),
}

/// What is under `at` on screen: the points first, then the handles.
fn part_at(mesh: &WarpMesh, map: &ContentMap, at: Point) -> Part {
    let near = |p: Point| distance(map.screen(p), at) <= GRAB;
    if let Some(i) = mesh.points.iter().position(|p| near(*p)) {
        return Part::Point(i);
    }
    for (i, handles) in mesh.handles.iter().enumerate() {
        if let Some(k) = handles.iter().position(|h| near(*h)) {
            return Part::Handle(i, k);
        }
    }
    Part::None
}

/// Whether the handle `k` of point `i` leads anywhere: the ones on the outer edge do not.
fn handle_shown(mesh: &WarpMesh, i: usize, k: usize) -> bool {
    let (c, r) = (i % (mesh.columns + 1), i / (mesh.columns + 1));
    match k {
        LEFT => c > 0,
        RIGHT => c < mesh.columns,
        UP => r > 0,
        _ => r < mesh.rows,
    }
}

/// Handles to warp a layer: a [`WarpMesh`] drawn over the picture, bound in the units of the
/// [space](Self::space).
///
/// A drag on a point moves it with its own handles, so only the cells around it bend; a drag on
/// a handle moves that handle alone. The point last taken is chosen: the arrows move it a pixel
/// at a time (ten with Shift), and Page Up and Page Down choose the next or the previous. Enter
/// commits the warp; Escape puts back the mesh as it was when the handles were first shown, or
/// as the last commit left it.
///
/// ```
/// use ravenrs_core::{Rect, Size};
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{ContentSpace, WarpHandles, WarpMesh};
///
/// let mesh = State::new(WarpMesh::grid(Rect::new(0.0, 0.0, 6000.0, 4000.0), 3, 3));
/// let warp = WarpHandles::new(mesh.binding())
///     .on_commit(|mesh| println!("{} points", mesh.points.len()))
///     .space(ContentSpace::Fit(Size::new(6000.0, 4000.0)))
///     .size(600.0, 400.0);
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct WarpHandles {
    mesh: Binding<WarpMesh>,
    frame: OverlayBox,
    on_commit: Option<Rc<dyn Fn(WarpMesh)>>,
    on_cancel: Option<Rc<dyn Fn()>>,
    disabled: bool,
    label: Option<String>,
}

impl fmt::Debug for WarpHandles {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WarpHandles").field("frame", &self.frame).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl WarpHandles {
    /// Handles bound to `mesh`, in the units of the [space](Self::space).
    pub fn new(mesh: Binding<WarpMesh>) -> Self {
        Self {
            mesh,
            frame: OverlayBox::default(),
            on_commit: None,
            on_cancel: None,
            disabled: false,
            label: None,
        }
    }

    /// Runs `handler` with the mesh when Enter commits the warp.
    pub fn on_commit(mut self, handler: impl Fn(WarpMesh) + 'static) -> Self {
        self.on_commit = Some(Rc::new(handler));
        self
    }

    /// Runs `handler` when Escape puts the mesh back.
    pub fn on_cancel(mut self, handler: impl Fn() + 'static) -> Self {
        self.on_cancel = Some(Rc::new(handler));
        self
    }

    /// Takes no input while disabled, which leaves the pointer to what is underneath; the mesh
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

overlay_builders!(WarpHandles, frame);

/// What the handles keep between frames without building again.
#[derive(Default)]
struct WarpMemory {
    /// What the press took, where on screen, and the mesh then.
    grab: RefCell<Option<(Part, Point, WarpMesh)>>,
    /// The mesh Escape puts back: as first shown, or as the last commit left it.
    start: RefCell<Option<WarpMesh>>,
    frame: Cell<Rect>,
}

impl View for WarpHandles {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let live = cx.use_state(|| false);
        let is_live = live.get();
        // During a drag it paints from the binding on its own: reading it here too would make
        // every step of the drag a rebuild.
        let current = if is_live {
            Observer::untracked(|| self.mesh.get())
        } else {
            self.frame.space.watch();
            self.mesh.get()
        };
        let memory = cx.use_state(|| Rc::new(WarpMemory::default())).get();
        if memory.start.borrow().is_none() {
            *memory.start.borrow_mut() = Some(current.clone());
        }
        let chosen = cx.use_state(|| 0_usize);
        let (light, dark) = picture_inks(&theme);
        let accent = theme.color(Semantic::Accent);
        let (space, mesh, remembered, picked_now) =
            (self.frame.space.clone(), self.mesh.clone(), memory.clone(), chosen.clone());
        let paint = gesture_paint(is_live, move |frame, scene| {
            remembered.frame.set(frame);
            let map = space.map(frame);
            let now = mesh.get();
            let picked = picked_now.get();
            scene.push_clip(frame);
            for side in now.sides() {
                let line: Vec<Point> =
                    (0..=PIECES).map(|k| map.screen(cubic(&side, k as f32 / PIECES as f32))).collect();
                scene.push_path(PathFill::solid(stroke_outline(&line, 2.5), dark.with_alpha(0.4)));
                scene.push_path(PathFill::solid(stroke_outline(&line, 1.0), light));
            }
            for (i, at) in now.points.iter().enumerate() {
                let at = map.screen(*at);
                if i == picked {
                    for k in 0..4 {
                        if handle_shown(&now, i, k) {
                            let h = map.screen(now.handles[i][k]);
                            scene.push_path(PathFill::solid(stroke_outline(&[at, h], 1.0), accent));
                            scene.push_quad(
                                Quad::new(Rect::new(h.x - 3.0, h.y - 3.0, 6.0, 6.0), accent).radius(3.0),
                            );
                        }
                    }
                }
                let fill = if i == picked { accent } else { dark.with_alpha(0.6) };
                scene.push_quad(
                    Quad::new(Rect::new(at.x - 4.0, at.y - 4.0, 8.0, 8.0), fill).border(1.25, light),
                );
            }
            scene.pop_clip();
        });
        let (root, surface) = self.frame.build(cx, paint);
        let name = self.label.clone().unwrap_or_else(|| labels.warp_mesh.clone());
        let picked = chosen.get().min(current.points.len().saturating_sub(1));
        let (column, row) = (picked % (current.columns + 1), picked / (current.columns + 1));
        let value = labels
            .warp_mesh_point
            .replace("{column}", &(column + 1).to_string())
            .replace("{row}", &(row + 1).to_string());
        cx.semantics(surface, Semantics::new(Role::Group).name(name).value(value).disabled(self.disabled));
        if self.disabled {
            return root;
        }
        cx.focusable(surface, 0.0);
        cx.cursor(surface, CursorIcon::Move);
        let (mesh, space, grabbed, dragging, choose) =
            (self.mesh.clone(), self.frame.space.clone(), memory.clone(), live.clone(), chosen.clone());
        cx.on_drag(
            surface,
            Rc::new(move |d| {
                let map = space.map(d.frame);
                match d.phase {
                    DragPhase::Start => {
                        let before = mesh.get();
                        let part = part_at(&before, &map, d.position);
                        // Only the handles of the point chosen show, so only they can be taken.
                        let part = match part {
                            Part::Handle(i, _) if i != choose.get() => Part::None,
                            Part::Handle(i, k) if !handle_shown(&before, i, k) => Part::None,
                            other => other,
                        };
                        if let Part::Point(i) = part {
                            choose.set_if_changed(i);
                        }
                        *grabbed.grab.borrow_mut() = Some((part, d.position, before));
                        dragging.set_if_changed(true);
                    }
                    DragPhase::Move => {
                        let Some((part, pressed, before)) = grabbed.grab.borrow().clone() else { return };
                        let (from, to) = (map.content(pressed), map.content(d.position));
                        let next = match part {
                            Part::Point(i) => before.moved(i, to.x - from.x, to.y - from.y),
                            Part::Handle(i, k) => {
                                let mut next = before.clone();
                                next.handles[i][k] = to;
                                next
                            }
                            Part::None => return,
                        };
                        if next != mesh.get() {
                            mesh.set(next);
                        }
                    }
                    DragPhase::End => {
                        dragging.set_if_changed(false);
                        grabbed.grab.borrow_mut().take();
                    }
                    // The base may add more; they act as nothing here.
                    _ => {}
                }
            }),
        );
        let (mesh, space, on_commit, on_cancel) =
            (self.mesh.clone(), self.frame.space.clone(), self.on_commit.clone(), self.on_cancel.clone());
        cx.on_key(
            surface,
            Rc::new(move |key, modifiers| {
                let now = mesh.get();
                match key {
                    Key::Escape => {
                        memory.grab.borrow_mut().take();
                        live.set_if_changed(false);
                        if let Some(start) = memory.start.borrow().clone() {
                            mesh.set(start);
                        }
                        if let Some(handler) = &on_cancel {
                            handler();
                        }
                        true
                    }
                    Key::Enter => {
                        *memory.start.borrow_mut() = Some(now.clone());
                        if let Some(handler) = &on_commit {
                            handler(now);
                        }
                        true
                    }
                    Key::PageDown | Key::PageUp => {
                        let count = now.points.len().max(1);
                        let i = chosen.get() % count;
                        chosen.set(if *key == Key::PageDown {
                            (i + 1) % count
                        } else {
                            (i + count - 1) % count
                        });
                        true
                    }
                    Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => {
                        let Some(i) = Some(chosen.get()).filter(|i| *i < now.points.len()) else {
                            return false;
                        };
                        let far = (if modifiers.shift { 10.0 } else { 1.0 })
                            / space.map(memory.frame.get()).scale.max(f32::EPSILON);
                        let (dx, dy) = match key {
                            Key::ArrowLeft => (-far, 0.0),
                            Key::ArrowRight => (far, 0.0),
                            Key::ArrowUp => (0.0, -far),
                            _ => (0.0, far),
                        };
                        mesh.set(now.moved(i, dx, dy));
                        true
                    }
                    _ => false,
                }
            }),
        );
        root
    }
}
