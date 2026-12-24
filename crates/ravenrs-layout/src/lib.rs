//! Layout for RavenRS, built on [Taffy](https://github.com/DioxusLabs/taffy).
//!
//! Widgets describe boxes with [`LayoutStyle`] (a deliberately small subset of
//! flexbox: stacks, gaps, padding, alignment, sizes and growth). Leaves that size
//! themselves, such as text, carry a context `C` and are measured through a
//! callback, so this crate does not depend on the text engine.

use std::fmt;

use ravenrs_core::{Insets, Point, Rect, Size};
use taffy::prelude::{
    AvailableSpace, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, TaffyTree,
};

pub use taffy::NodeId as LayoutId;

/// Direction in which a stack places its children.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum Axis {
    /// Children top to bottom.
    #[default]
    Vertical,
    /// Children left to right.
    Horizontal,
}

/// Cross-axis alignment of a stack's children.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum Align {
    /// Align to the leading edge of the cross axis.
    #[default]
    Start,
    /// Center on the cross axis.
    Center,
    /// Align to the trailing edge of the cross axis.
    End,
    /// Fill the whole cross axis.
    Stretch,
    /// As `align_self`: keep its own size. It follows a parent that centers or
    /// ends its children, and goes to the start of one that stretches them.
    /// This is what a button wants, so it never grows to a column's width.
    Fit,
}

/// Main-axis distribution of a stack's children.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum Justify {
    /// Pack children at the start of the main axis.
    #[default]
    Start,
    /// Center children on the main axis.
    Center,
    /// Pack children at the end of the main axis.
    End,
    /// Put free space evenly between children, none at the ends.
    SpaceBetween,
}

/// The box model a widget asks for. `axis: None` makes a leaf.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct LayoutStyle {
    /// Stack direction, or `None` for a leaf.
    pub axis: Option<Axis>,
    /// Gap between consecutive children, in logical pixels.
    pub spacing: f32,
    /// Inner padding, in logical pixels.
    pub padding: Insets,
    /// Cross-axis alignment of children.
    pub align: Align,
    /// Main-axis distribution of children.
    pub justify: Justify,
    /// Fixed width in logical pixels; `None` sizes to content.
    pub width: Option<f32>,
    /// Fixed height in logical pixels; `None` sizes to content.
    pub height: Option<f32>,
    /// Minimum width in logical pixels.
    pub min_width: Option<f32>,
    /// Minimum height in logical pixels.
    pub min_height: Option<f32>,
    /// Maximum width in logical pixels.
    pub max_width: Option<f32>,
    /// Share of free main-axis space this box takes inside its parent stack.
    pub grow: f32,
    /// Overrides the parent's cross-axis alignment for this box.
    pub align_self: Option<Align>,
    /// Content may overflow this box (it scrolls or clips): the box does not
    /// grow to fit its content.
    pub overflow_hidden: bool,
    /// Lays children out in this many equal-width grid columns instead of a stack.
    pub grid_columns: Option<u16>,
    /// Children move to a new line when they do not fit (flex-wrap).
    pub wrap: bool,
    /// Width divided by height; with one dimension known, the other follows.
    pub aspect_ratio: Option<f32>,
    /// Takes the box out of the flow and places it at this `(x, y)` offset
    /// from its parent's top-left corner (design surfaces, diagrams, canvases).
    pub absolute: Option<(f32, f32)>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl LayoutStyle {
    /// A stack along `axis` with default spacing, padding and alignment.
    pub fn stack(axis: Axis) -> Self {
        Self { axis: Some(axis), ..Self::default() }
    }

    /// A leaf box with no children and default sizing.
    pub fn leaf() -> Self {
        Self::default()
    }

    /// Whether a stack in this style, with nothing inside, asks its parent for no place at all. A
    /// least size counts as asking even when it is zero: whoever gives one means the box to be there.
    fn gives_no_room(&self) -> bool {
        self.axis.is_some()
            && self.absolute.is_none()
            && self.grow == 0.0
            && self.padding == Insets::default()
            && [self.width, self.height, self.min_width, self.min_height, self.aspect_ratio]
                .iter()
                .all(Option::is_none)
    }

    fn to_taffy(self) -> taffy::Style {
        let len = LengthPercentage::length;
        let dim = |v: Option<f32>| v.map_or(Dimension::auto(), Dimension::length);
        let lpa = |v: Option<f32>| v.map_or(LengthPercentageAuto::auto(), LengthPercentageAuto::length);
        let align = |a: Align| match a {
            Align::Start | Align::Fit => taffy::AlignItems::FLEX_START,
            Align::Center => taffy::AlignItems::CENTER,
            Align::End => taffy::AlignItems::FLEX_END,
            Align::Stretch => taffy::AlignItems::STRETCH,
        };
        let mut style = taffy::Style {
            display: taffy::Display::Flex,
            flex_direction: match self.axis {
                Some(Axis::Horizontal) => FlexDirection::Row,
                _ => FlexDirection::Column,
            },
            gap: taffy::Size { width: len(self.spacing), height: len(self.spacing) },
            padding: taffy::Rect {
                left: len(self.padding.left),
                right: len(self.padding.right),
                top: len(self.padding.top),
                bottom: len(self.padding.bottom),
            },
            align_items: align(self.align),
            align_self: self.align_self.map(align),
            justify_content: match self.justify {
                Justify::Start => taffy::JustifyContent::FLEX_START,
                Justify::Center => taffy::JustifyContent::CENTER,
                Justify::End => taffy::JustifyContent::FLEX_END,
                Justify::SpaceBetween => taffy::JustifyContent::SPACE_BETWEEN,
            },
            size: taffy::Size { width: dim(self.width), height: dim(self.height) },
            min_size: taffy::Size { width: lpa(self.min_width), height: lpa(self.min_height) },
            max_size: taffy::Size { width: lpa(self.max_width), height: LengthPercentageAuto::auto() },
            flex_grow: self.grow,
            flex_shrink: 1.0,
            ..taffy::Style::default()
        };
        style.aspect_ratio = self.aspect_ratio;
        // A box with an explicit size keeps it: it never shrinks to make room.
        if self.width.is_some() || self.height.is_some() {
            style.flex_shrink = 0.0;
        }
        if self.wrap {
            style.flex_wrap = taffy::FlexWrap::Wrap;
        }
        if let Some((x, y)) = self.absolute {
            style.position = taffy::Position::Absolute;
            style.inset = taffy::Rect {
                left: LengthPercentageAuto::length(x),
                top: LengthPercentageAuto::length(y),
                right: LengthPercentageAuto::auto(),
                bottom: LengthPercentageAuto::auto(),
            };
        }
        if let Some(columns) = self.grid_columns {
            style.display = taffy::Display::Grid;
            style.grid_template_columns = taffy::style_helpers::evenly_sized_tracks(columns);
            style.align_items = taffy::AlignItems::STRETCH;
        }
        if self.overflow_hidden {
            style.overflow = taffy::Point { x: taffy::Overflow::Scroll, y: taffy::Overflow::Scroll };
            style.scrollbar_width = 0.0;
        }
        // Text and other measured leaves must be allowed to shrink below their
        // max-content width so they can wrap.
        if self.axis.is_none() {
            style.min_size.width = LengthPercentageAuto::length(self.min_width.unwrap_or(0.0));
            style.margin = taffy::Rect {
                left: LengthPercentageAuto::length(0.0),
                right: LengthPercentageAuto::length(0.0),
                top: LengthPercentageAuto::length(0.0),
                bottom: LengthPercentageAuto::length(0.0),
            };
        }
        style
    }
}

/// Space offered to a measured leaf along one axis.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum Available {
    /// A definite number of logical pixels.
    Definite(f32),
    /// Lay out as narrow as possible (e.g. wrap at every opportunity).
    MinContent,
    /// Lay out without constraints (e.g. never wrap).
    MaxContent,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Available {
    /// The width to wrap at, if any.
    pub fn limit(self) -> Option<f32> {
        match self {
            Self::Definite(v) => Some(v),
            Self::MinContent => Some(0.0),
            Self::MaxContent => None,
        }
    }
}

/// What a measured leaf is asked.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct MeasureInput {
    /// Dimensions already fixed by the parent.
    pub known_width: Option<f32>,
    /// Height already fixed by the parent, if any.
    pub known_height: Option<f32>,
    /// Horizontal space offered by the parent.
    pub available_width: Available,
    /// Vertical space offered by the parent.
    pub available_height: Available,
}

/// A failure reported by the underlying Taffy tree, e.g. an unknown node id.
#[derive(Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct LayoutError(taffy::TaffyError);

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "layout error: {}", self.0)
    }
}

impl std::error::Error for LayoutError {}

impl From<taffy::TaffyError> for LayoutError {
    fn from(e: taffy::TaffyError) -> Self {
        Self(e)
    }
}

/// A layout tree whose measured leaves carry a context `C`.
pub struct LayoutTree<C> {
    taffy: TaffyTree<C>,
    /// Nodes whose `align_self` is [`Align::Fit`], until their parent is known.
    fit: std::collections::HashSet<LayoutId>,
    /// Stacks with nothing to show and no size of their own, until their parent is known: it takes
    /// them out of its flow.
    blank: std::collections::HashSet<LayoutId>,
}

impl<C> Default for LayoutTree<C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C> fmt::Debug for LayoutTree<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LayoutTree").field("nodes", &self.taffy.total_node_count()).finish()
    }
}

fn to_available(a: AvailableSpace) -> Available {
    match a {
        AvailableSpace::Definite(v) => Available::Definite(v),
        AvailableSpace::MinContent => Available::MinContent,
        AvailableSpace::MaxContent => Available::MaxContent,
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl<C> LayoutTree<C> {
    /// Creates an empty tree.
    ///
    /// ```
    /// use ravenrs_core::Size;
    /// use ravenrs_layout::{Axis, LayoutStyle, LayoutTree};
    ///
    /// let mut tree = LayoutTree::<()>::new();
    /// let child = tree.node(LayoutStyle { height: Some(20.0), ..LayoutStyle::leaf() }, &[]).unwrap();
    /// let root = tree.node(LayoutStyle { spacing: 8.0, ..LayoutStyle::stack(Axis::Vertical) }, &[child]).unwrap();
    /// tree.compute(root, Size::new(200.0, 100.0), |_, _| Size::ZERO).unwrap();
    /// assert_eq!(tree.frame(child).unwrap().height(), 20.0);
    /// ```
    pub fn new() -> Self {
        Self {
            taffy: TaffyTree::new(),
            fit: std::collections::HashSet::new(),
            blank: std::collections::HashSet::new(),
        }
    }

    /// Removes every node, keeping allocations for the next build.
    pub fn clear(&mut self) {
        self.taffy.clear();
        self.fit.clear();
        self.blank.clear();
    }

    /// Adds a container (or a fixed-size leaf) with the given children.
    ///
    /// A stack with no children, and with no size, least size, padding or growth of its own, stays
    /// out of its parent's flow: it takes no place and adds no spacing, as if it were not there.
    /// [`Self::keep_place`] keeps it in.
    pub fn node(&mut self, style: LayoutStyle, children: &[LayoutId]) -> Result<LayoutId, LayoutError> {
        if !self.blank.is_empty() {
            for &child in children {
                if self.blank.remove(&child) {
                    let mut own = self.taffy.style(child)?.clone();
                    own.position = taffy::Position::Absolute;
                    own.inset.left = LengthPercentageAuto::length(0.0);
                    own.inset.top = LengthPercentageAuto::length(0.0);
                    self.taffy.set_style(child, own)?;
                }
            }
        }
        if matches!(style.align, Align::Center | Align::End) {
            for &child in children {
                if self.fit.contains(&child) {
                    let mut own = self.taffy.style(child)?.clone();
                    own.align_self = None;
                    self.taffy.set_style(child, own)?;
                }
            }
        }
        // A stack in a column takes no more than the column's width, as a block does in a browser:
        // a row's children shrink and its text wraps, where Taffy would let the row run as wide as
        // all its content (it sums the children's widths and does not hold to the space it has).
        // Only an ordinary column does this; a grid or a scroll keeps its own rules, a box with a
        // width of its own keeps it, and a column of no definite width leaves the percentage
        // unresolved, so nothing changes there.
        if style.axis == Some(Axis::Vertical) && style.grid_columns.is_none() && !style.overflow_hidden {
            for &child in children {
                let own = self.taffy.style(child)?;
                let stack = own.display == taffy::Display::Flex
                    && own.position != taffy::Position::Absolute
                    && own.size.width == Dimension::auto()
                    && own.max_size.width == LengthPercentageAuto::auto();
                if stack {
                    let mut own = own.clone();
                    own.max_size.width = LengthPercentageAuto::percent(1.0);
                    self.taffy.set_style(child, own)?;
                }
            }
        }
        let id = self.taffy.new_with_children(style.to_taffy(), children)?;
        if style.align_self == Some(Align::Fit) {
            self.fit.insert(id);
        }
        if children.is_empty() && style.gives_no_room() {
            self.blank.insert(id);
        }
        Ok(id)
    }

    /// Keeps `node` in its parent's flow even when it is an empty stack with no size: something
    /// depends on where it is, such as a fill painted on it or a layer anchored to it. Ask before
    /// making its parent; on any other node it changes nothing.
    pub fn keep_place(&mut self, node: LayoutId) {
        self.blank.remove(&node);
    }

    /// Whether `node` takes a place in its parent's flow, with the parent's spacing around it. False
    /// for a box placed at an offset of its own and, once its parent is made, for an empty stack.
    pub fn in_flow(&self, node: LayoutId) -> bool {
        self.taffy.style(node).is_ok_and(|style| !style.position.is_out_of_flow())
    }

    /// How much of the free space `node` takes in its parent stack (its `grow`), and whether it
    /// stretches across it: what a wrapper around it passes on, so that wrapping a view does not
    /// change how it fills its place.
    pub fn fill_of(&self, node: LayoutId) -> (f32, bool) {
        self.taffy.style(node).map_or((0.0, false), |style| {
            (style.flex_grow, style.align_self == Some(taffy::AlignItems::STRETCH))
        })
    }

    /// Whether `node` gives up its content's width and its content's height when its stack has no
    /// room for them (a least size of zero): what a wrapper around it passes on with
    /// [`Self::fill_of`], so that what scrolls inside still has an end to scroll to.
    pub fn yields(&self, node: LayoutId) -> (bool, bool) {
        let zero = LengthPercentageAuto::length(0.0);
        self.taffy
            .style(node)
            .map_or((false, false), |style| (style.min_size.width == zero, style.min_size.height == zero))
    }

    /// Whether `node` was given a width and a height of its own, instead of taking those its content
    /// and the stack around it come to.
    pub fn sized(&self, node: LayoutId) -> (bool, bool) {
        self.taffy.style(node).map_or((false, false), |style| {
            (style.size.width != Dimension::auto(), style.size.height != Dimension::auto())
        })
    }

    /// How `node` stacks its children: the direction, the spacing between them and where they go when
    /// there is room left. `None` for a grid of columns.
    pub fn stack_of(&self, node: LayoutId) -> Option<(Axis, f32, Justify)> {
        let style = self.taffy.style(node).ok()?;
        if style.display != taffy::Display::Flex {
            return None;
        }
        let (axis, spacing) = if style.flex_direction == FlexDirection::Row {
            (Axis::Horizontal, style.gap.width)
        } else {
            (Axis::Vertical, style.gap.height)
        };
        let justify = match style.justify_content {
            taffy::JustifyContent::CENTER => Justify::Center,
            taffy::JustifyContent::FLEX_END => Justify::End,
            taffy::JustifyContent::SPACE_BETWEEN => Justify::SpaceBetween,
            _ => Justify::Start,
        };
        Some((axis, spacing.into_raw().value(), justify))
    }

    /// Sets how much `node` gives up, against its siblings, when its stack has no room for all of
    /// them: 0 keeps its whole size, and a box with a fixed size, which starts at 0, gives way
    /// with 1. It never gets smaller than its least size.
    pub fn set_shrink(&mut self, node: LayoutId, factor: f32) -> Result<(), LayoutError> {
        let mut own = self.taffy.style(node)?.clone();
        own.flex_shrink = factor;
        Ok(self.taffy.set_style(node, own)?)
    }

    /// Adds a leaf whose size comes from the measure callback given to [`Self::compute`].
    pub fn measured_leaf(&mut self, style: LayoutStyle, context: C) -> Result<LayoutId, LayoutError> {
        Ok(self.taffy.new_leaf_with_context(style.to_taffy(), context)?)
    }

    /// Computes the layout of `root` inside `available` logical pixels.
    pub fn compute(
        &mut self,
        root: LayoutId,
        available: Size,
        mut measure: impl FnMut(&mut C, MeasureInput) -> Size,
    ) -> Result<(), LayoutError> {
        let space = taffy::Size {
            width: AvailableSpace::Definite(available.width),
            height: AvailableSpace::Definite(available.height),
        };
        self.taffy.compute_layout_with_measure(root, space, |inputs, _id, context, style| {
            taffy::compute_leaf_layout(
                inputs,
                style,
                |_, _| 0.0,
                |known, avail| {
                    let Some(ctx) = context else {
                        return taffy::Size::ZERO;
                    };
                    let size = measure(
                        ctx,
                        MeasureInput {
                            known_width: known.width,
                            known_height: known.height,
                            available_width: to_available(avail.width),
                            available_height: to_available(avail.height),
                        },
                    );
                    taffy::Size { width: size.width, height: size.height }
                },
            )
        })?;
        Ok(())
    }

    /// The node's frame relative to its parent's origin.
    pub fn frame(&self, node: LayoutId) -> Result<Rect, LayoutError> {
        let l = self.taffy.layout(node)?;
        Ok(Rect::from_origin_size(
            Point::new(l.location.x, l.location.y),
            Size::new(l.size.width, l.size.height),
        ))
    }

    /// The content box (frame minus padding) relative to the node's own origin.
    pub fn content_box(&self, node: LayoutId) -> Result<Rect, LayoutError> {
        let l = self.taffy.layout(node)?;
        Ok(Rect::new(
            l.padding.left,
            l.padding.top,
            (l.size.width - l.padding.left - l.padding.right).max(0.0),
            (l.size.height - l.padding.top - l.padding.bottom).max(0.0),
        ))
    }

    /// The size of the node's content, which can exceed its frame when it overflows.
    pub fn content_size(&self, node: LayoutId) -> Result<Size, LayoutError> {
        let l = self.taffy.layout(node)?;
        let r = l.scrollable_overflow_rect;
        Ok(Size::new(r.right.max(0.0), r.bottom.max(0.0)))
    }

    /// Mutable access to a measured leaf's context, or `None` for nodes without one.
    pub fn context_mut(&mut self, node: LayoutId) -> Option<&mut C> {
        self.taffy.get_node_context_mut(node)
    }

    /// Total number of nodes in the tree.
    pub fn node_count(&self) -> usize {
        self.taffy.total_node_count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(tree: &mut LayoutTree<()>, w: f32, h: f32) -> LayoutId {
        let style = LayoutStyle { width: Some(w), height: Some(h), ..LayoutStyle::leaf() };
        tree.node(style, &[]).unwrap()
    }

    #[test]
    fn vstack_applies_padding_and_spacing() {
        let mut tree = LayoutTree::<()>::new();
        let a = fixed(&mut tree, 100.0, 20.0);
        let b = fixed(&mut tree, 50.0, 30.0);
        let style = LayoutStyle {
            spacing: 24.0,
            padding: Insets::uniform(32.0),
            width: Some(800.0),
            height: Some(600.0),
            ..LayoutStyle::stack(Axis::Vertical)
        };
        let root = tree.node(style, &[a, b]).unwrap();
        tree.compute(root, Size::new(800.0, 600.0), |_, _| Size::ZERO).unwrap();
        assert_eq!(tree.frame(a).unwrap(), Rect::new(32.0, 32.0, 100.0, 20.0));
        assert_eq!(tree.frame(b).unwrap(), Rect::new(32.0, 76.0, 50.0, 30.0));
        assert_eq!(tree.frame(root).unwrap().size, Size::new(800.0, 600.0));
    }

    #[test]
    fn absolute_children_sit_at_their_offset_outside_the_flow() {
        let mut tree = LayoutTree::<()>::new();
        let flow = fixed(&mut tree, 40.0, 10.0);
        let pinned = tree
            .node(
                LayoutStyle {
                    width: Some(30.0),
                    height: Some(12.0),
                    absolute: Some((50.0, 70.0)),
                    ..LayoutStyle::leaf()
                },
                &[],
            )
            .unwrap();
        let style = LayoutStyle {
            padding: Insets::uniform(8.0),
            width: Some(200.0),
            height: Some(100.0),
            ..LayoutStyle::stack(Axis::Vertical)
        };
        let root = tree.node(style, &[pinned, flow]).unwrap();
        tree.compute(root, Size::new(200.0, 100.0), |_, _| Size::ZERO).unwrap();
        assert_eq!(tree.frame(pinned).unwrap(), Rect::new(50.0, 70.0, 30.0, 12.0));
        assert_eq!(tree.frame(flow).unwrap().origin, Point::new(8.0, 8.0), "the flow ignores absolute boxes");
    }

    #[test]
    fn an_empty_stack_between_two_children_adds_no_spacing() {
        let mut tree = LayoutTree::<()>::new();
        let a = fixed(&mut tree, 100.0, 20.0);
        let empty = tree.node(LayoutStyle::stack(Axis::Vertical), &[]).unwrap();
        let cells = LayoutStyle { grid_columns: Some(2), ..LayoutStyle::stack(Axis::Vertical) };
        let empty_grid = tree.node(cells, &[]).unwrap();
        let b = fixed(&mut tree, 50.0, 30.0);
        let style = LayoutStyle {
            spacing: 24.0,
            padding: Insets::uniform(8.0),
            align: Align::Stretch,
            width: Some(200.0),
            ..LayoutStyle::stack(Axis::Vertical)
        };
        let root = tree.node(style, &[a, empty, empty_grid, b]).unwrap();
        tree.compute(root, Size::new(200.0, 200.0), |_, _| Size::ZERO).unwrap();
        assert_eq!(tree.frame(b).unwrap().origin, Point::new(8.0, 52.0), "one spacing, not three");
        assert_eq!(tree.frame(root).unwrap().size, Size::new(200.0, 90.0));
        for empty in [empty, empty_grid] {
            assert_eq!(tree.frame(empty).unwrap(), Rect::ZERO, "nothing to stretch either");
            assert!(!tree.in_flow(empty));
        }
        assert!(tree.in_flow(a) && tree.in_flow(b));
    }

    #[test]
    fn an_empty_stack_with_a_size_a_minimum_padding_or_growth_keeps_its_place() {
        let stack = LayoutStyle::stack(Axis::Vertical);
        for (what, style) in [
            ("a width", LayoutStyle { width: Some(10.0), ..stack }),
            ("a height", LayoutStyle { height: Some(0.0), ..stack }),
            ("a least width", LayoutStyle { min_width: Some(0.0), ..stack }),
            ("a least height", LayoutStyle { min_height: Some(0.0), ..stack }),
            ("a ratio", LayoutStyle { aspect_ratio: Some(1.0), ..stack }),
            ("padding", LayoutStyle { padding: Insets::uniform(1.0), ..stack }),
            ("growth", LayoutStyle { grow: 1.0, ..stack }),
            ("a leaf", LayoutStyle::leaf()),
        ] {
            let mut tree = LayoutTree::<()>::new();
            let a = fixed(&mut tree, 100.0, 20.0);
            let empty = tree.node(style, &[]).unwrap();
            let b = fixed(&mut tree, 50.0, 30.0);
            let column = LayoutStyle { spacing: 24.0, ..LayoutStyle::stack(Axis::Vertical) };
            let root = tree.node(column, &[a, empty, b]).unwrap();
            tree.compute(root, Size::new(200.0, 200.0), |_, _| Size::ZERO).unwrap();
            let empty_height = tree.frame(empty).unwrap().height();
            assert_eq!(tree.frame(b).unwrap().y(), 68.0 + empty_height, "{what} asks for a place");
            assert!(tree.in_flow(empty), "{what} asks for a place");
        }
    }

    #[test]
    fn an_empty_stack_told_to_keep_its_place_does() {
        let mut tree = LayoutTree::<()>::new();
        let a = fixed(&mut tree, 100.0, 20.0);
        let empty = tree.node(LayoutStyle::stack(Axis::Vertical), &[]).unwrap();
        let b = fixed(&mut tree, 50.0, 30.0);
        tree.keep_place(empty);
        let column = LayoutStyle {
            spacing: 24.0,
            align: Align::Stretch,
            width: Some(200.0),
            ..LayoutStyle::stack(Axis::Vertical)
        };
        let root = tree.node(column, &[a, empty, b]).unwrap();
        tree.compute(root, Size::new(200.0, 200.0), |_, _| Size::ZERO).unwrap();
        assert_eq!(tree.frame(empty).unwrap(), Rect::new(0.0, 44.0, 200.0, 0.0), "it still stretches");
        assert_eq!(tree.frame(b).unwrap().y(), 68.0);
        assert!(tree.in_flow(empty));
    }

    #[test]
    fn a_stack_tells_how_it_places_its_children() {
        let mut tree = LayoutTree::<()>::new();
        for (axis, justify) in [
            (Axis::Vertical, Justify::Start),
            (Axis::Horizontal, Justify::Center),
            (Axis::Vertical, Justify::End),
            (Axis::Horizontal, Justify::SpaceBetween),
        ] {
            let style = LayoutStyle { spacing: 12.5, justify, ..LayoutStyle::stack(axis) };
            let stack = tree.node(style, &[]).unwrap();
            assert_eq!(tree.stack_of(stack), Some((axis, 12.5, justify)));
        }
        let cells = LayoutStyle { grid_columns: Some(2), ..LayoutStyle::stack(Axis::Vertical) };
        let grid = tree.node(cells, &[]).unwrap();
        assert_eq!(tree.stack_of(grid), None, "a grid has columns instead");
    }

    #[test]
    fn a_size_of_its_own_is_told_from_the_one_the_content_comes_to() {
        let mut tree = LayoutTree::<()>::new();
        let block = fixed(&mut tree, 100.0, 20.0);
        let style = LayoutStyle { width: Some(200.0), ..LayoutStyle::stack(Axis::Vertical) };
        let column = tree.node(style, &[block]).unwrap();
        tree.compute(column, Size::new(300.0, 300.0), |_, _| Size::ZERO).unwrap();
        assert_eq!(tree.frame(column).unwrap().size, Size::new(200.0, 20.0));
        assert_eq!(tree.sized(column), (true, false), "the block makes its height");
        assert_eq!(tree.sized(block), (true, true));
    }

    #[test]
    fn hstack_centers_on_cross_axis() {
        let mut tree = LayoutTree::<()>::new();
        let a = fixed(&mut tree, 10.0, 10.0);
        let b = fixed(&mut tree, 10.0, 30.0);
        let style = LayoutStyle {
            spacing: 5.0,
            align: Align::Center,
            height: Some(100.0),
            ..LayoutStyle::stack(Axis::Horizontal)
        };
        let root = tree.node(style, &[a, b]).unwrap();
        tree.compute(root, Size::new(100.0, 100.0), |_, _| Size::ZERO).unwrap();
        assert_eq!(tree.frame(b).unwrap().origin, Point::new(15.0, 35.0));
        assert_eq!(tree.frame(a).unwrap().origin, Point::new(0.0, 45.0));
    }

    #[test]
    fn explicit_sizes_do_not_shrink_next_to_overflowing_content() {
        let mut tree = LayoutTree::<()>::new();
        let header = tree
            .node(LayoutStyle { height: Some(40.0), overflow_hidden: true, ..LayoutStyle::leaf() }, &[])
            .unwrap();
        let tall = fixed(&mut tree, 10.0, 5000.0);
        let body = tree
            .node(
                LayoutStyle {
                    grow: 1.0,
                    min_height: Some(0.0),
                    overflow_hidden: true,
                    ..LayoutStyle::stack(Axis::Vertical)
                },
                &[tall],
            )
            .unwrap();
        let root = tree
            .node(LayoutStyle { height: Some(300.0), ..LayoutStyle::stack(Axis::Vertical) }, &[header, body])
            .unwrap();
        tree.compute(root, Size::new(100.0, 300.0), |_, _| Size::ZERO).unwrap();
        assert_eq!(tree.frame(header).unwrap().size.height, 40.0);
        let body = tree.frame(body).unwrap();
        assert_eq!((body.y(), body.height()), (40.0, 260.0), "the overflowing body takes the rest");
    }

    #[test]
    fn grid_splits_width_into_equal_columns() {
        let mut tree = LayoutTree::<()>::new();
        let cells: Vec<_> = (0..4).map(|_| fixed(&mut tree, 10.0, 10.0)).collect();
        let style = LayoutStyle {
            grid_columns: Some(2),
            spacing: 10.0,
            width: Some(210.0),
            ..LayoutStyle::stack(Axis::Vertical)
        };
        let root = tree.node(style, &cells).unwrap();
        tree.compute(root, Size::new(500.0, 500.0), |_, _| Size::ZERO).unwrap();
        assert_eq!(tree.frame(cells[1]).unwrap().origin, Point::new(110.0, 0.0));
        assert_eq!(tree.frame(cells[3]).unwrap().origin, Point::new(110.0, 20.0));
    }

    #[test]
    fn measured_leaf_wraps_to_available_width() {
        // A fake "text" of 300px that wraps into 100px-tall lines of at most the available width.
        let mut tree = LayoutTree::<f32>::new();
        let text = tree.measured_leaf(LayoutStyle::leaf(), 300.0).unwrap();
        let style = LayoutStyle { align: Align::Stretch, ..LayoutStyle::stack(Axis::Vertical) };
        let root = tree.node(LayoutStyle { width: Some(120.0), ..style }, &[text]).unwrap();
        tree.compute(root, Size::new(500.0, 500.0), |natural, input| {
            let limit = input.known_width.or(input.available_width.limit()).unwrap_or(*natural);
            let width = natural.min(limit.max(1.0));
            Size::new(width, (*natural / width).ceil() * 10.0)
        })
        .unwrap();
        assert_eq!(tree.frame(text).unwrap().size, Size::new(120.0, 30.0));
        assert_eq!(*tree.context_mut(text).unwrap(), 300.0);
    }

    #[test]
    fn a_row_in_a_column_holds_to_its_width_and_its_text_wraps() {
        // A 2000px "text" that wraps to the width it gets, beside a 20px icon, in a row inside a
        // column of 600: the text ends inside the column.
        let mut tree = LayoutTree::<f32>::new();
        let icon = tree
            .measured_leaf(LayoutStyle { width: Some(20.0), height: Some(20.0), ..LayoutStyle::leaf() }, 20.0)
            .unwrap();
        let text = tree.measured_leaf(LayoutStyle::leaf(), 2000.0).unwrap();
        let body = tree
            .node(
                LayoutStyle { grow: 1.0, min_width: Some(0.0), ..LayoutStyle::stack(Axis::Vertical) },
                &[text],
            )
            .unwrap();
        let row = tree
            .node(LayoutStyle { spacing: 8.0, ..LayoutStyle::stack(Axis::Horizontal) }, &[icon, body])
            .unwrap();
        let column = tree
            .node(LayoutStyle { width: Some(600.0), ..LayoutStyle::stack(Axis::Vertical) }, &[row])
            .unwrap();
        tree.compute(column, Size::new(800.0, 800.0), |natural, input| {
            let limit = input.known_width.or(input.available_width.limit()).unwrap_or(*natural);
            let width = natural.min(limit.max(1.0));
            Size::new(width, (*natural / width.max(1.0)).ceil() * 10.0)
        })
        .unwrap();
        let row_frame = tree.frame(row).unwrap();
        assert_eq!(row_frame.width(), 600.0, "the row holds to the column: {row_frame:?}");
        let text_frame = tree.frame(text).unwrap();
        assert_eq!(text_frame.width(), 572.0, "the text takes what is left beside the icon");
        assert!(text_frame.height() > 10.0, "and wraps: {text_frame:?}");
    }
}
