//! Where everything of a [`DockArea`](crate::DockArea) goes, from the arrangement and the room, and
//! what lies under the pointer during a drag. No drawing here: rectangles only, relative to the
//! area.

use ravenrs_core::{Rect, Size};
use ravenrs_layout::Axis;

use super::area::TAB_HEIGHT;
use super::layout::{DockChild, DockLayout, DockNode, DockSide, Tree};

/// How thick the rail is where the panels hidden at the edge of a dock have their tabs.
#[doc(hidden)]
pub const RAIL: f32 = 28.0;

/// The measures an arrangement is laid out with.
#[derive(Clone, Copy, Debug, PartialEq)]
#[doc(hidden)]
pub struct Metrics {
    /// How thick a bar between parts is.
    pub bar: f32,
    /// How thick the strip that collapses a dock is, or zero without one.
    pub toggle: f32,
    /// The smallest and the largest the left dock gets.
    pub left: (f32, f32),
    /// The smallest and the largest the right dock gets.
    pub right: (f32, f32),
    /// The smallest and the largest the bottom dock gets.
    pub bottom: (f32, f32),
    /// The smallest and the largest the top dock gets.
    pub top: (f32, f32),
    /// The room the center keeps, which docks do not take from it.
    pub center_min: (f32, f32),
    /// The smallest a group gets along a split.
    pub pane_min: f32,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Metrics {
    pub(super) fn limits(&self, side: DockSide) -> (f32, f32) {
        match side {
            DockSide::Left => self.left,
            DockSide::Right => self.right,
            DockSide::Bottom => self.bottom,
            DockSide::Top => self.top,
            _ => (0.0, f32::MAX),
        }
    }
}

/// A group of tabs and where it goes.
#[derive(Clone, Debug, PartialEq)]
#[doc(hidden)]
pub struct GroupPlace {
    pub tree: Tree,
    pub panels: Vec<String>,
    pub active: usize,
    pub rect: Rect,
}

/// What a bar changes.
#[derive(Clone, Debug, PartialEq)]
#[doc(hidden)]
pub enum BarKind {
    /// The size of a dock.
    Dock(DockSide),
    /// A pair in a split, of `both` logical pixels in all.
    Split { tree: Tree, path: Vec<usize>, index: usize, both: f32, names: (String, String) },
}

/// A bar between two parts and where it goes. It lies across `axis`.
#[derive(Clone, Debug, PartialEq)]
#[doc(hidden)]
pub struct BarPlace {
    pub kind: BarKind,
    pub axis: Axis,
    pub rect: Rect,
    /// The size it controls now, and the limits of that size.
    pub value: f32,
    pub min: f32,
    pub max: f32,
}

/// Everything laid out.
#[derive(Clone, Debug, Default, PartialEq)]
#[doc(hidden)]
pub struct Arranged {
    pub size: Size,
    pub groups: Vec<GroupPlace>,
    pub bars: Vec<BarPlace>,
    /// The strips that collapse the docks.
    pub toggles: Vec<(DockSide, Rect)>,
    /// The rails at the edge of the docks that have panels hidden there.
    pub rails: Vec<(DockSide, Rect)>,
    /// What the center gets, whatever is in it.
    pub center: Rect,
}

/// The sizes the parts of a split get in `room`: their shares, with each part at least at its
/// smallest and the difference taken from those that have some to spare.
#[doc(hidden)]
pub fn distribute(room: f32, shares: &[f32], mins: &[f32]) -> Vec<f32> {
    let mut sizes: Vec<f32> = shares.iter().zip(mins).map(|(share, min)| (share * room).max(*min)).collect();
    let mut over = sizes.iter().sum::<f32>() - room;
    if over > 0.0 {
        let mut spare: f32 = sizes.iter().zip(mins).map(|(size, min)| size - min).sum();
        if spare > 0.0 {
            let part = (over / spare).min(1.0);
            for (size, min) in sizes.iter_mut().zip(mins) {
                *size -= (*size - min) * part;
            }
            spare = over.min(spare);
            over -= spare;
        }
        // Too little room for every smallest: the last parts give way, down to nothing.
        for size in sizes.iter_mut().rev() {
            if over <= 0.0 {
                break;
            }
            let taken = size.min(over);
            *size -= taken;
            over -= taken;
        }
    }
    sizes
}

/// The least a node can be along `axis`.
fn least(node: &DockNode, axis: Axis, metrics: &Metrics) -> f32 {
    match node {
        DockNode::Tabs { .. } => metrics.pane_min,
        DockNode::Split { axis: own, children } => {
            let parts = children.iter().map(|c| least(&c.node, axis, metrics));
            if *own == axis {
                parts.sum::<f32>() + children.len().saturating_sub(1) as f32 * metrics.bar
            } else {
                parts.fold(0.0, f32::max)
            }
        }
    }
}

/// The name of a pair: what shows on either side of a bar.
fn shown_name(node: &DockNode) -> String {
    match node {
        DockNode::Tabs { panels, active } => panels.get(*active).cloned().unwrap_or_default(),
        DockNode::Split { children, .. } => children.first().map(|c| shown_name(&c.node)).unwrap_or_default(),
    }
}

fn place_node(
    node: &DockNode,
    rect: Rect,
    tree: Tree,
    path: &mut Vec<usize>,
    metrics: &Metrics,
    out: &mut Arranged,
) {
    match node {
        DockNode::Tabs { panels, active } => {
            out.groups.push(GroupPlace { tree, panels: panels.clone(), active: *active, rect });
        }
        DockNode::Split { axis, children } => place_split(*axis, children, rect, tree, path, metrics, out),
    }
}

fn place_split(
    axis: Axis,
    children: &[DockChild],
    rect: Rect,
    tree: Tree,
    path: &mut Vec<usize>,
    metrics: &Metrics,
    out: &mut Arranged,
) {
    let vertical = axis == Axis::Vertical;
    let length = if vertical { rect.height() } else { rect.width() };
    let room = (length - children.len().saturating_sub(1) as f32 * metrics.bar).max(0.0);
    let shares: Vec<f32> = children.iter().map(|c| c.share).collect();
    let mins: Vec<f32> = children.iter().map(|c| least(&c.node, axis, metrics)).collect();
    let sizes = distribute(room, &shares, &mins);
    let mut at = if vertical { rect.y() } else { rect.x() };
    for (index, child) in children.iter().enumerate() {
        let size = sizes.get(index).copied().unwrap_or(0.0);
        let part = if vertical {
            Rect::new(rect.x(), at, rect.width(), size)
        } else {
            Rect::new(at, rect.y(), size, rect.height())
        };
        path.push(index);
        place_node(&child.node, part, tree, path, metrics, out);
        path.pop();
        at += size;
        if let (Some(next), Some(next_size), Some(next_min)) =
            (children.get(index + 1), sizes.get(index + 1), mins.get(index + 1))
        {
            let bar = if vertical {
                Rect::new(rect.x(), at, rect.width(), metrics.bar)
            } else {
                Rect::new(at, rect.y(), metrics.bar, rect.height())
            };
            let both = size + next_size;
            let min = mins[index].min(both);
            out.bars.push(BarPlace {
                kind: BarKind::Split {
                    tree,
                    path: path.clone(),
                    index,
                    both,
                    names: (shown_name(&child.node), shown_name(&next.node)),
                },
                axis,
                rect: bar,
                value: size,
                min,
                max: (both - next_min).max(min),
            });
            at += metrics.bar;
        }
    }
}

/// How large a dock gets out of `room`, and how large it could get while the center and `taken`
/// keep theirs.
fn dock_size(
    layout: &DockLayout,
    side: DockSide,
    room: f32,
    taken: f32,
    keep: f32,
    metrics: &Metrics,
) -> (f32, f32) {
    let (min, max) = metrics.limits(side);
    let most = (room - taken - keep - metrics.bar).clamp(min, max.max(min));
    (layout.size(side).clamp(min, most.max(min)).min((room - taken).max(0.0)), most)
}

/// Lays an arrangement out in an area of `size`.
#[doc(hidden)]
pub fn arrange(layout: &DockLayout, size: Size, metrics: &Metrics) -> Arranged {
    let mut out = Arranged { size, ..Arranged::default() };
    let has = |side| layout.node(side).is_some();
    let open = |side| has(side) && layout.is_open(side);
    let mut x0 = 0.0;
    let mut x1 = size.width;
    let mut y1 = size.height;
    let toggle = metrics.toggle;
    let toggles = |side| has(side) && toggle > 0.0;
    let rails = |side| !layout.auto_hidden_panels(side).is_empty();
    // The rails go outermost, then the strips, then the docks.
    if rails(DockSide::Left) {
        out.rails.push((DockSide::Left, Rect::new(0.0, 0.0, RAIL, size.height)));
        x0 += RAIL;
    }
    if rails(DockSide::Right) {
        x1 -= RAIL;
        out.rails.push((DockSide::Right, Rect::new(x1, 0.0, RAIL, size.height)));
    }
    if toggles(DockSide::Left) {
        out.toggles.push((DockSide::Left, Rect::new(x0, 0.0, toggle, size.height)));
        x0 += toggle;
    }
    if toggles(DockSide::Right) {
        x1 -= toggle;
        out.toggles.push((DockSide::Right, Rect::new(x1, 0.0, toggle, size.height)));
    }
    let width = (x1 - x0).max(0.0);
    let (center_w, center_h) = metrics.center_min;
    // The right gives way first when a narrow window has too little for both.
    let left_size = open(DockSide::Left).then(|| {
        let right_least = if open(DockSide::Right) { metrics.right.0 + metrics.bar } else { 0.0 };
        dock_size(layout, DockSide::Left, width, right_least, center_w, metrics)
    });
    let right_size = open(DockSide::Right).then(|| {
        let taken = left_size.map_or(0.0, |(left, _)| left + metrics.bar);
        dock_size(layout, DockSide::Right, width, taken, center_w, metrics)
    });
    let mut path = Vec::new();
    if let (Some((left, most)), Some(node)) = (left_size, layout.node(DockSide::Left)) {
        place_node(
            node,
            Rect::new(x0, 0.0, left, size.height),
            Tree::Side(DockSide::Left),
            &mut path,
            metrics,
            &mut out,
        );
        x0 += left;
        let (min, _) = metrics.left;
        out.bars.push(BarPlace {
            kind: BarKind::Dock(DockSide::Left),
            axis: Axis::Horizontal,
            rect: Rect::new(x0, 0.0, metrics.bar, size.height),
            value: left,
            min,
            max: most,
        });
        x0 += metrics.bar;
    }
    if let (Some((right, most)), Some(node)) = (right_size, layout.node(DockSide::Right)) {
        x1 -= right;
        place_node(
            node,
            Rect::new(x1, 0.0, right, size.height),
            Tree::Side(DockSide::Right),
            &mut path,
            metrics,
            &mut out,
        );
        x1 -= metrics.bar;
        let (min, _) = metrics.right;
        out.bars.push(BarPlace {
            kind: BarKind::Dock(DockSide::Right),
            axis: Axis::Horizontal,
            rect: Rect::new(x1, 0.0, metrics.bar, size.height),
            value: right,
            min,
            max: most,
        });
    }
    let middle = (x1 - x0).max(0.0);
    let mut y0 = 0.0;
    if rails(DockSide::Top) {
        out.rails.push((DockSide::Top, Rect::new(x0, 0.0, middle, RAIL)));
        y0 += RAIL;
    }
    if rails(DockSide::Bottom) {
        y1 -= RAIL;
        out.rails.push((DockSide::Bottom, Rect::new(x0, y1, middle, RAIL)));
    }
    if toggles(DockSide::Top) {
        out.toggles.push((DockSide::Top, Rect::new(x0, y0, middle, toggle)));
        y0 += toggle;
    }
    if toggles(DockSide::Bottom) {
        y1 -= toggle;
        out.toggles.push((DockSide::Bottom, Rect::new(x0, y1, middle, toggle)));
    }
    let height = (y1 - y0).max(0.0);
    // The top gives way first when a short window has too little for both.
    let bottom_size = open(DockSide::Bottom).then(|| {
        let top_least = if open(DockSide::Top) { metrics.top.0 + metrics.bar } else { 0.0 };
        dock_size(layout, DockSide::Bottom, height, top_least, center_h, metrics)
    });
    let top_size = open(DockSide::Top).then(|| {
        let taken = bottom_size.map_or(0.0, |(bottom, _)| bottom + metrics.bar);
        dock_size(layout, DockSide::Top, height, taken, center_h, metrics)
    });
    if let (Some((bottom, most)), Some(node)) = (bottom_size, layout.node(DockSide::Bottom)) {
        y1 -= bottom;
        place_node(
            node,
            Rect::new(x0, y1, middle, bottom),
            Tree::Side(DockSide::Bottom),
            &mut path,
            metrics,
            &mut out,
        );
        y1 -= metrics.bar;
        let (min, _) = metrics.bottom;
        out.bars.push(BarPlace {
            kind: BarKind::Dock(DockSide::Bottom),
            axis: Axis::Vertical,
            rect: Rect::new(x0, y1, middle, metrics.bar),
            value: bottom,
            min,
            max: most,
        });
    }
    if let (Some((top, most)), Some(node)) = (top_size, layout.node(DockSide::Top)) {
        place_node(
            node,
            Rect::new(x0, y0, middle, top),
            Tree::Side(DockSide::Top),
            &mut path,
            metrics,
            &mut out,
        );
        y0 += top;
        let (min, _) = metrics.top;
        out.bars.push(BarPlace {
            kind: BarKind::Dock(DockSide::Top),
            axis: Axis::Vertical,
            rect: Rect::new(x0, y0, middle, metrics.bar),
            value: top,
            min,
            max: most,
        });
        y0 += metrics.bar;
    }
    out.center = Rect::new(x0, y0, middle, (y1 - y0).max(0.0));
    if let Some(node) = layout.node(DockSide::Center) {
        place_node(node, out.center, Tree::Side(DockSide::Center), &mut path, metrics, &mut out);
    }
    out
}

/// What a window at `rect` shows. A divided one has its name on top, and each group its own tabs.
pub(super) fn arrange_inside(node: &DockNode, id: u32, rect: Rect, metrics: &Metrics) -> Arranged {
    let mut arranged = arrange_window(node, id, rect, metrics);
    if arranged.groups.len() > 1 {
        let top = TAB_HEIGHT.min(rect.height());
        let inside = Rect::new(rect.x(), rect.y() + top, rect.width(), rect.height() - top);
        arranged = arrange_window(node, id, inside, metrics);
    }
    arranged.center = rect;
    arranged
}

/// Lays out what is in a window out of the area, in `rect`. It has no docks: all of it is one tree.
pub(super) fn arrange_window(node: &DockNode, id: u32, rect: Rect, metrics: &Metrics) -> Arranged {
    let mut out = Arranged { size: rect.size, center: rect, ..Arranged::default() };
    place_node(node, rect, Tree::Window(id), &mut Vec::new(), metrics, &mut out);
    out
}

/// Where a floating panel shows in an area of `size`: moved to fit, and made smaller only when it
/// cannot fit at all, never below `least` while the area has room for that.
#[doc(hidden)]
pub fn clamp_floating(rect: Rect, size: Size, least: Size) -> Rect {
    let room = |want: f32, least: f32, room: f32| want.max(least.min(room)).min(room.max(0.0));
    let width = room(rect.width(), least.width, size.width);
    let height = room(rect.height(), least.height, size.height);
    let x = rect.x().clamp(0.0, (size.width - width).max(0.0));
    let y = rect.y().clamp(0.0, (size.height - height).max(0.0));
    Rect::new(x, y, width, height)
}

/// A floating panel's box drawn to the edges near it: of the area, and of the other floating
/// panels, when one is within `reach`, with the lines where it touches them, to mark.
#[doc(hidden)]
pub fn snap_floating(rect: Rect, size: Size, others: &[Rect], reach: f32) -> (Rect, Vec<Rect>) {
    // Each line it could go to: where its edge would be, and the span to mark there.
    let (width, height) = (rect.width(), rect.height());
    let mut xs: Vec<(f32, f32, f32, f32)> =
        vec![(0.0, 0.0, 0.0, size.height), (size.width - width, size.width, 0.0, size.height)];
    let mut ys: Vec<(f32, f32, f32, f32)> =
        vec![(0.0, 0.0, 0.0, size.width), (size.height - height, size.height, 0.0, size.width)];
    for other in others {
        let (top, bottom) = (other.y(), other.max_y());
        let (left, right) = (other.x(), other.max_x());
        xs.extend([
            (other.max_x(), other.max_x(), top, bottom),
            (other.x() - width, other.x(), top, bottom),
            (other.x(), other.x(), top, bottom),
            (other.max_x() - width, other.max_x(), top, bottom),
        ]);
        ys.extend([
            (other.max_y(), other.max_y(), left, right),
            (other.y() - height, other.y(), left, right),
            (other.y(), other.y(), left, right),
            (other.max_y() - height, other.max_y(), left, right),
        ]);
    }
    let nearest = |at: f32, lines: &[(f32, f32, f32, f32)]| {
        lines
            .iter()
            .copied()
            .filter(|line| (line.0 - at).abs() <= reach)
            .min_by(|a, b| (a.0 - at).abs().total_cmp(&(b.0 - at).abs()))
    };
    let x = nearest(rect.x(), &xs);
    let y = nearest(rect.y(), &ys);
    let snapped = Rect::new(x.map_or(rect.x(), |l| l.0), y.map_or(rect.y(), |l| l.0), width, height);
    let mut lines = Vec::new();
    if let Some((_, at, from, to)) = x {
        let (from, to) = (from.min(snapped.y()), to.max(snapped.max_y()));
        lines.push(Rect::new(at - 1.0, from, 2.0, to - from));
    }
    if let Some((_, at, from, to)) = y {
        let (from, to) = (from.min(snapped.x()), to.max(snapped.max_x()));
        lines.push(Rect::new(from, at - 1.0, to - from, 2.0));
    }
    (snapped, lines)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const METRICS: Metrics = Metrics {
        bar: 10.0,
        toggle: 12.0,
        left: (120.0, 500.0),
        right: (120.0, 500.0),
        bottom: (80.0, 400.0),
        top: (60.0, 400.0),
        center_min: (160.0, 120.0),
        pane_min: 80.0,
    };

    fn full() -> DockLayout {
        DockLayout::new()
            .center(DockNode::horizontal([DockNode::tabs(["a", "b"]), DockNode::tabs(["c"])]))
            .left(DockNode::tabs(["d"]), 200.0)
            .right(DockNode::tabs(["e"]), 220.0)
            .bottom(DockNode::tabs(["f"]), 150.0)
    }

    #[test]
    fn distribute_follows_the_shares_and_keeps_each_smallest() {
        assert_eq!(distribute(300.0, &[0.5, 0.5], &[10.0, 10.0]), [150.0, 150.0]);
        assert_eq!(distribute(300.0, &[0.9, 0.1], &[10.0, 100.0]), [200.0, 100.0]);
        let tight = distribute(100.0, &[0.5, 0.5], &[80.0, 80.0]);
        assert_eq!(tight.iter().sum::<f32>(), 100.0, "the room is what there is: {tight:?}");
    }

    #[test]
    fn the_pieces_fill_the_area_with_the_center_keeping_its_room() {
        let arranged = arrange(&full(), Size::new(1000.0, 700.0), &METRICS);
        assert_eq!(arranged.groups.len(), 5);
        assert_eq!(arranged.toggles.len(), 3);
        assert_eq!(arranged.bars.len(), 4);
        assert_eq!(
            arranged.center,
            Rect::new(12.0 + 200.0 + 10.0, 0.0, 1000.0 - 24.0 - 420.0 - 20.0, 700.0 - 12.0 - 150.0 - 10.0)
        );
    }

    #[test]
    fn the_top_dock_sits_between_the_columns_above_the_center() {
        let layout = full().top(DockNode::tabs(["t"]), 100.0);
        let arranged = arrange(&layout, Size::new(1000.0, 700.0), &METRICS);
        let top = arranged.groups.iter().find(|g| g.panels == ["t"]).expect("the top group");
        let (x0, middle) = (12.0 + 200.0 + 10.0, 1000.0 - 24.0 - 420.0 - 20.0);
        assert_eq!(top.rect, Rect::new(x0, 12.0, middle, 100.0), "under its strip, as wide as the center");
        let bar = arranged.bars.iter().find(|b| b.kind == BarKind::Dock(DockSide::Top)).expect("its bar");
        assert_eq!(bar.rect, Rect::new(x0, 112.0, middle, 10.0));
        assert_eq!(bar.axis, Axis::Vertical);
        assert_eq!(arranged.center, Rect::new(x0, 122.0, middle, 700.0 - 24.0 - 150.0 - 10.0 - 110.0));
        assert!(arranged.toggles.iter().any(|(side, _)| *side == DockSide::Top));
    }

    #[test]
    fn a_short_area_takes_from_the_top_before_the_bottom_and_keeps_the_center() {
        let layout = full().top(DockNode::tabs(["t"]), 300.0);
        let arranged = arrange(&layout, Size::new(1000.0, 520.0), &METRICS);
        assert!(arranged.center.height() >= METRICS.center_min.1, "{:?}", arranged.center);
        let size = |side| arranged.bars.iter().find(|b| b.kind == BarKind::Dock(side)).expect("a bar").value;
        assert_eq!(size(DockSide::Bottom), 150.0, "the bottom keeps what it asked for");
        assert!(size(DockSide::Top) < 300.0, "the top gives way");
    }

    #[test]
    fn a_rail_takes_the_outer_edge_of_a_dock_with_hidden_panels() {
        let mut layout = full().left(DockNode::tabs(["d", "h"]), 200.0);
        assert!(layout.auto_hide("h"));
        let arranged = arrange(&layout, Size::new(1000.0, 700.0), &METRICS);
        assert_eq!(arranged.rails, [(DockSide::Left, Rect::new(0.0, 0.0, RAIL, 700.0))]);
        let strip = arranged.toggles.iter().find(|(side, _)| *side == DockSide::Left).expect("its strip");
        assert_eq!(strip.1.x(), RAIL, "the strip comes after the rail");
        let left = arranged.groups.iter().find(|g| g.panels == ["d"]).expect("the left dock");
        assert_eq!(left.rect.x(), RAIL + 12.0);
        assert!(layout.auto_hide("f"));
        let arranged = arrange(&layout, Size::new(1000.0, 700.0), &METRICS);
        let bottom = arranged.rails.iter().find(|(side, _)| *side == DockSide::Bottom).expect("a rail below");
        assert_eq!(bottom.1.max_y(), 700.0);
        assert_eq!(bottom.1.height(), RAIL);
    }

    #[test]
    fn a_floating_box_stays_in_the_area_and_draws_to_edges_near_it() {
        let area = Size::new(800.0, 600.0);
        let least = Size::new(200.0, 120.0);
        assert_eq!(
            clamp_floating(Rect::new(700.0, 550.0, 300.0, 200.0), area, least),
            Rect::new(500.0, 400.0, 300.0, 200.0)
        );
        assert_eq!(
            clamp_floating(Rect::new(0.0, 0.0, 900.0, 50.0), area, least),
            Rect::new(0.0, 0.0, 800.0, 120.0)
        );
        let small = Size::new(150.0, 100.0);
        assert_eq!(
            clamp_floating(Rect::new(10.0, 10.0, 300.0, 200.0), small, least),
            Rect::new(0.0, 0.0, 150.0, 100.0)
        );
        let other = Rect::new(400.0, 100.0, 200.0, 200.0);
        let (near, lines) = snap_floating(Rect::new(5.0, 106.0, 100.0, 80.0), area, &[other], 8.0);
        assert_eq!(near, Rect::new(0.0, 100.0, 100.0, 80.0), "to the border and to the top of the other");
        assert_eq!(lines.len(), 2, "a line on each edge it touches: {lines:?}");
        assert_eq!(lines[0].x(), -1.0, "the border of the area");
        assert_eq!(lines[1].y(), 99.0, "the top of the other");
        assert_eq!(lines[1].x(), 0.0, "from its own left");
        assert_eq!(lines[1].max_x(), 600.0, "to the right of the other");
        let (far, none) = snap_floating(Rect::new(30.0, 40.0, 100.0, 80.0), area, &[other], 8.0);
        assert_eq!(far, Rect::new(30.0, 40.0, 100.0, 80.0));
        assert!(none.is_empty());
    }

    #[test]
    fn a_narrow_area_takes_from_the_docks_not_the_center() {
        let arranged = arrange(&full(), Size::new(620.0, 500.0), &METRICS);
        assert!(arranged.center.width() >= METRICS.center_min.0, "{:?}", arranged.center);
        let bar = arranged.bars.iter().find(|b| b.kind == BarKind::Dock(DockSide::Left)).expect("a bar");
        assert!(bar.value >= METRICS.left.0);
        assert!(bar.max < METRICS.left.1, "it can go only as far as leaves the center its room");
    }

    #[test]
    fn a_collapsed_dock_gives_its_room_back_and_keeps_its_strip() {
        let mut layout = full();
        layout.set_open(DockSide::Left, false);
        let arranged = arrange(&layout, Size::new(1000.0, 700.0), &METRICS);
        assert_eq!(arranged.center.x(), 12.0);
        assert!(arranged.toggles.iter().any(|(side, _)| *side == DockSide::Left));
    }

    proptest! {
        #[test]
        fn nothing_lands_outside_the_area_or_on_a_number_that_is_not_one(
            width in 0.0..2000.0_f32,
            height in 0.0..1400.0_f32,
            left in 0.0..900.0_f32,
            right in 0.0..900.0_f32,
            share in 0.01..0.99_f32,
        ) {
            let mut layout = full();
            layout.set_size(DockSide::Left, left);
            layout.set_size(DockSide::Right, right);
            layout.resize_split(DockSide::Center, &[], 0, share * 100.0, 100.0);
            let arranged = arrange(&layout, Size::new(width, height), &METRICS);
            for group in &arranged.groups {
                let r = group.rect;
                prop_assert!(r.width().is_finite() && r.height().is_finite());
                prop_assert!(r.width() >= 0.0 && r.height() >= 0.0, "{:?}", r);
            }
            for bar in &arranged.bars {
                prop_assert!(bar.min <= bar.max + f32::EPSILON, "{:?}", bar);
            }
            // With room for everything's smallest, nothing goes past the border.
            if width > 800.0 && height > 500.0 {
                for group in &arranged.groups {
                    prop_assert!(group.rect.max_x() <= width + 0.5, "{:?}", group.rect);
                    prop_assert!(group.rect.max_y() <= height + 0.5, "{:?}", group.rect);
                }
            }
        }
    }
}
