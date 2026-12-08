//! A field of points of light that form a shape, change into another and flow along a path,
//! in 2D or in 3D, and that move away from the pointer with springs and a wake that lingers.
//!
//! The shapes are worked out when the view is built, in a space of their own (from -1 to 1 on
//! each axis); each frame only moves them through the camera onto the screen, so a field of
//! thousands of points repaints without building the screen again (`Paint::Live`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ravenrs_animation::Transition;
use ravenrs_core::{Color, Point, Quad, Rect, Role, Scene};
use ravenrs_layout::{Align, LayoutStyle};
use ravenrs_style::{Semantic, Theme};

use crate::View;
use crate::context::{BuildCx, NodeId, Paint, Semantics};
use crate::particle_font;

/// The most points a field draws; more are taken as this many.
pub const MAX_PARTICLES: usize = 20_000;
/// How many points a field has when nobody says.
const DEFAULT_COUNT: usize = 1_500;
/// Steps of a gradient, worked out once per build.
const GRADIENT_STEPS: usize = 64;
/// The longest step the physics takes at once, so a slow frame does not throw points away.
const LONGEST_STEP: f32 = 1.0 / 30.0;
/// Columns and rows of the wake the pointer leaves.
const WAKE_COLUMNS: usize = 32;
const WAKE_ROWS: usize = 20;
/// How many echoes a trail draws behind each point.
const TRAIL_ECHOES: usize = 3;
/// Seconds between two echoes of a trail.
const TRAIL_GAP: f64 = 0.045;

/// A number from 0 to 1 that is always the same for the same `i`, `k` and `seed`.
fn noise(i: u32, k: u32, seed: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B) ^ seed.wrapping_mul(0xC2B2_AE35);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x & 0x00FF_FFFF) as f32 / 16_777_215.0
}

/// `value` when it is a number, `fallback` when it is not.
fn finite(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// How far a transition has gone `elapsed` seconds after it began, from 0 to 1.
fn eased(transition: Transition, elapsed: f32) -> f32 {
    if elapsed <= 0.0 {
        return 0.0;
    }
    match transition {
        Transition::Tween { duration, easing } if duration > 0.0 => easing.sample(elapsed / duration),
        Transition::Spring(spring) if elapsed < 8.0 => 1.0 - spring.sample(1.0, 0.0, elapsed).0,
        _ => 1.0,
    }
}

/// What a point is for, which chooses its color when the shape has its own (a kerb is red and
/// white whatever the field's color).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// Takes the field's color.
    Base,
    /// The danger color: the red of a kerb.
    Danger,
    /// The ink: the white of a kerb.
    Ink,
    /// The marker's color: a car on a track.
    Marker,
}

/// A shape the points of a [`ParticleField`] form.
///
/// Flat shapes are given from 0 to 1 across the field (left to right, top to bottom) and keep to
/// the field's size, or to their own proportions where they have them (text, a sprite,
/// [`path_in`](Self::path_in)). Solid ones ([`sphere`](Self::sphere), [`terrain`](Self::terrain),
/// [`tesseract`](Self::tesseract), [`points`](Self::points)) live from -1 to 1 on each axis and
/// show their depth through an [orbit camera](ParticleCamera::orbit). Any shape can be laid
/// flat on the ground with [`ground`](Self::ground), and shapes combine with
/// [`layered`](Self::layered).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ParticleShape {
    kind: ShapeKind,
    ground: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
enum ShapeKind {
    Cloud,
    Rect(Rect),
    Grid { columns: u32, rows: u32 },
    Circle,
    Path { points: Vec<Point>, closed: bool, aspect: Option<f32> },
    Racetrack { points: Vec<Point>, kerbs: bool },
    Text(String),
    Sprite { frames: Vec<String>, fps: f32 },
    Points(Vec<[f32; 3]>),
    Sphere,
    Terrain { hills: f32 },
    Tesseract { speed: f32 },
    Layered(Vec<(ParticleShape, f32)>),
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ParticleShape {
    fn of(kind: ShapeKind) -> Self {
        Self { kind, ground: None }
    }

    /// Loose points all over the field, like dust.
    pub fn cloud() -> Self {
        Self::of(ShapeKind::Cloud)
    }

    /// A filled rectangle, from 0 to 1 across the field: a panel.
    pub fn rect(area: Rect) -> Self {
        Self::of(ShapeKind::Rect(area))
    }

    /// `columns` by `rows` panels with room between them.
    pub fn grid(columns: u32, rows: u32) -> Self {
        Self::of(ShapeKind::Grid { columns: columns.max(1), rows: rows.max(1) })
    }

    /// A ring, as round as the field allows.
    pub fn circle() -> Self {
        Self::of(ShapeKind::Circle)
    }

    /// An open path through these points, from 0 to 1 across the field. With fewer than two
    /// points it is a [`cloud`](Self::cloud).
    pub fn path(points: Vec<Point>) -> Self {
        Self::of(ShapeKind::Path { points, closed: false, aspect: None })
    }

    /// A path that goes back to its first point: a loop, a circuit.
    pub fn closed_path(points: Vec<Point>) -> Self {
        Self::of(ShapeKind::Path { points, closed: true, aspect: None })
    }

    /// A path drawn in a box of `size` (any unit), which keeps its proportions in the field.
    pub fn path_in(points: Vec<Point>, size: ravenrs_core::Size, closed: bool) -> Self {
        let (w, h) = (size.width.max(1e-3), size.height.max(1e-3));
        let points = points.into_iter().map(|p| Point::new(p.x / w, p.y / h)).collect();
        Self::of(ShapeKind::Path { points, closed, aspect: Some(w / h) })
    }

    /// A race track along this closed path, from 0 to 1 across the field: the asphalt as a band
    /// of points, red and white kerbs along its edges, and a car where
    /// [`ParticleField::marker`] says (or running at the [flow](ParticleField::flow)'s speed).
    /// Lay it on [`ground`](Self::ground) for the track of a racing game.
    pub fn racetrack(points: Vec<Point>) -> Self {
        Self::of(ShapeKind::Racetrack { points, kerbs: true })
    }

    /// The same track with no kerbs.
    pub fn racetrack_plain(points: Vec<Point>) -> Self {
        Self::of(ShapeKind::Racetrack { points, kerbs: false })
    }

    /// The letters of `text` in a dot matrix of five by seven, as on a pit board; lines break at
    /// `\n`. Lowercase reads as uppercase and accents fall off.
    pub fn text(text: impl Into<String>) -> Self {
        Self::of(ShapeKind::Text(text.into()))
    }

    /// A drawing in a dot matrix that changes `fps` times a second, like the frames of a sprite:
    /// each frame is lines of text, where `.` and spaces are off and anything else is on. The
    /// points swarm from one frame to the next.
    pub fn sprite(frames: Vec<String>, fps: f32) -> Self {
        Self::of(ShapeKind::Sprite { frames, fps: finite(fps, 8.0).max(0.0) })
    }

    /// These points, from -1 to 1 on each axis (depth grows away from the viewer): a model
    /// sampled beforehand.
    pub fn points(points: Vec<[f32; 3]>) -> Self {
        Self::of(ShapeKind::Points(points))
    }

    /// The surface of a ball.
    pub fn sphere() -> Self {
        Self::of(ShapeKind::Sphere)
    }

    /// Rolling ground made of points, with hills from 0 (flat) to 1; seen best from an
    /// [orbit camera](ParticleCamera::orbit) that looks down on it.
    pub fn terrain(hills: f32) -> Self {
        Self::of(ShapeKind::Terrain { hills: finite(hills, 0.5).clamp(0.0, 1.0) })
    }

    /// A cube of four dimensions turning on itself, `speed` turns a minute, seen in three.
    pub fn tesseract(speed: f32) -> Self {
        Self::of(ShapeKind::Tesseract { speed: finite(speed, 6.0) })
    }

    /// Several shapes at once, each with its share of the points (a [`terrain`](Self::terrain)
    /// and a [`racetrack`](Self::racetrack) on it, a logo and dust around it).
    pub fn layered(layers: Vec<(ParticleShape, f32)>) -> Self {
        Self::of(ShapeKind::Layered(layers))
    }

    /// Lays this flat shape on the ground, which rises and falls like a
    /// [`terrain`](Self::terrain) with these `hills`: what was up the field goes away from the
    /// viewer.
    pub fn ground(mut self, hills: f32) -> Self {
        self.ground = Some(finite(hills, 0.0).clamp(0.0, 1.0));
        self
    }
}

/// Where a [`ParticleField`] is seen from.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ParticleCamera {
    /// Whether depth shows: far points smaller and closer together. Without it the shape is
    /// seen flat, from the front, and fills the field.
    pub perspective: bool,
    /// Turn around the vertical axis, in radians.
    pub yaw: f32,
    /// Tilt, in radians: positive looks down on the ground.
    pub pitch: f32,
    /// How far the camera is from the middle of the shape (3 by default): closer is stronger
    /// perspective.
    pub distance: f32,
    /// How much bigger the shape shows (1 fills the shorter side of the field).
    pub zoom: f32,
    /// Turns a second the camera goes around the shape on its own.
    pub spin: f32,
}

impl Default for ParticleCamera {
    fn default() -> Self {
        Self::flat()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ParticleCamera {
    /// From the front, with no depth: flat shapes fill the field.
    pub const fn flat() -> Self {
        Self { perspective: false, yaw: 0.0, pitch: 0.0, distance: 3.0, zoom: 1.0, spin: 0.0 }
    }

    /// Around the shape, turned by `yaw` and tilted by `pitch` (radians), with depth.
    pub const fn orbit(yaw: f32, pitch: f32) -> Self {
        Self { perspective: true, yaw, pitch, distance: 3.0, zoom: 1.0, spin: 0.0 }
    }

    /// How far it is from the middle of the shape.
    pub fn distance(mut self, distance: f32) -> Self {
        self.distance = finite(distance, 3.0).max(1.2);
        self
    }

    /// How much bigger the shape shows.
    pub fn zoom(mut self, zoom: f32) -> Self {
        self.zoom = finite(zoom, 1.0).max(0.01);
        self
    }

    /// Goes around the shape on its own, this many turns a second.
    pub fn spin(mut self, turns_per_second: f32) -> Self {
        self.spin = finite(turns_per_second, 0.0);
        self
    }
}

/// Which way a [gradient](ParticleField::gradient) runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum GradientAxis {
    /// Left to right across the field.
    #[default]
    Horizontal,
    /// Top to bottom.
    Vertical,
    /// Near to far.
    Depth,
    /// Low to high: the hills of a terrain.
    Height,
    /// Along the shape: the first point to the last, or along a path.
    Along,
}

/// How a point of a [`ParticleField`] answers the pointer: it is pushed away and swirled, and
/// dragged by the wake the pointer leaves, then springs back to its place. Distances are in
/// logical pixels, times in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ParticlePhysics {
    /// How far from the pointer points feel it.
    pub radius: f32,
    /// How hard the pointer pushes them away (0 does not push).
    pub repulsion: f32,
    /// How hard they turn around the pointer, as in a whirlpool (0 does not turn; negative turns
    /// the other way).
    pub swirl: f32,
    /// How much the pointer's movement carries them along (0 to 1).
    pub wake: f32,
    /// How long, in seconds, the wake takes to fade.
    pub wake_fade: f32,
    /// How hard they spring back to their place.
    pub stiffness: f32,
    /// How quickly they stop wobbling.
    pub damping: f32,
    /// The farthest a point may be pushed, in logical pixels.
    pub reach: f32,
}

impl Default for ParticlePhysics {
    fn default() -> Self {
        Self::lively()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ParticlePhysics {
    /// Pushed and dragged with energy, back in about a second.
    pub const fn lively() -> Self {
        Self {
            radius: 110.0,
            repulsion: 2_600.0,
            swirl: 700.0,
            wake: 0.6,
            wake_fade: 0.7,
            stiffness: 26.0,
            damping: 5.5,
            reach: 160.0,
        }
    }

    /// Barely moved, back at once: for a field behind text.
    pub const fn gentle() -> Self {
        Self {
            radius: 80.0,
            repulsion: 900.0,
            swirl: 0.0,
            wake: 0.25,
            wake_fade: 0.4,
            stiffness: 40.0,
            damping: 9.0,
            reach: 60.0,
        }
    }

    /// Like water: little push, a long wake that swirls.
    pub const fn fluid() -> Self {
        Self {
            radius: 140.0,
            repulsion: 600.0,
            swirl: 1_400.0,
            wake: 0.9,
            wake_fade: 1.6,
            stiffness: 10.0,
            damping: 3.0,
            reach: 240.0,
        }
    }

    /// Does not answer the pointer.
    pub const fn none() -> Self {
        Self {
            radius: 0.0,
            repulsion: 0.0,
            swirl: 0.0,
            wake: 0.0,
            wake_fade: 0.5,
            stiffness: 30.0,
            damping: 6.0,
            reach: 0.0,
        }
    }

    fn active(&self) -> bool {
        self.radius > 0.0 && (self.repulsion != 0.0 || self.swirl != 0.0 || self.wake > 0.0)
    }
}

/// Thousands of points of light that form a [shape](ParticleShape), change into another, flow
/// along a path and answer the pointer with physics: a living opening, the background of a
/// dashboard, a circuit with its sectors in color.
///
/// - **Shapes.** [`new`](Self::new) gives the first one; [`morph_to`](Self::morph_to) the one
///   the points go to, with a spring or a curve of the theme's motion and a small delay of each
///   point ([`stagger`](Self::stagger)). Building it again with another shape moves the points
///   on from where they are. [`morph_progress`](Self::morph_progress) holds the change at a
///   point of its way instead, for a change that follows the scroll.
/// - **Flow.** On a path or a race track, [`flow`](Self::flow) runs the points along it, and
///   [`segments`](Self::segments) colors stretches of it, as the sectors of a lap.
/// - **Camera.** Flat by default; an [orbit](ParticleCamera::orbit) shows depth, with
///   [`fog`](Self::fog) and [`depth_of_field`](Self::depth_of_field).
/// - **Light.** [`glow`](Self::glow) and [`bloom`](Self::bloom) put a halo around each point,
///   [`intensity`](Self::intensity) brightens them, [`trail`](Self::trail) leaves echoes
///   behind what moves, [`twinkle`](Self::twinkle) makes them shimmer.
/// - **Pointer.** [`physics`](Self::physics) says how they are pushed, swirled and dragged by
///   the wake of the pointer and spring back ([`ParticlePhysics::lively`] by default).
///
/// Colors are roles of the theme: one ([`color`](Self::color)), one per point from a list
/// ([`palette`](Self::palette)) or a [`gradient`](Self::gradient). With reduced motion the
/// points rest in their shape, a change of shape is immediate and the pointer moves nothing.
/// It is decoration and screen readers skip it, unless it has a [`label`](Self::label).
///
/// ```
/// use ravenrs_widgets::{ParticleCamera, ParticleField, ParticleShape};
/// use ravenrs_style::Semantic;
///
/// // The name forms out of dust, in a gradient of the theme.
/// let opening = ParticleField::new(ParticleShape::cloud())
///     .morph_to(ParticleShape::text("RAVEN"), None)
///     .count(3_000)
///     .gradient(vec![Semantic::Accent, Semantic::Success], Default::default())
///     .bloom(0.8);
///
/// // Rolling ground seen from above, turning slowly.
/// let ground = ParticleField::new(ParticleShape::terrain(0.6))
///     .camera(ParticleCamera::orbit(0.3, 0.55).spin(0.02))
///     .fog(0.55, 1.0);
/// ```
#[derive(Clone)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ParticleField {
    from: ParticleShape,
    to: Option<ParticleShape>,
    transition: Option<Transition>,
    stagger: f32,
    swell: f32,
    progress: Option<f32>,
    count: usize,
    seed: u32,
    size: (f32, f32),
    spread: f32,
    lane: f32,
    flow: f32,
    segments: Vec<(f32, f32, Semantic)>,
    marker: Option<f32>,
    color: Semantic,
    palette: Vec<Semantic>,
    gradient: Option<(Vec<Semantic>, GradientAxis)>,
    bloom: f32,
    intensity: f32,
    twinkle: f32,
    trail: f32,
    drift: (f32, f32),
    scatter: f32,
    camera: ParticleCamera,
    fog: Option<(f32, f32)>,
    focus: Option<(f32, f32)>,
    physics: ParticlePhysics,
    padding: f32,
    width: Option<f32>,
    height: f32,
    grow: f32,
    label: Option<String>,
}

impl std::fmt::Debug for ParticleField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParticleField")
            .field("shape", &self.to.as_ref().unwrap_or(&self.from))
            .field("count", &self.count)
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ParticleField {
    /// A field of 1 500 points in `shape`, as wide as its parent allows and 240 tall.
    pub fn new(shape: ParticleShape) -> Self {
        Self {
            from: shape,
            to: None,
            transition: None,
            stagger: 0.35,
            swell: 0.08,
            progress: None,
            count: DEFAULT_COUNT,
            seed: 1,
            size: (1.0, 2.6),
            spread: 1.2,
            lane: 0.035,
            flow: 0.0,
            segments: Vec::new(),
            marker: None,
            color: Semantic::Accent,
            palette: Vec::new(),
            gradient: None,
            bloom: 0.0,
            intensity: 1.0,
            twinkle: 0.0,
            trail: 0.0,
            drift: (0.0, 0.0),
            scatter: 0.0,
            camera: ParticleCamera::flat(),
            fog: None,
            focus: None,
            physics: ParticlePhysics::lively(),
            padding: 8.0,
            width: None,
            height: 240.0,
            grow: 0.0,
            label: None,
        }
    }

    /// The shape the points go to, from the one they are in, with `transition` (the theme's
    /// gentle spring when `None`).
    pub fn morph_to(mut self, shape: ParticleShape, transition: Option<Transition>) -> Self {
        self.to = Some(shape);
        self.transition = transition;
        self
    }

    /// Holds a change of shape at this point of its way, from 0 (the first shape) to 1 (the
    /// second), instead of letting it run: for a change that follows the scroll or a slider.
    pub fn morph_progress(mut self, progress: f32) -> Self {
        self.progress = progress.is_finite().then(|| progress.clamp(0.0, 1.0));
        self
    }

    /// How much later, in seconds, the last point starts moving than the first (0.35 by
    /// default): the swarm that makes a change feel alive.
    pub fn stagger(mut self, seconds: f32) -> Self {
        self.stagger = finite(seconds, 0.35).max(0.0);
        self
    }

    /// How far the swarm swells out on its way from one shape to the other, as a part of the
    /// field (0.08 by default; 0 goes straight).
    pub fn swell(mut self, amount: f32) -> Self {
        self.swell = finite(amount, 0.08).clamp(0.0, 1.0);
        self
    }

    /// How many points (1 500 by default, at most [`MAX_PARTICLES`]). None draws nothing.
    pub fn count(mut self, count: usize) -> Self {
        self.count = count.min(MAX_PARTICLES);
        self
    }

    /// Another arrangement of the same shapes.
    pub fn seed(mut self, seed: u32) -> Self {
        self.seed = seed;
        self
    }

    /// The smallest and the largest point, in logical pixels (1 and 2.6 by default).
    pub fn size(mut self, min: f32, max: f32) -> Self {
        let min = finite(min, 1.0).max(0.1);
        self.size = (min, finite(max, 2.6).max(min));
        self
    }

    /// How far each point wanders around its place, in logical pixels (1.2 by default).
    pub fn spread(mut self, pixels: f32) -> Self {
        self.spread = finite(pixels, 1.2).max(0.0);
        self
    }

    /// How wide the band of points along a path is, as a part of the field (0.035 by default).
    pub fn lane(mut self, width: f32) -> Self {
        self.lane = finite(width, 0.035).max(0.0);
        self
    }

    /// Runs the points along a path or a race track, this part of it a second (0.05 goes round
    /// in 20 seconds; negative goes back).
    pub fn flow(mut self, speed: f32) -> Self {
        self.flow = finite(speed, 0.0);
        self
    }

    /// Colors stretches of a path, each from one part of it to another (0 to 1) in a role of the
    /// theme: the sectors of a lap.
    pub fn segments(mut self, segments: Vec<(f32, f32, Semantic)>) -> Self {
        self.segments = segments.into_iter().filter(|(a, b, _)| a.is_finite() && b.is_finite()).collect();
        self
    }

    /// A brighter point this far along a path (0 to 1): where things are now. On a race track
    /// it is the car.
    pub fn marker(mut self, fraction: f32) -> Self {
        self.marker = fraction.is_finite().then(|| fraction.rem_euclid(1.0));
        self
    }

    /// The points' color (the accent by default).
    pub fn color(mut self, color: Semantic) -> Self {
        self.color = color;
        self
    }

    /// Each point takes one of these colors.
    pub fn palette(mut self, colors: Vec<Semantic>) -> Self {
        self.palette = colors;
        self
    }

    /// The points go from one color to the next along `axis`.
    pub fn gradient(mut self, colors: Vec<Semantic>, axis: GradientAxis) -> Self {
        self.gradient = (!colors.is_empty()).then_some((colors, axis));
        self
    }

    /// A soft halo around each point (off by default).
    pub fn glow(mut self, on: bool) -> Self {
        self.bloom = if on { 0.8 } else { 0.0 };
        self
    }

    /// How strong the halo around each point is, from 0 (none) to about 2.
    pub fn bloom(mut self, strength: f32) -> Self {
        self.bloom = finite(strength, 0.0).clamp(0.0, 4.0);
        self
    }

    /// How bright the points are (1 by default): above 1 they lose their transparency.
    pub fn intensity(mut self, intensity: f32) -> Self {
        self.intensity = finite(intensity, 1.0).clamp(0.0, 4.0);
        self
    }

    /// How much the points shimmer, from 0 (steady) to 1.
    pub fn twinkle(mut self, amount: f32) -> Self {
        self.twinkle = finite(amount, 0.0).clamp(0.0, 1.0);
        self
    }

    /// Echoes behind what moves, from 0 (none) to 1 (long): the light of a long exposure.
    pub fn trail(mut self, amount: f32) -> Self {
        self.trail = finite(amount, 0.0).clamp(0.0, 1.0);
        self
    }

    /// Carries a [cloud](ParticleShape::cloud) across the field, this part of it a second on
    /// each axis, coming back in on the other side: dust rising, snow falling, rain.
    pub fn drift(mut self, across: f32, down: f32) -> Self {
        self.drift = (finite(across, 0.0), finite(down, 0.0));
        self
    }

    /// Throws the points out of their shape, from 0 (in place) to 1 (far): an explosion, or a
    /// shape that gathers when it goes back to 0.
    pub fn scatter(mut self, amount: f32) -> Self {
        self.scatter = finite(amount, 0.0).clamp(0.0, 2.0);
        self
    }

    /// Where it is seen from (flat by default).
    pub fn camera(mut self, camera: ParticleCamera) -> Self {
        self.camera = camera;
        self
    }

    /// Far points fade, from `near` to `far` (0 is the nearest point, 1 the farthest).
    pub fn fog(mut self, near: f32, far: f32) -> Self {
        let near = finite(near, 0.5).clamp(0.0, 1.0);
        self.fog = Some((near, finite(far, 1.0).clamp(near, 1.0)));
        self
    }

    /// Points away from `focus` (0 near to 1 far) blur into larger, fainter disks, by `amount`.
    pub fn depth_of_field(mut self, focus: f32, amount: f32) -> Self {
        self.focus = Some((finite(focus, 0.5).clamp(0.0, 1.0), finite(amount, 1.0).clamp(0.0, 4.0)));
        self
    }

    /// How the points answer the pointer.
    pub fn physics(mut self, physics: ParticlePhysics) -> Self {
        self.physics = physics;
        self
    }

    /// Room kept free around the shape, in logical pixels (8 by default).
    pub fn padding(mut self, pixels: f32) -> Self {
        self.padding = finite(pixels, 8.0).max(0.0);
        self
    }

    /// Its width in logical pixels (as wide as its parent allows by default).
    pub fn width(mut self, width: f32) -> Self {
        self.width = width.is_finite().then_some(width.max(0.0));
        self
    }

    /// Its height in logical pixels (240 by default).
    pub fn height(mut self, height: f32) -> Self {
        self.height = finite(height, 240.0).max(0.0);
        self
    }

    /// How much of the free height of the column it is in it takes (none by default): as tall as
    /// its parent lets it, and never less than its [`height`](Self::height).
    pub fn grow(mut self, grow: f32) -> Self {
        self.grow = finite(grow, 0.0).max(0.0);
        self
    }

    /// Makes it an image screen readers hear with this name, instead of decoration.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

/// A path in the shapes' space, measured so that a point can be found by how far along it is.
#[derive(Debug)]
struct Line {
    points: Vec<[f32; 2]>,
    /// How far along each point is, from 0 to 1.
    along: Vec<f32>,
    closed: bool,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Line {
    /// The line through `points`, given from 0 to 1 across the field; `aspect` is how much wider
    /// than tall the field is taken to be when measuring it.
    fn new(points: &[Point], closed: bool, aspect: f32) -> Option<Self> {
        let mut points: Vec<[f32; 2]> = points
            .iter()
            .filter(|p| p.x.is_finite() && p.y.is_finite())
            .map(|p| [p.x * 2.0 - 1.0, p.y * 2.0 - 1.0])
            .collect();
        if points.len() < 2 {
            return None;
        }
        if closed {
            points.push(points[0]);
        }
        let mut along = vec![0.0];
        let mut total = 0.0;
        for pair in points.windows(2) {
            total += ((pair[1][0] - pair[0][0]) * aspect).hypot(pair[1][1] - pair[0][1]);
            along.push(total);
        }
        if total <= 1e-6 {
            return None;
        }
        along.iter_mut().for_each(|a| *a /= total);
        Some(Self { points, along, closed })
    }

    /// The point `u` of the way along (wrapping round on a closed line), and the normal there.
    fn at(&self, u: f32) -> ([f32; 2], [f32; 2]) {
        let u = if self.closed { u.rem_euclid(1.0) } else { u.clamp(0.0, 1.0) };
        let k = self.along.partition_point(|a| *a <= u).clamp(1, self.points.len() - 1);
        let (a, b) = (self.points[k - 1], self.points[k]);
        let span = (self.along[k] - self.along[k - 1]).max(1e-6);
        let t = ((u - self.along[k - 1]) / span).clamp(0.0, 1.0);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = dx.hypot(dy).max(1e-6);
        ([a[0] + dx * t, a[1] + dy * t], [-dy / length, dx / length])
    }
}

/// How the points of a part of a shape move.
#[derive(Debug)]
enum Motion {
    /// They stay where they were put (or drift, for a cloud).
    Still,
    /// Along a line: `[how far along, which side, what]`, where what is 0 for a point that
    /// flows, 1 for a kerb and 2 for the car.
    Line(Line),
    /// In the cells of a dot matrix, frame by frame: the corner of each lit cell, per frame.
    Cells { frames: Vec<Vec<[f32; 2]>>, cell: [f32; 2], fps: f32 },
    /// On the edges of a turning tesseract: `[edge, how far along it, _]`.
    Tesseract { speed: f32 },
}

/// One shape of the points `range`, as it was sampled.
#[derive(Debug)]
struct Layer {
    range: std::ops::Range<usize>,
    motion: Motion,
    /// How much wider than tall a flat shape is; `None` takes the field's.
    aspect: Option<f32>,
    /// It has depth: it goes through the camera and fits the shorter side.
    solid: bool,
    /// Laid on the ground, with these hills.
    ground: Option<f32>,
    /// It is a cloud: what [`ParticleField::drift`] moves.
    cloud: bool,
}

/// A shape turned into as many points as the field has.
#[derive(Debug, Default)]
struct Sampled {
    layers: Vec<Layer>,
    /// Per point: where it is, or what its motion needs.
    param: Vec<[f32; 3]>,
    part: Vec<Part>,
}

/// The height of the ground at `x`, `z`: up is negative, as on the screen.
fn ground_height(hills: f32, x: f32, z: f32) -> f32 {
    -hills * 0.28 * ((x * 2.3 + 0.4).sin() * (z * 1.7).cos() + 0.5 * (x * 4.1 - z * 3.3).sin())
}

/// The lit cells of `lines` of dot-matrix text, as `(column, row)`, and the size in cells.
fn text_cells(text: &str) -> (Vec<(usize, usize)>, usize, usize) {
    let lines: Vec<Vec<char>> = text.lines().map(|line| line.chars().collect()).collect();
    let longest = lines.iter().map(Vec::len).max().unwrap_or(0);
    let columns = (longest * (particle_font::COLUMNS + 1)).saturating_sub(1).max(1);
    let rows = (lines.len() * (particle_font::ROWS + 1)).saturating_sub(1).max(1);
    let mut cells = Vec::new();
    for (line_index, line) in lines.iter().enumerate() {
        // Each line in the middle of the longest.
        let indent = (longest - line.len()) * (particle_font::COLUMNS + 1) / 2;
        for (index, letter) in line.iter().enumerate() {
            for row in 0..particle_font::ROWS {
                for column in 0..particle_font::COLUMNS {
                    if particle_font::lit(*letter, column, row) {
                        cells.push((
                            indent + index * (particle_font::COLUMNS + 1) + column,
                            line_index * (particle_font::ROWS + 1) + row,
                        ));
                    }
                }
            }
        }
    }
    (cells, columns, rows)
}

/// The lit cells of each frame of a sprite, and the size in cells of the largest.
fn sprite_cells(frames: &[String]) -> (Vec<Vec<(usize, usize)>>, usize, usize) {
    let mut columns = 1;
    let mut rows = 1;
    let cells = frames
        .iter()
        .map(|frame| {
            let mut lit = Vec::new();
            for (row, line) in frame.lines().enumerate() {
                rows = rows.max(row + 1);
                for (column, c) in line.chars().enumerate() {
                    columns = columns.max(column + 1);
                    if c != '.' && !c.is_whitespace() {
                        lit.push((column, row));
                    }
                }
            }
            lit
        })
        .filter(|lit: &Vec<(usize, usize)>| !lit.is_empty())
        .collect();
    (cells, columns, rows)
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Sampled {
    /// `shape` as `count` points.
    fn of(shape: &ParticleShape, count: usize, seed: u32) -> Self {
        let mut sampled = Self::default();
        sampled.add(shape, count, seed);
        sampled
    }

    fn add(&mut self, shape: &ParticleShape, count: usize, seed: u32) {
        let start = self.param.len();
        let h = |i: usize, k: u32| noise(i as u32, k, seed);
        let layer = |me: &mut Self, motion: Motion, aspect: Option<f32>, solid: bool, cloud: bool| {
            me.layers.push(Layer {
                range: start..me.param.len(),
                motion,
                aspect: if shape.ground.is_some() { None } else { aspect },
                solid: solid || shape.ground.is_some(),
                ground: shape.ground,
                cloud,
            });
        };
        let cloud = |me: &mut Self| {
            for i in 0..count {
                me.param.push([h(i, 1) * 2.0 - 1.0, h(i, 2) * 2.0 - 1.0, h(i, 3) * 2.0 - 1.0]);
                me.part.push(Part::Base);
            }
        };
        match &shape.kind {
            ShapeKind::Cloud => {
                cloud(self);
                layer(self, Motion::Still, None, false, true);
            }
            ShapeKind::Rect(area) => {
                for i in 0..count {
                    let x = area.x() + area.width() * h(i, 1);
                    let y = area.y() + area.height() * h(i, 2);
                    self.param.push([x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0]);
                    self.part.push(Part::Base);
                }
                layer(self, Motion::Still, None, false, false);
            }
            ShapeKind::Grid { columns, rows } => {
                let (columns, rows) = (*columns as usize, *rows as usize);
                let (w, ht) = (1.0 / columns as f32, 1.0 / rows as f32);
                for i in 0..count {
                    let cell = i % (columns * rows);
                    let (c, r) = (cell % columns, cell / columns);
                    let x = (c as f32 + 0.08 + 0.84 * h(i, 1)) * w;
                    let y = (r as f32 + 0.08 + 0.84 * h(i, 2)) * ht;
                    self.param.push([x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0]);
                    self.part.push(Part::Base);
                }
                layer(self, Motion::Still, None, false, false);
            }
            ShapeKind::Circle => {
                for i in 0..count {
                    let angle = (i as f32 + h(i, 1)) / count.max(1) as f32 * std::f32::consts::TAU;
                    let radius = 0.9 + (h(i, 2) - 0.5) * 0.08;
                    self.param.push([angle.cos() * radius, angle.sin() * radius, 0.0]);
                    self.part.push(Part::Base);
                }
                layer(self, Motion::Still, Some(1.0), false, false);
            }
            ShapeKind::Path { points, closed, aspect } => {
                match Line::new(points, *closed, aspect.unwrap_or(1.0)) {
                    Some(line) => {
                        for i in 0..count {
                            let u = (i as f32 + h(i, 1) * 0.9) / count.max(1) as f32;
                            self.param.push([u, h(i, 2) * 2.0 - 1.0, 0.0]);
                            self.part.push(Part::Base);
                        }
                        layer(self, Motion::Line(line), *aspect, false, false);
                    }
                    None => {
                        cloud(self);
                        layer(self, Motion::Still, None, false, true);
                    }
                }
            }
            ShapeKind::Racetrack { points, kerbs } => match Line::new(points, true, 1.0) {
                Some(line) => {
                    let car = (count / 16).clamp(usize::from(count > 0), 400);
                    let kerb = if *kerbs { count / 5 } else { 0 };
                    for i in 0..count {
                        let (param, part) = if i < car {
                            ([(h(i, 1) - 0.5) * 0.012, (h(i, 2) - 0.5) * 0.9, 2.0], Part::Marker)
                        } else if i < car + kerb {
                            let u = h(i, 1);
                            let side = if h(i, 2) < 0.5 { -1.0 } else { 1.0 };
                            let stripe = ((u * 90.0) as u32).is_multiple_of(2);
                            ([u, side, 1.0], if stripe { Part::Danger } else { Part::Ink })
                        } else {
                            ([h(i, 1), h(i, 2) * 2.0 - 1.0, 0.0], Part::Base)
                        };
                        self.param.push(param);
                        self.part.push(part);
                    }
                    layer(self, Motion::Line(line), None, false, false);
                }
                None => {
                    cloud(self);
                    layer(self, Motion::Still, None, false, true);
                }
            },
            ShapeKind::Text(text) => {
                let (cells, columns, rows) = text_cells(text);
                self.cells(vec![cells], columns, rows, 0.0, count, seed, start, shape);
            }
            ShapeKind::Sprite { frames, fps } => {
                let (cells, columns, rows) = sprite_cells(frames);
                self.cells(cells, columns, rows, *fps, count, seed, start, shape);
            }
            ShapeKind::Points(points) => {
                let usable: Vec<&[f32; 3]> =
                    points.iter().filter(|p| p.iter().all(|v| v.is_finite())).collect();
                if usable.is_empty() {
                    cloud(self);
                    layer(self, Motion::Still, None, false, true);
                } else {
                    for i in 0..count {
                        let p = usable[i % usable.len()];
                        let jitter = |k| (h(i, k) - 0.5) * 0.01;
                        self.param.push([p[0] + jitter(1), p[1] + jitter(2), p[2] + jitter(3)]);
                        self.part.push(Part::Base);
                    }
                    layer(self, Motion::Still, Some(1.0), true, false);
                }
            }
            ShapeKind::Sphere => {
                let golden = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
                for i in 0..count {
                    let y = 1.0 - (i as f32 + 0.5) / count.max(1) as f32 * 2.0;
                    let r = (1.0 - y * y).max(0.0).sqrt();
                    let angle = golden * i as f32;
                    self.param.push([angle.cos() * r * 0.9, y * 0.9, angle.sin() * r * 0.9]);
                    self.part.push(Part::Base);
                }
                layer(self, Motion::Still, Some(1.0), true, false);
            }
            ShapeKind::Terrain { hills } => {
                let side = (count as f32).sqrt().ceil().max(1.0) as usize;
                for i in 0..count {
                    let (c, r) = (i % side, i / side);
                    let x = (c as f32 + h(i, 1) * 0.7) / side as f32 * 2.0 - 1.0;
                    let z = (r as f32 + h(i, 2) * 0.7) / side as f32 * 2.0 - 1.0;
                    self.param.push([x, ground_height(*hills, x, z), z]);
                    self.part.push(Part::Base);
                }
                layer(self, Motion::Still, Some(1.0), true, false);
            }
            ShapeKind::Tesseract { speed } => {
                for i in 0..count {
                    self.param.push([(i % 32) as f32, h(i, 1), 0.0]);
                    self.part.push(Part::Base);
                }
                layer(self, Motion::Tesseract { speed: *speed }, Some(1.0), true, false);
            }
            ShapeKind::Layered(layers) => {
                let usable: Vec<&(ParticleShape, f32)> =
                    layers.iter().filter(|(_, w)| w.is_finite() && *w > 0.0).collect();
                let total: f32 = usable.iter().map(|(_, w)| w).sum();
                if usable.is_empty() {
                    cloud(self);
                    layer(self, Motion::Still, None, false, true);
                    return;
                }
                let mut given = 0;
                for (index, (inner, weight)) in usable.iter().enumerate() {
                    let share = if index + 1 == usable.len() {
                        count - given
                    } else {
                        ((count as f32 * weight / total).round() as usize).min(count - given)
                    };
                    given += share;
                    self.add(inner, share, seed.wrapping_add(index as u32 * 7_919));
                }
            }
        }
    }

    /// The points of a dot matrix: each one in a lit cell of each frame, a little inside it.
    #[allow(clippy::too_many_arguments, reason = "the parts of a matrix, said once")]
    fn cells(
        &mut self,
        frames: Vec<Vec<(usize, usize)>>,
        columns: usize,
        rows: usize,
        fps: f32,
        count: usize,
        seed: u32,
        start: usize,
        shape: &ParticleShape,
    ) {
        let frames: Vec<Vec<(usize, usize)>> = frames.into_iter().filter(|lit| !lit.is_empty()).collect();
        if frames.is_empty() {
            let cloud = ParticleShape::cloud();
            self.add(&cloud, count, seed);
            return;
        }
        let cell = [2.0 / columns as f32, 2.0 / rows as f32];
        let corners = frames
            .into_iter()
            .map(|lit| {
                lit.into_iter().map(|(c, r)| [c as f32 * cell[0] - 1.0, r as f32 * cell[1] - 1.0]).collect()
            })
            .collect();
        for i in 0..count {
            let h = |k| noise(i as u32, k, seed);
            self.param.push([0.12 + 0.76 * h(1), 0.12 + 0.76 * h(2), 0.0]);
            self.part.push(Part::Base);
        }
        self.layers.push(Layer {
            range: start..self.param.len(),
            motion: Motion::Cells { frames: corners, cell, fps },
            aspect: if shape.ground.is_some() { None } else { Some(columns as f32 / rows as f32) },
            solid: shape.ground.is_some(),
            ground: shape.ground,
            cloud: false,
        });
    }

    fn layer_of(&self, i: usize) -> Option<&Layer> {
        self.layers.iter().find(|layer| layer.range.contains(&i))
    }
}

/// The sixteen corners of a tesseract and its 32 edges, as pairs of corners.
fn tesseract_edge(edge: usize) -> (usize, usize) {
    let mut found = 0;
    for a in 0..16_usize {
        for bit in 0..4 {
            let b = a ^ (1 << bit);
            if a < b {
                if found == edge {
                    return (a, b);
                }
                found += 1;
            }
        }
    }
    (0, 1)
}

fn tesseract_corner(corner: usize) -> [f32; 4] {
    let sign = |bit: usize| if corner & (1 << bit) != 0 { 1.0 } else { -1.0 };
    [sign(0), sign(1), sign(2), sign(3)]
}

/// What a frame needs to place the points: everything but the shapes.
#[derive(Clone, Copy)]
struct Placing {
    lane: f32,
    flow: f32,
    car: Option<f32>,
    drift: (f32, f32),
}

#[cfg_attr(feature = "live", ravenrs_live::expose(part = "part1"))]
impl Sampled {
    /// Where point `i` is in its shape at `time`, in the shapes' space, and how far along its
    /// shape it is (0 to 1).
    fn target(&self, i: usize, layer: &Layer, time: f32, placing: Placing, count: usize) -> ([f32; 3], f32) {
        let p = self.param[i];
        let along = (i - layer.range.start) as f32 / layer.range.len().max(1) as f32;
        let (point, along) = match &layer.motion {
            Motion::Still if layer.cloud => {
                let wrap = |v: f32| (v + 1.0).rem_euclid(2.0) - 1.0;
                (
                    [
                        wrap(p[0] + placing.drift.0 * 2.0 * time),
                        wrap(p[1] + placing.drift.1 * 2.0 * time),
                        p[2],
                    ],
                    along,
                )
            }
            Motion::Still => (p, along),
            Motion::Line(line) => {
                let (u, side) = match p[2] as u8 {
                    1 => (p[0], p[1] * placing.lane * 2.0 * 1.35),
                    2 => (placing.car.unwrap_or(placing.flow * time) + p[0], p[1] * placing.lane),
                    _ => (p[0] + placing.flow * time, p[1] * placing.lane * 2.0),
                };
                let (at, normal) = line.at(u);
                ([at[0] + normal[0] * side, at[1] + normal[1] * side, 0.0], u.rem_euclid(1.0))
            }
            Motion::Cells { frames, cell, fps } => {
                let corner = |frame: &Vec<[f32; 2]>| {
                    let c = frame[i % frame.len()];
                    [c[0] + cell[0] * p[0], c[1] + cell[1] * p[1], 0.0]
                };
                if frames.len() < 2 || *fps <= 0.0 {
                    (corner(&frames[0]), along)
                } else {
                    let running = time * fps;
                    let now = running.floor() as usize % frames.len();
                    let blend = smoothstep(0.55, 1.0, running.fract());
                    (lerp3(corner(&frames[now]), corner(&frames[(now + 1) % frames.len()]), blend), along)
                }
            }
            Motion::Tesseract { speed } => {
                let (a, b) = tesseract_edge(p[0] as usize);
                let (a, b) = (tesseract_corner(a), tesseract_corner(b));
                let v: Vec<f32> = (0..4).map(|k| a[k] + (b[k] - a[k]) * p[1]).collect();
                let angle = time * speed / 60.0 * std::f32::consts::TAU;
                let (s1, c1) = angle.sin_cos();
                let (s2, c2) = (angle * 0.7).sin_cos();
                let (x, w) = (v[0] * c1 - v[3] * s1, v[0] * s1 + v[3] * c1);
                let (y, z) = (v[1] * c2 - v[2] * s2, v[1] * s2 + v[2] * c2);
                let k = 1.6 / (2.8 - w) * 0.42;
                ([x * k, y * k, z * k], along)
            }
        };
        let _ = count;
        let point = match layer.ground {
            Some(hills) => [point[0], ground_height(hills, point[0], point[1]), point[1]],
            None => point,
        };
        (point, along)
    }
}

/// The colors of a field, read from the theme when it is built.
#[derive(Clone)]
struct Colors {
    base: Color,
    palette: Vec<Color>,
    /// The gradient worked out in steps, and the way it runs.
    gradient: Option<(Vec<Color>, GradientAxis)>,
    segments: Vec<(f32, f32, Color)>,
    danger: Color,
    ink: Color,
    marker: Color,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Colors {
    fn of(field: &ParticleField, theme: &Theme) -> Self {
        let gradient = field.gradient.as_ref().map(|(roles, axis)| {
            let stops: Vec<Color> = roles.iter().map(|r| theme.color(*r)).collect();
            let steps = (0..GRADIENT_STEPS)
                .map(|k| {
                    let t = k as f32 / (GRADIENT_STEPS - 1) as f32 * (stops.len() - 1) as f32;
                    let at = (t.floor() as usize).min(stops.len() - 1);
                    let next = (at + 1).min(stops.len() - 1);
                    stops[at].lerp(stops[next], t - at as f32)
                })
                .collect();
            (steps, *axis)
        });
        Self {
            base: theme.color(field.color),
            palette: field.palette.iter().map(|r| theme.color(*r)).collect(),
            gradient,
            segments: field.segments.iter().map(|(a, b, r)| (*a, *b, theme.color(*r))).collect(),
            danger: theme.color(Semantic::Danger),
            ink: theme.color(Semantic::Ink),
            marker: theme.color(Semantic::Ink),
        }
    }
}

/// Where a point lands on the screen, how much bigger it shows and how far it is (0 to 1).
#[derive(Clone, Copy, Debug)]
struct Placed {
    at: Point,
    scale: f32,
    depth: f32,
}

/// Takes a point of the shapes' space to the screen, through the camera.
fn place(
    p: [f32; 3],
    layer: &Layer,
    frame: Rect,
    camera: &ParticleCamera,
    padding: f32,
    time: f32,
) -> Option<Placed> {
    let inner = Rect::new(
        frame.x() + padding,
        frame.y() + padding,
        (frame.width() - padding * 2.0).max(1.0),
        (frame.height() - padding * 2.0).max(1.0),
    );
    let (cx, cy) = (inner.x() + inner.width() / 2.0, inner.y() + inner.height() / 2.0);
    if !layer.solid && !camera.perspective {
        let (half_w, half_h) = match layer.aspect {
            Some(aspect) => {
                let w = inner.width().min(inner.height() * aspect);
                (w / 2.0, w / aspect / 2.0)
            }
            None => (inner.width() / 2.0, inner.height() / 2.0),
        };
        return Some(Placed {
            at: Point::new(cx + p[0] * half_w * camera.zoom, cy + p[1] * half_h * camera.zoom),
            scale: 1.0,
            depth: (p[2] + 1.0) / 2.0,
        });
    }
    // A flat shape seen through a camera keeps its proportions.
    let p = match (layer.solid, layer.aspect) {
        (false, Some(aspect)) if aspect > 1.0 => [p[0], p[1] / aspect, p[2]],
        (false, Some(aspect)) => [p[0] * aspect, p[1], p[2]],
        (false, None) => [
            p[0] * inner.width() / inner.width().max(inner.height()),
            p[1] * inner.height() / inner.width().max(inner.height()),
            p[2],
        ],
        _ => p,
    };
    let yaw = camera.yaw + camera.spin * time * std::f32::consts::TAU;
    let (sy, cyaw) = yaw.sin_cos();
    let (x, z) = (p[0] * cyaw + p[2] * sy, -p[0] * sy + p[2] * cyaw);
    let (sp, cp) = camera.pitch.sin_cos();
    let (y, z) = (p[1] * cp - z * sp, p[1] * sp + z * cp);
    let half = inner.width().min(inner.height()) / 2.0 * camera.zoom;
    let (scale, depth) = if camera.perspective {
        let away = z + camera.distance;
        if away < 0.15 {
            return None;
        }
        (camera.distance / away, ((away - (camera.distance - 1.5)) / 3.0).clamp(0.0, 1.0))
    } else {
        (1.0, ((z + 1.5) / 3.0).clamp(0.0, 1.0))
    };
    Some(Placed { at: Point::new(cx + x * scale * half, cy + y * scale * half), scale, depth })
}

/// The state of the physics between frames: how far each point was pushed and how fast it goes,
/// and the wake the pointer leaves.
#[derive(Default)]
struct Physics {
    offset: Vec<[f32; 2]>,
    speed: Vec<[f32; 2]>,
    wake: Vec<[f32; 2]>,
    last_time: Option<f64>,
    last_pointer: Option<Point>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Physics {
    fn fit(&mut self, count: usize) {
        if self.offset.len() != count {
            self.offset = vec![[0.0; 2]; count];
            self.speed = vec![[0.0; 2]; count];
        }
        if self.wake.len() != WAKE_COLUMNS * WAKE_ROWS {
            self.wake = vec![[0.0; 2]; WAKE_COLUMNS * WAKE_ROWS];
        }
    }

    fn wake_cell(frame: Rect, at: Point) -> Option<usize> {
        let c = ((at.x - frame.x()) / frame.width().max(1.0) * WAKE_COLUMNS as f32).floor();
        let r = ((at.y - frame.y()) / frame.height().max(1.0) * WAKE_ROWS as f32).floor();
        (c >= 0.0 && r >= 0.0 && (c as usize) < WAKE_COLUMNS && (r as usize) < WAKE_ROWS)
            .then(|| r as usize * WAKE_COLUMNS + c as usize)
    }

    /// Moves the wake on by `dt`: it fades, and the pointer's movement goes into it.
    fn stir(&mut self, frame: Rect, pointer: Option<Point>, dt: f32, rules: &ParticlePhysics) {
        let fade = (-dt / rules.wake_fade.max(0.05)).exp();
        self.wake.iter_mut().for_each(|v| {
            v[0] *= fade;
            v[1] *= fade;
        });
        let (Some(now), Some(before)) = (pointer, self.last_pointer) else { return };
        let moved = [(now.x - before.x) / dt.max(1e-3), (now.y - before.y) / dt.max(1e-3)];
        let (cell_w, cell_h) = (frame.width() / WAKE_COLUMNS as f32, frame.height() / WAKE_ROWS as f32);
        for r in 0..WAKE_ROWS {
            for c in 0..WAKE_COLUMNS {
                let middle =
                    Point::new(frame.x() + (c as f32 + 0.5) * cell_w, frame.y() + (r as f32 + 0.5) * cell_h);
                let distance = (middle.x - now.x).hypot(middle.y - now.y);
                if distance < rules.radius {
                    let weight = (1.0 - distance / rules.radius).powi(2) * (dt * 14.0).min(1.0);
                    let v = &mut self.wake[r * WAKE_COLUMNS + c];
                    v[0] += (moved[0] - v[0]) * weight;
                    v[1] += (moved[1] - v[1]) * weight;
                }
            }
        }
    }

    /// Moves point `i`, at `at` before the physics, on by `dt`.
    fn step(
        &mut self,
        i: usize,
        at: Point,
        frame: Rect,
        pointer: Option<Point>,
        dt: f32,
        rules: &ParticlePhysics,
    ) {
        let (d, v) = (self.offset[i], self.speed[i]);
        let here = Point::new(at.x + d[0], at.y + d[1]);
        let mut force =
            [-rules.stiffness * d[0] - rules.damping * v[0], -rules.stiffness * d[1] - rules.damping * v[1]];
        if let Some(pointer) = pointer {
            let (rx, ry) = (here.x - pointer.x, here.y - pointer.y);
            let distance = rx.hypot(ry);
            if distance < rules.radius && distance > 0.5 {
                let near = (1.0 - distance / rules.radius).powi(2);
                let (ux, uy) = (rx / distance, ry / distance);
                force[0] += (ux * rules.repulsion - uy * rules.swirl) * near;
                force[1] += (uy * rules.repulsion + ux * rules.swirl) * near;
            }
        }
        if let Some(cell) = Self::wake_cell(frame, here) {
            let w = self.wake[cell];
            force[0] += (w[0] * rules.wake - v[0]) * rules.wake * 6.0;
            force[1] += (w[1] * rules.wake - v[1]) * rules.wake * 6.0;
        }
        let v = [v[0] + force[0] * dt, v[1] + force[1] * dt];
        let mut d = [d[0] + v[0] * dt, d[1] + v[1] * dt];
        let length = d[0].hypot(d[1]);
        if length > rules.reach && length > 0.0 {
            d = [d[0] / length * rules.reach, d[1] / length * rules.reach];
        }
        self.offset[i] = d;
        self.speed[i] = v;
    }
}

/// A point ready to draw.
#[derive(Clone, Copy, Debug)]
struct Drawn {
    at: Point,
    color: Color,
    size: f32,
    alpha: f32,
}

/// What the paint of a field needs, worked out when it was built.
struct Model {
    from: Rc<Sampled>,
    to: Rc<Sampled>,
    /// When the change from `from` to `to` began.
    start: f64,
    transition: Transition,
    field: ParticleField,
    colors: Colors,
    reduced: bool,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Model {
    fn placing(&self) -> Placing {
        let f = &self.field;
        Placing { lane: f.lane, flow: f.flow, car: f.marker, drift: f.drift }
    }

    /// How far point `i` has gone from its first shape to its second at `time`.
    fn progress(&self, i: usize, time: f64) -> f32 {
        if self.reduced || Rc::ptr_eq(&self.from, &self.to) {
            return 1.0;
        }
        if let Some(progress) = self.field.progress {
            return progress;
        }
        let late = noise(i as u32, 11, self.field.seed) * self.field.stagger;
        eased(self.transition, (time - self.start) as f32 - late)
    }

    /// Point `i` on the screen at `time`, before the physics, with how far along its shape it
    /// is and its height in its shape.
    fn position(&self, i: usize, frame: Rect, time: f64) -> Option<(Placed, f32, f32, Part)> {
        let f = &self.field;
        let t = if self.reduced { 0.0 } else { time as f32 };
        let at = |sampled: &Sampled| {
            let layer = sampled.layer_of(i)?;
            let (point, along) = sampled.target(i, layer, t, self.placing(), f.count);
            let placed = place(point, layer, frame, &f.camera, f.padding, t)?;
            Some((placed, along, point[1], sampled.part[i]))
        };
        let progress = self.progress(i, time);
        let (mut placed, along, height, part) = if progress >= 1.0 {
            at(&self.to)?
        } else if progress <= 0.0 {
            at(&self.from)?
        } else {
            let (a, along_a, height_a, part_a) = at(&self.from)?;
            let (b, along_b, height_b, part_b) = at(&self.to)?;
            let mix = |x: f32, y: f32| x + (y - x) * progress;
            let mut placed = Placed {
                at: Point::new(mix(a.at.x, b.at.x), mix(a.at.y, b.at.y)),
                scale: mix(a.scale, b.scale),
                depth: mix(a.depth, b.depth),
            };
            // On the way, the swarm swells out and comes back.
            let swell = (progress * std::f32::consts::PI).sin() * frame.width().min(frame.height()) * f.swell;
            let angle = noise(i as u32, 12, f.seed) * std::f32::consts::TAU;
            placed.at = Point::new(placed.at.x + angle.cos() * swell, placed.at.y + angle.sin() * swell);
            let part = if progress < 0.5 { part_a } else { part_b };
            (placed, mix(along_a, along_b), mix(height_a, height_b), part)
        };
        let h = |k| noise(i as u32, k, f.seed);
        if f.scatter > 0.0 {
            let angle = h(13) * std::f32::consts::TAU;
            let reach = f.scatter * frame.width().max(frame.height()) * 0.5 * (0.3 + 0.7 * h(14));
            placed.at = Point::new(placed.at.x + angle.cos() * reach, placed.at.y + angle.sin() * reach);
        }
        if f.spread > 0.0 && !self.reduced {
            let (f1, f2) = (0.6 + h(15), 0.6 + h(16));
            let (p1, p2) = (h(17) * std::f32::consts::TAU, h(18) * std::f32::consts::TAU);
            placed.at = Point::new(
                placed.at.x + (t_of(time) * f1 + p1).sin() * f.spread,
                placed.at.y + (t_of(time) * f2 + p2).cos() * f.spread,
            );
        }
        Some((placed, along, height, part))
    }

    /// Point `i` drawn at `at` (already moved by the physics).
    #[allow(clippy::too_many_arguments, reason = "what one point is, said once")]
    fn drawn(
        &self,
        i: usize,
        placed: Placed,
        along: f32,
        height: f32,
        part: Part,
        frame: Rect,
        time: f64,
    ) -> Drawn {
        let f = &self.field;
        let c = &self.colors;
        let h = |k| noise(i as u32, k, f.seed);
        let color = match part {
            Part::Danger => c.danger,
            Part::Ink => c.ink,
            Part::Marker => c.marker,
            Part::Base => {
                let segment = c.segments.iter().find(|(a, b, _)| along >= *a && along < *b).map(|s| s.2);
                match (segment, &c.gradient) {
                    (Some(color), _) => color,
                    (None, Some((steps, axis))) => {
                        let t = match axis {
                            GradientAxis::Horizontal => (placed.at.x - frame.x()) / frame.width().max(1.0),
                            GradientAxis::Vertical => (placed.at.y - frame.y()) / frame.height().max(1.0),
                            GradientAxis::Depth => placed.depth,
                            GradientAxis::Height => 0.5 - height * 1.6,
                            GradientAxis::Along => along,
                        };
                        steps[((t.clamp(0.0, 1.0) * (steps.len() - 1) as f32).round() as usize)
                            .min(steps.len() - 1)]
                    }
                    (None, None) if !c.palette.is_empty() => {
                        c.palette[(h(19) * c.palette.len() as f32) as usize % c.palette.len()]
                    }
                    (None, None) => c.base,
                }
            }
        };
        let (min, max) = f.size;
        let mut size = (min + (max - min) * h(20)) * placed.scale.clamp(0.2, 4.0);
        let mut alpha = 0.55 + 0.4 * h(21);
        if part == Part::Marker {
            size *= 1.4;
            alpha = 1.0;
        }
        if f.twinkle > 0.0 && !self.reduced {
            let wave = (t_of(time) * (1.0 + 2.5 * h(22)) + h(23) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            alpha *= 1.0 - f.twinkle * 0.7 * wave;
        }
        if let Some((near, far)) = f.fog {
            alpha *= 1.0 - smoothstep(near, far, placed.depth);
        }
        if let Some((focus, amount)) = f.focus {
            let blur = (placed.depth - focus).abs() * amount;
            size *= 1.0 + blur * 2.5;
            alpha /= 1.0 + blur * 4.0;
        }
        alpha = (alpha * f.intensity).clamp(0.0, 1.0);
        Drawn { at: placed.at, color, size, alpha }
    }
}

fn t_of(time: f64) -> f32 {
    // Long sessions keep their precision: the wobble repeats every hour.
    (time % 3_600.0) as f32
}

/// Draws every point of `model` at `time` into `scene`, moving the physics on.
fn paint_field(
    model: &Model,
    physics: &mut Physics,
    pointer: Option<Point>,
    frame: Rect,
    time: f64,
    scene: &mut Scene,
) {
    let f = &model.field;
    let count = f.count;
    if count == 0 || frame.is_empty() {
        return;
    }
    physics.fit(count);
    let rules = f.physics;
    let live = rules.active() && !model.reduced;
    let dt = physics.last_time.map_or(0.0, |last| ((time - last) as f32).clamp(0.0, LONGEST_STEP));
    physics.last_time = Some(time);
    if live && dt > 0.0 {
        physics.stir(frame, pointer, dt, &rules);
    }
    physics.last_pointer = pointer;
    let mut points = Vec::with_capacity(count);
    for i in 0..count {
        let Some((placed, along, height, part)) = model.position(i, frame, time) else { continue };
        let mut placed = placed;
        if live {
            if dt > 0.0 {
                physics.step(i, placed.at, frame, pointer, dt, &rules);
            }
            let d = physics.offset[i];
            placed.at = Point::new(placed.at.x + d[0], placed.at.y + d[1]);
        }
        points.push((i, model.drawn(i, placed, along, height, part, frame, time)));
    }
    // Echoes first, then halos, then the points themselves.
    if f.trail > 0.0 && !model.reduced {
        for echo in 1..=TRAIL_ECHOES {
            let fade = f.trail * 0.55_f32.powi(echo as i32);
            let then = time - TRAIL_GAP * echo as f64;
            for (i, now) in &points {
                if let Some((placed, ..)) = model.position(*i, frame, then) {
                    let d = if live { physics.offset[*i] } else { [0.0; 2] };
                    let at = Point::new(placed.at.x + d[0], placed.at.y + d[1]);
                    let size = now.size * (1.0 - 0.15 * echo as f32);
                    let r = size / 2.0;
                    scene.push_quad(
                        Quad::new(
                            Rect::new(at.x - r, at.y - r, size, size),
                            now.color.with_alpha(now.alpha * fade),
                        )
                        .radius(r),
                    );
                }
            }
        }
    }
    if f.bloom > 0.0 {
        for (_, p) in &points {
            let size = p.size * (3.0 + f.bloom);
            let r = size / 2.0;
            let halo = p.color.with_alpha((p.alpha * 0.16 * f.bloom).min(0.6));
            scene.push_quad(Quad::new(Rect::new(p.at.x - r, p.at.y - r, size, size), halo).radius(r));
        }
    }
    for (_, p) in &points {
        let r = p.size / 2.0;
        scene.push_quad(
            Quad::new(Rect::new(p.at.x - r, p.at.y - r, p.size, p.size), p.color.with_alpha(p.alpha))
                .radius(r),
        );
    }
    // The marker of a path: a larger light where things are now.
    let line = model.to.layers.iter().find_map(|l| match &l.motion {
        Motion::Line(line) => Some((l, line)),
        _ => None,
    });
    if let (Some(fraction), Some((layer, line))) = (f.marker, line) {
        let (at, _) = line.at(fraction);
        let point = match layer.ground {
            Some(hills) => [at[0], ground_height(hills, at[0], at[1]), at[1]],
            None => [at[0], at[1], 0.0],
        };
        let t = if model.reduced { 0.0 } else { t_of(time) };
        if let Some(placed) = place(point, layer, frame, &f.camera, f.padding, t) {
            let size = f.size.1 * 3.2 * placed.scale.clamp(0.4, 3.0);
            let r = size / 2.0;
            let color = model.colors.marker;
            let ring = r * 2.2;
            let halo = Rect::new(placed.at.x - ring, placed.at.y - ring, ring * 2.0, ring * 2.0);
            scene.push_quad(Quad::new(halo, color.with_alpha(0.18)).radius(ring));
            scene.push_quad(
                Quad::new(Rect::new(placed.at.x - r, placed.at.y - r, size, size), color).radius(r),
            );
        }
    }
}

/// What a field keeps between builds: the two shapes, when the change began, and its physics.
#[derive(Default)]
struct Kept {
    key: Option<u64>,
    from: Rc<Sampled>,
    to: Rc<Sampled>,
    start: f64,
    physics: Rc<RefCell<Physics>>,
}

fn key_of(shape: &ParticleShape, count: usize, seed: u32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    format!("{shape:?}").hash(&mut hasher);
    count.hash(&mut hasher);
    seed.hash(&mut hasher);
    hasher.finish()
}

impl View for ParticleField {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let now = cx.now();
        let reduced = cx.reduced_motion();
        let kept = cx.use_state(|| Rc::new(RefCell::new(Kept::default()))).peek().clone();
        let target = self.to.as_ref().unwrap_or(&self.from);
        let key = key_of(target, self.count, self.seed);
        {
            let mut kept = kept.borrow_mut();
            match kept.key {
                None => {
                    let to = Rc::new(Sampled::of(target, self.count, self.seed));
                    kept.from = if self.to.is_some() && self.from != *target {
                        Rc::new(Sampled::of(&self.from, self.count, self.seed))
                    } else {
                        to.clone()
                    };
                    kept.to = to;
                    kept.start = now;
                }
                Some(old) if old != key => {
                    let to = Rc::new(Sampled::of(target, self.count, self.seed));
                    // A new number of points starts over; a new shape goes on from the last.
                    kept.from = if kept.to.param.len() == self.count { kept.to.clone() } else { to.clone() };
                    kept.to = to;
                    kept.start = now;
                }
                Some(_) => {}
            }
            kept.key = Some(key);
        }
        let (from, to, start, physics) = {
            let kept = kept.borrow();
            (kept.from.clone(), kept.to.clone(), kept.start, kept.physics.clone())
        };
        let model = Rc::new(Model {
            from,
            to,
            start,
            transition: self.transition.unwrap_or(theme.motion.gentle),
            field: self.clone(),
            colors: Colors::of(self, &theme),
            reduced,
        });
        let pointer = cx.use_state(|| Rc::new(Cell::new(None::<Point>))).peek().clone();
        if !cx.is_hover_within() {
            pointer.set(None);
        }
        let seen = pointer.clone();
        let node = cx.container(
            LayoutStyle {
                width: self.width,
                height: Some(self.height),
                grow: self.grow,
                align_self: self.width.is_none().then_some(Align::Stretch),
                ..LayoutStyle::leaf()
            },
            &[],
            Paint::Live(Rc::new(move |frame: Rect, time: f64, scene: &mut Scene| {
                paint_field(&model, &mut physics.borrow_mut(), seen.get(), frame, time, scene);
            })),
        );
        if self.physics.active() && !reduced {
            cx.on_pointer_move(node, Rc::new(move |at: Point, _frame: Rect| pointer.set(Some(at))));
        }
        match &self.label {
            Some(label) => cx.semantics(node, Semantics::new(Role::Image).name(label.clone())),
            None => cx.semantics(node, Semantics::hidden()),
        }
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ravenrs_animation::Easing;

    fn model(field: ParticleField) -> Model {
        let theme = Theme::raven_dark();
        let target = field.to.clone().unwrap_or_else(|| field.from.clone());
        let to = Rc::new(Sampled::of(&target, field.count, field.seed));
        let from = if field.to.is_some() {
            Rc::new(Sampled::of(&field.from, field.count, field.seed))
        } else {
            to.clone()
        };
        Model {
            from,
            to,
            start: 0.0,
            transition: field.transition.unwrap_or(Transition::tween(1.0, Easing::Linear)),
            colors: Colors::of(&field, &theme),
            field,
            reduced: false,
        }
    }

    fn still(field: ParticleField) -> ParticleField {
        field.spread(0.0).stagger(0.0).swell(0.0).physics(ParticlePhysics::none())
    }

    const FRAME: Rect = Rect::new(0.0, 0.0, 600.0, 200.0);

    #[test]
    fn text_settles_inside_the_letters() {
        let linear = Some(Transition::tween(1.0, Easing::Linear));
        let m = model(
            still(ParticleField::new(ParticleShape::cloud()).morph_to(ParticleShape::text("Raven"), linear))
                .count(2_000),
        );
        let (cells, columns, rows) = text_cells("Raven");
        let aspect = columns as f32 / rows as f32;
        let inner = Rect::new(8.0, 8.0, 584.0, 184.0);
        let w = inner.width().min(inner.height() * aspect);
        let (half_w, half_h) = (w / 2.0, w / aspect / 2.0);
        let (cx, cy) = (inner.x() + inner.width() / 2.0, inner.y() + inner.height() / 2.0);
        let (cell_w, cell_h) = (2.0 / columns as f32 * half_w, 2.0 / rows as f32 * half_h);
        let lit: Vec<Rect> = cells
            .iter()
            .map(|(c, r)| {
                Rect::new(
                    cx + (*c as f32 * 2.0 / columns as f32 - 1.0) * half_w,
                    cy + (*r as f32 * 2.0 / rows as f32 - 1.0) * half_h,
                    cell_w,
                    cell_h,
                )
            })
            .collect();
        for i in 0..2_000 {
            let (placed, ..) = m.position(i, FRAME, 3.0).expect("placed");
            let inside = lit.iter().any(|cell| {
                placed.at.x >= cell.x() - 0.01
                    && placed.at.x <= cell.max_x() + 0.01
                    && placed.at.y >= cell.y() - 0.01
                    && placed.at.y <= cell.max_y() + 0.01
            });
            assert!(inside, "point {i} at {:?} is outside the letters", placed.at);
        }
    }

    #[test]
    fn halfway_through_a_morph_the_points_are_half_as_far() {
        let linear = Some(Transition::tween(1.0, Easing::Linear));
        let m = model(
            still(ParticleField::new(ParticleShape::circle()).morph_to(ParticleShape::grid(3, 2), linear))
                .count(800),
        );
        let distance = |time: f64| {
            (0..800)
                .map(|i| {
                    let (now, ..) = m.position(i, FRAME, time).expect("placed");
                    let (end, ..) = m.position(i, FRAME, 10.0).expect("placed");
                    (now.at.x - end.at.x).hypot(now.at.y - end.at.y)
                })
                .sum::<f32>()
                / 800.0
        };
        let (start, middle) = (distance(0.0), distance(0.5));
        assert!(start > 50.0, "the shapes differ: {start}");
        assert!((middle / start - 0.5).abs() < 0.02, "{middle} of {start}");
    }

    #[test]
    fn each_point_of_a_flow_takes_the_color_of_its_sector() {
        let roles = [
            Semantic::Success,
            Semantic::Danger,
            Semantic::Warning,
            Semantic::Accent,
            Semantic::Ink,
            Semantic::InkMuted,
        ];
        let segments: Vec<(f32, f32, Semantic)> = roles
            .iter()
            .enumerate()
            .map(|(k, r)| (k as f32 / 6.0, (k + 1) as f32 / 6.0 + if k == 5 { 0.01 } else { 0.0 }, *r))
            .collect();
        let points =
            vec![Point::new(0.1, 0.5), Point::new(0.5, 0.1), Point::new(0.9, 0.5), Point::new(0.5, 0.9)];
        let m = model(
            still(ParticleField::new(ParticleShape::closed_path(points)).segments(segments).flow(0.07))
                .count(600),
        );
        let theme = Theme::raven_dark();
        for time in [0.0, 3.3] {
            for i in 0..600 {
                let (placed, along, height, part) = m.position(i, FRAME, time).expect("placed");
                let drawn = m.drawn(i, placed, along, height, part, FRAME, time);
                let sector = ((along * 6.0) as usize).min(5);
                assert_eq!(drawn.color, theme.color(roles[sector]), "point {i} at {along}");
            }
        }
    }

    #[test]
    fn odd_settings_fall_back_and_nothing_panics() {
        let mut scene = Scene::new();
        let mut physics = Physics::default();
        paint_field(
            &model(ParticleField::new(ParticleShape::cloud()).count(0)),
            &mut physics,
            None,
            FRAME,
            1.0,
            &mut scene,
        );
        assert!(scene.primitives().is_empty(), "no points, nothing drawn");

        let one = Sampled::of(&ParticleShape::path(vec![Point::new(0.5, 0.5)]), 10, 1);
        assert!(one.layers[0].cloud, "a path of one point is a cloud");

        let odd = ParticleField::new(ParticleShape::cloud())
            .size(f32::NAN, f32::NAN)
            .flow(f32::NAN)
            .spread(f32::NAN)
            .bloom(f32::NAN);
        assert_eq!((odd.size, odd.flow, odd.spread, odd.bloom), ((1.0, 2.6), 0.0, 1.2, 0.0));

        let shapes = [
            ParticleShape::text(""),
            ParticleShape::sprite(vec![], 8.0),
            ParticleShape::sprite(vec!["...".into()], f32::NAN),
            ParticleShape::points(vec![[f32::NAN, 0.0, 0.0]]),
            ParticleShape::layered(vec![]),
            ParticleShape::layered(vec![(ParticleShape::sphere(), f32::NAN)]),
            ParticleShape::grid(0, 0),
            ParticleShape::racetrack(vec![]),
            ParticleShape::terrain(f32::NAN),
            ParticleShape::tesseract(f32::INFINITY),
            ParticleShape::layered(vec![
                (ParticleShape::terrain(0.5), 1.0),
                (
                    ParticleShape::racetrack(vec![
                        Point::new(0.1, 0.1),
                        Point::new(0.9, 0.1),
                        Point::new(0.5, 0.9),
                    ])
                    .ground(0.5),
                    1.0,
                ),
            ]),
        ];
        for shape in shapes {
            for camera in [ParticleCamera::flat(), ParticleCamera::orbit(0.4, 0.6).spin(0.1)] {
                let field = ParticleField::new(ParticleShape::cloud())
                    .morph_to(shape.clone(), None)
                    .count(300)
                    .camera(camera)
                    .fog(0.4, 0.9)
                    .depth_of_field(0.5, 1.0)
                    .trail(0.5)
                    .bloom(1.0)
                    .marker(0.3);
                let mut scene = Scene::new();
                paint_field(
                    &model(field),
                    &mut Physics::default(),
                    Some(Point::new(300.0, 100.0)),
                    FRAME,
                    0.7,
                    &mut scene,
                );
                assert!(!scene.primitives().is_empty(), "{shape:?} draws");
            }
        }
    }

    #[test]
    fn the_pointer_pushes_points_away_and_they_spring_back() {
        let rules = ParticlePhysics::lively();
        let mut physics = Physics::default();
        physics.fit(1);
        let at = Point::new(100.0, 100.0);
        let pointer = Some(Point::new(110.0, 100.0));
        for _ in 0..12 {
            physics.step(0, at, FRAME, pointer, 1.0 / 60.0, &rules);
        }
        assert!(physics.offset[0][0] < -5.0, "pushed to the left, away: {:?}", physics.offset[0]);
        for _ in 0..240 {
            physics.step(0, at, FRAME, None, 1.0 / 60.0, &rules);
        }
        assert!(physics.offset[0][0].hypot(physics.offset[0][1]) < 0.5, "back home: {:?}", physics.offset[0]);
    }

    #[test]
    fn the_wake_of_the_pointer_carries_points_along() {
        let rules = ParticlePhysics { repulsion: 0.0, swirl: 0.0, ..ParticlePhysics::fluid() };
        let mut physics = Physics::default();
        physics.fit(1);
        // The pointer sweeps right, under a point it does not touch.
        for k in 0..20 {
            let pointer = Some(Point::new(200.0 + k as f32 * 8.0, 100.0));
            physics.stir(FRAME, pointer, 1.0 / 60.0, &rules);
            physics.last_pointer = pointer;
            physics.step(0, Point::new(300.0, 104.0), FRAME, None, 1.0 / 60.0, &rules);
        }
        assert!(physics.speed[0][0] > 1.0, "dragged to the right: {:?}", physics.speed[0]);
    }

    #[test]
    fn the_camera_shows_near_things_bigger() {
        let layer = Layer {
            range: 0..1,
            motion: Motion::Still,
            aspect: Some(1.0),
            solid: true,
            ground: None,
            cloud: false,
        };
        let camera = ParticleCamera::orbit(0.0, 0.0);
        let near = place([0.0, 0.0, -0.8], &layer, FRAME, &camera, 0.0, 0.0).expect("near");
        let far = place([0.0, 0.0, 0.8], &layer, FRAME, &camera, 0.0, 0.0).expect("far");
        assert!(near.scale > far.scale && near.depth < far.depth);
    }

    #[test]
    fn letters_fold_to_the_matrix() {
        assert_eq!(particle_font::rows('ã'), particle_font::rows('A'));
        assert_eq!(particle_font::rows('ç'), particle_font::rows('C'));
        assert!(particle_font::lit('T', 2, 6) && !particle_font::lit('T', 0, 6));
    }
}
