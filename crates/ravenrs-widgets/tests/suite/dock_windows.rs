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
    let panels = [
        ("photo", "Photo"),
        ("grid", "Grid"),
        ("folders", "Folders"),
        ("search", "Search"),
        ("layers", "Layers"),
    ];
    let panels = panels.map(|(id, title)| DockPanel::new(id, title));
    DockArea::new(layout.binding(), panels.into(), |id| -> AnyView { Box::new(Content(id.to_owned())) })
        .height(600.0)
}

struct Child {
    request: WindowRequest,
    ui: Ui,
    /// Where it is; the app may have asked for another place since.
    rect: Rect,
}

/// What the platform does: a `Ui` for each window the app asks for, and where each one is.
struct Desktop {
    main: Ui,
    children: Vec<Child>,
    /// The window the button went down in gets the pointer until it goes up.
    captured: Option<Option<WindowKey>>,
}

impl Desktop {
    fn new(view: DockArea) -> Self {
        let main = ui(view);
        main.windows().set_supported(true);
        main.windows().set_screens(vec![LEFT, RIGHT]);
        main.windows().set_place(WindowKey::MAIN, APP.origin, APP.size, 1.0);
        main.windows().raised(WindowKey::MAIN);
        let mut desktop = Self { main, children: Vec::new(), captured: None };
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
                if called || (child.request.is_held() && !request.is_held()) {
                    windows.raised(request.key);
                }
                child.rect = request.rect();
                child.ui.set_viewport(child.rect.size, 1.0);
                child.ui.show_window(&request);
                child.request = request;
                windows.set_place(child.request.key, child.rect.origin, child.rect.size, 1.0);
                child.ui.update();
            }
        }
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

    /// Presses at a point of the desktop, in `window`, and goes through the others.
    fn press(&mut self, window: Option<WindowKey>, at: Point) {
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
