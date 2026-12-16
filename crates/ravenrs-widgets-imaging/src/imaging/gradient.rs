//! The handles of a gradient over a picture: the three lines of a linear one, and the ellipse of
//! a radial one with its feather. They tell the geometry in the units of the picture and apply
//! nothing: whoever develops the picture draws the mask.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use ravenrs_core::{
    Color, CursorIcon, FillRule, Key, Modifiers, PathElement, PathFill, Point, Quad, Rect, Role, Scene, Size,
};
use ravenrs_reactive::{Binding, Observer};

use super::overlays::{ContentMap, ContentSpace, OverlayBox, gesture_paint, overlay_builders, picture_inks};
use crate::View;
use crate::context::{BuildCx, DragPhase, NodeId, Semantics};
use crate::util::stroke_outline;

/// How near, in logical pixels, the pointer must be to take a handle.
const GRAB: f32 = 9.0;
/// How far a drag must go, in logical pixels, before it draws a new gradient.
const CREATE_AFTER: f32 = 3.0;
/// How far above the ellipse the knob that turns it sits, in logical pixels.
const KNOB_OUT: f32 = 22.0;
/// The steps of Shift while turning, in degrees.
const TURN_SNAP: f32 = 15.0;

/// A gradient over a picture, in the units of the [`ContentSpace`] of its [`GradientHandles`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum Gradient {
    /// Full at `start`, gone at `end`; the change runs across the line between them.
    Linear {
        /// Where it is still whole.
        start: Point,
        /// Where it is gone.
        end: Point,
    },
    /// An ellipse: whole inside and gone outside, or the other way when `inverted`.
    Radial {
        /// The middle of the ellipse.
        center: Point,
        /// Its half widths, along it and across it before it turns.
        radius: Size,
        /// How far it is turned, in degrees, clockwise on screen.
        angle: f32,
        /// How much of the radius fades toward the edge, from 0 (a hard edge) to 1.
        feather: f32,
        /// Whole outside the ellipse instead of inside.
        inverted: bool,
    },
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Gradient {
    /// A linear gradient from `start` to `end`.
    pub fn linear(start: Point, end: Point) -> Self {
        Self::Linear { start, end }
    }

    /// A radial gradient around `center`, upright, with half its radius feathered.
    pub fn radial(center: Point, radius: Size) -> Self {
        Self::Radial { center, radius, angle: 0.0, feather: 0.5, inverted: false }
    }

    /// The same gradient turned inside out, for a radial one; a linear one is turned around by
    /// swapping its ends.
    #[must_use]
    pub fn inverted(self) -> Self {
        match self {
            Self::Linear { start, end } => Self::Linear { start: end, end: start },
            Self::Radial { center, radius, angle, feather, inverted } => {
                Self::Radial { center, radius, angle, feather, inverted: !inverted }
            }
        }
    }

    /// How far it is turned, in degrees, clockwise on screen: for a linear one, the direction from
    /// `start` to `end`.
    pub fn angle(&self) -> f32 {
        match *self {
            Self::Linear { start, end } => (end.y - start.y).atan2(end.x - start.x).to_degrees(),
            Self::Radial { angle, .. } => angle,
        }
    }

    /// Its middle: between the ends of a linear one, the center of a radial one.
    pub fn middle(&self) -> Point {
        match *self {
            Self::Linear { start, end } => Point::new((start.x + end.x) / 2.0, (start.y + end.y) / 2.0),
            Self::Radial { center, .. } => center,
        }
    }

    /// The same gradient moved by `dx`, `dy`.
    #[must_use]
    pub fn moved(self, dx: f32, dy: f32) -> Self {
        let by = |p: Point| Point::new(p.x + dx, p.y + dy);
        match self {
            Self::Linear { start, end } => Self::Linear { start: by(start), end: by(end) },
            Self::Radial { center, radius, angle, feather, inverted } => {
                Self::Radial { center: by(center), radius, angle, feather, inverted }
            }
        }
    }

    /// The same gradient turned by `degrees` around its [middle](Self::middle).
    #[must_use]
    pub fn turned(self, degrees: f32) -> Self {
        match self {
            Self::Linear { start, end } => {
                let middle = self.middle();
                Self::Linear { start: turn(start, middle, degrees), end: turn(end, middle, degrees) }
            }
            Self::Radial { center, radius, angle, feather, inverted } => {
                Self::Radial { center, radius, angle: normal_angle(angle + degrees), feather, inverted }
            }
        }
    }
}

/// Which kind of gradient a drag on empty ground draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum GradientKind {
    /// Three lines: where it is whole, its middle, where it is gone.
    #[default]
    Linear,
    /// An ellipse with its feather.
    Radial,
}

/// `at` turned by `degrees` around `around`, clockwise on screen.
fn turn(at: Point, around: Point, degrees: f32) -> Point {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (x, y) = (at.x - around.x, at.y - around.y);
    Point::new(around.x + x * cos - y * sin, around.y + x * sin + y * cos)
}

/// An angle between -180 and 180, never a negative zero.
fn normal_angle(degrees: f32) -> f32 {
    let mut a = degrees % 360.0;
    if a > 180.0 {
        a -= 360.0;
    } else if a <= -180.0 {
        a += 360.0;
    }
    if a == 0.0 { 0.0 } else { a }
}

fn distance(a: Point, b: Point) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// What a press takes hold of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Part {
    /// Nothing yet: a drag draws a new gradient.
    #[default]
    None,
    /// The whole gradient, which moves.
    Whole,
    /// The line where a linear one is whole.
    Start,
    /// The line where a linear one is gone.
    End,
    /// The pin in the middle of a linear one, or the knob over a radial one: it turns it.
    Turn,
    /// The side of the ellipse, along its width.
    Width,
    /// The side of the ellipse, along its height.
    Height,
    /// The inner ellipse, where the feather starts.
    Feather,
}

/// Where the handles of a radial gradient are, on screen.
struct Ellipse {
    center: Point,
    /// The half widths on screen.
    rx: f32,
    ry: f32,
    angle: f32,
    feather: f32,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Ellipse {
    fn of(g: &Gradient, map: &ContentMap) -> Option<Self> {
        let Gradient::Radial { center, radius, angle, feather, .. } = *g else { return None };
        Some(Self {
            center: map.screen(center),
            rx: radius.width * map.scale,
            ry: radius.height * map.scale,
            angle,
            feather,
        })
    }

    /// A point given along the ellipse's own axes, on screen.
    fn at(&self, x: f32, y: f32) -> Point {
        turn(Point::new(self.center.x + x, self.center.y + y), self.center, self.angle)
    }

    /// A point on screen, along the ellipse's own axes.
    fn local(&self, at: Point) -> Point {
        let back = turn(at, self.center, -self.angle);
        Point::new(back.x - self.center.x, back.y - self.center.y)
    }

    fn knob(&self) -> Point {
        self.at(0.0, -(self.ry + KNOB_OUT))
    }

    fn outline(&self, scale: f32) -> Vec<Point> {
        let (rx, ry) = (self.rx * scale, self.ry * scale);
        (0..=64)
            .map(|i| {
                let t = i as f32 / 64.0 * std::f32::consts::TAU;
                self.at(rx * t.cos(), ry * t.sin())
            })
            .collect()
    }

    fn inside(&self, at: Point) -> bool {
        let p = self.local(at);
        (p.x / self.rx.max(f32::EPSILON)).powi(2) + (p.y / self.ry.max(f32::EPSILON)).powi(2) <= 1.0
    }
}

/// The lines of a linear gradient, on screen.
struct Lines {
    start: Point,
    end: Point,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Lines {
    fn of(g: &Gradient, map: &ContentMap) -> Option<Self> {
        let Gradient::Linear { start, end } = *g else { return None };
        Some(Self { start: map.screen(start), end: map.screen(end) })
    }

    fn middle(&self) -> Point {
        Point::new((self.start.x + self.end.x) / 2.0, (self.start.y + self.end.y) / 2.0)
    }

    /// The unit vector from the start to the end.
    fn along(&self) -> (f32, f32) {
        let (dx, dy) = (self.end.x - self.start.x, self.end.y - self.start.y);
        let length = dx.hypot(dy).max(f32::EPSILON);
        (dx / length, dy / length)
    }

    /// How far `at` is from the line across the gradient through `through`.
    fn off(&self, through: Point, at: Point) -> f32 {
        let (ux, uy) = self.along();
        ((at.x - through.x) * ux + (at.y - through.y) * uy).abs()
    }

    /// Where `at` falls between the start (0) and the end (1).
    fn between(&self, at: Point) -> f32 {
        let (ux, uy) = self.along();
        let length = distance(self.start, self.end).max(f32::EPSILON);
        ((at.x - self.start.x) * ux + (at.y - self.start.y) * uy) / length
    }

    /// The line across the gradient through `through`, long enough to cross `frame`.
    fn across(&self, through: Point, frame: Rect) -> [Point; 2] {
        let (ux, uy) = self.along();
        let reach = frame.width().hypot(frame.height());
        [
            Point::new(through.x - uy * reach, through.y + ux * reach),
            Point::new(through.x + uy * reach, through.y - ux * reach),
        ]
    }
}

/// What a press on `at` takes of `current`, on screen.
fn part_at(current: Option<&Gradient>, map: &ContentMap, at: Point) -> Part {
    let Some(g) = current else { return Part::None };
    if let Some(lines) = Lines::of(g, map) {
        let middle = lines.middle();
        if distance(at, middle) <= GRAB {
            return Part::Turn;
        }
        if distance(at, lines.start) <= GRAB || lines.off(lines.start, at) <= GRAB / 2.0 {
            return Part::Start;
        }
        if distance(at, lines.end) <= GRAB || lines.off(lines.end, at) <= GRAB / 2.0 {
            return Part::End;
        }
        return if (0.0..=1.0).contains(&lines.between(at)) { Part::Whole } else { Part::None };
    }
    let Some(e) = Ellipse::of(g, map) else { return Part::None };
    let near = |p: Point| distance(at, p) <= GRAB;
    if near(e.knob()) {
        Part::Turn
    } else if near(e.at(e.rx, 0.0)) || near(e.at(-e.rx, 0.0)) {
        Part::Width
    } else if near(e.at(0.0, e.ry)) || near(e.at(0.0, -e.ry)) {
        Part::Height
    } else if e.feather > 0.0 && near(e.at(e.rx * (1.0 - e.feather), 0.0)) {
        Part::Feather
    } else if e.inside(at) {
        Part::Whole
    } else {
        Part::None
    }
}

/// What a drag of `part`, from `pressed` to `at` on screen, makes of `start`.
fn dragged(part: Part, start: Gradient, pressed: Point, at: Point, map: &ContentMap, snap: bool) -> Gradient {
    let (from, to) = (map.content(pressed), map.content(at));
    let least = 1.0 / map.scale.max(f32::EPSILON);
    match (part, start) {
        (Part::Whole, g) => g.moved(to.x - from.x, to.y - from.y),
        (Part::Start, Gradient::Linear { start: s, end }) => {
            Gradient::Linear { start: Point::new(s.x + to.x - from.x, s.y + to.y - from.y), end }
        }
        (Part::End, Gradient::Linear { start: s, end }) => {
            Gradient::Linear { start: s, end: Point::new(end.x + to.x - from.x, end.y + to.y - from.y) }
        }
        (Part::Turn, g) => {
            let middle = g.middle();
            let toward = |p: Point| (p.y - middle.y).atan2(p.x - middle.x).to_degrees();
            let by = toward(to) - toward(from);
            if !snap {
                return g.turned(by);
            }
            let snapped = ((g.angle() + by) / TURN_SNAP).round() * TURN_SNAP;
            g.turned(snapped - g.angle())
        }
        (
            Part::Width | Part::Height | Part::Feather,
            Gradient::Radial { center, radius, angle, feather, inverted },
        ) => {
            let local = turn(to, center, -angle);
            let (x, y) = ((local.x - center.x).abs(), (local.y - center.y).abs());
            let (radius, feather) = match part {
                Part::Width => (Size::new(x.max(least), radius.height), feather),
                Part::Height => (Size::new(radius.width, y.max(least)), feather),
                _ => (radius, (1.0 - x / radius.width.max(f32::EPSILON)).clamp(0.0, 1.0)),
            };
            Gradient::Radial { center, radius, angle, feather, inverted }
        }
        (_, g) => g,
    }
}

/// A new gradient of `kind`, drawn from `pressed` to `at` on screen.
fn drawn(kind: GradientKind, pressed: Point, at: Point, map: &ContentMap) -> Gradient {
    let (from, to) = (map.content(pressed), map.content(at));
    match kind {
        GradientKind::Radial => {
            let least = 1.0 / map.scale.max(f32::EPSILON);
            Gradient::radial(
                from,
                Size::new((to.x - from.x).abs().max(least), (to.y - from.y).abs().max(least)),
            )
        }
        _ => Gradient::linear(from, to),
    }
}

/// The handles of a linear or radial gradient over a picture, bound to its geometry in the units
/// of the [space](Self::space). A drag on empty ground draws a new one of the [kind](Self::new):
/// a linear one from where it starts to where it ends, a radial one from its middle out.
///
/// A linear gradient has three lines: the outer two move its ends, the pin in the middle turns it
/// and a drag between them moves it whole. A radial one has an ellipse: the handles on its sides
/// change its width and height, the inner one its feather, the knob above it turns it and a drag
/// inside moves it. Shift holds a turn to steps of 15 degrees.
///
/// Keyboard: the arrows move the handle last taken (the whole gradient at first), a pixel at a
/// time and ten with Shift; for the knob and the feather, left and right turn it and soften it.
/// Delete removes the gradient and Escape cancels a drag. Nothing here draws the mask: whoever
/// develops the picture does, from the geometry.
///
/// ```
/// use ravenrs_core::{Point, Size};
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{ContentSpace, Gradient, GradientHandles, GradientKind};
///
/// let sky = State::new(Some(Gradient::linear(Point::new(3000.0, 0.0), Point::new(3000.0, 1600.0))));
/// let handles = GradientHandles::new(sky.binding(), GradientKind::Linear)
///     .on_commit(|g| println!("one step of history: {g:?}"))
///     .space(ContentSpace::Fit(Size::new(6000.0, 4000.0)))
///     .size(600.0, 400.0);
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct GradientHandles {
    value: Binding<Option<Gradient>>,
    kind: GradientKind,
    frame: OverlayBox,
    on_commit: Option<Rc<dyn Fn(Option<Gradient>)>>,
    disabled: bool,
    label: Option<String>,
}

impl fmt::Debug for GradientHandles {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GradientHandles")
            .field("kind", &self.kind)
            .field("frame", &self.frame)
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl GradientHandles {
    /// Handles bound to `value`, drawing a gradient of `kind` when there is none or the drag
    /// starts away from the one there is.
    pub fn new(value: Binding<Option<Gradient>>, kind: GradientKind) -> Self {
        Self { value, kind, frame: OverlayBox::default(), on_commit: None, disabled: false, label: None }
    }

    /// Runs `handler` with the gradient when a drag or a key is done: one step of history.
    pub fn on_commit(mut self, handler: impl Fn(Option<Gradient>) + 'static) -> Self {
        self.on_commit = Some(Rc::new(handler));
        self
    }

    /// Takes no input while disabled, which leaves the pointer to what is underneath; the
    /// gradient still shows.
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

overlay_builders!(GradientHandles, frame);

/// What the handles keep between frames without building again.
#[derive(Default)]
struct GradientMemory {
    /// The part held, where the press was on screen and the gradient then.
    grab: Cell<Option<(Part, Point, Option<Gradient>)>>,
    /// The part the keys move: the last one taken.
    active: Cell<Part>,
    frame: Cell<Rect>,
}

/// Draws `g` over `frame`.
fn paint_gradient(scene: &mut Scene, frame: Rect, map: &ContentMap, g: &Gradient, light: Color, dark: Color) {
    let line = |scene: &mut Scene, points: &[Point], width: f32, color: Color| {
        scene.push_path(PathFill::solid(stroke_outline(points, width + 1.5), dark.with_alpha(0.45)));
        scene.push_path(PathFill::solid(stroke_outline(points, width), color));
    };
    let pin = |scene: &mut Scene, at: Point, r: f32, filled: bool| {
        let rect = Rect::new(at.x - r, at.y - r, 2.0 * r, 2.0 * r);
        let fill = if filled { light } else { Color::TRANSPARENT };
        scene.push_quad(
            Quad::new(rect.inflate(1.0), Color::TRANSPARENT)
                .radius(r + 1.0)
                .border(1.0, dark.with_alpha(0.6)),
        );
        scene.push_quad(Quad::new(rect, fill).radius(r).border(1.5, light));
    };
    if let Some(lines) = Lines::of(g, map) {
        let middle = lines.middle();
        line(scene, &lines.across(lines.start, frame), 1.0, light);
        line(scene, &lines.across(middle, frame), 1.0, light.with_alpha(0.7));
        line(scene, &lines.across(lines.end, frame), 1.0, light);
        pin(scene, lines.start, 3.5, false);
        pin(scene, lines.end, 3.5, false);
        pin(scene, middle, 5.0, true);
        return;
    }
    let Some(e) = Ellipse::of(g, map) else { return };
    let Gradient::Radial { inverted, .. } = *g else { return };
    // A faint veil over what it changes: inside, or outside when inverted.
    let mut veil: Vec<PathElement> = Vec::new();
    if inverted {
        veil.extend([
            PathElement::MoveTo(frame.origin),
            PathElement::LineTo(Point::new(frame.max_x(), frame.y())),
            PathElement::LineTo(Point::new(frame.max_x(), frame.max_y())),
            PathElement::LineTo(Point::new(frame.x(), frame.max_y())),
            PathElement::Close,
        ]);
    }
    let outline = e.outline(1.0);
    veil.push(PathElement::MoveTo(outline[0]));
    veil.extend(outline[1..].iter().map(|p| PathElement::LineTo(*p)));
    veil.push(PathElement::Close);
    scene.push_path(PathFill { rule: FillRule::EvenOdd, ..PathFill::solid(veil, light.with_alpha(0.12)) });
    line(scene, &outline, 1.25, light);
    if e.feather > 0.0 && e.feather < 1.0 {
        line(scene, &e.outline(1.0 - e.feather), 1.0, light.with_alpha(0.55));
    }
    line(scene, &[e.at(0.0, -e.ry), e.knob()], 1.0, light.with_alpha(0.8));
    pin(scene, e.center, 5.0, true);
    for (x, y) in [(e.rx, 0.0), (-e.rx, 0.0), (0.0, e.ry), (0.0, -e.ry)] {
        pin(scene, e.at(x, y), 3.5, false);
    }
    if e.feather > 0.0 {
        pin(scene, e.at(e.rx * (1.0 - e.feather), 0.0), 3.0, true);
    }
    pin(scene, e.knob(), 4.0, false);
}

/// The value a screen reader hears.
fn spoken(g: &Gradient, decimal: char, inverted_word: &str) -> String {
    let n = |v: f32| format!("{v:.0}");
    let angle = format!("{:.1}°", g.angle()).replace('.', &decimal.to_string());
    match *g {
        Gradient::Linear { start, end } => {
            format!("{}, {} → {}, {}, {angle}", n(start.x), n(start.y), n(end.x), n(end.y))
        }
        Gradient::Radial { center, radius, feather, inverted, .. } => {
            let mut text = format!(
                "{}, {}, {} × {}, {angle}, {:.0}%",
                n(center.x),
                n(center.y),
                n(radius.width),
                n(radius.height),
                feather * 100.0
            );
            if inverted {
                text.push_str(", ");
                text.push_str(inverted_word);
            }
            text
        }
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose(part = "part1"))]
impl GradientHandles {
    /// What a key does to `g` with `part` taken.
    fn keyed(
        part: Part,
        g: Gradient,
        key: &Key,
        modifiers: Modifiers,
        map: &ContentMap,
    ) -> Option<Option<Gradient>> {
        if matches!(key, Key::Delete | Key::Backspace) {
            return Some(None);
        }
        let far = if modifiers.shift { 10.0 } else { 1.0 };
        let (dx, dy) = match key {
            Key::ArrowLeft => (-far, 0.0),
            Key::ArrowRight => (far, 0.0),
            Key::ArrowUp => (0.0, -far),
            Key::ArrowDown => (0.0, far),
            _ => return None,
        };
        let sign = if dx + dy < 0.0 { -1.0 } else { 1.0 };
        match (part, g) {
            (Part::Turn, g) => Some(Some(g.turned(sign * if modifiers.shift { TURN_SNAP } else { 1.0 }))),
            (Part::Feather, Gradient::Radial { center, radius, angle, feather, inverted }) => {
                let feather = (feather - sign * if modifiers.shift { 0.1 } else { 0.01 }).clamp(0.0, 1.0);
                Some(Some(Gradient::Radial { center, radius, angle, feather, inverted }))
            }
            (part, g) => {
                // A key moves the handle as a drag of one pixel from where it is would.
                let from = match (part, g) {
                    (Part::Start, Gradient::Linear { start, .. }) => map.screen(start),
                    (Part::End, Gradient::Linear { end, .. }) => map.screen(end),
                    (Part::Width, Gradient::Radial { .. }) | (Part::Height, Gradient::Radial { .. }) => {
                        let e = Ellipse::of(&g, map)?;
                        if part == Part::Width { e.at(e.rx, 0.0) } else { e.at(0.0, e.ry) }
                    }
                    _ => map.screen(g.middle()),
                };
                let part = if part == Part::None { Part::Whole } else { part };
                let to = Point::new(from.x + dx, from.y + dy);
                Some(Some(dragged(part, g, from, to, map, false)))
            }
        }
    }
}

impl View for GradientHandles {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let live = cx.use_state(|| false);
        let is_live = live.get();
        // During a drag it paints from the binding on its own: reading it here too would make
        // every step of the drag a rebuild.
        let current = if is_live {
            Observer::untracked(|| self.value.get())
        } else {
            self.frame.space.watch();
            self.value.get()
        };
        let memory = cx.use_state(|| Rc::new(GradientMemory::default())).get();
        let (light, dark) = picture_inks(&theme);
        let (space, value, remembered) = (self.frame.space.clone(), self.value.clone(), memory.clone());
        let paint = gesture_paint(is_live, move |frame, scene| {
            remembered.frame.set(frame);
            let Some(g) = value.get() else { return };
            scene.push_clip(frame);
            paint_gradient(scene, frame, &space.map(frame), &g, light, dark);
            scene.pop_clip();
        });
        let (root, surface) = self.frame.build(cx, paint);
        let kind_name = |g: Option<&Gradient>| match (g, self.kind) {
            (Some(Gradient::Radial { .. }), _) | (None, GradientKind::Radial) => {
                labels.gradient_radial.clone()
            }
            _ => labels.gradient_linear.clone(),
        };
        let name = self.label.clone().unwrap_or_else(|| kind_name(current.as_ref()));
        let mut semantics = Semantics::new(Role::Group).name(name).disabled(self.disabled);
        if let Some(g) = &current {
            semantics = semantics.value(spoken(g, labels.decimal_separator, &labels.gradient_inverted));
        }
        cx.semantics(surface, semantics);
        if self.disabled {
            return root;
        }
        cx.focusable(surface, 0.0);
        cx.cursor(surface, CursorIcon::Default);
        let held = cx.modifiers();
        let (value, space, grabbed, commit, kind) =
            (self.value.clone(), self.frame.space.clone(), memory.clone(), self.on_commit.clone(), self.kind);
        let dragging = live.clone();
        cx.on_drag(
            surface,
            Rc::new(move |d| {
                let map = space.map(d.frame);
                match d.phase {
                    DragPhase::Start => {
                        let start = value.get();
                        let part = part_at(start.as_ref(), &map, d.position);
                        grabbed.grab.set(Some((part, d.position, start)));
                        grabbed.active.set(if part == Part::None { Part::Whole } else { part });
                        dragging.set_if_changed(true);
                    }
                    DragPhase::Move => {
                        let Some((part, pressed, start)) = grabbed.grab.get() else { return };
                        let next = match (part, start) {
                            (Part::None, _) | (_, None) => {
                                if distance(pressed, d.position) < CREATE_AFTER {
                                    return;
                                }
                                drawn(kind, pressed, d.position, &map)
                            }
                            (part, Some(g)) => dragged(part, g, pressed, d.position, &map, held.get().shift),
                        };
                        if Some(next) != value.get() {
                            value.set(Some(next));
                        }
                    }
                    DragPhase::End => {
                        dragging.set_if_changed(false);
                        let Some((_, _, start)) = grabbed.grab.take() else { return };
                        if let Some(commit) = &commit
                            && value.get() != start
                        {
                            commit(value.get());
                        }
                    }
                    // The base may add more; they act as nothing here.
                    _ => {}
                }
            }),
        );
        let (value, space, commit) = (self.value.clone(), self.frame.space.clone(), self.on_commit.clone());
        cx.on_key(
            surface,
            Rc::new(move |key, modifiers| {
                if *key == Key::Escape
                    && let Some((_, _, start)) = memory.grab.take()
                {
                    value.set(start);
                    live.set_if_changed(false);
                    return true;
                }
                let Some(g) = value.get() else { return false };
                let map = space.map(memory.frame.get());
                let Some(next) = Self::keyed(memory.active.get(), g, key, modifiers, &map) else {
                    return false;
                };
                value.set(next);
                if let Some(commit) = &commit {
                    commit(next);
                }
                true
            }),
        );
        root
    }
}
