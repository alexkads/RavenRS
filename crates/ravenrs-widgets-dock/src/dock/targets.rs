//! Where what is dragged can land: the buttons of the guide, the tabs and the bars under the
//! pointer, and what each would do. A target is tried on a copy of the arrangement, so that what
//! is marked is what a drop gives, and one that would change nothing is never offered. No drawing
//! here: rectangles only, relative to the area, or to the window of the system they are in.

use ravenrs_core::{Point, Rect};

use super::geometry::{Arranged, BarKind, GroupPlace, Metrics, arrange, arrange_inside};
use super::layout::{DockDrop, DockEdge, DockLayout, DockSide, Tree};

/// How large a button of the guide is, and where a group has too little room for five of those.
pub(super) const BUTTON: f32 = 32.0;
pub(super) const SMALL_BUTTON: f32 = 24.0;
/// The gap between the buttons of the cross.
const BUTTON_GAP: f32 = 4.0;
/// Below this, along either side, the body of a group gets the small buttons.
const SMALL_BODY: f32 = 124.0;
/// How far the middle of a border button is from the border.
const BORDER_INSET: f32 = 36.0;
/// How far apart the cross and the border buttons stay.
const CLEAR: f32 = 10.0;
/// How far past a button it still holds the pointer, and how far it takes it from.
const KEEP: f32 = 6.0;
const REACH: f32 = 1.0;
/// How far past a bar it still holds the pointer.
const KEEP_BAR: f32 = 4.0;
/// How close to the border of the area the pointer counts as on its button.
const AT_BORDER: f32 = 5.0;
/// How far around the area the border buttons still show.
const AROUND: f32 = 8.0;
/// Without floating, how far inside a group, as a part of it, a drop still means its edge.
const EDGE_PART: f32 = 0.25;
/// How much of what is before the pointer counts when finding the gap between tabs.
const GRAB_MOST: f32 = 60.0;

/// What a drag holds.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Held {
    /// The panels, in the order of their tabs.
    pub panels: Vec<String>,
    /// The one that shows.
    pub front: String,
    /// Whether it is a whole window, which lands as it is.
    pub window: bool,
    /// How wide its tab is, and how far into it the pointer took it.
    pub tab: f32,
    pub grab: f32,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Held {
    fn has(&self, id: &str) -> bool {
        self.panels.iter().any(|panel| panel == id)
    }

    /// Whether a group holds nothing else.
    fn is_all_of(&self, group: &GroupPlace) -> bool {
        group.panels.iter().all(|id| self.has(id)) && group.panels.len() == self.panels.len()
    }
}

/// What a drop would do, for the label on what is held.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum What {
    /// Joins the group where this panel shows.
    Join(String),
    Split(DockEdge),
    Border(DockSide),
    Center,
    Between,
    Reorder,
}

/// Which button of the guide it is, for its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Spot {
    Middle,
    Edge(DockEdge),
    Border(DockSide),
}

/// A button of the guide.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Button {
    pub spot: Spot,
    pub rect: Rect,
    pub target: DockDrop,
    pub what: What,
    /// Why it does not take what is held, if it does not.
    pub refused: Option<String>,
}

/// What the pointer is on.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum On {
    Button(Spot, Rect),
    /// The tabs of the group of this panel, in the gap `at` among the tabs that stay.
    Tabs {
        group: String,
        at: usize,
    },
    Bar(Rect),
}

/// What letting go here does.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Aim {
    pub target: DockDrop,
    pub on: On,
    pub what: What,
    pub refused: Option<String>,
    /// The box it would take, or of what refuses it. A tab that moves among its own has none.
    pub mark: Option<Rect>,
}

/// What a drag finds where the pointer is.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Found {
    pub buttons: Vec<Button>,
    pub aim: Option<Aim>,
}

/// A place things land in: the area with the windows over it, or a window of the system.
pub(super) struct Field<'a> {
    pub layout: &'a DockLayout,
    pub metrics: &'a Metrics,
    pub arranged: &'a Arranged,
    /// The windows over the area, from the back to the front.
    pub windows: &'a [Arranged],
    /// How tall the tabs of a group are.
    pub strip: &'a dyn Fn(&GroupPlace) -> f32,
    /// Where a tab was when the drag started.
    pub tab: &'a dyn Fn(&str) -> Option<Rect>,
    /// Why a place does not take what is held, if it does not.
    pub refusal: &'a dyn Fn(DockSide) -> Option<String>,
    /// Whether this is the area, which has borders to land on.
    pub borders: bool,
    /// Whether what is held can be let go over nothing.
    pub floats: bool,
    /// The docks the area shows as rails because it is too narrow for them.
    pub collapsed: &'a [DockSide],
}

/// The arrangement after a drop, or nothing if it would stay as it is. Docks grow no further than
/// their limit.
pub(super) fn dropped(
    layout: &DockLayout,
    held: &Held,
    target: &DockDrop,
    metrics: &Metrics,
) -> Option<DockLayout> {
    let mut next = layout.clone();
    let moved = match held.window {
        true => next.move_window(&held.front, target.clone()),
        false => next.move_panel(&held.front, target.clone()),
    };
    if !moved {
        return None;
    }
    for side in DockSide::DOCKS {
        let (_, most) = metrics.limits(side);
        if next.size(side) > layout.size(side) && next.size(side) > most {
            next.set_size(side, most.max(layout.size(side).min(next.size(side))));
        }
    }
    Some(next)
}

/// The room of a group under its tabs.
pub(super) fn body_of(rect: Rect, strip: f32) -> Rect {
    Rect::new(rect.x(), rect.y() + strip, rect.width(), (rect.height() - strip).max(0.0))
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Field<'_> {
    /// What lies under the pointer at `at`, after `last` was under it.
    pub fn find(&self, held: &Held, at: Point, last: Option<&Aim>) -> Found {
        let over = self.group_at(held, at);
        let alone = over.is_some_and(|(group, _)| held.is_all_of(group));
        let on_tabs = over.filter(|(group, _)| at.y < group.rect.y() + (self.strip)(group) && !alone);
        let own = over.is_some_and(|(group, _)| group.panels.iter().any(|id| held.has(id)));
        if own && let Some((group, _)) = on_tabs {
            return Found { buttons: Vec::new(), aim: self.tabs(held, group, at) };
        }
        let buttons = self.buttons(held, at, over.filter(|_| !alone), over.is_some());
        let aim = self
            .button(&buttons, at, last)
            .map(|button| self.on_button(held, button))
            .or_else(|| on_tabs.and_then(|(group, _)| self.tabs(held, group, at)))
            .or_else(|| self.at_border(held, &buttons, at))
            .or_else(|| self.bar(held, over.is_some_and(|(_, floats)| floats), at, last))
            .or_else(|| over.and_then(|(group, _)| self.nearest(held, group, &buttons, at)));
        Found { buttons, aim }
    }

    /// The group under the pointer, and whether it is in a window over the area. The window that is
    /// held is not there: it goes with the pointer.
    fn group_at(&self, held: &Held, at: Point) -> Option<(&GroupPlace, bool)> {
        let shown = |all: &Arranged| !(all.groups.len() == 1 && held.is_all_of(&all.groups[0]));
        let window = self.windows.iter().rev().find(|w| w.center.contains(at) && shown(w));
        match window {
            Some(window) => window.groups.iter().find(|g| g.rect.contains(at)).map(|g| (g, true)),
            None if !self.borders && !shown(self.arranged) => None,
            None => self.arranged.groups.iter().find(|g| g.rect.contains(at)).map(|g| (g, false)),
        }
    }

    fn refusal_of(&self, tree: Tree) -> Option<String> {
        match tree {
            Tree::Side(side) => (self.refusal)(side),
            Tree::Window(_) => None,
        }
    }

    /// A button, unless pressing it would leave everything as it is.
    fn offer(
        &self,
        held: &Held,
        spot: Spot,
        middle: Point,
        size: f32,
        to: (DockDrop, What),
    ) -> Option<Button> {
        let (target, what) = to;
        let refused = match &target {
            DockDrop::Side(side) | DockDrop::Outer(side) | DockDrop::Inner(side) => (self.refusal)(*side),
            DockDrop::Tab { beside, .. } | DockDrop::Split { beside, .. } => {
                self.layout.tree_of(beside).and_then(|tree| self.refusal_of(tree))
            }
            DockDrop::Between { first, .. } => {
                self.layout.tree_of(first).and_then(|tree| self.refusal_of(tree))
            }
        };
        if refused.is_none() {
            let next = dropped(self.layout, held, &target, self.metrics)?;
            if next.same_shape(self.layout) {
                return None;
            }
        }
        let rect = Rect::new(middle.x - size / 2.0, middle.y - size / 2.0, size, size);
        Some(Button { spot, rect, target, what, refused })
    }

    fn buttons(
        &self,
        held: &Held,
        at: Point,
        over: Option<(&GroupPlace, bool)>,
        on_something: bool,
    ) -> Vec<Button> {
        let size = self.arranged.size;
        let mut out = Vec::new();
        if self.borders && Rect::from_origin_size(Point::new(0.0, 0.0), size).inflate(AROUND).contains(at) {
            let strip = super::area::TAB_HEIGHT;
            for (side, x, y) in [
                (DockSide::Left, BORDER_INSET, size.height / 2.0),
                (DockSide::Right, size.width - BORDER_INSET, size.height / 2.0),
                (DockSide::Top, size.width / 2.0, strip + BORDER_INSET),
                (DockSide::Bottom, size.width / 2.0, size.height - BORDER_INSET),
            ] {
                let to = (DockDrop::Outer(side), What::Border(side));
                out.extend(self.offer(held, Spot::Border(side), Point::new(x, y), BUTTON, to));
            }
        }
        if let Some((group, floating)) = over {
            out.extend(self.cross(held, group, floating, &out));
        } else if !on_something
            && self.borders
            && self.layout.node(DockSide::Center).is_none()
            && self.arranged.center.contains(at)
        {
            let to = (DockDrop::Side(DockSide::Center), What::Center);
            out.extend(self.offer(held, Spot::Middle, self.arranged.center.center(), BUTTON, to));
        }
        out
    }

    /// The five buttons over a group. In a window over the area there is only the one in the
    /// middle: such a window holds tabs.
    fn cross(&self, held: &Held, group: &GroupPlace, floating: bool, taken: &[Button]) -> Vec<Button> {
        let Some(beside) = group.panels.iter().find(|id| !held.has(id)) else { return Vec::new() };
        let body = body_of(group.rect, (self.strip)(group));
        let (size, middle) = cross_at(body, taken);
        let step = size + BUTTON_GAP;
        let shown = group.panels.get(group.active).filter(|id| !held.has(id)).unwrap_or(beside);
        let join = DockDrop::Tab { beside: beside.clone(), at: usize::MAX };
        let mut out: Vec<Button> = self
            .offer(held, Spot::Middle, middle, size, (join, What::Join(shown.clone())))
            .into_iter()
            .collect();
        if floating {
            return out;
        }
        for (edge, x, y) in [
            (DockEdge::Left, -step, 0.0),
            (DockEdge::Right, step, 0.0),
            (DockEdge::Top, 0.0, -step),
            (DockEdge::Bottom, 0.0, step),
        ] {
            let to = (DockDrop::Split { beside: beside.clone(), edge }, What::Split(edge));
            out.extend(self.offer(held, Spot::Edge(edge), Point::new(middle.x + x, middle.y + y), size, to));
        }
        out
    }

    /// The button under the pointer. The one it was on holds it a little longer, so that a hand
    /// that shakes does not go back and forth.
    fn button<'b>(&self, buttons: &'b [Button], at: Point, last: Option<&Aim>) -> Option<&'b Button> {
        let kept = match last.map(|aim| &aim.on) {
            Some(On::Button(spot, rect)) => buttons.iter().find(|b| b.spot == *spot && b.rect == *rect),
            _ => None,
        };
        kept.filter(|button| button.rect.inflate(KEEP).contains(at))
            .or_else(|| buttons.iter().find(|button| button.rect.inflate(REACH).contains(at)))
    }

    fn on_button(&self, held: &Held, button: &Button) -> Aim {
        Aim {
            target: button.target.clone(),
            on: On::Button(button.spot, button.rect),
            what: button.what.clone(),
            refused: button.refused.clone(),
            mark: self.mark(held, &button.target, button.refused.is_some()),
        }
    }

    /// Pushed against a border of the area, the pointer is on its button.
    fn at_border(&self, held: &Held, buttons: &[Button], at: Point) -> Option<Aim> {
        let size = self.arranged.size;
        let side = if at.x < AT_BORDER {
            DockSide::Left
        } else if at.x > size.width - AT_BORDER {
            DockSide::Right
        } else if at.y < AT_BORDER {
            DockSide::Top
        } else if at.y > size.height - AT_BORDER {
            DockSide::Bottom
        } else {
            return None;
        };
        buttons.iter().find(|b| b.spot == Spot::Border(side)).map(|button| self.on_button(held, button))
    }

    /// The gap among the tabs of a group where what is held would go, by the middle of its tab.
    fn tabs(&self, held: &Held, group: &GroupPlace, at: Point) -> Option<Aim> {
        let frames: Vec<(&String, Rect)> =
            group.panels.iter().filter_map(|id| Some((id, (self.tab)(id)?))).collect();
        let start = frames.iter().map(|(_, rect)| rect.x()).reduce(f32::min).unwrap_or(group.rect.x());
        let spacing = match frames.as_slice() {
            [(_, first), (_, second), ..] => (second.x() - first.max_x()).max(0.0),
            _ => 0.0,
        };
        let middle = at.x - held.grab.min(GRAB_MOST) + held.tab / 2.0;
        let (mut x, mut gap) = (start, 0);
        for (index, (_, rect)) in frames.iter().filter(|(id, _)| !held.has(id)).enumerate() {
            if middle > x + rect.width() / 2.0 {
                gap = index + 1;
            }
            x += rect.width() + spacing;
        }
        let stays = group.panels.iter().find(|id| !held.has(id))?;
        let on = On::Tabs { group: stays.clone(), at: gap };
        let from = group.panels.iter().position(|id| *id == held.front);
        if let Some(from) = from {
            // Among its own, the gaps count the tab itself.
            let at = if gap > from { gap + 1 } else { gap };
            let target = DockDrop::Tab { beside: stays.clone(), at };
            return Some(Aim { target, on, what: What::Reorder, refused: None, mark: None });
        }
        let refused = self.refusal_of(group.tree);
        let target = DockDrop::Tab { beside: stays.clone(), at: gap };
        let shown = group.panels.get(group.active).unwrap_or(stays).clone();
        let mark = self.mark(held, &target, refused.is_some());
        Some(Aim { target, on, what: What::Join(shown), refused, mark })
    }

    /// On the bar between two parts, what is held goes between them.
    fn bar(&self, held: &Held, under_window: bool, at: Point, last: Option<&Aim>) -> Option<Aim> {
        if under_window {
            return None;
        }
        let kept = |rect: &Rect| matches!(last.map(|aim| &aim.on), Some(On::Bar(bar)) if bar == rect);
        let bar = self
            .arranged
            .bars
            .iter()
            .find(|bar| bar.rect.inflate(if kept(&bar.rect) { KEEP_BAR } else { 0.0 }).contains(at))?;
        let (target, refused) = match &bar.kind {
            BarKind::Dock(side) => (DockDrop::Inner(*side), (self.refusal)(*side)),
            BarKind::Split { tree, names: (first, second), .. } => {
                (DockDrop::Between { first: first.clone(), second: second.clone() }, self.refusal_of(*tree))
            }
        };
        if refused.is_none() && dropped(self.layout, held, &target, self.metrics)?.same_shape(self.layout) {
            return None;
        }
        let mark = self.mark(held, &target, refused.is_some());
        Some(Aim { target, on: On::Bar(bar.rect), what: What::Between, refused, mark })
    }

    /// Where nothing floats, all of a group takes what is held: the edges split it, and the rest of
    /// it joins it.
    fn nearest(&self, held: &Held, group: &GroupPlace, buttons: &[Button], at: Point) -> Option<Aim> {
        if self.floats {
            return None;
        }
        let body = body_of(group.rect, (self.strip)(group));
        let part = |near: f32, length: f32| if length > 0.0 { near / length } else { 1.0 };
        let (near, edge) = [
            (part(at.x - body.x(), body.width()), DockEdge::Left),
            (part(body.max_x() - at.x, body.width()), DockEdge::Right),
            (part(at.y - body.y(), body.height()), DockEdge::Top),
            (part(body.max_y() - at.y, body.height()), DockEdge::Bottom),
        ]
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
        let spot = if near < EDGE_PART { Spot::Edge(edge) } else { Spot::Middle };
        buttons.iter().find(|button| button.spot == spot).map(|button| self.on_button(held, button))
    }

    /// The box what is held would take, or what a place that refuses it covers.
    fn mark(&self, held: &Held, target: &DockDrop, refused: bool) -> Option<Rect> {
        if refused {
            let holder = match target {
                DockDrop::Tab { beside, .. } | DockDrop::Split { beside, .. } => beside,
                DockDrop::Between { first, .. } => first,
                DockDrop::Side(DockSide::Center) => return Some(self.arranged.center),
                _ => return None,
            };
            return self
                .box_of(self.arranged, holder)
                .or_else(|| self.windows.iter().find_map(|window| self.box_of(window, holder)));
        }
        let next = dropped(self.layout, held, target, self.metrics)?;
        let id = match next.tree_of(&held.front)? {
            Tree::Window(id) => id,
            Tree::Side(side) => {
                let arranged = arrange(&next.collapsed(self.collapsed), self.arranged.size, self.metrics);
                let rail = || arranged.rails.iter().find(|(at, _)| *at == side).map(|(_, rail)| *rail);
                return self.box_of(&arranged, &held.front).or_else(rail);
            }
        };
        let window = std::iter::once(self.arranged)
            .chain(self.windows)
            .find(|all| all.groups.first().is_some_and(|group| group.tree == Tree::Window(id)))?;
        let arranged = arrange_inside(next.tree(Tree::Window(id))?, id, window.center, self.metrics);
        self.box_of(&arranged, &held.front)
    }

    fn box_of(&self, arranged: &Arranged, id: &str) -> Option<Rect> {
        arranged.groups.iter().find(|group| group.panels.iter().any(|p| p == id)).map(|group| group.rect)
    }
}

/// Where the cross goes over the body of a group, and how large its buttons are: in the middle, or
/// as close to it as keeps clear of the border buttons, which never move.
fn cross_at(body: Rect, taken: &[Button]) -> (f32, Point) {
    let middle = Point::new(body.center().x.round(), body.center().y.round());
    let sizes: &[f32] =
        if body.width().min(body.height()) < SMALL_BODY { &[SMALL_BUTTON] } else { &[BUTTON, SMALL_BUTTON] };
    for &size in sizes {
        let step = size + BUTTON_GAP;
        let clear = |x: f32, y: f32| {
            taken.iter().all(|button| {
                let other = button.rect.center();
                let least = (size + button.rect.width()) / 2.0 + CLEAR;
                [(0.0, 0.0), (step, 0.0), (-step, 0.0), (0.0, step), (0.0, -step)].iter().all(|(dx, dy)| {
                    (middle.x + x + dx - other.x).abs() >= least
                        || (middle.y + y + dy - other.y).abs() >= least
                })
            })
        };
        if clear(0.0, 0.0) {
            return (size, middle);
        }
        let reach = size * 1.5 + BUTTON_GAP;
        let most_x = (body.width() / 2.0 - reach - BUTTON_GAP).max(0.0);
        let most_y = (body.height() / 2.0 - reach - BUTTON_GAP).max(0.0);
        // A grid over where it can go, with its axes, which are the shortest ways out.
        let along = |most: f32| (-24..=24).map(move |i| most * i as f32 / 24.0);
        let best = along(most_x)
            .flat_map(|x| along(most_y).map(move |y| (x, y)))
            .filter(|(x, y)| clear(x.round(), y.round()))
            .min_by(|a, b| a.0.hypot(a.1).total_cmp(&b.0.hypot(b.1)));
        if let Some((x, y)) = best {
            return (size, Point::new(middle.x + x.round(), middle.y + y.round()));
        }
    }
    (SMALL_BUTTON, middle)
}

#[cfg(test)]
mod tests {
    use ravenrs_core::Size;

    use super::super::geometry::arrange_window;
    use super::super::layout::DockNode;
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
    const STRIP: f32 = 32.0;

    fn full() -> DockLayout {
        DockLayout::new()
            .center(DockNode::horizontal([DockNode::tabs(["a", "b"]), DockNode::tabs(["c"])]))
            .left(DockNode::tabs(["d"]), 200.0)
            .right(DockNode::tabs(["e"]), 220.0)
            .bottom(DockNode::tabs(["f"]), 150.0)
    }

    fn one(id: &str) -> Held {
        Held { panels: vec![id.into()], front: id.into(), window: false, tab: 60.0, grab: 30.0 }
    }

    struct Scene {
        layout: DockLayout,
        arranged: Arranged,
        windows: Vec<Arranged>,
        floats: bool,
        refuses: Option<DockSide>,
        collapsed: Vec<DockSide>,
    }

    impl Scene {
        fn new(layout: DockLayout, width: f32, height: f32) -> Self {
            let arranged = arrange(&layout, Size::new(width, height), &METRICS);
            let windows = layout
                .window_ids()
                .into_iter()
                .filter_map(|id| {
                    let node = layout.tree(Tree::Window(id))?;
                    let rect = layout.floating_rect(node_front(node)?)?;
                    Some(arrange_window(node, id, rect, &METRICS))
                })
                .collect();
            Self { layout, arranged, windows, floats: true, refuses: None, collapsed: Vec::new() }
        }

        fn find(&self, held: &Held, at: Point, last: Option<&Aim>) -> Found {
            let tab = |id: &str| {
                let all = std::iter::once(&self.arranged).chain(&self.windows);
                all.flat_map(|a| &a.groups).find_map(|group| {
                    let index = group.panels.iter().position(|p| p == id)?;
                    Some(Rect::new(group.rect.x() + index as f32 * 62.0, group.rect.y(), 60.0, STRIP))
                })
            };
            Field {
                layout: &self.layout,
                metrics: &METRICS,
                arranged: &self.arranged,
                windows: &self.windows,
                strip: &|_| STRIP,
                tab: &tab,
                refusal: &|side| (self.refuses == Some(side)).then(|| "no".to_owned()),
                borders: true,
                floats: self.floats,
                collapsed: &self.collapsed,
            }
            .find(held, at, last)
        }

        fn group(&self, id: &str) -> Rect {
            let all = std::iter::once(&self.arranged).chain(&self.windows);
            all.flat_map(|a| &a.groups).find(|g| g.panels.iter().any(|p| p == id)).expect("the group").rect
        }

        fn body(&self, id: &str) -> Rect {
            body_of(self.group(id), STRIP)
        }
    }

    fn node_front(node: &DockNode) -> Option<&str> {
        match node {
            DockNode::Tabs { panels, active } => panels.get(*active).map(String::as_str),
            DockNode::Split { children, .. } => children.first().and_then(|child| node_front(&child.node)),
        }
    }

    fn button(found: &Found, spot: Spot) -> &Button {
        found
            .buttons
            .iter()
            .find(|button| button.spot == spot)
            .unwrap_or_else(|| panic!("{spot:?}: {found:?}"))
    }

    #[test]
    fn a_group_offers_its_five_places_and_the_area_its_four_borders() {
        let scene = Scene::new(full(), 1200.0, 800.0);
        let off = Point::new(scene.body("c").x() + 12.0, scene.body("c").y() + 12.0);
        let found = scene.find(&one("d"), off, None);
        assert_eq!(found.aim, None, "off every target it stays in the hand");
        // The left border is where it already is, alone.
        assert_eq!(found.buttons.len(), 8, "{:?}", found.buttons);
        assert!(!found.buttons.iter().any(|b| b.spot == Spot::Border(DockSide::Left)));
        for spot in [Spot::Middle, Spot::Edge(DockEdge::Left), Spot::Border(DockSide::Bottom)] {
            let button = button(&found, spot);
            let aim = scene.find(&one("d"), button.rect.center(), None).aim.expect("an aim");
            assert_eq!(aim.target, button.target);
        }
    }

    #[test]
    fn the_mark_is_the_box_the_panel_gets() {
        let scene = Scene::new(full(), 1200.0, 800.0);
        let inside = scene.body("c").center();
        let targets: Vec<Button> = scene.find(&one("d"), inside, None).buttons;
        for button in targets {
            let aim = scene.find(&one("d"), button.rect.center(), None).aim.expect("an aim");
            let next = dropped(&scene.layout, &one("d"), &aim.target, &METRICS).expect("a change");
            let after = Scene::new(next, 1200.0, 800.0);
            assert_eq!(aim.mark, Some(after.group("d")), "{:?}", aim.what);
        }
    }

    #[test]
    fn a_dock_shown_as_a_rail_is_marked_on_the_rail() {
        let mut scene = Scene::new(full(), 900.0, 700.0);
        scene.collapsed = vec![DockSide::Right];
        scene.arranged = arrange(&full().collapsed(&scene.collapsed), Size::new(900.0, 700.0), &METRICS);
        let rail = scene.arranged.rails.iter().find(|(side, _)| *side == DockSide::Right).expect("a rail").1;
        let inside = scene.body("c").center();
        let border = button(&scene.find(&one("d"), inside, None), Spot::Border(DockSide::Right)).clone();
        let aim = scene.find(&one("d"), border.rect.center(), None).aim.expect("an aim");
        assert_eq!(aim.target, DockDrop::Outer(DockSide::Right));
        assert_eq!(aim.mark, Some(rail));
    }

    #[test]
    fn a_dock_that_is_open_grows_up_to_its_limit_when_lined() {
        let layout = full().left(DockNode::tabs(["d"]), 480.0);
        let next = dropped(&layout, &one("c"), &DockDrop::Outer(DockSide::Left), &METRICS).expect("a change");
        assert_eq!(next.size(DockSide::Left), 500.0);
        let over = full().left(DockNode::tabs(["d"]), 900.0);
        let next = dropped(&over, &one("c"), &DockDrop::Outer(DockSide::Left), &METRICS).expect("a change");
        assert_eq!(next.size(DockSide::Left), 900.0, "a size past the limit is left as it was");
    }

    #[test]
    fn the_cross_stays_clear_of_the_border_buttons() {
        // Alone in the area, the only group has its middle between all the border buttons.
        for (width, height) in [(1200.0, 800.0), (520.0, 400.0), (360.0, 420.0)] {
            let layout = DockLayout::new()
                .center(DockNode::tabs(["a"]))
                .left(DockNode::vertical([DockNode::tabs(["d"]), DockNode::tabs(["g"])]), 150.0);
            let scene = Scene::new(layout, width, height);
            for id in ["a", "d", "g"] {
                let found = scene.find(&one("a"), scene.body(id).center(), None);
                let (borders, cross): (Vec<_>, Vec<_>) =
                    found.buttons.iter().partition(|b| matches!(b.spot, Spot::Border(_)));
                for button in &cross {
                    assert!(scene.group(id).contains(button.rect.center()), "inside its group");
                    for border in &borders {
                        let apart = button.rect.inflate(CLEAR - 1.0).intersect(&border.rect);
                        assert!(apart.is_empty(), "{width}×{height} {id}: {button:?} and {border:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_small_group_gets_small_buttons() {
        let scene = Scene::new(full().bottom(DockNode::tabs(["f"]), 110.0), 1200.0, 800.0);
        let found = scene.find(&one("d"), scene.body("f").center(), None);
        assert_eq!(button(&found, Spot::Middle).rect.width(), SMALL_BUTTON);
    }

    #[test]
    fn a_button_holds_the_pointer_a_little_past_itself() {
        let scene = Scene::new(full(), 1200.0, 800.0);
        let inside = scene.body("c").center();
        let left = button(&scene.find(&one("d"), inside, None), Spot::Edge(DockEdge::Left)).clone();
        let on = scene.find(&one("d"), left.rect.center(), None).aim.expect("on it");
        let past = Point::new(left.rect.x() - 5.0, left.rect.center().y);
        assert_eq!(scene.find(&one("d"), past, None).aim, None);
        assert_eq!(scene.find(&one("d"), past, Some(&on)).aim, Some(on.clone()));
        let away = Point::new(left.rect.x() - 8.0, left.rect.center().y);
        assert_eq!(scene.find(&one("d"), away, Some(&on)).aim, None);
    }

    #[test]
    fn the_tabs_take_it_in_the_gap_of_its_middle() {
        let scene = Scene::new(full(), 1200.0, 800.0);
        let strip = scene.group("a");
        let at = |x: f32| {
            scene.find(&one("d"), Point::new(strip.x() + x, strip.y() + 10.0), None).aim.expect("aim")
        };
        assert_eq!(at(10.0).target, DockDrop::Tab { beside: "a".into(), at: 0 });
        assert_eq!(at(70.0).target, DockDrop::Tab { beside: "a".into(), at: 1 });
        assert_eq!(at(200.0).target, DockDrop::Tab { beside: "a".into(), at: 2 });
        // The dock it leaves closes, and the mark is the room the group has after that.
        let mark = at(200.0).mark.expect("a mark");
        assert_eq!((mark.x(), mark.y()), (0.0, 0.0));
        assert!(mark.width() > strip.width());
        // Its own tabs: no buttons, no mark, and the gap counts the tab itself.
        let found = scene.find(&one("a"), Point::new(strip.x() + 120.0, strip.y() + 10.0), None);
        let aim = found.aim.expect("aim");
        assert_eq!((aim.what, aim.mark, found.buttons.len()), (What::Reorder, None, 0));
        assert_eq!(aim.target, DockDrop::Tab { beside: "b".into(), at: 2 });
    }

    #[test]
    fn a_bar_takes_it_between_what_it_divides() {
        let scene = Scene::new(full(), 1200.0, 800.0);
        let bar = |kind: &dyn Fn(&BarKind) -> bool| {
            scene.arranged.bars.iter().find(|bar| kind(&bar.kind)).expect("a bar").rect
        };
        // Away from the middle, where a border button may lie.
        let on = |rect: Rect| Point::new(rect.center().x, rect.y() + 90.0);
        let split = bar(&|kind| matches!(kind, BarKind::Split { .. }));
        let aim = scene.find(&one("e"), on(split), None).aim.expect("aim");
        assert_eq!(aim.target, DockDrop::Between { first: "a".into(), second: "c".into() });
        let dock = bar(&|kind| *kind == BarKind::Dock(DockSide::Left));
        let aim = scene.find(&one("e"), on(dock), None).aim.expect("aim");
        assert_eq!(aim.target, DockDrop::Inner(DockSide::Left));
        assert_eq!(scene.find(&one("d"), on(dock), None).aim, None, "alone in the dock nothing would change");
    }

    #[test]
    fn a_place_that_refuses_it_says_why_and_stays() {
        let mut scene = Scene::new(full(), 1200.0, 800.0);
        scene.refuses = Some(DockSide::Center);
        let found = scene.find(&one("d"), scene.body("c").center(), None);
        assert_eq!(button(&found, Spot::Middle).refused.as_deref(), Some("no"));
        let aim = found.aim.expect("on the middle");
        assert_eq!((aim.refused.as_deref(), aim.mark), (Some("no"), Some(scene.group("c"))));
    }

    #[test]
    fn a_window_over_the_area_takes_tabs_only_and_never_itself() {
        let mut layout = full();
        assert!(layout.float("c", Rect::new(400.0, 200.0, 300.0, 240.0)));
        let scene = Scene::new(layout, 1200.0, 800.0);
        let inside = scene.body("c").center();
        let found = scene.find(&one("d"), inside, None);
        let cross = found.buttons.iter().filter(|b| !matches!(b.spot, Spot::Border(_))).count();
        assert_eq!(cross, 1, "{:?}", found.buttons);
        let aim = found.aim.expect("on the middle");
        assert_eq!(aim.mark, Some(scene.group("c")));
        // Held, it is not under the pointer: what is below it is.
        let own = Held { window: true, ..one("c") };
        let found = scene.find(&own, inside, None);
        assert!(matches!(&button(&found, Spot::Middle).what, What::Join(id) if id == "a"), "{found:?}");
    }

    #[test]
    fn without_floating_the_edges_split_and_the_rest_joins() {
        let mut scene = Scene::new(full(), 1200.0, 800.0);
        scene.floats = false;
        let body = scene.body("c");
        let at = |x: f32, y: f32| {
            let at = Point::new(body.x() + x * body.width(), body.y() + y * body.height());
            scene.find(&one("d"), at, None).aim.expect("aim").what
        };
        assert_eq!(at(0.1, 0.3), What::Split(DockEdge::Left));
        assert_eq!(at(0.9, 0.3), What::Split(DockEdge::Right));
        assert_eq!(at(0.3, 0.1), What::Split(DockEdge::Top));
        assert_eq!(at(0.3, 0.95), What::Split(DockEdge::Bottom));
        assert_eq!(at(0.3, 0.4), What::Join("c".into()));
    }

    #[test]
    fn the_border_itself_counts_as_its_button_and_an_empty_center_has_one() {
        let layout = DockLayout::new().left(DockNode::tabs(["a", "b"]), 200.0);
        let scene = Scene::new(layout, 800.0, 600.0);
        let aim = scene.find(&one("a"), Point::new(797.0, 80.0), None).aim.expect("aim");
        assert_eq!(aim.target, DockDrop::Outer(DockSide::Right));
        let middle = scene.arranged.center.center();
        let aim = scene.find(&one("a"), middle, None).aim.expect("aim");
        assert_eq!((aim.target, aim.what), (DockDrop::Side(DockSide::Center), What::Center));
        assert_eq!(aim.mark, Some(scene.arranged.center));
    }
}
