//! The drawing of a [`DockArea`]: everything sits where [`geometry`](super::geometry) says, under
//! one node, so a panel keeps its place in the widget tree as it moves between groups.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::rc::Rc;

use ravenrs_animation::{Easing, Transition};
use ravenrs_core::{
    Border, Color, CursorIcon, Effect, Insets, Key, Modifiers, Point, Quad, Rect, Role, Size,
};
use ravenrs_layout::{Align, Axis, Justify, LayoutStyle};
use ravenrs_reactive::{Binding, State};
use ravenrs_style::{Semantic, TextStyle, Weight};

use super::drag::{self, Dragger, PanelDrag, Shown};
use super::geometry::{self, BarKind, BarPlace, GroupPlace, Metrics};
use super::layout::{DockChange, DockDrop, DockEdge, DockLayout, DockNode, DockSide, Tree};
use super::native::{Desk, Over};
use super::settle::{self, Settle, Settling};
use super::targets::{self, Held, On};
use crate::commands::menu_trigger;
use crate::context::Placement;
use crate::context::{BuildCx, NodeId, Paint, QuadPaint, Semantics};
use crate::motion::Motion;
use crate::overlay::Entry;
use crate::reorder;
use crate::stack::ScrollEdgeArrow;
use crate::util::{self, FocusTarget, Roving};
use crate::view::{AnyView, Keyed, View, ViewSeq};
use crate::{
    Badge, Button, ButtonSize, ButtonStyle, ContextMenu, IconButton, IconName, Labels, MenuItem, QuarterTurn,
    SplitHandle, Text, Tone, Turn,
};

pub(super) const TAB_HEIGHT: f32 = 32.0;
/// How long the tabs take to make room, in seconds.
const TAB_SECONDS: f32 = 0.12;
/// How strongly the body of a group shows while all of it is in the hand.
const EMPTIED: f32 = 0.3;
const TITLE_MAX_WIDTH: f32 = 180.0;
/// How thick the strip that collapses a dock is.
const TOGGLE: f32 = 12.0;
/// What keeps the keys of the different kinds of things under the area apart.
pub(super) const KEY_PANEL: u8 = 1;
pub(super) const KEY_STRIP: u8 = 2;
const KEY_BAR: u8 = 3;
const KEY_TOGGLE: u8 = 4;
const KEY_RAIL: u8 = 5;
const KEY_RAIL_TAB: u8 = 6;
pub(super) const KEY_FLOATING: u8 = 7;
pub(super) const KEY_GUIDE: u8 = 8;
const KEY_BADGE: u8 = 9;
/// How long the pointer rests on a tab of a rail before its panel opens, in seconds.
const HOVER_OPEN: f64 = 0.4;
/// How long after the pointer leaves a panel it opened that the panel goes back, in seconds.
const HOVER_CLOSE: f64 = 0.6;
/// The least a hidden panel opens to, and what it leaves of the area at the most.
const OPEN_MIN: f32 = 160.0;
const OPEN_MARGIN: f32 = 48.0;
/// How large the dot of unsaved changes is.
const UNSAVED_DOT: f32 = 7.0;

/// How tall the badge of a panel is, and the room it keeps around its text.
const BADGE_HEIGHT: f32 = 18.0;
const BADGE_PADDING: f32 = 18.0;

/// The badge of a panel, if it has one, as [`Badge`] draws it.
fn pill(panel: &DockPanel) -> Option<Badge> {
    let text = panel.badge.clone()?;
    Some(Badge::new(text).tone(panel.badge_tone).height(BADGE_HEIGHT))
}

/// The badge of a panel, if it has one; screen readers hear it from the tab, not from the badge.
pub(super) fn badge_of(cx: &mut BuildCx<'_>, panel: &DockPanel) -> Option<NodeId> {
    let badge = cx.keyed_child(key_of(KEY_BADGE, &panel.id), &pill(panel)?);
    cx.semantics(badge, Semantics::hidden());
    Some(badge)
}

/// How wide the badge of a panel is, or zero without one.
fn badge_width(cx: &mut BuildCx<'_>, panel: &DockPanel) -> f32 {
    let Some(text) = &panel.badge else { return 0.0 };
    let attrs = util::attrs(cx.theme(), TextStyle::Caption, Some(Weight::SEMIBOLD));
    cx.measure_text(text, &attrs).width.ceil() + BADGE_PADDING + 1.0
}

/// What screen readers hear of a panel after its name: its badge, and that it is not saved.
pub(super) fn heard(panel: &DockPanel, labels: &Labels) -> Option<String> {
    let unsaved = panel.unsaved.then(|| labels.unsaved.clone());
    match (panel.badge.clone(), unsaved) {
        (Some(badge), Some(unsaved)) => Some(format!("{badge}, {unsaved}")),
        (badge, unsaved) => badge.or(unsaved),
    }
}

/// The dot of a panel with unsaved changes; screen readers hear it from the tab, not from the dot.
pub(super) fn unsaved_dot(cx: &mut BuildCx<'_>) -> NodeId {
    let dot = cx.child(&crate::Dot::new().tone(crate::Tone::Accent).size(UNSAVED_DOT));
    cx.semantics(dot, Semantics::hidden());
    dot
}

/// How long Ctrl+Tab is held before the list shows; a shorter press switches at once.
const QUICK_SWITCH: f64 = 0.15;
/// How wide the list of Ctrl+Tab is.
const SWITCHER_WIDTH: f32 = 560.0;
/// How tall a line of that list is with the room after it, and what is around the lines. The
/// heading takes the room of one.
const SWITCHER_LINE: f32 = 38.0;
const SWITCHER_FRAME: f32 = 32.0;
/// The least there is between the list and the edges of the window.
const SWITCHER_MARGIN: f32 = 16.0;

/// Ctrl+Tab while Ctrl is held: the panels by how lately they were used, and the one chosen.
#[derive(Clone, Debug, PartialEq)]
struct Switch {
    /// The window it started in, which shows the list and is the only one that decides: to the
    /// others, which hear their own keys, Ctrl is not held.
    on: Over,
    order: Vec<String>,
    /// Past the last panel, the arrangement the app starts with.
    index: usize,
    /// When it started, which its first build learns.
    since: Option<f64>,
    shown: bool,
}

/// The panels that show somewhere, the most lately used first.
fn switch_order(known: &[String], layout: &DockLayout, recent: &[String]) -> Vec<String> {
    let mut present: Vec<String> = layout.panels().into_iter().map(str::to_owned).collect();
    for side in DockSide::DOCKS {
        present.extend(layout.auto_hidden_panels(side).into_iter().map(str::to_owned));
    }
    present.extend(layout.floating_panels().into_iter().map(str::to_owned));
    present.retain(|id| known.contains(id));
    let mut order: Vec<String> = recent.iter().filter(|id| present.contains(id)).cloned().collect();
    for id in present {
        if !order.contains(&id) {
            order.push(id);
        }
    }
    order
}

/// The panel a change is about.
fn change_panel(change: &DockChange) -> Option<&String> {
    match change {
        DockChange::Activate { panel }
        | DockChange::Move { panel, .. }
        | DockChange::Close { panel }
        | DockChange::Reopen { panel }
        | DockChange::AutoHide { panel }
        | DockChange::Pin { panel }
        | DockChange::Float { panel }
        | DockChange::OpenWindow { panel }
        | DockChange::Dock { panel, .. }
        | DockChange::Place { panel } => Some(panel),
        _ => None,
    }
}

/// The least a floating panel gets.
pub(super) const FLOAT_MIN: Size = Size::new(200.0, 120.0);
/// How close an edge draws a floating panel to it.
pub(super) const MAGNET: f32 = 8.0;
/// How far each new floating panel opens from the one before.
const CASCADE: f32 = 24.0;
/// How thick the edges are that resize a floating panel.
pub(super) const GRAB: f32 = 6.0;

/// How long the reason of a refusal shows, in seconds, unless another gesture comes first.
const NOTICE_SECONDS: f64 = 4.0;

/// What runs when the arrangement settles.
type OnEnd = Rc<dyn Fn(&DockLayout)>;
/// Makes the arrangement the app starts with.
type Start = Rc<dyn Fn() -> DockLayout>;

/// Decides whether a person may make a change, given the arrangement before and after it. When
/// they may not, the arrangement stays as it was, nothing is saved, and the reason shows.
pub type DockGuard = Rc<dyn Fn(&DockLayout, &DockLayout, &DockChange) -> Result<(), String>>;

/// What a panel of a [`DockArea`] is: a document goes in the center, a tool in the docks around it,
/// once the area has documents (see [`DockPanel::kind`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum DockPanelKind {
    /// Explorers, properties, output: around the work. What a panel is unless told.
    #[default]
    Tool,
    /// The work itself: what is edited or read, in the center.
    Document,
}

/// What closing a panel of a [`DockArea`] does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum DockCloseAction {
    /// It closes and the menus offer it back. What closing does unless told.
    #[default]
    Hide,
    /// It closes for good: the menus do not offer it back, as a document closed is gone. The app
    /// can still bring it back through the arrangement.
    Remove,
}

/// A panel of a [`DockArea`]: what it is called and whether it can close. What it shows comes from
/// the function given to the area, by its id.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct DockPanel {
    /// What identifies it, in the arrangement and in what is saved. It should never change.
    pub id: String,
    /// What its tab says.
    pub title: String,
    /// An icon before its title.
    pub icon: Option<IconName>,
    /// It has a way to close (on by default).
    pub closable: bool,
    /// A document or a tool ([`DockPanelKind::Tool`] by default).
    pub kind: DockPanelKind,
    /// What closing it does ([`DockCloseAction::Hide`] by default).
    pub close_action: DockCloseAction,
    /// It has changes that are not saved (off by default).
    pub unsaved: bool,
    /// A few characters after its title, as a count (none by default).
    pub badge: Option<String>,
    /// The color of its badge ([`Tone::Neutral`] by default).
    pub badge_tone: Tone,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl DockPanel {
    /// A panel with this id, whose tab says `title`.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: None,
            closable: true,
            kind: DockPanelKind::Tool,
            close_action: DockCloseAction::Hide,
            unsaved: false,
            badge: None,
            badge_tone: Tone::Neutral,
        }
    }

    /// An icon before its title.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Whether it has a way to close. The app can still close it through the arrangement.
    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    /// Whether it is a document or a tool. As soon as one panel of an area is a document, documents
    /// go only in the center and tools only in the docks: a drag marks nothing elsewhere, the menu
    /// does not offer it, and the keys say why. [`DockArea::free_placement`] lifts that.
    pub fn kind(mut self, kind: DockPanelKind) -> Self {
        self.kind = kind;
        self
    }

    /// Whether it has changes that are not saved: a dot on its tab, on its rail and on its header
    /// when it floats, and "unsaved" for screen readers. The app says it on every build.
    pub fn unsaved(mut self, unsaved: bool) -> Self {
        self.unsaved = unsaved;
        self
    }

    /// A few characters in a pill after its title, as how many tests failed: on its tab, on its
    /// rail when it is hidden, on its header when it floats and in the list of Ctrl+Tab. Screen
    /// readers hear it as a description, so the name of the panel stays the same as it changes. The
    /// app says it on every build; an empty text shows nothing.
    ///
    /// ```
    /// use ravenrs_widgets::{DockPanel, Tone};
    ///
    /// let failed = 3;
    /// let mut tests = DockPanel::new("tests", "Tests");
    /// if failed > 0 {
    ///     tests = tests.badge(failed.to_string(), Tone::Danger);
    /// }
    /// assert_eq!(tests.badge.as_deref(), Some("3"));
    /// ```
    pub fn badge(mut self, text: impl Into<String>, tone: Tone) -> Self {
        self.badge = Some(text.into()).filter(|text| !text.is_empty());
        self.badge_tone = tone;
        self
    }

    /// What closing it does: hidden, to be offered back, or gone from the menus.
    pub fn close_action(mut self, action: DockCloseAction) -> Self {
        self.close_action = action;
        self
    }
}

/// When a group of a [`DockArea`] shows its tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum DockTabBar {
    /// Always, even for one panel.
    #[default]
    Always,
    /// Only for more than one panel, leaving a panel alone with just its content.
    WhenSeveral,
    /// Never: the panels are columns with no title, which only change size and collapse.
    Never,
}

/// Panels in a tree of splits and groups of tabs, at the left, the right, the top, the bottom and
/// the center of a space. Bars between them resize with the pointer or the keyboard, docks collapse from the
/// strips on their edges, and panels close and come back.
///
/// A tab goes anywhere with a drag. While it moves, buttons show where it can land: on a group or
/// one side of it, at a border of the area, on a row of tabs, or on the bar between two panels. The
/// one under the pointer marks the very box the panel would take, and the words under what is in
/// the hand say what letting go does. Let go over none of them, it [floats](Self::floatable) there;
/// with Ctrl (Cmd on a Mac) held, nothing takes it and it only floats. Escape puts it back. A
/// double click on a bar gives its dock the usual size, or its panels the same room.
///
/// Where the platform has more windows ([`Windows::supported`](crate::Windows::supported)), a panel
/// taken out of the window of the app gets one of its own in the same gesture, which goes to any
/// screen, takes other panels with the same guide, and comes back when dropped on the area. "Open in
/// a window", in the menu of a tab, does it without a drag. What it shows is built in that window:
/// state a panel keeps with `use_state` starts again there, so what must last belongs in the app.
/// Closing it follows the [`close_action`](DockPanel::close_action) of its panels, and the
/// arrangement keeps where it was; if that screen is gone, it opens on the nearest one.
///
/// Without a pointer, the arrows walk between tabs, Alt with an arrow moves one within its group, Alt and Shift with an arrow send it to the dock on
/// that side (and with Enter, to the center), the menu of a tab or of the button at the end of the
/// strip has "Move to…", and Delete closes.
///
/// Ctrl+Tab goes back to the panel used before. While Ctrl stays held, a list shows the panels by
/// how lately they were used: Tab and Shift+Tab walk it, letting Ctrl go opens the one chosen, and
/// Escape gives it up. It works in every window, with one order for all of them: the list shows in
/// the window where the keys were pressed, and choosing a panel of another window brings that window
/// to the front, with the keyboard.
///
/// Before each change a person makes, [`on_change`](Self::on_change) asks the app, which can refuse
/// it and say why; a panel with unsaved work stays open that way.
///
/// In a narrow window, [`collapse_below`](Self::collapse_below) shows docks as rails without
/// changing the arrangement. With [`default_layout`](Self::default_layout), the menus and the list
/// of Ctrl+Tab have a way back to the arrangement the app starts with.
///
/// The arrangement is a [`DockLayout`] in a [`Binding`], which holds ids alone and can be saved as
/// text. What a panel shows is asked from the app, by id, for the panel at the front of each group:
/// that is all a change of tab builds, and what a panel must remember while behind others belongs in
/// the app. An id in the arrangement with no [`DockPanel`] is left out.
///
/// ```
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{AnyView, DockArea, DockLayout, DockNode, DockPanel, Text, Ui};
///
/// let saved = None::<String>; // What the app kept the last time.
/// let start = DockLayout::new()
///     .center(DockNode::tabs(["photo"]))
///     .left(DockNode::tabs(["folders", "search"]), 240.0);
/// let layout = State::new(saved.and_then(|text| DockLayout::parse(&text).ok()).unwrap_or(start));
///
/// let area = DockArea::new(
///     layout.binding(),
///     vec![
///         DockPanel::new("photo", "Photo").closable(false),
///         DockPanel::new("folders", "Folders"),
///         DockPanel::new("search", "Search"),
///     ],
///     |id| -> AnyView { Box::new(Text::new(format!("Panel {id}"))) },
/// )
/// .on_end(|now| println!("{}", now.to_text()));
/// let mut ui = Ui::new(area, ravenrs_style::Theme::raven_dark());
/// ui.update();
/// ```
#[derive(Clone)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct DockArea {
    layout: Binding<DockLayout>,
    panels: Vec<DockPanel>,
    content: Rc<dyn Fn(&str) -> AnyView>,
    height: Option<f32>,
    pub(super) metrics: Metrics,
    movable: bool,
    auto_hide: bool,
    floatable: bool,
    free_placement: bool,
    on_documents_empty: Option<Rc<dyn Fn() -> AnyView>>,
    pub(super) tab_bar: DockTabBar,
    on_end: Option<OnEnd>,
    guard: Option<DockGuard>,
    /// The docks that show as rails, each with the width of the area it does below.
    collapse: Vec<(f32, DockSide)>,
    start: Option<Start>,
    on_restore: Option<Rc<dyn Fn()>>,
    label: Option<String>,
}

impl fmt::Debug for DockArea {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DockArea").field("panels", &self.panels).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl DockArea {
    /// These panels in the arrangement of `layout`, each showing what `content` makes for its id.
    pub fn new(
        layout: Binding<DockLayout>,
        panels: Vec<DockPanel>,
        content: impl Fn(&str) -> AnyView + 'static,
    ) -> Self {
        Self {
            layout,
            panels,
            content: Rc::new(content),
            height: None,
            metrics: Metrics {
                bar: crate::extras::SPLIT_BAR,
                toggle: TOGGLE,
                left: (140.0, 640.0),
                right: (140.0, 640.0),
                bottom: (90.0, 560.0),
                top: (60.0, 400.0),
                center_min: (200.0, 120.0),
                pane_min: 100.0,
            },
            movable: true,
            auto_hide: true,
            floatable: true,
            free_placement: false,
            on_documents_empty: None,
            tab_bar: DockTabBar::Always,
            on_end: None,
            guard: None,
            collapse: Vec::new(),
            start: None,
            on_restore: None,
            label: None,
        }
    }

    /// Its height, in logical pixels. Without it, it takes the room its parent has.
    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    /// The smallest and the largest a dock gets, in logical pixels.
    pub fn dock_limits(mut self, side: DockSide, min: f32, max: f32) -> Self {
        let limits = (min, max.max(min));
        match side {
            DockSide::Left => self.metrics.left = limits,
            DockSide::Right => self.metrics.right = limits,
            DockSide::Bottom => self.metrics.bottom = limits,
            DockSide::Top => self.metrics.top = limits,
            _ => {}
        }
        self
    }

    /// The width and the height the center keeps, which the docks do not take from it.
    pub fn center_min(mut self, width: f32, height: f32) -> Self {
        self.metrics.center_min = (width, height);
        self
    }

    /// The smallest a group gets when a bar inside a split moves.
    pub fn pane_min(mut self, min: f32) -> Self {
        self.metrics.pane_min = min;
        self
    }

    /// Whether panels change places (they do by default). Without it the tabs stay where the app
    /// put them, and only the sizes, the docks and closing are left.
    pub fn movable(mut self, movable: bool) -> Self {
        self.movable = movable;
        self
    }

    /// Whether the panels of the docks can hide at the edge of their dock (they can by default):
    /// a pin at the end of each strip of a dock, "Auto-hide" in the menu of its panels, and
    /// Ctrl+Alt+P (Cmd+Alt+P on a Mac). A hidden panel is a tab on a rail at that edge, which opens
    /// it over the rest, and its pin puts it back.
    pub fn auto_hide(mut self, on: bool) -> Self {
        self.auto_hide = on;
        self
    }

    /// Whether panels can float over the area in boxes of their own (they can by default): "Float"
    /// in the menu of a panel, Ctrl+Alt+F (Cmd+Alt+F on a Mac), or a tab let go over no target.
    /// A floating box takes other panels as tabs. It moves by its header, resizes by its edges, and
    /// goes back by its button, a double click on its header, Ctrl+Alt+F, or its header let go on a
    /// target. Without this, a drag lands on the target nearest the pointer.
    pub fn floatable(mut self, on: bool) -> Self {
        self.floatable = on;
        self
    }

    /// Lets documents and tools go anywhere, as when the area has no documents.
    pub fn free_placement(mut self, free: bool) -> Self {
        self.free_placement = free;
        self
    }

    /// What the center shows when nothing is in it, instead of a few words: a way to open or start
    /// a document. The panels that can come back are listed under it, as before.
    pub fn on_documents_empty(mut self, view: impl Fn() -> AnyView + 'static) -> Self {
        self.on_documents_empty = Some(Rc::new(view));
        self
    }

    /// When a group shows its tabs ([`DockTabBar::Always`] by default).
    pub fn tab_bar(mut self, tab_bar: DockTabBar) -> Self {
        self.tab_bar = tab_bar;
        self
    }

    /// Whether the strips that collapse the docks show (they do by default). Without them, the
    /// app does it with [`DockLayout::set_open`].
    pub fn edge_toggles(mut self, on: bool) -> Self {
        self.metrics.toggle = if on { TOGGLE } else { 0.0 };
        self
    }

    /// Runs when the arrangement settles: after a drop, a bar let go, a key, a tab, a dock or a
    /// panel. It is the moment to save.
    pub fn on_end(mut self, handler: impl Fn(&DockLayout) + 'static) -> Self {
        self.on_end = Some(Rc::new(handler));
        self
    }

    /// Asked before every change a person makes to the arrangement, with the arrangement before
    /// and after and what the change is; an `Err` refuses it and says why, beside the tab or at
    /// the top of the area, for a few seconds. A drag is asked once, when it is let go, and a
    /// refused bar goes back. What the app writes to the [`Binding`] itself is not asked.
    ///
    /// ```
    /// use ravenrs_reactive::State;
    /// use ravenrs_widgets::{AnyView, DockArea, DockChange, DockLayout, DockNode, DockPanel, Text};
    ///
    /// let layout = State::new(DockLayout::new().center(DockNode::tabs(["sales.rs"])));
    /// let unsaved = State::new(true);
    /// let area = DockArea::new(layout.binding(), vec![DockPanel::new("sales.rs", "sales.rs")], |id| -> AnyView {
    ///     Box::new(Text::new(id.to_owned()))
    /// })
    /// .on_change(move |_, _, change| match change {
    ///     DockChange::Close { panel } if unsaved.get() => Err(format!("{panel} has unsaved changes")),
    ///     _ => Ok(()),
    /// });
    /// ```
    pub fn on_change(
        mut self,
        guard: impl Fn(&DockLayout, &DockLayout, &DockChange) -> Result<(), String> + 'static,
    ) -> Self {
        self.guard = Some(Rc::new(guard));
        self
    }

    /// Shows these docks as rails while the area is narrower than `width`, in logical pixels, so
    /// the center has room. Their panels open over the rest from the rail, as hidden ones do, but
    /// have no pin: what puts them back is the width. The arrangement in the [`Binding`] and what
    /// [`on_change`](Self::on_change) and [`on_end`](Self::on_end) are given stay as the person left
    /// them, whatever the width. Call it again for other docks or another width. The center never
    /// collapses.
    ///
    /// ```
    /// use ravenrs_reactive::State;
    /// use ravenrs_widgets::{AnyView, DockArea, DockLayout, DockNode, DockPanel, DockSide, Text, Ui};
    ///
    /// let layout = State::new(
    ///     DockLayout::new().center(DockNode::tabs(["log"])).right(DockNode::tabs(["details"]), 300.0),
    /// );
    /// let before = layout.get();
    /// let panels = vec![DockPanel::new("log", "Log"), DockPanel::new("details", "Details")];
    /// let area = DockArea::new(layout.binding(), panels, |id| -> AnyView { Box::new(Text::new(id.to_owned())) })
    ///     .collapse_below(1100.0, [DockSide::Right]);
    /// let mut ui = Ui::new(area, ravenrs_style::Theme::raven_dark());
    /// ui.set_viewport(ravenrs_core::Size::new(1024.0, 700.0), 1.0);
    /// ui.update();
    /// assert_eq!(layout.get(), before, "the details are on a rail, and the arrangement is the same");
    /// ```
    pub fn collapse_below(mut self, width: f32, sides: impl IntoIterator<Item = DockSide>) -> Self {
        self.collapse.extend(sides.into_iter().map(|side| (width, side)));
        self
    }

    /// Makes the arrangement the app starts with. With it, "Restore layout" comes in the menu of
    /// every panel and at the end of the list of Ctrl+Tab, and puts the area back as `layout` says.
    /// It is asked as any change ([`DockChange::Restore`]), without a confirmation.
    pub fn default_layout(mut self, layout: impl Fn() -> DockLayout + 'static) -> Self {
        self.start = Some(Rc::new(layout));
        self
    }

    /// Runs after the area went back to its [`default_layout`](Self::default_layout), and after
    /// [`on_end`](Self::on_end): the moment to forget the arrangement that was saved.
    pub fn on_restore(mut self, handler: impl Fn() + 'static) -> Self {
        self.on_restore = Some(Rc::new(handler));
        self
    }

    /// What screen readers call the area, instead of the name in [`Labels`].
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub(super) fn panel(&self, id: &str) -> Option<&DockPanel> {
        self.panels.iter().find(|panel| panel.id == id)
    }

    pub(super) fn title_of<'a>(&'a self, id: &'a str) -> &'a str {
        self.panel(id).map_or(id, |panel| panel.title.as_str())
    }

    fn is_document(&self, id: &str) -> bool {
        self.panel(id).is_some_and(|panel| panel.kind == DockPanelKind::Document)
    }

    fn strip_height(&self, panels: usize) -> f32 {
        strip_height(self.tab_bar, panels)
    }

    /// The docks that show as rails in an area this wide.
    fn collapsed_at(&self, width: f32) -> Rc<[DockSide]> {
        self.collapse.iter().filter(|(below, _)| width < *below).map(|(_, side)| *side).collect()
    }
}

pub(super) fn strip_height(tab_bar: DockTabBar, panels: usize) -> f32 {
    match tab_bar {
        DockTabBar::Always => TAB_HEIGHT,
        DockTabBar::WhenSeveral if panels > 1 => TAB_HEIGHT,
        _ => 0.0,
    }
}

/// A key for something under the area that stays the same wherever it goes.
pub(super) fn key_of(kind: u8, text: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64 ^ u64::from(kind);
    for byte in text.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Places a node exactly where the geometry says.
pub(super) fn placed(rect: Rect) -> LayoutStyle {
    LayoutStyle {
        absolute: Some((rect.x(), rect.y())),
        width: Some(rect.width().max(0.0)),
        height: Some(rect.height().max(0.0)),
        min_width: Some(0.0),
        min_height: Some(0.0),
        align: Align::Stretch,
        ..LayoutStyle::stack(Axis::Vertical)
    }
}

/// Where things were last painted. What a drag aims at has to be compared with the pointer, and
/// a tab inside a strip that scrolls is known only then.
#[derive(Debug, Default)]
pub(super) struct Frames {
    pub(super) root: Cell<Rect>,
    pub(super) tabs: RefCell<HashMap<String, Rect>>,
    /// The last arrangement built, for what moves to start from.
    pub(super) shown: RefCell<Option<Rc<Shown>>>,
    /// Where what is in the hand was last shown, relative to the area.
    pub(super) look: RefCell<Option<settle::Look>>,
    pub(super) settle: RefCell<Settle>,
}

/// What the parts of one build share.
#[derive(Clone, Copy)]
pub(super) struct Parts<'a> {
    pub(super) layout: &'a DockLayout,
    pub(super) actions: &'a Actions,
    pub(super) frames: &'a Rc<Frames>,
    pub(super) drag: &'a State<Option<PanelDrag>>,
    pub(super) sizing: &'a State<Option<Sizing>>,
    pub(super) arranged: &'a Rc<Shown>,
}

/// A window being resized by an edge. One of the system has its boxes on the desktop, in logical
/// pixels of the screen it is on.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Sizing {
    pub(super) window: u32,
    pub(super) pressed_at: Point,
    pub(super) from: Rect,
    pub(super) rect: Rect,
    /// Desktop units in a logical pixel there.
    pub(super) unit: f32,
}

/// Why the app refused the last change, and where it shows.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Notice {
    pub(super) reason: String,
    /// The window it shows in, and its corner, relative to the panels there.
    pub(super) on: Over,
    pub(super) at: Point,
    /// When it first showed, which its first build learns.
    pub(super) since: Rc<Cell<Option<f64>>>,
}

/// Where each panel may go: documents to the center and tools to the docks, once the area has
/// documents and the app has not freed them.
#[derive(Clone, Default)]
pub(super) struct Places {
    kinds: Rc<HashMap<String, DockPanelKind>>,
    enforced: bool,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Places {
    fn of(area: &DockArea) -> Self {
        let kinds: HashMap<String, DockPanelKind> =
            area.panels.iter().map(|panel| (panel.id.clone(), panel.kind)).collect();
        let documents = kinds.values().any(|kind| *kind == DockPanelKind::Document);
        Self { kinds: Rc::new(kinds), enforced: documents && !area.free_placement }
    }

    /// Why this panel cannot go to that place, if it cannot.
    pub(super) fn refusal(&self, labels: &Labels, id: &str, side: DockSide) -> Option<String> {
        if !self.enforced {
            return None;
        }
        let document = self.kinds.get(id) == Some(&DockPanelKind::Document);
        match (document, side == DockSide::Center) {
            (true, false) => Some(labels.dock_documents_center.clone()),
            (false, true) => Some(labels.dock_tools_docks.clone()),
            _ => None,
        }
    }
}

/// The place a drop lands in.
fn target_side(layout: &DockLayout, target: &DockDrop) -> Option<DockSide> {
    match target {
        DockDrop::Side(side) | DockDrop::Outer(side) | DockDrop::Inner(side) => Some(*side),
        DockDrop::Tab { beside, .. } | DockDrop::Split { beside, .. } => layout.side_of(beside),
        DockDrop::Between { first, .. } => layout.side_of(first),
    }
}

/// The hidden panel open over the rest, and whether the pointer opened it by resting on its tab.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Opened {
    panel: String,
    by_hover: bool,
}

/// What the parts of the area change the arrangement through.
#[derive(Clone)]
pub(super) struct Actions {
    pub(super) layout: Binding<DockLayout>,
    on_end: Option<OnEnd>,
    guard: Option<DockGuard>,
    start: Option<Start>,
    on_restore: Option<Rc<dyn Fn()>>,
    /// The docks that show as rails because the area is too narrow for them.
    pub(super) collapsed: Rc<[DockSide]>,
    pub(super) notice: State<Option<Notice>>,
    /// What is painted around this part: in the window of the app, or in another.
    pub(super) frames: Rc<Frames>,
    /// What is painted in the area itself.
    pub(super) home: Rc<Frames>,
    pub(super) desk: Desk,
    /// The arrangement as a bar's drag found it, until the drag is let go.
    resizing: Rc<RefCell<Option<DockLayout>>>,
    pub(super) spoken: State<String>,
    /// The panel whose tab takes focus when it is next built.
    pub(super) focus: Rc<RefCell<Option<String>>>,
    /// The hidden panel open over the rest.
    pub(super) opened: State<Option<Opened>>,
    /// Whether focus goes into the panel that opens next.
    focus_open: Rc<Cell<bool>>,
    /// The tab of a rail the pointer is on.
    hover_tab: Rc<RefCell<Option<String>>>,
    pub(super) places: Places,
    /// The panels, the most lately used first, for Ctrl+Tab. Not saved.
    recent: Rc<RefCell<Vec<String>>>,
    /// Ctrl+Tab while Ctrl is held, in whichever window.
    switch: State<Option<Switch>>,
    pub(super) labels: Rc<Labels>,
    pub(super) metrics: Metrics,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Actions {
    /// Makes a change when it changes something and the app lets it, saying whether it was made.
    fn apply(&self, change: DockChange, edit: impl FnOnce(&mut DockLayout) -> bool) -> bool {
        self.forget_notice();
        let before = self.layout.get();
        let mut next = before.clone();
        if !edit(&mut next) || !self.allowed(&before, &next, &change) {
            return false;
        }
        if !matches!(
            change,
            DockChange::Activate { .. } | DockChange::Place { .. } | DockChange::Resize { .. }
        ) {
            settle::start(&self.home);
        } else {
            // It is there already.
            self.home.look.borrow_mut().take();
        }
        self.layout.set(next.clone());
        if let Some(on_end) = &self.on_end {
            on_end(&next);
        }
        if !matches!(change, DockChange::Close { .. })
            && let Some(panel) = change_panel(&change)
        {
            self.remember(panel);
        }
        true
    }

    /// The arrangement as it shows, with the docks the width collapses as rails.
    fn as_shown(&self) -> DockLayout {
        let layout = self.layout.get();
        if self.collapsed.is_empty() { layout } else { layout.collapsed(&self.collapsed) }
    }

    /// Goes back to the arrangement the app starts with, with focus on what shows in the center.
    fn restore(&self) {
        let Some(start) = &self.start else { return };
        let next = start();
        let front = next.node(DockSide::Center).and_then(DockNode::front).map(str::to_owned);
        let restored = self.apply(DockChange::Restore, |layout| {
            *layout = next;
            true
        });
        if !restored {
            return;
        }
        self.opened.set(None);
        *self.focus.borrow_mut() = front;
        self.desk.call(Over::Area);
        self.spoken.set(self.labels.dock_restored.clone());
        if let Some(on_restore) = &self.on_restore {
            on_restore();
        }
    }

    /// Puts a panel first in the order of use, for Ctrl+Tab.
    fn remember(&self, id: &str) {
        let mut recent = self.recent.borrow_mut();
        recent.retain(|other| other != id);
        recent.insert(0, id.to_owned());
    }

    /// The order Ctrl+Tab walks, starting with a panel of this window. The pointer goes to another
    /// window without using a panel there, and a quick press still leaves the one the person is in.
    fn order_from_here(&self, known: &[String]) -> Vec<String> {
        let mut order = switch_order(known, &self.layout.get(), &self.recent.borrow());
        let shown = self.as_shown();
        let is_here = |id: &String| self.desk.window_of(&shown, id) == self.desk.here;
        if order.first().is_some_and(|id| !is_here(id))
            && let Some(at) = order.iter().position(|id| is_here(id) && shown.is_active(id))
        {
            self.remember(&order[at]);
            order[..=at].rotate_right(1);
        }
        order
    }

    /// Brings a panel up wherever it is, for Ctrl+Tab: the front of its group, open over the
    /// rest if it is hidden, in front if it floats, and its window with the keyboard.
    fn go_to(&self, id: &str) {
        let layout = self.as_shown();
        let window = self.desk.window_of(&layout, id);
        let bring_up =
            || self.apply(DockChange::Activate { panel: id.to_owned() }, |layout| layout.activate(id));
        if layout.is_auto_hidden(id) {
            self.focus_open.set(true);
            self.opened.set(Some(Opened { panel: id.to_owned(), by_hover: false }));
        } else if layout.is_floating(id) {
            // Coming to the front is not a change to ask about; showing another tab is.
            if !layout.is_active(id) && !bring_up() {
                return;
            }
            self.raise(id);
            *self.focus.borrow_mut() = Some(id.to_owned());
        } else {
            let shown = bring_up();
            // Refused, the reason shows by its tab, unless that is in another window.
            if shown || window == self.desk.here {
                *self.focus.borrow_mut() = Some(id.to_owned());
            }
            if !shown {
                return;
            }
        }
        self.remember(id);
        self.desk.call(window);
    }

    /// Whether the app lets this change happen. A refusal shows its reason.
    fn allowed(&self, before: &DockLayout, after: &DockLayout, change: &DockChange) -> bool {
        let Some(guard) = &self.guard else { return true };
        match guard(before, after, change) {
            Ok(()) => true,
            Err(reason) => {
                let at = self.notice_at(change);
                self.notice.set(Some(Notice { reason, on: self.desk.here, at, since: Rc::default() }));
                false
            }
        }
    }

    /// Where the reason of a refusal shows: under the tab of the panel it is about, or else at the
    /// top of the area, and never past its right edge.
    pub(super) fn notice_at(&self, change: &DockChange) -> Point {
        let root = self.frames.root.get();
        let margin = 8.0;
        let panel = change_panel(change);
        let tab = panel.and_then(|panel| self.frames.tabs.borrow().get(panel).copied());
        let (x, y) = match tab {
            Some(tab) => (tab.x() - root.x(), tab.y() - root.y() + tab.height() + 4.0),
            None => (margin, margin),
        };
        // About as wide as a bubble gets, so it stays inside the area.
        let widest = 320.0;
        Point::new(x.min(root.width() - widest).max(margin), y)
    }

    /// Lets go of the reason of the last refusal, as a new gesture starts.
    pub(super) fn forget_notice(&self) {
        self.notice.set_if_changed(None);
    }

    /// Writes a size as a bar moves, remembering the arrangement from before the first move.
    fn resize(&self, edit: impl FnOnce(&mut DockLayout)) {
        let mut layout = self.layout.get();
        {
            let mut resizing = self.resizing.borrow_mut();
            if resizing.is_none() {
                *resizing = Some(layout.clone());
                self.forget_notice();
            }
        }
        edit(&mut layout);
        self.layout.set(layout);
    }

    /// Ends what a bar changed: asks the app once, and either saves it or puts the sizes back.
    fn settle_resize(&self, change: DockChange) {
        let Some(before) = self.resizing.borrow_mut().take() else { return };
        let after = self.layout.get();
        if before == after {
            return;
        }
        if self.allowed(&before, &after, &change) {
            if let Some(on_end) = &self.on_end {
                on_end(&after);
            }
        } else {
            self.layout.set(before);
        }
    }

    /// Whether this panel may not go there; if not, the reason shows by its tab.
    fn refuses(&self, id: &str, target: &DockDrop) -> bool {
        let layout = self.layout.get();
        let reason =
            target_side(&layout, target).and_then(|side| self.places.refusal(&self.labels, id, side));
        let Some(reason) = reason else { return false };
        let at = self.notice_at(&DockChange::Move { panel: id.to_owned(), to: target.clone() });
        self.notice.set(Some(Notice { reason, on: self.desk.here, at, since: Rc::default() }));
        true
    }

    /// Sends a panel somewhere, keeping focus on its tab and saying where it went.
    fn send(&self, id: &str, target: DockDrop) -> bool {
        if self.refuses(id, &target) {
            return false;
        }
        let change = DockChange::Move { panel: id.to_owned(), to: target.clone() };
        let moved = self.apply(change, |layout| layout.move_panel(id, target));
        if moved {
            *self.focus.borrow_mut() = Some(id.to_owned());
            if let Some(side) = self.layout.get().side_of(id) {
                self.spoken.set(self.labels.dock_moved_to(side));
            }
        }
        moved
    }

    pub(super) fn close(&self, id: &str, next: Option<String>, title: &str) -> bool {
        let closed = self.apply(DockChange::Close { panel: id.to_owned() }, |layout| layout.close(id));
        if closed {
            *self.focus.borrow_mut() = next;
            self.spoken.set(self.labels.dock_closed_name(title));
        }
        closed
    }

    fn reopen(&self, id: &str) {
        if self.apply(DockChange::Reopen { panel: id.to_owned() }, |layout| layout.reopen(id)) {
            *self.focus.borrow_mut() = Some(id.to_owned());
        }
    }

    /// Hides a panel at the edge of its dock, with focus going to its tab on the rail.
    fn hide(&self, id: &str, title: &str) -> bool {
        let side = self.layout.get().side_of(id);
        let hidden = self.apply(DockChange::AutoHide { panel: id.to_owned() }, |layout| layout.auto_hide(id));
        if hidden {
            *self.focus.borrow_mut() = Some(id.to_owned());
            if let Some(side) = side {
                self.spoken.set(self.labels.dock_hidden_name(title, side));
            }
        }
        hidden
    }

    /// Puts a hidden panel back in its dock, with focus on its tab there. Where the width hides the
    /// whole dock, there is nowhere to put it back.
    fn pin(&self, id: &str, title: &str) -> bool {
        if self.as_shown().auto_hidden_side(id).is_some_and(|side| self.collapsed.contains(&side)) {
            return false;
        }
        let pinned = self.apply(DockChange::Pin { panel: id.to_owned() }, |layout| layout.pin(id));
        if pinned {
            self.opened.set(None);
            *self.focus.borrow_mut() = Some(id.to_owned());
            self.spoken.set(self.labels.dock_pinned_name(title));
        }
        pinned
    }

    /// Lifts a panel out to float at `rect`, with focus on its header.
    pub(super) fn float(&self, id: &str, title: &str, rect: Rect) -> bool {
        let floated = self.apply(DockChange::Float { panel: id.to_owned() }, |layout| layout.float(id, rect));
        if floated {
            self.opened.set(None);
            *self.focus.borrow_mut() = Some(id.to_owned());
            self.spoken.set(self.labels.dock_floating_name(title));
        }
        floated
    }

    /// Takes a panel, or all of its `window`, out to a window of the system at `screen`.
    pub(super) fn open_window(&self, id: &str, title: &str, window: bool, screen: Rect) -> bool {
        let opened = self.apply(DockChange::OpenWindow { panel: id.to_owned() }, |layout| {
            // Where it would be without windows of the system.
            let inside = Rect::new(CASCADE, CASCADE, screen.width(), screen.height());
            if !window && !layout.float(id, inside) && !layout.is_floating(id) {
                return false;
            }
            layout.set_screen_rect(id, Some(screen));
            true
        });
        if opened {
            if let (false, Some(Tree::Window(made))) = (window, self.layout.get().tree_of(id)) {
                self.desk.adopt(made);
            }
            self.opened.set(None);
            *self.focus.borrow_mut() = Some(id.to_owned());
            self.spoken.set(self.labels.dock_floating_name(title));
        }
        opened
    }

    /// Moves or resizes a window of the system.
    pub(super) fn place_on_screen(&self, id: &str, screen: Rect) -> bool {
        self.apply(DockChange::Place { panel: id.to_owned() }, |layout| {
            let before = layout.screen_rect(id);
            layout.set_screen_rect(id, Some(screen));
            before.is_some() && before != Some(screen)
        })
    }

    /// Brings a window of the system back over the area.
    pub(super) fn bring_in(&self, id: &str, rect: Rect) -> bool {
        self.apply(DockChange::Place { panel: id.to_owned() }, |layout| {
            let outside = layout.screen_rect(id).is_some();
            layout.set_screen_rect(id, None);
            layout.set_floating_rect(id, rect);
            outside
        })
    }

    /// Lands what is held, with focus on it and where it went said.
    pub(super) fn land(&self, held: &Held, title: &str, to: &DockDrop) -> bool {
        let panel = held.front.clone();
        let change = if held.window || self.layout.get().is_floating(&panel) {
            DockChange::Dock { panel, to: to.clone() }
        } else {
            DockChange::Move { panel, to: to.clone() }
        };
        let landed = self.apply(change, |layout| match targets::dropped(layout, held, to, &self.metrics) {
            Some(next) => {
                *layout = next;
                true
            }
            None => false,
        });
        if landed {
            *self.focus.borrow_mut() = Some(held.front.clone());
            let layout = self.layout.get();
            if let Some(side) = layout.side_of(&held.front) {
                self.spoken.set(self.labels.dock_moved_to(side));
            } else {
                self.spoken.set(self.labels.dock_floating_name(title));
            }
        }
        landed
    }

    /// Puts all a window holds back, each panel where it came from, in one change.
    pub(super) fn dock_window(&self, panels: &[String], front: &str) -> bool {
        let layout = self.layout.get();
        let Some(home) = layout.floating_home(front) else { return false };
        let homes = panels.iter().filter_map(|id| Some((id, layout.floating_home(id)?)));
        if homes.into_iter().any(|(id, home)| self.refuses(id, &home)) {
            return false;
        }
        let docked = self.apply(DockChange::Dock { panel: front.to_owned(), to: home }, |layout| {
            let mut moved = false;
            for id in panels {
                if let Some(home) = layout.floating_home(id) {
                    moved |= layout.move_panel(id, home);
                }
            }
            moved
        });
        if docked {
            *self.focus.borrow_mut() = Some(front.to_owned());
            if let Some(side) = self.layout.get().side_of(front) {
                self.spoken.set(self.labels.dock_moved_to(side));
            }
        }
        docked
    }

    /// Moves or resizes a floating panel.
    pub(super) fn place(&self, id: &str, rect: Rect) -> bool {
        self.apply(DockChange::Place { panel: id.to_owned() }, |layout| {
            let before = layout.floating_rect(id);
            layout.set_floating_rect(id, rect);
            before != layout.floating_rect(id)
        })
    }

    /// Brings a floating panel in front of the others. Not a change to ask about or to save at
    /// once: the order goes with the next change that is saved.
    pub(super) fn raise(&self, id: &str) {
        let mut layout = self.layout.get();
        if layout.bring_to_front(id) {
            self.layout.set(layout);
        }
    }

    /// Opens a hidden panel over the rest, or lets it go back when it already shows.
    fn toggle_open(&self, id: &str) {
        if self.opened.peek().as_ref().is_some_and(|open| open.panel == id) {
            self.opened.set(None);
        } else {
            self.forget_notice();
            self.focus_open.set(true);
            self.opened.set(Some(Opened { panel: id.to_owned(), by_hover: false }));
        }
    }
}

/// Whether the key is the one that hides a panel or pins it back: Ctrl+Alt+P, or Cmd+Alt+P on a
/// Mac. With Alt, the P may come as another character, so the key without it counts too.
fn pin_key(key: &Key, modifiers: Modifiers) -> bool {
    let command = if crate::apple_keys() { modifiers.meta } else { modifiers.ctrl };
    let is_p = matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("p"))
        || modifiers.base_key.is_some_and(|c| c.eq_ignore_ascii_case(&'p'));
    command && modifiers.alt && !modifiers.shift && is_p
}

/// Whether the key is the one that floats a panel or docks it back: Ctrl+Alt+F, or Cmd+Alt+F on a
/// Mac.
pub(super) fn float_key(key: &Key, modifiers: Modifiers) -> bool {
    let command = if crate::apple_keys() { modifiers.meta } else { modifiers.ctrl };
    let is_f = matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("f"))
        || modifiers.base_key.is_some_and(|c| c.eq_ignore_ascii_case(&'f'));
    command && modifiers.alt && !modifiers.shift && is_f
}

/// Where a panel floats when it is lifted out without a pointer: in the middle of the area, as
/// large as it was, at most half the area, and a step down and right of each that floats already.
fn float_box(size: Size, was: Size, floating: usize) -> Rect {
    let width = was.width.max(FLOAT_MIN.width).min((size.width / 2.0).max(FLOAT_MIN.width));
    let height = was.height.max(FLOAT_MIN.height).min((size.height / 2.0).max(FLOAT_MIN.height));
    let step = CASCADE * floating as f32;
    let rect =
        Rect::new((size.width - width) / 2.0 + step, (size.height - height) / 2.0 + step, width, height);
    geometry::clamp_floating(rect, size, FLOAT_MIN)
}

/// Whether a panel can hide at the edge of where it is: only in a dock.
fn can_hide(area: &DockArea, layout: &DockLayout, id: &str) -> bool {
    area.auto_hide && layout.side_of(id).is_some_and(|side| DockSide::DOCKS.contains(&side))
}

/// The items of a panel's menu.
pub(super) fn panel_items(
    area: &DockArea,
    layout: &DockLayout,
    arranged: &Shown,
    actions: &Actions,
    id: &str,
) -> Vec<MenuItem> {
    let labels = &actions.labels;
    let mut items = Vec::new();
    if area.movable {
        // These menus are made on every build, so what each place allows is read off the tree
        // rather than tried on a copy of it.
        let own_group = arranged.group_of(id);
        let mut places = Vec::new();
        // A place it may not go shows greyed, with why.
        let mut barred = Vec::new();
        for side in DockSide::ALL_IN_MENU {
            if layout.side_of(id) == Some(side) {
                continue;
            }
            match actions.places.refusal(labels, id, side) {
                None => places.push((labels.dock_place(side).to_owned(), DockDrop::Side(side))),
                Some(reason) => barred.push((labels.dock_place(side).to_owned(), reason)),
            }
        }
        for group in arranged.groups() {
            if own_group.is_some_and(|own| std::ptr::eq(own, group)) {
                continue;
            }
            let Some(first) = group.panels.first() else { continue };
            if layout.side_of(first).is_some_and(|side| actions.places.refusal(labels, id, side).is_some()) {
                continue;
            }
            let shown = group.panels.get(group.active).unwrap_or(first);
            let target = DockDrop::Tab { beside: first.clone(), at: group.panels.len() };
            places.push((labels.dock_with_name(area.title_of(shown)), target));
        }
        if own_group.is_some_and(|own| own.panels.len() > 1) {
            let split = |edge| DockDrop::Split { beside: id.to_owned(), edge };
            places.push((labels.dock_split_right.clone(), split(DockEdge::Right)));
            places.push((labels.dock_split_below.clone(), split(DockEdge::Bottom)));
        }
        if !places.is_empty() || !barred.is_empty() {
            let mut item = MenuItem::new(labels.dock_move_to.clone());
            for (name, target) in places {
                let (actions, id) = (actions.clone(), id.to_owned());
                item = item.item(MenuItem::new(name).on_select(move || {
                    actions.send(&id, target.clone());
                }));
            }
            for (name, reason) in barred {
                item = item.item(MenuItem::new(name).disabled(reason));
            }
            items.push(item);
        }
    }
    if area.floatable && !layout.is_floating(id) {
        let (actions, owned, title) = (actions.clone(), id.to_owned(), area.title_of(id).to_owned());
        let was = arranged.group_of(id);
        let was = was.map_or(FLOAT_MIN, |group| group.rect.size);
        let rect = float_box(arranged.area.size, was, layout.floating_panels().len());
        items.push(MenuItem::new(labels.dock_float_item.clone()).on_select(move || {
            actions.float(&owned, &title, rect);
        }));
    }
    if area.floatable && actions.desk.supported() && layout.screen_rect(id).is_none() {
        let (actions, owned, title) = (actions.clone(), id.to_owned(), area.title_of(id).to_owned());
        let was = arranged.group_of(id).map_or(Rect::ZERO, |group| group.rect);
        let size = match layout.floating_rect(id) {
            Some(rect) => rect.size,
            None => float_box(arranged.area.size, was.size, 0).size,
        };
        items.push(MenuItem::new(labels.dock_open_window.clone()).on_select(move || {
            let screen = actions.desk.beside(actions.home.root.get(), was, size);
            actions.open_window(&owned, &title, false, screen);
        }));
    }
    if can_hide(area, layout, id) {
        let (actions, id, title) = (actions.clone(), id.to_owned(), area.title_of(id).to_owned());
        items.push(MenuItem::new(labels.dock_auto_hide_item.clone()).on_select(move || {
            actions.hide(&id, &title);
        }));
    }
    if area.panel(id).is_some_and(|panel| panel.closable) {
        let (closer, owned, title) = (actions.clone(), id.to_owned(), area.title_of(id).to_owned());
        items.push(MenuItem::new(labels.dock_close.clone()).on_select(move || {
            closer.close(&owned, None, &title);
        }));
    }
    let document = area.is_document(id);
    let own_group = arranged.group_of(id);
    let others: Vec<(String, String)> = own_group
        .map(|group| {
            group
                .panels
                .iter()
                .filter(|other| *other != id && area.panel(other).is_some_and(|panel| panel.closable))
                .map(|other| (other.clone(), area.title_of(other).to_owned()))
                .collect()
        })
        .unwrap_or_default();
    if document && !others.is_empty() {
        let closer = actions.clone();
        items.push(MenuItem::new(labels.dock_close_others.clone()).on_select(move || {
            // One by one, each asked; the first the app keeps stops the rest.
            for (other, title) in &others {
                if !closer.close(other, None, title) {
                    break;
                }
            }
        }));
    }
    if let Some(reopen) = reopen_item(area, layout, actions) {
        items.push(reopen);
    }
    if actions.start.is_some() {
        let restorer = actions.clone();
        items.push(MenuItem::new(labels.dock_restore.clone()).on_select(move || restorer.restore()));
    }
    items
}

/// The submenu of what can come back, if anything can.
fn reopen_item(area: &DockArea, layout: &DockLayout, actions: &Actions) -> Option<MenuItem> {
    let closed = offered_back(area, layout);
    if closed.is_empty() {
        return None;
    }
    let mut item = MenuItem::new(actions.labels.dock_reopen.clone());
    for id in closed {
        let (actions, owned) = (actions.clone(), id.to_owned());
        item =
            item.item(MenuItem::new(area.title_of(id).to_owned()).on_select(move || actions.reopen(&owned)));
    }
    Some(item)
}

/// The closed panels the menus offer back: not those that close for good.
fn offered_back<'a>(area: &DockArea, layout: &'a DockLayout) -> Vec<&'a str> {
    let gone = |id: &str| area.panel(id).is_some_and(|panel| panel.close_action == DockCloseAction::Remove);
    layout.closed_panels().into_iter().filter(|id| !gone(id)).collect()
}

/// A tab.
struct TabView<'a> {
    area: &'a DockArea,
    panel: &'a DockPanel,
    group: &'a GroupPlace,
    index: usize,
    on: bool,
    actions: &'a Actions,
    frames: &'a Rc<Frames>,
    drag: &'a State<Option<PanelDrag>>,
    arranged: &'a Rc<Shown>,
    roving: Roving,
}

impl View for TabView<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let (panel, on) = (self.panel, self.on);
        let hovered = cx.is_hover_within();
        let drag_now = self.drag.get().filter(|drag| drag.moving);
        let moving = drag_now.is_some();
        let dragged = drag_now.as_ref().is_some_and(|drag| drag.holds(&panel.id));
        let dashes = theme.color(Semantic::InkMuted);
        // It is in the hand, and leaves its room behind.
        let ink = if dragged {
            Color::TRANSPARENT
        } else {
            theme.color(if on { Semantic::Ink } else { Semantic::InkMuted })
        };
        let attrs = util::attrs(&theme, TextStyle::Callout, None);
        let title_width = (cx.measure_text(&panel.title, &attrs).width.ceil() + 1.0).min(TITLE_MAX_WIDTH);
        let gap = theme.spacing.s2;
        let right_pad = if panel.closable { theme.spacing.s1 } else { theme.spacing.s3 };
        let mut width = theme.spacing.s3 + right_pad + title_width;
        let mut parts = Vec::with_capacity(3);
        if let Some(icon) = panel.icon {
            parts.push(util::icon(cx, icon, 14.0, ink));
            width += 14.0 + gap;
        }
        let title = cx.text_truncated(
            &panel.title,
            &attrs,
            ink,
            LayoutStyle { width: Some(title_width), min_width: Some(0.0), ..LayoutStyle::leaf() },
        );
        cx.semantics(title, Semantics::hidden());
        parts.push(title);
        if panel.badge.is_some() {
            width += badge_width(cx, panel) + gap;
            if !dragged {
                parts.extend(badge_of(cx, panel));
            }
        }
        if panel.unsaved {
            width += UNSAVED_DOT + gap;
            if !dragged {
                parts.push(unsaved_dot(cx));
            }
        }
        let (id, group_panels) = (panel.id.clone(), &self.group.panels);
        // Whoever is beside it takes focus when it closes from the keyboard.
        let next = group_panels
            .get(self.index + 1)
            .or_else(|| self.index.checked_sub(1).and_then(|i| group_panels.get(i)))
            .cloned();
        if panel.closable {
            let (actions, id, title) = (self.actions.clone(), id.clone(), panel.title.clone());
            width += ButtonSize::Mini.height() + gap;
            let button = IconButton::new(IconName::X)
                .label(labels.dock_close_name(&panel.title))
                .size(ButtonSize::Mini)
                .on_click(move || {
                    actions.close(&id, None, &title);
                });
            if !dragged {
                parts.push(cx.child(&button));
            }
        }
        let fill = if dragged {
            Color::TRANSPARENT
        } else if on {
            theme.color(Semantic::Surface)
        } else if hovered {
            theme.color(Semantic::Ink).with_alpha(0.05)
        } else {
            Color::TRANSPARENT
        };
        let radius = theme.radii.sm;
        let (frames, recorded) = (self.frames.clone(), panel.id.clone());
        let node = cx.container(
            LayoutStyle {
                height: Some(TAB_HEIGHT),
                width: Some(width),
                min_width: Some(width),
                spacing: gap,
                padding: Insets { top: 0.0, bottom: 0.0, left: theme.spacing.s3, right: right_pad },
                align: Align::Center,
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &parts,
            Paint::Custom(Rc::new(move |frame, scene| {
                frames.tabs.borrow_mut().insert(recorded.clone(), frame);
                if dragged {
                    drag::dashed(tab_gap(frame), radius, 1.0, dashes, scene);
                } else if fill.a > 0.0 {
                    scene.push_quad(Quad::new(frame, fill).radius(radius));
                }
            })),
        );
        if moving {
            let slide = Transition::tween(TAB_SECONDS, Easing::EaseOut);
            cx.motion(node, Motion::new().layout(slide));
        }
        let (actions, to_show) = (self.actions.clone(), id.clone());
        cx.on_click(
            node,
            Rc::new(move || {
                let change = DockChange::Activate { panel: to_show.clone() };
                actions.apply(change, |layout| !layout.is_active(&to_show) && layout.activate(&to_show));
            }),
        );
        let refused = drag_now.as_ref().is_some_and(PanelDrag::refused);
        cx.cursor(
            node,
            match (dragged, refused) {
                (true, true) => CursorIcon::NotAllowed,
                (true, false) => CursorIcon::Grabbing,
                _ => CursorIcon::Pointer,
            },
        );
        cx.focusable(node, radius);
        let semantics = Semantics::new(Role::Tab).name(panel.title.clone()).selected(on);
        cx.semantics(
            node,
            match heard(panel, &labels) {
                Some(heard) => semantics.description(heard),
                None => semantics,
            },
        );
        cx.test_id(node, &format!("panel:{id}"));
        if self.actions.focus.borrow().as_deref() == Some(id.as_str()) {
            self.actions.focus.borrow_mut().take();
            cx.request_focus_node(node);
        }
        let movable = self.area.movable;
        if movable {
            let was = float_box(self.arranged.area.size, self.group.rect.size, 0).size;
            let dragger = Dragger {
                actions: self.actions.clone(),
                state: self.drag.clone(),
                shown: self.arranged.clone(),
                tab_bar: self.area.tab_bar,
                modifiers: cx.modifiers(),
                floats: self.area.floatable,
                panels: vec![id.clone()],
                front: id.clone(),
                title: panel.title.clone(),
                window: None,
                divided: false,
                size: was,
            };
            cx.on_drag(node, dragger.handler());
        }
        let (index, count) = (self.index, group_panels.len());
        let first = group_panels.first().cloned().unwrap_or_default();
        let (actions, called_off, closable) = (self.actions.clone(), self.drag.clone(), panel.closable);
        let title = panel.title.clone();
        let key_id = id.clone();
        let hides = can_hide(self.area, &self.actions.layout.get(), &id);
        let floats = self.area.floatable.then(|| {
            let floating = self.actions.layout.get().floating_panels().len();
            float_box(self.arranged.area.size, self.group.rect.size, floating)
        });
        let before: crate::KeyHandler = Rc::new(move |key, modifiers| {
            if *key == Key::Escape && called_off.peek().is_some() {
                drag::call_off(&actions, &called_off);
                return true;
            }
            if hides && pin_key(key, modifiers) {
                actions.hide(&key_id, &title);
                return true;
            }
            if let Some(rect) = floats
                && float_key(key, modifiers)
            {
                actions.float(&key_id, &title, rect);
                return true;
            }
            if *key == Key::Delete && closable {
                actions.close(&key_id, next.clone(), &title);
                return true;
            }
            if !movable {
                return false;
            }
            if let Some(side) = dock_key(key, modifiers) {
                actions.send(&key_id, DockDrop::Side(side));
                return true;
            }
            if let Some(to) = reorder::key_target(key, modifiers, index, count, false) {
                // A gap, as the layout counts them: past the tab itself it is one more.
                let at = if to > index { to + 1 } else { to };
                if actions.send(&key_id, DockDrop::Tab { beside: first.clone(), at }) {
                    actions.spoken.set(actions.labels.moved_to_position(to + 1, count));
                }
            }
            reorder::is_move_key(key, modifiers)
        });
        let (actions, panels) = (self.actions.clone(), group_panels.clone());
        let opens: Rc<dyn Fn(usize)> = Rc::new(move |to| {
            if let Some(id) = panels.get(to) {
                actions.apply(DockChange::Activate { panel: id.clone() }, |layout| layout.activate(id));
            }
        });
        self.roving.wire_with(cx, node, Some(opens), Some(before));
        node
    }
}

/// Which place Alt and Shift with an arrow send a panel to, or with Enter, the center.
fn dock_key(key: &Key, modifiers: Modifiers) -> Option<DockSide> {
    if !(modifiers.alt && modifiers.shift) {
        return None;
    }
    match key {
        Key::ArrowLeft => Some(DockSide::Left),
        Key::ArrowRight => Some(DockSide::Right),
        Key::ArrowDown => Some(DockSide::Bottom),
        Key::ArrowUp => Some(DockSide::Top),
        Key::Enter => Some(DockSide::Center),
        _ => None,
    }
}

/// A tab with its menu.
struct TabWithMenu<'a> {
    strip: &'a Strip<'a>,
    index: usize,
    focus_to: FocusTarget,
}

impl View for TabWithMenu<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let strip = self.strip;
        let Some(panel) = strip.group.panels.get(self.index).and_then(|id| strip.area.panel(id)) else {
            return cx.empty();
        };
        let view = TabView {
            area: strip.area,
            panel,
            group: strip.group,
            index: self.index,
            on: self.index == strip.group.active,
            actions: strip.actions,
            frames: strip.frames,
            drag: strip.drag,
            arranged: strip.arranged,
            roving: Roving {
                index: self.index,
                count: strip.group.panels.len(),
                focus_to: self.focus_to.clone(),
            },
        };
        let mut menu = ContextMenu::new(view);
        for item in panel_items(strip.area, strip.layout, strip.arranged, strip.actions, &panel.id) {
            menu = menu.item(item);
        }
        menu.build(cx)
    }
}

/// The tabs of a group, and the button with the menu of the one that shows.
pub(super) struct Strip<'a> {
    area: &'a DockArea,
    group: &'a GroupPlace,
    layout: &'a DockLayout,
    actions: &'a Actions,
    frames: &'a Rc<Frames>,
    drag: &'a State<Option<PanelDrag>>,
    arranged: &'a Rc<Shown>,
    /// In the header of a window, which has its own ground.
    bare: bool,
}

/// What is in a row of tabs during a drag.
enum Place {
    /// The tab of the panel at this index of the group.
    Tab(usize),
    /// The room for what is in the hand, this wide.
    Gap(f32),
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Strip<'_> {
    /// The tabs as they show: what is in the hand has its room where it would land.
    fn in_order(&self) -> Vec<Place> {
        let panels = &self.group.panels;
        let mut places: Vec<Place> = (0..panels.len()).map(Place::Tab).collect();
        let Some(drag) = self.drag.get().filter(|drag| drag.moving && !drag.refused()) else {
            return places;
        };
        let Some(On::Tabs { group, at }) = drag.found.aim.as_ref().map(|aim| &aim.on) else { return places };
        if !panels.contains(group) {
            return places;
        }
        let held = |id: &String| drag.holds(id);
        let own = panels.iter().position(held);
        // The place counts the tabs that stay.
        let staying = (0..panels.len()).filter(|index| panels.get(*index).is_some_and(|id| !held(id)));
        let staying: Vec<usize> = staying.collect();
        let before = staying.get(*at).copied();
        match own {
            Some(own) => {
                places = staying.into_iter().map(Place::Tab).collect();
                places.insert((*at).min(places.len()), Place::Tab(own));
            }
            None => places.insert(before.unwrap_or(panels.len()), Place::Gap(drag.held.tab)),
        }
        places
    }
}

/// The tabs of a row, each with the identity of its panel: one that changes places in the middle
/// of a drag is still the one the pointer holds.
struct StripRow<'a>(Vec<(u64, StripItem<'a>)>);

impl ViewSeq for StripRow<'_> {
    fn build_each(&self, cx: &mut BuildCx<'_>, out: &mut Vec<NodeId>) {
        for (key, item) in &self.0 {
            out.push(cx.keyed_child(*key, item));
        }
    }
}

/// A tab, or the room for one.
enum StripItem<'a> {
    Tab(TabWithMenu<'a>),
    Gap(f32),
}

impl View for StripItem<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        match self {
            Self::Tab(tab) => tab.build(cx),
            Self::Gap(width) => {
                let theme = *cx.theme();
                let accent = theme.color(Semantic::Accent);
                let radius = theme.radii.md;
                let node = cx.container(
                    LayoutStyle {
                        height: Some(TAB_HEIGHT),
                        width: Some(*width),
                        min_width: Some(*width),
                        ..LayoutStyle::leaf()
                    },
                    &[],
                    Paint::Custom(Rc::new(move |frame, scene| {
                        let fill = Quad::new(tab_gap(frame), accent.with_alpha(0.18));
                        scene.push_quad(fill.radius(radius).border(1.0, accent));
                    })),
                );
                cx.semantics(node, Semantics::hidden());
                node
            }
        }
    }
}

/// The box a tab leaves behind in its row.
fn tab_gap(frame: Rect) -> Rect {
    Rect::new(frame.x(), frame.y() + 2.0, frame.width(), (frame.height() - 4.0).max(0.0))
}

impl View for Strip<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let focus_to = util::roving_cell(cx, None);
        let tabs: Vec<(u64, StripItem<'_>)> = self
            .in_order()
            .into_iter()
            .map(|place| match place {
                Place::Tab(index) => {
                    let id = self.group.panels.get(index).map(String::as_str).unwrap_or_default();
                    let tab = TabWithMenu { strip: self, index, focus_to: focus_to.clone() };
                    (key_of(KEY_PANEL, id), StripItem::Tab(tab))
                }
                Place::Gap(width) => (key_of(KEY_STRIP, "gap"), StripItem::Gap(width)),
            })
            .collect();
        let tabs = cx.child(
            &ScrollEdgeArrow::new(StripRow(tabs)).spacing(2.0).fade(Semantic::Canvas).height(TAB_HEIGHT),
        );
        let tabs = cx.container(
            LayoutStyle {
                grow: 1.0,
                min_width: Some(0.0),
                align: Align::Stretch,
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &[tabs],
            Paint::None,
        );
        cx.semantics(tabs, Semantics::new(Role::TabList).name(labels.dock_tabs_name.clone()));
        let mut nodes = vec![tabs];
        let shown = self.group.panels.get(self.group.active).map(String::as_str).unwrap_or_default();
        if can_hide(self.area, self.layout, shown) {
            let title = self.area.title_of(shown).to_owned();
            let (actions, id, named) = (self.actions.clone(), shown.to_owned(), title.clone());
            let pin = IconButton::new(IconName::Pin)
                .label(labels.dock_auto_hide_name(&title))
                .style(ButtonStyle::Ghost)
                .size(ButtonSize::Mini)
                .on_click(move || {
                    actions.hide(&id, &named);
                });
            nodes.push(cx.child(&pin));
        }
        let items = panel_items(self.area, self.layout, self.arranged, self.actions, shown);
        if !items.is_empty() {
            let entries: Vec<Entry> = items.into_iter().map(Entry::Item).collect();
            nodes.push(
                cx.child(&Options { entries, name: labels.dock_options_name(self.area.title_of(shown)) }),
            );
        }
        cx.container(
            LayoutStyle {
                height: Some(TAB_HEIGHT),
                min_width: Some(0.0),
                grow: if self.bare { 1.0 } else { 0.0 },
                align: Align::Center,
                spacing: theme.spacing.s1,
                padding: Insets { top: 0.0, bottom: 0.0, left: 0.0, right: theme.spacing.s1 },
                align_self: Some(Align::Stretch),
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &nodes,
            if self.bare { Paint::None } else { Paint::Quad(QuadPaint::new(theme.color(Semantic::Canvas))) },
        )
    }
}

/// The button at the end of a strip, so that all a tab's menu has is reached from the keyboard.
pub(super) struct Options {
    pub(super) entries: Vec<Entry>,
    pub(super) name: String,
}

impl View for Options {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        menu_trigger(
            cx,
            &self.entries,
            IconName::Ellipsis,
            ButtonStyle::Ghost,
            ButtonSize::Mini,
            self.name.clone(),
        )
    }
}

/// The arrow that points the way a dock will go: out to hide when it is open, in to show.
fn way(side: DockSide, open: bool) -> IconName {
    match (side, open) {
        (DockSide::Left, true) | (DockSide::Right, false) => IconName::ChevronLeft,
        (DockSide::Left, false) | (DockSide::Right, true) => IconName::ChevronRight,
        (DockSide::Top, true) => IconName::ChevronUp,
        (DockSide::Top, false) => IconName::ChevronDown,
        (_, true) => IconName::ChevronDown,
        (_, false) => IconName::ChevronUp,
    }
}

/// The strip that collapses a dock and brings it back.
struct EdgeToggle {
    rect: Rect,
    side: DockSide,
    open: bool,
    actions: Actions,
}

impl View for EdgeToggle {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let lit = cx.is_hovered() || cx.is_focus_visible();
        let icon = way(self.side, self.open);
        let ink = theme.color(if lit { Semantic::Ink } else { Semantic::InkMuted });
        let glyph = util::icon(cx, icon, 10.0, ink);
        cx.semantics(glyph, Semantics::hidden());
        let fill = if lit { theme.color(Semantic::Ink).with_alpha(0.06) } else { Color::TRANSPARENT };
        let node = cx.container(
            LayoutStyle { align: Align::Center, justify: Justify::Center, ..placed(self.rect) },
            &[glyph],
            Paint::Quad(QuadPaint::new(fill)),
        );
        let (actions, side, open) = (self.actions.clone(), self.side, self.open);
        cx.on_click(
            node,
            Rc::new(move || {
                actions.apply(DockChange::Collapse { side, open: !open }, |layout| {
                    layout.set_open(side, !open);
                    true
                });
            }),
        );
        cx.cursor(node, CursorIcon::Pointer);
        cx.focusable(node, 2.0);
        let name = if open { labels.dock_hide_name(self.side) } else { labels.dock_show_name(self.side) };
        cx.semantics(node, Semantics::new(Role::Button).name(name).expanded(open));
        node
    }
}

/// What shows when the center holds nothing: the words, and a way back for each closed panel.
struct EmptyCenter<'a> {
    area: &'a DockArea,
    layout: &'a DockLayout,
    actions: &'a Actions,
    rect: Rect,
}

impl View for EmptyCenter<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let attrs = util::attrs(&theme, TextStyle::Callout, None);
        let words = match &self.area.on_documents_empty {
            Some(view) => {
                let view = view();
                cx.child(view.as_ref())
            }
            None => cx.text(&labels.dock_empty, &attrs, theme.color(Semantic::InkMuted), LayoutStyle::leaf()),
        };
        let mut buttons = Vec::new();
        for id in offered_back(self.area, self.layout) {
            let (actions, owned) = (self.actions.clone(), id.to_owned());
            let button = Button::new(self.area.title_of(id).to_owned())
                .style(ButtonStyle::Secondary)
                .size(ButtonSize::Small)
                .on_click(move || actions.reopen(&owned));
            buttons.push(cx.keyed_child(key_of(KEY_PANEL, id), &button));
        }
        let row = cx.container(
            LayoutStyle {
                wrap: true,
                spacing: theme.spacing.s2,
                justify: Justify::Center,
                align_self: Some(Align::Stretch),
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &buttons,
            Paint::None,
        );
        cx.container(
            LayoutStyle {
                align: Align::Center,
                justify: Justify::Center,
                spacing: theme.spacing.s3,
                padding: Insets::uniform(theme.spacing.s5),
                ..placed(self.rect)
            },
            &[words, row],
            Paint::None,
        )
    }
}

impl View for DockArea {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let drag: State<Option<PanelDrag>> = cx.use_state(|| None);
        let sizing: State<Option<Sizing>> = cx.use_state(|| None);
        let switch: State<Option<Switch>> = cx.use_state(|| None);
        let recent: Rc<RefCell<Vec<String>>> =
            cx.use_state(|| Rc::new(RefCell::new(Vec::new()))).peek().clone();
        let spoken: State<String> = cx.use_state(String::new);
        let frames: Rc<Frames> = cx.use_state(|| Rc::new(Frames::default())).peek().clone();
        let focus: Rc<RefCell<Option<String>>> = cx.use_state(|| Rc::new(RefCell::new(None))).peek().clone();
        let known: Vec<&str> = self.panels.iter().map(|panel| panel.id.as_str()).collect();
        let mut layout = self.layout.get();
        // From here on what was saved fits what exists, and it is saved that way next time.
        let desk = Desk::of(cx);
        if layout.reconcile(&known) | desk.reopen(&mut layout) {
            self.layout.set(layout.clone());
        }
        // Known from the second build on; until then the window is the best guess there is.
        let size = cx.scroll_viewport().unwrap_or_else(|| {
            let window = cx.viewport();
            Size::new(window.width, self.height.unwrap_or(window.height))
        });
        // What shows from here on. The changes go to the arrangement as the person has it.
        let collapsed = self.collapsed_at(size.width);
        if !collapsed.is_empty() {
            layout = layout.collapsed(&collapsed);
        }
        let notice: State<Option<Notice>> = cx.use_state(|| None);
        let opened: State<Option<Opened>> = cx.use_state(|| None);
        let focus_open: Rc<Cell<bool>> = cx.use_state(|| Rc::new(Cell::new(false))).peek().clone();
        let hover_tab: Rc<RefCell<Option<String>>> =
            cx.use_state(|| Rc::new(RefCell::new(None))).peek().clone();
        let resizing: Rc<RefCell<Option<DockLayout>>> =
            cx.use_state(|| Rc::new(RefCell::new(None))).peek().clone();
        let actions = Actions {
            layout: self.layout.clone(),
            on_end: self.on_end.clone(),
            guard: self.guard.clone(),
            start: self.start.clone(),
            on_restore: self.on_restore.clone(),
            collapsed,
            notice: notice.clone(),
            frames: frames.clone(),
            home: frames.clone(),
            desk,
            resizing,
            spoken: spoken.clone(),
            focus,
            opened: opened.clone(),
            focus_open,
            hover_tab,
            places: Places::of(self),
            recent: recent.clone(),
            switch,
            labels: labels.clone(),
            metrics: self.metrics,
        };
        let arranged = Rc::new(self.arrange(cx, &actions.desk, &layout, size, sizing.get().as_ref()));
        let parts = Parts {
            layout: &layout,
            actions: &actions,
            frames: &frames,
            drag: &drag,
            sizing: &sizing,
            arranged: &arranged,
        };
        let settling = Settling::now(cx, &frames);
        let hand = self.in_hand(cx, parts);
        let main = &arranged.area;
        let mut nodes = Vec::with_capacity(main.groups.len() * 2 + main.bars.len() + 5);
        for group in &main.groups {
            nodes.push(self.build_group(cx, group, settling.group(group), parts));
        }
        if settling.done() {
            for bar in &main.bars {
                nodes.push(self.build_bar(cx, bar, bar.rect, parts));
            }
        }
        for (side, rect) in &main.toggles {
            let toggle = EdgeToggle {
                rect: *rect,
                side: *side,
                open: layout.is_open(*side),
                actions: actions.clone(),
            };
            nodes.push(cx.keyed_child(key_of(KEY_TOGGLE, labels.dock_place(*side)), &toggle));
        }
        let mut rails = Vec::with_capacity(main.rails.len());
        for (side, rect) in &main.rails {
            let rail = Rail {
                area: self,
                side: *side,
                rect: *rect,
                layout: &layout,
                actions: &actions,
                frames: &frames,
                drag: &drag,
                arranged: &arranged,
            };
            let node = cx.keyed_child(key_of(KEY_RAIL, labels.dock_place(*side)), &rail);
            nodes.push(node);
            rails.push((*side, node, *rect));
        }
        self.open_hidden(cx, &layout, &actions, &rails, size);
        if layout.node(DockSide::Center).is_none() {
            let empty = EmptyCenter { area: self, layout: &layout, actions: &actions, rect: main.center };
            nodes.push(cx.child(&empty));
        }
        let lifted = self.build_windows(cx, parts, &settling, hand.as_ref(), &mut nodes);
        self.build_guide(cx, parts, &mut nodes);
        self.build_flying(cx, &settling, &arranged, &mut nodes);
        self.switch_panels(cx, parts, &mut nodes);
        self.build_notice(cx, &actions, &mut nodes);
        let announcement = spoken.get();
        nodes.push(reorder::announcer(cx, announcement));
        let recorded = frames.clone();
        self.build_hand(cx, parts, hand, lifted, &mut nodes);
        self.build_natives(cx, parts);
        *frames.shown.borrow_mut() = Some(arranged.clone());
        let node = cx.container(
            LayoutStyle {
                height: self.height,
                grow: if self.height.is_none() { 1.0 } else { 0.0 },
                min_width: Some(0.0),
                min_height: Some(0.0),
                align_self: Some(Align::Stretch),
                overflow_hidden: true,
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &nodes,
            Paint::Custom(Rc::new(move |frame, scene| {
                recorded.root.set(frame);
                scene.push_quad(Quad::new(frame, theme.color(Semantic::Canvas)));
            })),
        );
        cx.report_frame(node);
        cx.clip(node);
        if self.height.is_none() {
            cx.fills(node);
        }
        let name = self.label.clone().unwrap_or_else(|| labels.dock_area_name.clone());
        cx.semantics(node, Semantics::new(Role::Group).name(name));
        node
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose(part = "part1"))]
impl DockArea {
    /// Why the app refused the last change, until the next gesture or a few seconds on.
    pub(super) fn build_notice(&self, cx: &mut BuildCx<'_>, actions: &Actions, nodes: &mut Vec<NodeId>) {
        let Some(shown) = actions.notice.get().filter(|notice| notice.on == actions.desk.here) else {
            return;
        };
        let theme = *cx.theme();
        let now = cx.now();
        let since = shown.since.get().unwrap_or_else(|| {
            shown.since.set(Some(now));
            now
        });
        if now >= since + NOTICE_SECONDS {
            actions.notice.set(None);
            return;
        }
        cx.wake_at(since + NOTICE_SECONDS);
        let (tone, ink) = (theme.color(Semantic::Warning), theme.color(Semantic::Ink));
        let fill = theme.color(Semantic::SurfaceElevated);
        nodes.push(util::bubble(cx, IconName::TriangleAlert, tone, &shown.reason, shown.at, ink, fill));
    }

    /// Ctrl+Tab and Ctrl+Shift+Tab, in the window of the area and in those of the system: a quick
    /// press goes back to the panel used before, a longer one shows the list, Tab walks it while
    /// Ctrl is held, and letting Ctrl go opens what is chosen. The way back to the arrangement the
    /// app starts with is after the last panel, and only a list that was on the screen gets there.
    pub(super) fn switch_panels(&self, cx: &mut BuildCx<'_>, parts: Parts<'_>, nodes: &mut Vec<NodeId>) {
        let Parts { layout, actions, arranged, .. } = parts;
        let (switch, here) = (&actions.switch, actions.desk.here);
        let known: Vec<String> = self.panels.iter().map(|panel| panel.id.clone()).collect();
        let restores = self.start.is_some();
        let step = {
            let actions = actions.clone();
            move |by: isize| {
                // One left in another window is over: the keyboard is here now.
                let now = actions.switch.get().filter(|going| going.on == here);
                match now {
                    None => {
                        let order = actions.order_from_here(&known);
                        if order.len() < 2 {
                            return;
                        }
                        let index = if by > 0 { 1 } else { order.len() - 1 };
                        let started = Switch { on: here, order, index, since: None, shown: false };
                        actions.switch.set(Some(started));
                    }
                    Some(mut going) => {
                        let stops = going.order.len() + usize::from(restores && going.shown);
                        let count = stops as isize;
                        going.index = (going.index as isize + by).rem_euclid(count) as usize;
                        going.shown = true;
                        actions.switch.set(Some(going));
                    }
                }
            }
        };
        let step = Rc::new(step);
        let back = step.clone();
        // With Shift first: the plain one would take Shift too.
        cx.shortcut_with_shift(Key::Tab, true, Rc::new(move || back(-1)));
        cx.shortcut(Key::Tab, true, Rc::new(move || step(1)));
        let Some(mut going) = switch.get() else { return };
        if going.on != here {
            let open = arranged.natives.iter().any(|native| going.on == Over::Window(native.inner.id));
            // The window it was in closed, and nobody is left there to end it.
            if here == Over::Area && !open {
                switch.set(None);
            }
            return;
        }
        for command in [true, false] {
            let stop = switch.clone();
            cx.shortcut(Key::Escape, command, Rc::new(move || stop.set(None)));
        }
        let held = cx.held();
        let now = cx.now();
        let since = *going.since.get_or_insert(now);
        if !(held.ctrl || held.meta) {
            switch.set(None);
            match going.order.get(going.index) {
                Some(id) => actions.go_to(id),
                None => actions.restore(),
            }
            return;
        }
        if !going.shown && now >= since + QUICK_SWITCH {
            going.shown = true;
        }
        if !going.shown {
            cx.wake_at(since + QUICK_SWITCH);
        }
        if switch.peek().as_ref() != Some(&going) {
            switch.set(Some(going.clone()));
        }
        if going.shown {
            let window = cx.viewport();
            let (width, only) = match here {
                Over::Area => (SWITCHER_WIDTH, None),
                _ => self.switcher_room(window, &going),
            };
            let lines = going.order.len() + usize::from(restores);
            let lines = only.as_ref().map_or(lines, |only| only.len());
            let height = (lines + 1) as f32 * SWITCHER_LINE + SWITCHER_FRAME;
            let top = ((window.height - height) / 2.0).max(SWITCHER_MARGIN);
            let at = Point::new((window.width - width) / 2.0, top);
            let anchor = cx.empty();
            nodes.push(anchor);
            let list = Switcher { area: self, layout, switch: going, actions, width, only };
            let stop = switch.clone();
            cx.overlay(anchor, Placement::At(at), &list, Some(Rc::new(move || stop.set(None))));
        }
    }

    /// The room the list of Ctrl+Tab has in a window of the system, which may be much smaller than
    /// that of the app: how wide it is there and, when not all of it fits, the lines that show, with
    /// the one chosen among them.
    fn switcher_room(&self, window: Size, switch: &Switch) -> (f32, Option<Range<usize>>) {
        let width = SWITCHER_WIDTH.min(window.width - 2.0 * SWITCHER_MARGIN);
        let restores = usize::from(self.start.is_some());
        let documents = switch.order.iter().filter(|id| self.is_document(id)).count();
        let tallest = documents.max(switch.order.len() - documents) + restores;
        let fits = (window.height - 2.0 * SWITCHER_MARGIN - SWITCHER_FRAME) / SWITCHER_LINE - 1.0;
        let fits = fits.max(1.0) as usize;
        if width >= SWITCHER_WIDTH && tallest <= fits {
            return (width, None);
        }
        let first = (switch.index + 1).saturating_sub(fits);
        (width, Some(first..(first + fits).min(switch.order.len() + restores)))
    }

    /// The hidden panel that is open, over the rest beside its rail, if it is still hidden.
    fn open_hidden(
        &self,
        cx: &mut BuildCx<'_>,
        layout: &DockLayout,
        actions: &Actions,
        rails: &[(DockSide, NodeId, Rect)],
        size: Size,
    ) {
        let Some(open) = actions.opened.get() else { return };
        let side = layout.auto_hidden_side(&open.panel);
        let rail = side.and_then(|side| rails.iter().find(|(s, ..)| *s == side));
        let (Some(side), Some((_, anchor, rect)), Some(width)) =
            (side, rail, layout.auto_hidden_size(&open.panel))
        else {
            actions.opened.set(None);
            return;
        };
        let (length, room) = match side {
            DockSide::Top | DockSide::Bottom => (rect.width(), size.height),
            _ => (rect.height(), size.width),
        };
        let most = (room - OPEN_MARGIN).max(OPEN_MIN);
        let placement = match side {
            DockSide::Right => Placement::LeftStart,
            DockSide::Top => Placement::Below,
            DockSide::Bottom => Placement::Above,
            _ => Placement::Right,
        };
        let open_panel = OpenPanel {
            area: self,
            id: open.panel.clone(),
            side,
            size: width.clamp(OPEN_MIN, most),
            length,
            most,
            by_hover: open.by_hover,
            actions: actions.clone(),
        };
        let opened = actions.opened.clone();
        cx.flush_overlay(*anchor, placement, &open_panel, Some(Rc::new(move || opened.set(None))));
    }

    /// A group at `rect`: its tabs, unless the area shows none, and the panel that shows.
    pub(super) fn build_group(
        &self,
        cx: &mut BuildCx<'_>,
        group: &GroupPlace,
        rect: Rect,
        parts: Parts<'_>,
    ) -> NodeId {
        let mut nodes = Vec::with_capacity(2);
        let first = group.panels.first().map(String::as_str).unwrap_or_default();
        let always = matches!(group.tree, Tree::Window(_));
        if always || self.strip_height(group.panels.len()) > 0.0 {
            nodes.push(cx.keyed_child(key_of(KEY_STRIP, first), &self.strip(group, parts, false)));
        }
        nodes.push(self.build_body(cx, group, parts));
        let node = cx.container(placed(rect), &nodes, Paint::None);
        cx.clip(node);
        node
    }

    pub(super) fn strip<'a>(&'a self, group: &'a GroupPlace, parts: Parts<'a>, bare: bool) -> Strip<'a> {
        Strip {
            area: self,
            group,
            layout: parts.layout,
            actions: parts.actions,
            frames: parts.frames,
            drag: parts.drag,
            arranged: parts.arranged,
            bare,
        }
    }

    /// What the group shows. While its panel is in the hand, the one beside it.
    pub(super) fn build_body(&self, cx: &mut BuildCx<'_>, group: &GroupPlace, parts: Parts<'_>) -> NodeId {
        let drag = parts.drag.get();
        let out = |id: &String| drag.as_ref().is_some_and(|drag| drag.lifts(id));
        let active = group.active.min(group.panels.len().saturating_sub(1));
        let shown = (active..group.panels.len())
            .chain((0..active).rev())
            .filter_map(|index| group.panels.get(index))
            .find(|id| !out(id));
        let body = self.build_content(cx, shown.map(String::as_str));
        if shown.is_none() && !group.panels.is_empty() {
            // All of it is in the hand: the place stays, faint, until it is let go.
            let faint = Effect::IDENTITY.with_opacity(EMPTIED);
            cx.motion(body, Motion::new().effect(faint, Transition::Instant));
        }
        body
    }

    /// A panel, under the area itself and by id: what it keeps goes with it to any group or window.
    pub(super) fn build_content(&self, cx: &mut BuildCx<'_>, id: Option<&str>) -> NodeId {
        let surface = cx.theme().color(Semantic::Surface);
        let content = id.map(|id| {
            let content = (self.content)(id);
            cx.keyed_child(key_of(KEY_PANEL, id), content.as_ref())
        });
        let body = cx.container(
            LayoutStyle {
                grow: 1.0,
                height: Some(0.0),
                min_height: Some(0.0),
                min_width: Some(0.0),
                align: Align::Stretch,
                overflow_hidden: true,
                ..LayoutStyle::stack(Axis::Vertical)
            },
            content.as_slice(),
            Paint::Quad(QuadPaint::new(surface)),
        );
        cx.clip(body);
        if let Some(id) = id {
            cx.semantics(body, Semantics::new(Role::TabPanel).name(self.title_of(id).to_owned()));
        }
        body
    }

    /// The bar between two parts, shown at `rect`.
    pub(super) fn build_bar(
        &self,
        cx: &mut BuildCx<'_>,
        bar: &BarPlace,
        rect: Rect,
        parts: Parts<'_>,
    ) -> NodeId {
        let actions = parts.actions;
        let labels = cx.labels();
        let value = bar.value;
        let (name, key, inverted) = match &bar.kind {
            BarKind::Dock(side) => (
                labels.dock_resize_name(*side),
                format!("{side:?}"),
                matches!(side, DockSide::Right | DockSide::Bottom),
            ),
            BarKind::Split { tree, path, index, names, .. } => (
                labels.dock_resize_between(self.title_of(&names.0), self.title_of(&names.1)),
                format!("{tree:?}{path:?}{index}"),
                false,
            ),
        };
        let (kind, writer) = (bar.kind.clone(), actions.clone());
        let change = match &bar.kind {
            BarKind::Dock(side) | BarKind::Split { tree: Tree::Side(side), .. } => {
                DockChange::Resize { side: *side }
            }
            BarKind::Split { names, .. } => DockChange::Place { panel: names.0.clone() },
        };
        let binding = Binding::new(
            move || value,
            move |next: f32| {
                writer.resize(|layout| match &kind {
                    BarKind::Dock(side) => layout.set_size(*side, next),
                    BarKind::Split { tree, path, index, both, .. } => {
                        layout.resize_tree(*tree, path, *index, next, *both);
                    }
                });
            },
        );
        let mut handle = SplitHandle::new(bar.axis, binding).range(bar.min, bar.max).label(name);
        if inverted {
            handle = handle.inverted();
        }
        let over = parts.drag.get().is_some_and(|drag| {
            !drag.refused() && drag.found.aim.is_some_and(|aim| aim.on == On::Bar(bar.rect))
        });
        let (ends, resets) = (actions.clone(), actions.clone());
        let (usual, done) = (bar.kind.clone(), change.clone());
        let handle =
            handle.highlighted(over).on_end(move || ends.settle_resize(change.clone())).on_reset(move || {
                settle::start(&resets.frames);
                resets.resize(|layout| match &usual {
                    BarKind::Dock(side) => layout.set_size(*side, DockLayout::usual_size(*side)),
                    BarKind::Split { tree, path, .. } => {
                        layout.even_split(*tree, path);
                    }
                });
                resets.settle_resize(done.clone());
            });
        let handle = cx.keyed_child(key_of(KEY_BAR, &key), &handle);
        // The bar stretches across its stack, so the stack goes the way the bar's own axis does.
        let style = LayoutStyle { axis: Some(bar.axis), ..placed(rect) };
        cx.container(style, &[handle], Paint::None)
    }
}

/// The rail at the edge of a dock, with a tab for each panel hidden there.
struct Rail<'a> {
    area: &'a DockArea,
    side: DockSide,
    rect: Rect,
    layout: &'a DockLayout,
    actions: &'a Actions,
    frames: &'a Rc<Frames>,
    drag: &'a State<Option<PanelDrag>>,
    arranged: &'a Rc<Shown>,
}

impl View for Rail<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let panels = self.layout.auto_hidden_panels(self.side);
        let focus_to = util::roving_cell(cx, None);
        let count = panels.len();
        let tabs: Vec<Keyed<RailTab<'_>>> = panels
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let roving = Roving { index, count, focus_to: focus_to.clone() };
                Keyed::new(key_of(KEY_RAIL_TAB, id), RailTab { rail: self, id: (*id).to_owned(), roving })
            })
            .collect();
        let tabs: Vec<NodeId> = tabs.iter().map(|tab| cx.child(tab)).collect();
        let across = matches!(self.side, DockSide::Top | DockSide::Bottom);
        let style = LayoutStyle {
            spacing: theme.spacing.s1,
            padding: if across {
                Insets { top: 0.0, bottom: 0.0, left: theme.spacing.s2, right: theme.spacing.s2 }
            } else {
                Insets { top: theme.spacing.s2, bottom: theme.spacing.s2, left: 0.0, right: 0.0 }
            },
            align: Align::Stretch,
            ..LayoutStyle {
                axis: Some(if across { Axis::Horizontal } else { Axis::Vertical }),
                ..placed(self.rect)
            }
        };
        let node = cx.container(style, &tabs, Paint::Quad(QuadPaint::new(theme.color(Semantic::Canvas))));
        cx.semantics(node, Semantics::new(Role::Toolbar).name(labels.dock_place(self.side).to_owned()));
        node
    }
}

/// The tab of a hidden panel on its rail: a click opens the panel over the rest, and so does the
/// pointer resting on it.
struct RailTab<'a> {
    rail: &'a Rail<'a>,
    id: String,
    roving: Roving,
}

impl View for RailTab<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let (rail, id) = (self.rail, self.id.clone());
        let actions = rail.actions;
        let title = rail.area.title_of(&id).to_owned();
        let on = actions.opened.get().is_some_and(|open| open.panel == id);
        let hovered = cx.is_hovered();
        // Resting on it opens it; leaving forgets when it started.
        let since: Rc<Cell<Option<f64>>> = cx.use_state(|| Rc::new(Cell::new(None))).peek().clone();
        if hovered {
            *actions.hover_tab.borrow_mut() = Some(id.clone());
            let now = cx.now();
            let start = since.get().unwrap_or_else(|| {
                since.set(Some(now));
                now
            });
            if !on && actions.opened.peek().is_none() {
                if now >= start + HOVER_OPEN {
                    actions.opened.set(Some(Opened { panel: id.clone(), by_hover: true }));
                } else {
                    cx.wake_at(start + HOVER_OPEN);
                }
            }
        } else {
            since.set(None);
            let mut tab = actions.hover_tab.borrow_mut();
            if tab.as_deref() == Some(id.as_str()) {
                *tab = None;
            }
        }
        let across = matches!(rail.side, DockSide::Top | DockSide::Bottom);
        let words = Text::new(title.clone()).style(TextStyle::Callout);
        let words =
            if across { cx.child(&words) } else { cx.child(&QuarterTurn::new(words, Turn::Clockwise)) };
        cx.semantics(words, Semantics::hidden());
        let panel = rail.area.panel(&id);
        let mut inside = vec![words];
        if let Some(badge) = panel.and_then(pill) {
            let key = key_of(KEY_BADGE, &id);
            let badge = if across {
                cx.keyed_child(key, &badge)
            } else {
                cx.keyed_child(key, &QuarterTurn::new(badge, Turn::Clockwise))
            };
            cx.semantics(badge, Semantics::hidden());
            inside.push(badge);
        }
        if panel.is_some_and(|panel| panel.unsaved) {
            inside.push(unsaved_dot(cx));
        }
        let accent = theme.color(Semantic::Accent);
        let fill = if on || hovered { theme.color(Semantic::Surface) } else { Color::TRANSPARENT };
        let side = rail.side;
        let (frames, recorded) = (rail.frames.clone(), id.clone());
        let radius = theme.radii.sm;
        let node = cx.container(
            LayoutStyle {
                padding: if across {
                    Insets::symmetric(0.0, theme.spacing.s3)
                } else {
                    Insets::symmetric(theme.spacing.s3, 0.0)
                },
                align: Align::Center,
                justify: Justify::Center,
                spacing: theme.spacing.s1,
                ..LayoutStyle::stack(if across { Axis::Horizontal } else { Axis::Vertical })
            },
            &inside,
            Paint::Custom(Rc::new(move |frame, scene| {
                frames.tabs.borrow_mut().insert(recorded.clone(), frame);
                if fill.a > 0.0 {
                    scene.push_quad(Quad::new(frame, fill).radius(radius));
                }
                if on {
                    // A line on the side that faces the panel it opens.
                    let line = match side {
                        DockSide::Right => Rect::new(frame.x(), frame.y(), 2.0, frame.height()),
                        DockSide::Top => Rect::new(frame.x(), frame.max_y() - 2.0, frame.width(), 2.0),
                        DockSide::Bottom => Rect::new(frame.x(), frame.y(), frame.width(), 2.0),
                        _ => Rect::new(frame.max_x() - 2.0, frame.y(), 2.0, frame.height()),
                    };
                    scene.push_quad(Quad::new(line, accent));
                }
            })),
        );
        let (toggler, opened) = (actions.clone(), id.clone());
        cx.on_click(node, Rc::new(move || toggler.toggle_open(&opened)));
        let held = self.rail.drag.get().filter(|drag| drag.moving && drag.holds(&id));
        cx.cursor(
            node,
            match held {
                Some(drag) if drag.refused() => CursorIcon::NotAllowed,
                Some(_) => CursorIcon::Grabbing,
                None => CursorIcon::Pointer,
            },
        );
        cx.focusable(node, radius);
        let semantics = Semantics::new(Role::Button).name(labels.dock_hidden_name(&title, side)).expanded(on);
        cx.semantics(
            node,
            match panel.and_then(|panel| heard(panel, &labels)) {
                Some(heard) => semantics.description(heard),
                None => semantics,
            },
        );
        cx.test_id(node, &format!("rail:{id}"));
        if actions.focus.borrow().as_deref() == Some(id.as_str()) {
            actions.focus.borrow_mut().take();
            cx.request_focus_node(node);
        }
        if rail.area.movable {
            let deep = rail.layout.auto_hidden_size(&id).unwrap_or(FLOAT_MIN.width);
            let was = float_box(rail.arranged.area.size, Size::new(deep, FLOAT_MIN.height * 2.0), 0).size;
            let dragger = Dragger {
                actions: actions.clone(),
                state: rail.drag.clone(),
                shown: rail.arranged.clone(),
                tab_bar: rail.area.tab_bar,
                modifiers: cx.modifiers(),
                floats: rail.area.floatable,
                panels: vec![id.clone()],
                front: id.clone(),
                title: title.clone(),
                window: None,
                divided: false,
                size: was,
            };
            cx.on_drag(node, dragger.handler());
        }
        let (pinner, pinned, called_off) = (actions.clone(), id, rail.drag.clone());
        let before: crate::KeyHandler = Rc::new(move |key, modifiers| {
            if *key == Key::Escape && called_off.peek().is_some() {
                drag::call_off(&pinner, &called_off);
                return true;
            }
            if pin_key(key, modifiers) {
                pinner.pin(&pinned, &title);
                return true;
            }
            false
        });
        self.roving.wire_with(cx, node, None, Some(before));
        node
    }
}

/// A hidden panel open over the rest, beside its rail: its name, the pin that puts it back, what
/// it shows, and the edge that resizes it. Where the width hides the whole dock, a button that
/// lets it go back to the rail takes the place of the pin.
struct OpenPanel<'a> {
    area: &'a DockArea,
    id: String,
    side: DockSide,
    /// How deep it opens, away from its rail.
    size: f32,
    /// How long it is, along its rail.
    length: f32,
    most: f32,
    by_hover: bool,
    actions: Actions,
}

impl View for OpenPanel<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let (id, side, actions) = (self.id.clone(), self.side, &self.actions);
        let title = self.area.title_of(&id).to_owned();
        // Opened by the pointer resting on its tab, it goes back a moment after the pointer leaves
        // both.
        if self.by_hover {
            let left_at: Rc<Cell<Option<f64>>> = cx.use_state(|| Rc::new(Cell::new(None))).peek().clone();
            let inside = cx.is_hover_within() || actions.hover_tab.borrow().as_deref() == Some(id.as_str());
            if inside {
                left_at.set(None);
            } else {
                let now = cx.now();
                let start = left_at.get().unwrap_or_else(|| {
                    left_at.set(Some(now));
                    now
                });
                if now >= start + HOVER_CLOSE {
                    actions.opened.set(None);
                } else {
                    cx.wake_at(start + HOVER_CLOSE);
                }
            }
        }
        // Focus went in and then out, by Tab or Shift+Tab: it goes back to its rail.
        let had_focus: Rc<Cell<bool>> = cx.use_state(|| Rc::new(Cell::new(false))).peek().clone();
        if cx.is_focus_within() {
            had_focus.set(true);
        } else if had_focus.get() {
            had_focus.set(false);
            actions.opened.set(None);
        }
        let attrs = util::attrs(&theme, TextStyle::Callout, Some(Weight::SEMIBOLD));
        let name = cx.text(&title, &attrs, theme.color(Semantic::Ink), LayoutStyle::leaf());
        let room = cx.container(LayoutStyle { grow: 1.0, ..LayoutStyle::leaf() }, &[], Paint::None);
        let (pinner, pinned, named) = (actions.clone(), id.clone(), title.clone());
        let pin = if actions.collapsed.contains(&side) {
            IconButton::new(way(side, true)).label(labels.dock_hide_name(side)).on_click(move || {
                pinner.opened.set(None);
                *pinner.focus.borrow_mut() = Some(pinned.clone());
            })
        } else {
            IconButton::new(IconName::PinOff).label(labels.dock_pin_name(&title)).on_click(move || {
                pinner.pin(&pinned, &named);
            })
        };
        let pin = cx.child(&pin.style(ButtonStyle::Ghost).size(ButtonSize::Mini));
        if actions.focus_open.replace(false) && !self.by_hover {
            cx.request_focus_node(pin);
        }
        let panel = self.area.panel(&id);
        let mut header_parts = vec![name];
        header_parts.extend(panel.and_then(|panel| badge_of(cx, panel)));
        if panel.is_some_and(|panel| panel.unsaved) {
            header_parts.push(unsaved_dot(cx));
        }
        header_parts.extend([room, pin]);
        let header = cx.container(
            LayoutStyle {
                height: Some(TAB_HEIGHT),
                align: Align::Center,
                spacing: theme.spacing.s1,
                padding: Insets { top: 0.0, bottom: 0.0, left: theme.spacing.s3, right: theme.spacing.s1 },
                align_self: Some(Align::Stretch),
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &header_parts,
            Paint::Quad(QuadPaint::new(theme.color(Semantic::Surface))),
        );
        let content = (self.area.content)(&id);
        let content = cx.keyed_child(key_of(KEY_PANEL, &id), content.as_ref());
        let body = cx.container(
            LayoutStyle {
                grow: 1.0,
                height: Some(0.0),
                min_height: Some(0.0),
                min_width: Some(0.0),
                align: Align::Stretch,
                overflow_hidden: true,
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &[content],
            Paint::None,
        );
        cx.clip(body);
        let column = cx.container(
            LayoutStyle {
                grow: 1.0,
                min_width: Some(0.0),
                min_height: Some(0.0),
                align: Align::Stretch,
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &[header, body],
            Paint::None,
        );
        let across = matches!(side, DockSide::Top | DockSide::Bottom);
        let (writer, sized) = (actions.clone(), id.clone());
        let value = self.size;
        let binding = Binding::new(
            move || value,
            move |next: f32| {
                writer.resize(|layout| {
                    // Hidden by the width, it is as deep as its dock.
                    if layout.is_auto_hidden(&sized) {
                        layout.set_auto_hidden_size(&sized, next);
                    } else {
                        layout.set_size(side, next);
                    }
                });
            },
        );
        let mut handle = SplitHandle::new(if across { Axis::Vertical } else { Axis::Horizontal }, binding)
            .range(OPEN_MIN, self.most)
            .label(labels.dock_resize_name(side));
        if matches!(side, DockSide::Right | DockSide::Bottom) {
            handle = handle.inverted();
        }
        let settler = actions.clone();
        let handle = cx.child(&handle.on_end(move || settler.settle_resize(DockChange::Resize { side })));
        let parts = match side {
            DockSide::Right | DockSide::Bottom => [handle, column],
            _ => [column, handle],
        };
        let deep = self.size + crate::extras::SPLIT_BAR;
        let (width, height) = if across { (self.length, deep) } else { (deep, self.length) };
        let node = cx.container(
            LayoutStyle {
                width: Some(width),
                height: Some(height),
                align: Align::Stretch,
                ..LayoutStyle::stack(if across { Axis::Vertical } else { Axis::Horizontal })
            },
            &parts,
            Paint::Quad(QuadPaint {
                border: Some(Border { width: 1.0, color: theme.color(Semantic::Border) }),
                shadow: Some(theme.elevation.raised),
                ..QuadPaint::new(theme.color(Semantic::Surface))
            }),
        );
        cx.clip(node);
        cx.semantics(node, Semantics::new(Role::Group).name(title.clone()));
        let (pinner, pinned) = (actions.clone(), id);
        cx.on_key(
            node,
            Rc::new(move |key, modifiers| {
                if pin_key(key, modifiers) {
                    pinner.pin(&pinned, &title);
                    return true;
                }
                false
            }),
        );
        node
    }
}

/// The list Ctrl+Tab shows while Ctrl is held: the panels by how lately they were used, the
/// documents apart from the tools, each with where it is. Under them, the way back to the
/// arrangement the app starts with, if it gave one.
struct Switcher<'a> {
    area: &'a DockArea,
    layout: &'a DockLayout,
    switch: Switch,
    actions: &'a Actions,
    width: f32,
    /// The lines that show, in one column, where not all of them fit.
    only: Option<Range<usize>>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Switcher<'_> {
    /// Whether a line is among those that show.
    fn shows(&self, index: usize) -> bool {
        self.only.as_ref().is_none_or(|only| only.contains(&index))
    }

    /// Where a panel is, in a few words.
    fn whereabouts(&self, labels: &Labels, id: &str) -> String {
        if self.layout.is_floating(id) {
            return labels.dock_where_floating.clone();
        }
        if let Some(side) = self.layout.auto_hidden_side(id) {
            return labels.dock_where_hidden.replace("{place}", &labels.dock_place(side).to_lowercase());
        }
        self.layout.side_of(id).map(|side| labels.dock_place(side).to_lowercase()).unwrap_or_default()
    }

    /// The text of a line, and what is said after it, by whether the line is the one chosen.
    fn inks(&self, cx: &BuildCx<'_>, index: usize) -> (Color, Color) {
        let theme = cx.theme();
        if index == self.switch.index {
            (theme.color(Semantic::OnAccent), theme.color(Semantic::OnAccent))
        } else {
            (theme.color(Semantic::Ink), theme.color(Semantic::InkMuted))
        }
    }

    /// A line with these parts, which closes the list and runs `choose` when clicked.
    fn line(
        &self,
        cx: &mut BuildCx<'_>,
        index: usize,
        parts: &[NodeId],
        choose: impl Fn() + 'static,
    ) -> NodeId {
        let theme = *cx.theme();
        let on = index == self.switch.index;
        let fill = if on { theme.color(Semantic::Accent) } else { Color::TRANSPARENT };
        let row = cx.container(
            LayoutStyle {
                height: Some(36.0),
                padding: Insets::symmetric(0.0, theme.spacing.s3),
                spacing: theme.spacing.s2,
                align: Align::Center,
                align_self: Some(Align::Stretch),
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            parts,
            Paint::Quad(QuadPaint { corner_radius: theme.radii.md, ..QuadPaint::new(fill) }),
        );
        let state = self.actions.switch.clone();
        cx.on_click(
            row,
            Rc::new(move || {
                state.set(None);
                choose();
            }),
        );
        cx.cursor(row, CursorIcon::Pointer);
        row
    }

    /// The way back to the arrangement the app starts with, after the last panel.
    fn restore_line(&self, cx: &mut BuildCx<'_>, labels: &Labels) -> NodeId {
        let index = self.switch.order.len();
        let (ink, muted) = self.inks(cx, index);
        let icon = util::icon(cx, IconName::RotateCcw, 14.0, muted);
        let words = util::label(cx, &labels.dock_restore, TextStyle::Callout, None, ink);
        let actions = self.actions.clone();
        let line = self.line(cx, index, &[icon, words], move || actions.restore());
        let on = index == self.switch.index;
        cx.semantics(
            line,
            Semantics::new(Role::ListBoxOption).name(labels.dock_restore.clone()).selected(on),
        );
        let list = cx.container(
            LayoutStyle {
                align: Align::Stretch,
                align_self: Some(Align::Stretch),
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &[line],
            Paint::None,
        );
        cx.semantics(list, Semantics::new(Role::ListBox).name(labels.dock_area_name.clone()));
        list
    }
}

impl View for Switcher<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let rows = self.switch.order.iter().enumerate().filter(|(index, _)| self.shows(*index));
        let (documents, tools): (Vec<(usize, &String)>, Vec<_>) =
            rows.partition(|(_, id)| self.only.is_none() && self.area.is_document(id));
        let mut columns = Vec::new();
        let named: Vec<(String, Vec<(usize, &String)>)> = if documents.is_empty() {
            vec![(labels.dock_tabs_name.clone(), tools)]
        } else {
            vec![(labels.dock_documents.clone(), documents), (labels.dock_tools.clone(), tools)]
        };
        for (heading, rows) in named {
            let caption = util::attrs(&theme, TextStyle::Caption, None);
            let mut parts =
                vec![cx.text(&heading, &caption, theme.color(Semantic::InkMuted), LayoutStyle::leaf())];
            for (index, id) in rows {
                let on = index == self.switch.index;
                let (ink, muted) = self.inks(cx, index);
                let title = self.area.title_of(id).to_owned();
                let whereabouts = self.whereabouts(&labels, id);
                let body = util::attrs(&theme, TextStyle::Callout, None);
                let name = cx.text_truncated(
                    &title,
                    &body,
                    ink,
                    LayoutStyle { grow: 1.0, min_width: Some(0.0), ..LayoutStyle::leaf() },
                );
                let mut inside = vec![name];
                let panel = self.area.panel(id);
                match panel.and_then(|panel| panel.badge.as_deref()) {
                    // The tones do not read over the accent.
                    Some(badge) if on => inside.push(cx.text(badge, &caption, ink, LayoutStyle::leaf())),
                    _ => inside.extend(panel.and_then(|panel| badge_of(cx, panel))),
                }
                inside.push(cx.text(&whereabouts, &caption, muted, LayoutStyle::leaf()));
                let (actions, chosen) = (self.actions.clone(), id.clone());
                let row = self.line(cx, index, &inside, move || actions.go_to(&chosen));
                let semantics =
                    Semantics::new(Role::ListBoxOption).name(format!("{title}, {whereabouts}")).selected(on);
                cx.semantics(
                    row,
                    match panel.and_then(|panel| panel.badge.clone()) {
                        Some(badge) => semantics.description(badge),
                        None => semantics,
                    },
                );
                parts.push(row);
            }
            let column = cx.container(
                LayoutStyle {
                    grow: 1.0,
                    min_width: Some(0.0),
                    spacing: 2.0,
                    align: Align::Stretch,
                    ..LayoutStyle::stack(Axis::Vertical)
                },
                &parts,
                Paint::None,
            );
            cx.semantics(column, Semantics::new(Role::ListBox).name(heading.clone()));
            columns.push(column);
        }
        let mut axis = Axis::Horizontal;
        if self.actions.start.is_some() && self.shows(self.switch.order.len()) {
            let across = LayoutStyle {
                spacing: theme.spacing.s3,
                align_self: Some(Align::Stretch),
                ..LayoutStyle::stack(Axis::Horizontal)
            };
            let panels = cx.container(across, &columns, Paint::None);
            columns = vec![panels, self.restore_line(cx, &labels)];
            axis = Axis::Vertical;
        }
        let node = cx.container(
            LayoutStyle {
                width: Some(self.width),
                padding: Insets::uniform(theme.spacing.s4),
                spacing: theme.spacing.s3,
                ..LayoutStyle::stack(axis)
            },
            &columns,
            Paint::Quad(QuadPaint {
                corner_radius: theme.radii.lg,
                border: Some(Border { width: 1.0, color: theme.color(Semantic::Border) }),
                shadow: Some(theme.elevation.raised),
                ..QuadPaint::new(theme.color(Semantic::SurfaceElevated))
            }),
        );
        cx.semantics(node, Semantics::new(Role::Dialog).name(labels.dock_switcher.clone()));
        node
    }
}
