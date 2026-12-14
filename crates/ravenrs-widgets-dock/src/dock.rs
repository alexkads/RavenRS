//! Panels docked in a tree of splits and tabs: the arrangement and its arithmetic, which need no
//! UI, apart from the drawing.

mod area;
mod drag;
mod floating;
mod geometry;
mod layout;
mod native;
mod settle;
mod targets;

pub use area::{DockArea, DockCloseAction, DockGuard, DockPanel, DockPanelKind, DockTabBar};
pub use layout::{DockChange, DockChild, DockDrop, DockEdge, DockLayout, DockLayoutError, DockNode};
