//! The shape of a [`TrackMap`](crate::TrackMap): a circuit, or an open route, made from the
//! stretches it is given. Pure and public, so that it can be tested and reused on its own.

use ravenrs_core::{Point, Size};
use ravenrs_style::Semantic;

use crate::Tone;

/// The box every track is laid out in, in units of its own: 300 by 150.
pub const TRACK_FRAME: Size = Size::new(300.0, 150.0);
/// Half the width of the asphalt, in the units of [`TRACK_FRAME`].
pub const TRACK_HALF_WIDTH: f32 = 5.0;
/// Samples along the whole track.
const SAMPLES: usize = 720;
/// Samples of the spline between two control points, before it is measured.
const DENSE: usize = 24;
/// Room kept between the track and the edge of [`TRACK_FRAME`].
const MARGIN: f32 = 14.0;
/// The least a stretch counts for, so that none vanishes.
const LEAST_WEIGHT: f32 = 0.1;

/// Where a stretch of a [`TrackMap`](crate::TrackMap) stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum SegmentState {
    /// Already done: its racing line is drawn whole.
    Done,
    /// Where things are now: its racing line runs dashed.
    Current,
    /// Still ahead: no racing line yet.
    #[default]
    Upcoming,
}

/// One stretch of a [`TrackMap`](crate::TrackMap): a sector of a lap, a step of a delivery, a
/// leg of a route.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct TrackSegment {
    pub(crate) weight: f32,
    pub(crate) difficulty: f32,
    pub(crate) seed: u32,
    pub(crate) tone: Tone,
    pub(crate) color: Option<Semantic>,
    pub(crate) label: String,
    pub(crate) detail: String,
    pub(crate) state: SegmentState,
    pub(crate) span: Option<(f64, f64)>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl TrackSegment {
    /// A stretch that takes `weight` of the lap, compared with the others (how long it took, or
    /// how long it should). Zero, negative or not a number counts as the least there is.
    pub fn new(weight: f32) -> Self {
        Self {
            weight: if weight.is_finite() { weight.max(LEAST_WEIGHT) } else { LEAST_WEIGHT },
            difficulty: 0.0,
            seed: 0,
            tone: Tone::Neutral,
            color: None,
            label: String::new(),
            detail: String::new(),
            state: SegmentState::Upcoming,
            span: None,
        }
    }

    /// How hard it is, from 0 (a straight) to 1 (chicanes and hairpins).
    pub fn difficulty(mut self, difficulty: f32) -> Self {
        self.difficulty = if difficulty.is_finite() { difficulty.clamp(0.0, 1.0) } else { 0.0 };
        self
    }

    /// Fixes the drawing of its curves: the same seed, the same curves.
    pub fn seed(mut self, seed: u32) -> Self {
        self.seed = seed;
        self
    }

    /// The color of its racing line, among the five tones.
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    /// The color of its racing line, as any role of the theme. It wins over the tone.
    pub fn color(mut self, color: Semantic) -> Self {
        self.color = Some(color);
        self
    }

    /// Its name, which screen readers and the tooltip say ("Sector 2").
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// What more there is to say about it ("19 min, above the average").
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    /// Where it stands.
    pub fn state(mut self, state: SegmentState) -> Self {
        self.state = state;
        self
    }

    /// When it began and ended, in seconds of any clock, for
    /// [`TrackMap::time`](crate::TrackMap::time) to replay it. An end before the start is taken
    /// as the start.
    pub fn timed(mut self, start: f64, end: f64) -> Self {
        if start.is_finite() && end.is_finite() {
            self.span = Some((start, end.max(start)));
        }
        self
    }
}

/// One point along a laid-out track.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct TrackSample {
    /// Where it is, in the units of [`TRACK_FRAME`].
    pub point: Point,
    /// Which way the track goes there, of length 1.
    pub direction: Point,
    /// How much the track turns there, in radians per unit of length.
    pub curvature: f32,
    /// Which stretch it belongs to.
    pub segment: usize,
}

/// A track laid out from its stretches by [`track_layout`]: evenly spaced samples, each stretch
/// a run of them in order.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct TrackGeometry {
    samples: Vec<TrackSample>,
    starts: Vec<usize>,
    closed: bool,
    length: f32,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl TrackGeometry {
    /// Every sample, start to finish.
    pub fn samples(&self) -> &[TrackSample] {
        &self.samples
    }

    /// How many stretches it has.
    pub fn segment_count(&self) -> usize {
        self.starts.len()
    }

    /// Whether it is a lap that closes, or a route from one end to the other.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Its length, in the units of [`TRACK_FRAME`].
    pub fn length(&self) -> f32 {
        self.length
    }

    /// The samples of stretch `segment`, as a range into [`samples`](Self::samples); empty for
    /// one it does not have.
    pub fn sector(&self, segment: usize) -> std::ops::Range<usize> {
        let Some(start) = self.starts.get(segment).copied() else { return 0..0 };
        let end = self.starts.get(segment + 1).copied().unwrap_or(self.samples.len());
        start..end
    }

    /// How much of the whole length stretch `segment` takes, from 0 to 1.
    pub fn share(&self, segment: usize) -> f32 {
        self.sector(segment).len() as f32 / self.samples.len().max(1) as f32
    }

    /// How much stretch `segment` turns in all, in radians.
    pub fn turning(&self, segment: usize) -> f32 {
        let step = self.length / self.samples.len().max(1) as f32;
        self.sector(segment).map(|i| self.samples[i].curvature * step).sum()
    }

    /// The point `fraction` of the way through stretch `segment` (0 its start, 1 its end).
    pub fn point_at(&self, segment: usize, fraction: f32) -> TrackSample {
        let range = self.sector(segment.min(self.starts.len().saturating_sub(1)));
        if range.is_empty() {
            return self.samples.first().copied().unwrap_or(TrackSample {
                point: Point::new(TRACK_FRAME.width / 2.0, TRACK_FRAME.height / 2.0),
                direction: Point::new(1.0, 0.0),
                curvature: 0.0,
                segment: 0,
            });
        }
        let fraction = if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 };
        let at = range.start as f32 + fraction * (range.len() as f32 - 1.0).max(0.0);
        let (i, t) = (at.floor() as usize, at.fract());
        let a = self.samples[i.min(self.samples.len() - 1)];
        let b = self.samples[(i + 1).min(range.end - 1)];
        TrackSample {
            point: Point::new(
                a.point.x + (b.point.x - a.point.x) * t,
                a.point.y + (b.point.y - a.point.y) * t,
            ),
            ..a
        }
    }

    /// The point `fraction` of the way round the whole track.
    pub fn point_along(&self, fraction: f32) -> TrackSample {
        let fraction = if fraction.is_finite() { fraction.rem_euclid(1.0) } else { 0.0 };
        let i = ((fraction * self.samples.len() as f32) as usize).min(self.samples.len().saturating_sub(1));
        self.samples.get(i).copied().unwrap_or_else(|| self.point_at(0, 0.0))
    }

    /// The stretch nearest to `point`, how far through it, and how far away, in the units of
    /// [`TRACK_FRAME`].
    pub fn nearest(&self, point: Point) -> Option<(usize, f32, f32)> {
        let (index, sample) = self.samples.iter().enumerate().min_by(|(_, a), (_, b)| {
            let da = (a.point.x - point.x).hypot(a.point.y - point.y);
            let db = (b.point.x - point.x).hypot(b.point.y - point.y);
            da.total_cmp(&db)
        })?;
        let range = self.sector(sample.segment);
        let fraction = (index - range.start) as f32 / (range.len().max(2) - 1) as f32;
        Some((sample.segment, fraction, (sample.point.x - point.x).hypot(sample.point.y - point.y)))
    }

    /// The straights, longest first, as `(first sample, last sample)`: where the track turns less
    /// than a gentle bend for a long run.
    pub fn straights(&self) -> Vec<(usize, usize)> {
        let mut runs = Vec::new();
        let mut from = None;
        for (i, sample) in self.samples.iter().enumerate() {
            let straight = sample.curvature < 0.012;
            match (straight, from) {
                (true, None) => from = Some(i),
                (false, Some(start)) => {
                    runs.push((start, i - 1));
                    from = None;
                }
                _ => {}
            }
        }
        if let Some(start) = from {
            runs.push((start, self.samples.len() - 1));
        }
        runs.retain(|(a, b)| b - a >= self.samples.len() / 40);
        runs.sort_by_key(|(a, b)| std::cmp::Reverse(b - a));
        runs
    }
}

/// A number from 0 to 1 that is always the same for the same seed and `i`.
fn noise(seed: u32, i: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9) ^ i.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65_535.0
}

/// A point of the base shape `u` of the way round (or along, for a route), and the way in.
fn base(u: f32, closed: bool) -> (Point, Point) {
    let (center, radius) = (Point::new(150.0, 75.0), (118.0, 54.0));
    if closed {
        // A superellipse: long straights and tight corners, from the middle of the bottom
        // straight, clockwise on the screen.
        let theta = std::f32::consts::FRAC_PI_2 - std::f32::consts::TAU * u;
        let (c, s) = (theta.cos(), theta.sin());
        let p = Point::new(
            center.x + radius.0 * c.signum() * c.abs().powf(0.55),
            center.y + radius.1 * s.signum() * s.abs().powf(0.55),
        );
        let (dx, dy) = (center.x - p.x, center.y - p.y);
        let l = dx.hypot(dy).max(f32::EPSILON);
        (p, Point::new(dx / l, dy / l))
    } else {
        // A route that wanders left to right.
        let p = Point::new(24.0 + 252.0 * u, 75.0 + 34.0 * (u * std::f32::consts::TAU * 1.25).sin());
        (p, Point::new(0.0, -1.0))
    }
}

fn catmull(p0: Point, p1: Point, p2: Point, p3: Point, t: f32) -> Point {
    let (t2, t3) = (t * t, t * t * t);
    let f = |a: f32, b: f32, c: f32, d: f32| {
        0.5 * (2.0 * b
            + (-a + c) * t
            + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
            + (-a + 3.0 * b - 3.0 * c + d) * t3)
    };
    Point::new(f(p0.x, p1.x, p2.x, p3.x), f(p0.y, p1.y, p2.y, p3.y))
}

/// The control points of the track when each stretch takes `widths` of the base shape: spread
/// evenly round it, each pushed in and out by the stretch it falls in, smoothly, so that the
/// bends of a hard stretch fade out at its ends and the spline never ties a knot.
fn controls(segments: &[TrackSegment], widths: &[f32], closed: bool) -> (Vec<Point>, Vec<f32>) {
    let tame = (8.0 / segments.len().max(1) as f32).min(1.0);
    let even = 1.0 / segments.len().max(1) as f32;
    let count = (segments.len() * 10).max(60);
    let last = if closed { count } else { count - 1 };
    let mut starts = Vec::with_capacity(widths.len());
    let mut u0 = 0.0;
    for width in widths {
        starts.push(u0);
        u0 += width;
    }
    let mut points = Vec::with_capacity(count);
    let mut us = Vec::with_capacity(count);
    for k in 0..count {
        let u = k as f32 / last as f32;
        let owner = starts.iter().rposition(|start| *start <= u).unwrap_or(0).min(segments.len() - 1);
        let (segment, width) = (&segments[owner], widths[owner].max(1e-6));
        let v = ((u - starts[owner]) / width).clamp(0.0, 1.0);
        let bends = 1.0 + (segment.difficulty * 4.0).round();
        let bend = (v * bends).floor() as u32;
        let wobble = 0.7 + 0.3 * noise(segment.seed, bend);
        // A short stretch gets small chicanes, so that it keeps to its share of the lap.
        let amplitude = segment.difficulty * 22.0 * wobble * tame * (width / even).min(1.0);
        let wave = (v * bends * std::f32::consts::PI).sin();
        let envelope = (v * std::f32::consts::PI).sin();
        let shift = amplitude * envelope * if wave > 0.0 { wave } else { wave * 0.35 };
        let (p, inward) = base(u, closed);
        points.push(Point::new(p.x + inward.x * shift, p.y + inward.y * shift));
        us.push(u);
    }
    (points, us)
}

/// The spline through `points`, densely, with the index of the dense point where each control
/// point is.
fn spline(points: &[Point], closed: bool) -> (Vec<Point>, Vec<usize>) {
    let n = points.len();
    let at = |i: isize| -> Point {
        if closed {
            points[i.rem_euclid(n as isize) as usize]
        } else {
            points[i.clamp(0, n as isize - 1) as usize]
        }
    };
    let spans = if closed { n } else { n - 1 };
    let mut dense = Vec::with_capacity(spans * DENSE + 1);
    let mut marks = Vec::with_capacity(n);
    for i in 0..spans {
        marks.push(dense.len());
        let i = i as isize;
        for k in 0..DENSE {
            dense.push(catmull(at(i - 1), at(i), at(i + 1), at(i + 2), k as f32 / DENSE as f32));
        }
    }
    if !closed {
        marks.push(dense.len());
        dense.push(points[n - 1]);
    }
    (dense, marks)
}

/// The length along `dense` up to each of its points.
fn lengths(dense: &[Point], closed: bool) -> Vec<f32> {
    let mut along = vec![0.0];
    for pair in dense.windows(2) {
        let last = *along.last().unwrap_or(&0.0);
        along.push(last + (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y));
    }
    if closed {
        let (first, last) = (dense[0], dense[dense.len() - 1]);
        let end = *along.last().unwrap_or(&0.0) + (first.x - last.x).hypot(first.y - last.y);
        along.push(end);
    }
    along
}

/// Lays out a track from its stretches: a lap when `closed`, a route from left to right when
/// not. Easy stretches become straights and hard ones chicanes and hairpins; each takes its
/// share of the length by its weight; the same stretches always give the same track, which
/// stays inside [`TRACK_FRAME`]. With no stretches it is a plain oval (or a plain route).
pub fn track_layout(segments: &[TrackSegment], closed: bool) -> TrackGeometry {
    let plain;
    let segments = if segments.is_empty() {
        plain = vec![TrackSegment::new(1.0)];
        &plain[..]
    } else {
        segments
    };
    let total: f32 = segments.iter().map(|s| s.weight.max(LEAST_WEIGHT)).sum();
    let target: Vec<f32> = segments.iter().map(|s| s.weight.max(LEAST_WEIGHT) / total).collect();
    // Hard stretches are longer than their share of the base shape; give them less of it until
    // the bends of each stretch fall in its share of the real length.
    let mut widths = target.clone();
    let mut shaped = None;
    for _ in 0..10 {
        let (points, us) = controls(segments, &widths, closed);
        let (dense, marks) = spline(&points, closed);
        let along = lengths(&dense, closed);
        let whole = *along.last().unwrap_or(&1.0);
        // The length up to `u` of the base shape, between the control points around it.
        let length_at = |u: f32| {
            let k = us.partition_point(|x| *x <= u).clamp(1, us.len());
            let (k0, k1) = (k - 1, k.min(us.len() - 1));
            let (l0, l1) = (along[marks[k0]], if k1 == k0 { whole } else { along[marks[k1]] });
            let (u0, u1) = (us[k0], if k1 == k0 { 1.0 } else { us[k1] });
            l0 + (l1 - l0) * ((u - u0) / (u1 - u0).max(1e-6)).clamp(0.0, 1.0)
        };
        let mut u = 0.0;
        let mut actual = Vec::with_capacity(widths.len());
        for width in &widths {
            actual.push(((length_at(u + width) - length_at(u)) / whole).max(1e-4));
            u += width;
        }
        for k in 0..widths.len() {
            widths[k] *= (target[k] / actual[k]).sqrt();
        }
        let sum: f32 = widths.iter().sum();
        widths.iter_mut().for_each(|w| *w /= sum);
        shaped = Some((dense, along));
    }
    let Some((dense, along)) = shaped else {
        return TrackGeometry { samples: Vec::new(), starts: Vec::new(), closed, length: 0.0 };
    };
    let whole = *along.last().unwrap_or(&1.0);
    // Each stretch gets exactly its share of the length: where it ends, of the whole.
    let ends: Vec<f32> = target
        .iter()
        .scan(0.0, |end, share| {
            *end += share;
            Some(*end)
        })
        .collect();
    // Resampled evenly, each stretch from its share of the length.
    let mut points = Vec::with_capacity(SAMPLES);
    let mut owners = Vec::with_capacity(SAMPLES);
    let count = if closed { SAMPLES } else { SAMPLES - 1 };
    for k in 0..SAMPLES {
        let s = whole * k as f32 / count as f32;
        let j = along.partition_point(|a| *a <= s).clamp(1, along.len() - 1);
        let span = (along[j] - along[j - 1]).max(1e-6);
        let t = ((s - along[j - 1]) / span).clamp(0.0, 1.0);
        let (a, b) = (dense[(j - 1) % dense.len()], dense[j % dense.len()]);
        points.push(Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
        // By the share of the lap and not by `s`, whose last bits come from the sine of the system:
        // a stretch that ends right on a sample would start there on one and at the next on another.
        let share = k as f32 / count as f32 + 0.01 / count as f32;
        owners.push(ends.iter().position(|end| share < *end).unwrap_or(segments.len() - 1));
    }
    // Inside the frame, with room around it, keeping its proportions.
    let (mut min, mut max) = (Point::new(f32::MAX, f32::MAX), Point::new(f32::MIN, f32::MIN));
    for p in &points {
        min = Point::new(min.x.min(p.x), min.y.min(p.y));
        max = Point::new(max.x.max(p.x), max.y.max(p.y));
    }
    let room = Size::new(TRACK_FRAME.width - MARGIN * 2.0, TRACK_FRAME.height - MARGIN * 2.0);
    let scale = (room.width / (max.x - min.x).max(1.0)).min(room.height / (max.y - min.y).max(1.0)).min(1.0);
    let offset = Point::new(
        (TRACK_FRAME.width - (max.x - min.x) * scale) / 2.0 - min.x * scale,
        (TRACK_FRAME.height - (max.y - min.y) * scale) / 2.0 - min.y * scale,
    );
    let points: Vec<Point> =
        points.iter().map(|p| Point::new(p.x * scale + offset.x, p.y * scale + offset.y)).collect();
    let n = points.len();
    let direction = |i: usize| {
        let (a, b) = if closed {
            (points[(i + n - 1) % n], points[(i + 1) % n])
        } else {
            (points[i.saturating_sub(1)], points[(i + 1).min(n - 1)])
        };
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l = dx.hypot(dy).max(f32::EPSILON);
        Point::new(dx / l, dy / l)
    };
    let directions: Vec<Point> = (0..n).map(direction).collect();
    let step = (whole * scale) / count as f32;
    let samples: Vec<TrackSample> = (0..n)
        .map(|i| {
            let (a, b) = if closed {
                (directions[(i + n - 1) % n], directions[(i + 1) % n])
            } else {
                (directions[i.saturating_sub(1)], directions[(i + 1).min(n - 1)])
            };
            let turn = (a.x * b.y - a.y * b.x).clamp(-1.0, 1.0).asin().abs();
            TrackSample {
                point: points[i],
                direction: directions[i],
                curvature: turn / (2.0 * step).max(1e-6),
                segment: owners[i],
            }
        })
        .collect();
    let mut starts = vec![0; segments.len()];
    for (k, start) in starts.iter_mut().enumerate() {
        *start = owners.iter().position(|o| *o >= k).unwrap_or(n);
    }
    TrackGeometry { samples, starts, closed, length: whole * scale }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lap(n: usize) -> Vec<TrackSegment> {
        (0..n)
            .map(|i| TrackSegment::new(1.0 + i as f32 * 0.3).difficulty((i % 4) as f32 / 3.0).seed(i as u32))
            .collect()
    }

    #[test]
    fn six_stretches_make_six_sectors_that_close_the_lap_the_same_every_time() {
        let a = track_layout(&lap(6), true);
        assert_eq!(a.segment_count(), 6);
        let mut next = 0;
        for k in 0..6 {
            let range = a.sector(k);
            assert_eq!(range.start, next, "sector {k} follows the last");
            assert!(!range.is_empty());
            next = range.end;
        }
        assert_eq!(next, a.samples().len(), "the sectors cover the lap");
        let (first, last) = (a.samples()[0].point, a.samples()[a.samples().len() - 1].point);
        assert!((first.x - last.x).hypot(first.y - last.y) < a.length() / 200.0, "it closes");
        assert_eq!(a, track_layout(&lap(6), true));
    }

    /// A stretch that ends right on a sample lets the next one start there, whatever the last bits
    /// of the length are: the sine of each system gives others.
    #[test]
    fn a_stretch_that_ends_on_a_sample_lets_the_next_start_there() {
        for difficulty in [0.0, 0.3, 0.85, 1.0] {
            for count in [2, 3, 4, 5, 6, 8, 12] {
                let even: Vec<TrackSegment> = (0..count)
                    .map(|i| TrackSegment::new(7.0).difficulty(difficulty).seed(i as u32))
                    .collect();
                let track = track_layout(&even, true);
                let starts: Vec<usize> = (0..count).map(|i| track.sector(i).start).collect();
                let want: Vec<usize> = (0..count).map(|i| (SAMPLES * i).div_ceil(count)).collect();
                assert_eq!(starts, want, "{count} stretches, difficulty {difficulty}");
            }
        }
    }

    #[test]
    fn a_hard_stretch_turns_more_than_an_easy_one() {
        let segments = vec![
            TrackSegment::new(1.0).seed(3),
            TrackSegment::new(1.0).difficulty(1.0).seed(3),
            TrackSegment::new(1.0).seed(4),
            TrackSegment::new(1.0).difficulty(1.0).seed(4),
        ];
        let track = track_layout(&segments, true);
        assert!(track.turning(1) > track.turning(0), "{} > {}", track.turning(1), track.turning(0));
        assert!(track.turning(3) > track.turning(2));
    }

    #[test]
    fn the_sectors_take_the_lap_by_their_weight() {
        let segments = lap(7);
        let total: f32 = segments.iter().map(|s| s.weight).sum();
        let track = track_layout(&segments, true);
        for (k, segment) in segments.iter().enumerate() {
            let expected = segment.weight / total;
            assert!(
                (track.share(k) - expected).abs() <= 0.05 * expected.max(0.02) + 0.01,
                "{k}: {} vs {expected}",
                track.share(k)
            );
        }
    }

    #[test]
    fn nothing_and_odd_weights_still_draw() {
        let oval = track_layout(&[], true);
        assert_eq!(oval.segment_count(), 1);
        assert!(oval.length() > 100.0);
        let odd = track_layout(
            &[
                TrackSegment::new(0.0),
                TrackSegment::new(-4.0),
                TrackSegment::new(f32::NAN).difficulty(f32::NAN),
            ],
            true,
        );
        assert_eq!(odd.segment_count(), 3);
        assert!(odd.samples().iter().all(|s| s.point.x.is_finite() && s.point.y.is_finite()));
        let route = track_layout(&lap(4), false);
        assert!(!route.is_closed());
        assert!(
            route.samples()[0].point.x < route.samples()[route.samples().len() - 1].point.x,
            "left to right"
        );
    }

    /// Whether segments `ab` and `cd` cross.
    fn cross(a: Point, b: Point, c: Point, d: Point) -> bool {
        let side = |p: Point, q: Point, r: Point| (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x);
        let (d1, d2) = (side(a, b, c), side(a, b, d));
        let (d3, d4) = (side(c, d, a), side(c, d, b));
        d1 * d2 < 0.0 && d3 * d4 < 0.0
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(48))]
        #[test]
        fn the_track_stays_in_its_frame_and_never_crosses_itself(
            stretches in proptest::collection::vec((0.1_f32..5.0, 0.0_f32..1.0, 0_u32..10_000), 1..20),
            closed in proptest::bool::ANY,
        ) {
            let segments: Vec<TrackSegment> =
                stretches.iter().map(|(w, d, s)| TrackSegment::new(*w).difficulty(*d).seed(*s)).collect();
            let track = track_layout(&segments, closed);
            for sample in track.samples() {
                proptest::prop_assert!(sample.point.x >= 0.0 && sample.point.x <= TRACK_FRAME.width);
                proptest::prop_assert!(sample.point.y >= 0.0 && sample.point.y <= TRACK_FRAME.height);
            }
            // Every fourth sample is enough to see a crossing.
            let pts: Vec<Point> = track.samples().iter().step_by(4).map(|s| s.point).collect();
            let n = pts.len();
            let spans = if closed { n } else { n - 1 };
            for i in 0..spans {
                for j in (i + 2)..spans {
                    if closed && i == 0 && j == spans - 1 {
                        continue;
                    }
                    proptest::prop_assert!(
                        !cross(pts[i], pts[(i + 1) % n], pts[j], pts[(j + 1) % n]),
                        "spans {} and {} cross", i, j
                    );
                }
            }
        }
    }
}
