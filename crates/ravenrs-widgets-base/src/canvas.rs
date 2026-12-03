use std::fmt;
use std::rc::Rc;

use ravenrs_core::{Rect, Scene};
use ravenrs_layout::LayoutStyle;
use ravenrs_style::Theme;

use crate::View;
use crate::context::{BuildCx, DrawFn, NodeId, Paint};

/// A box of a given size that draws whatever its closure appends to the scene.
/// The closure receives the box's absolute frame in logical pixels.
///
/// ```
/// use ravenrs_core::{Color, Quad};
/// use ravenrs_widgets::Canvas;
///
/// let bars = Canvas::new(|frame, scene| {
///     for (i, v) in [0.4_f32, 0.9, 0.6].iter().enumerate() {
///         let h = frame.height() * v;
///         let x = frame.x() + i as f32 * 24.0;
///         let bar = ravenrs_core::Rect::new(x, frame.max_y() - h, 16.0, h);
///         scene.push_quad(Quad::new(bar, Color::hex(0x4c66ee)).radius(4.0));
///     }
/// })
/// .size(72.0, 48.0);
/// ```
///
/// [`Canvas::live`] draws what keeps changing, in the colors of the theme.
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Canvas {
    drawing: Drawing,
    style: LayoutStyle,
}

/// Draws a live canvas: its frame, the clock in seconds and the theme.
type ThemedLiveFn = Rc<dyn Fn(Rect, f64, &Theme, &mut Scene)>;

enum Drawing {
    Still(DrawFn),
    Live(ThemedLiveFn),
}

impl fmt::Debug for Canvas {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Canvas").field("style", &self.style).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Canvas {
    /// A canvas drawn by `draw`, called on every paint with the absolute frame.
    pub fn new(draw: impl Fn(Rect, &mut Scene) + 'static) -> Self {
        Self { drawing: Drawing::Still(Rc::new(draw)), style: LayoutStyle::leaf() }
    }

    /// A canvas that keeps changing without building the screen again: `draw` is given the
    /// absolute frame, the clock in seconds and the theme, whose tokens it paints with, so it
    /// changes color with the theme. It runs at most 60 times a second, and once, at time zero,
    /// with reduced motion.
    ///
    /// ```
    /// use ravenrs_core::{Quad, Rect};
    /// use ravenrs_style::Semantic;
    /// use ravenrs_widgets::Canvas;
    ///
    /// let running = Canvas::live(|frame, time, theme, scene| {
    ///     scene.push_quad(Quad::new(frame, theme.color(Semantic::Track)).radius(2.0));
    ///     let at = frame.x() + (time / 2.0).fract() as f32 * (frame.width() - 24.0);
    ///     let light = Rect::new(at, frame.y(), 24.0, frame.height());
    ///     scene.push_quad(Quad::new(light, theme.color(Semantic::Highlight)).radius(2.0));
    /// })
    /// .size(160.0, 4.0);
    /// ```
    pub fn live(draw: impl Fn(Rect, f64, &Theme, &mut Scene) + 'static) -> Self {
        Self { drawing: Drawing::Live(Rc::new(draw)), style: LayoutStyle::leaf() }
    }

    /// Fixed size in logical pixels.
    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.style.width = Some(width);
        self.style.height = Some(height);
        self
    }

    /// Fills the free space along the parent stack's axis.
    pub fn grow(mut self, grow: f32) -> Self {
        self.style.grow = grow;
        self
    }
}

impl View for Canvas {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let paint = match &self.drawing {
            Drawing::Still(draw) => Paint::Custom(draw.clone()),
            Drawing::Live(draw) => {
                let draw = draw.clone();
                Paint::live_themed(cx.theme(), move |frame, time, theme, scene| {
                    draw(frame, time, theme, scene);
                })
            }
        };
        cx.container(self.style, &[], paint)
    }
}
