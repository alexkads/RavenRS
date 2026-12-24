//! More than one window: the desktop a session plays for an app that opens others, as a platform
//! does. The session is in one window at a time and holds what is of that one; the desktop keeps
//! the rest.

use std::collections::HashMap;
use std::ops::{Deref, DerefMut};

use ravenrs_core::{AccessTree, Event, Key, Modifiers, Point, PointerButton, Rect, Size};
use ravenrs_style::Theme;
use ravenrs_widgets_base::{Nothing, Ui, WindowKey, WindowRequest, Windows};

use crate::{DRAG_START, E2e, E2eError, E2eResult, ErrorCode, Locator, Query, matching, refer, way};

/// A window open on the desktop of a session besides the app's, as [`E2e::windows`] lists it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct WindowInfo {
    /// What tells it from the others.
    pub key: WindowKey,
    /// Its title, which [`E2e::window`] finds it by.
    pub title: String,
    /// Where it is on the desktop, and its size.
    pub rect: Rect,
    /// Whether the pointer is carrying it, above all the others.
    pub held: bool,
    /// Whether it has the keyboard.
    pub focused: bool,
}

/// A window the session is not in, with what the session holds of the one it is in.
struct Pane {
    key: WindowKey,
    ui: Ui,
    tree: AccessTree,
    refs: HashMap<u64, u32>,
}

impl Pane {
    fn new(key: WindowKey, ui: Ui) -> Self {
        Self { key, ui, tree: AccessTree::default(), refs: HashMap::new() }
    }
}

/// The interface of a window that closed: there is nothing in it.
fn closed() -> Ui {
    let mut ui = Ui::new(Nothing, Theme::default());
    ui.update();
    ui
}

/// A window a view asks for.
struct Opened {
    request: WindowRequest,
    /// Where the view last asked for it, or the system put it since then.
    rect: Rect,
}

impl Opened {
    /// The screen it fills, while its rectangle waits.
    fn filled(&self, windows: &Windows) -> Option<Rect> {
        Some(windows.screen(self.request.full_screen()?)?.rect)
    }

    fn place(&self, windows: &Windows) -> Rect {
        self.filled(windows).unwrap_or(self.rect)
    }
}

/// What a session keeps to play the desktop. The app's window is always open.
pub(crate) struct Desktop {
    /// Where the views read the windows and the screens.
    windows: Windows,
    /// Those besides the app's, in the order they opened.
    open: Vec<Opened>,
    /// Every window but the one the session is in.
    others: Vec<Pane>,
    /// The window the session is in, which may have closed meanwhile.
    here: WindowKey,
    /// The window with the keyboard.
    focused: WindowKey,
    /// Those that lost the keyboard while a drag went on, and hear of it once it is over.
    unfocused: Vec<WindowKey>,
    /// The keys held, which a window hears of as it gets the keyboard.
    held: Modifiers,
    /// The window the pointer is over.
    over: Option<WindowKey>,
    /// The window a button went down in, which hears the pointer until it goes up.
    captured: Option<WindowKey>,
}

impl Desktop {
    fn new(windows: Windows) -> Self {
        Self {
            windows,
            open: Vec::new(),
            others: Vec::new(),
            here: WindowKey::MAIN,
            focused: WindowKey::MAIN,
            unfocused: Vec::new(),
            held: Modifiers::default(),
            over: None,
            captured: None,
        }
    }

    fn opened(&self, window: WindowKey) -> Option<&Opened> {
        self.open.iter().find(|opened| opened.request.key == window)
    }

    fn is_open(&self, window: WindowKey) -> bool {
        window == WindowKey::MAIN || self.opened(window).is_some()
    }

    /// The window on top at a point of the desktop: one in the hand stays above the others.
    fn window_at(&self, at: Point) -> Option<WindowKey> {
        let children = self.open.iter().map(|opened| (opened.request.is_held(), opened.request.key));
        let there = children.chain([(false, WindowKey::MAIN)]).filter_map(|(held, window)| {
            let place = self.windows.place_of(window).filter(|place| place.contains(at))?;
            Some(((held, place.front), window))
        });
        there.max_by_key(|(above, _)| *above).map(|(_, window)| window)
    }

    /// A window as a failure names it.
    fn name_of(&self, window: WindowKey) -> String {
        self.opened(window).map_or_else(
            || "the window of the app".to_owned(),
            |opened| format!("the window {:?}", opened.request.title()),
        )
    }
}

/// What a window hears when the keys held change and no other key goes with them.
fn holding(modifiers: Modifiers) -> Event {
    Event::KeyUp { key: Key::Other("Modifiers".to_owned()), modifiers }
}

/// More than one window, for an app that opens others with `BuildCx::window`.
impl E2e {
    /// Gives the session a desktop with these `screens`, the main one first, and the app's window
    /// at `at`. From then on it does what a platform does for an app with more than one window:
    /// it opens, moves and closes those the views ask for with `BuildCx::window`, says where each
    /// one is, and passes the keyboard to the one that opens, that is clicked or that a view calls.
    /// Until then the session has one window only, as on the web.
    ///
    /// A point of the desktop is a logical pixel on every screen.
    ///
    /// ```
    /// use ravenrs_core::{Point, Rect};
    /// use ravenrs_e2e::{E2e, E2eResult};
    /// use ravenrs_reactive::State;
    /// use ravenrs_style::Theme;
    /// use ravenrs_widgets::{BuildCx, Button, ChildWindow, NodeId, View, ViewExt};
    ///
    /// /// A button that shows a preview in a window of its own, on the second screen.
    /// struct Report(State<bool>);
    ///
    /// impl View for Report {
    ///     fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
    ///         let preview = self.0.clone();
    ///         if preview.get() {
    ///             let print = Button::new("Print").on_click(move || preview.set(false)).test_id("print");
    ///             cx.window(ChildWindow::new(1, "Preview", Rect::new(1500.0, 80.0, 400.0, 300.0), print));
    ///         }
    ///         let preview = self.0.clone();
    ///         cx.child(&Button::new("Preview").on_click(move || preview.set(true)).test_id("preview"))
    ///     }
    /// }
    ///
    /// fn printing_closes_the_preview() -> E2eResult {
    ///     let screens = [Rect::new(0.0, 0.0, 1400.0, 900.0), Rect::new(1400.0, 0.0, 1920.0, 1080.0)];
    ///     let mut e2e = E2e::new(Report(State::new(false)), Theme::raven_dark())
    ///         .with_desktop(screens, Point::new(40.0, 40.0));
    ///     e2e.by_test_id("preview").click()?;
    ///     e2e.window("Preview")?.by_test_id("print").click()?;
    ///     assert!(e2e.windows().is_empty());
    ///     Ok(())
    /// }
    /// # printing_closes_the_preview().unwrap();
    /// ```
    pub fn with_desktop(mut self, screens: impl IntoIterator<Item = Rect>, at: Point) -> Self {
        let windows = self.ui.windows();
        windows.set_supported(true);
        windows.set_screens(screens.into_iter().collect());
        windows.set_place(WindowKey::MAIN, at, self.ui.viewport(), 1.0);
        windows.raised(WindowKey::MAIN);
        self.desktop = Some(Box::new(Desktop::new(windows)));
        // The views were built with no screens to look at.
        self.ui.ui_waker().wake();
        self.frame();
        self
    }

    /// The windows open besides the app's, in the order they opened.
    pub fn windows(&self) -> Vec<WindowInfo> {
        let Some(desktop) = &self.desktop else { return Vec::new() };
        let info = |opened: &Opened| WindowInfo {
            key: opened.request.key,
            title: opened.request.title().to_owned(),
            rect: opened.place(&desktop.windows),
            held: opened.request.is_held(),
            focused: opened.request.key == desktop.focused,
        };
        desktop.open.iter().map(info).collect()
    }

    /// Takes the session into the window with this title: what it finds, does and checks is there
    /// until the value this returns is dropped, and then the session is back where it was.
    ///
    /// A key pressed there gives that window the keyboard first. In the app's window, keys go to
    /// the one that has it, as on a real desktop.
    ///
    /// Fails with [`ErrorCode::NotFound`] when no window has the title, and with
    /// [`ErrorCode::Ambiguous`] when more than one does.
    pub fn window(&mut self, title: &str) -> E2eResult<InWindow<'_>> {
        let titled = self.windows().into_iter().filter(|window| window.title == title);
        let titled: Vec<WindowKey> = titled.map(|window| window.key).collect();
        let [window] = titled.as_slice() else { return Err(self.no_window(title, titled.len())) };
        let back = self.enter(*window);
        Ok(InWindow { e2e: self, back })
    }

    /// Why `title` does not say which window, when `found` have it.
    fn no_window(&self, title: &str, found: usize) -> E2eError {
        let fail = |code, why: &str| self.failure(code, format!("window {title:?}: {why}"));
        if self.desktop.is_none() {
            return fail(ErrorCode::NotFound, "the session has one window only")
                .hint("give it screens with `E2e::with_desktop`");
        }
        if found > 1 {
            return fail(ErrorCode::Ambiguous, &format!("{found} windows have this title"))
                .hint("give each one a title of its own");
        }
        let open: Vec<String> = self.windows().iter().map(|window| format!("{:?}", window.title)).collect();
        if open.is_empty() {
            return fail(ErrorCode::NotFound, "no window is open besides the app's");
        }
        fail(ErrorCode::NotFound, &format!("no window has this title; open: {}", open.join(", ")))
    }

    /// Brings the window the session is in to the front and gives it the keyboard, with nothing in
    /// it clicked.
    pub fn bring_to_front(&mut self) {
        self.take_keyboard();
        self.frame();
    }

    /// Moves the pointer to `at` and presses the primary button there, in the window on top at that
    /// point of the desktop. That window hears the pointer until [`Self::desktop_up`], wherever it
    /// goes; where there is none, nothing hears it. Without [`Self::with_desktop`], the window is
    /// the whole desktop.
    pub fn desktop_down(&mut self, at: Point) {
        self.in_window_at(at, |e2e, at| {
            e2e.move_to(at);
            e2e.mouse_down(at);
        });
        self.pointer = at;
    }

    /// Moves the pointer to a point of the desktop.
    pub fn desktop_to(&mut self, at: Point) {
        self.in_window_at(at, Self::move_to);
        self.pointer = at;
    }

    /// Lets go of the primary button at a point of the desktop.
    pub fn desktop_up(&mut self, at: Point) {
        if self.pointer != at {
            self.desktop_to(at);
        }
        self.in_window_at(at, Self::mouse_up);
    }

    /// Holds these keys down from now on, for the keys and the clicks that come next, until it is
    /// called again; `Modifiers::default()` lets go of them. What [`Self::press_with`] holds goes
    /// with its key.
    pub fn hold(&mut self, modifiers: Modifiers) {
        self.held = modifiers;
        self.send(&holding(modifiers));
    }
}

/// What the session asks of its desktop. Each one works with no desktop too, on the only window.
impl E2e {
    /// The interface of the app's window, wherever the session is.
    pub(crate) fn app(&self) -> &Ui {
        self.ui_in(WindowKey::MAIN).unwrap_or(&self.ui)
    }

    /// Whether the session is in the app's window.
    pub(crate) fn in_app(&self) -> bool {
        self.desktop.as_ref().is_none_or(|desktop| desktop.here == WindowKey::MAIN)
    }

    /// Whether the window the session is in has the keyboard.
    pub(crate) fn has_keyboard(&self) -> bool {
        self.desktop.as_ref().is_none_or(|desktop| desktop.here == desktop.focused)
    }

    /// Whether what is typed goes to the node `id` of the window the session is in.
    pub(crate) fn has_focus(&self, id: u64) -> bool {
        self.tree.focus == Some(id) && self.has_keyboard()
    }

    /// The window with the keyboard, as a failure names it.
    pub(crate) fn keyboard_window(&self) -> String {
        self.desktop.as_ref().map(|desktop| desktop.name_of(desktop.focused)).unwrap_or_default()
    }

    /// Gives the window the session is in the keyboard, unless it has it.
    pub(crate) fn take_keyboard(&mut self) {
        if let Some(here) = self.desktop.as_ref().map(|desktop| desktop.here) {
            self.activate(here);
        }
    }

    /// `modifiers`, with those [`Self::hold`] keeps down.
    pub(crate) fn with_held(&self, modifiers: Modifiers) -> Modifiers {
        let held = self.held;
        Modifiers {
            shift: modifiers.shift || held.shift,
            ctrl: modifiers.ctrl || held.ctrl,
            alt: modifiers.alt || held.alt,
            meta: modifiers.meta || held.meta,
            base_key: modifiers.base_key,
        }
    }

    /// A point of the window the session is in, on the desktop.
    pub(crate) fn on_desktop(&self, at: Point) -> Point {
        let place = self.desktop.as_ref().and_then(|desktop| desktop.windows.place_of(desktop.here));
        place.map_or(at, |place| place.to_desktop(at))
    }

    /// The interface of every window.
    pub(crate) fn every_ui(&mut self) -> impl Iterator<Item = &mut Ui> {
        let others = self.desktop.iter_mut().flat_map(|desktop| &mut desktop.others);
        std::iter::once(&mut self.ui).chain(others.map(|pane| &mut pane.ui))
    }

    /// Tells every window the session's time.
    pub(crate) fn tell_time(&mut self) {
        let clock = self.clock;
        for ui in self.every_ui() {
            ui.set_time(clock);
        }
    }

    /// Draws every window once, and opens, moves and closes those the views ask for.
    pub(crate) fn draw(&mut self) {
        let Some(windows) = self.desktop.as_ref().map(|desktop| desktop.windows.clone()) else {
            self.ui.update();
            return;
        };
        if let Some(place) = windows.place_of(WindowKey::MAIN) {
            windows.set_place(WindowKey::MAIN, place.origin, self.app().viewport(), place.unit);
        }
        if let Some(app) = self.ui_in_mut(WindowKey::MAIN) {
            app.update();
        }
        let mut front = self.follow_views(&windows);
        let open = self.desktop.iter().flat_map(|desktop| &desktop.open);
        let open: Vec<WindowRequest> = open.map(|opened| opened.request.clone()).collect();
        for request in open {
            if let Some(ui) = self.ui_in_mut(request.key) {
                ui.update();
                if ui.take_close() {
                    request.close();
                }
            }
        }
        if let Some(called) = windows.take_called().filter(|window| self.is_open(*window)) {
            windows.raised(called);
            front = Some(called);
        }
        if let Some(window) = front {
            self.pass_keyboard(window);
        }
        self.tell_unfocused();
    }

    /// Whether another [`Self::draw`] would change something: a window has more to draw, or the ones
    /// open are not those the views ask for.
    pub(crate) fn unsettled(&self) -> bool {
        let Some(desktop) = &self.desktop else { return self.ui.needs_redraw() };
        let asked = self.asked();
        self.ui.needs_redraw()
            || desktop.others.iter().any(|pane| pane.ui.needs_redraw())
            || asked.len() != desktop.open.len()
            || !asked.iter().all(|request| desktop.open.iter().any(|opened| opened.request.same(request)))
    }

    /// Reads the tree of every window again. No two parts have the same reference, whatever windows
    /// they are in.
    pub(crate) fn read(&mut self) {
        self.tree = self.ui.access_tree();
        refer(&self.tree, &mut self.refs, &mut self.next_ref);
        for pane in self.desktop.iter_mut().flat_map(|desktop| &mut desktop.others) {
            pane.tree = pane.ui.access_tree();
            refer(&pane.tree, &mut pane.refs, &mut self.next_ref);
        }
    }

    /// Hands an event of the window the session is in to the window that hears it.
    pub(crate) fn deliver(&mut self, event: &Event) {
        let Some(desktop) = &mut self.desktop else {
            self.ui.handle_event(event);
            return;
        };
        if let Event::KeyDown { modifiers, .. } | Event::KeyUp { modifiers, .. } = event {
            desktop.held = *modifiers;
            let window = self.key_window();
            self.tell(window, event);
            return;
        }
        let window = desktop.captured.unwrap_or(desktop.here);
        if !desktop.is_open(window) {
            return;
        }
        let event = match event {
            Event::PointerMove { position } => {
                self.point_at(Some(window));
                Event::PointerMove { position: self.seen_from(window, *position) }
            }
            Event::PointerDown { position, button } => {
                self.activate(window);
                self.capture(Some(window));
                Event::PointerDown { position: self.seen_from(window, *position), button: *button }
            }
            Event::PointerUp { position, button } => {
                self.capture(None);
                Event::PointerUp { position: self.seen_from(window, *position), button: *button }
            }
            _ => {
                self.ui.handle_event(event);
                return;
            }
        };
        self.tell(window, &event);
    }

    /// Why `query` finds nothing, when it has to do with the windows: the one the session is in
    /// closed, or the part is in another.
    pub(crate) fn elsewhere(&self, query: &Query) -> Option<E2eError> {
        let desktop = self.desktop.as_ref()?;
        if !desktop.is_open(desktop.here) {
            let what = format!("{query}: the window the session is in closed");
            let hint = "the session leaves it when the value `E2e::window` returned is dropped";
            return Some(self.failure(ErrorCode::NotFound, what).hint(hint));
        }
        // Missing from a part of this window, it is not to be looked for in others.
        if query.parent().is_some() {
            return None;
        }
        let shows = |pane: &&Pane| matching(&pane.tree, &pane.refs, query).next().is_some();
        let there = desktop.others.iter().find(shows)?.key;
        let (here, other) = (desktop.name_of(desktop.here), desktop.name_of(there));
        let hint = desktop.opened(there).map_or_else(
            || "the session is back there when the value `E2e::window` returned is dropped".to_owned(),
            |opened| format!("take the session there with `E2e::window({:?})`", opened.request.title()),
        );
        let what = format!("{query}: it is not in {here}, but in {other}");
        Some(self.failure(ErrorCode::NotFound, what).hint(hint))
    }
}

/// How the desktop is played, one window at a time.
impl E2e {
    /// The interface of `window`, while it is open. Without a desktop there is one.
    fn ui_in(&self, window: WindowKey) -> Option<&Ui> {
        match &self.desktop {
            Some(desktop) if desktop.here != window => {
                desktop.others.iter().find(|pane| pane.key == window).map(|pane| &pane.ui)
            }
            _ => Some(&self.ui),
        }
    }

    fn ui_in_mut(&mut self, window: WindowKey) -> Option<&mut Ui> {
        match &mut self.desktop {
            Some(desktop) if desktop.here != window => {
                desktop.others.iter_mut().find(|pane| pane.key == window).map(|pane| &mut pane.ui)
            }
            _ => Some(&mut self.ui),
        }
    }

    fn is_open(&self, window: WindowKey) -> bool {
        self.desktop.as_ref().is_some_and(|desktop| desktop.is_open(window))
    }

    fn tell(&mut self, window: WindowKey, event: &Event) {
        if let Some(ui) = self.ui_in_mut(window) {
            ui.handle_event(event);
        }
    }

    /// Takes the session into `window`, and returns the one it was in.
    fn enter(&mut self, window: WindowKey) -> WindowKey {
        let Some(desktop) = &mut self.desktop else { return WindowKey::MAIN };
        let left = std::mem::replace(&mut desktop.here, window);
        if left == window {
            return left;
        }
        let at = desktop.others.iter().position(|pane| pane.key == window);
        // One that closed while the session was elsewhere left nothing.
        let mut pane = at.map_or_else(|| Pane::new(window, closed()), |at| desktop.others.swap_remove(at));
        std::mem::swap(&mut self.ui, &mut pane.ui);
        std::mem::swap(&mut self.tree, &mut pane.tree);
        std::mem::swap(&mut self.refs, &mut pane.refs);
        pane.key = left;
        if desktop.is_open(left) {
            desktop.others.push(pane);
        }
        left
    }

    /// Takes `step` in the window that hears the pointer at `at`, with that point as the window has
    /// it, and comes back. Over no window, the pointer only leaves the one it was over.
    fn in_window_at(&mut self, at: Point, step: impl FnOnce(&mut Self, Point)) {
        let Some(desktop) = &self.desktop else {
            step(self, at);
            return;
        };
        let Some(window) = desktop.captured.or_else(|| desktop.window_at(at)) else {
            self.point_at(None);
            self.frame();
            return;
        };
        let place = desktop.windows.place_of(window);
        let back = self.enter(window);
        step(self, place.map_or(at, |place| place.from_desktop(at)));
        self.enter(back);
    }

    /// A point of the window the session is in, as `window` has it.
    fn seen_from(&self, window: WindowKey, at: Point) -> Point {
        let Some(desktop) = self.desktop.as_ref().filter(|desktop| desktop.here != window) else { return at };
        desktop.windows.place_of(window).map_or(at, |place| place.from_desktop(self.on_desktop(at)))
    }

    fn capture(&mut self, window: Option<WindowKey>) {
        if let Some(desktop) = &mut self.desktop {
            desktop.captured = window;
        }
    }

    /// The pointer goes over `window`, and the one it was over hears that it left.
    fn point_at(&mut self, window: Option<WindowKey>) {
        let Some(desktop) = &mut self.desktop else { return };
        let left = std::mem::replace(&mut desktop.over, window);
        if let Some(left) = left.filter(|_| left != window) {
            self.tell(left, &Event::PointerLeave);
        }
    }

    /// The window a drag started in, which hears the keys too until it is over.
    fn dragging(&self) -> Option<WindowKey> {
        let desktop = self.desktop.as_ref()?;
        let others = desktop.others.iter().map(|pane| (pane.key, &pane.ui));
        let mut all = others.chain([(desktop.here, &self.ui)]);
        all.find(|(_, ui)| ui.is_dragging()).map(|(window, _)| window)
    }

    /// The window a key goes to: one the session was taken into gets the keyboard for it.
    fn key_window(&mut self) -> WindowKey {
        if let Some(window) = self.dragging() {
            return window;
        }
        if !self.in_app() {
            self.take_keyboard();
        }
        self.desktop.as_ref().map_or(WindowKey::MAIN, |desktop| desktop.focused)
    }

    /// Brings an open window to the front and gives it the keyboard, unless it has it.
    fn activate(&mut self, window: WindowKey) {
        let Some(desktop) = &self.desktop else { return };
        if desktop.is_open(window) && desktop.focused != window {
            desktop.windows.raised(window);
            self.pass_keyboard(window);
        }
    }

    /// Passes the keyboard to `window`, which hears what is held. The one that had it hears that
    /// nothing is held any more, and that the keyboard went away.
    fn pass_keyboard(&mut self, window: WindowKey) {
        let Some(desktop) = self.desktop.as_mut().filter(|desktop| desktop.focused != window) else { return };
        let before = std::mem::replace(&mut desktop.focused, window);
        let held = desktop.held;
        desktop.unfocused.push(before);
        self.tell(before, &holding(Modifiers::default()));
        self.tell_unfocused();
        self.tell(window, &holding(held));
    }

    /// Tells the windows that lost the keyboard, once no drag goes on: one goes on while the keyboard
    /// passes between the windows of the app.
    fn tell_unfocused(&mut self) {
        if self.dragging().is_some() {
            return;
        }
        let Some(desktop) = &mut self.desktop else { return };
        let focused = desktop.focused;
        for window in std::mem::take(&mut desktop.unfocused) {
            if window != focused {
                self.tell(window, &Event::FocusLost);
            }
        }
    }

    /// The windows the latest builds ask for. One can ask for others of its own.
    fn asked(&self) -> Vec<WindowRequest> {
        let mut asked = self.app().child_windows().to_vec();
        let mut at = 0;
        while let Some(window) = asked.get(at).map(|request| request.key) {
            if let Some(ui) = self.ui_in(window) {
                asked.extend_from_slice(ui.child_windows());
            }
            at += 1;
        }
        asked
    }

    /// Opens the windows the views ask for, moves those that changed and closes the ones no view
    /// asks for any more. Returns the one that takes the keyboard, if any.
    fn follow_views(&mut self, windows: &Windows) -> Option<WindowKey> {
        let asked = self.asked();
        let open = self.desktop.iter().flat_map(|desktop| &desktop.open).map(|opened| opened.request.key);
        let gone = open.filter(|window| asked.iter().all(|request| request.key != *window));
        for window in gone.collect::<Vec<_>>() {
            self.close_window(window);
        }
        let mut front = None;
        for request in asked {
            let window = request.key;
            let known = self.desktop.as_ref().and_then(|desktop| desktop.opened(window));
            let comes = match known.map(|opened| &opened.request) {
                Some(known) if known.same(&request) => continue,
                Some(known) => {
                    let let_go = known.is_held() && !request.is_held();
                    let comes = let_go || known.calls() != request.calls();
                    self.follow(request);
                    comes
                }
                None => {
                    // One in the hand leaves the keyboard where it is.
                    let comes = !request.is_held();
                    self.open_window(request);
                    comes
                }
            };
            if comes {
                windows.raised(window);
                front = Some(window);
            }
        }
        front
    }

    fn open_window(&mut self, request: WindowRequest) {
        let mut ui = self.app().for_window(&request);
        // Nothing animates until the session's clock moves, in this window as in the app's.
        if self.clock > 0.0 {
            ui.set_time(self.clock);
        }
        let (window, rect) = (request.key, request.rect());
        let Some(desktop) = &mut self.desktop else { return };
        desktop.open.push(Opened { request, rect });
        if desktop.here == window {
            // It closed with the session in it, and is back.
            self.ui = ui;
        } else {
            desktop.others.push(Pane::new(window, ui));
        }
        self.put(window);
    }

    /// Shows what changed in what the view asks for.
    fn follow(&mut self, request: WindowRequest) {
        let window = request.key;
        if let Some(ui) = self.ui_in_mut(window) {
            ui.show_window(&request);
        }
        let mut open = self.desktop.iter_mut().flat_map(|desktop| &mut desktop.open);
        if let Some(opened) = open.find(|opened| opened.request.key == window) {
            opened.rect = request.rect();
            opened.request = request;
        }
        self.put(window);
    }

    /// Tells a window, and the views, where it is now.
    fn put(&mut self, window: WindowKey) {
        let scale = self.app().scale();
        let Some(desktop) = &self.desktop else { return };
        let Some(rect) = desktop.opened(window).map(|opened| opened.place(&desktop.windows)) else { return };
        desktop.windows.set_place(window, rect.origin, rect.size, 1.0);
        if let Some(ui) = self.ui_in_mut(window) {
            ui.set_viewport(rect.size, scale);
        }
    }

    /// Closes a window. Its keyboard goes back to the app's.
    fn close_window(&mut self, window: WindowKey) {
        let Some(desktop) = &mut self.desktop else { return };
        desktop.windows.forget(window);
        desktop.open.retain(|opened| opened.request.key != window);
        desktop.others.retain(|pane| pane.key != window);
        desktop.over = desktop.over.filter(|over| *over != window);
        desktop.captured = desktop.captured.filter(|captured| *captured != window);
        let had_keyboard = desktop.focused == window;
        if desktop.here == window {
            self.ui = closed();
        }
        if had_keyboard {
            self.activate(WindowKey::MAIN);
        }
    }
}

/// A session in one of its windows, where [`E2e::window`] took it: it does there everything an
/// [`E2e`] does. Once this value is dropped, the session is back in the window it was in.
#[derive(Debug)]
pub struct InWindow<'a> {
    e2e: &'a mut E2e,
    back: WindowKey,
}

impl InWindow<'_> {
    /// Closes the window as the system does when a person asks for it, and takes the session back.
    /// It stays open when a view in it holds it with `BuildCx::on_close_request`, or when the view
    /// that asks for it goes on asking.
    pub fn close(self) {
        let e2e = &mut *self.e2e;
        let opened = e2e.desktop.as_ref().and_then(|desktop| desktop.opened(desktop.here));
        if let Some(opened) = opened
            && e2e.ui.may_close()
        {
            opened.request.close();
        }
        e2e.frame();
    }

    /// Moves and resizes the window as the system does: `rect` is on the desktop, and no smaller
    /// than the view lets it be. A window that fills a screen, or that the pointer is carrying,
    /// stays where it is.
    pub fn place(&mut self, rect: Rect) {
        let e2e = &mut *self.e2e;
        let Some(desktop) = &mut e2e.desktop else { return };
        let (here, windows) = (desktop.here, desktop.windows.clone());
        let Some(opened) = desktop.open.iter_mut().find(|opened| opened.request.key == here) else { return };
        if opened.request.is_held() || opened.filled(&windows).is_some() {
            return;
        }
        let least = opened.request.min_size().unwrap_or(Size::ZERO);
        let size = Size::new(rect.width().max(least.width), rect.height().max(least.height));
        let rect = Rect::from_origin_size(rect.origin, size);
        opened.rect = rect;
        let request = opened.request.clone();
        e2e.put(here);
        request.moved(rect);
        e2e.frame();
    }
}

impl Deref for InWindow<'_> {
    type Target = E2e;

    fn deref(&self) -> &E2e {
        self.e2e
    }
}

impl DerefMut for InWindow<'_> {
    fn deref_mut(&mut self) -> &mut E2e {
        self.e2e
    }
}

impl Drop for InWindow<'_> {
    fn drop(&mut self) {
        self.e2e.enter(self.back);
    }
}

impl Locator<'_> {
    /// Drags the node to a point of the desktop, with the primary button held: out of its window
    /// and to another screen, as a tab that becomes a window. [`E2e::with_desktop`] says where the
    /// screens are.
    pub fn drag_to_desktop(self, at: Point) -> E2eResult {
        let (_, from) = self.e2e.target(&self.query)?;
        let e2e = self.e2e;
        let start = e2e.on_desktop(from);
        e2e.move_to(from);
        e2e.send(&Event::PointerDown { position: from, button: PointerButton::Primary });
        // A few points away, so the component sees a drag and not a click.
        e2e.desktop_to(Point::new(start.x + DRAG_START, start.y + DRAG_START));
        for point in way(start, at) {
            e2e.desktop_to(point);
        }
        e2e.desktop_up(at);
        Ok(())
    }
}
