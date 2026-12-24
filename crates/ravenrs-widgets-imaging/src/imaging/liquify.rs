//! The brush of Liquify: the brush over a picture, telling each stroke with the deforming tool,
//! its size and its pressure. What a stroke does to the pixels is the engine's.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use ravenrs_core::Point;
use ravenrs_reactive::Binding;

use super::brush::BrushOverlay;
use super::overlays::ContentSpace;
use crate::View;
use crate::context::{BuildCx, NodeId};

/// What a Liquify stroke does under the brush.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum LiquifyTool {
    /// Pushes the picture along the stroke (forward warp).
    #[default]
    Push,
    /// Swells it out from the middle of the brush.
    Bloat,
    /// Draws it in toward the middle of the brush.
    Pucker,
    /// Brings back what was there before.
    Reconstruct,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl LiquifyTool {
    /// The four, in the order of the tools of Liquify.
    pub const ALL: [Self; 4] = [Self::Push, Self::Bloat, Self::Pucker, Self::Reconstruct];
}

/// One stroke of Liquify: the tool, the size and the pressure it was made with, and its points
/// in the units of the picture.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct LiquifyStroke {
    /// What it does.
    pub tool: LiquifyTool,
    /// The radius of the brush, as the [`BrushOverlay`] has it.
    pub radius: f32,
    /// How strongly, from 0 to 1.
    pub pressure: f32,
    /// Where it went, from the press to the release, in the units of the picture.
    pub points: Vec<Point>,
}

/// What runs with each stroke when it ends.
type StrokeHandler = Rc<dyn Fn(LiquifyStroke)>;

/// What the brush and the stroke share.
struct LiquifyShared {
    tool: Binding<LiquifyTool>,
    radius: Binding<f32>,
    pressure: Cell<f32>,
    points: RefCell<Vec<Point>>,
    on_stroke: RefCell<Option<StrokeHandler>>,
}

/// The brush of Liquify over a picture: the [`BrushOverlay`] with its circle, its size keys and
/// its wheel, telling each stroke whole when it ends, with the [tool](LiquifyTool) chosen, the
/// radius and the [pressure](Self::pressure). The tool and the radius are bindings, so the
/// panel beside it can change them between strokes; a stroke keeps what it began with.
///
/// The preview, and the buttons that apply or cancel, are the dialog's: Cancel simply forgets
/// the strokes told.
///
/// ```
/// use ravenrs_core::Size;
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{ContentSpace, LiquifyBrush, LiquifyTool};
///
/// let tool = State::new(LiquifyTool::Push);
/// let radius = State::new(60.0_f32);
/// let brush = LiquifyBrush::new(tool.binding(), radius.binding())
///     .pressure(0.5)
///     .on_stroke(|stroke| println!("{:?} with {} points", stroke.tool, stroke.points.len()))
///     .space(ContentSpace::Fit(Size::new(6000.0, 4000.0)));
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct LiquifyBrush {
    brush: BrushOverlay,
    shared: Rc<LiquifyShared>,
}

impl fmt::Debug for LiquifyBrush {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiquifyBrush")
            .field("tool", &self.shared.tool.get())
            .field("pressure", &self.shared.pressure.get())
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl LiquifyBrush {
    /// A Liquify brush with the tool chosen in `tool` and the size in `radius`.
    pub fn new(tool: Binding<LiquifyTool>, radius: Binding<f32>) -> Self {
        let shared = Rc::new(LiquifyShared {
            tool,
            radius: radius.clone(),
            pressure: Cell::new(0.5),
            points: RefCell::new(Vec::new()),
            on_stroke: RefCell::new(None),
        });
        let (on_point, on_end) = (shared.clone(), shared.clone());
        let brush = BrushOverlay::new(radius)
            .on_stroke_point(move |at| {
                let mut points = on_point.points.borrow_mut();
                if points.last() != Some(&at) {
                    points.push(at);
                }
            })
            .on_stroke_end(move || {
                let points = std::mem::take(&mut *on_end.points.borrow_mut());
                if points.is_empty() {
                    return;
                }
                let stroke = LiquifyStroke {
                    tool: on_end.tool.get(),
                    radius: on_end.radius.get(),
                    pressure: on_end.pressure.get(),
                    points,
                };
                let handler = on_end.on_stroke.borrow().clone();
                if let Some(handler) = handler {
                    handler(stroke);
                }
            });
        Self { brush, shared }
    }

    /// How strongly the strokes act, from 0 to 1 (0.5 by default).
    pub fn pressure(self, pressure: f32) -> Self {
        self.shared.pressure.set(pressure.clamp(0.0, 1.0));
        self
    }

    /// Runs `handler` with each stroke when it ends: one step of history.
    pub fn on_stroke(self, handler: impl Fn(LiquifyStroke) + 'static) -> Self {
        *self.shared.on_stroke.borrow_mut() = Some(Rc::new(handler));
        self
    }

    /// The least and the most the radius may be, as for the [`BrushOverlay`].
    pub fn radius_range(mut self, min: f32, max: f32) -> Self {
        self.brush = self.brush.min_radius(min).max_radius(max);
        self
    }

    /// Takes no input while disabled; no stroke is told.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.brush = self.brush.disabled(disabled);
        self
    }

    /// The name screen readers announce, instead of the one in [`Labels`](crate::Labels).
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.brush = self.brush.label(label);
        self
    }

    /// The picture under the brush, which gives it its size: without one it takes the room its
    /// parent gives.
    pub fn stage(mut self, stage: impl View + 'static) -> Self {
        self.brush = self.brush.stage(stage);
        self
    }

    /// The units the strokes are told in.
    pub fn space(mut self, space: ContentSpace) -> Self {
        self.brush = self.brush.space(space);
        self
    }
}

impl View for LiquifyBrush {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        cx.child(&self.brush)
    }
}
