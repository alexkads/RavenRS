//! The arrangement of a [`DockArea`](crate::DockArea), with no drawing: which panel is where, what
//! happens as they move, and the text it is saved as.

use std::collections::HashSet;
use std::fmt;

use ravenrs_core::Rect;
use ravenrs_layout::Axis;
use serde::{Deserialize, Serialize};

pub use crate::dock_side::DockSide;
use crate::reorder;

/// The version of the saved text this build writes, and the newest it reads.
const FORMAT_VERSION: u64 = 5;
/// How far the shares of a split may stray from a sum of one before they are put right. Saved
/// shares land within it, so reading a text and writing it again gives the same text.
const SHARES_SUM_TOLERANCE: f32 = 1e-3;

/// A side of a group of tabs, where a split opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum DockEdge {
    /// To its left.
    Left,
    /// To its right.
    Right,
    /// Above it.
    Top,
    /// Below it.
    Bottom,
}

/// Where a panel is sent by [`DockLayout::move_panel`]. Places are named by a panel that is there,
/// since the id of a panel is what stays the same as the tree changes around it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum DockDrop {
    /// Into the group of `beside`, in the gap `at`: 0 is before its first tab, and anything past
    /// the end is after its last.
    Tab {
        /// A panel of the group.
        beside: String,
        /// The gap among its tabs.
        at: usize,
    },
    /// A group of its own, opened on one side of the group of `beside`.
    Split {
        /// A panel of the group to split.
        beside: String,
        /// The side the new group opens on.
        edge: DockEdge,
    },
    /// Into a place as a whole: its first group, or a new one if it holds nothing.
    Side(DockSide),
    /// A group of its own between two neighbors of a split, where the bar that divides them is.
    /// The others give way in the same proportion, and the new one takes an even part.
    Between {
        /// A panel of the part before the bar.
        first: String,
        /// A panel of the part after the bar.
        second: String,
    },
    /// A group of its own all along a dock, against the border of the area. A dock that holds
    /// something grows to make room for it.
    Outer(DockSide),
    /// A group of its own all along a dock, against the center. A dock that holds something grows
    /// to make room for it.
    Inner(DockSide),
}

/// What a person is about to change in a [`DockArea`](crate::DockArea), as its
/// [`on_change`](crate::DockArea::on_change) is told. Panels are named by id.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum DockChange {
    /// A panel comes to the front of its group.
    Activate {
        /// The panel.
        panel: String,
    },
    /// A panel goes elsewhere: to another group, to another gap among the tabs of its own, to a
    /// group of its own beside one, or to a place. A drag asks once, when it is let go.
    Move {
        /// The panel.
        panel: String,
        /// Where it goes.
        to: DockDrop,
    },
    /// A panel closes, and can come back from the menus.
    Close {
        /// The panel.
        panel: String,
    },
    /// A closed panel comes back where it was.
    Reopen {
        /// The panel.
        panel: String,
    },
    /// A bar was let go after changing the size of a place or of the parts on each side of it.
    /// A drag of the bar is asked once, when it ends; each key that moves it is asked by itself.
    Resize {
        /// The place the bar is in.
        side: DockSide,
    },
    /// A panel of a dock hides at the edge of that dock, a tab on its rail.
    AutoHide {
        /// The panel.
        panel: String,
    },
    /// A hidden panel goes back in its dock.
    Pin {
        /// The panel.
        panel: String,
    },
    /// A panel lifts out of the tree, off its rail or out of another window, to float over the area.
    Float {
        /// The panel.
        panel: String,
    },
    /// A panel, with those in the same floating window if it is in one, opens in a window of the
    /// system, which can go to another monitor.
    OpenWindow {
        /// The panel.
        panel: String,
    },
    /// A floating panel goes back into the tree, or into another window. A window dragged by its
    /// bar takes all its panels, and this names the one that shows.
    Dock {
        /// The panel.
        panel: String,
        /// Where it goes.
        to: DockDrop,
    },
    /// A floating panel moves or changes size, asked once when the pointer lets it go, or for each
    /// key that moves it.
    Place {
        /// The panel.
        panel: String,
    },
    /// A dock collapses to its strip, or comes back from it.
    Collapse {
        /// The dock.
        side: DockSide,
        /// Whether it shows after the change.
        open: bool,
    },
    /// Everything goes back to the arrangement given to
    /// [`default_layout`](crate::DockArea::default_layout).
    Restore,
}

/// A part of the tree: tabs, or parts side by side or stacked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum DockNode {
    /// A group of panels, of which one shows.
    Tabs {
        /// The ids, in the order of the tabs.
        panels: Vec<String>,
        /// Which of them shows.
        #[serde(default)]
        active: usize,
    },
    /// Parts along an axis.
    Split {
        /// `Horizontal` puts them side by side, and `Vertical` stacks them.
        #[serde(with = "axis_name")]
        axis: Axis,
        /// The parts, in order.
        children: Vec<DockChild>,
    },
}

/// A part of a split and how much of it it takes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct DockChild {
    /// Its part of the room, as a fraction: the parts of a split add up to one.
    pub share: f32,
    /// What is there.
    pub node: DockNode,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl DockNode {
    /// A group of these panels, with the first one showing.
    pub fn tabs<S: Into<String>>(panels: impl IntoIterator<Item = S>) -> Self {
        Self::Tabs { panels: panels.into_iter().map(Into::into).collect(), active: 0 }
    }

    /// These parts side by side, in equal shares.
    pub fn horizontal(children: impl IntoIterator<Item = DockNode>) -> Self {
        Self::split(Axis::Horizontal, children)
    }

    /// These parts stacked, in equal shares.
    pub fn vertical(children: impl IntoIterator<Item = DockNode>) -> Self {
        Self::split(Axis::Vertical, children)
    }

    fn split(axis: Axis, children: impl IntoIterator<Item = DockNode>) -> Self {
        let nodes: Vec<DockNode> = children.into_iter().collect();
        let share = 1.0 / nodes.len().max(1) as f32;
        Self::Split { axis, children: nodes.into_iter().map(|node| DockChild { share, node }).collect() }
    }

    /// The group under this node that has this panel.
    fn group_of(&mut self, id: &str) -> Option<(&mut Vec<String>, &mut usize)> {
        match self {
            Self::Tabs { panels, active } => {
                if panels.iter().any(|panel| panel == id) {
                    Some((panels, active))
                } else {
                    None
                }
            }
            Self::Split { children, .. } => children.iter_mut().find_map(|c| c.node.group_of(id)),
        }
    }

    /// Whether this panel is what its group shows, if the panel is under this node.
    fn shows(&self, id: &str) -> Option<bool> {
        match self {
            Self::Tabs { panels, active } => {
                panels.iter().any(|panel| panel == id).then(|| panels.get(*active).is_some_and(|p| p == id))
            }
            Self::Split { children, .. } => children.iter().find_map(|c| c.node.shows(id)),
        }
    }

    fn holds(&self, id: &str) -> bool {
        match self {
            Self::Tabs { panels, .. } => panels.iter().any(|panel| panel == id),
            Self::Split { children, .. } => children.iter().any(|c| c.node.holds(id)),
        }
    }

    /// The group under this node that has this panel, to read.
    fn part_of(&self, id: &str) -> Option<&Self> {
        match self {
            Self::Tabs { .. } => self.holds(id).then_some(self),
            Self::Split { children, .. } => children.iter().find_map(|c| c.node.part_of(id)),
        }
    }

    fn first_group(&mut self) -> Option<(&mut Vec<String>, &mut usize)> {
        match self {
            Self::Tabs { panels, active } => Some((panels, active)),
            Self::Split { children, .. } => children.first_mut().and_then(|c| c.node.first_group()),
        }
    }

    fn collect_ids<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Self::Tabs { panels, .. } => out.extend(panels.iter().map(String::as_str)),
            Self::Split { children, .. } => children.iter().for_each(|c| c.node.collect_ids(out)),
        }
    }

    /// Takes the panel out, and says who stayed in its group. It can leave a group empty.
    fn remove(&mut self, id: &str) -> Option<Option<String>> {
        match self {
            Self::Tabs { panels, active } => {
                let at = panels.iter().position(|panel| panel == id)?;
                panels.remove(at);
                // The tab showing goes on showing, and a closed one gives way to its neighbor.
                if at < *active {
                    *active -= 1;
                }
                *active = (*active).min(panels.len().saturating_sub(1));
                Some(panels.first().cloned())
            }
            Self::Split { children, .. } => children.iter_mut().find_map(|c| c.node.remove(id)),
        }
    }

    /// Opens `new` on the edge of the group of `beside`.
    fn split_group(&mut self, beside: &str, new: &DockNode, edge: DockEdge) -> bool {
        match self {
            Self::Tabs { panels, .. } if panels.iter().any(|panel| panel == beside) => {
                let axis = match edge {
                    DockEdge::Left | DockEdge::Right => Axis::Horizontal,
                    DockEdge::Top | DockEdge::Bottom => Axis::Vertical,
                };
                let old = std::mem::replace(self, Self::tabs(Vec::<String>::new()));
                let new = new.clone();
                let pair = match edge {
                    DockEdge::Left | DockEdge::Top => [new, old],
                    DockEdge::Right | DockEdge::Bottom => [old, new],
                };
                *self = Self::split(axis, pair);
                true
            }
            Self::Tabs { .. } => false,
            Self::Split { children, .. } => {
                children.iter_mut().any(|c| c.node.split_group(beside, new, edge))
            }
        }
    }

    /// Puts `new` between the neighbors that hold these two panels.
    fn insert_between(&mut self, first: &str, second: &str, new: &DockNode) -> bool {
        let Self::Split { children, .. } = self else { return false };
        let at = children.iter().position(|c| c.node.holds(first));
        let next = children.iter().position(|c| c.node.holds(second));
        let (Some(at), Some(next)) = (at, next) else { return false };
        if at == next {
            return children[at].node.insert_between(first, second, new);
        }
        if next != at + 1 {
            return false;
        }
        let count = children.len() as f32 + 1.0;
        children.iter_mut().for_each(|c| c.share *= (count - 1.0) / count);
        children.insert(next, DockChild { share: 1.0 / count, node: new.clone() });
        true
    }

    /// The panel that shows first under this node.
    pub(super) fn front(&self) -> Option<&str> {
        match self {
            Self::Tabs { panels, active } => panels.get(*active).or(panels.first()).map(String::as_str),
            Self::Split { children, .. } => children.iter().find_map(|c| c.node.front()),
        }
    }

    /// Whether both put the same panels in the same parts, whatever the shares.
    fn same_shape(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Tabs { panels: a, .. }, Self::Tabs { panels: b, .. }) => a == b,
            (Self::Split { axis: a, children: x }, Self::Split { axis: b, children: y }) => {
                a == b && x.len() == y.len() && x.iter().zip(y).all(|(x, y)| x.node.same_shape(&y.node))
            }
            _ => false,
        }
    }

    /// The split at `path`, each step an index among the children.
    fn split_at(&mut self, path: &[usize]) -> Option<&mut Vec<DockChild>> {
        let Self::Split { children, .. } = self else { return None };
        match path.split_first() {
            None => Some(children),
            Some((first, rest)) => children.get_mut(*first)?.node.split_at(rest),
        }
    }
}

/// Puts a node in its simplest form: panels seen once, no empty group, no split of one part or
/// inside another along the same axis, and shares that add up to one.
fn tidied(node: DockNode, seen: &mut HashSet<String>) -> Option<DockNode> {
    match node {
        DockNode::Tabs { panels, active } => {
            let shown = panels.get(active).cloned();
            let mut kept = Vec::with_capacity(panels.len());
            for panel in panels {
                if seen.insert(panel.clone()) {
                    kept.push(panel);
                }
            }
            if kept.is_empty() {
                return None;
            }
            let active = shown
                .and_then(|shown| kept.iter().position(|panel| *panel == shown))
                .unwrap_or_else(|| active.min(kept.len() - 1));
            Some(DockNode::Tabs { panels: kept, active })
        }
        DockNode::Split { axis, children } => {
            let mut flat: Vec<DockChild> = Vec::with_capacity(children.len());
            let valid = children.iter().filter(|c| c.share.is_finite() && c.share > 0.0).count().max(1);
            // A share that makes no sense becomes an even one, and what is lost stays in the sum.
            let fallback = 1.0 / valid as f32;
            for child in children {
                let share = if child.share.is_finite() && child.share > 0.0 { child.share } else { fallback };
                let Some(node) = tidied(child.node, seen) else { continue };
                match node {
                    DockNode::Split { axis: inner, children: grand } if inner == axis => {
                        flat.extend(
                            grand.into_iter().map(|g| DockChild { share: g.share * share, node: g.node }),
                        );
                    }
                    node => flat.push(DockChild { share, node }),
                }
            }
            match flat.len() {
                0 => None,
                1 => flat.pop().map(|only| only.node),
                _ => {
                    let sum: f32 = flat.iter().map(|c| c.share).sum();
                    if (sum - 1.0).abs() > SHARES_SUM_TOLERANCE {
                        flat.iter_mut().for_each(|c| c.share /= sum);
                    }
                    Some(DockNode::Split { axis, children: flat })
                }
            }
        }
    }
}

mod axis_name {
    use ravenrs_layout::Axis;
    use serde::{Deserialize, Deserializer, Serializer, de};

    pub(super) fn serialize<S: Serializer>(axis: &Axis, out: S) -> Result<S::Ok, S::Error> {
        out.serialize_str(if *axis == Axis::Vertical { "vertical" } else { "horizontal" })
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(input: D) -> Result<Axis, D::Error> {
        match String::deserialize(input)?.as_str() {
            "horizontal" => Ok(Axis::Horizontal),
            "vertical" => Ok(Axis::Vertical),
            other => Err(de::Error::custom(format!("no axis called {other}"))),
        }
    }
}

/// A box with numbers only, and no size below zero.
fn sound(rect: [f32; 4]) -> [f32; 4] {
    let [x, y, width, height] = rect.map(|value| if value.is_finite() { value } else { 0.0 });
    [x, y, width.max(0.0), height.max(0.0)]
}

/// A dock: what is there, its size in logical pixels, and whether it shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Region {
    #[serde(default)]
    node: Option<DockNode>,
    size: f32,
    #[serde(default = "shown")]
    open: bool,
}

fn shown() -> bool {
    true
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Region {
    fn new(size: f32) -> Self {
        Self { node: None, size, open: true }
    }
}

fn left() -> Region {
    Region::new(260.0)
}

fn right() -> Region {
    Region::new(280.0)
}

fn bottom() -> Region {
    Region::new(200.0)
}

fn top() -> Region {
    Region::new(120.0)
}

/// A panel out of the tree, with where to bring it back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Closed {
    panel: String,
    place: DockSide,
    /// Who stayed in its group as it closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    with: Option<String>,
}

/// A panel hidden at the edge of a dock: a tab on the rail there, opening over the rest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Hidden {
    panel: String,
    side: DockSide,
    /// How wide (or tall, at the top and the bottom) it opens.
    size: f32,
    /// Who stayed in its group as it went, to go back beside when pinned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    with: Option<String>,
}

/// Where a floating panel came from, to go back to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Home {
    panel: String,
    side: DockSide,
    /// Who stayed in its group as it went, to go back beside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    with: Option<String>,
}

/// Panels out of the tree, in a window over the area or on the screen. A window is named by any
/// panel of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "SavedFloating")]
struct Floating {
    /// What stays the same while panels come and go.
    id: u32,
    node: DockNode,
    /// Its box, relative to the area: `[x, y, width, height]`.
    rect: [f32; 4],
    /// Its box on the screen while it is a window of the system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    screen: Option<[f32; 4]>,
    /// One for each of its panels.
    homes: Vec<Home>,
}

/// What is read: a version before the fifth had one panel in each window.
#[derive(Deserialize)]
struct SavedFloating {
    #[serde(default)]
    id: u32,
    #[serde(default)]
    node: Option<DockNode>,
    rect: [f32; 4],
    #[serde(default)]
    screen: Option<[f32; 4]>,
    #[serde(default)]
    homes: Vec<Home>,
    #[serde(default)]
    panel: Option<String>,
    #[serde(default)]
    side: Option<DockSide>,
    #[serde(default)]
    with: Option<String>,
}

impl From<SavedFloating> for Floating {
    fn from(saved: SavedFloating) -> Self {
        let mut homes = saved.homes;
        if let (Some(panel), Some(side)) = (&saved.panel, saved.side) {
            homes.push(Home { panel: panel.clone(), side, with: saved.with });
        }
        // An empty group goes as the rest is tidied.
        let node = saved.node.unwrap_or_else(|| DockNode::tabs(saved.panel));
        Self { id: saved.id, node, rect: saved.rect, screen: saved.screen, homes }
    }
}

/// Which tree of an arrangement: a place of the area, or a window out of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[doc(hidden)]
pub enum Tree {
    Side(DockSide),
    Window(u32),
}

/// The arrangement of a [`DockArea`](crate::DockArea): which panel is where, the sizes, and what
/// is collapsed, hidden at an edge, floating or closed. It holds ids only, so it can be kept in a `State`, compared and saved;
/// what a panel shows comes from the app, by id, each time it is drawn.
///
/// ```
/// use ravenrs_widgets::{DockDrop, DockLayout, DockNode, DockSide};
///
/// let mut layout = DockLayout::new()
///     .center(DockNode::tabs(["photo"]))
///     .left(DockNode::tabs(["folders", "search"]), 240.0);
/// layout.move_panel("search", DockDrop::Side(DockSide::Center));
/// assert_eq!(layout.side_of("search"), Some(DockSide::Center));
///
/// let saved = layout.to_text();
/// assert_eq!(DockLayout::parse(&saved), Ok(layout));
/// assert!(DockLayout::parse("not a layout").is_err());
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct DockLayout {
    #[serde(default)]
    center: Option<DockNode>,
    #[serde(default = "left")]
    left: Region,
    #[serde(default = "right")]
    right: Region,
    #[serde(default = "bottom")]
    bottom: Region,
    #[serde(default = "top")]
    top: Region,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    auto_hidden: Vec<Hidden>,
    /// Back to front.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    floating: Vec<Floating>,
    #[serde(default)]
    closed: Vec<Closed>,
}

impl Default for DockLayout {
    fn default() -> Self {
        Self::new()
    }
}

/// Why a saved text could not be read. Nothing was changed; the app goes on with the arrangement
/// it has, or the one it starts from.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum DockLayoutError {
    /// It is not well-formed text in the format.
    Syntax {
        /// The line of the problem, from one.
        line: usize,
        /// The column of the problem, from one.
        column: usize,
        /// What was wrong.
        message: String,
    },
    /// It is well-formed, but says nothing of being an arrangement: it has no version.
    NotALayout,
    /// It was saved by a newer build, in a version this one cannot read.
    UnsupportedVersion(u64),
    /// It has the version, but a part of it is not what the version says.
    Invalid(String),
}

impl fmt::Display for DockLayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax { line, column, message } => {
                write!(f, "the dock layout cannot be read at line {line}, column {column}: {message}")
            }
            Self::NotALayout => f.write_str("this text is not a dock layout: it has no version"),
            Self::UnsupportedVersion(version) => write!(
                f,
                "this dock layout has version {version}, and this build reads up to {FORMAT_VERSION}"
            ),
            Self::Invalid(message) => write!(f, "this dock layout is invalid: {message}"),
        }
    }
}

impl std::error::Error for DockLayoutError {}

#[derive(Serialize)]
struct Saved<'a> {
    version: u64,
    #[serde(flatten)]
    layout: &'a DockLayout,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl DockLayout {
    /// Nothing anywhere yet, with the docks at their usual sizes.
    pub fn new() -> Self {
        Self {
            center: None,
            left: left(),
            right: right(),
            bottom: bottom(),
            top: top(),
            auto_hidden: Vec::new(),
            floating: Vec::new(),
            closed: Vec::new(),
        }
    }

    /// Puts this in the center.
    pub fn center(mut self, node: DockNode) -> Self {
        self.center = Some(node);
        self.tidy();
        self
    }

    /// Puts this in the left dock, `size` logical pixels wide.
    pub fn left(self, node: DockNode, size: f32) -> Self {
        self.dock(DockSide::Left, node, size)
    }

    /// Puts this in the right dock, `size` logical pixels wide.
    pub fn right(self, node: DockNode, size: f32) -> Self {
        self.dock(DockSide::Right, node, size)
    }

    /// Puts this in the bottom dock, `size` logical pixels tall.
    pub fn bottom(self, node: DockNode, size: f32) -> Self {
        self.dock(DockSide::Bottom, node, size)
    }

    /// Puts this in the top dock, between the columns above the center, `size` logical pixels
    /// tall.
    pub fn top(self, node: DockNode, size: f32) -> Self {
        self.dock(DockSide::Top, node, size)
    }

    /// Starts with these panels closed, ready to be reopened in `place`.
    pub fn closed<S: Into<String>>(mut self, panels: impl IntoIterator<Item = S>, place: DockSide) -> Self {
        for panel in panels {
            self.closed.push(Closed { panel: panel.into(), place, with: None });
        }
        self.tidy();
        self
    }

    fn dock(mut self, side: DockSide, node: DockNode, size: f32) -> Self {
        if let Some(region) = self.region_mut(side) {
            region.node = Some(node);
        }
        self.set_size(side, size);
        self.tidy();
        self
    }

    fn region(&self, side: DockSide) -> Option<&Region> {
        match side {
            DockSide::Left => Some(&self.left),
            DockSide::Right => Some(&self.right),
            DockSide::Bottom => Some(&self.bottom),
            DockSide::Top => Some(&self.top),
            DockSide::Center => None,
            // The base may add more.
            _ => None,
        }
    }

    fn region_mut(&mut self, side: DockSide) -> Option<&mut Region> {
        match side {
            DockSide::Left => Some(&mut self.left),
            DockSide::Right => Some(&mut self.right),
            DockSide::Bottom => Some(&mut self.bottom),
            DockSide::Top => Some(&mut self.top),
            DockSide::Center => None,
            // The base may add more.
            _ => None,
        }
    }

    /// What is in this place.
    pub fn node(&self, side: DockSide) -> Option<&DockNode> {
        match side {
            DockSide::Center => self.center.as_ref(),
            dock => self.region(dock).and_then(|region| region.node.as_ref()),
        }
    }

    fn node_mut(&mut self, side: DockSide) -> Option<&mut DockNode> {
        match side {
            DockSide::Center => self.center.as_mut(),
            dock => self.region_mut(dock).and_then(|region| region.node.as_mut()),
        }
    }

    /// The size of a dock in logical pixels, kept while it is collapsed. The center has none.
    pub fn size(&self, side: DockSide) -> f32 {
        self.region(side).map_or(0.0, |region| region.size)
    }

    /// Sets the size of a dock. A size that is no number is ignored.
    pub fn set_size(&mut self, side: DockSide, size: f32) {
        if size.is_finite()
            && let Some(region) = self.region_mut(side)
        {
            region.size = size.max(0.0);
        }
    }

    /// The size a dock has before anyone sets another, in logical pixels. The center has none.
    pub fn usual_size(side: DockSide) -> f32 {
        Self::new().size(side)
    }

    /// Whether a dock shows; the center always does.
    pub fn is_open(&self, side: DockSide) -> bool {
        self.region(side).is_none_or(|region| region.open)
    }

    /// Shows or collapses a dock. It keeps its size and its panels for when it comes back.
    pub fn set_open(&mut self, side: DockSide, open: bool) {
        if let Some(region) = self.region_mut(side) {
            region.open = open;
        }
    }

    /// Whether a panel is in the tree, whether or not it is what shows.
    pub fn contains(&self, id: &str) -> bool {
        self.side_of(id).is_some()
    }

    /// The place a panel is in, if it is not closed.
    pub fn side_of(&self, id: &str) -> Option<DockSide> {
        DockSide::ALL.into_iter().find(|side| self.node(*side).is_some_and(|node| node.holds(id)))
    }

    /// The ids in the tree, center first.
    pub fn panels(&self) -> Vec<&str> {
        let mut out = Vec::new();
        for side in DockSide::ALL {
            if let Some(node) = self.node(side) {
                node.collect_ids(&mut out);
            }
        }
        out
    }

    /// The ids closed, in the order they closed.
    pub fn closed_panels(&self) -> Vec<&str> {
        self.closed.iter().map(|closed| closed.panel.as_str()).collect()
    }

    /// Whether this panel is the one its group shows.
    pub fn is_active(&self, id: &str) -> bool {
        self.tree_of(id).and_then(|tree| self.tree(tree)).and_then(|node| node.shows(id)) == Some(true)
    }

    /// The tree a panel is in, if it is in the area or in a window.
    pub(super) fn tree_of(&self, id: &str) -> Option<Tree> {
        self.side_of(id).map(Tree::Side).or_else(|| self.window_of(id).map(|window| Tree::Window(window.id)))
    }

    pub(super) fn tree(&self, tree: Tree) -> Option<&DockNode> {
        match tree {
            Tree::Side(side) => self.node(side),
            Tree::Window(id) => {
                self.floating.iter().find(|window| window.id == id).map(|window| &window.node)
            }
        }
    }

    fn tree_mut(&mut self, tree: Tree) -> Option<&mut DockNode> {
        match tree {
            Tree::Side(side) => self.node_mut(side),
            Tree::Window(id) => {
                self.floating.iter_mut().find(|window| window.id == id).map(|window| &mut window.node)
            }
        }
    }

    /// Whether both have the same panels in the same parts of the same places, whatever the sizes
    /// and what shows. Windows compare by what is in them, not by which is in front.
    pub(super) fn same_shape(&self, other: &Self) -> bool {
        let same = |a: Option<&DockNode>, b: Option<&DockNode>| match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same_shape(b),
            _ => false,
        };
        DockSide::ALL.into_iter().all(|side| same(self.node(side), other.node(side)))
            && self.floating.len() == other.floating.len()
            && self.floating.iter().all(|window| {
                other.floating.iter().any(|w| window.node.same_shape(&w.node) && window.screen == w.screen)
            })
            && DockSide::DOCKS
                .into_iter()
                .all(|side| self.auto_hidden_panels(side).len() == other.auto_hidden_panels(side).len())
            && self.closed.len() == other.closed.len()
    }

    fn group_of(&mut self, id: &str) -> Option<(&mut Vec<String>, &mut usize)> {
        let tree = self.tree_of(id)?;
        self.tree_mut(tree)?.group_of(id)
    }

    /// Brings a panel to the front of its group, and shows its dock if that was collapsed. One in
    /// a window out of the area brings the window to the front too. It says whether the panel is
    /// there at all; for one that was closed, see [`Self::reopen`].
    pub fn activate(&mut self, id: &str) -> bool {
        let Some(tree) = self.tree_of(id) else { return false };
        if let Some((panels, active)) = self.group_of(id) {
            *active = panels.iter().position(|panel| panel == id).unwrap_or(*active);
        }
        match tree {
            Tree::Side(side) => self.set_open(side, true),
            Tree::Window(_) => {
                self.bring_to_front(id);
            }
        }
        true
    }

    /// Closes a panel, remembering where it was for [`Self::reopen`]. A group left empty goes
    /// away, and a split left with one part gives way to it. The last panel can close too: an
    /// arrangement with nothing open is still valid.
    pub fn close(&mut self, id: &str) -> bool {
        if self.closed.iter().any(|closed| closed.panel == id) {
            return false;
        }
        let Some(Home { side: place, with, .. }) = self.lift(id) else { return false };
        self.closed.push(Closed { panel: id.to_owned(), place, with });
        self.tidy();
        true
    }

    /// Brings a closed panel back to the group it was in, or to the place if that group is gone,
    /// and shows it. It says whether there was such a panel to bring back.
    pub fn reopen(&mut self, id: &str) -> bool {
        let Some(at) = self.closed.iter().position(|closed| closed.panel == id) else { return false };
        let closed = self.closed.remove(at);
        let group = closed.with.filter(|with| self.side_of(with) == Some(closed.place));
        match group {
            Some(beside) => {
                self.insert_tab(id, &beside, usize::MAX);
            }
            None => self.insert_in(id, closed.place),
        }
        self.tidy();
        true
    }

    /// Sends a panel somewhere: into a group, beside it, between two, or into a place; a closed one
    /// reopens there. Groups of the windows out of the area are targets as any other. It says
    /// whether anything changed, which it does not if the target is gone, or the panel is already
    /// what it would become.
    pub fn move_panel(&mut self, id: &str, target: DockDrop) -> bool {
        if let DockDrop::Tab { beside, at } = &target
            && let Some((panels, active)) = self.group_of(beside)
            && let Some(from) = panels.iter().position(|panel| panel == id)
        {
            // Within the group the gaps count the tab itself, as in any strip.
            let Some(to) = reorder::landing(from, (*at).min(panels.len())) else { return false };
            let shown = panels.get(*active).cloned();
            let moved = panels.remove(from);
            panels.insert(to, moved);
            *active = shown.and_then(|s| panels.iter().position(|p| *p == s)).unwrap_or(to);
            return true;
        }
        if matches!(target, DockDrop::Side(side) if self.side_of(id) == Some(side)) {
            return false;
        }
        let Some(target) = self.without(target, &[id]) else { return false };
        let mut next = self.clone();
        let Some(home) = next.lift(id) else { return false };
        next.tidy();
        if !next.land(DockNode::tabs([id]), vec![home], target) {
            return false;
        }
        *self = next;
        true
    }

    /// Sends the whole window a floating panel is in somewhere, with all its panels: as tabs into a
    /// group, and as it is anywhere else. It says whether anything changed.
    pub fn move_window(&mut self, id: &str, target: DockDrop) -> bool {
        let Some(at) = self.floating.iter().position(|window| window.node.holds(id)) else { return false };
        let mut ids = Vec::new();
        self.floating[at].node.collect_ids(&mut ids);
        let Some(target) = self.without(target, &ids) else { return false };
        let mut next = self.clone();
        let window = next.floating.remove(at);
        if !next.land(window.node, window.homes, target) {
            return false;
        }
        *self = next;
        true
    }

    /// The same target named by panels that stay, since the ones that go may be who names it.
    /// Nothing if the target goes with them.
    fn without(&self, target: DockDrop, going: &[&str]) -> Option<DockDrop> {
        let stays = |name: &str| !going.contains(&name);
        let other = |name: String| {
            if stays(&name) {
                return Some(name);
            }
            let mut near = Vec::new();
            match self.tree(self.tree_of(&name)?)?.part_of(&name)? {
                DockNode::Tabs { panels, .. } => near.extend(panels.iter().map(String::as_str)),
                DockNode::Split { .. } => {}
            }
            near.into_iter().find(|name| stays(name)).map(str::to_owned)
        };
        Some(match target {
            DockDrop::Tab { beside, at } => DockDrop::Tab { beside: other(beside)?, at },
            DockDrop::Split { beside, edge } => DockDrop::Split { beside: other(beside)?, edge },
            DockDrop::Between { first, second } => {
                DockDrop::Between { first: other(first)?, second: other(second)? }
            }
            whole => whole,
        })
    }

    /// Takes a panel out of wherever it is, closed or not, leaving the rest to be tidied, and says
    /// the way back.
    fn lift(&mut self, id: &str) -> Option<Home> {
        let panel = id.to_owned();
        if let Some((side, with)) = self.take_out(id) {
            return Some(Home { panel, side, with });
        }
        if let Some(Hidden { panel, side, with, .. }) = self.take_hidden(id) {
            return Some(Home { panel, side, with });
        }
        if let Some(window) = self.floating.iter_mut().find(|window| window.node.holds(id)) {
            window.node.remove(id);
            let home = window.homes.iter().position(|home| home.panel == id);
            return Some(match home {
                Some(at) => window.homes.remove(at),
                None => Home { panel, side: DockSide::Center, with: None },
            });
        }
        let at = self.closed.iter().position(|closed| closed.panel == id)?;
        let Closed { panel, place, with } = self.closed.remove(at);
        Some(Home { panel, side: place, with })
    }

    /// Puts what was lifted where it goes, and tidies.
    fn land(&mut self, node: DockNode, homes: Vec<Home>, target: DockDrop) -> bool {
        let front = node.front().map(str::to_owned);
        let done = match target {
            DockDrop::Tab { beside, at } => self.insert_tabs(&node, &beside, at),
            DockDrop::Split { beside, edge } => self
                .tree_of(&beside)
                .and_then(|tree| self.tree_mut(tree))
                .is_some_and(|tree| tree.split_group(&beside, &node, edge)),
            DockDrop::Between { first, second } => self
                .tree_of(&first)
                .and_then(|tree| self.tree_mut(tree))
                .is_some_and(|tree| tree.insert_between(&first, &second, &node)),
            DockDrop::Side(side) => {
                let first = self.node(side).and_then(DockNode::front).map(str::to_owned);
                match first {
                    Some(_) => {
                        let mut ids = Vec::new();
                        node.collect_ids(&mut ids);
                        ids.into_iter().for_each(|id| self.insert_in(id, side));
                        true
                    }
                    None => self.put(side, node.clone()),
                }
            }
            DockDrop::Outer(side) => self.line(side, node, true),
            DockDrop::Inner(side) => self.line(side, node, false),
        };
        if !done {
            return false;
        }
        match front.as_ref().and_then(|front| self.tree_of(front)) {
            Some(Tree::Side(side)) => self.set_open(side, true),
            Some(Tree::Window(id)) => {
                if let Some(window) = self.floating.iter_mut().find(|window| window.id == id) {
                    window.homes.extend(homes);
                }
            }
            None => {}
        }
        if let Some((panels, active)) = front.as_ref().and_then(|front| self.group_of(front)) {
            *active = front.and_then(|f| panels.iter().position(|p| *p == f)).unwrap_or(*active);
        }
        self.tidy();
        true
    }

    /// Puts this as all there is in a place.
    fn put(&mut self, side: DockSide, node: DockNode) -> bool {
        match self.region_mut(side) {
            Some(region) => region.node = Some(node),
            None => self.center = Some(node),
        }
        true
    }

    /// Opens a part all along a dock, against the border of the area or against the center.
    fn line(&mut self, side: DockSide, node: DockNode, outer: bool) -> bool {
        let axis = match side {
            DockSide::Left | DockSide::Right => Axis::Horizontal,
            DockSide::Top | DockSide::Bottom => Axis::Vertical,
            _ => return false,
        };
        let Some(region) = self.region_mut(side) else { return false };
        let Some(old) = region.node.take() else { return self.put(side, node) };
        let added = Self::usual_size(side);
        let size = region.size + added;
        let share = (added / size).clamp(0.1, 0.5);
        region.size = size;
        let new = DockChild { share, node };
        let old = DockChild { share: 1.0 - share, node: old };
        let first = outer == matches!(side, DockSide::Left | DockSide::Top);
        region.node =
            Some(DockNode::Split { axis, children: if first { vec![new, old] } else { vec![old, new] } });
        true
    }

    /// Lifts a panel out of the tree, off its rail or out of a window it shares, into a window of
    /// its own over the area, at `rect` relative to the area, in front of the others. It remembers
    /// where it came from, for [`Self::floating_home`]. It says whether there was such a panel to
    /// lift: one already alone in its window is not.
    pub fn float(&mut self, id: &str, rect: Rect) -> bool {
        let closed = self.closed.iter().any(|closed| closed.panel == id);
        if closed
            || self
                .window_of(id)
                .is_some_and(|w| matches!(&w.node, DockNode::Tabs { panels, .. } if panels.len() == 1))
        {
            return false;
        }
        let Some(home) = self.lift(id) else { return false };
        let key = self.floating.iter().map(|window| window.id).max().unwrap_or(0).saturating_add(1);
        self.floating.push(Floating {
            id: key,
            node: DockNode::tabs([id]),
            rect: [0.0; 4],
            screen: None,
            homes: vec![home],
        });
        self.set_floating_rect(id, rect);
        self.tidy();
        true
    }

    /// Where a floating panel goes back to: the group of the panel it was with, if that is still
    /// in the same place, or else the place it came from. Give it to [`Self::move_panel`].
    pub fn floating_home(&self, id: &str) -> Option<DockDrop> {
        let home = self.window_of(id)?.homes.iter().find(|home| home.panel == id)?;
        let beside = home.with.as_ref().filter(|with| self.side_of(with) == Some(home.side));
        Some(match beside {
            Some(beside) => DockDrop::Tab { beside: beside.clone(), at: usize::MAX },
            None => DockDrop::Side(home.side),
        })
    }

    fn window_of(&self, id: &str) -> Option<&Floating> {
        self.floating.iter().find(|window| window.node.holds(id))
    }

    fn window_mut(&mut self, id: &str) -> Option<&mut Floating> {
        self.floating.iter_mut().find(|window| window.node.holds(id))
    }

    /// Whether a panel is in a window out of the area's tree: over the area, or on the screen.
    pub fn is_floating(&self, id: &str) -> bool {
        self.window_of(id).is_some()
    }

    /// The floating panels, from the window at the back to the one in front, and in the order of
    /// the tabs in each.
    pub fn floating_panels(&self) -> Vec<&str> {
        let mut out = Vec::new();
        self.floating.iter().for_each(|window| window.node.collect_ids(&mut out));
        out
    }

    /// The windows out of the tree, from the back to the front, each by the panel it shows.
    pub fn floating_windows(&self) -> Vec<&str> {
        self.floating.iter().filter_map(|window| window.node.front()).collect()
    }

    /// The windows out of the tree, from the back to the front, by what does not change as panels
    /// come and go.
    pub(super) fn window_ids(&self) -> Vec<u32> {
        self.floating.iter().map(|window| window.id).collect()
    }

    /// What is in the window a floating panel is in.
    pub fn floating_node(&self, id: &str) -> Option<&DockNode> {
        self.window_of(id).map(|window| &window.node)
    }

    /// The box of the window a floating panel is in, relative to the area.
    pub fn floating_rect(&self, id: &str) -> Option<Rect> {
        self.window_of(id).map(|window| {
            let [x, y, width, height] = window.rect;
            Rect::new(x, y, width, height)
        })
    }

    /// Moves or resizes the window a floating panel is in, in logical pixels relative to the area.
    pub fn set_floating_rect(&mut self, id: &str, rect: Rect) {
        if let Some(window) = self.window_mut(id) {
            window.rect = sound([rect.x(), rect.y(), rect.width(), rect.height()]);
        }
    }

    /// The box on the screen of the window a floating panel is in, while it is a window of the
    /// system: the position on the desktop, across its monitors, and the size in logical pixels.
    pub fn screen_rect(&self, id: &str) -> Option<Rect> {
        let [x, y, width, height] = self.window_of(id)?.screen?;
        Some(Rect::new(x, y, width, height))
    }

    /// Makes the window a floating panel is in a window of the system, at this box on the screen,
    /// or puts it back over the area. Where the platform has no windows to give, it shows over the
    /// area at its [`floating_rect`](Self::floating_rect), and the box on the screen is kept for
    /// where there are.
    pub fn set_screen_rect(&mut self, id: &str, rect: Option<Rect>) {
        if let Some(window) = self.window_mut(id) {
            window.screen = rect.map(|rect| sound([rect.x(), rect.y(), rect.width(), rect.height()]));
        }
    }

    /// Brings the window of a floating panel in front of the others, saying whether that changed
    /// anything.
    pub fn bring_to_front(&mut self, id: &str) -> bool {
        let Some(at) = self.floating.iter().position(|window| window.node.holds(id)) else { return false };
        if at + 1 == self.floating.len() {
            return false;
        }
        let window = self.floating.remove(at);
        self.floating.push(window);
        true
    }

    /// Hides a panel of a dock at the edge of that dock, where a tab on the rail opens it over the
    /// rest, as wide as the dock was. A panel of the center stays: the center has no edge. It
    /// says whether it hid.
    pub fn auto_hide(&mut self, id: &str) -> bool {
        let Some(side) = self.side_of(id).filter(|side| DockSide::DOCKS.contains(side)) else { return false };
        let size = self.size(side);
        let Some((side, with)) = self.take_out(id) else { return false };
        self.auto_hidden.push(Hidden { panel: id.to_owned(), side, size, with });
        self.tidy();
        true
    }

    /// Puts a hidden panel back in its dock, beside the panel it was with if that is still there,
    /// and shows the dock. It says whether there was such a panel.
    pub fn pin(&mut self, id: &str) -> bool {
        let Some(hidden) = self.take_hidden(id) else { return false };
        let group = hidden.with.filter(|with| self.side_of(with) == Some(hidden.side));
        match group {
            Some(beside) => {
                self.insert_tab(id, &beside, usize::MAX);
            }
            None => self.insert_in(id, hidden.side),
        }
        self.tidy();
        true
    }

    /// Whether a panel is hidden at the edge of a dock.
    pub fn is_auto_hidden(&self, id: &str) -> bool {
        self.auto_hidden.iter().any(|hidden| hidden.panel == id)
    }

    /// The panels hidden at the edge of a dock, in the order they went.
    pub fn auto_hidden_panels(&self, side: DockSide) -> Vec<&str> {
        self.auto_hidden
            .iter()
            .filter(|hidden| hidden.side == side)
            .map(|hidden| hidden.panel.as_str())
            .collect()
    }

    /// The dock a hidden panel is at the edge of.
    pub fn auto_hidden_side(&self, id: &str) -> Option<DockSide> {
        self.auto_hidden.iter().find(|hidden| hidden.panel == id).map(|hidden| hidden.side)
    }

    /// How wide (or tall) a hidden panel opens.
    pub fn auto_hidden_size(&self, id: &str) -> Option<f32> {
        self.auto_hidden.iter().find(|hidden| hidden.panel == id).map(|hidden| hidden.size)
    }

    /// Sets how wide (or tall) a hidden panel opens, in logical pixels.
    pub fn set_auto_hidden_size(&mut self, id: &str, size: f32) {
        if let Some(hidden) = self.auto_hidden.iter_mut().find(|hidden| hidden.panel == id) {
            hidden.size = if size.is_finite() { size.max(0.0) } else { 0.0 };
        }
    }

    /// The same arrangement with all that is in these docks hidden at their edges, as an area too
    /// narrow for them shows it.
    pub(super) fn collapsed(&self, sides: &[DockSide]) -> Self {
        let mut shown = self.clone();
        for side in sides {
            let mut ids = Vec::new();
            if let Some(node) = self.node(*side) {
                node.collect_ids(&mut ids);
            }
            for id in ids {
                shown.auto_hide(id);
            }
        }
        shown
    }

    fn take_hidden(&mut self, id: &str) -> Option<Hidden> {
        let at = self.auto_hidden.iter().position(|hidden| hidden.panel == id)?;
        Some(self.auto_hidden.remove(at))
    }

    /// Takes a panel out of the tree, leaving the rest to be tidied.
    fn take_out(&mut self, id: &str) -> Option<(DockSide, Option<String>)> {
        let side = self.side_of(id)?;
        let with = self.node_mut(side)?.remove(id)?;
        Some((side, with))
    }

    fn insert_tab(&mut self, id: &str, beside: &str, at: usize) -> bool {
        self.insert_tabs(&DockNode::tabs([id]), beside, at)
    }

    /// Puts every panel of `node` as tabs in the group of `beside`, showing what it showed.
    fn insert_tabs(&mut self, node: &DockNode, beside: &str, at: usize) -> bool {
        let mut ids = Vec::new();
        node.collect_ids(&mut ids);
        let tree = self.tree_of(beside);
        let Some((panels, active)) = self.group_of(beside) else { return false };
        let at = at.min(panels.len());
        let shown = node.front().and_then(|front| ids.iter().position(|id| *id == front)).unwrap_or(0);
        panels.splice(at..at, ids.into_iter().map(str::to_owned));
        *active = at + shown;
        if let Some(Tree::Side(side)) = tree {
            self.set_open(side, true);
        }
        true
    }

    fn insert_in(&mut self, id: &str, side: DockSide) {
        if self.node(side).is_none() {
            self.put(side, DockNode::tabs([id]));
        } else if let Some((panels, active)) = self.node_mut(side).and_then(DockNode::first_group) {
            panels.push(id.to_owned());
            *active = panels.len() - 1;
        }
        self.set_open(side, true);
    }

    /// Fits the arrangement to the panels that exist: an id not among them is left out, as if it
    /// had never been saved, and one of them that is nowhere becomes closed, ready to be reopened.
    /// It says whether anything changed.
    pub fn reconcile(&mut self, known: &[&str]) -> bool {
        let before = self.clone();
        let unknown: Vec<String> = self
            .panels()
            .into_iter()
            .chain(self.floating_panels())
            .filter(|id| !known.contains(id))
            .map(str::to_owned)
            .collect();
        for id in unknown {
            self.lift(&id);
        }
        self.closed.retain(|closed| known.contains(&closed.panel.as_str()));
        self.auto_hidden.retain(|hidden| known.contains(&hidden.panel.as_str()));
        for id in known {
            if !self.contains(id)
                && !self.is_auto_hidden(id)
                && !self.is_floating(id)
                && !self.closed.iter().any(|closed| closed.panel == *id)
            {
                self.closed.push(Closed { panel: (*id).to_owned(), place: DockSide::Center, with: None });
            }
        }
        self.tidy();
        *self != before
    }

    /// The first part of a pair in a split gets `first` out of `both` logical pixels; the pair
    /// keeps the share it has together. Other parts do not move.
    #[doc(hidden)]
    pub fn resize_split(&mut self, side: DockSide, path: &[usize], index: usize, first: f32, both: f32) {
        self.resize_tree(Tree::Side(side), path, index, first, both);
    }

    /// Gives the parts of a split the same room.
    pub(super) fn even_split(&mut self, tree: Tree, path: &[usize]) {
        if let Some(children) = self.tree_mut(tree).and_then(|node| node.split_at(path)) {
            let share = 1.0 / children.len().max(1) as f32;
            children.iter_mut().for_each(|child| child.share = share);
        }
    }

    pub(super) fn resize_tree(&mut self, tree: Tree, path: &[usize], index: usize, first: f32, both: f32) {
        if both <= 0.0 || !first.is_finite() {
            return;
        }
        let Some(children) = self.tree_mut(tree).and_then(|node| node.split_at(path)) else { return };
        let total = match (children.get(index), children.get(index + 1)) {
            (Some(a), Some(b)) => a.share + b.share,
            _ => return,
        };
        // Never quite nothing: a share of zero would read as a share that makes no sense.
        let part = (first / both).clamp(0.01, 0.99) * total;
        children[index].share = part;
        children[index + 1].share = total - part;
    }

    /// Writes it as text to keep, in a versioned format: JSON with a `version` at the top.
    pub fn to_text(&self) -> String {
        // Every map here has string keys and sizes are kept finite, so this cannot fail.
        serde_json::to_string_pretty(&Saved { version: FORMAT_VERSION, layout: self }).unwrap_or_default()
    }

    /// Reads a text from [`Self::to_text`]. What makes no sense but does no harm, such as a panel
    /// twice, an empty group or a share below zero, is put right; what cannot be read is an error,
    /// never a panic.
    pub fn parse(text: &str) -> Result<Self, DockLayoutError> {
        let value: serde_json::Value = serde_json::from_str(text).map_err(|error| {
            DockLayoutError::Syntax { line: error.line(), column: error.column(), message: error.to_string() }
        })?;
        let version = value.get("version").and_then(serde_json::Value::as_u64);
        match version {
            None => return Err(DockLayoutError::NotALayout),
            Some(version) if version > FORMAT_VERSION || version == 0 => {
                return Err(DockLayoutError::UnsupportedVersion(version));
            }
            Some(_) => {}
        }
        let mut layout: Self =
            serde_json::from_value(value).map_err(|error| DockLayoutError::Invalid(error.to_string()))?;
        for side in DockSide::DOCKS {
            let size = layout.size(side);
            layout.set_size(side, size);
        }
        layout.tidy();
        Ok(layout)
    }

    /// Back to the simplest form after any change.
    fn tidy(&mut self) {
        let mut seen = HashSet::new();
        self.center = self.center.take().and_then(|node| tidied(node, &mut seen));
        for side in DockSide::DOCKS {
            if let Some(region) = self.region_mut(side) {
                region.node = region.node.take().and_then(|node| tidied(node, &mut seen));
            }
        }
        // The tree wins over a hidden or closed entry, and hidden over closed: a panel is in one.
        self.auto_hidden
            .retain(|hidden| DockSide::DOCKS.contains(&hidden.side) && seen.insert(hidden.panel.clone()));
        for hidden in &mut self.auto_hidden {
            if !hidden.size.is_finite() || hidden.size < 0.0 {
                hidden.size = 0.0;
            }
        }
        let mut used = HashSet::new();
        let mut top = self.floating.iter().map(|window| window.id).max().unwrap_or(0);
        let windows = std::mem::take(&mut self.floating);
        for window in windows {
            let Some(node) = tidied(window.node, &mut seen) else { continue };
            let mut ids = Vec::new();
            node.collect_ids(&mut ids);
            // One way back for each panel: those it has, as they were, then the ones missing.
            let mut missing: HashSet<&str> = ids.iter().copied().collect();
            let mut homes = window.homes;
            homes.retain(|home| missing.remove(home.panel.as_str()));
            homes.extend(ids.iter().filter(|id| missing.contains(*id)).map(|id| Home {
                panel: (*id).to_owned(),
                side: DockSide::Center,
                with: None,
            }));
            let mut id = window.id;
            if id == 0 || !used.insert(id) {
                top = top.checked_add(1).unwrap_or(1);
                while !used.insert(top) {
                    top = top.checked_add(1).unwrap_or(1);
                }
                id = top;
            }
            self.floating.push(Floating {
                id,
                node,
                rect: sound(window.rect),
                screen: window.screen.map(sound),
                homes,
            });
        }
        self.closed.retain(|closed| seen.insert(closed.panel.clone()));
    }
}

// The words for the places of a dock live with `DockSide`, so `labels` does not depend on the dock.

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn sample() -> DockLayout {
        DockLayout::new()
            .center(DockNode::horizontal([DockNode::tabs(["a", "b"]), DockNode::tabs(["c"])]))
            .left(DockNode::tabs(["d", "e"]), 240.0)
            .bottom(DockNode::tabs(["f"]), 180.0)
    }

    #[test]
    fn collapsed_docks_show_as_rails_and_the_rest_is_the_same() {
        let layout = sample();
        let shown = layout.collapsed(&[DockSide::Left, DockSide::Center]);
        assert_eq!(shown.auto_hidden_panels(DockSide::Left), ["d", "e"], "in the order of the tabs");
        assert_eq!(shown.auto_hidden_size("d"), Some(240.0), "they open as wide as the dock");
        assert_eq!(shown.node(DockSide::Left), None);
        assert_eq!(shown.node(DockSide::Center), layout.node(DockSide::Center), "the center has no edge");
        assert_eq!(shown.node(DockSide::Bottom), layout.node(DockSide::Bottom));
        assert_eq!(layout, sample(), "and the arrangement itself does not change");
    }

    #[test]
    fn a_group_left_empty_goes_and_its_split_gives_way() {
        let mut layout = sample();
        assert!(layout.close("c"));
        assert_eq!(layout.node(DockSide::Center), Some(&DockNode::tabs(["a", "b"])));
    }

    #[test]
    fn closing_keeps_the_tab_that_shows_and_a_neighbor_takes_over() {
        let mut layout = DockLayout::new().center(DockNode::tabs(["a", "b", "c"]));
        layout.activate("c");
        layout.close("a");
        assert!(layout.is_active("c"), "what showed goes on showing");
        layout.close("c");
        assert!(layout.is_active("b"));
    }

    #[test]
    fn the_last_panel_can_close_and_comes_back_where_it_was() {
        let mut layout = DockLayout::new().left(DockNode::tabs(["a"]), 200.0);
        layout.close("a");
        assert!(layout.panels().is_empty());
        assert_eq!(layout.closed_panels(), ["a"]);
        assert_eq!(DockLayout::parse(&layout.to_text()), Ok(layout.clone()));
        assert!(layout.reopen("a"));
        assert_eq!(layout.side_of("a"), Some(DockSide::Left));
        assert!(layout.closed_panels().is_empty());
        assert!(!layout.reopen("a"), "it is open already");
    }

    #[test]
    fn a_panel_reopens_in_the_group_it_left() {
        let mut layout = sample();
        layout.close("b");
        layout.reopen("b");
        let Some(DockNode::Split { children, .. }) = layout.node(DockSide::Center) else { panic!("a split") };
        assert_eq!(children[0].node, DockNode::Tabs { panels: vec!["a".into(), "b".into()], active: 1 });
    }

    #[test]
    fn a_tab_reorders_within_its_group_by_gaps() {
        let mut layout = DockLayout::new().center(DockNode::tabs(["a", "b", "c"]));
        assert!(layout.move_panel("a", DockDrop::Tab { beside: "c".into(), at: 3 }));
        assert_eq!(
            layout.node(DockSide::Center),
            Some(&DockNode::Tabs { panels: vec!["b".into(), "c".into(), "a".into()], active: 2 })
        );
        assert!(!layout.move_panel("a", DockDrop::Tab { beside: "a".into(), at: 3 }), "it is there already");
        assert!(!layout.move_panel("a", DockDrop::Tab { beside: "a".into(), at: 2 }), "the gap beside it");
    }

    #[test]
    fn a_tab_joins_another_group_where_it_is_dropped_and_shows() {
        let mut layout = sample();
        assert!(layout.move_panel("d", DockDrop::Tab { beside: "a".into(), at: 1 }));
        assert!(layout.is_active("d"));
        let Some(DockNode::Split { children, .. }) = layout.node(DockSide::Center) else { panic!("a split") };
        assert_eq!(
            children[0].node,
            DockNode::Tabs { panels: vec!["a".into(), "d".into(), "b".into()], active: 1 }
        );
    }

    #[test]
    fn a_split_opens_on_the_edge_asked_for() {
        let mut layout = DockLayout::new().center(DockNode::tabs(["a", "b"]));
        assert!(layout.move_panel("b", DockDrop::Split { beside: "a".into(), edge: DockEdge::Top }));
        let Some(DockNode::Split { axis, children }) = layout.node(DockSide::Center) else {
            panic!("a split")
        };
        assert_eq!(*axis, Axis::Vertical);
        assert_eq!(children[0].node, DockNode::tabs(["b"]));
        assert_eq!(children[1].node, DockNode::tabs(["a"]));
    }

    #[test]
    fn a_panel_alone_cannot_split_from_itself() {
        let mut layout = DockLayout::new().center(DockNode::tabs(["a"]));
        assert!(!layout.move_panel("a", DockDrop::Split { beside: "a".into(), edge: DockEdge::Left }));
        assert!(layout.contains("a"));
        let mut two = DockLayout::new().center(DockNode::tabs(["a", "b"]));
        assert!(two.move_panel("a", DockDrop::Split { beside: "a".into(), edge: DockEdge::Left }));
    }

    #[test]
    fn a_split_along_the_same_axis_joins_its_parent_with_the_same_room() {
        let mut layout = DockLayout::new()
            .center(DockNode::horizontal([DockNode::tabs(["a", "x"]), DockNode::tabs(["b"])]));
        assert!(layout.move_panel("x", DockDrop::Split { beside: "a".into(), edge: DockEdge::Right }));
        let Some(DockNode::Split { children, .. }) = layout.node(DockSide::Center) else { panic!("a split") };
        let shares: Vec<f32> = children.iter().map(|c| c.share).collect();
        assert_eq!(shares, [0.25, 0.25, 0.5]);
    }

    #[test]
    fn moving_into_a_collapsed_dock_shows_it() {
        let mut layout = sample();
        layout.set_open(DockSide::Left, false);
        layout.move_panel("a", DockDrop::Side(DockSide::Left));
        assert!(layout.is_open(DockSide::Left));
        assert!(!layout.move_panel("a", DockDrop::Side(DockSide::Left)), "it is there already");
    }

    #[test]
    fn a_target_that_is_gone_changes_nothing() {
        let mut layout = sample();
        let before = layout.clone();
        assert!(!layout.move_panel("a", DockDrop::Tab { beside: "nobody".into(), at: 0 }));
        assert!(!layout.move_panel("a", DockDrop::Split { beside: "nobody".into(), edge: DockEdge::Top }));
        assert!(!layout.move_panel("nobody", DockDrop::Side(DockSide::Left)));
        assert_eq!(layout, before);
    }

    #[test]
    fn an_unknown_id_is_left_out_and_a_new_panel_is_ready_to_reopen() {
        let mut layout = sample();
        layout.close("e");
        assert!(layout.reconcile(&["a", "c", "d", "f", "new"]));
        assert_eq!(layout.panels(), ["a", "c", "d", "f"]);
        assert_eq!(layout.closed_panels(), ["new"]);
        assert!(!layout.reconcile(&["a", "c", "d", "f", "new"]), "nothing is left to do");
    }

    #[test]
    fn a_text_saved_before_the_top_dock_reads_with_an_empty_one() {
        let old = r#"{"version": 1, "center": {"tabs": {"panels": ["a"]}}, "bottom": {"node": {"tabs": {"panels": ["b"]}}, "size": 150.0}}"#;
        let read = DockLayout::parse(old).expect("a text of the first version still reads");
        assert_eq!(read.node(DockSide::Top), None);
        assert_eq!(read.size(DockSide::Top), 120.0, "at its usual size");
        assert_eq!(read.side_of("b"), Some(DockSide::Bottom));
        assert!(
            read.to_text().contains(&format!("\"version\": {FORMAT_VERSION}")),
            "and is saved in the new one"
        );
    }

    #[test]
    fn the_top_dock_holds_panels_saves_and_takes_them_like_the_others() {
        let mut layout =
            DockLayout::new().center(DockNode::tabs(["a", "b"])).top(DockNode::tabs(["t"]), 90.0);
        assert_eq!(layout.side_of("t"), Some(DockSide::Top));
        assert_eq!(layout.size(DockSide::Top), 90.0);
        assert!(layout.move_panel("b", DockDrop::Side(DockSide::Top)));
        assert_eq!(
            layout.node(DockSide::Top),
            Some(&DockNode::Tabs { panels: vec!["t".into(), "b".into()], active: 1 })
        );
        layout.set_open(DockSide::Top, false);
        let read = DockLayout::parse(&layout.to_text()).expect("it reads");
        assert_eq!(read, layout);
        assert!(!read.is_open(DockSide::Top));
        assert!(layout.close("t"));
        assert!(layout.reopen("t"));
        assert_eq!(layout.side_of("t"), Some(DockSide::Top), "it comes back where it was");
    }

    #[test]
    fn a_panel_hides_at_the_edge_of_its_dock_and_pins_back_beside_its_neighbor() {
        let mut layout =
            DockLayout::new().center(DockNode::tabs(["a"])).left(DockNode::tabs(["files", "search"]), 240.0);
        assert!(!layout.auto_hide("a"), "the center has no edge");
        assert!(layout.auto_hide("files"));
        assert!(!layout.contains("files"), "out of the tree");
        assert!(layout.is_auto_hidden("files"));
        assert_eq!(layout.auto_hidden_panels(DockSide::Left), ["files"]);
        assert_eq!(layout.auto_hidden_size("files"), Some(240.0), "it opens as wide as the dock was");
        layout.set_auto_hidden_size("files", 300.0);
        assert!(layout.pin("files"));
        assert_eq!(
            layout.node(DockSide::Left),
            Some(&DockNode::Tabs { panels: vec!["search".into(), "files".into()], active: 1 })
        );
        assert!(!layout.pin("files"), "nothing left to pin");
    }

    #[test]
    fn a_hidden_panel_moves_closes_and_is_saved() {
        let mut layout =
            DockLayout::new().center(DockNode::tabs(["a"])).right(DockNode::tabs(["layers"]), 200.0);
        assert!(layout.auto_hide("layers"));
        assert_eq!(layout.node(DockSide::Right), None, "the dock it left is empty");
        let read = DockLayout::parse(&layout.to_text()).expect("it reads");
        assert_eq!(read, layout);
        assert!(layout.clone().move_panel("layers", DockDrop::Side(DockSide::Bottom)));
        assert!(layout.close("layers"));
        assert!(!layout.is_auto_hidden("layers"));
        assert!(layout.reopen("layers"));
        assert_eq!(layout.side_of("layers"), Some(DockSide::Right), "it comes back to its dock");
        assert!(!DockLayout::new().to_text().contains("auto_hidden"), "nothing written when none hides");
    }

    #[test]
    fn a_panel_floats_comes_to_the_front_and_goes_home_beside_its_neighbor() {
        let mut layout =
            DockLayout::new().center(DockNode::tabs(["a"])).right(DockNode::tabs(["props", "layers"]), 220.0);
        assert!(layout.float("props", Rect::new(40.0, 60.0, 300.0, 240.0)));
        assert!(!layout.contains("props"), "out of the tree");
        assert_eq!(layout.floating_rect("props"), Some(Rect::new(40.0, 60.0, 300.0, 240.0)));
        assert!(layout.float("a", Rect::new(0.0, 0.0, 200.0, 120.0)), "a panel of the center floats too");
        assert_eq!(layout.floating_panels(), ["props", "a"], "the newest in front");
        assert!(layout.bring_to_front("props"));
        assert!(!layout.bring_to_front("props"), "already in front");
        assert_eq!(layout.floating_panels(), ["a", "props"]);
        let home = layout.floating_home("props").expect("a way home");
        assert_eq!(home, DockDrop::Tab { beside: "layers".into(), at: usize::MAX });
        assert!(layout.move_panel("props", home));
        assert!(!layout.is_floating("props"));
        assert_eq!(layout.side_of("props"), Some(DockSide::Right));
        assert_eq!(layout.floating_home("a"), Some(DockDrop::Side(DockSide::Center)), "its group is gone");
    }

    #[test]
    fn a_floating_panel_closes_reopens_where_it_came_from_and_is_saved() {
        let mut layout =
            DockLayout::new().center(DockNode::tabs(["a"])).left(DockNode::tabs(["files"]), 200.0);
        assert!(layout.float("files", Rect::new(10.0, 10.0, 260.0, 300.0)));
        let read = DockLayout::parse(&layout.to_text()).expect("it reads");
        assert_eq!(read, layout);
        assert!(layout.close("files"));
        assert!(!layout.is_floating("files"));
        assert!(layout.reopen("files"));
        assert_eq!(layout.side_of("files"), Some(DockSide::Left));
        assert!(!DockLayout::new().to_text().contains("floating"), "nothing written when none floats");
    }

    #[test]
    fn a_saved_text_reads_back_the_same_and_stays_the_same_text() {
        let mut layout = sample();
        layout.set_open(DockSide::Left, false);
        layout.close("e");
        layout.resize_split(DockSide::Center, &[], 0, 100.0, 300.0);
        let text = layout.to_text();
        let read = DockLayout::parse(&text).expect("it reads");
        assert_eq!(read.to_text(), text);
        assert_eq!(read, layout);
    }

    #[test]
    fn what_cannot_be_read_gives_a_clear_error() {
        let syntax = DockLayout::parse("{ not json").expect_err("broken");
        assert!(matches!(syntax, DockLayoutError::Syntax { line: 1, .. }));
        assert!(syntax.to_string().contains("line 1"));
        assert_eq!(DockLayout::parse("{}"), Err(DockLayoutError::NotALayout));
        assert_eq!(DockLayout::parse("[1, 2]"), Err(DockLayoutError::NotALayout));
        assert_eq!(DockLayout::parse(r#"{"version": 99}"#), Err(DockLayoutError::UnsupportedVersion(99)));
        assert_eq!(DockLayout::parse(r#"{"version": 0}"#), Err(DockLayoutError::UnsupportedVersion(0)));
        let wrong = r#"{"version": 1, "center": {"split": {"axis": "sideways", "children": []}}}"#;
        let invalid = DockLayout::parse(wrong).expect_err("no such axis");
        assert!(invalid.to_string().contains("sideways"), "{invalid}");
        let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
        assert!(DockLayout::parse(&deep).is_err(), "too deep is an error, not an overflow of the stack");
    }

    #[test]
    fn nonsense_in_a_text_is_put_right() {
        let text = r#"{"version": 1,
            "center": {"split": {"axis": "horizontal", "children": [
                {"share": -3, "node": {"tabs": {"panels": ["a", "a", "b"], "active": 9}}},
                {"share": 1e30, "node": {"tabs": {"panels": []}}},
                {"share": 2, "node": {"tabs": {"panels": ["a", "c"]}}}
            ]}},
            "left": {"size": -5}}"#;
        let layout = DockLayout::parse(text).expect("it reads");
        assert_eq!(layout.panels(), ["a", "b", "c"], "each panel once");
        assert_eq!(layout.size(DockSide::Left), 0.0);
        let Some(DockNode::Split { children, .. }) = layout.node(DockSide::Center) else { panic!("a split") };
        assert_eq!(children.len(), 2, "the empty group went");
        let sum: f32 = children.iter().map(|c| c.share).sum();
        assert!((sum - 1.0).abs() < 1e-3);
        assert_eq!(children[0].node, DockNode::Tabs { panels: vec!["a".into(), "b".into()], active: 1 });
    }

    #[test]
    fn a_window_takes_panels_splits_and_gives_each_its_own_way_home() {
        let mut layout = DockLayout::new()
            .center(DockNode::tabs(["a", "b"]))
            .left(DockNode::tabs(["files", "search"]), 240.0);
        assert!(layout.float("files", Rect::new(10.0, 10.0, 300.0, 200.0)));
        assert!(layout.move_panel("a", DockDrop::Tab { beside: "files".into(), at: 1 }));
        assert_eq!(layout.floating_panels(), ["files", "a"]);
        assert_eq!(layout.floating_windows(), ["a"], "what arrives shows");
        assert!(layout.is_active("a"));
        assert!(layout.move_panel("b", DockDrop::Split { beside: "files".into(), edge: DockEdge::Right }));
        let Some(DockNode::Split { children, .. }) = layout.floating_node("a") else { panic!("a split") };
        assert_eq!(children.len(), 2);
        assert_eq!(layout.node(DockSide::Center), None);
        let read = DockLayout::parse(&layout.to_text()).expect("it reads");
        assert_eq!(read, layout);
        let search = DockDrop::Tab { beside: "search".into(), at: usize::MAX };
        assert_eq!(layout.floating_home("files"), Some(search));
        assert_eq!(layout.floating_home("a"), Some(DockDrop::Side(DockSide::Center)));
        assert!(layout.float("a", Rect::new(50.0, 50.0, 300.0, 200.0)), "it leaves the window it shared");
        assert_eq!(layout.floating_windows(), ["files", "a"]);
        assert!(!layout.float("a", Rect::ZERO), "alone already");
        assert!(layout.close("files"));
        assert!(layout.reopen("files"));
        assert_eq!(layout.side_of("files"), Some(DockSide::Left));
    }

    #[test]
    fn a_whole_window_lands_with_all_its_panels() {
        let mut layout = DockLayout::new()
            .center(DockNode::tabs(["a"]))
            .left(DockNode::tabs(["files", "search", "tags"]), 240.0);
        layout.float("files", Rect::new(10.0, 10.0, 300.0, 200.0));
        layout.move_panel("search", DockDrop::Tab { beside: "files".into(), at: 1 });
        let mut tabs = layout.clone();
        assert!(tabs.move_window("files", DockDrop::Tab { beside: "a".into(), at: 0 }));
        assert_eq!(
            tabs.node(DockSide::Center),
            Some(&DockNode::Tabs { panels: vec!["files".into(), "search".into(), "a".into()], active: 1 })
        );
        assert!(layout.move_window("search", DockDrop::Outer(DockSide::Right)));
        assert_eq!(
            layout.node(DockSide::Right),
            Some(&DockNode::Tabs { panels: vec!["files".into(), "search".into()], active: 1 })
        );
        assert!(layout.floating_panels().is_empty());
        assert!(!layout.move_window("a", DockDrop::Side(DockSide::Left)), "it is in no window");
    }

    #[test]
    fn a_panel_goes_between_two_neighbors() {
        let mut layout = sample();
        assert!(layout.move_panel("f", DockDrop::Between { first: "b".into(), second: "c".into() }));
        let Some(DockNode::Split { children, .. }) = layout.node(DockSide::Center) else { panic!("a split") };
        assert_eq!(children.len(), 3);
        assert_eq!(children[1].node, DockNode::tabs(["f"]));
        assert!(children.iter().all(|child| (child.share - 1.0 / 3.0).abs() < 1e-3));
        let before = layout.clone();
        assert!(!layout.move_panel("f", DockDrop::Between { first: "a".into(), second: "f".into() }));
        assert!(
            !layout.move_panel("d", DockDrop::Between { first: "a".into(), second: "c".into() }),
            "not neighbors"
        );
        assert!(
            !layout.move_panel("d", DockDrop::Between { first: "a".into(), second: "b".into() }),
            "one group"
        );
        assert_eq!(layout, before);
        assert!(
            layout.move_panel("a", DockDrop::Between { first: "a".into(), second: "f".into() }),
            "named by itself"
        );
        assert_eq!(
            layout
                .node(DockSide::Center)
                .map(|node| matches!(node, DockNode::Split { children, .. } if children.len() == 4)),
            Some(true)
        );
    }

    #[test]
    fn a_panel_lines_a_dock_outside_or_inside_and_the_dock_grows() {
        for (target, outer) in
            [(DockDrop::Outer(DockSide::Left), true), (DockDrop::Inner(DockSide::Left), false)]
        {
            let mut layout = sample();
            assert!(layout.move_panel("f", target));
            assert_eq!(layout.size(DockSide::Left), 240.0 + DockLayout::usual_size(DockSide::Left));
            let Some(DockNode::Split { axis, children }) = layout.node(DockSide::Left) else {
                panic!("a split")
            };
            assert_eq!(*axis, Axis::Horizontal);
            assert_eq!(children[usize::from(!outer)].node, DockNode::tabs(["f"]));
        }
        let mut empty = sample();
        assert!(empty.move_panel("f", DockDrop::Outer(DockSide::Right)));
        assert_eq!(empty.node(DockSide::Right), Some(&DockNode::tabs(["f"])));
        assert_eq!(empty.size(DockSide::Right), 280.0, "an empty one keeps its size");
        assert!(!empty.move_panel("a", DockDrop::Outer(DockSide::Center)), "the center has no border");
    }

    #[test]
    fn a_window_of_the_system_keeps_its_place_on_the_screen() {
        let mut layout = sample();
        layout.float("f", Rect::new(10.0, 10.0, 300.0, 200.0));
        layout.set_screen_rect("f", Some(Rect::new(-1800.0, 40.0, 500.0, 400.0)));
        let read = DockLayout::parse(&layout.to_text()).expect("it reads");
        assert_eq!(read.screen_rect("f"), Some(Rect::new(-1800.0, 40.0, 500.0, 400.0)));
        assert_eq!(read.floating_rect("f"), Some(Rect::new(10.0, 10.0, 300.0, 200.0)));
        layout.set_screen_rect("f", None);
        assert!(layout.is_floating("f"), "back over the area");
    }

    #[test]
    fn a_text_of_the_fourth_version_reads_with_one_panel_in_each_window() {
        let old = r#"{"version": 4, "left": {"node": {"tabs": {"panels": ["b"]}}, "size": 150.0},
            "floating": [{"panel": "a", "rect": [1, 2, 300, 200], "side": "left", "with": "b"},
                         {"panel": "c", "rect": [5, 6, 300, 200], "side": "right"}]}"#;
        let read = DockLayout::parse(old).expect("it reads");
        assert_eq!(read.floating_windows(), ["a", "c"]);
        assert_eq!(read.window_ids(), [1, 2], "each gets a name of its own");
        assert_eq!(read.floating_home("a"), Some(DockDrop::Tab { beside: "b".into(), at: usize::MAX }));
        assert_eq!(read.floating_home("c"), Some(DockDrop::Side(DockSide::Right)));
        assert_eq!(DockLayout::parse(&read.to_text()), Ok(read));
    }

    const IDS: [&str; 7] = ["a", "b", "c", "d", "e", "f", "g"];

    #[derive(Clone, Debug)]
    enum Op {
        Close(usize),
        Reopen(usize),
        Activate(usize),
        Tab(usize, usize, usize),
        Split(usize, usize, u8),
        Side(usize, u8),
        Toggle(u8),
        Resize(f32),
        Hide(usize),
        Pin(usize),
        Float(usize),
        Home(usize),
        Between(usize, usize, usize),
        Line(usize, u8, bool),
        Window(usize, usize),
        Screen(usize, bool),
    }

    fn op() -> impl Strategy<Value = Op> {
        let id = 0..IDS.len();
        prop_oneof![
            id.clone().prop_map(Op::Close),
            id.clone().prop_map(Op::Reopen),
            id.clone().prop_map(Op::Activate),
            (id.clone(), id.clone(), 0..9_usize).prop_map(|(a, b, at)| Op::Tab(a, b, at)),
            (id.clone(), id.clone(), 0..4_u8).prop_map(|(a, b, edge)| Op::Split(a, b, edge)),
            (id, 0..4_u8).prop_map(|(a, side)| Op::Side(a, side)),
            (0..3_u8).prop_map(Op::Toggle),
            (0.0..800.0_f32).prop_map(Op::Resize),
            (0..IDS.len()).prop_map(Op::Hide),
            (0..IDS.len()).prop_map(Op::Pin),
            (0..IDS.len()).prop_map(Op::Float),
            (0..IDS.len()).prop_map(Op::Home),
            (0..IDS.len(), 0..IDS.len(), 0..IDS.len()).prop_map(|(a, b, c)| Op::Between(a, b, c)),
            (0..IDS.len(), 0..5_u8, any::<bool>()).prop_map(|(a, s, outer)| Op::Line(a, s, outer)),
            (0..IDS.len(), 0..IDS.len()).prop_map(|(a, b)| Op::Window(a, b)),
            (0..IDS.len(), any::<bool>()).prop_map(|(a, on)| Op::Screen(a, on)),
        ]
    }

    fn side(index: u8) -> DockSide {
        [DockSide::Left, DockSide::Right, DockSide::Top, DockSide::Bottom, DockSide::Center]
            [usize::from(index % 5)]
    }

    fn apply(layout: &mut DockLayout, op: &Op) {
        match *op {
            Op::Close(a) => {
                layout.close(IDS[a]);
            }
            Op::Reopen(a) => {
                layout.reopen(IDS[a]);
            }
            Op::Activate(a) => {
                layout.activate(IDS[a]);
            }
            Op::Tab(a, b, at) => {
                layout.move_panel(IDS[a], DockDrop::Tab { beside: IDS[b].into(), at });
            }
            Op::Split(a, b, edge) => {
                let edge =
                    [DockEdge::Left, DockEdge::Right, DockEdge::Top, DockEdge::Bottom][usize::from(edge % 4)];
                layout.move_panel(IDS[a], DockDrop::Split { beside: IDS[b].into(), edge });
            }
            Op::Side(a, s) => {
                layout.move_panel(IDS[a], DockDrop::Side(side(s)));
            }
            Op::Toggle(s) => layout.set_open(side(s), !layout.is_open(side(s))),
            Op::Resize(px) => layout.resize_split(DockSide::Center, &[], 0, px, 800.0),
            Op::Hide(a) => {
                layout.auto_hide(IDS[a]);
            }
            Op::Pin(a) => {
                layout.pin(IDS[a]);
            }
            Op::Float(a) => {
                layout.float(IDS[a], Rect::new(10.0, 20.0, 300.0, 200.0));
            }
            Op::Home(a) => {
                if let Some(home) = layout.floating_home(IDS[a]) {
                    layout.move_panel(IDS[a], home);
                }
            }
            Op::Between(a, b, c) => {
                layout.move_panel(IDS[a], DockDrop::Between { first: IDS[b].into(), second: IDS[c].into() });
            }
            Op::Line(a, s, outer) => {
                let to = if outer { DockDrop::Outer(side(s)) } else { DockDrop::Inner(side(s)) };
                layout.move_panel(IDS[a], to);
            }
            Op::Window(a, b) => {
                let edge = DockEdge::Right;
                let to = match b % 3 {
                    0 => DockDrop::Tab { beside: IDS[b].into(), at: 1 },
                    1 => DockDrop::Split { beside: IDS[b].into(), edge },
                    _ => DockDrop::Outer(DockSide::Right),
                };
                layout.move_window(IDS[a], to);
            }
            Op::Screen(a, on) => {
                layout.set_screen_rect(IDS[a], on.then(|| Rect::new(-40.0, 8.0, 400.0, 300.0)));
            }
        }
    }

    fn check_node(node: &DockNode, parent: Option<Axis>) -> Result<(), TestCaseError> {
        match node {
            DockNode::Tabs { panels, active } => {
                prop_assert!(!panels.is_empty(), "no empty group");
                prop_assert!(*active < panels.len(), "what shows is there");
            }
            DockNode::Split { axis, children } => {
                prop_assert!(children.len() >= 2, "no split of one part");
                prop_assert!(parent != Some(*axis), "no split inside one along the same axis");
                let sum: f32 = children.iter().map(|c| c.share).sum();
                prop_assert!((sum - 1.0).abs() < 0.01, "shares add up, got {sum}");
                for child in children {
                    prop_assert!(child.share.is_finite() && child.share >= 0.0);
                    check_node(&child.node, Some(*axis))?;
                }
            }
        }
        Ok(())
    }

    proptest! {
        #[test]
        fn any_series_of_moves_keeps_the_tree_valid_and_no_panel_lost(ops in proptest::collection::vec(op(), 0..60)) {
            let mut layout = DockLayout::new()
                .center(DockNode::horizontal([DockNode::tabs(["a", "b"]), DockNode::vertical([DockNode::tabs(["c"]), DockNode::tabs(["d"])])]))
                .left(DockNode::tabs(["e", "f"]), 200.0)
                .bottom(DockNode::tabs(["g"]), 160.0);
            for op in &ops {
                apply(&mut layout, op);
                let mut all: Vec<&str> = layout.panels();
                all.extend(layout.closed_panels());
                for side in DockSide::DOCKS {
                    all.extend(layout.auto_hidden_panels(side));
                }
                all.extend(layout.floating_panels());
                all.sort_unstable();
                prop_assert_eq!(all, IDS.to_vec(), "each panel exactly once, after {:?}", op);
                for side in DockSide::ALL {
                    if let Some(node) = layout.node(side) {
                        check_node(node, None)?;
                    }
                }
                for window in &layout.floating {
                    check_node(&window.node, None)?;
                    prop_assert!(window.id > 0);
                }
            }
            let text = layout.to_text();
            let read = DockLayout::parse(&text);
            prop_assert!(read.is_ok(), "it reads back: {:?}", read);
            prop_assert_eq!(read.map(|r| r.to_text()).unwrap_or_default(), text);
        }

        #[test]
        fn no_text_makes_it_panic(text in "\\PC{0,200}") {
            let _ = DockLayout::parse(&text);
        }

        #[test]
        fn no_tree_in_a_text_makes_it_panic(
            active in 0..50_usize,
            share in proptest::num::f32::ANY,
            size in proptest::num::f32::ANY,
            name in "[a-z\"\\\\é]{0,6}",
        ) {
            let share = serde_json::to_string(&share).unwrap_or_default();
            let size = serde_json::to_string(&size).unwrap_or_default();
            let name = serde_json::to_string(&name).unwrap_or_default();
            let text = format!(
                r#"{{"version":1,"center":{{"split":{{"axis":"vertical","children":[
                {{"share":{share},"node":{{"tabs":{{"panels":[{name},{name}],"active":{active}}}}}}},
                {{"share":{share},"node":{{"tabs":{{"panels":["z"]}}}}}}]}}}},"left":{{"size":{size}}}}}"#
            );
            if let Ok(layout) = DockLayout::parse(&text) {
                prop_assert!(layout.size(DockSide::Left).is_finite());
                prop_assert!(DockLayout::parse(&layout.to_text()).is_ok());
            }
        }
    }
}
