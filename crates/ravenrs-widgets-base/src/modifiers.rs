use ravenrs_core::{Border, Insets, Shadow};
use ravenrs_layout::{Align, Axis, LayoutStyle};

use crate::context::{BuildCx, NodeId, Paint, QuadPaint};
use crate::{Fill, Tooltip, View};

/// A view wrapped in a box with layout and background modifiers; see [`ViewExt`].
#[derive(Debug)]
pub struct Styled<V> {
    content: V,
    style: LayoutStyle,
    background: Option<Fill>,
    radius: f32,
    border: Option<(f32, Fill)>,
    shadow: Option<Shadow>,
}

/// SwiftUI-style modifiers available on every view.
///
/// ```
/// use ravenrs_style::Semantic;
/// use ravenrs_widgets::{Text, ViewExt};
///
/// let chip = Text::new("New").padding((4.0, 10.0)).background(Semantic::Control).corner_radius(999.0);
/// ```
pub trait ViewExt: View + Sized {
    /// Adds padding inside the box, in logical pixels.
    fn padding(self, padding: impl Into<Insets>) -> Styled<Self> {
        Styled::new(self).padding(padding)
    }
    /// Paints a background behind the content. The box around it fills its place as the view
    /// does: a column that grows still grows with a background, so a [`Spacer`](crate::Spacer)
    /// in it still pushes what follows to the bottom.
    fn background(self, fill: impl Into<Fill>) -> Styled<Self> {
        Styled::new(self).background(fill)
    }
    /// Fixes the width and/or height in logical pixels; `None` keeps the content size.
    fn frame(self, width: Option<f32>, height: Option<f32>) -> Styled<Self> {
        Styled::new(self).frame(width, height)
    }
    /// Fixes the width in logical pixels.
    fn width(self, width: f32) -> Styled<Self> {
        Styled::new(self).width(width)
    }
    /// Fixes the height in logical pixels.
    fn height(self, height: f32) -> Styled<Self> {
        Styled::new(self).height(height)
    }
    /// Takes a share of the free space in the parent stack.
    fn grow(self, grow: f32) -> Styled<Self> {
        Styled::new(self).grow(grow)
    }
    /// Stretches across the parent stack's cross axis.
    fn stretch(self) -> Styled<Self> {
        Styled::new(self).stretch()
    }
    /// Centers the content inside the box.
    fn centered(self) -> Styled<Self> {
        Styled::new(self).centered()
    }
    /// Shows `text` above the view while the pointer is over it; see [`Tooltip`].
    fn tooltip(self, text: impl Into<String>) -> Tooltip<Self> {
        Tooltip::new(self, text)
    }
    /// Draws the view and everything in it at this opacity, from `0.0` to `1.0`, easing to it
    /// when it changes. Layout and input stay as they are; see [`Faded`].
    fn opacity(self, opacity: f32) -> Faded<Self> {
        Faded { content: self, opacity: opacity.clamp(0.0, 1.0) }
    }
    /// Tags the view with an id that tests and automation find it by, such as
    /// `Button::new("Save").test_id("save")`. The id stays the same when the screen around the
    /// view is reordered or wrapped, is not read by screen readers, and becomes `data-testid`
    /// on the web; see [`BuildCx::test_id`] and [`TestId`].
    /// With `e2e-source`, also keeps this call site's file, line and column for source queries.
    #[cfg_attr(feature = "e2e-source", track_caller)]
    fn test_id(self, id: impl Into<String>) -> TestId<Self> {
        TestId {
            content: self,
            id: id.into(),
            #[cfg(feature = "e2e-source")]
            source: std::panic::Location::caller(),
        }
    }
}

/// A view tagged with an id for tests and automation; see [`ViewExt::test_id`].
#[derive(Debug)]
pub struct TestId<V> {
    content: V,
    id: String,
    #[cfg(feature = "e2e-source")]
    source: &'static std::panic::Location<'static>,
}

impl<V: View> View for TestId<V> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let node = self.content.build(cx);
        cx.test_id(node, &self.id);
        #[cfg(feature = "e2e-source")]
        cx.test_source(node, self.source);
        node
    }
}

/// A view drawn at an opacity, such as the last result a playground keeps while its code has
/// problems; see [`ViewExt::opacity`]. Each shape fades on its own, so overlapping shapes show
/// through each other while it is partly faded.
#[derive(Debug)]
pub struct Faded<V> {
    content: V,
    opacity: f32,
}

impl<V: View> View for Faded<V> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let node = self.content.build(cx);
        let effect = ravenrs_core::Effect { opacity: self.opacity, ..ravenrs_core::Effect::IDENTITY };
        let transition = cx.theme().motion.fast;
        cx.motion(node, crate::Motion::new().effect(effect, transition));
        node
    }
}

impl<V: View> ViewExt for V {}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl<V: View> Styled<V> {
    fn new(content: V) -> Self {
        Self {
            content,
            style: LayoutStyle { align: Align::Stretch, ..LayoutStyle::stack(Axis::Vertical) },
            background: None,
            radius: 0.0,
            border: None,
            shadow: None,
        }
    }

    /// Sets the padding inside the box, in logical pixels.
    pub fn padding(mut self, padding: impl Into<Insets>) -> Self {
        self.style.padding = padding.into();
        self
    }

    /// Paints a background behind the content.
    pub fn background(mut self, fill: impl Into<Fill>) -> Self {
        self.background = Some(fill.into());
        self
    }

    /// Rounds the box corners; radius in logical pixels.
    pub fn corner_radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    /// Draws a border of `width` logical pixels.
    pub fn border(mut self, width: f32, fill: impl Into<Fill>) -> Self {
        self.border = Some((width, fill.into()));
        self
    }

    /// Casts a drop shadow behind the box.
    pub fn shadow(mut self, shadow: Shadow) -> Self {
        self.shadow = Some(shadow);
        self
    }

    /// Fixes the width and/or height in logical pixels; `None` keeps the content size.
    pub fn frame(mut self, width: Option<f32>, height: Option<f32>) -> Self {
        self.style.width = width;
        self.style.height = height;
        self
    }

    /// Fixes the width in logical pixels.
    pub fn width(mut self, width: f32) -> Self {
        self.style.width = Some(width);
        self
    }

    /// Fixes the height in logical pixels.
    pub fn height(mut self, height: f32) -> Self {
        self.style.height = Some(height);
        self
    }

    /// Caps the width in logical pixels.
    pub fn max_width(mut self, width: f32) -> Self {
        self.style.max_width = Some(width);
        self
    }

    /// Takes a share of the free space in the parent stack.
    pub fn grow(mut self, grow: f32) -> Self {
        self.style.grow = grow;
        self.style.min_width.get_or_insert(0.0);
        self.style.min_height.get_or_insert(0.0);
        self
    }

    /// Stretches across the parent stack's cross axis.
    pub fn stretch(mut self) -> Self {
        self.style.align_self = Some(Align::Stretch);
        self
    }

    /// Centers the content inside the box.
    pub fn centered(mut self) -> Self {
        self.style.align = Align::Center;
        self.style.justify = ravenrs_layout::Justify::Center;
        self
    }
}

impl<V: View> View for Styled<V> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let child = cx.child(&self.content);
        let theme = *cx.theme();
        let paint = if self.background.is_some() || self.border.is_some() || self.shadow.is_some() {
            let fill = self.background.map_or(ravenrs_core::Color::TRANSPARENT, |f| f.resolve(&theme));
            Paint::Quad(QuadPaint {
                fill: fill.into(),
                corner_radius: self.radius,
                border: self.border.map(|(width, f)| Border { width, color: f.resolve(&theme) }),
                shadow: self.shadow,
            })
        } else {
            Paint::None
        };
        // A wrapper fills its place as the view inside does: a growing column with a
        // background still grows, and its `Spacer` still pushes.
        let mut style = self.style;
        let (grow, stretch) = cx.fill_of(child);
        // A box with a size of its own keeps it: a colored `Spacer` of 10 × 10 is a block.
        let sized = style.width.is_some() || style.height.is_some();
        if !sized && style.grow == 0.0 && grow > 0.0 {
            style.grow = grow;
            // And it gives way as that view does: a `ScrollView` inside gets the room there is, not
            // the height of all it holds, which would leave it nothing to scroll.
            let (narrower, shorter) = cx.yields(child);
            if narrower {
                style.min_width.get_or_insert(0.0);
            }
            if shorter {
                style.min_height.get_or_insert(0.0);
            }
        }
        if !sized && style.align_self.is_none() && stretch {
            style.align_self = Some(Align::Stretch);
        }
        cx.container(style, &[child], paint)
    }
}
