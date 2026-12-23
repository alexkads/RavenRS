//! Panels of a `DockArea` in windows of the system: they leave the window of the app in the middle
//! of a drag, cross the screens, take other panels, come back, and open again where they were.
//! The desktop here is a stand-in for the platform; each window has its own `Ui`, as there.
#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test helpers fail loudly")]

use super::lists_support;

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs_core::{Event, Key, Modifiers, Point, PointerButton, Primitive, Rect, Role, Size};
use ravenrs_layout::{Axis, LayoutStyle};
use ravenrs_reactive::State;
use ravenrs_widgets::*;

use lists_support::*;

/// Two screens, one beside the other, and the app on the first.
const LEFT: Rect = Rect::new(0.0, 0.0, 1400.0, 900.0);
const RIGHT: Rect = Rect::new(1400.0, 0.0, 1400.0, 900.0);
const APP: Rect = Rect::new(100.0, 100.0, 800.0, 600.0);

struct Content(String);

impl View for Content {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let style = LayoutStyle { grow: 1.0, ..LayoutStyle::stack(Axis::Vertical) };
        let node = cx.container(style, &[], Paint::None);
        cx.semantics(node, Semantics::new(Role::Label).name(format!("content {}", self.0)));
        node
    }
}

fn start() -> DockLayout {
    DockLayout::new()
        .center(DockNode::tabs(["photo", "grid"]))
        .left(DockNode::tabs(["folders", "search"]), 220.0)
        .right(DockNode::tabs(["layers"]), 200.0)
}

fn area(layout: &State<DockLayout>) -> DockArea {
    area_with(layout, |panel| panel)
}

/// The same area, with each panel as `change` leaves it.
fn area_with(layout: &State<DockLayout>, change: fn(DockPanel) -> DockPanel) -> DockArea {
    let panels = [
        ("photo", "Photo"),
        ("grid", "Grid"),
        ("folders", "Folders"),
        ("search", "Search"),
        ("layers", "Layers"),
    ];
    let panels = panels.map(|(id, title)| change(DockPanel::new(id, title)));
    DockArea::new(layout.binding(), panels.into(), |id| -> AnyView { Box::new(Content(id.to_owned())) })
        .height(600.0)
}

struct Child {
    request: WindowRequest,
    ui: Ui,
    /// Where it is; the app may have asked for another place since.
    rect: Rect,
}

/// What the platform does: a `Ui` for each window the app asks for, where each one is, and which
/// one has the keyboard.
struct Desktop {
    main: Ui,
    children: Vec<Child>,
    /// The window the button went down in gets the pointer until it goes up.
    captured: Option<Option<WindowKey>>,
    /// The window with the keyboard, the only one that hears the keys.
    focused: WindowKey,
    /// The keys held down, which a window hears as it gets the keyboard.
    held: Modifiers,
    /// The windows the app called to the front, in order.
    called: Vec<WindowKey>,
}

impl Desktop {
    fn new(view: DockArea) -> Self {
        let main = ui(view);
        main.windows().set_supported(true);
        main.windows().set_screens(vec![LEFT, RIGHT]);
        main.windows().set_place(WindowKey::MAIN, APP.origin, APP.size, 1.0);
        main.windows().raised(WindowKey::MAIN);
        let mut desktop = Self {
            main,
            children: Vec::new(),
            captured: None,
            focused: WindowKey::MAIN,
            held: Modifiers::default(),
            called: Vec::new(),
        };
        desktop.settle();
        desktop
    }

    fn settle(&mut self) {
        for _ in 0..4 {
            self.main.update();
            let requests = self.main.child_windows().to_vec();
            let windows = self.main.windows();
            self.children.retain(|child| {
                let stays = requests.iter().any(|request| request.key == child.request.key);
                if !stays {
                    windows.forget(child.request.key);
                }
                stays
            });
            // The keyboard of a window that closed goes back to the app.
            if self.ui_of(self.focused).is_none() {
                self.focus(WindowKey::MAIN);
            }
            let mut front = None;
            for request in requests {
                let known = self.children.iter().position(|child| child.request.key == request.key);
                let at = known.unwrap_or_else(|| {
                    let ui = self.main.for_window(&request);
                    windows.raised(request.key);
                    self.children.push(Child { request: request.clone(), ui, rect: Rect::ZERO });
                    self.children.len() - 1
                });
                let child = &mut self.children[at];
                let called = request.calls() != child.request.calls();
                let let_go = child.request.is_held() && !request.is_held();
                if called || let_go {
                    windows.raised(request.key);
                }
                if called {
                    self.called.push(request.key);
                }
                // One in the hand leaves the keyboard where it is.
                if called || let_go || (known.is_none() && !request.is_held()) {
                    front = Some(request.key);
                }
                child.rect = request.rect();
                child.ui.set_viewport(child.rect.size, 1.0);
                child.ui.show_window(&request);
                child.request = request;
                windows.set_place(child.request.key, child.rect.origin, child.rect.size, 1.0);
                child.ui.update();
            }
            if let Some(called) = windows.take_called() {
                self.called.push(called);
                front = Some(called);
            }
            if let Some(front) = front {
                self.focus(front);
            }
        }
    }

    fn ui_of(&mut self, window: WindowKey) -> Option<&mut Ui> {
        if window == WindowKey::MAIN {
            return Some(&mut self.main);
        }
        let child = self.children.iter_mut().find(|child| child.request.key == window)?;
        Some(&mut child.ui)
    }

    /// Gives a window the keyboard. The one that had it hears first that nothing is held any more,
    /// as the systems tell it.
    fn focus(&mut self, window: WindowKey) {
        if self.focused == window {
            return;
        }
        let (before, held) = (std::mem::replace(&mut self.focused, window), self.held);
        if let Some(ui) = self.ui_of(before) {
            hold(ui, Modifiers::default());
            ui.handle_event(&Event::FocusLost);
        }
        self.main.windows().raised(window);
        if let Some(ui) = self.ui_of(window) {
            hold(ui, held);
        }
    }

    /// Presses a key in the window with the keyboard. What is held with it stays held.
    fn key(&mut self, key: Key, held: Modifiers) {
        self.held = held;
        let event = Event::KeyDown { key, modifiers: held };
        self.ui_of(self.focused).expect("a window").handle_event(&event);
        self.settle();
    }

    /// Lets go of what is held.
    fn let_go(&mut self) {
        self.held = Modifiers::default();
        hold(self.ui_of(self.focused).expect("a window"), Modifiers::default());
        self.settle();
    }

    /// Sets the clock of every window.
    fn at(&mut self, seconds: f64) {
        self.main.set_time(seconds);
        for child in &mut self.children {
            child.ui.set_time(seconds);
        }
        self.settle();
    }

    /// Where the keyboard is: the window, and the name of what has the focus there.
    fn keyboard(&mut self) -> (WindowKey, Option<String>) {
        let window = self.focused;
        (window, self.ui_of(window).and_then(focused_name))
    }

    /// The windows that show something called this.
    fn showing(&mut self, name: &str) -> Vec<WindowKey> {
        let main = has(&mut self.main, name).then_some(WindowKey::MAIN);
        let children = self.children.iter_mut();
        let children = children.filter_map(|child| has(&mut child.ui, name).then_some(child.request.key));
        main.into_iter().chain(children).collect()
    }

    fn to(&mut self, window: Option<WindowKey>, event: impl Fn(Point) -> Event, at: Point) {
        let (ui, origin) = match window {
            None => (&mut self.main, APP.origin),
            Some(key) => {
                let child = self.children.iter_mut().find(|child| child.request.key == key).unwrap();
                (&mut child.ui, child.rect.origin)
            }
        };
        ui.handle_event(&event(Point::new(at.x - origin.x, at.y - origin.y)));
        self.settle();
    }

    /// Presses at a point of the desktop, in `window`, which gets the keyboard, and goes through
    /// the others.
    fn press(&mut self, window: Option<WindowKey>, at: Point) {
        self.focus(window.unwrap_or(WindowKey::MAIN));
        self.captured = Some(window);
        self.to(window, |position| Event::PointerMove { position }, at);
        self.to(window, |position| Event::PointerDown { position, button: PointerButton::Primary }, at);
    }

    fn go(&mut self, at: Point) {
        self.to(self.captured.unwrap(), |position| Event::PointerMove { position }, at);
    }

    fn release(&mut self, at: Point) {
        let window = self.captured.take().unwrap();
        self.to(window, |position| Event::PointerUp { position, button: PointerButton::Primary }, at);
    }

    fn click(&mut self, window: Option<WindowKey>, at: Point) {
        self.press(window, at);
        self.release(at);
    }

    /// A point of the main window, on the desktop.
    fn of_main(&mut self, name: &str) -> Point {
        let at = center(&named(&mut self.main, name));
        Point::new(at.x + APP.x(), at.y + APP.y())
    }

    fn tab_of_main(&mut self, name: &str) -> Point {
        let tabs = of_role(&mut self.main, Role::Tab);
        let tab = tabs.iter().find(|tab| tab.name.as_deref() == Some(name)).expect("a tab").bounds;
        // By its start: the button that scrolls the strip may be over the rest.
        Point::new(tab.x() + 12.0 + APP.x(), tab.y() + tab.height() / 2.0 + APP.y())
    }

    fn child(&mut self, title: &str) -> &mut Child {
        let titles: Vec<String> =
            self.children.iter().map(|child| child.request.title().to_owned()).collect();
        let found = self.children.iter_mut().find(|child| child.request.title() == title);
        found.unwrap_or_else(|| panic!("no window {title} in {titles:?}"))
    }

    fn of_child(&mut self, title: &str, name: &str) -> (Option<WindowKey>, Point) {
        let child = self.child(title);
        let at = center(&named(&mut child.ui, name));
        (Some(child.request.key), Point::new(at.x + child.rect.x(), at.y + child.rect.y()))
    }

    fn titles(&self) -> Vec<&str> {
        self.children.iter().map(|child| child.request.title()).collect()
    }
}

fn contents(ui: &mut Ui) -> Vec<String> {
    let names = ui.access_tree().nodes.into_iter().filter_map(|node| node.name);
    names.filter_map(|name| name.strip_prefix("content ").map(str::to_owned)).collect()
}

/// The buttons of the guide.
fn guide(ui: &Ui) -> Vec<Rect> {
    let boxes = ui.scene().primitives().iter().filter_map(|p| match p {
        Primitive::Quad(q) if q.border.is_some() && q.rect.width() == q.rect.height() => Some(q.rect),
        _ => None,
    });
    boxes.filter(|rect| matches!(rect.width(), 24.0 | 32.0)).collect()
}

/// Takes the Layers out to the second screen.
fn layers_out(desktop: &mut Desktop) -> Rect {
    let from = desktop.tab_of_main("Layers");
    desktop.press(None, from);
    desktop.go(Point::new(1800.0, 300.0));
    desktop.release(Point::new(1800.0, 300.0));
    desktop.child("Layers").rect
}

/// The name of the list of Ctrl+Tab.
const LIST: &str = "Switch panel";

/// An area where the Grid and then the Photo were used, and the Layers went out to a window, the
/// one given, which has the keyboard.
fn used(view: DockArea) -> (Desktop, WindowKey) {
    let mut desktop = Desktop::new(view);
    for name in ["Grid", "Photo"] {
        let tab = desktop.tab_of_main(name);
        desktop.click(None, tab);
    }
    layers_out(&mut desktop);
    desktop.at(10.0);
    let window = desktop.child("Layers").request.key;
    assert_eq!(desktop.keyboard(), (window, Some("Move Layers".to_owned())));
    (desktop, window)
}

fn ctrl_shift() -> Modifiers {
    Modifiers { shift: true, ..ctrl() }
}

/// The lines of the list of Ctrl+Tab, where it shows.
fn lines(ui: &mut Ui) -> Vec<String> {
    of_role(ui, Role::ListBoxOption).into_iter().filter_map(|line| line.name).collect()
}

/// The line of that list that opens when Ctrl is let go.
fn chosen(ui: &mut Ui) -> Option<String> {
    of_role(ui, Role::ListBoxOption).into_iter().find(|line| line.selected == Some(true))?.name
}

#[test]
fn a_tab_goes_out_of_the_app_to_another_screen_in_one_gesture() {
    let layout = State::new(start());
    let mut desktop = Desktop::new(area(&layout));
    let from = desktop.tab_of_main("Layers");
    desktop.press(None, from);
    desktop.go(Point::new(1000.0, 300.0));
    assert_eq!(desktop.titles(), ["Layers"], "what is in the hand has a window of its own");
    let hand = &desktop.children[0];
    assert!(hand.request.is_held() && hand.rect.contains(Point::new(1000.0, 300.0)), "{:?}", hand.rect);
    let carried = hand.request.key;
    assert!(!layout.get().is_floating("layers"), "nothing changes before it is let go");
    desktop.go(Point::new(1800.0, 320.0));
    assert!(desktop.children[0].rect.contains(Point::new(1800.0, 320.0)));
    desktop.release(Point::new(1800.0, 320.0));
    let screen = layout.get().screen_rect("layers").expect("it stayed out");
    assert!(RIGHT.contains(screen.origin) && screen.contains(Point::new(1800.0, 320.0)), "{screen:?}");
    let child = desktop.child("Layers");
    assert_eq!(child.request.key, carried, "the window that carried it is the one it stays in");
    assert!(!child.request.is_held());
    assert_eq!(contents(&mut child.ui), ["layers"]);
    assert!(!contents(&mut desktop.main).contains(&"layers".to_owned()), "and it left the app");
}

#[test]
fn a_window_comes_back_over_the_app_and_docks() {
    let layout = State::new(start());
    let mut desktop = Desktop::new(area(&layout));
    layers_out(&mut desktop);
    let (window, header) = desktop.of_child("Layers", "Move Layers");
    desktop.press(window, header);
    let photo = desktop.of_main("content photo");
    desktop.go(Point::new(photo.x, photo.y + 130.0));
    assert!(guide(&desktop.main).len() >= 5, "the app shows where it can land");
    desktop.go(photo);
    desktop.release(photo);
    assert!(!layout.get().is_floating("layers"));
    assert!(desktop.children.is_empty(), "no window is left");
    assert!(contents(&mut desktop.main).contains(&"layers".to_owned()));
    assert!(guide(&desktop.main).is_empty());
}

#[test]
fn let_go_over_the_app_and_no_target_it_is_a_window_of_the_area_again() {
    let layout = State::new(start());
    let mut desktop = Desktop::new(area(&layout));
    layers_out(&mut desktop);
    let (window, header) = desktop.of_child("Layers", "Move Layers");
    let photo = desktop.of_main("content photo");
    let to = Point::new(photo.x - 60.0, photo.y + 130.0);
    desktop.press(window, header);
    desktop.go(to);
    desktop.release(to);
    assert!(layout.get().is_floating("layers"));
    assert_eq!(layout.get().screen_rect("layers"), None);
    assert!(desktop.children.is_empty());
    assert!(of_role(&mut desktop.main, Role::Dialog).len() == 1);
}

#[test]
fn a_window_of_the_area_goes_out_whole() {
    let mut now = start();
    assert!(now.float("layers", Rect::new(300.0, 100.0, 240.0, 200.0)));
    let layout = State::new(now);
    let mut desktop = Desktop::new(area(&layout));
    let from = desktop.of_main("Move Layers");
    desktop.press(None, from);
    desktop.go(Point::new(1700.0, 400.0));
    assert_eq!(desktop.titles(), ["Layers"]);
    assert_eq!(desktop.children[0].rect.size, Size::new(240.0, 200.0));
    desktop.release(Point::new(1700.0, 400.0));
    let screen = layout.get().screen_rect("layers").unwrap();
    assert_eq!(screen.size, Size::new(240.0, 200.0));
    assert!(RIGHT.contains(screen.origin));
}

#[test]
fn another_panel_lands_in_a_window_of_the_system_beside_what_is_there() {
    let layout = State::new(start());
    let mut desktop = Desktop::new(area(&layout));
    let window = layers_out(&mut desktop);
    let from = desktop.tab_of_main("Search");
    desktop.press(None, from);
    let body = Point::new(window.x() + window.width() / 2.0, window.y() + window.height() / 2.0);
    desktop.go(body);
    let buttons = guide(&desktop.child("Layers").ui);
    assert_eq!(buttons.len(), 5, "its guide has the four sides and the middle: {buttons:?}");
    assert!(guide(&desktop.main).is_empty(), "and that of the app is gone");
    let right = buttons.iter().max_by(|a, b| a.x().total_cmp(&b.x())).unwrap();
    let to = Point::new(window.x() + right.x() + 16.0, window.y() + right.y() + 16.0);
    desktop.go(to);
    desktop.release(to);
    let now = layout.get();
    assert_eq!(now.floating_windows().len(), 1);
    assert_eq!(desktop.children.len(), 1);
    assert_eq!(contents(&mut desktop.children[0].ui), ["layers", "search"]);
    let boxes =
        ["content layers", "content search"].map(|name| named(&mut desktop.children[0].ui, name).bounds);
    assert!(boxes[0].max_x() <= boxes[1].x(), "side by side: {boxes:?}");
    assert_eq!(now.screen_rect("search"), now.screen_rect("layers"));
}

#[test]
fn escape_undoes_a_trip_to_another_screen() {
    let layout = State::new(start());
    let mut desktop = Desktop::new(area(&layout));
    let from = desktop.tab_of_main("Layers");
    desktop.press(None, from);
    desktop.go(Point::new(1800.0, 300.0));
    press(&mut desktop.main, Key::Escape, Modifiers::default());
    desktop.settle();
    assert_eq!(layout.get(), start());
    assert!(desktop.children.is_empty());
    desktop.release(Point::new(1800.0, 300.0));
    assert_eq!(layout.get(), start());

    // A window goes back to where it was.
    let window = layers_out(&mut desktop);
    let (key, header) = desktop.of_child("Layers", "Move Layers");
    desktop.press(key, header);
    desktop.go(Point::new(1000.0, 800.0));
    assert_ne!(desktop.child("Layers").rect, window);
    press(&mut desktop.child("Layers").ui, Key::Escape, Modifiers::default());
    desktop.settle();
    assert_eq!(desktop.child("Layers").rect, window);
    assert_eq!(layout.get().screen_rect("layers"), Some(window));
}

#[test]
fn the_menu_opens_a_panel_in_a_window_and_only_where_there_are_windows() {
    let layout = State::new(start());
    let mut desktop = Desktop::new(area(&layout));
    let choose = |ui: &mut Ui| {
        tab_to(ui, "Options of Layers");
        press(ui, Key::Enter, Modifiers::default());
        let items = of_role(ui, Role::MenuItem);
        items
            .into_iter()
            .any(|item| item.name.as_deref() == Some(Labels::default().dock_open_window.as_str()))
    };
    assert!(choose(&mut desktop.main));
    while focused_name(&mut desktop.main) != Some(Labels::default().dock_open_window) {
        press(&mut desktop.main, Key::ArrowDown, Modifiers::default());
    }
    press(&mut desktop.main, Key::Enter, Modifiers::default());
    desktop.settle();
    let window = desktop.child("Layers").rect;
    assert_eq!(layout.get().screen_rect("layers"), Some(window));
    assert!(
        LEFT.contains(window.origin) && window.max_y() <= LEFT.max_y(),
        "whole on the screen: {window:?}"
    );

    let mut alone = ui(area(&State::new(start())));
    assert!(!choose(&mut alone), "nothing to offer with one window");
}

#[test]
fn a_window_saved_on_a_screen_that_is_gone_opens_on_one_that_is_there() {
    let mut now = start();
    assert!(now.float("layers", Rect::new(40.0, 40.0, 300.0, 240.0)));
    now.set_screen_rect("layers", Some(Rect::new(5000.0, 2000.0, 300.0, 240.0)));
    let saved = now.to_text();
    let layout = State::new(DockLayout::parse(&saved).unwrap());
    let mut desktop = Desktop::new(area(&layout));
    let window = desktop.child("Layers").rect;
    assert_eq!(window.size, Size::new(300.0, 240.0));
    assert!(RIGHT.contains(window.origin) && window.max_x() <= RIGHT.max_x(), "{window:?}");
    assert_eq!(layout.get().screen_rect("layers"), Some(window), "and it is kept");
}

#[test]
fn with_one_window_only_the_same_arrangement_shows_over_the_area() {
    let mut now = start();
    assert!(now.float("layers", Rect::new(40.0, 40.0, 300.0, 240.0)));
    now.set_screen_rect("layers", Some(Rect::new(1500.0, 200.0, 300.0, 240.0)));
    let layout = State::new(now.clone());
    let mut ui = ui(area(&layout));
    assert_eq!(named(&mut ui, "Layers, floating").bounds, Rect::new(40.0, 40.0, 300.0, 240.0));
    assert_eq!(layout.get(), now, "and keeps its place for when it opens elsewhere");
}

#[test]
fn closing_the_window_closes_its_panels_unless_one_cannot() {
    let layout = State::new(start());
    let mut desktop = Desktop::new(area(&layout));
    layers_out(&mut desktop);
    desktop.child("Layers").request.close();
    desktop.settle();
    assert!(desktop.children.is_empty());
    assert!(!layout.get().contains("layers"));

    let layout = State::new(start());
    let asked = Rc::new(RefCell::new(Vec::new()));
    let panels = ["photo", "grid", "folders", "search", "layers"];
    let panels =
        panels.map(|id| DockPanel::new(id, if id == "layers" { "Layers" } else { id }).closable(false));
    let log = asked.clone();
    let view =
        DockArea::new(layout.binding(), panels.into(), |id| -> AnyView { Box::new(Content(id.to_owned())) })
            .height(600.0)
            .on_change(move |_, _, change| {
                log.borrow_mut().push(change.clone());
                Ok(())
            });
    let mut desktop = Desktop::new(view);
    layers_out(&mut desktop);
    assert_eq!(*asked.borrow(), [DockChange::OpenWindow { panel: "layers".into() }], "asked once");
    desktop.child("Layers").request.close();
    desktop.settle();
    assert!(desktop.children.is_empty());
    assert!(layout.get().contains("layers") && !layout.get().is_floating("layers"), "back where it was");
}

#[test]
fn the_system_moving_or_resizing_a_window_is_kept() {
    let layout = State::new(start());
    let mut desktop = Desktop::new(area(&layout));
    layers_out(&mut desktop);
    let to = Rect::new(1500.0, 50.0, 400.0, 500.0);
    desktop.child("Layers").request.moved(to);
    desktop.settle();
    assert_eq!(layout.get().screen_rect("layers"), Some(to));
    // By its own edge, with the window going under the pointer.
    let edge = Point::new(to.x() + 2.0, to.y() + 250.0);
    let key = Some(desktop.child("Layers").request.key);
    desktop.press(key, edge);
    desktop.go(Point::new(edge.x - 40.0, edge.y));
    desktop.go(Point::new(edge.x - 60.0, edge.y));
    desktop.release(Point::new(edge.x - 60.0, edge.y));
    assert_eq!(layout.get().screen_rect("layers"), Some(Rect::new(1440.0, 50.0, 460.0, 500.0)));
}

#[test]
fn ctrl_tab_in_a_window_lists_there_and_only_there_the_panels_of_every_window() {
    let layout = State::new(start());
    let (mut desktop, window) = used(area(&layout));
    desktop.key(Key::Tab, ctrl());
    assert!(desktop.showing(LIST).is_empty(), "not at once");
    assert_eq!(desktop.child("Layers").ui.next_wake(), Some(10.15), "that window is the one to wake");
    desktop.at(10.15);
    assert_eq!(desktop.showing(LIST), [window]);
    let ui = &mut desktop.child("Layers").ui;
    let all =
        ["Layers, floating", "Photo, center", "Grid, center", "Folders, left dock", "Search, left dock"];
    assert_eq!(lines(ui), all, "by how lately each was used, whatever window it is in");
    assert_eq!(chosen(ui).as_deref(), Some("Photo, center"), "the one used before");
    // The app is built again, and there Ctrl is not held: it has no say.
    layout.set(layout.get());
    desktop.settle();
    assert_eq!(desktop.showing(LIST), [window]);
}

#[test]
fn a_quick_ctrl_tab_goes_from_a_window_to_the_app_and_back_without_a_list() {
    let layout = State::new(start());
    let (mut desktop, window) = used(area(&layout));
    for (to, name) in [(WindowKey::MAIN, "Photo"), (window, "Move Layers")] {
        desktop.key(Key::Tab, ctrl());
        assert!(desktop.showing(LIST).is_empty());
        desktop.let_go();
        assert!(desktop.showing(LIST).is_empty());
        assert_eq!(desktop.keyboard(), (to, Some(name.to_owned())), "the one used before");
    }
    assert_eq!(desktop.called, [WindowKey::MAIN, window]);
}

#[test]
fn a_panel_of_the_app_chosen_in_a_window_takes_the_keyboard_to_the_app() {
    let layout = State::new(start());
    let (mut desktop, _) = used(area(&layout));
    desktop.key(Key::Tab, ctrl());
    desktop.key(Key::Tab, ctrl());
    assert_eq!(chosen(&mut desktop.child("Layers").ui).as_deref(), Some("Grid, center"));
    assert!(layout.get().is_active("photo") && desktop.called.is_empty(), "nothing while Ctrl is held");
    desktop.let_go();
    assert!(layout.get().is_active("grid"));
    assert_eq!(desktop.called, [WindowKey::MAIN]);
    assert_eq!(desktop.keyboard(), (WindowKey::MAIN, Some("Grid".to_owned())));
    assert!(desktop.showing(LIST).is_empty());
}

#[test]
fn a_panel_of_a_window_chosen_in_the_app_takes_the_keyboard_to_the_window() {
    let layout = State::new(start());
    let (mut desktop, window) = used(area(&layout));
    let photo = desktop.of_main("content photo");
    desktop.click(None, photo);
    desktop.key(Key::Tab, ctrl());
    desktop.at(10.2);
    assert_eq!(desktop.showing(LIST), [WindowKey::MAIN], "where the keys were pressed");
    assert_eq!(chosen(&mut desktop.main).as_deref(), Some("Layers, floating"));
    desktop.let_go();
    assert!(layout.get().is_active("layers"));
    assert_eq!(desktop.called, [window]);
    assert_eq!(desktop.keyboard(), (window, Some("Move Layers".to_owned())));
    assert!(desktop.showing(LIST).is_empty());
}

#[test]
fn a_panel_behind_another_tab_of_a_window_shows_when_it_is_chosen() {
    let mut now = start();
    assert!(now.float("layers", Rect::new(40.0, 40.0, 300.0, 240.0)));
    assert!(now.move_panel("search", DockDrop::Tab { beside: "layers".to_owned(), at: 1 }));
    assert!(now.activate("layers"));
    now.set_screen_rect("layers", Some(Rect::new(1500.0, 200.0, 300.0, 240.0)));
    let layout = State::new(now);
    let mut desktop = Desktop::new(area(&layout));
    let window = desktop.children[0].request.key;
    assert_eq!(contents(&mut desktop.children[0].ui), ["layers"]);
    desktop.focus(WindowKey::MAIN);
    // Backwards, from the last of those that float.
    desktop.key(Key::Tab, ctrl_shift());
    desktop.let_go();
    assert!(layout.get().is_active("search"));
    assert_eq!(contents(&mut desktop.children[0].ui), ["search"]);
    assert_eq!(desktop.called, [window]);
    assert_eq!(desktop.keyboard(), (window, Some("Search".to_owned())));
}

#[test]
fn a_click_on_a_line_of_the_list_of_a_window_chooses_it_too() {
    let layout = State::new(start());
    let (mut desktop, _) = used(area(&layout));
    desktop.key(Key::Tab, ctrl());
    desktop.at(10.2);
    let (window, line) = desktop.of_child("Layers", "Grid, center");
    desktop.click(window, line);
    assert!(layout.get().is_active("grid") && desktop.showing(LIST).is_empty());
    assert_eq!(desktop.keyboard(), (WindowKey::MAIN, Some("Grid".to_owned())));
}

#[test]
fn escape_gives_up_the_list_of_a_window_and_nothing_changes() {
    let layout = State::new(start());
    let (mut desktop, window) = used(area(&layout));
    let before = layout.get();
    desktop.key(Key::Tab, ctrl());
    desktop.at(10.2);
    assert_eq!(desktop.showing(LIST), [window]);
    desktop.key(Key::Escape, ctrl());
    assert!(desktop.showing(LIST).is_empty());
    desktop.let_go();
    // And before the list shows.
    desktop.key(Key::Tab, ctrl());
    desktop.key(Key::Escape, ctrl());
    desktop.let_go();
    assert_eq!(layout.get(), before);
    assert!(layout.get().is_active("photo") && desktop.called.is_empty());
    assert_eq!(desktop.keyboard(), (window, Some("Move Layers".to_owned())));
}

#[test]
fn ctrl_shift_tab_walks_the_list_of_a_window_backwards() {
    let layout = State::new(start());
    let (mut desktop, window) = used(area(&layout));
    desktop.key(Key::Tab, ctrl_shift());
    desktop.at(10.2);
    assert_eq!(desktop.showing(LIST), [window]);
    assert_eq!(chosen(&mut desktop.child("Layers").ui).as_deref(), Some("Search, left dock"));
    desktop.key(Key::Tab, ctrl_shift());
    assert_eq!(chosen(&mut desktop.child("Layers").ui).as_deref(), Some("Folders, left dock"));
    desktop.let_go();
    assert_eq!(desktop.keyboard(), (WindowKey::MAIN, Some("Folders".to_owned())));
}

#[test]
fn panels_with_no_way_to_close_hidden_or_pinned_are_in_the_list_of_a_window() {
    let mut now = start();
    assert!(now.auto_hide("search") && now.auto_hide("folders") && now.pin("folders"));
    let layout = State::new(now);
    let (mut desktop, _) = used(area_with(&layout, |panel| panel.closable(false)));
    desktop.key(Key::Tab, ctrl_shift());
    desktop.at(10.2);
    let all = [
        "Layers, floating",
        "Photo, center",
        "Grid, center",
        "Folders, left dock",
        "Search, hidden · left dock",
    ];
    assert_eq!(lines(&mut desktop.child("Layers").ui), all);
    desktop.let_go();
    assert!(contents(&mut desktop.main).contains(&"search".to_owned()), "open over the rest, in the app");
    assert!(layout.get().is_auto_hidden("search"), "and still hidden");
    assert_eq!(desktop.called, [WindowKey::MAIN]);
}

#[test]
fn a_window_that_closes_with_the_list_open_leaves_none_behind() {
    let layout = State::new(start());
    let (mut desktop, window) = used(area(&layout));
    desktop.key(Key::Tab, ctrl());
    desktop.at(10.2);
    assert_eq!(desktop.showing(LIST), [window]);
    desktop.child("Layers").request.close();
    desktop.settle();
    assert!(desktop.children.is_empty() && desktop.showing(LIST).is_empty());
    let closed = layout.get();
    desktop.let_go();
    assert_eq!(layout.get(), closed, "with the list went the choice");
    assert!(desktop.called.is_empty());
    // The keys go on in the app.
    desktop.key(Key::Tab, ctrl());
    desktop.at(10.4);
    assert_eq!(desktop.showing(LIST), [WindowKey::MAIN]);
    let left = ["Photo, center", "Grid, center", "Folders, left dock", "Search, left dock"];
    assert_eq!(lines(&mut desktop.main), left);
    desktop.let_go();
    assert!(layout.get().is_active("grid"));
}

#[test]
fn a_window_that_loses_the_keyboard_with_ctrl_held_keeps_no_list() {
    let layout = State::new(start());
    let (mut desktop, window) = used(area(&layout));
    desktop.key(Key::Tab, ctrl());
    desktop.key(Key::Tab, ctrl());
    assert_eq!(desktop.showing(LIST), [window]);
    // As in the app, what the system tells is that Ctrl was let go.
    desktop.focus(WindowKey::MAIN);
    desktop.settle();
    assert!(desktop.showing(LIST).is_empty(), "nor does it go on in the app");
    assert!(layout.get().is_active("grid"));
    assert_eq!(desktop.keyboard(), (WindowKey::MAIN, Some("Grid".to_owned())));
}

#[test]
fn ctrl_tab_starts_from_the_window_a_click_went_to() {
    let layout = State::new(start());
    let (mut desktop, _) = used(area(&layout));
    let grid = desktop.tab_of_main("Grid");
    desktop.click(None, grid);
    // What a panel shows is the app's: the area does not hear of a click there.
    let (window, body) = desktop.of_child("Layers", "content layers");
    desktop.click(window, body);
    desktop.key(Key::Tab, ctrl());
    desktop.let_go();
    assert_eq!(desktop.keyboard(), (WindowKey::MAIN, Some("Grid".to_owned())), "not the Layers again");
}

#[test]
fn a_choice_the_app_refuses_calls_no_window_and_says_why_where_it_was_made() {
    let layout = State::new(start());
    let view = area(&layout).on_change(|_, _, change| match change {
        DockChange::Activate { .. } => Err("Not now".to_owned()),
        _ => Ok(()),
    });
    let mut desktop = Desktop::new(view);
    layers_out(&mut desktop);
    let window = desktop.child("Layers").request.key;
    desktop.key(Key::Tab, ctrl());
    desktop.key(Key::Tab, ctrl());
    assert_eq!(chosen(&mut desktop.child("Layers").ui).as_deref(), Some("Grid, center"));
    desktop.let_go();
    assert!(layout.get().is_active("photo"));
    assert_eq!(desktop.showing("Not now"), [window]);
    assert!(desktop.called.is_empty());
    assert_eq!(desktop.focused, window);
}

#[test]
fn the_way_back_chosen_in_a_window_takes_the_keyboard_to_the_app() {
    let layout = State::new(start());
    let (mut desktop, _) = used(area(&layout).default_layout(start));
    desktop.key(Key::Tab, ctrl());
    desktop.at(10.2);
    // Shift+Tab from the second panel: the first one, and then the end of the list.
    desktop.key(Key::Tab, ctrl_shift());
    desktop.key(Key::Tab, ctrl_shift());
    assert_eq!(chosen(&mut desktop.child("Layers").ui).as_deref(), Some("Restore layout"));
    desktop.let_go();
    assert_eq!(layout.get(), start());
    assert!(desktop.children.is_empty());
    assert_eq!(desktop.called, [WindowKey::MAIN]);
    assert_eq!(desktop.keyboard(), (WindowKey::MAIN, Some("Photo".to_owned())));
}

#[test]
fn in_a_small_window_the_list_has_the_lines_that_fit_and_the_chosen_one_is_always_there() {
    let layout = State::new(start());
    let view = area_with(&layout, |panel| {
        let document = matches!(panel.id.as_str(), "photo" | "grid");
        panel.kind(if document { DockPanelKind::Document } else { DockPanelKind::Tool })
    });
    let (mut desktop, _) = used(view);
    for (width, height, fit) in [(200.0, 120.0, 1), (200.0, 300.0, 5), (700.0, 500.0, 5)] {
        desktop.child("Layers").request.moved(Rect::new(1450.0, 50.0, width, height));
        desktop.key(Key::Tab, ctrl());
        for _ in 0..5 {
            desktop.key(Key::Tab, ctrl());
            let all = of_role(&mut desktop.child("Layers").ui, Role::ListBoxOption);
            assert_eq!(all.len(), fit, "in {width} by {height}");
            let line = all.iter().find(|line| line.selected == Some(true)).expect("the chosen one").bounds;
            assert!(
                line.x() >= 0.0 && line.y() >= 0.0 && line.max_x() <= width && line.max_y() <= height,
                "{line:?} in {width} by {height}"
            );
        }
        let apart = !desktop.showing("Documents").is_empty();
        assert_eq!(apart, width > 560.0, "documents and tools share a column in {width} by {height}");
        desktop.key(Key::Escape, ctrl());
        desktop.let_go();
    }
}
