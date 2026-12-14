//! A speedometer: a dial with a scale, a red line and a needle that springs to the value, in the
//! looks of a classic car, a racing wheel, a plain arc or a digital display.

use std::rc::Rc;

use ravenrs_core::{Color, PathElement, PathFill, Point, Quad, Rect, Role, Scene, Shadow};
use ravenrs_layout::{Align, LayoutStyle};
use ravenrs_style::{Semantic, TextStyle, Weight};

use crate::context::{BuildCx, NodeId, Paint, Semantics};
use crate::{Text, View, util};

/// How a [`Speedometer`] looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum SpeedometerStyle {
    /// A scale with marks and numbers, and a needle.
    #[default]
    Classic,
    /// A rev counter: an arc of blocks that light up to the value, and a big number.
    Racing,
    /// A thick arc filled to the value, and the number in the middle.
    Arc,
    /// The number, big, over a thin arc.
    Digital,
}

/// Where the needle points for `value`, in degrees clockwise from the right, on a scale from `min`
/// to `max` that starts at `start` and turns `sweep` degrees. A value off the scale stays at its
/// end; one that is not a number, or a scale with no length, points at the start.
pub fn needle_angle(value: f32, min: f32, max: f32, start: f32, sweep: f32) -> f32 {
    start + sweep * fraction(value, min, max)
}

/// How far `value` is along the scale from `min` to `max`, from 0 to 1.
fn fraction(value: f32, min: f32, max: f32) -> f32 {
    let span = max - min;
    if !value.is_finite() || !span.is_finite() || span.abs() < f32::EPSILON {
        return 0.0;
    }
    ((value - min) / span).clamp(0.0, 1.0)
}

/// A point `radius` from `center` at `degrees` clockwise from the right.
fn polar(center: Point, radius: f32, degrees: f32) -> Point {
    let (s, c) = degrees.to_radians().sin_cos();
    Point::new(center.x + c * radius, center.y + s * radius)
}

/// A band of a ring from `from` to `to` degrees, between two radii.
fn arc_band(center: Point, inner: f32, outer: f32, from: f32, to: f32) -> Vec<PathElement> {
    let (from, to) = if to < from { (to, from) } else { (from, to) };
    let steps = (((to - from) / 3.0).ceil() as usize).max(1);
    let mut path = Vec::with_capacity(steps * 2 + 3);
    path.push(PathElement::MoveTo(polar(center, outer, from)));
    for k in 1..=steps {
        path.push(PathElement::LineTo(polar(center, outer, from + (to - from) * k as f32 / steps as f32)));
    }
    for k in (0..=steps).rev() {
        path.push(PathElement::LineTo(polar(center, inner, from + (to - from) * k as f32 / steps as f32)));
    }
    path.push(PathElement::Close);
    path
}

type Format = Rc<dyn Fn(f32) -> String>;

/// A dial that shows how fast, or how full: a scale with marks and numbers, colored zones, a red
/// line, and a needle that springs to the value with the number big in the middle.
///
/// The scale goes from [`range`](Self::range)'s ends over [`sweep`](Self::sweep) degrees (240 by
/// default, open at the bottom), with a mark every [`ticks`](Self::ticks) step. The needle runs
/// with the theme's spring; [`sweep_on_appear`](Self::sweep_on_appear) sweeps to the end and back
/// when it first shows, as a car's dashboard does when it starts. In the
/// [red line](Self::redline) the arc glows and the needle trembles a little. With reduced motion
/// the needle goes straight to the value and stays still.
///
/// [`style`](Self::style) chooses a classic dial, a rev counter of blocks, a plain arc or a
/// digital number. [`peak`](Self::peak) keeps a thin needle at the highest value seen and
/// [`target`](Self::target) marks a goal on the scale. Colors are roles of the theme. Screen
/// readers hear a progress indicator with its [label](Self::label), the value with its
/// [unit](Self::unit), its ends, and when it is in the red line.
///
/// ```
/// use ravenrs_widgets::{Speedometer, SpeedometerStyle};
///
/// let speed = Speedometer::new(142.0).range(0.0, 240.0).unit("km/h").redline(200.0).label("Speed");
/// let revs = Speedometer::new(11_200.0).range(0.0, 15_000.0).ticks(1_000.0, 2).style(SpeedometerStyle::Racing);
/// ```
#[derive(Clone)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Speedometer {
    value: f32,
    min: f32,
    max: f32,
    unit: String,
    label: Option<String>,
    format: Option<Format>,
    sweep: f32,
    start: Option<f32>,
    major: Option<f32>,
    minor: u32,
    zones: Vec<(f32, f32, Semantic)>,
    redline: Option<f32>,
    style: SpeedometerStyle,
    peak: Option<f32>,
    target: Option<f32>,
    size: f32,
    color: Semantic,
    sweep_on_appear: bool,
}

impl std::fmt::Debug for Speedometer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Speedometer")
            .field("value", &self.value)
            .field("range", &(self.min, self.max))
            .field("style", &self.style)
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Speedometer {
    /// A dial at `value`, on a scale from 0 to 100, 180 logical pixels across.
    pub fn new(value: f32) -> Self {
        Self {
            value: if value.is_finite() { value } else { f32::NAN },
            min: 0.0,
            max: 100.0,
            unit: String::new(),
            label: None,
            format: None,
            sweep: 240.0,
            start: None,
            major: None,
            minor: 4,
            zones: Vec::new(),
            redline: None,
            style: SpeedometerStyle::Classic,
            peak: None,
            target: None,
            size: 180.0,
            color: Semantic::Accent,
            sweep_on_appear: false,
        }
    }

    /// The ends of the scale. Reversed ends are swapped; ends that are not numbers keep 0 to 100.
    pub fn range(mut self, min: f32, max: f32) -> Self {
        if min.is_finite() && max.is_finite() {
            (self.min, self.max) = if max < min { (max, min) } else { (min, max) };
        }
        self
    }

    /// The unit, written under the number and heard after it ("km/h").
    pub fn unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = unit.into();
        self
    }

    /// What it measures, for screen readers.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// How the number and the scale's numbers are written (whole numbers by default).
    pub fn format(mut self, format: impl Fn(f32) -> String + 'static) -> Self {
        self.format = Some(Rc::new(format));
        self
    }

    /// How many degrees the scale turns (240 by default, from 30 to 360).
    pub fn sweep(mut self, degrees: f32) -> Self {
        if degrees.is_finite() {
            self.sweep = degrees.clamp(30.0, 360.0);
        }
        self
    }

    /// Where the scale starts, in degrees clockwise from the right (centered on the bottom gap by
    /// default).
    pub fn start_angle(mut self, degrees: f32) -> Self {
        self.start = degrees.is_finite().then_some(degrees);
        self
    }

    /// A big mark with its number every `major`, and `minor` small marks between two big ones
    /// (by default about ten big marks, or fewer where their
    /// numbers would cover one another, and four small between).
    pub fn ticks(mut self, major: f32, minor: u32) -> Self {
        self.major = (major.is_finite() && major > 0.0).then_some(major);
        self.minor = minor.min(20);
        self
    }

    /// Colored stretches of the scale, each `(from, to, role)`.
    pub fn zones(mut self, zones: Vec<(f32, f32, Semantic)>) -> Self {
        self.zones = zones.into_iter().filter(|(a, b, _)| a.is_finite() && b.is_finite()).collect();
        self
    }

    /// The red line: from this value to the end, in the danger color.
    pub fn redline(mut self, from: f32) -> Self {
        self.redline = from.is_finite().then_some(from);
        self
    }

    /// How it looks.
    pub fn style(mut self, style: SpeedometerStyle) -> Self {
        self.style = style;
        self
    }

    /// A thin needle held at this value: the highest seen.
    pub fn peak(mut self, value: f32) -> Self {
        self.peak = value.is_finite().then_some(value);
        self
    }

    /// A mark at a goal on the scale.
    pub fn target(mut self, value: f32) -> Self {
        self.target = value.is_finite().then_some(value);
        self
    }

    /// How wide it is, in logical pixels (180 by default).
    pub fn size(mut self, size: f32) -> Self {
        if size.is_finite() {
            self.size = size.max(48.0);
        }
        self
    }

    /// The needle's and the filled arc's color (the accent by default).
    pub fn color(mut self, color: Semantic) -> Self {
        self.color = color;
        self
    }

    /// Sweeps to the end and back when it first shows, as a car's dashboard does when it starts.
    pub fn sweep_on_appear(mut self, sweep: bool) -> Self {
        self.sweep_on_appear = sweep;
        self
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose(part = "part1"))]
impl Speedometer {
    fn start(&self) -> f32 {
        self.start.unwrap_or(90.0 + (360.0 - self.sweep) / 2.0)
    }

    fn written(&self, value: f32) -> String {
        match &self.format {
            Some(format) => format(value),
            None => format!("{value:.0}"),
        }
    }

    /// The step between big marks: the one given, or a round one that gives about ten.
    fn major_step(&self) -> f32 {
        if let Some(step) = self.major {
            return step;
        }
        // The smallest round step that leaves at most twelve spans.
        let span = (self.max - self.min).max(f32::EPSILON);
        let power = 10_f32.powf((span / 12.0).log10().floor());
        [1.0, 2.0, 2.5, 5.0, 10.0, 20.0]
            .into_iter()
            .map(|m| m * power)
            .find(|s| span / s <= 12.0 + 1e-3)
            .unwrap_or(span / 10.0)
    }

    /// The step between big marks where each shows its number, `apart` saying whether the numbers
    /// of a step clear one another. The one given stays as it is. Of its own, where the round step
    /// would put a number over the next, it is the first larger one that also ends on the end of
    /// the scale, or else the first that clears.
    fn step_with_numbers(&self, mut apart: impl FnMut(&[f32]) -> bool) -> f32 {
        let usual = self.major_step();
        if self.major.is_some() || apart(&self.marks_every(usual)) {
            return usual;
        }
        let span = self.max - self.min;
        let power = 10_f32.powf(usual.log10().floor());
        let clear: Vec<f32> = [2.0, 2.5, 4.0, 5.0, 10.0, 20.0, 25.0, 40.0, 50.0, 100.0]
            .into_iter()
            .map(|m| m * power)
            .filter(|step| *step > usual * 1.001 && *step <= span * 1.001)
            .filter(|step| apart(&self.marks_every(*step)))
            .collect();
        let whole = |step: &&f32| {
            let spans = span / **step;
            (spans - spans.round()).abs() < 1e-3
        };
        clear.iter().find(whole).or(clear.first()).copied().unwrap_or(usual)
    }

    /// The values of the big marks, with no regard for the size of their numbers.
    #[cfg(test)]
    fn majors(&self) -> Vec<f32> {
        self.marks_every(self.major_step())
    }

    /// The values of the scale that fall on this step.
    fn marks_every(&self, step: f32) -> Vec<f32> {
        let first = (self.min / step).ceil() * step;
        let mut marks = Vec::new();
        let mut v = first;
        while v <= self.max + step * 1e-4 && marks.len() < 200 {
            marks.push(v);
            v += step;
        }
        marks
    }

    fn in_redline(&self) -> bool {
        self.redline.is_some_and(|line| self.value.is_finite() && self.value >= line)
    }

    fn value_or_min(&self) -> f32 {
        if self.value.is_finite() { self.value.clamp(self.min, self.max) } else { self.min }
    }
}

/// The room around the scale, for the mark of the goal.
const DIAL_MARGIN: f32 = 4.0;
/// The least room between two numbers of the scale.
const NUMBERS_APART: f32 = 1.0;

/// What the paint of a dial needs.
#[derive(Clone)]
struct Dial {
    style: SpeedometerStyle,
    start: f32,
    sweep: f32,
    min: f32,
    max: f32,
    /// The needle's value now, as it springs.
    shown: f32,
    peak: Option<f32>,
    target: Option<f32>,
    majors: Vec<f32>,
    minor: u32,
    zones: Vec<(f32, f32, Color)>,
    redline: Option<f32>,
    in_red: bool,
    track: Color,
    marks: Color,
    ink: Color,
    needle: Color,
    danger: Color,
    warning: Color,
    canvas: Color,
    tremble: bool,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Dial {
    fn angle(&self, value: f32) -> f32 {
        needle_angle(value, self.min, self.max, self.start, self.sweep)
    }

    fn color_at(&self, value: f32) -> Color {
        if self.redline.is_some_and(|line| value >= line) {
            return self.danger;
        }
        self.zones.iter().find(|(a, b, _)| value >= *a && value <= *b).map_or(self.needle, |z| z.2)
    }

    fn paint(&self, frame: Rect, time: f64, scene: &mut Scene) {
        let radius = frame.width().min(frame.height() * 1.25) / 2.0 - DIAL_MARGIN;
        let center = Point::new(frame.x() + frame.width() / 2.0, frame.y() + radius + DIAL_MARGIN);
        let fill = |scene: &mut Scene, path: Vec<PathElement>, color: Color| {
            scene.push_path(PathFill::solid(path, color))
        };
        let end = self.start + self.sweep;
        let thick = match self.style {
            SpeedometerStyle::Classic => radius * 0.05,
            SpeedometerStyle::Racing => radius * 0.16,
            SpeedometerStyle::Arc => radius * 0.14,
            SpeedometerStyle::Digital => radius * 0.05,
        };
        let outer = radius;
        let inner = radius - thick;
        // The track, then the zones and the red line over it.
        fill(scene, arc_band(center, inner, outer, self.start, end), self.track);
        if self.style == SpeedometerStyle::Classic {
            for (a, b, color) in &self.zones {
                fill(scene, arc_band(center, inner, outer, self.angle(*a), self.angle(*b)), *color);
            }
            if let Some(line) = self.redline {
                let glow = if self.in_red { 1.0 } else { 0.75 };
                fill(
                    scene,
                    arc_band(center, inner, outer, self.angle(line), end),
                    self.danger.with_alpha(glow),
                );
            }
        }
        match self.style {
            SpeedometerStyle::Racing => {
                // Blocks that light up to the value, each in its zone's color.
                let blocks = 30;
                let lit = (fraction(self.shown, self.min, self.max) * blocks as f32).round() as usize;
                for k in 0..blocks {
                    let a = self.start + self.sweep * k as f32 / blocks as f32;
                    let b = self.start + self.sweep * (k as f32 + 0.78) / blocks as f32;
                    let value = self.min + (self.max - self.min) * (k as f32 + 0.5) / blocks as f32;
                    let color = if k < lit {
                        self.color_at(value)
                    } else {
                        self.track.lerp(self.color_at(value), 0.15)
                    };
                    fill(scene, arc_band(center, inner, outer, a, b), color);
                }
            }
            SpeedometerStyle::Arc | SpeedometerStyle::Digital => {
                let to = self.angle(self.shown);
                if to > self.start {
                    fill(scene, arc_band(center, inner, outer, self.start, to), self.color_at(self.shown));
                }
            }
            SpeedometerStyle::Classic => {}
        }
        // The marks: big ones at each step, small ones between.
        if matches!(self.style, SpeedometerStyle::Classic | SpeedometerStyle::Racing) {
            let step = self.majors.get(1).zip(self.majors.first()).map_or(0.0, |(b, a)| b - a);
            for (index, value) in self.majors.iter().enumerate() {
                let a = self.angle(*value);
                let (from, to) = (inner - radius * 0.02, inner - radius * 0.12);
                fill(scene, arc_band(center, to, from, a - 0.7, a + 0.7), self.marks);
                if index + 1 < self.majors.len() && step > 0.0 {
                    for k in 1..=self.minor {
                        let v = value + step * k as f32 / (self.minor + 1) as f32;
                        let a = self.angle(v);
                        fill(
                            scene,
                            arc_band(
                                center,
                                inner - radius * 0.07,
                                inner - radius * 0.02,
                                a - 0.35,
                                a + 0.35,
                            ),
                            self.marks.with_alpha(0.6),
                        );
                    }
                }
            }
        }
        // The goal, a small wedge outside the scale.
        if let Some(target) = self.target {
            let a = self.angle(target);
            fill(
                scene,
                vec![
                    PathElement::MoveTo(polar(center, outer + 1.0, a)),
                    PathElement::LineTo(polar(center, outer + radius * 0.09, a - 3.0)),
                    PathElement::LineTo(polar(center, outer + radius * 0.09, a + 3.0)),
                    PathElement::Close,
                ],
                self.warning,
            );
        }
        if self.style == SpeedometerStyle::Classic {
            if let Some(peak) = self.peak {
                self.needle(scene, center, radius * 0.78, self.angle(peak), radius * 0.012, self.marks);
            }
            // In the red line the needle trembles a little.
            let shake = if self.tremble { ((time * 47.0).sin() * 0.8) as f32 } else { 0.0 };
            let angle = self.angle(self.shown) + shake;
            self.needle(scene, center, radius * 0.82, angle, radius * 0.035, self.needle);
            let hub = radius * 0.07;
            let mut cap =
                Quad::new(Rect::new(center.x - hub, center.y - hub, hub * 2.0, hub * 2.0), self.ink)
                    .radius(hub);
            if self.in_red {
                cap = cap.shadow(Shadow {
                    offset: Point::ZERO,
                    blur: radius * 0.2,
                    color: self.danger.with_alpha(0.7),
                });
            }
            scene.push_quad(cap);
            let dot = hub * 0.45;
            scene.push_quad(
                Quad::new(Rect::new(center.x - dot, center.y - dot, dot * 2.0, dot * 2.0), self.canvas)
                    .radius(dot),
            );
        }
    }

    /// A tapered needle from the hub to `length`, `width` wide at its base.
    fn needle(&self, scene: &mut Scene, center: Point, length: f32, angle: f32, width: f32, color: Color) {
        let tip = polar(center, length, angle);
        let tail = polar(center, -length * 0.16, angle);
        let side = |d: f32| polar(center, width, angle + d);
        scene.push_path(PathFill::solid(
            vec![
                PathElement::MoveTo(tip),
                PathElement::LineTo(side(90.0)),
                PathElement::LineTo(tail),
                PathElement::LineTo(side(-90.0)),
                PathElement::Close,
            ],
            color,
        ));
    }
}

impl View for Speedometer {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let reduced = cx.reduced_motion();
        let value = self.value_or_min();
        // The needle springs to the value; at first it may sweep to the end and back.
        let target = cx.animated(value, theme.motion.snappy);
        let shown = if self.sweep_on_appear && !reduced {
            let swept = cx.appear(1, theme.motion.draw_in);
            if swept < 1.0 {
                self.min + (self.max - self.min) * (swept * std::f32::consts::PI).sin()
            } else {
                target
            }
        } else {
            target
        };
        let in_red = self.in_redline();
        let size = self.size;
        let radius = size / 2.0 - DIAL_MARGIN;
        let center = Point::new(size / 2.0, size / 2.0);
        // Where the numbers of the scale go, when there is room for them at all.
        let thick = if self.style == SpeedometerStyle::Racing { radius * 0.16 } else { radius * 0.05 };
        let numbers = radius - thick - radius * 0.25;
        let numbered =
            matches!(self.style, SpeedometerStyle::Classic | SpeedometerStyle::Racing) && size >= 120.0;
        let step = if numbered {
            let attrs = util::attrs(&theme, TextStyle::Caption, None);
            self.step_with_numbers(|marks| {
                let placed: Vec<(Point, f32)> = marks
                    .iter()
                    .map(|value| {
                        let angle = needle_angle(*value, self.min, self.max, self.start(), self.sweep);
                        let width = cx.measure_text(&self.written(*value), &attrs).width;
                        (polar(center, numbers, angle), width)
                    })
                    .collect();
                placed.windows(2).all(|pair| {
                    let ((a, a_width), (b, b_width)) = (pair[0], pair[1]);
                    (a.x - b.x).abs() >= (a_width + b_width) / 2.0 + NUMBERS_APART
                        || (a.y - b.y).abs() >= attrs.size
                })
            })
        } else {
            self.major_step()
        };
        let dial = Dial {
            style: self.style,
            start: self.start(),
            sweep: self.sweep,
            min: self.min,
            max: self.max,
            shown,
            peak: self.peak,
            target: self.target,
            majors: self.marks_every(step),
            minor: self.minor,
            zones: self.zones.iter().map(|(a, b, r)| (*a, *b, theme.color(*r))).collect(),
            redline: self.redline,
            in_red,
            track: theme.color(Semantic::Control),
            marks: theme.color(Semantic::InkMuted),
            ink: theme.color(Semantic::Ink),
            needle: theme.color(self.color),
            danger: theme.color(Semantic::Danger),
            warning: theme.color(Semantic::Warning),
            canvas: theme.color(Semantic::Canvas),
            tremble: in_red && !reduced && self.style == SpeedometerStyle::Classic,
        };

        // The numbers of the scale and the value, as text over the dial.
        let mut children = Vec::new();
        if numbered {
            for value in dial.majors.iter().copied() {
                let at = polar(center, numbers, dial.angle(value));
                let text = cx.child(
                    &Text::new(self.written(value)).style(TextStyle::Caption).foreground(Semantic::InkMuted),
                );
                cx.semantics(text, Semantics::hidden());
                children.push(cx.container(
                    LayoutStyle {
                        absolute: Some((at.x - 20.0, at.y - 8.0)),
                        width: Some(40.0),
                        height: Some(16.0),
                        align: Align::Center,
                        ..LayoutStyle::stack(ravenrs_layout::Axis::Vertical)
                    },
                    &[text],
                    Paint::None,
                ));
            }
        }
        let big = match self.style {
            SpeedometerStyle::Classic => TextStyle::Headline,
            _ => TextStyle::Title,
        };
        let number = Text::new(self.written(value))
            .style(big)
            .font_weight(Weight::SEMIBOLD)
            .foreground(if in_red { Semantic::Danger } else { Semantic::Ink });
        let number = cx.child(&number);
        cx.semantics(number, Semantics::hidden());
        let mut readout = vec![number];
        if !self.unit.is_empty() {
            let unit = cx.child(
                &Text::new(self.unit.clone()).style(TextStyle::Caption).foreground(Semantic::InkMuted),
            );
            cx.semantics(unit, Semantics::hidden());
            readout.push(unit);
        }
        let below = match self.style {
            SpeedometerStyle::Classic => radius * 0.32,
            _ => -radius * 0.2,
        };
        // As tall as the dial, and more when the number and its unit go past its foot: they are
        // placed over it, so they would cover what comes next.
        let mut height = size * 0.82;
        if self.style == SpeedometerStyle::Classic {
            let mut lines = theme.typography.get(big).line_height;
            if !self.unit.is_empty() {
                lines += theme.typography.get(TextStyle::Caption).line_height;
            }
            height = height.max((center.y + below + lines).ceil());
        }
        let readout = cx.container(
            LayoutStyle {
                absolute: Some((0.0, center.y + below)),
                width: Some(size),
                align: Align::Center,
                ..LayoutStyle::stack(ravenrs_layout::Axis::Vertical)
            },
            &readout,
            Paint::None,
        );
        children.push(readout);

        let style = LayoutStyle { width: Some(size), height: Some(height), ..LayoutStyle::leaf() };
        let moving = dial.tremble;
        let node = if moving {
            cx.container(
                style,
                &children,
                Paint::Live(Rc::new(move |frame: Rect, time: f64, scene: &mut Scene| {
                    dial.paint(frame, time, scene)
                })),
            )
        } else {
            cx.container(
                style,
                &children,
                Paint::Custom(Rc::new(move |frame: Rect, scene: &mut Scene| dial.paint(frame, 0.0, scene))),
            )
        };

        let spoken = if self.unit.is_empty() {
            self.written(value)
        } else {
            format!("{} {}", self.written(value), self.unit)
        };
        let mut semantics = Semantics::new(Role::ProgressIndicator)
            .numeric(f64::from(value), f64::from(self.min), f64::from(self.max), None)
            .value(spoken);
        if let Some(label) = &self.label {
            semantics = semantics.name(label.clone());
            cx.test_id(node, &format!("speedometer:{label}"));
        }
        if in_red {
            semantics = semantics.description(cx.labels().speedometer_redline.clone());
        }
        cx.semantics(node, semantics);
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_needle_turns_with_the_value() {
        assert!(
            (needle_angle(120.0, 0.0, 240.0, 150.0, 240.0) - 270.0).abs() < 1e-4,
            "half way is 120 degrees on"
        );
        assert_eq!(needle_angle(-5.0, 0.0, 240.0, 150.0, 240.0), 150.0);
        assert_eq!(needle_angle(999.0, 0.0, 240.0, 150.0, 240.0), 390.0);
        assert_eq!(needle_angle(f32::NAN, 0.0, 240.0, 150.0, 240.0), 150.0);
        assert_eq!(needle_angle(5.0, 10.0, 10.0, 150.0, 240.0), 150.0, "a scale with no length");
    }

    #[test]
    fn big_marks_fall_on_round_steps() {
        assert_eq!(
            Speedometer::new(0.0).range(0.0, 240.0).majors(),
            (0..=12).map(|k| k as f32 * 20.0).collect::<Vec<_>>()
        );
        assert_eq!(Speedometer::new(0.0).range(0.0, 15_000.0).ticks(1_000.0, 2).majors().len(), 16);
        let flipped = Speedometer::new(0.0).range(100.0, 0.0);
        assert_eq!((flipped.min, flipped.max), (0.0, 100.0));
        assert!(Speedometer::new(0.0).range(5.0, 5.0).majors().len() <= 200);
    }
}
