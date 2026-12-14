//! The window of an application: navigation, commands and the view.

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs_app::{ActionInput, Application, ModelNode, ObjectSpace, SettingScope, ViewInfo, ViewKind};
use ravenrs_core::Insets;
use ravenrs_layout::{Align, Axis, LayoutStyle};
use ravenrs_reactive::{Binding, State};
use ravenrs_style::{Semantic, TextStyle, Theme, Weight};
use ravenrs_widgets::{
    Alert, AnyView, Breadcrumb, BuildCx, Button, ButtonSize, ButtonStyle, Divider, IconButton, IconName,
    KeyBar, KeyBarItem, Keyed, NodeId, Paint, ScrollView, Sidebar, SidebarCollapse, SidebarItem,
    SidebarSection, SidebarState, SidebarTrigger, Text, TextField, ThemePicker, Tone, VStack, View, ViewExt,
};

use crate::container::{ActionContainer, icon_named};
use crate::detail_view::DetailView;
use crate::list_view::ListView;
use crate::nested::PopupHost;
use crate::session::EditorRegistry;
use crate::session::{Session, Words};
use crate::values::display;

const NARROW_WINDOW: f32 = 720.0;
/// The name the theme someone chose goes under.
const THEME_SETTING: &str = "theme";
/// Whether the theme follows the system's light and dark, kept next to the theme ("true" or
/// "false").
const FOLLOW_SETTING: &str = "theme.follow_system";
/// How far everything on a page stands from its edges, so it all starts on one line.
const PAGE_GUTTER: f32 = 16.0;
/// The longest line of a description that is still comfortable to read.
const READING_WIDTH: f32 = 760.0;

/// The pieces of a window, for a template to arrange.
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct TemplateParts {
    /// The navigation.
    pub navigation: AnyView,
    /// Where the view is, and the commands.
    pub header: AnyView,
    /// The view, or what went wrong above it.
    pub content: AnyView,
    /// A bar of the keys of what can be done here. Only a template made to be used from the
    /// keyboard shows it.
    pub keys: AnyView,
    /// The kind of view in the window, if any.
    pub kind: Option<ViewKind>,
}

impl std::fmt::Debug for TemplateParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TemplateParts").finish_non_exhaustive()
    }
}

/// Arranges a window. Replacing it changes the whole look of an application, and nothing else.
pub trait FrameTemplate {
    /// Puts the pieces where they go.
    fn arrange(&self, parts: TemplateParts) -> AnyView;

    /// Whether it shows [`TemplateParts::keys`]. Then the commands above leave their keys to that
    /// bar, so no key answers twice.
    fn shows_keys(&self) -> bool {
        false
    }

    /// Whether it shows [`TemplateParts::navigation`]. Without it, there is no ⌘K palette of
    /// places either: going elsewhere is up to the view, and an application shown inside another
    /// leaves that key to the outer one.
    fn shows_navigation(&self) -> bool {
        true
    }
}

/// Navigation on the side, commands above the view.
#[derive(Clone, Copy, Debug, Default)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct MainTemplate;

impl FrameTemplate for MainTemplate {
    fn arrange(&self, parts: TemplateParts) -> AnyView {
        let main = VStack::new((parts.header, parts.content)).spacing(0.0).align(Align::Stretch).grow(1.0);
        Box::new(
            ravenrs_widgets::HStack::new((parts.navigation, main))
                .spacing(0.0)
                .align(Align::Stretch)
                .grow(1.0),
        )
    }
}

/// A window for use at a counter: the view takes it all, with the keys of what can be done always in
/// sight below it. Going elsewhere is up to the actions.
#[derive(Clone, Copy, Debug, Default)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct CounterTemplate;

impl FrameTemplate for CounterTemplate {
    fn shows_keys(&self) -> bool {
        true
    }

    fn shows_navigation(&self) -> bool {
        false
    }

    fn arrange(&self, parts: TemplateParts) -> AnyView {
        // A dashboard is a screen of its own; a list or a form still needs its commands.
        let mut rows: Vec<AnyView> = Vec::with_capacity(3);
        if parts.kind != Some(ViewKind::Dashboard) {
            rows.push(parts.header);
        }
        rows.push(Box::new(parts.content.grow(1.0)));
        rows.push(parts.keys);
        Box::new(VStack::new(rows).spacing(0.0).align(Align::Stretch).grow(1.0))
    }
}

/// The keys of what can be done here, from the actions that have one.
struct ActionKeys {
    session: Session,
}

impl View for ActionKeys {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let session = &self.session;
        let actions = session.frame().actions();
        let mut bar = KeyBar::new();
        for action in actions.iter().filter(|action| action.is_active()) {
            let Some(hotkey) = action.hotkey_text().and_then(crate::hotkeys::hotkey_of) else { continue };
            let (run, session) = (action.clone(), session.clone());
            let mut item = KeyBarItem::new(hotkey, action.caption().to_owned(), move || {
                session.run_action(&run, ActionInput::None);
            })
            .disabled(!action.is_enabled());
            if *action.action_category() == ravenrs_app::ActionCategory::Save {
                item = item.primary();
            }
            bar = bar.item(item);
        }
        cx.child(&bar.padding(8.0))
    }
}

/// What a locked window shows.
struct LockedWindow {
    session: Session,
    title: String,
    check: Rc<dyn Fn(&str) -> bool>,
}

impl View for LockedWindow {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let typed: State<String> = cx.use_state(String::new);
        let wrong: State<bool> = cx.use_state(|| false);
        let words = self.session.words().clone();
        let submit = {
            let (session, check, wrong, typed) =
                (self.session.clone(), self.check.clone(), wrong.clone(), typed.clone());
            move |text: String| {
                if check(text.trim()) {
                    wrong.set(false);
                    session.locked().set(None);
                } else {
                    wrong.set(true);
                }
                typed.set(String::new());
            }
        };
        let (read, write) = (typed.clone(), typed.clone());
        let field = TextField::new(Binding::new(move || read.get(), move |value: String| write.set(value)))
            .secure()
            .autofocus()
            .width(280.0)
            .placeholder(words.unlock.clone())
            .on_submit(submit);
        let mut lines: Vec<AnyView> =
            vec![Box::new(Text::new(self.title.clone()).style(TextStyle::Title)), Box::new(field)];
        if wrong.get() {
            lines.push(Box::new(Text::new(words.unlock_wrong.clone()).foreground(Semantic::Danger)));
        }
        cx.child(
            &VStack::new(vec![Box::new(VStack::new(lines).spacing(12.0).align(Align::Center)) as AnyView])
                .align(Align::Center)
                .justify(ravenrs_layout::Justify::Center)
                .grow(1.0),
        )
    }
}

/// The first light and the first dark theme among `themes`, by whether their text is light.
fn system_pair(themes: &[ravenrs_style::Theme]) -> Option<(ravenrs_style::Theme, ravenrs_style::Theme)> {
    let dark =
        |theme: &&ravenrs_style::Theme| theme.palette.ink.contrast_ratio(ravenrs_core::Color::WHITE) < 2.0;
    let night = themes.iter().find(dark)?;
    let day = themes.iter().find(|theme| !dark(theme))?;
    Some((*day, *night))
}

fn hash_of(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// A whole application window, generated from its model.
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct AppShell {
    session: Session,
    template: Rc<dyn FrameTemplate>,
    theme_menu: bool,
    theme: Option<ravenrs_style::Theme>,
    themes: Option<Vec<ravenrs_style::Theme>>,
    brand: Option<crate::navigation::Brand>,
    counts: crate::navigation::Counts,
    sections: Rc<std::collections::HashMap<String, String>>,
    palette: State<bool>,
    theme_applied: std::cell::Cell<bool>,
    kept_theme: RefCell<Option<String>>,
    kept_follow: std::cell::Cell<Option<bool>>,
    sidebar: SidebarState,
    menu: NavigationMenu,
}

impl std::fmt::Debug for AppShell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppShell").field("session", &self.session).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl AppShell {
    /// A window over this application. `space` makes the unit of work of each view.
    pub fn new<S: ObjectSpace + 'static>(application: Application, space: impl Fn() -> S + 'static) -> Self {
        Self::with_options(application, space, Words::default(), EditorRegistry::default())
    }

    /// Like [`new`](Self::new), with the words of its screens and controls of its own.
    pub fn with_options<S: ObjectSpace + 'static>(
        application: Application,
        space: impl Fn() -> S + 'static,
        words: Words,
        editors: EditorRegistry,
    ) -> Self {
        let factory: Rc<dyn Fn() -> Rc<RefCell<dyn ObjectSpace>>> =
            Rc::new(move || Rc::new(RefCell::new(space())) as Rc<RefCell<dyn ObjectSpace>>);
        Self::from_factory(application, factory, words, editors)
    }

    pub(crate) fn from_factory(
        application: Application,
        factory: crate::session::SpaceFactory,
        words: Words,
        editors: EditorRegistry,
    ) -> Self {
        let session = Session::new(application, factory, words, editors, None);
        // The list editors that come with the framework; the sessions it opens share them.
        crate::list_editors::register(&session);
        if let Some(first) = session.first_view() {
            session.show_view_now(&first);
        }
        Self {
            session,
            template: Rc::new(MainTemplate),
            theme_menu: true,
            theme: None,
            themes: None,
            brand: None,
            counts: Rc::default(),
            sections: Rc::default(),
            palette: State::new(false),
            theme_applied: std::cell::Cell::new(false),
            kept_theme: RefCell::new(None),
            kept_follow: std::cell::Cell::new(None),
            sidebar: SidebarState::new(true),
            menu: NavigationMenu::default(),
        }
    }

    /// Starts on this theme, the look of an application with a look of its own.
    pub fn theme(mut self, theme: ravenrs_style::Theme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Offers only these themes in the menu, such as the application's own, instead of the three of
    /// RavenRS. It starts on the first unless [`AppShell::theme`] says otherwise; the one someone
    /// chooses is kept as any other. With a light and a dark one among them, the first of each is
    /// what following the system switches between.
    pub fn themes(mut self, themes: impl IntoIterator<Item = ravenrs_style::Theme>) -> Self {
        let themes: Vec<_> = themes.into_iter().collect();
        self.themes = (!themes.is_empty()).then_some(themes);
        self
    }

    /// Shows `mark`, such as an `IconTile` or an `Image`, beside the title at the top of the
    /// navigation. Reduced to icons, only the mark stays, and screen readers hear the title.
    pub fn brand(mut self, mark: impl View + 'static) -> Self {
        let subtitle = self.brand.take().and_then(|brand| brand.subtitle);
        self.brand = Some(crate::navigation::Brand { mark: Rc::new(Box::new(mark)), subtitle });
        self
    }

    /// A line under the title of the [`AppShell::brand`], such as the organization this is.
    pub fn brand_subtitle(mut self, text: impl Into<String>) -> Self {
        if let Some(brand) = &mut self.brand {
            brand.subtitle = Some(text.into());
        }
        self
    }

    /// A count beside the navigation item `item`, worked out again whenever records change. `count`
    /// reads through the session, with the person's permissions; `None` shows nothing.
    pub fn navigation_count(
        mut self,
        item: impl Into<String>,
        count: impl Fn(&Session) -> Option<crate::NavigationCount> + 'static,
    ) -> Self {
        let mut counts = (*self.counts).clone();
        counts.insert(item.into(), Rc::new(count));
        self.counts = Rc::new(counts);
        self
    }

    /// The sections that gather groups of the navigation, by the group's id.
    pub(crate) fn sections(mut self, sections: std::collections::HashMap<String, String>) -> Self {
        self.sections = Rc::new(sections);
        self
    }

    pub(crate) fn counts(mut self, counts: crate::navigation::Counts) -> Self {
        self.counts = counts;
        self
    }

    /// The menu of themes, with those of the application when it has its own.
    fn theme_picker(&self) -> Option<ThemePicker> {
        self.theme_menu.then(|| match &self.themes {
            Some(themes) => ThemePicker::of(themes.iter().copied()),
            None => ThemePicker::new(),
        })
    }

    /// Arranges the window with this.
    pub fn template(mut self, template: impl FrameTemplate + 'static) -> Self {
        self.template = Rc::new(template);
        self
    }

    /// Keeps people on the theme the application started with, for one that has a look of its own.
    pub fn without_theme_menu(mut self) -> Self {
        self.theme_menu = false;
        self.session.set_theme_menu(false);
        self
    }

    /// Hands exported files over to this, with their name and bytes, instead of asking the
    /// person where to save them.
    pub fn on_file(self, handler: impl Fn(String, Vec<u8>) + 'static) -> Self {
        self.session.set_on_file(Rc::new(handler));
        self
    }

    /// Hands addresses to open over to this.
    pub fn on_url(self, handler: impl Fn(String) + 'static) -> Self {
        self.session.set_on_url(Rc::new(handler));
        self
    }

    /// Whether the navigation is open, shared with the button that opens it in a narrow window.
    /// An application that saves or drives it passes a [`SidebarState::controlled`] one.
    pub fn sidebar(mut self, state: SidebarState) -> Self {
        self.sidebar = state;
        self
    }

    /// Draws the navigation tighter, each item in one short row.
    pub fn compact_navigation(mut self, on: bool) -> Self {
        self.menu.compact = on;
        self
    }

    /// Puts first in the navigation an item that opens the commands, with the ⌘K it already
    /// answers to.
    pub fn navigation_search(mut self, on: bool) -> Self {
        self.menu.search = on;
        self
    }

    /// Puts at the foot of the navigation an item that folds it to its icons and opens it again,
    /// as ⌘B already does, and says so. Pass a [`SidebarState::controlled`] one to [`AppShell::sidebar`] to remember it.
    pub fn navigation_collapse(mut self, on: bool) -> Self {
        self.menu.collapse = on;
        self
    }

    /// Shows the window inside another application's, as a page of it: the outer one keeps ⌘K
    /// and ⌘B, so neither answers twice, and this one has no palette of its own. The theme is the
    /// window's too: what [`AppShell::theme`] and [`AppShell::themes`] say, or what was kept, does
    /// not change it, though whoever picks one in the menu does.
    pub fn inside_another(mut self, on: bool) -> Self {
        self.menu.inside = on;
        self
    }

    /// Whether the navigation is open.
    pub fn sidebar_state(&self) -> SidebarState {
        self.sidebar.clone()
    }

    /// What its screens share.
    pub fn session(&self) -> Session {
        self.session.clone()
    }

    /// Brings back the theme this person left, the first time, and keeps it whenever it changes.
    fn keep_theme(&self, cx: &mut BuildCx<'_>) {
        // Without the menu the theme is the application's, and nothing is kept. Inside another
        // application it is the window's, and the outer one keeps it.
        if !self.theme_menu || self.menu.inside {
            return;
        }
        let Some(store) = self.session.settings() else { return };
        let scope = match self.session.account() {
            Some(account) => SettingScope::User(account.name),
            None => SettingScope::Global,
        };
        let state = cx.theme_state();
        self.keep_tokens(&*store, &scope, &state);
        // After the theme kept, so that following the system wins over it.
        self.keep_follow(cx, &*store, &scope, &state);
    }

    /// The theme itself, as its tokens: put back on the first build, written when it changes.
    fn keep_tokens(
        &self,
        store: &dyn ravenrs_app::SettingsStore,
        scope: &SettingScope,
        state: &State<ravenrs_style::Theme>,
    ) {
        let mut kept = self.kept_theme.borrow_mut();
        if kept.is_none() {
            let stored = store.get(scope, THEME_SETTING).ok().flatten();
            // What is kept comes from outside the program, and what makes no sense is left out.
            if let Some(theme) = stored
                .as_deref()
                .and_then(|text| Theme::from_tokens_json(text).ok())
                .filter(Theme::is_readable)
            {
                state.set(theme);
                *kept = stored;
                return;
            }
            *kept = Some(state.with(Theme::to_tokens_json));
            return;
        }
        let now = state.with(Theme::to_tokens_json);
        if kept.as_deref() != Some(now.as_str()) {
            if let Err(why) = store.set(scope, THEME_SETTING, &now) {
                self.session.show_message(ravenrs_app::Message::new(why, ravenrs_app::MessageKind::Error));
            }
            *kept = Some(now);
        }
    }

    /// Whether the theme follows the system, kept like the theme: read on the first build, and
    /// written again whenever it changes. When it is on, the system's theme wins over the one
    /// kept, as soon as the platform says which it is.
    fn keep_follow(
        &self,
        cx: &mut BuildCx<'_>,
        store: &dyn ravenrs_app::SettingsStore,
        scope: &SettingScope,
        state: &State<ravenrs_style::Theme>,
    ) {
        let appearance = cx.system_appearance();
        let follows = appearance.follows();
        match self.kept_follow.get() {
            None => {
                let stored = store.get(scope, FOLLOW_SETTING).ok().flatten();
                let follow = stored.as_deref() == Some("true");
                if follow && !follows {
                    appearance.set_follow(true, state);
                }
                self.kept_follow.set(Some(follow || follows));
            }
            Some(kept) if kept != follows => {
                let value = if follows { "true" } else { "false" };
                if let Err(why) = store.set(scope, FOLLOW_SETTING, value) {
                    self.session
                        .show_message(ravenrs_app::Message::new(why, ravenrs_app::MessageKind::Error));
                }
                self.kept_follow.set(Some(follows));
            }
            Some(_) => {}
        }
    }

    fn navigation(&self, current: Option<&ViewInfo>) -> AnyView {
        let model = self.session.model();
        let mut content: Vec<AnyView> = Vec::new();
        let words = self.session.words();
        if self.menu.search {
            let palette = self.palette.clone();
            content.push(Box::new(
                SidebarItem::new(IconName::Search, words.search_command.clone())
                    .compact()
                    .shortcut("⌘K")
                    .on_click(move || palette.set(true)),
            ));
        }
        let mut section: Option<String> = None;
        if let Some(root) = model.get("NavigationItems") {
            for group in root.in_order() {
                if let Some(view) = group.text("View") {
                    if self.session.can_open(None, &group.id, view) {
                        content.push(self.navigation_item(group, view, current));
                    }
                    continue;
                }
                let rows: Vec<(SidebarItem, bool)> = group
                    .in_order()
                    .into_iter()
                    .filter_map(|item| {
                        let view = item.text("View")?;
                        self.session
                            .can_open(Some(&group.id), &item.id, view)
                            .then(|| self.navigation_row(item, view, current))
                    })
                    .collect();
                // A group gathered in a section is one item, with its own as a submenu that is
                // open while the screen is one of them.
                if let Some(gathered) = self.sections.get(&group.id).filter(|_| !rows.is_empty()) {
                    if section.as_ref() != Some(gathered) {
                        content.push(Box::new(SidebarSection::new(gathered.clone())));
                        section = Some(gathered.clone());
                    }
                    let icon = group.text("Icon").and_then(icon_named).unwrap_or(IconName::Folder);
                    let open = rows.iter().any(|(_, selected)| *selected);
                    let mut parent =
                        SidebarItem::new(icon, group.text("Caption").unwrap_or(&group.id).to_owned())
                            .expanded(open);
                    if self.menu.compact {
                        parent = parent.compact();
                    }
                    content
                        .push(Box::new(rows.into_iter().fold(parent, |parent, (row, _)| parent.item(row))));
                    continue;
                }
                section = None;
                let items: Vec<AnyView> = rows.into_iter().map(|(row, _)| Box::new(row) as AnyView).collect();
                if !items.is_empty() {
                    content.push(Box::new(SidebarSection::new(
                        group.text("Caption").unwrap_or(&group.id).to_owned(),
                    )));
                    content.extend(items);
                }
            }
        }
        let sidebar = Sidebar::new(content)
            .collapsible(SidebarCollapse::Icons)
            .narrow_below(NARROW_WINDOW)
            .shortcut(!self.menu.inside)
            .state(self.sidebar.clone())
            .header(match &self.brand {
                Some(brand) => Box::new(brand.view(self.session.title())) as AnyView,
                None => Box::new(
                    Text::new(self.session.title()).style(TextStyle::Headline).font_weight(Weight::SEMIBOLD),
                ),
            });
        let (due, _) = self.session.reminders().get();
        let reminders = (due > 0).then(|| {
            let showing = self.session.reminders().clone();
            Button::new(format!("{} ({due})", self.session.words().reminders))
                .style(ButtonStyle::Ghost)
                .size(ButtonSize::Small)
                .on_click(move || showing.update(|(_, open)| *open = true))
        });
        let account = self.session.account();
        let running = crate::jobs::running(&self.session);
        let collapse = self.menu.collapse.then(|| {
            let state = self.sidebar.clone();
            let caption = if state.is_open() { words.collapse_menu.clone() } else { words.open_menu.clone() };
            SidebarItem::new(IconName::PanelLeft, caption)
                .compact()
                .shortcut("⌘B")
                .on_click(move || state.toggle())
        });
        if running.is_none()
            && reminders.is_none()
            && account.is_none()
            && !self.theme_menu
            && collapse.is_none()
        {
            return Box::new(sidebar);
        }
        let last: Option<AnyView> = match account {
            Some(account) => Some(self.account_of(account)),
            None => self.theme_menu.then(|| Box::new(self.theme_picker()) as AnyView),
        };
        Box::new(
            sidebar
                .footer(VStack::new((running, reminders, collapse, last)).spacing(4.0).align(Align::Stretch)),
        )
    }

    fn account_of(&self, account: crate::session::Account) -> AnyView {
        let words = self.session.words();
        let (changing, leaving, sign_out) =
            (self.session.clone(), self.session.clone(), account.sign_out.clone());
        Box::new(
            ravenrs_widgets::HStack::new((
                Text::new(account.name).style(TextStyle::Callout).grow(1.0),
                // What falls due, as each person chooses to be told.
                crate::due::choice_button(&self.session),
                self.theme_picker(),
                // Only where passwords are kept here: on a server, its own way in does this.
                self.session.frame().security().map(|_| {
                    IconButton::new(IconName::Key)
                        .label(words.change_password.clone())
                        .size(ButtonSize::Small)
                        .on_click(move || crate::password::show_change_password(&changing))
                }),
                IconButton::new(IconName::LogOut)
                    .label(words.sign_out.clone())
                    .size(ButtonSize::Small)
                    .on_click(move || {
                        let sign_out = sign_out.clone();
                        leaving.leaving(move || sign_out());
                    }),
            ))
            .spacing(4.0)
            .align(Align::Center),
        )
    }

    fn navigation_item(&self, item: &ModelNode, view: &str, current: Option<&ViewInfo>) -> AnyView {
        Box::new(self.navigation_row(item, view, current).0)
    }

    /// The row of an item, and whether the screen showing is its own.
    fn navigation_row(
        &self,
        item: &ModelNode,
        view: &str,
        current: Option<&ViewInfo>,
    ) -> (SidebarItem, bool) {
        let model = self.session.model();
        let entity_of = |id: &str| model.at(&["Views", id]).and_then(|n| n.text("Entity"));
        let selected = current
            .is_some_and(|c| c.id == view || (c.entity.is_some() && c.entity.as_deref() == entity_of(view)));
        let icon = item.text("Icon").and_then(icon_named).unwrap_or(ravenrs_widgets::IconName::File);
        let (session, target) = (self.session.clone(), view.to_owned());
        let key = item.text("ObjectKey").map(str::to_owned);
        let mut row = SidebarItem::new(icon, item.text("Caption").unwrap_or(&item.id).to_owned())
            .selected(selected)
            .on_click(move || session.open_navigation(&target, key.as_deref()));
        if self.menu.compact {
            row = row.compact();
        }
        // Read under the revision, so a change to the records draws it again.
        let count = self.counts.get(&item.id).and_then(|count| {
            self.session.revision();
            count(&self.session)
        });
        let row = match count {
            Some(crate::NavigationCount { shown, tone: Some(tone), spoken: Some(spoken) }) => {
                row.badge_spoken(ravenrs_widgets::Badge::new(shown).tone(tone), spoken)
            }
            Some(crate::NavigationCount { shown, tone: Some(tone), .. }) => {
                row.badge(ravenrs_widgets::Badge::new(shown).tone(tone))
            }
            Some(crate::NavigationCount { shown, spoken: Some(spoken), .. }) => {
                row.count_spoken(shown, spoken)
            }
            Some(crate::NavigationCount { shown, spoken: None, .. }) => row.count(shown),
            None => row,
        };
        (row, selected)
    }

    fn trail(&self, view: Option<&ViewInfo>) -> Vec<String> {
        let Some(view) = view else { return vec![self.session.title()] };
        let Some(entity) = view.entity.as_deref().and_then(|name| self.session.entity(name)) else {
            let model = self.session.model();
            let caption = model.at(&["Views", &view.id]).and_then(|node| node.text("Caption"));
            return vec![caption.unwrap_or(&view.id).to_owned()];
        };
        let mut trail = vec![entity.caption.clone()];
        if view.kind == ViewKind::Detail
            && let Some(form) = self.session.form()
        {
            trail.push(if form.is_new {
                self.session.words().new_record.clone()
            } else {
                entity
                    .default_property()
                    .map(|field| display(field, &form.original.get(&field.name)))
                    .unwrap_or_default()
            });
        }
        trail
    }

    fn header(&self, view: Option<&ViewInfo>, narrow: bool) -> AnyView {
        // In a narrow window the navigation is a sheet, and this is the way to it.
        let trigger = narrow.then(|| SidebarTrigger::new(self.sidebar.clone()));
        // What is showing in place of the view has its own commands.
        if self.session.full().is_some() {
            return match trigger {
                Some(trigger) => Box::new(
                    VStack::new((
                        VStack::new((trigger,))
                            .align(Align::Start)
                            .padding(Insets::symmetric(8.0, PAGE_GUTTER)),
                        Divider::horizontal(),
                    ))
                    .spacing(0.0)
                    .align(Align::Stretch),
                ),
                None => Box::new(VStack::new(Vec::<AnyView>::new())),
            };
        }
        // One place is a title; only going deeper makes it a way back.
        let trail = self.trail(view);
        let place: AnyView = match trail.as_slice() {
            [only] => {
                Box::new(Text::new(only.clone()).style(TextStyle::Headline).font_weight(Weight::SEMIBOLD))
            }
            _ => Box::new(Breadcrumb::new(trail)),
        };
        Box::new(
            VStack::new((
                VStack::new((
                    ravenrs_widgets::HStack::new((trigger, place)).spacing(8.0).align(Align::Center),
                    ActionContainer::new(self.session.clone(), []).keys_elsewhere(self.template.shows_keys()),
                ))
                .spacing(8.0)
                .align(Align::Stretch)
                .padding(Insets::symmetric(12.0, PAGE_GUTTER)),
                Divider::horizontal(),
            ))
            .spacing(0.0)
            .align(Align::Stretch),
        )
    }

    fn content(&self, view: Option<&ViewInfo>) -> AnyView {
        let session = &self.session;
        let body: AnyView = match view {
            _ if session.full().is_some() => session
                .full()
                .map_or_else(|| Box::new(Text::new(session.title())) as AnyView, |content| content()),
            Some(view) if view.kind == ViewKind::List => Box::new(Keyed::new(
                hash_of(&view.id),
                ListView::new(session.clone(), session.frame(), view.clone())
                    .padding(PAGE_GUTTER)
                    .stretch()
                    .grow(1.0),
            )),
            Some(view) if view.kind == ViewKind::Detail => {
                let form = session.form().map_or(0, |form| Rc::as_ptr(&form) as usize as u64);
                Box::new(ScrollView::new((Keyed::new(
                    form,
                    DetailView::new(session.clone(), view.clone()).padding(PAGE_GUTTER),
                ),)))
            }
            Some(view) if view.kind == ViewKind::Dashboard => Box::new(ScrollView::new((Keyed::new(
                hash_of(&view.id),
                crate::DashboardView::new(session.clone(), view.clone()).padding(PAGE_GUTTER),
            ),))),
            Some(view) => Box::new(Text::new(view.id.clone())),
            None => Box::new(Text::new(session.title()).style(TextStyle::Body)),
        };
        let description = view
            .filter(|_| session.full().is_none())
            .filter(|view| view.kind == ViewKind::List)
            .and_then(|view| {
                session
                    .model()
                    .at(&["Views", &view.id])
                    .and_then(|node| node.text("Description"))
                    .map(str::to_owned)
            })
            .map(|text| {
                VStack::new((Text::new(text)
                    .style(TextStyle::Callout)
                    .foreground(Semantic::InkMuted)
                    .stretch()
                    .max_width(READING_WIDTH),))
                .align(Align::Stretch)
                .padding(Insets { top: PAGE_GUTTER, right: PAGE_GUTTER, bottom: 0.0, left: PAGE_GUTTER })
            });
        Box::new(
            VStack::new((
                description,
                session.error().map(|error| {
                    Alert::message(error).tone(Tone::Danger).padding(Insets {
                        top: PAGE_GUTTER,
                        right: PAGE_GUTTER,
                        bottom: 0.0,
                        left: PAGE_GUTTER,
                    })
                }),
                body,
            ))
            .spacing(0.0)
            .align(Align::Stretch)
            .grow(1.0),
        )
    }
}

impl View for AppShell {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        // The application's own look first, so a theme the person kept still wins over it. The
        // theme is one for the window, so an application inside another leaves it alone.
        if !self.theme_applied.replace(true) && !self.menu.inside {
            let first = self.themes.as_ref().and_then(|themes| themes.first().copied());
            if let Some(theme) = self.theme.or(first) {
                cx.theme_state().set(theme);
            }
            if let Some((light, dark)) = self.themes.as_deref().and_then(system_pair) {
                cx.system_appearance().set_themes(light, dark, &cx.theme_state());
            }
        }
        self.keep_theme(cx);
        self.session.set_theme(*cx.theme());
        let session = &self.session;
        session.jobs().connect(cx.ui_waker());
        session.poll_background();
        let view = session.frame().view();
        let view = view.as_ref();
        // Above whatever the template does, so none can leave it out.
        let mut parts: Vec<NodeId> = session
            .notices()
            .into_iter()
            .enumerate()
            .map(|(index, notice)| {
                let tone = match notice.kind {
                    ravenrs_app::NoticeKind::Info => Tone::Accent,
                    ravenrs_app::NoticeKind::Danger => Tone::Danger,
                    _ => Tone::Warning,
                };
                cx.keyed_child(index as u64, &Alert::new(notice.title, notice.message).tone(tone))
            })
            .collect();
        if let Some(lock) = session.locked().get() {
            let locked = LockedWindow { session: session.clone(), title: lock.title, check: lock.check };
            parts.push(cx.child(&locked));
            return cx.container(
                LayoutStyle {
                    grow: 1.0,
                    min_height: Some(0.0),
                    align: Align::Stretch,
                    align_self: Some(Align::Stretch),
                    ..LayoutStyle::stack(Axis::Vertical)
                },
                &parts,
                Paint::None,
            );
        }
        let narrow = cx.viewport().width < NARROW_WINDOW;
        let window = self.template.arrange(TemplateParts {
            navigation: self.navigation(view),
            header: self.header(view, narrow),
            content: self.content(view),
            keys: Box::new(ActionKeys { session: session.clone() }),
            kind: view.map(|view| view.kind),
        });
        parts.push(cx.child(&window));
        if self.template.shows_navigation() && !self.menu.inside {
            let palette = crate::navigation::commands(session)
                .into_iter()
                .fold(ravenrs_widgets::CommandPalette::new(self.palette.binding()), |palette, command| {
                    palette.command(command)
                });
            parts.push(cx.child(&palette));
        }
        parts.push(cx.child(session.confirm()));
        parts.push(cx.child(&PopupHost::new(session.clone())));
        parts.push(cx.child(&session.toaster()));
        // What changed, for screen readers; it takes no room.
        parts.push(cx.child(&session.announcer().region()));
        cx.container(
            LayoutStyle {
                grow: 1.0,
                min_height: Some(0.0),
                align: Align::Stretch,
                align_self: Some(Align::Stretch),
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &parts,
            Paint::None,
        )
    }
}

/// How the navigation is drawn: all off, as it always was, unless the application asks.
#[derive(Clone, Copy, Debug, Default)]
struct NavigationMenu {
    compact: bool,
    search: bool,
    collapse: bool,
    inside: bool,
}
