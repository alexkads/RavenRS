//! Floating layers: tooltips, popovers, menus, selects and dialogs.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use crate::ViewExt as _;
use ravenrs_core::{AccessAction, Border, Color, CursorIcon, Effect, Insets, Key, Point, Role};
use ravenrs_layout::{Align, Axis, Justify, LayoutStyle};
use ravenrs_reactive::{Binding, State};
use ravenrs_style::{Semantic, TextStyle, Theme, Weight};

use crate::context::{BuildCx, NodeId, Paint, Placement, QuadPaint, Semantics};
use crate::{AnyView, Button, ButtonStyle, IconButton, IconName, Motion, TextField, View, motion, util};

/// The floating panel surface shared by menus, selects and popovers.
fn panel_paint(theme: &Theme) -> Paint {
    Paint::Quad(QuadPaint {
        corner_radius: theme.radii.lg,
        border: Some(Border { width: 1.0, color: theme.color(Semantic::Border) }),
        shadow: Some(theme.elevation.raised),
        ..QuadPaint::new(theme.floating_surface())
    })
}

/// Wraps children in the floating panel surface. Clicks on its background stay
/// in the panel instead of reaching what is underneath.
#[doc(hidden)]
pub fn panel(cx: &mut BuildCx<'_>, children: &[NodeId], padding: f32, min_width: f32) -> NodeId {
    let theme = *cx.theme();
    let style = LayoutStyle {
        padding: Insets::uniform(padding),
        min_width: Some(min_width),
        align: Align::Stretch,
        ..LayoutStyle::stack(Axis::Vertical)
    };
    let node = cx.container(style, children, panel_paint(&theme));
    cx.cursor(node, CursorIcon::Default);
    motion::popup(cx, node);
    node
}

/// Shows a short label above its content while the pointer is over it, with the key
/// that does the same when there is one.
///
/// ```
/// use ravenrs_widgets::{Button, Tooltip, Ui, ViewExt};
///
/// let save = Tooltip::new(Button::new("Save"), "Save the file").shortcut("⌘S");
/// let open = Button::new("Open").tooltip("Open a file");
/// let mut ui = Ui::new(ravenrs_widgets::VStack::new((save, open)), ravenrs_style::Theme::raven_dark());
/// ui.update();
/// ```
pub struct Tooltip<V> {
    content: V,
    text: String,
    shortcut: Option<String>,
    open_delay: f64,
    close_delay: f64,
    fill: bool,
}

impl<V> fmt::Debug for Tooltip<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tooltip").field("text", &self.text).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl<V: View> Tooltip<V> {
    /// Shows `text` over `content` while the pointer is over it, or while the keyboard's focus is
    /// on it or inside it. Escape hides it, leaving the focus where it is, until the pointer or the
    /// focus leaves and comes back.
    pub fn new(content: V, text: impl Into<String>) -> Self {
        Self { content, text: text.into(), shortcut: None, open_delay: 0.0, close_delay: 0.0, fill: false }
    }

    /// Waits this many seconds of the pointer resting over the content before it shows (none by
    /// default). The keyboard's focus shows it at once. Leaving before then shows nothing.
    pub fn open_delay(mut self, seconds: f64) -> Self {
        self.open_delay = seconds.max(0.0);
        self
    }

    /// Stays this many seconds after the pointer and the focus leave (none by default), so it can
    /// be read on the way to the next thing.
    pub fn close_delay(mut self, seconds: f64) -> Self {
        self.close_delay = seconds.max(0.0);
        self
    }

    /// Takes the room its parent gives, sharing it with its siblings, instead of only its
    /// content's: for a tooltip around one of several pieces that split a row.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    /// Shows this key as a key cap beside the text, such as `"⌘S"`.
    pub fn shortcut(mut self, keys: impl Into<String>) -> Self {
        self.shortcut = Some(keys.into());
        self
    }
}

#[allow(missing_debug_implementations)] // internal: shared with the components' crates, hidden
#[doc(hidden)]
pub struct Bubble<'a>(pub &'a str);

/// The bubble of a tooltip that also shows a key.
struct KeyBubble<'a> {
    text: &'a str,
    keys: Option<&'a str>,
}

impl View for Bubble<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        KeyBubble { text: self.0, keys: None }.build(cx)
    }
}

impl View for KeyBubble<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        // Inverted colors read as a tooltip in every theme.
        let ink = theme.color(Semantic::Canvas);
        let mut children = vec![util::label(cx, self.text, TextStyle::Callout, Some(Weight::MEDIUM), ink)];
        if let Some(keys) = self.keys {
            let cap = crate::Kbd::new(keys.to_owned()).inherit_color();
            children.push(cx.with_foreground(ink, |cx| cx.child(&cap)));
        }
        let node = cx.container(
            LayoutStyle {
                padding: Insets::symmetric(5.0, 10.0),
                spacing: theme.spacing.s2,
                align: Align::Center,
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &children,
            Paint::Quad(QuadPaint { corner_radius: 7.0, ..QuadPaint::new(theme.color(Semantic::Ink)) }),
        );
        // The text is already the name or description of the anchor.
        cx.semantics(node, Semantics::hidden());
        motion::popup(cx, node);
        node
    }
}

impl<V: View> View for Tooltip<V> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let child = cx.child(&self.content);
        cx.label_control(child, &self.text, self.shortcut.as_deref());
        let style = if self.fill {
            LayoutStyle { grow: 1.0, align: Align::Stretch, ..LayoutStyle::stack(Axis::Horizontal) }
        } else {
            LayoutStyle { align_self: Some(Align::Fit), ..LayoutStyle::stack(Axis::Horizontal) }
        };
        let node = cx.container(style, &[child], Paint::None);
        cx.shell(node);
        // Hoverable even when the content itself is not interactive.
        cx.cursor(node, CursorIcon::Default);
        let now = cx.now();
        let (hover, focus) = (cx.is_hover_within(), cx.is_focus_visible_within());
        // When the pointer came, when the pointer and the focus last were here, and whether
        // Escape hid it for this visit.
        let hovered_since = cx.use_state(|| None::<f64>);
        let was_here = cx.use_state(|| false);
        let left_at = cx.use_state(|| None::<f64>);
        let dismissed = cx.use_state(|| false);
        if hover {
            if hovered_since.peek().is_none() {
                hovered_since.set(Some(now));
            }
        } else if hovered_since.peek().is_some() {
            hovered_since.set(None);
        }
        let here = hover || focus;
        if here {
            if !*was_here.peek() {
                was_here.set(true);
                left_at.set(None);
            }
        } else if *was_here.peek() {
            was_here.set(false);
            // Hidden by Escape, it does not linger; the next visit may show it again.
            left_at.set((!*dismissed.peek()).then_some(now));
            dismissed.set(false);
        }
        let rested = match *hovered_since.peek() {
            Some(since) if now - since < self.open_delay => {
                cx.wake_at(since + self.open_delay);
                false
            }
            Some(_) => true,
            None => false,
        };
        let lingering = match *left_at.peek() {
            Some(left) if !here && now - left < self.close_delay => {
                cx.wake_at(left + self.close_delay);
                true
            }
            _ => false,
        };
        // Read so that Escape, which sets it from outside a build, builds the tooltip again.
        let shown = !dismissed.get() && (focus || rested || lingering);
        if shown {
            let bubble = KeyBubble { text: &self.text, keys: self.shortcut.as_deref() };
            let hide = dismissed.clone();
            cx.overlay(node, Placement::AboveCenter, &bubble, Some(Rc::new(move || hide.set(true))));
        }
        node
    }
}

/// What a [`HelpTip`] opens: what something is and, if it helps, how to use it.
struct HelpPanel<'a> {
    title: &'a str,
    text: &'a str,
    how: Option<&'a str>,
}

impl View for HelpPanel<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let (ink, muted) = (theme.color(Semantic::Ink), theme.color(Semantic::InkMuted));
        let wrapped = |cx: &mut BuildCx<'_>, text: &str, weight, color| {
            cx.child(
                &crate::Text::new(text.to_owned())
                    .style(TextStyle::Callout)
                    .font_weight(weight)
                    .foreground(color),
            )
        };
        let mut lines = vec![
            wrapped(cx, self.title, Weight::SEMIBOLD, ink),
            wrapped(cx, self.text, Weight::REGULAR, muted),
        ];
        if let Some(how) = self.how {
            lines.push(cx.child(&crate::Divider::horizontal()));
            lines.push(wrapped(cx, how, Weight::REGULAR, ink));
        }
        let column = cx.container(
            LayoutStyle {
                width: Some(HELP_WIDTH),
                spacing: theme.spacing.s2,
                align: Align::Stretch,
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &lines,
            Paint::None,
        );
        panel(cx, &[column], theme.spacing.s3, 0.0)
    }
}

const HELP_WIDTH: f32 = 280.0;

/// A small "?" beside something that needs explaining. Its panel opens under the
/// pointer and on keyboard focus, and a click keeps it open until a click elsewhere.
/// Screen readers get the same words as the button's description.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct HelpTip {
    title: String,
    text: String,
    how: Option<String>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl HelpTip {
    /// Explains what `title` is.
    pub fn new(title: impl Into<String>, text: impl Into<String>) -> Self {
        Self { title: title.into(), text: text.into(), how: None }
    }

    /// Adds how to use it, set apart from what it is.
    #[must_use]
    pub fn how(mut self, how: impl Into<String>) -> Self {
        self.how = Some(how.into());
        self
    }
}

impl View for HelpTip {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let pinned: State<bool> = cx.use_state(|| false);
        let toggle = pinned.clone();
        let button = IconButton::new(IconName::CircleHelp)
            .label(format!("{}: {}", cx.labels().help, self.title))
            .size(crate::ButtonSize::Small)
            .style(ButtonStyle::Ghost)
            .on_click(move || toggle.update(|open| *open = !*open));
        // Built as this view, so that hover and focus on the button are this view's.
        let node = button.build(cx);
        let description = match &self.how {
            Some(how) => format!("{} {how}", self.text),
            None => self.text.clone(),
        };
        cx.update_semantics(node, |s| s.description = Some(description.clone()));
        if pinned.get() || cx.is_hovered() || cx.is_focus_visible() {
            let panel = HelpPanel { title: &self.title, text: &self.text, how: self.how.as_deref() };
            let close = pinned.clone();
            let dismiss: Rc<dyn Fn()> = Rc::new(move || close.set(false));
            cx.overlay(node, Placement::Below, &panel, pinned.get().then_some(dismiss));
        }
        node
    }
}

/// Floating content anchored to a view, open while `open` is true. Clicking
/// outside or pressing Escape closes it. It opens below the view on a panel, unless
/// told otherwise.
///
/// ```
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{Button, Placement, Popover, Text, Ui};
///
/// let open = State::new(true);
/// let popover = Popover::new(open.binding(), Button::new("Refused"), Text::new("Two files"))
///     .placement(Placement::Above)
///     .surface(false);
/// let mut ui = Ui::new(popover, ravenrs_style::Theme::raven_dark());
/// ui.update();
/// ```
pub struct Popover<A, C> {
    open: Binding<bool>,
    anchor: A,
    content: C,
    placement: Placement,
    surface: bool,
    padding: f32,
    min_width: f32,
}

impl<A, C> fmt::Debug for Popover<A, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Popover").finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl<A: View, C: View> Popover<A, C> {
    /// Shows `content` below `anchor` while `open` is true.
    pub fn new(open: Binding<bool>, anchor: A, content: C) -> Self {
        Self {
            open,
            anchor,
            content,
            placement: Placement::Below,
            surface: true,
            padding: 16.0,
            min_width: 220.0,
        }
    }

    /// Where it opens relative to the anchor ([`Placement::Below`] by default).
    pub fn placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// Whether the content sits on the floating panel (it does by default). Without it,
    /// the content draws its own surface and takes only the room it needs.
    pub fn surface(mut self, surface: bool) -> Self {
        self.surface = surface;
        self
    }

    /// The space between the panel and the content, in logical pixels (16 by default).
    pub fn padding(mut self, padding: f32) -> Self {
        self.padding = padding;
        self
    }

    /// The narrowest the panel gets, in logical pixels (220 by default).
    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = width;
        self
    }
}

struct PopoverLayer<'a> {
    content: &'a dyn View,
    surface: bool,
    padding: f32,
    min_width: f32,
}

impl View for PopoverLayer<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let child = cx.child(self.content);
        if self.surface {
            return panel(cx, &[child], self.padding, self.min_width);
        }
        let node = cx.container(LayoutStyle::stack(Axis::Vertical), &[child], Paint::None);
        // Clicks on the content stay in it, panel or not.
        cx.cursor(node, CursorIcon::Default);
        motion::popup(cx, node);
        node
    }
}

#[allow(missing_debug_implementations)] // internal: shared with the components' crates, hidden
#[doc(hidden)]
pub struct PanelOf<'a>(pub &'a dyn View);

impl View for PanelOf<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let child = cx.child(self.0);
        panel(cx, &[child], 16.0, 220.0)
    }
}

/// Lets a screen reader or a test open and close what `node` shows: `Expand`, `Collapse` and,
/// for a menu, `ShowMenu`.
pub(crate) fn menu_opener(cx: &mut BuildCx<'_>, node: NodeId, open: &Binding<bool>) {
    let open = open.clone();
    cx.on_access(
        node,
        &[AccessAction::Expand, AccessAction::Collapse, AccessAction::ShowMenu],
        move |action, _| {
            open.set(action != AccessAction::Collapse);
            true
        },
    );
}

impl<A: View, C: View> View for Popover<A, C> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let anchor = cx.child(&self.anchor);
        // Says it opens something, and opens and closes as a screen reader asks.
        let is_open = self.open.get();
        cx.update_semantics(anchor, |s| s.expanded = Some(is_open));
        let open = self.open.clone();
        cx.on_access(anchor, &[AccessAction::Expand, AccessAction::Collapse], move |action, _| {
            open.set(action == AccessAction::Expand);
            true
        });
        if self.open.get() {
            let close = self.open.clone();
            let layer = PopoverLayer {
                content: &self.content,
                surface: self.surface,
                padding: self.padding,
                min_width: self.min_width,
            };
            cx.overlay(anchor, self.placement, &layer, Some(Rc::new(move || close.set(false))));
        }
        anchor
    }
}

/// One entry of a [`DropdownMenu`] or a [`ContextMenu`](crate::ContextMenu). It can run an
/// action, show a check mark, show any view, or open a submenu at its side.
///
/// ```
/// use ravenrs_widgets::{DropdownMenu, MenuItem, Ui};
///
/// let menu = DropdownMenu::new("View")
///     .item(MenuItem::new("Show grid").checked(true))
///     .item(MenuItem::new("Export").item(MenuItem::new("As PDF")).item(MenuItem::new("As CSV")));
/// let mut ui = Ui::new(menu, ravenrs_style::Theme::raven_dark());
/// ui.update();
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct MenuItem {
    label: String,
    icon: Option<IconName>,
    shortcut: Option<String>,
    destructive: bool,
    on_select: Option<Rc<dyn Fn()>>,
    checked: Option<bool>,
    element: Option<AnyView>,
    submenu: Vec<Entry>,
    /// Why it cannot be chosen now, when it cannot.
    disabled: Option<String>,
}

impl fmt::Debug for MenuItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MenuItem").field("label", &self.label).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl MenuItem {
    /// A menu item labeled `label`.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            shortcut: None,
            destructive: false,
            on_select: None,
            checked: None,
            element: None,
            submenu: Vec::new(),
            disabled: None,
        }
    }

    /// Shows an icon before the label.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Shows a shortcut hint at the trailing edge, e.g. `"⌘C"` (display only).
    pub fn shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Shows it greyed, with `reason` where its shortcut would be, and lets nothing choose it:
    /// neither a click nor Enter. The arrows still reach it and screen readers hear why, so it
    /// says what is there and why it cannot be had. An empty reason greys it without words.
    pub fn disabled(mut self, reason: impl Into<String>) -> Self {
        self.disabled = Some(reason.into());
        self
    }

    /// Paints the item in the danger color (Delete, Remove…).
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    /// Runs `handler` when the item is chosen; the menu closes first.
    pub fn on_select(mut self, handler: impl Fn() + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    /// Makes it an item that is on or off: a check mark shows while it is on, and screen
    /// readers hear which. What choosing it does is still up to [`Self::on_select`].
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    /// Shows this view in the row instead of the label, such as a color with its name.
    /// The label still names the item for screen readers.
    pub fn element(mut self, view: impl View + 'static) -> Self {
        self.element = Some(Box::new(view));
        self
    }

    /// Adds an item to this item's submenu, which opens at its side on hover, on click or
    /// with the Right arrow; Left and Escape come back. An item with a submenu does not
    /// run [`Self::on_select`].
    pub fn item(mut self, item: MenuItem) -> Self {
        self.submenu.push(Entry::Item(item));
        self
    }

    /// Adds a separator line to this item's submenu.
    pub fn separator(mut self) -> Self {
        self.submenu.push(Entry::Separator);
        self
    }
}

#[allow(missing_debug_implementations)] // internal: shared with the components' crates, hidden
#[doc(hidden)]
pub enum Entry {
    Item(MenuItem),
    Separator,
    /// A title over the items up to the next separator or title.
    Label(String),
    /// A view at the top of the menu, above a line.
    Header(AnyView),
}

/// A button that opens a list of actions. The first item takes focus as the
/// menu opens; arrow keys move, Enter runs, Escape closes, and focus returns
/// to the button.
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct DropdownMenu {
    label: String,
    icon: Option<IconName>,
    style: ButtonStyle,
    size: crate::ButtonSize,
    icon_only: bool,
    entries: Vec<Entry>,
    open: Option<Binding<bool>>,
    trigger: Option<AnyView>,
    placement: Placement,
}

impl fmt::Debug for DropdownMenu {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DropdownMenu").field("label", &self.label).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl DropdownMenu {
    /// A secondary button labeled `label` with an empty menu.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            style: ButtonStyle::Secondary,
            size: crate::ButtonSize::Medium,
            icon_only: false,
            entries: Vec::new(),
            open: None,
            trigger: None,
            placement: Placement::Below,
        }
    }

    /// Shares whether the menu is open, so that a shortcut or another control opens it (the
    /// first item takes the focus, as on a click) and the app knows when it closes.
    pub fn open(mut self, open: Binding<bool>) -> Self {
        self.open = Some(open);
        self
    }

    /// Opens the menu from `view` in place of the button, as the account at the foot of a
    /// sidebar: a click on the view, or Enter or Space with the focus on it, opens it, and Escape
    /// gives the focus back to it. The label stays as the name screen readers announce, so make
    /// it say what the view is ("Account").
    pub fn trigger(mut self, view: impl View + 'static) -> Self {
        self.trigger = Some(Box::new(view));
        self
    }

    /// Where the menu opens from its trigger: below, by default; [`Placement::Right`] beside the
    /// rail of a sidebar.
    pub fn placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// A view at the top of the menu, above a line, as who is signed in: it takes no focus, and a
    /// click on it closes nothing. A second call replaces the first.
    pub fn header(mut self, view: impl View + 'static) -> Self {
        self.entries.retain(|entry| !matches!(entry, Entry::Header(_)));
        self.entries.insert(0, Entry::Header(Box::new(view)));
        self
    }

    /// A title over the items that follow, up to the next separator or title, as "Theme" over
    /// the themes. It takes no focus; screen readers hear those items as a group with its name.
    pub fn label(mut self, text: impl Into<String>) -> Self {
        self.entries.push(Entry::Label(text.into()));
        self
    }

    /// Shows only the icon, for a tight bar; the label still names the button for screen
    /// readers. Give it an [`Self::icon`].
    pub fn icon_only(mut self) -> Self {
        self.icon_only = true;
        self
    }

    /// The trigger's size (`Medium` by default).
    pub fn size(mut self, size: crate::ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// Shows an icon before the label.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Sets the trigger button style.
    pub fn style(mut self, style: ButtonStyle) -> Self {
        self.style = style;
        self
    }

    /// Appends a menu item.
    pub fn item(mut self, item: MenuItem) -> Self {
        self.entries.push(Entry::Item(item));
        self
    }

    /// Appends a separator line.
    pub fn separator(mut self) -> Self {
        self.entries.push(Entry::Separator);
        self
    }
}

/// A row in a menu or select list. `on_click` runs after `close`. Rows take
/// focus as the list opens, and arrow keys move between them.
struct ListRow<'a> {
    label: &'a str,
    icon: Option<IconName>,
    trailing: Option<&'a str>,
    checked: bool,
    destructive: bool,
    /// Greyed, and chosen by nothing.
    disabled: bool,
    close: Rc<dyn Fn()>,
    on_click: Option<Rc<dyn Fn()>>,
    roving: util::Roving,
    /// `MenuItem` in menus, `ListBoxOption` in select lists.
    role: Role,
    /// Left (false) or Right (true) in a menubar menu: open the neighbor menu.
    on_side: Option<Rc<dyn Fn(bool)>>,
    /// Shown instead of the label, which still names the row.
    element: Option<&'a dyn View>,
    /// An item that is on or off, as opposed to a plain command.
    toggled: Option<bool>,
    /// What this row opens at its side.
    submenu: &'a [Entry],
    /// The row of this list whose submenu is open, set when any row of the list has one.
    /// The flag says the submenu takes the keyboard, as it does unless the pointer opened it.
    open_submenu: Option<State<Option<(usize, bool)>>>,
    /// How the pointer is moving over this list, set along with `open_submenu`.
    aim: Option<SubmenuAim>,
    /// Told when the pointer is over this list, if it is itself a submenu.
    pointer_in: Option<Rc<dyn Fn()>>,
}

/// How long the pointer can cross other rows on its way to an open submenu.
const SUBMENU_GRACE: f64 = 0.25;

/// What lets the pointer go diagonally to a submenu: crossing the rows between would
/// otherwise close it. A move that is mostly sideways gets a moment; the row it is over
/// takes over when that ends, unless the pointer has reached the submenu.
#[derive(Clone)]
struct SubmenuAim {
    last: Rc<Cell<Option<Point>>>,
    /// The row waiting to take over, and whether it has a submenu of its own.
    waiting: State<Option<(usize, bool)>>,
    due: Rc<Cell<Option<f64>>>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl SubmenuAim {
    /// Keeps the position and says whether this move can be going to the side.
    fn sideways(&self, position: Point) -> bool {
        self.last.replace(Some(position)).is_some_and(|from| {
            let (dx, dy) = (position.x - from.x, position.y - from.y);
            dx != 0.0 && dy.abs() <= dx.abs() * 2.0
        })
    }

    fn cancel(&self) {
        if self.waiting.peek().is_some() {
            self.waiting.set(None);
        }
    }
}

/// Makes this row's submenu the open one, or none if it has none.
fn switch_submenu(
    open: &State<Option<(usize, bool)>>,
    index: usize,
    has_submenu: bool,
    focus_to: &util::FocusTarget,
) {
    let current = *open.peek();
    open.set(has_submenu.then_some((index, false)));
    // The submenu that goes away may hold the keyboard.
    if current.is_some_and(|(_, focused)| focused) {
        focus_to.request(index);
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ListRow<'_> {
    /// Opens this row's submenu from the keyboard or a click.
    fn opener(&self) -> Option<Rc<dyn Fn()>> {
        let open = self.open_submenu.clone().filter(|_| !self.submenu.is_empty())?;
        let index = self.roving.index;
        Some(Rc::new(move || open.set(Some((index, true)))))
    }

    /// While the pointer moves over this row, its submenu is the open one, if it has one.
    fn follow_pointer(&self, cx: &mut BuildCx<'_>, node: NodeId) {
        let pointer_in = self.pointer_in.clone();
        let list = self.open_submenu.clone().zip(self.aim.clone());
        if list.is_none() && pointer_in.is_none() {
            return;
        }
        let (index, has_submenu, focus_to) =
            (self.roving.index, !self.submenu.is_empty(), self.roving.focus_to.clone());
        cx.on_pointer_move(
            node,
            Rc::new(move |position, _| {
                if let Some(pointer_in) = &pointer_in {
                    pointer_in();
                }
                let Some((open, aim)) = &list else { return };
                let sideways = aim.sideways(position);
                let current = *open.peek();
                if current.map(|(i, _)| i) == has_submenu.then_some(index) {
                    aim.cancel();
                    return;
                }
                if current.is_some() && sideways {
                    if *aim.waiting.peek() != Some((index, has_submenu)) {
                        aim.waiting.set(Some((index, has_submenu)));
                    }
                    return;
                }
                aim.cancel();
                switch_submenu(open, index, has_submenu, &focus_to);
            }),
        );
    }

    /// Builds the submenu at the side of this row while it is the open one.
    fn submenu_overlay(&self, cx: &mut BuildCx<'_>, node: NodeId) {
        let Some(open) = &self.open_submenu else { return };
        let Some((_, focused)) = open.get().filter(|(i, _)| *i == self.roving.index) else { return };
        if self.submenu.is_empty() {
            return;
        }
        let close_submenu: Rc<dyn Fn()> = {
            let (open, focus_to, index) = (open.clone(), self.roving.focus_to.clone(), self.roving.index);
            Rc::new(move || {
                open.set(None);
                focus_to.request(index);
            })
        };
        // Left comes back here; Right goes on to the next menu of a menubar, as anywhere else.
        let on_side: Rc<dyn Fn(bool)> = {
            let (close, outer) = (close_submenu.clone(), self.on_side.clone());
            Rc::new(move |forward| {
                if !forward {
                    close();
                } else if let Some(outer) = &outer {
                    outer(true);
                }
            })
        };
        let reached = self.aim.clone().map(|aim| Rc::new(move || aim.cancel()) as Rc<dyn Fn()>);
        let list = MenuLevel {
            entries: self.submenu,
            close: self.close.clone(),
            on_side: Some(on_side),
            takes_focus: focused,
            pointer_in: reached,
        };
        // Told apart by the flag: asked again from the keyboard, it starts over and takes focus.
        let key = 0x7375_626d_656e_7500 + u64::from(focused);
        cx.keyed_overlay(key, node, Placement::Right, &list, Some(close_submenu));
    }
}

impl View for ListRow<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let hovered = (cx.is_hovered() && !self.disabled) || cx.is_focus_visible();
        let ink = if self.disabled {
            theme.color(Semantic::InkMuted)
        } else if self.destructive {
            theme.color(Semantic::Danger)
        } else {
            theme.color(Semantic::Ink)
        };
        let muted = if self.destructive && !self.disabled { ink } else { theme.color(Semantic::InkMuted) };
        let mut children = Vec::new();
        if let Some(icon) = self.icon {
            children.push(util::icon(cx, icon, 16.0, muted));
        }
        let weight = self.checked.then_some(Weight::SEMIBOLD);
        let label = match self.element {
            Some(element) => cx.keyed_child(1, element),
            None => util::label(cx, self.label, TextStyle::Body, weight, ink),
        };
        children.push(cx.container(
            LayoutStyle { grow: 1.0, ..LayoutStyle::stack(Axis::Horizontal) },
            &[label],
            Paint::None,
        ));
        if let Some(t) = self.trailing {
            children.push(util::label(cx, t, TextStyle::Callout, None, theme.color(Semantic::InkMuted)));
        }
        if self.checked {
            children.push(util::icon(
                cx,
                IconName::Check,
                16.0,
                theme.color(Semantic::Accent).lerp(ink, 0.3),
            ));
        }
        let opener = self.opener();
        let is_open =
            self.open_submenu.as_ref().and_then(|o| o.get()).is_some_and(|(i, _)| i == self.roving.index);
        if opener.is_some() {
            children.push(util::icon(cx, IconName::ChevronRight, 16.0, muted));
        }
        let lit = hovered || (is_open && opener.is_some());
        let fill = if lit { theme.color(Semantic::Ink).with_alpha(0.07) } else { Color::TRANSPARENT };
        let style = LayoutStyle {
            padding: Insets::symmetric(0.0, 10.0),
            height: Some(34.0),
            spacing: 10.0,
            align: Align::Center,
            ..LayoutStyle::stack(Axis::Horizontal)
        };
        let node = cx.container(
            style,
            &children,
            Paint::Quad(QuadPaint { corner_radius: 7.0, ..QuadPaint::new(fill) }),
        );
        motion::control(cx, node);
        let mut semantics = Semantics::new(self.role);
        if self.role == Role::ListBoxOption {
            semantics = semantics.selected(self.checked);
        }
        if let Some(t) = self.trailing {
            semantics = semantics.name(self.label).description(t);
        }
        if self.element.is_some() {
            semantics = semantics.name(self.label);
        }
        if let Some(on) = self.toggled {
            semantics = semantics.toggled(on);
        }
        if opener.is_some() {
            semantics = semantics.expanded(is_open);
        }
        if self.disabled {
            semantics = semantics.disabled(true);
        }
        cx.semantics(node, semantics);
        if self.role == Role::MenuItem {
            // Found by its label, which stays with it when the menu changes.
            cx.test_id(node, &format!("item:{}", self.label));
        }
        if self.disabled {
            // Nothing chooses it; the click does not even close the menu.
            cx.on_click(node, Rc::new(|| {}));
        } else if let Some(open) = &opener {
            let open = open.clone();
            cx.on_click(node, Rc::new(move || open()));
        } else {
            let (action, close) = (self.on_click.clone(), self.close.clone());
            cx.on_click(
                node,
                Rc::new(move || {
                    close();
                    if let Some(a) = &action {
                        a();
                    }
                }),
            );
        }
        cx.focusable(node, 7.0);
        let before: Option<crate::KeyHandler> = (self.on_side.is_some() || opener.is_some()).then(|| {
            let (side, opener) = (self.on_side.clone(), opener.clone());
            Rc::new(move |key: &ravenrs_core::Key, _: ravenrs_core::Modifiers| match key {
                ravenrs_core::Key::ArrowRight if opener.is_some() => {
                    if let Some(open) = &opener {
                        open();
                    }
                    true
                }
                ravenrs_core::Key::ArrowLeft | ravenrs_core::Key::ArrowRight if side.is_some() => {
                    if let Some(side) = &side {
                        side(*key == ravenrs_core::Key::ArrowRight);
                    }
                    true
                }
                _ => false,
            }) as crate::KeyHandler
        });
        self.roving.wire_with(cx, node, None, before);
        self.follow_pointer(cx, node);
        self.submenu_overlay(cx, node);
        cx.cursor(node, if self.disabled { CursorIcon::Default } else { CursorIcon::Pointer });
        node
    }
}

/// The shared roving focus of a list that focuses row `start` when it opens.
fn list_focus(cx: &mut BuildCx<'_>, start: usize) -> util::FocusTarget {
    util::roving_cell(cx, Some(start))
}

#[allow(missing_debug_implementations)] // internal: shared with the components' crates, hidden
#[doc(hidden)]
pub struct MenuList<'a> {
    pub entries: &'a [Entry],
    pub close: Rc<dyn Fn()>,
    /// Set by a menubar: Left and Right open the neighbor menu.
    pub on_side: Option<Rc<dyn Fn(bool)>>,
}

impl View for MenuList<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        MenuLevel {
            entries: self.entries,
            close: self.close.clone(),
            on_side: self.on_side.clone(),
            takes_focus: true,
            pointer_in: None,
        }
        .build(cx)
    }
}

/// One panel of a menu, the first one or a submenu. `close` closes the whole menu.
struct MenuLevel<'a> {
    entries: &'a [Entry],
    close: Rc<dyn Fn()>,
    on_side: Option<Rc<dyn Fn(bool)>>,
    /// A submenu the pointer opened leaves the keyboard where it was.
    takes_focus: bool,
    /// A submenu tells the list that opened it when the pointer gets here.
    pointer_in: Option<Rc<dyn Fn()>>,
}

/// The items under a title of a menu, as one group named by it.
fn menu_section(cx: &mut BuildCx<'_>, name: &str, members: &[NodeId]) -> NodeId {
    let node = cx.container(
        LayoutStyle { align: Align::Stretch, ..LayoutStyle::stack(Axis::Vertical) },
        members,
        Paint::None,
    );
    cx.semantics(node, Semantics::new(Role::Group).name(name));
    node
}

impl View for MenuLevel<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let mut rows = Vec::new();
        let count = self.entries.iter().filter(|e| matches!(e, Entry::Item(_))).count();
        let focus_to = util::roving_cell(cx, self.takes_focus.then_some(0));
        let open_submenu: State<Option<(usize, bool)>> = cx.use_state(|| None);
        // Plain menus never pay for following the pointer.
        let has_submenus =
            self.entries.iter().any(|e| matches!(e, Entry::Item(item) if !item.submenu.is_empty()));
        let aim = SubmenuAim {
            last: cx.use_state(|| Rc::new(Cell::new(None))).get(),
            waiting: cx.use_state(|| None),
            due: cx.use_state(|| Rc::new(Cell::new(None))).get(),
        };
        if let Some((row, its_own)) = aim.waiting.get() {
            let now = cx.now();
            let due = aim.due.get().unwrap_or(now + SUBMENU_GRACE);
            if now >= due {
                aim.due.set(None);
                aim.waiting.set(None);
                switch_submenu(&open_submenu, row, its_own, &focus_to);
            } else {
                aim.due.set(Some(due));
                cx.wake_at(due);
            }
        } else {
            aim.due.set(None);
        }
        let mut item_index = 0;
        // The items under a title, kept apart to become a group named by it.
        let mut section: Option<(&str, Vec<NodeId>)> = None;
        for (i, entry) in self.entries.iter().enumerate() {
            match entry {
                Entry::Item(item) => {
                    let roving = util::Roving { index: item_index, count, focus_to: focus_to.clone() };
                    item_index += 1;
                    let row = ListRow {
                        roving,
                        label: &item.label,
                        icon: item.icon,
                        trailing: match &item.disabled {
                            Some(reason) if !reason.is_empty() => Some(reason.as_str()),
                            _ => item.shortcut.as_deref(),
                        },
                        checked: item.checked == Some(true),
                        destructive: item.destructive,
                        disabled: item.disabled.is_some(),
                        close: self.close.clone(),
                        on_click: item.on_select.clone(),
                        role: Role::MenuItem,
                        on_side: self.on_side.clone(),
                        element: item.element.as_deref().map(|view| view as &dyn View),
                        toggled: item.checked,
                        submenu: &item.submenu,
                        open_submenu: has_submenus.then(|| open_submenu.clone()),
                        aim: has_submenus.then(|| aim.clone()),
                        pointer_in: self.pointer_in.clone(),
                    };
                    let child = cx.keyed_child(i as u64, &row);
                    match &mut section {
                        Some((_, members)) => members.push(child),
                        None => rows.push(child),
                    }
                }
                Entry::Label(text) => {
                    if let Some((name, members)) = section.take() {
                        rows.push(menu_section(cx, name, &members));
                    }
                    let color = cx.theme().color(Semantic::InkMuted);
                    let title =
                        util::label(cx, &text.to_uppercase(), ravenrs_style::TextStyle::Caption, None, color);
                    let line = cx.container(
                        LayoutStyle {
                            height: Some(28.0),
                            padding: Insets::symmetric(0.0, 10.0),
                            align: Align::Center,
                            ..LayoutStyle::stack(Axis::Horizontal)
                        },
                        &[title],
                        Paint::None,
                    );
                    // The group says the name; the title itself is not read twice.
                    cx.semantics(line, Semantics::hidden());
                    rows.push(line);
                    section = Some((text.as_str(), Vec::new()));
                }
                Entry::Header(view) => {
                    let inner = cx.child(view.as_ref());
                    rows.push(cx.container(
                        LayoutStyle {
                            padding: Insets::symmetric(8.0, 10.0),
                            align: Align::Stretch,
                            ..LayoutStyle::stack(Axis::Vertical)
                        },
                        &[inner],
                        Paint::None,
                    ));
                    let line = cx.child(&crate::Divider::horizontal());
                    rows.push(cx.container(
                        LayoutStyle {
                            padding: Insets::symmetric(4.0, 4.0),
                            align: Align::Stretch,
                            ..LayoutStyle::stack(Axis::Vertical)
                        },
                        &[line],
                        Paint::None,
                    ));
                }
                Entry::Separator => {
                    if let Some((name, members)) = section.take() {
                        rows.push(menu_section(cx, name, &members));
                    }
                    let line = cx.child(&crate::Divider::horizontal());
                    rows.push(cx.container(
                        LayoutStyle {
                            padding: Insets::symmetric(4.0, 4.0),
                            align: Align::Stretch,
                            ..LayoutStyle::stack(Axis::Vertical)
                        },
                        &[line],
                        Paint::None,
                    ));
                }
            }
        }
        if let Some((name, members)) = section.take() {
            rows.push(menu_section(cx, name, &members));
        }
        let node = panel(cx, &rows, 6.0, 220.0);
        cx.semantics(node, Semantics::new(Role::Menu));
        // Closed by a screen reader or a test, as Escape does.
        let close = self.close.clone();
        cx.on_access(node, &[AccessAction::Dismiss], move |_, _| {
            close();
            true
        });
        if let Some(pointer_in) = self.pointer_in.clone() {
            cx.on_pointer_move(node, Rc::new(move |_, _| pointer_in()));
        }
        node
    }
}

impl View for DropdownMenu {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let own: State<bool> = cx.use_state(|| false);
        let open: Binding<bool> = self.open.clone().unwrap_or_else(|| own.binding());
        let toggle = open.clone();
        let anchor = if let Some(view) = &self.trigger {
            // Any view: it is clicked, or focused and pressed, as the button would be.
            let inner = cx.child(view.as_ref());
            let node = cx.container(
                LayoutStyle { align: Align::Stretch, ..LayoutStyle::stack(Axis::Vertical) },
                &[inner],
                Paint::None,
            );
            cx.on_click(node, Rc::new(move || toggle.set(!toggle.get())));
            let by_key = open.clone();
            cx.on_key(
                node,
                Rc::new(move |key, _| {
                    let opens = matches!(key, ravenrs_core::Key::Enter | ravenrs_core::Key::Space);
                    if opens {
                        by_key.set(!by_key.get());
                    }
                    opens
                }),
            );
            let radius = cx.theme().radii.md;
            cx.focusable(node, radius);
            cx.cursor(node, CursorIcon::Pointer);
            cx.semantics(node, Semantics::new(Role::Button).name(self.label.clone()));
            node
        } else {
            let shown = if self.icon_only { String::new() } else { self.label.clone() };
            let mut trigger = Button::new(shown)
                .style(self.style)
                .size(self.size)
                .on_click(move || toggle.set(!toggle.get()));
            if !self.icon_only {
                trigger = trigger.trailing_icon(IconName::ChevronDown);
            }
            if let Some(icon) = self.icon {
                trigger = trigger.icon(icon);
            }
            cx.child(&trigger)
        };
        menu_opener(cx, anchor, &open);
        let is_open = open.get();
        let name = self.icon_only.then(|| self.label.clone());
        cx.update_semantics(anchor, |s| {
            s.expanded = Some(is_open);
            if let Some(name) = name {
                s.name = Some(name);
            }
        });
        let was_open = cx.use_state(|| Rc::new(Cell::new(false))).get();
        if is_open {
            was_open.set(true);
            let close: Rc<dyn Fn()> = {
                let open = open.clone();
                Rc::new(move || open.set(false))
            };
            cx.overlay(
                anchor,
                self.placement,
                &MenuList { entries: &self.entries, close: close.clone(), on_side: None },
                Some(close),
            );
        } else if was_open.replace(false) {
            // Focus returns to the trigger when the menu closes.
            cx.request_focus_node(anchor);
        }
        anchor
    }
}

/// Picks one option from a list, shown in a field-like trigger. Enter, Space or
/// an arrow key opens the list with the current option focused; arrows move,
/// Enter picks, Escape closes, and focus returns to the field.
#[derive(Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Select {
    selected: Binding<usize>,
    options: Vec<String>,
    width: f32,
    label: Option<String>,
    state: util::EditorState,
    fill: bool,
    size: crate::ButtonSize,
    searchable: bool,
    icon: Option<IconName>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Select {
    /// A select over `options`; `selected` holds the zero-based index of the choice.
    pub fn new(selected: Binding<usize>, options: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            selected,
            options: options.into_iter().map(Into::into).collect(),
            width: 220.0,
            fill: false,
            label: None,
            state: util::EditorState::default(),
            size: crate::ButtonSize::Medium,
            searchable: false,
            icon: None,
        }
    }

    /// A select over values of any type, each with the text that shows it: `value` holds
    /// the value itself, not its position. A value that is not among the options shows
    /// nothing until one is picked.
    ///
    /// ```
    /// use ravenrs_reactive::State;
    /// use ravenrs_widgets::{Select, Ui};
    ///
    /// #[derive(Clone, PartialEq)]
    /// enum Quality {
    ///     Draft,
    ///     Final,
    /// }
    ///
    /// let quality = State::new(Quality::Final);
    /// let select = Select::of(quality.binding(), [(Quality::Draft, "Draft"), (Quality::Final, "Final")]);
    /// let mut ui = Ui::new(select, ravenrs_style::Theme::raven_dark());
    /// ui.update();
    /// ```
    pub fn of<T: Clone + PartialEq + 'static>(
        value: Binding<T>,
        options: impl IntoIterator<Item = (T, impl Into<String>)>,
    ) -> Self {
        let (values, labels): (Vec<T>, Vec<String>) =
            options.into_iter().map(|(value, label)| (value, label.into())).unzip();
        let values = Rc::new(values);
        let (read, write, known) = (value.clone(), value, values.clone());
        // Past the end when it is not among the options, which shows nothing.
        let selected = Binding::new(
            move || {
                let current = read.get();
                known.iter().position(|v| *v == current).unwrap_or(usize::MAX)
            },
            move |i: usize| {
                if let Some(value) = values.get(i) {
                    write.set(value.clone());
                }
            },
        );
        Self::new(selected, labels)
    }

    /// Opens with a search box that filters the options as you type.
    pub fn searchable(mut self) -> Self {
        self.searchable = true;
        self
    }

    /// An icon before the value, as a pin before a place, drawn as the chevron is: the same size and
    /// ink-muted. The name and the value screen readers announce do not change.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Sets the height and text size to line up with a [`Button`] of the same size
    /// (`Medium` by default).
    pub fn size(mut self, size: crate::ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// Takes the width of its parent, as other fields of a form do.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    /// Sets the width in logical pixels (220 by default).
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// The name screen readers announce, such as "Country". Inside a
    /// [`crate::FormField`], its label is used instead.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Turns the control off: it fades, leaves the tab order and ignores input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.state.disabled = disabled;
        self
    }

    /// Shows the value without letting it change; it can still be focused and read.
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.state.read_only = read_only;
        self
    }
}

#[allow(missing_debug_implementations)] // internal: shared with the components' crates, hidden
#[doc(hidden)]
pub struct Options<'a> {
    pub options: &'a [String],
    pub selected: Binding<usize>,
    pub close: Rc<dyn Fn()>,
    pub width: f32,
}

impl View for Options<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let current = self.selected.get();
        let count = self.options.len();
        // Nothing to start from when the value is not among the options.
        let focus_to = list_focus(cx, if current < count { current } else { 0 });
        let rows: Vec<NodeId> = self
            .options
            .iter()
            .enumerate()
            .map(|(i, option)| {
                let selected = self.selected.clone();
                let row = ListRow {
                    roving: util::Roving { index: i, count, focus_to: focus_to.clone() },
                    label: option,
                    icon: None,
                    trailing: None,
                    checked: i == current,
                    destructive: false,
                    disabled: false,
                    close: self.close.clone(),
                    on_click: Some(Rc::new(move || selected.set(i))),
                    role: Role::ListBoxOption,
                    on_side: None,
                    element: None,
                    toggled: None,
                    submenu: &[],
                    open_submenu: None,
                    aim: None,
                    pointer_in: None,
                };
                let node = cx.keyed_child(i as u64, &row);
                // Found by its value, which stays with it when the list changes, and chosen
                // by the action as by a click.
                cx.test_id(node, &format!("option:{option}"));
                let (selected, close) = (self.selected.clone(), self.close.clone());
                cx.on_access(node, &[AccessAction::Select], move |_, _| {
                    selected.set(i);
                    close();
                    true
                });
                node
            })
            .collect();
        let node = panel(cx, &rows, 6.0, self.width);
        cx.semantics(node, Semantics::new(Role::ListBox));
        node
    }
}

impl View for Select {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let open: State<bool> = cx.use_state(|| false);
        let query: State<String> = cx.use_state(String::new);
        let highlight: State<usize> = cx.use_state(|| 0);
        let state = self.state;
        let is_open = open.get() && state.accepts_input();
        let hovered = cx.is_hovered() && state.accepts_input();
        let current = self.options.get(self.selected.get()).map_or("", String::as_str);
        // On one line: a name longer than the field ends with an ellipsis.
        let attrs = util::attrs(&theme, self.size.text_style(), None);
        let ink = state.ink(theme.color(Semantic::Ink));
        let label = cx.text_truncated(current, &attrs, ink, LayoutStyle::leaf());
        let label = cx.container(
            LayoutStyle { grow: 1.0, min_width: Some(0.0), ..LayoutStyle::stack(Axis::Horizontal) },
            &[label],
            Paint::None,
        );
        let side = if self.size == crate::ButtonSize::Mini { 12.0 } else { 16.0 };
        let lead =
            self.icon.map(|name| util::icon(cx, name, side, state.ink(theme.color(Semantic::InkMuted))));
        let chevron = util::icon(
            cx,
            if is_open { IconName::ChevronUp } else { IconName::ChevronDown },
            side,
            state.ink(theme.color(Semantic::InkMuted)),
        );
        let border = if is_open {
            Border { width: 1.5, color: theme.color(Semantic::Accent) }
        } else {
            let base = theme.color(Semantic::ControlBorder);
            Border {
                width: 1.0,
                color: state.ink(if hovered { base.lerp(theme.color(Semantic::Ink), 0.25) } else { base }),
            }
        };
        let style = LayoutStyle {
            padding: Insets::symmetric(
                0.0,
                if matches!(self.size, crate::ButtonSize::Small | crate::ButtonSize::Mini) {
                    8.0
                } else {
                    12.0
                },
            ),
            width: (!self.fill).then_some(self.width),
            height: Some(self.size.height()),
            spacing: 8.0,
            align: Align::Center,
            align_self: Some(if self.fill { Align::Stretch } else { Align::Fit }),
            ..LayoutStyle::stack(Axis::Horizontal)
        };
        let paint = QuadPaint {
            corner_radius: theme.radii.md,
            border: Some(border),
            ..QuadPaint::new(state.fill(theme.color(Semantic::Control)))
        };
        let children: Vec<NodeId> = lead.into_iter().chain([label, chevron]).collect();
        let node = cx.container(style, &children, Paint::Quad(paint));
        cx.semantics(label, Semantics::hidden());
        let mut semantics = Semantics::new(Role::ComboBox).value(current).expanded(is_open);
        if let Some(label) = &self.label {
            semantics = semantics.name(label.clone());
        }
        cx.semantics(node, state.semantics(semantics));
        if state.disabled {
            return node;
        }
        if !state.accepts_input() {
            cx.focusable(node, theme.radii.md);
            return node;
        }
        // A new search each time, starting from the current option.
        let reset: Rc<dyn Fn()> = {
            let (query, highlight, selected) = (query.clone(), highlight.clone(), self.selected.clone());
            let count = self.options.len();
            Rc::new(move || {
                query.set(String::new());
                highlight.set(Some(selected.get()).filter(|i| *i < count).unwrap_or(0));
            })
        };
        let (shown, from_start) = (open.clone(), reset.clone());
        cx.on_access(node, &[AccessAction::Expand, AccessAction::Collapse], move |action, _| {
            from_start();
            shown.set(action == AccessAction::Expand);
            true
        });
        let (toggle, new_search) = (open.clone(), reset.clone());
        cx.on_click(
            node,
            Rc::new(move || {
                new_search();
                toggle.update(|o| *o = !*o);
            }),
        );
        // Arrow keys open the list too, like a native select.
        let opener = open.clone();
        cx.on_key(
            node,
            Rc::new(move |key, _| {
                let opens = matches!(key, ravenrs_core::Key::ArrowDown | ravenrs_core::Key::ArrowUp);
                if opens {
                    reset();
                    opener.set(true);
                }
                opens
            }),
        );
        cx.focusable(node, theme.radii.md);
        cx.cursor(node, CursorIcon::Pointer);
        let was_open = cx.use_state(|| Rc::new(Cell::new(false))).get();
        if !is_open && was_open.replace(false) {
            // Focus returns to the field when the list closes.
            cx.request_focus();
        }
        if is_open {
            was_open.set(true);
            let close: Rc<dyn Fn()> = {
                let open = open.clone();
                Rc::new(move || open.set(false))
            };
            if self.searchable {
                let pick: Rc<dyn Fn(usize)> = {
                    let (selected, close) = (self.selected.clone(), close.clone());
                    Rc::new(move |i| {
                        selected.set(i);
                        close();
                    })
                };
                let list = SearchPanel {
                    options: &self.options,
                    current: Some(self.selected.get()),
                    pick,
                    query,
                    highlight,
                    open: open.clone(),
                    width: self.width,
                };
                cx.overlay(node, Placement::Below, &list, Some(close));
            } else {
                let list = Options {
                    options: &self.options,
                    selected: self.selected.clone(),
                    close: close.clone(),
                    width: self.width,
                };
                cx.overlay(node, Placement::Below, &list, Some(close));
            }
        }
        node
    }
}

/// A modal dialog over a dimmed backdrop, shown while `open` is true.
/// Clicking the backdrop, the close button or pressing Escape closes it, and each of
/// the three can be turned off for what must not be dismissed by accident.
///
/// ```
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{Dialog, Ui};
///
/// let open = State::new(true);
/// // Only its own buttons or Escape close it: a stray click does not lose what was typed.
/// let dialog = Dialog::new(open.binding(), "Discard the changes?").close_on_backdrop(false).close_button(false);
/// let mut ui = Ui::new(dialog, ravenrs_style::Theme::raven_dark());
/// ui.update();
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Dialog {
    open: Binding<bool>,
    title: String,
    description: Option<String>,
    content: Option<AnyView>,
    actions: Vec<AnyView>,
    width: f32,
    close_label: Option<String>,
    close_on_escape: bool,
    close_on_backdrop: bool,
    close_button: bool,
}

impl fmt::Debug for Dialog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Dialog").field("title", &self.title).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Dialog {
    /// A dialog shown while `open` is true.
    pub fn new(open: Binding<bool>, title: impl Into<String>) -> Self {
        Self {
            open,
            title: title.into(),
            description: None,
            content: None,
            actions: Vec::new(),
            width: 460.0,
            close_label: None,
            close_on_escape: true,
            close_on_backdrop: true,
            close_button: true,
        }
    }

    /// Adds a muted description under the title.
    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }

    /// Sets the dialog body.
    pub fn content(mut self, content: impl View + 'static) -> Self {
        self.content = Some(Box::new(content));
        self
    }

    /// The widest the dialog gets, in logical pixels (460 by default). It always
    /// fits the window.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// The close button's name for screen readers (from [`Labels`](crate::Labels) by default).
    pub fn close_label(mut self, label: impl Into<String>) -> Self {
        self.close_label = Some(label.into());
        self
    }

    /// Whether Escape closes it (it does by default).
    pub fn close_on_escape(mut self, close: bool) -> Self {
        self.close_on_escape = close;
        self
    }

    /// Whether a click on the backdrop closes it (it does by default).
    pub fn close_on_backdrop(mut self, close: bool) -> Self {
        self.close_on_backdrop = close;
        self
    }

    /// Whether it shows the X in its corner (it does by default).
    pub fn close_button(mut self, show: bool) -> Self {
        self.close_button = show;
        self
    }

    /// Buttons at the bottom-right, in order.
    pub fn action(mut self, action: impl View + 'static) -> Self {
        self.actions.push(Box::new(action));
        self
    }
}

struct DialogLayer<'a> {
    dialog: &'a Dialog,
}

impl View for DialogLayer<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let viewport = cx.viewport();
        let d = self.dialog;
        let close = d.open.clone();
        let title = util::label(cx, &d.title, TextStyle::Title, None, theme.color(Semantic::Ink));
        let title = cx.container(
            LayoutStyle { grow: 1.0, ..LayoutStyle::stack(Axis::Horizontal) },
            &[title],
            Paint::None,
        );
        cx.semantics(title, Semantics::new(Role::Heading).level(2));
        let mut header = vec![title];
        if d.close_button {
            header.push(
                cx.child(
                    &IconButton::new(IconName::X)
                        .label(d.close_label.clone().unwrap_or_else(|| cx.labels().close.clone()))
                        .size(crate::ButtonSize::Small)
                        .on_click(move || close.set(false))
                        .test_id("close"),
                ),
            );
        }
        let header = cx.container(
            LayoutStyle { align: Align::Center, spacing: 12.0, ..LayoutStyle::stack(Axis::Horizontal) },
            &header,
            Paint::None,
        );
        let mut body = vec![header];
        if let Some(text) = &d.description {
            body.push(util::label(cx, text, TextStyle::Body, None, theme.color(Semantic::InkMuted)));
        }
        if let Some(content) = &d.content {
            body.push(cx.child(content.as_ref()));
        }
        if !d.actions.is_empty() {
            let actions: Vec<NodeId> = d.actions.iter().map(|a| cx.child(a.as_ref())).collect();
            body.push(cx.container(
                LayoutStyle {
                    spacing: 10.0,
                    justify: Justify::End,
                    padding: Insets { top: 8.0, ..Insets::ZERO },
                    ..LayoutStyle::stack(Axis::Horizontal)
                },
                &actions,
                Paint::None,
            ));
        }
        let card = cx.container(
            LayoutStyle {
                width: Some((viewport.width - 32.0).clamp(240.0, d.width.max(240.0))),
                padding: Insets::uniform(24.0),
                spacing: 14.0,
                align: Align::Stretch,
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &body,
            Paint::Quad(QuadPaint {
                corner_radius: theme.radii.xl,
                border: Some(Border { width: 1.0, color: theme.color(Semantic::Border) }),
                shadow: Some(theme.elevation.raised),
                ..QuadPaint::new(theme.floating_surface())
            }),
        );
        let mut semantics = Semantics::new(Role::Dialog).name(d.title.clone()).modal();
        if let Some(text) = &d.description {
            semantics = semantics.description(text.clone());
        }
        cx.semantics(card, semantics);
        // Closed by a screen reader or a test, as Escape and the close button do.
        let shut = d.open.clone();
        cx.on_access(card, &[AccessAction::Dismiss], move |_, _| {
            shut.set(false);
            true
        });
        // The card swallows clicks so only the backdrop closes the dialog.
        cx.cursor(card, CursorIcon::Default);
        cx.motion(
            card,
            Motion::new()
                .surface_exit()
                .enter(Effect::moved(0.0, 8.0).with_scale(0.96), theme.motion.fast)
                .exit(Effect { opacity: 0.0, ..Effect::IDENTITY.with_scale(0.98) }, theme.motion.fast),
        );
        let scrim = motion::scrim(cx, viewport);
        let backdrop = cx.container(
            LayoutStyle {
                width: Some(viewport.width),
                height: Some(viewport.height),
                align: Align::Center,
                justify: Justify::Center,
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &[scrim, card],
            Paint::None,
        );
        // Still a target when it does not close: the click must not reach what is behind.
        let close = d.close_on_backdrop.then(|| d.open.clone());
        cx.on_click(
            backdrop,
            Rc::new(move || {
                if let Some(close) = &close {
                    close.set(false);
                }
            }),
        );
        backdrop
    }
}

impl View for Dialog {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let anchor = cx.empty();
        if self.open.get() {
            // It takes Escape even when it does not close, or a layer under it would.
            let close = self.close_on_escape.then(|| self.open.clone());
            cx.overlay(
                anchor,
                Placement::Fill,
                &DialogLayer { dialog: self },
                Some(Rc::new(move || {
                    if let Some(close) = &close {
                        close.set(false);
                    }
                })),
            );
        }
        anchor
    }
}

/// A search box over a list of options, as a [`Combobox`] and a searchable
/// [`Select`](crate::Select) open. `pick` also has to close it.
#[allow(missing_debug_implementations)] // internal: shared with the components' crates, hidden
#[doc(hidden)]
pub struct SearchPanel<'a> {
    pub options: &'a [String],
    pub current: Option<usize>,
    pub pick: Rc<dyn Fn(usize)>,
    pub query: State<String>,
    pub highlight: State<usize>,
    pub open: State<bool>,
    pub width: f32,
}

impl View for SearchPanel<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let q = self.query.get();
        let matches: Vec<usize> =
            (0..self.options.len()).filter(|&i| fuzzy_match(&self.options[i], &q)).collect();
        let hl = self.highlight.get().min(matches.len().saturating_sub(1));
        let (current, pick) = (self.current, self.pick.clone());
        let (h, m, p, open) =
            (self.highlight.clone(), Rc::new(matches.clone()), pick.clone(), self.open.clone());
        let field = cx.child(
            &TextField::new(self.query.binding())
                .placeholder(cx.labels().search.clone())
                .icon(IconName::Search)
                .compact()
                .autofocus()
                .intercept_keys(Rc::new(move |key, _| {
                    match key {
                        Key::ArrowDown if !m.is_empty() => h.update(|x| *x = (*x + 1).min(m.len() - 1)),
                        Key::ArrowUp => h.update(|x| *x = x.saturating_sub(1)),
                        Key::Enter => {
                            if let Some(&i) = m.get(h.get().min(m.len().saturating_sub(1))) {
                                p(i);
                            }
                        }
                        Key::Escape => open.set(false),
                        _ => return false,
                    }
                    true
                })),
        );
        let mut rows = vec![field];
        for (n, &i) in matches.iter().enumerate().take(50) {
            let p = pick.clone();
            rows.push(search_row(cx, &self.options[i], current == Some(i), n == hl, Rc::new(move || p(i))));
        }
        if matches.is_empty() {
            rows.push(util::label(
                cx,
                &cx.labels().no_results.clone(),
                TextStyle::Callout,
                None,
                theme.color(Semantic::InkMuted),
            ));
        }
        let node = panel(cx, &rows, 6.0, self.width);
        cx.semantics(node, Semantics::new(Role::ListBox));
        node
    }
}

/// One option under a search box: what a [`Combobox`] and a lookup list show.
#[doc(hidden)]
pub fn search_row(
    cx: &mut BuildCx<'_>,
    text: &str,
    selected: bool,
    highlighted: bool,
    on_pick: Rc<dyn Fn()>,
) -> NodeId {
    let theme = *cx.theme();
    let ink = theme.color(Semantic::Ink);
    let label = util::label(cx, text, TextStyle::Body, selected.then_some(Weight::SEMIBOLD), ink);
    let mut items = vec![cx.container(
        LayoutStyle { grow: 1.0, ..LayoutStyle::stack(Axis::Horizontal) },
        &[label],
        Paint::None,
    )];
    if selected {
        items.push(util::icon(cx, IconName::Check, 16.0, theme.color(Semantic::Accent).lerp(ink, 0.3)));
    }
    let fill = if highlighted { ink.with_alpha(0.07) } else { Color::TRANSPARENT };
    let row = cx.container(
        LayoutStyle {
            height: Some(34.0),
            padding: Insets::symmetric(0.0, 10.0),
            align: Align::Center,
            ..LayoutStyle::stack(Axis::Horizontal)
        },
        &items,
        Paint::Quad(QuadPaint { corner_radius: 7.0, ..QuadPaint::new(fill) }),
    );
    cx.semantics(row, Semantics::new(Role::ListBoxOption).selected(selected).active(highlighted));
    // Found by its text, which stays with it while the search filters the list.
    cx.test_id(row, &format!("option:{text}"));
    let pick = on_pick.clone();
    cx.on_access(row, &[AccessAction::Select], move |_, _| {
        pick();
        true
    });
    cx.on_click(row, on_pick);
    cx.cursor(row, CursorIcon::Pointer);
    row
}

/// Is every character of `query` found in order in `text`? (case-insensitive)
#[doc(hidden)]
pub fn fuzzy_match(text: &str, query: &str) -> bool {
    let text = text.to_lowercase();
    let mut chars = text.chars();
    query.to_lowercase().chars().filter(|c| !c.is_whitespace()).all(|q| chars.any(|c| c == q))
}
