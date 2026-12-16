//! The parametric tone curve: four regions of tone raised or lowered by a value each, split by
//! three dividers dragged in a strip under the graph, as in the Tone Curve of photo editors.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use ravenrs_core::{CursorIcon, Key, PathElement, PathFill, Point, Quad, Rect, Role};
use ravenrs_layout::{Align, Axis, LayoutStyle};
use ravenrs_reactive::Binding;
use ravenrs_style::Semantic;

use super::{CurvePlot, HistogramChannel, HistogramPicture, HistogramScale, overlap_dim};
use crate::View;
use crate::context::{BuildCx, DragPhase, NodeId, Paint, Semantics};
use crate::util::stroke_outline;

/// How far apart two dividers stay, in percent: a region never shrinks to nothing.
const SPLIT_GAP: f32 = 5.0;
/// Where the dividers may go, in percent.
const SPLIT_LEAST: f32 = 10.0;
const SPLIT_MOST: f32 = 90.0;
/// The height of the strip of dividers, in logical pixels.
const STRIP: f32 = 18.0;

/// One of the four regions of a [`ToneRegions`], from the darkest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum ToneRegion {
    /// Below the first divider.
    Shadows,
    /// Between the first and the second.
    Darks,
    /// Between the second and the third.
    #[default]
    Lights,
    /// Above the third.
    Highlights,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ToneRegion {
    /// The four, from the darkest.
    pub const ALL: [Self; 4] = [Self::Shadows, Self::Darks, Self::Lights, Self::Highlights];

    fn index(self) -> usize {
        match self {
            Self::Shadows => 0,
            Self::Darks => 1,
            Self::Lights => 2,
            Self::Highlights => 3,
        }
    }
}

/// What a [`ParametricCurve`] edits: how much each region of tone is raised (up to 100) or
/// lowered (down to -100), and where the three dividers between them are, in percent of the
/// tone. Neutral by default, with the dividers at 25, 50 and 75.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ToneRegions {
    /// The darkest region.
    pub shadows: f32,
    /// The dark middle.
    pub darks: f32,
    /// The light middle.
    pub lights: f32,
    /// The lightest region.
    pub highlights: f32,
    /// The dividers, in percent, darkest first.
    pub splits: [f32; 3],
}

impl Default for ToneRegions {
    fn default() -> Self {
        Self { shadows: 0.0, darks: 0.0, lights: 0.0, highlights: 0.0, splits: [25.0, 50.0, 75.0] }
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ToneRegions {
    /// How much `region` is raised or lowered.
    pub fn get(&self, region: ToneRegion) -> f32 {
        match region {
            ToneRegion::Shadows => self.shadows,
            ToneRegion::Darks => self.darks,
            ToneRegion::Lights => self.lights,
            ToneRegion::Highlights => self.highlights,
        }
    }

    /// The same, with `region` at `value`, held between -100 and 100.
    #[must_use]
    pub fn with(mut self, region: ToneRegion, value: f32) -> Self {
        let value = value.clamp(-100.0, 100.0);
        match region {
            ToneRegion::Shadows => self.shadows = value,
            ToneRegion::Darks => self.darks = value,
            ToneRegion::Lights => self.lights = value,
            ToneRegion::Highlights => self.highlights = value,
        }
        self
    }

    /// Where divider `index` (0 to 2) may go, given the other two: between 10 and 90, and at
    /// least 5 from each neighbor.
    pub fn split_limits(&self, index: usize) -> (f32, f32) {
        let least = if index == 0 { SPLIT_LEAST } else { self.splits[index - 1] + SPLIT_GAP };
        let most = if index >= 2 { SPLIT_MOST } else { self.splits[index + 1] - SPLIT_GAP };
        (least, most.max(least))
    }

    /// The same, with divider `index` at `value`, inside its [limits](Self::split_limits).
    #[must_use]
    pub fn with_split(mut self, index: usize, value: f32) -> Self {
        if index < 3 {
            let (least, most) = self.split_limits(index);
            self.splits[index] = value.clamp(least, most);
        }
        self
    }

    /// The five edges of the regions, in 0 to 1, each no lower than the one before.
    fn edges(&self) -> [f32; 5] {
        let a = (self.splits[0] * 0.01).clamp(0.0, 1.0);
        let b = (self.splits[1] * 0.01).clamp(a, 1.0);
        let c = (self.splits[2] * 0.01).clamp(b, 1.0);
        [0.0, a, b, c, 1.0]
    }

    /// The region a tone from 0 to 1 falls in.
    pub fn region_at(&self, tone: f32) -> ToneRegion {
        let e = self.edges();
        if tone < e[1] {
            ToneRegion::Shadows
        } else if tone < e[2] {
            ToneRegion::Darks
        } else if tone < e[3] {
            ToneRegion::Lights
        } else {
            ToneRegion::Highlights
        }
    }

    /// The tone a tone from 0 to 1 becomes. Each region weighs fully in the middle of its band
    /// and nothing a band's width away, and the four apply one after the other on the same
    /// input, as the engines that draw it do.
    pub fn value_at(&self, tone: f32) -> f32 {
        let e = self.edges();
        let mut value = tone;
        for region in ToneRegion::ALL {
            let amount = self.get(region);
            if amount == 0.0 {
                continue;
            }
            let i = region.index();
            let (start, width) = (e[i], e[i + 1] - e[i]);
            let off = (tone - (start + width * 0.5)).abs();
            if off < width {
                value += value * (amount * 0.01 * (1.0 - off / width));
            }
        }
        value.clamp(0.0, 1.0)
    }
}

/// The parametric tone curve: four regions of tone, each raised or lowered by a value, and the
/// three dividers between them in a strip under the graph. Bound to a [`ToneRegions`].
///
/// A vertical drag in the graph raises or lowers the region where it starts, as in the Tone
/// Curve of photo editors, and its reach is shaded while the pointer is over it. A drag in the
/// strip moves the nearest divider, which keeps between 10 and 90 and 5 away from the others.
///
/// Keyboard: on the graph, the arrows up and down change the region chosen (Shift goes ten at a
/// time), Page Up and Page Down choose another and Delete puts it back to zero; on the strip,
/// left and right move the divider chosen and Page Up and Page Down choose another. The point
/// curve stays in [`CurveEditor`](crate::CurveEditor).
///
/// ```
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{ParametricCurve, ToneRegion, ToneRegions};
///
/// let tone = State::new(ToneRegions::default().with(ToneRegion::Lights, 20.0));
/// let curve = ParametricCurve::new(tone.binding()).size(256.0, 256.0);
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ParametricCurve {
    value: Binding<ToneRegions>,
    width: Option<f32>,
    height: f32,
    backdrop: Vec<HistogramChannel>,
    backdrop_scale: HistogramScale,
    label: Option<String>,
    disabled: bool,
}

impl fmt::Debug for ParametricCurve {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ParametricCurve").field("value", &self.value.get()).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ParametricCurve {
    /// A curve bound to `value`.
    pub fn new(value: Binding<ToneRegions>) -> Self {
        Self {
            value,
            width: None,
            height: 200.0,
            backdrop: Vec::new(),
            backdrop_scale: HistogramScale::Linear,
            label: None,
            disabled: false,
        }
    }

    /// Fixed size of the graph in logical pixels; the strip of dividers goes under it.
    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.width = Some(width);
        self.height = height;
        self
    }

    /// A histogram behind the curve, as in [`CurveEditor::histogram`](crate::CurveEditor::histogram).
    pub fn histogram(
        mut self,
        channels: impl IntoIterator<Item = HistogramChannel>,
        scale: HistogramScale,
    ) -> Self {
        self.backdrop = channels.into_iter().collect();
        self.backdrop_scale = scale;
        self
    }

    /// The name screen readers announce, instead of the one in [`Labels`](crate::Labels).
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Shows the curve dimmed and takes no input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// The trace of `tone` across `plot`, one sample every two pixels.
fn trace(plot: CurvePlot, tone: &ToneRegions) -> Vec<Point> {
    let samples = ((plot.0.width() / 2.0).ceil() as usize).max(2);
    (0..=samples)
        .map(|i| {
            let x = i as f32 / samples as f32;
            plot.screen(Point::new(x, tone.value_at(x)))
        })
        .collect()
}

/// The words for a region.
fn region_name(labels: &crate::Labels, region: ToneRegion) -> String {
    match region {
        ToneRegion::Shadows => labels.tone_shadows.clone(),
        ToneRegion::Darks => labels.tone_darks.clone(),
        ToneRegion::Lights => labels.tone_lights.clone(),
        ToneRegion::Highlights => labels.tone_highlights.clone(),
    }
}

/// A value as people read it: `+12`, `-5`, `0`.
fn signed(value: f32) -> String {
    let v = value.round();
    if v > 0.0 {
        format!("+{v:.0}")
    } else if v == 0.0 {
        "0".to_owned()
    } else {
        format!("{v:.0}")
    }
}

impl View for ParametricCurve {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let tone = self.value.get();
        let chosen = cx.use_state(ToneRegion::default);
        let hovered = cx.use_state(|| None::<ToneRegion>);
        let (background, grid, muted) =
            (theme.color(Semantic::Canvas), theme.color(Semantic::Border), theme.color(Semantic::InkMuted));
        let ink = theme.color(Semantic::Ink);
        let opacity = if self.disabled { 0.5 } else { 1.0 };
        let backdrop = (!self.backdrop.is_empty()).then(|| HistogramPicture {
            channels: self.backdrop.iter().cloned().collect(),
            scale: self.backdrop_scale,
            dim: overlap_dim(background),
            opacity: 0.35,
        });
        let shaded = hovered.get().unwrap_or(chosen.get());
        let radius = theme.radii.sm;
        let graph = cx.container(
            LayoutStyle {
                width: self.width,
                height: Some(self.height),
                align_self: Some(if self.width.is_some() { Align::Start } else { Align::Stretch }),
                ..LayoutStyle::leaf()
            },
            &[],
            Paint::Custom(Rc::new(move |frame: Rect, scene| {
                scene.push_quad(Quad::new(frame, background).radius(radius).border(1.0, grid));
                let plot = CurvePlot::of(frame);
                let area = plot.0;
                if area.is_empty() {
                    return;
                }
                if let Some(backdrop) = &backdrop {
                    backdrop.paint(scene, area);
                }
                for part in 0..=4 {
                    let share = part as f32 / 4.0;
                    let line = grid.with_alpha(grid.a * 0.6);
                    let y = (area.y() + area.height() * share).round();
                    scene.push_quad(Quad::new(Rect::new(area.x(), y, area.width(), 1.0), line));
                }
                // The dividers, as faint lines up the graph.
                for s in tone.splits {
                    let x = (area.x() + area.width() * s * 0.01).round();
                    scene.push_quad(Quad::new(Rect::new(x, area.y(), 1.0, area.height()), grid));
                }
                let baseline = [plot.screen(Point::ZERO), plot.screen(Point::new(1.0, 1.0))];
                scene.push_path(PathFill::solid(stroke_outline(&baseline, 1.0), muted.with_alpha(0.6)));
                // How far the region shaded reaches: its curve at -100 and at +100.
                let low = trace(plot, &tone.with(shaded, -100.0));
                let high = trace(plot, &tone.with(shaded, 100.0));
                let mut reach: Vec<PathElement> = Vec::with_capacity(low.len() + high.len() + 2);
                reach.push(PathElement::MoveTo(low[0]));
                reach.extend(low[1..].iter().map(|p| PathElement::LineTo(*p)));
                reach.extend(high.iter().rev().map(|p| PathElement::LineTo(*p)));
                reach.push(PathElement::Close);
                scene.push_path(PathFill::solid(reach, muted.with_alpha(0.18 * opacity)));
                scene.push_path(PathFill::solid(
                    stroke_outline(&trace(plot, &tone), 1.75),
                    ink.with_alpha(opacity),
                ));
            })),
        );
        let strip =
            cx.child(&SplitStrip { value: self.value.clone(), width: self.width, disabled: self.disabled });
        let name = self.label.clone().unwrap_or_else(|| labels.parametric_curve.clone());
        let region = chosen.get();
        let value = format!("{}: {}", region_name(&labels, region), signed(tone.get(region)));
        cx.semantics(graph, Semantics::new(Role::Slider).name(name).value(value).disabled(self.disabled));
        let root = cx.container(
            LayoutStyle {
                spacing: 2.0,
                align: Align::Stretch,
                align_self: Some(if self.width.is_some() { Align::Start } else { Align::Stretch }),
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &[graph, strip],
            Paint::None,
        );
        if self.disabled {
            return root;
        }
        cx.focusable(graph, theme.radii.sm);
        cx.cursor(graph, CursorIcon::RowResize);

        // The graph: a vertical drag raises or lowers the region where it starts.
        let grab = cx.use_state(|| Rc::new(Cell::new(None::<(ToneRegion, f32, f32)>))).get();
        let (value, pick, held) = (self.value.clone(), chosen.clone(), grab.clone());
        cx.on_drag(
            graph,
            Rc::new(move |d| {
                let plot = CurvePlot::of(d.frame);
                match d.phase {
                    DragPhase::Start => {
                        let tone = value.get();
                        let region = tone.region_at(plot.value(d.position).x);
                        pick.set_if_changed(region);
                        held.set(Some((region, d.position.y, tone.get(region))));
                    }
                    DragPhase::Move => {
                        let Some((region, from, was)) = held.get() else { return };
                        let per_pixel = 200.0 / plot.0.height().max(1.0);
                        let next = value.get().with(region, was + (from - d.position.y) * per_pixel);
                        if next != value.get() {
                            value.set(next);
                        }
                    }
                    DragPhase::End => held.set(None),
                    // The base may add more; they act as nothing here.
                    _ => {}
                }
            }),
        );
        let (value, hover) = (self.value.clone(), hovered.clone());
        cx.on_pointer_move(
            graph,
            Rc::new(move |at, frame| {
                let x = CurvePlot::of(frame).value(at).x;
                hover.set_if_changed(Some(value.get().region_at(x)));
            }),
        );
        if !cx.is_hover_within() && hovered.get().is_some() {
            hovered.set(None);
        }
        let (value, pick) = (self.value.clone(), chosen);
        cx.on_key(
            graph,
            Rc::new(move |key, modifiers| {
                let region = pick.get();
                let step = if modifiers.shift { 10.0 } else { 1.0 };
                let tone = value.get();
                let next = match key {
                    Key::ArrowUp | Key::ArrowRight => tone.with(region, tone.get(region) + step),
                    Key::ArrowDown | Key::ArrowLeft => tone.with(region, tone.get(region) - step),
                    Key::Delete | Key::Backspace => tone.with(region, 0.0),
                    Key::PageUp | Key::PageDown => {
                        let i = region.index();
                        let next = if *key == Key::PageUp { (i + 1).min(3) } else { i.saturating_sub(1) };
                        pick.set(ToneRegion::ALL[next]);
                        return true;
                    }
                    _ => return false,
                };
                value.set(next);
                true
            }),
        );

        root
    }
}

/// The strip of the three dividers under a [`ParametricCurve`]: a view of its own, so that it
/// takes the keyboard apart from the graph.
struct SplitStrip {
    value: Binding<ToneRegions>,
    width: Option<f32>,
    disabled: bool,
}

impl View for SplitStrip {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let tone = self.value.get();
        let split = cx.use_state(|| 1_usize);
        let (grid, ink, accent) =
            (theme.color(Semantic::Border), theme.color(Semantic::Ink), theme.color(Semantic::Accent));
        let opacity = if self.disabled { 0.5 } else { 1.0 };
        let picked_split = split.get();
        let strip = cx.container(
            LayoutStyle {
                width: self.width,
                height: Some(STRIP),
                align_self: Some(if self.width.is_some() { Align::Start } else { Align::Stretch }),
                ..LayoutStyle::leaf()
            },
            &[],
            Paint::Custom(Rc::new(move |frame: Rect, scene| {
                let plot = CurvePlot::of(Rect::new(frame.x(), frame.y(), frame.width(), frame.width()));
                let (left, width) = (plot.0.x(), plot.0.width());
                let track = Rect::new(left, frame.y() + 3.0, width, 2.0);
                scene.push_quad(Quad::new(track, grid));
                for (i, s) in tone.splits.iter().enumerate() {
                    let x = left + width * s * 0.01;
                    let color = if i == picked_split { accent } else { ink };
                    let pin = [
                        PathElement::MoveTo(Point::new(x, frame.y() + 3.0)),
                        PathElement::LineTo(Point::new(x + 6.0, frame.max_y() - 2.0)),
                        PathElement::LineTo(Point::new(x - 6.0, frame.max_y() - 2.0)),
                        PathElement::Close,
                    ];
                    scene.push_path(PathFill::solid(pin, color.with_alpha(opacity)));
                }
            })),
        );
        let splits_value =
            format!("{} {}: {:.0}", labels.tone_splits, picked_split + 1, tone.splits[picked_split.min(2)]);
        cx.semantics(
            strip,
            Semantics::new(Role::Slider)
                .name(labels.tone_splits.clone())
                .value(splits_value)
                .disabled(self.disabled),
        );
        if self.disabled {
            return strip;
        }
        cx.focusable(strip, 0.0);
        cx.cursor(strip, CursorIcon::ColResize);
        // The strip: a drag moves the nearest divider.
        let (value, pick_split) = (self.value.clone(), split.clone());
        cx.on_drag(
            strip,
            Rc::new(move |d| {
                let plot =
                    CurvePlot::of(Rect::new(d.frame.x(), d.frame.y(), d.frame.width(), d.frame.width()));
                let percent = (d.position.x - plot.0.x()) / plot.0.width().max(1.0) * 100.0;
                let tone = value.get();
                if d.phase == DragPhase::Start {
                    let nearest = (0..3)
                        .min_by(|a, b| {
                            (tone.splits[*a] - percent).abs().total_cmp(&(tone.splits[*b] - percent).abs())
                        })
                        .unwrap_or(1);
                    pick_split.set_if_changed(nearest);
                }
                if matches!(d.phase, DragPhase::Start | DragPhase::Move | DragPhase::End) {
                    let next = tone.with_split(pick_split.get(), percent);
                    if next != tone {
                        value.set(next);
                    }
                }
            }),
        );
        let (value, pick_split) = (self.value.clone(), split);
        cx.on_key(
            strip,
            Rc::new(move |key, modifiers| {
                let i = pick_split.get().min(2);
                let step = if modifiers.shift { 5.0 } else { 1.0 };
                let tone = value.get();
                let next = match key {
                    Key::ArrowRight | Key::ArrowUp => tone.with_split(i, tone.splits[i] + step),
                    Key::ArrowLeft | Key::ArrowDown => tone.with_split(i, tone.splits[i] - step),
                    Key::PageUp => {
                        pick_split.set((i + 1).min(2));
                        return true;
                    }
                    Key::PageDown => {
                        pick_split.set(i.saturating_sub(1));
                        return true;
                    }
                    _ => return false,
                };
                value.set(next);
                true
            }),
        );
        strip
    }
}
