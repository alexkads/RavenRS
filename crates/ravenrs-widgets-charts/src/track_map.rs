//! A race circuit drawn from the stretches of something that goes in steps: the sectors of a
//! lap, the steps of a delivery, the legs of a route. The layout is [`track_layout`]; here it is
//! drawn each frame through a lens (a camera that can ride the car, a tilt that shows depth, a
//! zoom), with flags, a pit lane, a safety car, a ghost, DRS zones, weather and a celebration.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use ravenrs_core::{Color, CursorIcon, Key, PathElement, PathFill, Point, Quad, Rect, Role, Scene, Shadow};
use ravenrs_layout::{Align, LayoutStyle};
use ravenrs_reactive::{Binding, State};
use ravenrs_style::Semantic;

use crate::context::{BuildCx, NodeId, Paint, Placement, Semantics};
use crate::overlay::Bubble;
use crate::particle::{ParticleField, ParticlePhysics, ParticleShape};
use crate::track_geometry::{
    SegmentState, TRACK_FRAME, TRACK_HALF_WIDTH, TrackGeometry, TrackSample, TrackSegment, track_layout,
};
use crate::{View, ZoomView};

/// Where the car sits on the screen with the camera on it, in the units of the frame.
const CHASE_ANCHOR: Point = Point::new(150.0, 104.0);
/// How much closer the camera on the car brings the track.
const CHASE_ZOOM: f32 = 2.2;
/// How fast the camera on the car catches up, per second.
const CHASE_FOLLOW: f32 = 5.0;
/// The thickness of the asphalt slab in the tilted view.
const SLAB: f32 = 3.0;
/// How far a click may land from the track and still choose its stretch, in logical pixels.
const HIT_ROOM: f32 = 8.0;
/// How far ahead of the car the safety car runs, as a part of the lap.
const SAFETY_AHEAD: f32 = 0.035;

/// How the track is seen.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum TrackView {
    /// From straight above.
    Flat,
    /// Tilted away by `angle` radians (0.9 by default): the far side smaller, the asphalt a slab
    /// with a shadow.
    Tilted {
        /// How far it is tilted, from 0 (from above) to about 1.2.
        angle: f32,
    },
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl TrackView {
    /// Tilted by the usual angle.
    pub const fn tilted() -> Self {
        Self::Tilted { angle: 0.9 }
    }
}

/// Where the camera is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum TrackCamera {
    /// The whole track in view.
    #[default]
    Overview,
    /// Behind the marker, as in a racing game: the marker stays in the middle, pointing up, and
    /// the track moves and turns around it.
    Chase,
}

/// What the marker looks like.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum MarkerShape {
    /// A dot with a ring that pulses.
    #[default]
    Dot,
    /// A racing car seen from above, turning with the track.
    Car,
    /// A shape of the app's own, in a box of 24 by 24 pointing right, turning with the track.
    Path(Arc<[PathElement]>),
}

/// A flag, at the start line and over the marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum Flag {
    /// Racing.
    Green,
    /// Caution.
    Yellow,
    /// Stopped.
    Red,
    /// Let someone faster by.
    Blue,
    /// The end.
    Checkered,
}

/// The weather over the track.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum Weather {
    /// Clear.
    #[default]
    Dry,
    /// Grey: the track a little darker.
    Overcast,
    /// Darker, with rain falling (a [`ParticleField`]).
    Rain,
}

/// A corner of the track's box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum TrackCorner {
    /// Top left.
    TopLeft,
    /// Top right.
    #[default]
    TopRight,
    /// Bottom left.
    BottomLeft,
    /// Bottom right.
    BottomRight,
}

/// Where a point of the track's frame lands on the screen: the camera on the car, then the tilt,
/// then the zoom, then the box of the view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lens {
    /// The car's point and the way it faces, when the camera rides it.
    pub(crate) chase: Option<(Point, f32)>,
    /// The tilt, in radians.
    pub(crate) tilt: Option<f32>,
    /// The zoom, and the point of the frame in the middle (0 to 1 on each axis).
    pub(crate) zoom: f32,
    pub(crate) center: Point,
    /// The box of the view on the screen.
    pub(crate) frame: Rect,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Lens {
    /// `p` on the screen, and how many logical pixels one unit of the frame takes there.
    pub(crate) fn place(&self, p: Point) -> (Point, f32) {
        let (w, h) = (TRACK_FRAME.width, TRACK_FRAME.height);
        let (mut q, mut local) = (p, 1.0);
        if let Some((at, heading)) = self.chase {
            // Turned so that the heading points up, the car at the anchor, closer.
            let (sn, cs) = (-heading - std::f32::consts::FRAC_PI_2).sin_cos();
            let (dx, dy) = (p.x - at.x, p.y - at.y);
            q = Point::new(
                CHASE_ANCHOR.x + (dx * cs - dy * sn) * CHASE_ZOOM,
                CHASE_ANCHOR.y + (dx * sn + dy * cs) * CHASE_ZOOM,
            );
            local *= CHASE_ZOOM;
        }
        if let Some(angle) = self.tilt {
            // The bottom edge is nearest; the far side shrinks toward the middle.
            let focus = 220.0 * 0.9 / angle.clamp(0.05, 1.3);
            let depth = (h - q.y).max(-focus * 0.8);
            let k = focus / (focus + depth);
            let k_far = focus / (focus + h);
            q = Point::new(w / 2.0 + (q.x - w / 2.0) * k, h - depth * k / k_far * (1.0 - angle.sin() * 0.35));
            local *= k;
        }
        let zoom = self.zoom.max(0.05);
        q = Point::new(
            (q.x - self.center.x * w) * zoom + w / 2.0,
            (q.y - self.center.y * h) * zoom + h / 2.0,
        );
        local *= zoom;
        let fit = (self.frame.width() / w).min(self.frame.height() / h);
        let offset = Point::new(
            self.frame.x() + (self.frame.width() - w * fit) / 2.0,
            self.frame.y() + (self.frame.height() - h * fit) / 2.0,
        );
        (Point::new(offset.x + q.x * fit, offset.y + q.y * fit), local * fit)
    }

    pub(crate) fn point(&self, p: Point) -> Point {
        self.place(p).0
    }
}

/// A band along samples `range` of the track, `side` units off its middle, `width` wide.
fn band(
    track: &TrackGeometry,
    range: std::ops::Range<usize>,
    side: f32,
    width: f32,
    lens: &Lens,
) -> Vec<PathElement> {
    let samples = track.samples();
    let n = samples.len();
    if n == 0 || range.is_empty() {
        return Vec::new();
    }
    let at = |k: usize, d: f32| {
        let s = samples[k % n];
        lens.point(Point::new(s.point.x - s.direction.y * d, s.point.y + s.direction.x * d))
    };
    let (inner, outer) = (side - width / 2.0, side + width / 2.0);
    let mut path = Vec::with_capacity(range.len() * 2 + 4);
    path.push(PathElement::MoveTo(at(range.start, inner)));
    for k in range.clone().skip(1) {
        path.push(PathElement::LineTo(at(k, inner)));
    }
    for k in range.rev() {
        path.push(PathElement::LineTo(at(k, outer)));
    }
    path.push(PathElement::Close);
    path
}

/// The whole lap as a range (one sample more on a closed track, so the band closes).
fn whole(track: &TrackGeometry) -> std::ops::Range<usize> {
    0..track.samples().len() + usize::from(track.is_closed())
}

/// The colors of a track, read from the theme when it is built.
#[derive(Clone)]
struct Palette {
    runoff: Color,
    asphalt: Color,
    slab: Color,
    lines: Color,
    ink: Color,
    canvas: Color,
    danger: Color,
    warning: Color,
    success: Color,
    accent: Color,
    border: Color,
    marker: Color,
    segments: Vec<Color>,
}

/// Everything a frame of the track needs.
struct Model {
    track: TrackGeometry,
    states: Vec<SegmentState>,
    /// Where the marker is: a stretch and how far through it.
    marker: Option<(usize, f32)>,
    ghost: Option<(usize, f32)>,
    map: TrackMap,
    colors: Palette,
    reduced: bool,
    zoom: ZoomView,
}

/// What the paint leaves for the pointer: the lens it last used.
#[derive(Default)]
struct Seen {
    lens: Option<Lens>,
    chase: Option<(Point, f32, f64)>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose(part = "part1"))]
impl Model {
    fn marker_sample(&self) -> Option<TrackSample> {
        self.marker.map(|(segment, fraction)| self.track.point_at(segment, fraction))
    }

    /// The marker's place in the pit box, when it is there.
    fn pit_box(&self) -> Option<(Point, Point)> {
        let (from, to) = *self.track.straights().first()?;
        let middle = self.track.samples()[(from + to) / 2];
        let d = TRACK_HALF_WIDTH * 2.6;
        Some((
            Point::new(middle.point.x - middle.direction.y * d, middle.point.y + middle.direction.x * d),
            middle.direction,
        ))
    }

    /// The lens for a frame at `time`, moving the camera on the car on toward it.
    fn lens(&self, frame: Rect, time: f64, seen: &mut Seen) -> Lens {
        let tilt = match self.map.view {
            TrackView::Tilted { angle } => Some(angle),
            TrackView::Flat => None,
        };
        let chase = match (self.map.camera, self.marker_sample()) {
            (TrackCamera::Chase, Some(sample)) => {
                let target = (sample.point, sample.direction.y.atan2(sample.direction.x));
                let follow = match seen.chase {
                    Some((point, heading, last)) if !self.reduced && time > last => {
                        let step = 1.0 - (-(time - last) as f32 * CHASE_FOLLOW).exp();
                        let mut turn = target.1 - heading;
                        while turn > std::f32::consts::PI {
                            turn -= std::f32::consts::TAU;
                        }
                        while turn < -std::f32::consts::PI {
                            turn += std::f32::consts::TAU;
                        }
                        (
                            Point::new(
                                point.x + (target.0.x - point.x) * step,
                                point.y + (target.0.y - point.y) * step,
                            ),
                            heading + turn * step,
                        )
                    }
                    Some((point, heading, last)) if time <= last && !self.reduced => (point, heading),
                    _ => target,
                };
                seen.chase = Some((follow.0, follow.1, time));
                Some(follow)
            }
            _ => {
                seen.chase = None;
                None
            }
        };
        let lens = Lens { chase, tilt, zoom: self.zoom.scale.max(0.05), center: self.zoom.center, frame };
        seen.lens = Some(lens);
        lens
    }
}

fn fill(scene: &mut Scene, path: Vec<PathElement>, color: Color) {
    if !path.is_empty() {
        scene.push_path(PathFill::solid(path, color));
    }
}

/// A box of `size` turned by `heading` around `center`, `dx`, `dy` off it along and across.
#[allow(clippy::too_many_arguments, reason = "one part of a drawn car")]
fn part(
    scene: &mut Scene,
    center: Point,
    heading: f32,
    scale: f32,
    dx: f32,
    dy: f32,
    w: f32,
    h: f32,
    color: Color,
    r: f32,
) {
    let (sn, cs) = heading.sin_cos();
    let (dx, dy, w, h, r) = (dx * scale, dy * scale, w * scale, h * scale, r * scale);
    let (x, y) = (center.x + dx * cs - dy * sn, center.y + dx * sn + dy * cs);
    scene.push_quad(Quad::new(Rect::new(x - w / 2.0, y - h / 2.0, w, h), color).radius(r).rotated(heading));
}

/// Draws a marker at `center`, facing `heading`, `scale` pixels to a unit of its drawing.
#[allow(clippy::too_many_arguments, reason = "a marker, said once")]
fn marker(
    scene: &mut Scene,
    shape: &MarkerShape,
    center: Point,
    heading: f32,
    scale: f32,
    body: Color,
    dark: Color,
    light: Color,
    alpha: f32,
) {
    let body = body.with_alpha(body.a * alpha);
    let (dark, light) = (dark.with_alpha(dark.a * alpha), light.with_alpha(light.a * alpha));
    match shape {
        MarkerShape::Dot => {
            let r = 4.5 * scale;
            scene.push_quad(
                Quad::new(Rect::new(center.x - r, center.y - r, r * 2.0, r * 2.0), body)
                    .radius(r)
                    .border(1.2 * scale, light),
            );
        }
        MarkerShape::Car => {
            for (dx, dy) in [(5.0, -4.4), (5.0, 4.4), (-5.5, -4.6), (-5.5, 4.6)] {
                part(scene, center, heading, scale, dx, dy, 3.8, 2.6, dark, 0.8);
            }
            part(scene, center, heading, scale, -8.6, 0.0, 2.2, 9.0, dark, 0.6);
            part(scene, center, heading, scale, 0.0, 0.0, 15.0, 4.6, body, 2.2);
            part(scene, center, heading, scale, -1.0, 0.0, 6.0, 2.0, dark, 1.0);
            part(scene, center, heading, scale, 9.2, 0.0, 5.0, 2.2, body, 1.1);
            part(scene, center, heading, scale, 11.4, 0.0, 1.8, 9.6, light, 0.6);
        }
        MarkerShape::Path(elements) => {
            let s = scale * 0.8;
            let (sn, cs) = heading.sin_cos();
            // The box of 24 turns around its middle.
            let (a, b, c, d) = (cs * s, sn * s, -sn * s, cs * s);
            let (e, f) = (center.x - (a * 12.0 + c * 12.0), center.y - (b * 12.0 + d * 12.0));
            scene.push_path(PathFill {
                transform: [a, b, c, d, e, f],
                ..PathFill::solid(elements.clone(), body)
            });
        }
    }
}

/// The color of a flag's cloth.
fn flag_color(flag: Flag, colors: &Palette) -> Color {
    match flag {
        Flag::Green => colors.success,
        Flag::Yellow => colors.warning,
        Flag::Red => colors.danger,
        Flag::Blue => colors.accent,
        Flag::Checkered => colors.ink,
    }
}

/// A flag on a pole whose foot is at `foot`, `size` pixels tall.
fn flag(scene: &mut Scene, at: Point, size: f32, kind: Flag, colors: &Palette, wave: f32) {
    let pole = Rect::new(at.x - size * 0.04, at.y - size, size * 0.08, size);
    scene.push_quad(Quad::new(pole, colors.lines));
    let (w, h) = (size * 0.7, size * 0.45);
    let top = Point::new(at.x, at.y - size);
    if kind == Flag::Checkered {
        let (cw, ch) = (w / 4.0, h / 3.0);
        for row in 0..3 {
            for column in 0..4 {
                let lift = (column as f32 * 0.9 + wave).sin() * size * 0.03;
                let color = if (row + column) % 2 == 0 { colors.ink } else { colors.canvas };
                let cell = Rect::new(top.x + column as f32 * cw, top.y + row as f32 * ch + lift, cw, ch);
                scene.push_quad(Quad::new(cell, color));
            }
        }
    } else {
        let lift = wave.sin() * size * 0.03;
        scene.push_quad(
            Quad::new(Rect::new(top.x, top.y + lift, w, h), flag_color(kind, colors)).radius(size * 0.04),
        );
    }
}

/// Draws a frame of the track.
fn paint_track(model: &Model, seen: &mut Seen, frame: Rect, time: f64, scene: &mut Scene) {
    let map = &model.map;
    let colors = &model.colors;
    let track = &model.track;
    let n = track.samples().len();
    if n == 0 || frame.is_empty() {
        return;
    }
    let t = if model.reduced { 0.0 } else { time };
    let lens = model.lens(frame, time, seen);
    scene.push_clip(frame);
    let half = TRACK_HALF_WIDTH;

    // The slab under the tilted asphalt: its thickness and its shadow.
    if lens.tilt.is_some() {
        let below = band(track, whole(track), 0.0, half * 2.0 + 7.0, &lens)
            .into_iter()
            .map(|e| match e {
                PathElement::MoveTo(p) => {
                    PathElement::MoveTo(Point::new(p.x, p.y + SLAB * lens.place(Point::new(150.0, 75.0)).1))
                }
                PathElement::LineTo(p) => {
                    PathElement::LineTo(Point::new(p.x, p.y + SLAB * lens.place(Point::new(150.0, 75.0)).1))
                }
                other => other,
            })
            .collect();
        fill(scene, below, colors.slab);
    }
    if map.runoff {
        fill(scene, band(track, whole(track), 0.0, half * 2.0 + 7.0, &lens), colors.runoff);
    }
    fill(scene, band(track, whole(track), 0.0, half * 2.0, &lens), colors.asphalt);

    // The pit lane beside the longest straight, with its way in and out.
    if map.pit_lane
        && let Some((from, to)) = track.straights().first().copied()
    {
        {
            let offset = half * 2.6;
            fill(
                scene,
                band(track, from..to + 1, offset, half * 1.1, &lens),
                colors.asphalt.with_alpha(0.85),
            );
            fill(scene, band(track, from..to + 1, offset + half * 0.55, 0.4, &lens), colors.border);
            if let Some((spot, _)) = model.pit_box() {
                let (p, local) = lens.place(spot);
                let r = 3.0 * local;
                scene.push_quad(
                    Quad::new(Rect::new(p.x - r, p.y - r * 0.6, r * 2.0, r * 1.2), colors.border)
                        .radius(r * 0.2),
                );
            }
        }
    }

    // Kerbs on the tight corners, only when asked.
    if map.kerbs {
        for i in 0..n {
            if track.samples()[i].curvature < 0.09 {
                continue;
            }
            let color = if (i / 3) % 2 == 0 { colors.danger } else { colors.ink };
            for side in [-(half + 1.0), half + 1.0] {
                fill(scene, band(track, i..i + 2, side, 2.0, &lens), color);
            }
        }
    }

    // DRS zones on the two longest straights, along the outer edge.
    if map.drs_zones {
        let pulse =
            if map.drs_active && !model.reduced { 0.6 + 0.4 * (t * 4.0).sin().abs() as f32 } else { 0.5 };
        for (from, to) in track.straights().into_iter().take(2) {
            let color = colors.success.with_alpha(if map.drs_active { pulse } else { 0.35 });
            fill(scene, band(track, from..to + 1, -(half + 2.3), 1.2, &lens), color);
        }
    }

    if map.edge_lines {
        for side in [-half + 0.35, half - 0.35] {
            fill(scene, band(track, whole(track), side, 0.45, &lens), colors.lines.with_alpha(0.8));
        }
    }

    // The racing line: whole where done, dashed and running where things are now.
    if map.racing_line {
        for (segment, state) in model.states.iter().enumerate() {
            let range = track.sector(segment);
            let color = colors.segments.get(segment).copied().unwrap_or(colors.lines);
            match state {
                SegmentState::Upcoming => {}
                SegmentState::Current => {
                    let (dash, gap) = (6, 6);
                    let shift = (t * 12.0) as usize % (dash + gap);
                    let mut k = range.start;
                    while k < range.end {
                        if (k - range.start + shift) % (dash + gap) < dash {
                            fill(scene, band(track, k..(k + 2).min(range.end + 1), 0.0, 1.4, &lens), color);
                        }
                        k += 1;
                    }
                }
                SegmentState::Done => {
                    let end = (range.end + 1).min(n + usize::from(track.is_closed()));
                    fill(scene, band(track, range.start..end, 0.0, 4.0, &lens), color.with_alpha(0.18));
                    fill(scene, band(track, range.start..end, 0.0, 1.4, &lens), color);
                }
            }
        }
    }

    // Where each sector begins, across the track.
    if map.sector_marks {
        for segment in 1..track.segment_count() {
            let s = track.samples()[track.sector(segment).start.min(n - 1)];
            for k in 0..5 {
                let d = -half + k as f32 * (half * 2.0 / 4.0);
                let (p, local) =
                    lens.place(Point::new(s.point.x - s.direction.y * d, s.point.y + s.direction.x * d));
                let r = 0.6 * local;
                scene.push_quad(
                    Quad::new(Rect::new(p.x - r, p.y - r, r * 2.0, r * 2.0), colors.lines.with_alpha(0.7))
                        .radius(r),
                );
            }
        }
    }

    // The start line, checkered across the asphalt, and its flag.
    if map.start_line {
        let s = track.samples()[0];
        let side = half * 2.0 / 6.0;
        for row in 0..2 {
            for column in 0..6 {
                let corner = |dc: f32, dr: f32| {
                    let d = -half + (column as f32 + dc) * side;
                    let along = (row as f32 - 1.0 + dr) * side;
                    lens.point(Point::new(
                        s.point.x - s.direction.y * d + s.direction.x * along,
                        s.point.y + s.direction.x * d + s.direction.y * along,
                    ))
                };
                let color = if (row + column) % 2 == 0 { colors.ink } else { colors.canvas };
                fill(
                    scene,
                    vec![
                        PathElement::MoveTo(corner(0.0, 0.0)),
                        PathElement::LineTo(corner(1.0, 0.0)),
                        PathElement::LineTo(corner(1.0, 1.0)),
                        PathElement::LineTo(corner(0.0, 1.0)),
                        PathElement::Close,
                    ],
                    color,
                );
            }
        }
        if let Some(kind) = map.flag {
            let foot = Point::new(
                s.point.x - s.direction.y * (half + 4.0),
                s.point.y + s.direction.x * (half + 4.0),
            );
            let (p, local) = lens.place(foot);
            flag(scene, p, 14.0 * local, kind, colors, t as f32 * 5.0);
        }
    }

    let heading_at = |sample: TrackSample| {
        let center = lens.point(sample.point);
        let ahead =
            lens.point(Point::new(sample.point.x + sample.direction.x, sample.point.y + sample.direction.y));
        (center, (ahead.y - center.y).atan2(ahead.x - center.x), lens.place(sample.point).1)
    };

    // The ghost: where things were expected to be.
    if let Some((segment, fraction)) = model.ghost {
        let (center, heading, local) = heading_at(track.point_at(segment, fraction));
        marker(
            scene,
            &map.marker_shape,
            center,
            heading,
            local * 0.55,
            colors.marker,
            colors.canvas,
            colors.ink,
            0.35,
        );
    }

    if let Some(sample) = model.marker_sample() {
        // The safety car runs a little ahead, in the warning color.
        if map.safety_car {
            let along = (sample_fraction(track, sample) + SAFETY_AHEAD).rem_euclid(1.0);
            let (center, heading, local) = heading_at(track.point_along(along));
            marker(
                scene,
                &MarkerShape::Car,
                center,
                heading,
                local * 0.5,
                colors.warning,
                colors.canvas,
                colors.ink,
                1.0,
            );
        }
        let (center, heading, local) = match (map.marker_in_pit, model.pit_box()) {
            (true, Some((spot, direction))) => {
                let center = lens.point(spot);
                let ahead = lens.point(Point::new(spot.x + direction.x, spot.y + direction.y));
                (center, (ahead.y - center.y).atan2(ahead.x - center.x), lens.place(spot).1)
            }
            _ => heading_at(sample),
        };
        // The ring of "here", pulsing unless motion is reduced.
        let pulse = if model.reduced { 0.5 } else { (t * 2.0).sin() as f32 * 0.5 + 0.5 };
        let unit = local / 1.17;
        let ring = (11.0 + 3.0 * pulse) * unit;
        let glow = if map.drs_active { colors.success } else { colors.marker };
        scene.push_quad(
            Quad::new(
                Rect::new(center.x - ring, center.y - ring, ring * 2.0, ring * 2.0),
                colors.ink.with_alpha(0.06),
            )
            .radius(ring)
            .border(1.5 * unit, colors.ink.with_alpha(0.35 + 0.4 * (1.0 - pulse)))
            .shadow(Shadow {
                offset: Point::ZERO,
                blur: 18.0 * unit,
                color: glow.with_alpha(0.55),
            }),
        );
        marker(
            scene,
            &map.marker_shape,
            center,
            heading,
            unit * 0.55,
            colors.marker,
            colors.canvas,
            colors.ink,
            1.0,
        );
        if let Some(kind) = map.flag.filter(|f| *f != Flag::Green) {
            flag(
                scene,
                Point::new(center.x + ring * 0.7, center.y - ring * 0.7),
                9.0 * unit,
                kind,
                colors,
                t as f32 * 5.0,
            );
        }
    }

    // Grey weather darkens the track.
    let dim = match map.weather {
        Weather::Dry => 0.0,
        Weather::Overcast => 0.16,
        Weather::Rain => 0.26,
    };
    if dim > 0.0 {
        scene.push_quad(Quad::new(frame, colors.canvas.with_alpha(dim)));
    }

    // The minimap: the whole track, small, with the marker, while the camera rides the car.
    if let (Some(corner), TrackCamera::Chase) = (map.minimap, map.camera) {
        let (w, h) = ((frame.width() * 0.28).clamp(60.0, 160.0), (frame.width() * 0.14).clamp(30.0, 80.0));
        let pad = 8.0;
        let x = match corner {
            TrackCorner::TopLeft | TrackCorner::BottomLeft => frame.x() + pad,
            TrackCorner::TopRight | TrackCorner::BottomRight => frame.max_x() - w - pad,
        };
        let y = match corner {
            TrackCorner::TopLeft | TrackCorner::TopRight => frame.y() + pad,
            TrackCorner::BottomLeft | TrackCorner::BottomRight => frame.max_y() - h - pad,
        };
        let area = Rect::new(x, y, w, h);
        scene
            .push_quad(Quad::new(area, colors.runoff.with_alpha(0.9)).radius(6.0).border(1.0, colors.border));
        let mini = Lens { chase: None, tilt: None, zoom: 1.0, center: Point::new(0.5, 0.5), frame: area };
        fill(scene, band(track, whole(track), 0.0, half * 1.4, &mini), colors.asphalt);
        if let Some(sample) = model.marker_sample() {
            let p = mini.point(sample.point);
            scene.push_quad(Quad::new(Rect::new(p.x - 3.0, p.y - 3.0, 6.0, 6.0), colors.marker).radius(3.0));
        }
    }
    scene.pop_clip();
}

/// How far round the whole track `sample` is.
fn sample_fraction(track: &TrackGeometry, sample: TrackSample) -> f32 {
    let samples = track.samples();
    let nearest = samples
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let da = (a.point.x - sample.point.x).hypot(a.point.y - sample.point.y);
            let db = (b.point.x - sample.point.x).hypot(b.point.y - sample.point.y);
            da.total_cmp(&db)
        })
        .map_or(0, |(i, _)| i);
    nearest as f32 / samples.len().max(1) as f32
}

/// Which stretch is under `at` on the screen, through `lens`.
fn hit(track: &TrackGeometry, lens: &Lens, at: Point) -> Option<usize> {
    if !lens.frame.contains(at) {
        return None;
    }
    let (index, distance, local) = track
        .samples()
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let (p, local) = lens.place(s.point);
            (i, (p.x - at.x).hypot(p.y - at.y), local)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    (distance <= TRACK_HALF_WIDTH * local + HIT_ROOM).then(|| track.samples()[index].segment)
}

type SegmentHandler = Rc<dyn Fn(usize)>;

/// A race circuit made from the stretches of something that goes in steps.
///
/// Each [`TrackSegment`] is a sector of the lap: its weight sets how much of the lap it takes,
/// its difficulty turns straights into chicanes and hairpins, its tone colors its racing line,
/// and its state says whether it is done, running now or still ahead. The layout is
/// [`track_layout`], public and pure. The track shows asphalt, run-off, edge lines, sector marks
/// and a checkered start line; kerbs are there when asked ([`kerbs`](Self::kerbs)).
///
/// - **View.** [`perspective`](Self::perspective) tilts it away in 3D; [`camera`](Self::camera)
///   can ride the marker as in a racing game, with a [`minimap`](Self::minimap); pinching zooms
///   and the wheel moves it, or the app holds the [`zoom`](Self::zoom).
/// - **Race.** [`flag`](Self::flag), [`pit_lane`](Self::pit_lane),
///   [`safety_car`](Self::safety_car), [`ghost`](Self::ghost), [`drs_zones`](Self::drs_zones),
///   [`weather`](Self::weather) and [`celebrate`](Self::celebrate), the last two with a
///   [`ParticleField`].
/// - **Time.** [`time`](Self::time) shows how things stood at a moment, from the stretches'
///   [times](TrackSegment::timed): a slider replays the session.
/// - **Events.** Clicking or pointing at a stretch tells the app which, with its name in a
///   tooltip; [`on_sector_closed`](Self::on_sector_closed) and [`on_flag`](Self::on_flag) let the
///   app play a sound. The track itself plays nothing.
///
/// Colors are roles of the theme: asphalt `Control`, run-off `Surface`, kerbs `Danger` and
/// `Ink`, lines `InkMuted`, the marker `Accent`. With reduced motion the dashes, the ring and the
/// camera stand still. Screen readers hear a progress indicator with the stretch where things
/// are and every stretch's name and detail.
///
/// ```
/// use ravenrs_widgets::{SegmentState, TrackMap, TrackSegment, TrackView, Tone};
///
/// let lap = TrackMap::new(vec![
///     TrackSegment::new(12.0).label("Read").tone(Tone::Success).state(SegmentState::Done),
///     TrackSegment::new(19.0).difficulty(0.8).label("Build").tone(Tone::Warning).state(SegmentState::Done),
///     TrackSegment::new(8.0).label("Test").tone(Tone::Accent).state(SegmentState::Current),
///     TrackSegment::new(10.0).difficulty(0.4).label("Ship"),
/// ])
/// .perspective(TrackView::tilted())
/// .marker(2, 0.4);
/// ```
#[derive(Clone)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct TrackMap {
    segments: Vec<TrackSegment>,
    closed: bool,
    runoff: bool,
    edge_lines: bool,
    start_line: bool,
    sector_marks: bool,
    kerbs: bool,
    racing_line: bool,
    view: TrackView,
    camera: TrackCamera,
    marker: Option<(usize, f32)>,
    marker_shape: MarkerShape,
    marker_color: Semantic,
    flag: Option<Flag>,
    pit_lane: bool,
    marker_in_pit: bool,
    safety_car: bool,
    ghost: Option<(usize, f32)>,
    drs_zones: bool,
    drs_active: bool,
    weather: Weather,
    celebrate: bool,
    minimap: Option<TrackCorner>,
    time: Option<f64>,
    zoom: Option<Binding<ZoomView>>,
    zoomable: bool,
    animated: bool,
    width: Option<f32>,
    height: f32,
    grow: f32,
    label: String,
    on_segment_click: Option<SegmentHandler>,
    on_segment_hover: Option<Rc<dyn Fn(Option<usize>)>>,
    on_sector_closed: Option<SegmentHandler>,
    on_flag: Option<Rc<dyn Fn(Flag)>>,
}

impl std::fmt::Debug for TrackMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrackMap")
            .field("segments", &self.segments.len())
            .field("marker", &self.marker)
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl TrackMap {
    /// A circuit of these stretches, in order, as wide as its parent allows and 220 tall.
    pub fn new(segments: Vec<TrackSegment>) -> Self {
        Self {
            segments,
            closed: true,
            runoff: true,
            edge_lines: true,
            start_line: true,
            sector_marks: true,
            kerbs: false,
            racing_line: true,
            view: TrackView::Flat,
            camera: TrackCamera::Overview,
            marker: None,
            marker_shape: MarkerShape::Dot,
            marker_color: Semantic::Accent,
            flag: None,
            pit_lane: false,
            marker_in_pit: false,
            safety_car: false,
            ghost: None,
            drs_zones: false,
            drs_active: false,
            weather: Weather::Dry,
            celebrate: false,
            minimap: None,
            time: None,
            zoom: None,
            zoomable: true,
            animated: true,
            width: None,
            height: 220.0,
            grow: 0.0,
            label: String::new(),
            on_segment_click: None,
            on_segment_hover: None,
            on_sector_closed: None,
            on_flag: None,
        }
    }

    /// A lap that closes (by default), or a route from one end to the other.
    pub fn closed(mut self, closed: bool) -> Self {
        self.closed = closed;
        self
    }

    /// The run-off area around the asphalt (on by default).
    pub fn runoff(mut self, show: bool) -> Self {
        self.runoff = show;
        self
    }

    /// The white lines along the edges (on by default).
    pub fn edge_lines(mut self, show: bool) -> Self {
        self.edge_lines = show;
        self
    }

    /// The checkered start line (on by default).
    pub fn start_line(mut self, show: bool) -> Self {
        self.start_line = show;
        self
    }

    /// The dots across the track where each sector begins (on by default).
    pub fn sector_marks(mut self, show: bool) -> Self {
        self.sector_marks = show;
        self
    }

    /// Red and white kerbs on the tight corners (off by default: they read as a warning).
    pub fn kerbs(mut self, show: bool) -> Self {
        self.kerbs = show;
        self
    }

    /// The racing line in each sector's color: whole where done, dashed and running where things
    /// are now (on by default).
    pub fn racing_line(mut self, show: bool) -> Self {
        self.racing_line = show;
        self
    }

    /// How the track is seen: from above (by default) or tilted in 3D.
    pub fn perspective(mut self, view: TrackView) -> Self {
        self.view = view;
        self
    }

    /// Where the camera is: the whole track (by default) or riding the marker.
    pub fn camera(mut self, camera: TrackCamera) -> Self {
        self.camera = camera;
        self
    }

    /// The marker in stretch `segment`, `fraction` of the way through it (0 to 1).
    pub fn marker(mut self, segment: usize, fraction: f32) -> Self {
        self.marker = Some((segment, if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 }));
        self
    }

    /// What the marker looks like (a dot by default).
    pub fn marker_shape(mut self, shape: MarkerShape) -> Self {
        self.marker_shape = shape;
        self
    }

    /// The marker's color (the accent by default).
    pub fn marker_color(mut self, color: Semantic) -> Self {
        self.marker_color = color;
        self
    }

    /// A flag at the start line and, unless green, over the marker.
    pub fn flag(mut self, flag: Flag) -> Self {
        self.flag = Some(flag);
        self
    }

    /// A pit lane beside the longest straight.
    pub fn pit_lane(mut self, show: bool) -> Self {
        self.pit_lane = show;
        self
    }

    /// The marker leaves the track and waits in the pit box (with [`pit_lane`](Self::pit_lane)).
    pub fn marker_in_pit(mut self, in_pit: bool) -> Self {
        self.marker_in_pit = in_pit;
        self
    }

    /// A safety car a little ahead of the marker.
    pub fn safety_car(mut self, show: bool) -> Self {
        self.safety_car = show;
        self
    }

    /// A see-through marker where things were expected to be.
    pub fn ghost(mut self, segment: usize, fraction: f32) -> Self {
        self.ghost = Some((segment, if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 }));
        self
    }

    /// DRS zones along the two longest straights.
    pub fn drs_zones(mut self, show: bool) -> Self {
        self.drs_zones = show;
        self
    }

    /// The DRS zones light up and pulse, and the marker glows green.
    pub fn drs_active(mut self, active: bool) -> Self {
        self.drs_active = active;
        self
    }

    /// The weather over the track.
    pub fn weather(mut self, weather: Weather) -> Self {
        self.weather = weather;
        self
    }

    /// Confetti and the checkered flag: the lap is over.
    pub fn celebrate(mut self, celebrate: bool) -> Self {
        self.celebrate = celebrate;
        self
    }

    /// A small map of the whole track in this corner, while the camera rides the marker.
    pub fn minimap(mut self, corner: TrackCorner) -> Self {
        self.minimap = Some(corner);
        self
    }

    /// Shows how things stood at `at` (seconds of the clock of the stretches'
    /// [times](TrackSegment::timed)): what was done, what was running and where the marker was.
    pub fn time(mut self, at: f64) -> Self {
        self.time = at.is_finite().then_some(at);
        self
    }

    /// The zoom the app holds (for a `ZoomControl` beside it); without it the track keeps its
    /// own.
    pub fn zoom(mut self, zoom: Binding<ZoomView>) -> Self {
        self.zoom = Some(zoom);
        self
    }

    /// Whether pinching zooms and the wheel moves the track (on by default). While the whole track
    /// is in view, the wheel scrolls what the track is in.
    pub fn zoomable(mut self, zoomable: bool) -> Self {
        self.zoomable = zoomable;
        self
    }

    /// Whether the dashes run, the ring pulses and the camera glides (on by default). Off, it
    /// stands still as with reduced motion: for printing, or a screen that saves its battery.
    pub fn animated(mut self, animated: bool) -> Self {
        self.animated = animated;
        self
    }

    /// Its width in logical pixels (as wide as its parent allows by default).
    pub fn width(mut self, width: f32) -> Self {
        self.width = width.is_finite().then_some(width.max(0.0));
        self
    }

    /// Its height in logical pixels (220 by default).
    pub fn height(mut self, height: f32) -> Self {
        self.height = if height.is_finite() { height.max(0.0) } else { 220.0 };
        self
    }

    /// How much of the free height of the column it is in it takes (none by default): as tall as
    /// its parent lets it, and never less than its [`height`](Self::height).
    pub fn grow(mut self, grow: f32) -> Self {
        self.grow = if grow.is_finite() { grow.max(0.0) } else { 0.0 };
        self
    }

    /// Its name for screen readers ("Session").
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// Runs with the stretch clicked (or chosen with the arrow keys and Enter).
    pub fn on_segment_click(mut self, handler: impl Fn(usize) + 'static) -> Self {
        self.on_segment_click = Some(Rc::new(handler));
        self
    }

    /// Runs with the stretch under the pointer, and `None` when it leaves.
    pub fn on_segment_hover(mut self, handler: impl Fn(Option<usize>) + 'static) -> Self {
        self.on_segment_hover = Some(Rc::new(handler));
        self
    }

    /// Runs, while the track is built, for each sector that has just closed: the marker went past
    /// its end. For a sound.
    pub fn on_sector_closed(mut self, handler: impl Fn(usize) + 'static) -> Self {
        self.on_sector_closed = Some(Rc::new(handler));
        self
    }

    /// Runs, while the track is built, when the flag changes. For a sound.
    pub fn on_flag(mut self, handler: impl Fn(Flag) + 'static) -> Self {
        self.on_flag = Some(Rc::new(handler));
        self
    }

    /// The stretches' states and the marker, at [`time`](Self::time) when it is given and some
    /// stretch has times.
    fn standing(&self) -> (Vec<SegmentState>, Option<(usize, f32)>) {
        let timed = self.segments.iter().any(|s| s.span.is_some());
        match (self.time, timed) {
            (Some(at), true) => {
                let mut marker = None;
                let states = self
                    .segments
                    .iter()
                    .enumerate()
                    .map(|(i, s)| match s.span {
                        Some((_, end)) if end <= at => SegmentState::Done,
                        Some((start, end)) if start <= at => {
                            marker = Some((i, ((at - start) / (end - start).max(1e-9)) as f32));
                            SegmentState::Current
                        }
                        _ => SegmentState::Upcoming,
                    })
                    .collect();
                // Past the end, the marker waits at the line.
                if marker.is_none() && self.segments.iter().all(|s| s.span.is_some_and(|(_, end)| end <= at))
                {
                    marker = Some((self.segments.len().saturating_sub(1), 1.0));
                }
                (states, marker.or(self.marker))
            }
            _ => (self.segments.iter().map(|s| s.state).collect(), self.marker),
        }
    }

    /// What screen readers hear about stretch `index`.
    fn spoken(&self, index: usize) -> String {
        let Some(segment) = self.segments.get(index) else { return String::new() };
        let name = if segment.label.is_empty() { format!("{}", index + 1) } else { segment.label.clone() };
        if segment.detail.is_empty() { name } else { format!("{name}: {}", segment.detail) }
    }
}

impl View for TrackMap {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let reduced = cx.reduced_motion() || !self.animated;
        let track = track_layout(&self.segments, self.closed);
        let (states, marker) = self.standing();
        let own_zoom = cx.use_state(ZoomView::fit);
        let zoom_binding = self.zoom.clone().unwrap_or_else(|| own_zoom.binding());
        let zoom = zoom_binding.get();

        // Sounds are the app's: tell it what closed and which flag went up.
        let current = states
            .iter()
            .position(|s| *s == SegmentState::Current)
            .unwrap_or_else(|| states.iter().filter(|s| **s == SegmentState::Done).count());
        let last_current = cx.use_state(|| None::<usize>);
        if let Some(before) = *last_current.peek()
            && current > before
            && let Some(closed) = &self.on_sector_closed
        {
            (before..current).for_each(|k| closed(k));
        }
        if *last_current.peek() != Some(current) {
            last_current.set(Some(current));
        }
        let last_flag = cx.use_state(|| None::<Flag>);
        let flag = if self.celebrate { Some(Flag::Checkered) } else { self.flag };
        if *last_flag.peek() != flag {
            if let (Some(on_flag), Some(raised)) = (&self.on_flag, flag) {
                on_flag(raised);
            }
            last_flag.set(flag);
        }

        let mut map = self.clone();
        map.flag = flag;
        let colors = Palette {
            runoff: theme.color(Semantic::Surface),
            asphalt: theme.color(Semantic::Control),
            slab: theme.color(Semantic::Canvas),
            lines: theme.color(Semantic::InkMuted),
            ink: theme.color(Semantic::Ink),
            canvas: theme.color(Semantic::Canvas),
            danger: theme.color(Semantic::Danger),
            warning: theme.color(Semantic::Warning),
            success: theme.color(Semantic::Success),
            accent: theme.color(Semantic::Accent),
            border: theme.color(Semantic::Border),
            marker: theme.color(self.marker_color),
            segments: self
                .segments
                .iter()
                .map(|s| s.color.map_or_else(|| s.tone.color(&theme), |c| theme.color(c)))
                .collect(),
        };
        let model = Rc::new(Model { track, states, marker, ghost: self.ghost, map, colors, reduced, zoom });
        let seen = cx.use_state(|| Rc::new(RefCell::new(Seen::default()))).peek().clone();
        let hovered: State<Option<usize>> = cx.use_state(|| None);
        if !cx.is_hover_within() && hovered.get().is_some() && !cx.is_focused() {
            hovered.set(None);
        }

        let mut children = Vec::new();
        // Weather and celebration: points of light over the track, as wide as it was last time.
        let wide = self
            .width
            .unwrap_or_else(|| seen.borrow().lens.map_or(cx.viewport().width, |lens| lens.frame.width()));
        // As tall as it ended up, when its parent decides.
        let follows = self.grow > 0.0 && (self.celebrate || self.weather == Weather::Rain);
        let tall = cx.scroll_viewport().filter(|_| follows).map_or(self.height, |size| size.height);
        let over = |cx: &mut BuildCx<'_>, field: ParticleField| {
            let field = cx.child(&field.width(wide).height(tall));
            cx.container(
                LayoutStyle { absolute: Some((0.0, 0.0)), ..LayoutStyle::leaf() },
                &[field],
                Paint::None,
            )
        };
        if self.weather == Weather::Rain {
            let rain = ParticleField::new(ParticleShape::cloud())
                .count(420)
                .size(0.8, 1.6)
                .color(Semantic::InkMuted)
                .drift(-0.05, 1.1)
                .spread(0.0)
                .trail(0.6)
                .physics(ParticlePhysics::none());
            children.push(over(cx, rain));
        }
        if self.celebrate {
            let confetti = ParticleField::new(ParticleShape::cloud())
                .count(600)
                .size(1.5, 3.4)
                .palette(vec![
                    Semantic::Accent,
                    Semantic::Success,
                    Semantic::Warning,
                    Semantic::Danger,
                    Semantic::Ink,
                ])
                .drift(0.02, 0.35)
                .twinkle(0.7)
                .bloom(0.6)
                .physics(ParticlePhysics::lively());
            children.push(over(cx, confetti));
        }
        // The tooltip's anchor: the middle of the stretch under the pointer, where it was last seen.
        let anchor = hovered.get().and_then(|segment| {
            let lens = seen.borrow().lens?;
            let p = lens.point(model.track.point_at(segment, 0.5).point);
            Some(cx.container(
                LayoutStyle {
                    absolute: Some((p.x - lens.frame.x(), p.y - lens.frame.y())),
                    width: Some(0.0),
                    height: Some(0.0),
                    ..LayoutStyle::leaf()
                },
                &[],
                Paint::None,
            ))
        });
        children.extend(anchor);

        let (painted, seen_paint) = (model.clone(), seen.clone());
        let node = cx.container(
            LayoutStyle {
                width: self.width,
                height: Some(self.height),
                grow: self.grow,
                align_self: self.width.is_none().then_some(Align::Stretch),
                ..LayoutStyle::stack(ravenrs_layout::Axis::Vertical)
            },
            &children,
            Paint::Live(Rc::new(move |frame: Rect, time: f64, scene: &mut Scene| {
                paint_track(&painted, &mut seen_paint.borrow_mut(), frame, time, scene);
            })),
        );
        if follows {
            cx.report_frame(node);
        }

        // The pointer: which stretch, for the tooltip and the click.
        let pointer = cx.use_state(|| Rc::new(Cell::new(None::<Point>))).peek().clone();
        {
            let (seen, model, hovered, pointer, on_hover) = (
                seen.clone(),
                model.clone(),
                hovered.clone(),
                pointer.clone(),
                self.on_segment_hover.clone(),
            );
            cx.on_pointer_move(
                node,
                Rc::new(move |at: Point, _frame: Rect| {
                    pointer.set(Some(at));
                    let lens = seen.borrow().lens;
                    let found = lens.and_then(|lens| hit(&model.track, &lens, at));
                    if hovered.get() != found {
                        hovered.set(found);
                        if let Some(on_hover) = &on_hover {
                            on_hover(found);
                        }
                    }
                }),
            );
        }
        if let Some(on_click) = self.on_segment_click.clone() {
            let (seen, model, pointer, hovered) =
                (seen.clone(), model.clone(), pointer.clone(), hovered.clone());
            cx.on_click(
                node,
                Rc::new(move || {
                    let lens = seen.borrow().lens;
                    let found = match (pointer.get(), lens) {
                        (Some(at), Some(lens)) => hit(&model.track, &lens, at),
                        _ => hovered.get(),
                    };
                    if let Some(segment) = found {
                        on_click(segment);
                    }
                }),
            );
            cx.cursor(node, CursorIcon::Pointer);
        }
        // The arrow keys go from stretch to stretch; Enter clicks the one chosen.
        {
            let (hovered, count) = (hovered.clone(), self.segments.len());
            cx.on_key(
                node,
                Rc::new(move |key, _| {
                    if count == 0 {
                        return false;
                    }
                    let now = hovered.get();
                    let next = match key {
                        Key::ArrowRight | Key::ArrowDown => now.map_or(0, |i| (i + 1) % count),
                        Key::ArrowLeft | Key::ArrowUp => now.map_or(count - 1, |i| (i + count - 1) % count),
                        Key::Home => 0,
                        Key::End => count - 1,
                        Key::Escape if now.is_some() => {
                            hovered.set(None);
                            return true;
                        }
                        _ => return false,
                    };
                    hovered.set(Some(next));
                    true
                }),
            );
            cx.focusable(node, theme.radii.md);
        }
        if self.zoomable {
            let binding = zoom_binding.clone();
            cx.on_pinch(
                node,
                Rc::new(move |more: f32| {
                    let mut view = binding.get();
                    view.scale = (view.scale * (1.0 + more)).clamp(0.5, 8.0);
                    view.fit = false;
                    binding.set(view);
                }),
            );
            // With the whole track in view there is nowhere to move it: the wheel goes to the page.
            if !zoom.fit {
                let (binding, seen) = (zoom_binding.clone(), seen.clone());
                cx.on_wheel(
                    node,
                    Rc::new(move |delta: Point| {
                        let Some(lens) = seen.borrow().lens else { return };
                        let fit = (lens.frame.width() / TRACK_FRAME.width)
                            .min(lens.frame.height() / TRACK_FRAME.height)
                            .max(1e-3);
                        let mut view = binding.get();
                        let per = fit * view.scale.max(0.05);
                        view.center = Point::new(
                            (view.center.x + delta.x / per / TRACK_FRAME.width).clamp(0.0, 1.0),
                            (view.center.y + delta.y / per / TRACK_FRAME.height).clamp(0.0, 1.0),
                        );
                        view.fit = false;
                        binding.set(view);
                    }),
                );
            }
        }

        if let (Some(segment), Some(anchor)) = (hovered.get(), anchor) {
            let text = self.spoken(segment);
            if !text.is_empty() {
                cx.overlay(anchor, Placement::AboveCenter, &Bubble(&text), None);
            }
        }

        let done = model.states.iter().filter(|s| **s == SegmentState::Done).count() as f64;
        let progress = match marker {
            Some((segment, fraction)) if model.states.get(segment) == Some(&SegmentState::Current) => {
                done + f64::from(fraction)
            }
            _ => done,
        };
        let percent = 100.0 * progress / self.segments.len().max(1) as f64;
        let name = if self.label.is_empty() { cx.labels().track.clone() } else { self.label.clone() };
        let mut semantics = Semantics::new(Role::ProgressIndicator)
            .name(name)
            .numeric(percent, 0.0, 100.0, None)
            .description((0..self.segments.len()).map(|i| self.spoken(i)).collect::<Vec<_>>().join("; "));
        if let Some(index) = hovered.get().or_else(|| (current < self.segments.len()).then_some(current)) {
            semantics = semantics.value(format!(
                "{} {}/{}: {}",
                cx.labels().track_sector,
                index + 1,
                self.segments.len(),
                self.spoken(index)
            ));
        }
        cx.semantics(node, semantics);
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lap() -> Vec<TrackSegment> {
        (0..5).map(|i| TrackSegment::new(1.0 + i as f32 * 0.3).difficulty(0.2 * i as f32).seed(i)).collect()
    }

    const FRAME: Rect = Rect::new(0.0, 0.0, 600.0, 300.0);

    #[test]
    fn tilted_the_near_edge_is_wider_than_the_far_one() {
        let lens =
            Lens { chase: None, tilt: Some(0.9), zoom: 1.0, center: Point::new(0.5, 0.5), frame: FRAME };
        let width = |y: f32| lens.point(Point::new(200.0, y)).x - lens.point(Point::new(100.0, y)).x;
        assert!(width(150.0) > width(0.0) * 1.2, "near {} far {}", width(150.0), width(0.0));
        assert!(
            lens.point(Point::new(150.0, 0.0)).y < lens.point(Point::new(150.0, 150.0)).y,
            "the far side is up"
        );
        let flat = Lens { tilt: None, ..lens };
        assert!(
            (flat.point(Point::new(200.0, 0.0)).x - flat.point(Point::new(100.0, 0.0)).x - 200.0).abs()
                < 1e-3
        );
    }

    #[test]
    fn riding_the_car_keeps_it_in_one_place_pointing_up() {
        let track = track_layout(&lap(), true);
        for view in [None, Some(0.9)] {
            let on_screen = |segment: usize, fraction: f32| {
                let s = track.point_at(segment, fraction);
                let lens = Lens {
                    chase: Some((s.point, s.direction.y.atan2(s.direction.x))),
                    tilt: view,
                    zoom: 1.0,
                    center: Point::new(0.5, 0.5),
                    frame: FRAME,
                };
                (
                    lens.point(s.point),
                    lens.point(Point::new(s.point.x + s.direction.x, s.point.y + s.direction.y)),
                )
            };
            let (a, ahead) = on_screen(0, 0.7);
            let (b, _) = on_screen(3, 0.2);
            assert!((a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3, "{a:?} {b:?}");
            assert!((ahead.x - a.x).abs() < 1e-2 && ahead.y < a.y, "it points up: {a:?} {ahead:?}");
        }
    }

    #[test]
    fn a_click_finds_its_stretch_in_every_view() {
        let track = track_layout(&lap(), true);
        for (tilt, chase, zoom) in [
            (None, false, 1.0),
            (Some(0.9), false, 1.0),
            (None, true, 1.0),
            (Some(0.9), false, 2.5),
            (None, true, 1.8),
        ] {
            let s = track.point_at(2, 0.5);
            let lens = Lens {
                chase: chase.then(|| (s.point, s.direction.y.atan2(s.direction.x))),
                tilt,
                zoom,
                center: Point::new(0.5, 0.5),
                frame: FRAME,
            };
            for segment in 0..track.segment_count() {
                let at = lens.point(track.point_at(segment, 0.5).point);
                if FRAME.contains(at) {
                    assert_eq!(hit(&track, &lens, at), Some(segment), "{tilt:?} {chase} {zoom}");
                }
            }
            assert_eq!(hit(&track, &lens, Point::new(-500.0, -500.0)), None);
        }
    }

    #[test]
    fn time_replays_how_things_stood() {
        let segments: Vec<TrackSegment> =
            (0..4).map(|i| TrackSegment::new(1.0).timed(i as f64 * 10.0, i as f64 * 10.0 + 10.0)).collect();
        let (states, marker) = TrackMap::new(segments.clone()).time(25.0).standing();
        assert_eq!(
            states,
            [SegmentState::Done, SegmentState::Done, SegmentState::Current, SegmentState::Upcoming]
        );
        assert_eq!(marker, Some((2, 0.5)));
        let (states, marker) = TrackMap::new(segments.clone()).time(-1.0).standing();
        assert!(states.iter().all(|s| *s == SegmentState::Upcoming) && marker.is_none());
        let (states, marker) = TrackMap::new(segments).time(99.0).standing();
        assert!(states.iter().all(|s| *s == SegmentState::Done));
        assert_eq!(marker, Some((3, 1.0)));
    }
}
