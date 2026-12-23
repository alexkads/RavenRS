//! Panels of a `DockArea` in windows of the system: they leave the window of the app in the middle
//! of a drag, cross the screens, take other panels, come back, and open again where they were.
//! The desktop is the one `ravenrs-e2e` plays, with a `Ui` for each window as on a real one.
#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test helpers fail loudly")]

use super::lists_support;

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs_core::{Key, Modifiers, Point, Primitive, Rect, Role, Size};
use ravenrs_e2e::{E2e, InWindow, WindowInfo};
use ravenrs_layout::{Axis, LayoutStyle};
use ravenrs_reactive::State;
use ravenrs_style::Theme;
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

/// The app on the two screens, with the windows it opens.
fn desktop(view: DockArea) -> E2e {
    E2e::new(view, Theme::raven_dark()).viewport(APP.size, 1.0).with_desktop([LEFT, RIGHT], APP.origin)
}

/// The middle of something in the window of the app, on the desktop.
fn in_app(e2e: &mut E2e, name: &str) -> Point {
    let at = center(&named(e2e.ui_mut(), name));
    Point::new(at.x + APP.x(), at.y + APP.y())
}

/// Where to take a tab of the window of the app, on the desktop.
fn tab(e2e: &mut E2e, name: &str) -> Point {
    let tabs = of_role(e2e.ui_mut(), Role::Tab);
    let tab = tabs.iter().find(|tab| tab.name.as_deref() == Some(name)).expect("a tab").bounds;
    // By its start: the button that scrolls the strip may be over the rest.
    Point::new(tab.x() + 12.0 + APP.x(), tab.y() + tab.height() / 2.0 + APP.y())
}

/// The middle of something in the window `title`, on the desktop.
fn in_window(e2e: &mut E2e, title: &str, name: &str) -> Point {
    let at = center(&named(e2e.window(title).unwrap().ui_mut(), name));
    let origin = opened(e2e, title).rect.origin;
    Point::new(at.x + origin.x, at.y + origin.y)
}

fn click(e2e: &mut E2e, at: Point) {
    e2e.desktop_down(at);
    e2e.desktop_up(at);
}

fn opened(e2e: &E2e, title: &str) -> WindowInfo {
    let windows = e2e.windows();
    let found = windows.iter().find(|window| window.title == title).cloned();
    found.unwrap_or_else(|| panic!("no window {title} in {windows:?}"))
}

fn titles(e2e: &E2e) -> Vec<String> {
    e2e.windows().into_iter().map(|window| window.title).collect()
}

/// The only window besides that of the app, whatever its title is by now.
fn other(e2e: &mut E2e) -> InWindow<'_> {
    let titles = titles(e2e);
    assert_eq!(titles.len(), 1, "{titles:?}");
    e2e.window(&titles[0]).unwrap()
}

/// Where the keyboard is: the window, and the name of what has the focus there.
fn keyboard(e2e: &mut E2e) -> (WindowKey, Option<String>) {
    match e2e.windows().into_iter().find(|window| window.focused) {
        Some(window) => (window.key, focused_name(e2e.window(&window.title).unwrap().ui_mut())),
        None => (WindowKey::MAIN, focused_name(e2e.ui_mut())),
    }
}

/// The windows that show something called this.
fn showing(e2e: &mut E2e, name: &str) -> Vec<WindowKey> {
    let mut all = Vec::new();
    if has(e2e.ui_mut(), name) {
        all.push(WindowKey::MAIN);
    }
    for window in e2e.windows() {
        if has(e2e.window(&window.title).unwrap().ui_mut(), name) {
            all.push(window.key);
        }
    }
    all
}

/// The window in front of the others, and how many times one came to the front until now: opened,
/// clicked or called by the area.
fn front(e2e: &mut E2e) -> (WindowKey, u64) {
    let windows = e2e.ui_mut().windows();
    let all = e2e.windows().into_iter().map(|window| window.key).chain([WindowKey::MAIN]);
    let fronts = all.filter_map(|window| Some((window, windows.place_of(window)?.front)));
    fronts.max_by_key(|(_, times)| *times).expect("the window of the app is open")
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
fn layers_out(e2e: &mut E2e) -> Rect {
    let from = tab(e2e, "Layers");
    e2e.desktop_down(from);
    e2e.desktop_to(Point::new(1800.0, 300.0));
    e2e.desktop_up(Point::new(1800.0, 300.0));
    opened(e2e, "Layers").rect
}

/// The name of the list of Ctrl+Tab.
const LIST: &str = "Switch panel";

/// An area where the Grid and then the Photo were used, and the Layers went out to a window, the
/// one given, which has the keyboard.
fn used(view: DockArea) -> (E2e, WindowKey) {
    let mut e2e = desktop(view);
    for name in ["Grid", "Photo"] {
        let at = tab(&mut e2e, name);
        click(&mut e2e, at);
    }
    layers_out(&mut e2e);
    e2e.frame_at(10.0);
    let window = opened(&e2e, "Layers").key;
    assert_eq!(keyboard(&mut e2e), (window, Some("Move Layers".to_owned())));
    (e2e, window)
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
    let mut e2e = desktop(area(&layout));
    let from = tab(&mut e2e, "Layers");
    e2e.desktop_down(from);
    e2e.desktop_to(Point::new(1000.0, 300.0));
    assert_eq!(titles(&e2e), ["Layers"], "what is in the hand has a window of its own");
    let hand = opened(&e2e, "Layers");
    assert!(hand.held && hand.rect.contains(Point::new(1000.0, 300.0)), "{hand:?}");
    assert!(!layout.get().is_floating("layers"), "nothing changes before it is let go");
    e2e.desktop_to(Point::new(1800.0, 320.0));
    assert!(opened(&e2e, "Layers").rect.contains(Point::new(1800.0, 320.0)));
    e2e.desktop_up(Point::new(1800.0, 320.0));
    let screen = layout.get().screen_rect("layers").expect("it stayed out");
    assert!(RIGHT.contains(screen.origin) && screen.contains(Point::new(1800.0, 320.0)), "{screen:?}");
    let window = opened(&e2e, "Layers");
    assert_eq!(window.key, hand.key, "the window that carried it is the one it stays in");
    assert!(!window.held);
    assert_eq!(contents(e2e.window("Layers").unwrap().ui_mut()), ["layers"]);
    assert!(!contents(e2e.ui_mut()).contains(&"layers".to_owned()), "and it left the app");
}

#[test]
fn a_window_comes_back_over_the_app_and_docks() {
    let layout = State::new(start());
    let mut e2e = desktop(area(&layout));
    layers_out(&mut e2e);
    let header = in_window(&mut e2e, "Layers", "Move Layers");
    e2e.desktop_down(header);
    let photo = in_app(&mut e2e, "content photo");
    e2e.desktop_to(Point::new(photo.x, photo.y + 130.0));
    assert!(guide(e2e.ui_mut()).len() >= 5, "the app shows where it can land");
    e2e.desktop_to(photo);
    e2e.desktop_up(photo);
    assert!(!layout.get().is_floating("layers"));
    assert!(e2e.windows().is_empty(), "no window is left");
    assert!(contents(e2e.ui_mut()).contains(&"layers".to_owned()));
    assert!(guide(e2e.ui_mut()).is_empty());
}

#[test]
fn let_go_over_the_app_and_no_target_it_is_a_window_of_the_area_again() {
    let layout = State::new(start());
    let mut e2e = desktop(area(&layout));
    layers_out(&mut e2e);
    let header = in_window(&mut e2e, "Layers", "Move Layers");
    let photo = in_app(&mut e2e, "content photo");
    let to = Point::new(photo.x - 60.0, photo.y + 130.0);
    e2e.desktop_down(header);
    e2e.desktop_to(to);
    e2e.desktop_up(to);
    assert!(layout.get().is_floating("layers"));
    assert_eq!(layout.get().screen_rect("layers"), None);
    assert!(e2e.windows().is_empty());
    assert!(of_role(e2e.ui_mut(), Role::Dialog).len() == 1);
}

#[test]
fn a_window_of_the_area_goes_out_whole() {
    let mut now = start();
    assert!(now.float("layers", Rect::new(300.0, 100.0, 240.0, 200.0)));
    let layout = State::new(now);
    let mut e2e = desktop(area(&layout));
    let from = in_app(&mut e2e, "Move Layers");
    e2e.desktop_down(from);
    e2e.desktop_to(Point::new(1700.0, 400.0));
    assert_eq!(titles(&e2e), ["Layers"]);
    assert_eq!(opened(&e2e, "Layers").rect.size, Size::new(240.0, 200.0));
    e2e.desktop_up(Point::new(1700.0, 400.0));
    let screen = layout.get().screen_rect("layers").unwrap();
    assert_eq!(screen.size, Size::new(240.0, 200.0));
    assert!(RIGHT.contains(screen.origin));
}

#[test]
fn another_panel_lands_in_a_window_of_the_system_beside_what_is_there() {
    let layout = State::new(start());
    let mut e2e = desktop(area(&layout));
    let window = layers_out(&mut e2e);
    let from = tab(&mut e2e, "Search");
    e2e.desktop_down(from);
    e2e.desktop_to(window.center());
    let buttons = guide(e2e.window("Layers").unwrap().ui_mut());
    assert_eq!(buttons.len(), 5, "its guide has the four sides and the middle: {buttons:?}");
    assert!(guide(e2e.ui_mut()).is_empty(), "and that of the app is gone");
    let right = buttons.iter().max_by(|a, b| a.x().total_cmp(&b.x())).unwrap();
    let to = Point::new(window.x() + right.x() + 16.0, window.y() + right.y() + 16.0);
    e2e.desktop_to(to);
    e2e.desktop_up(to);
    let now = layout.get();
    assert_eq!(now.floating_windows().len(), 1);
    let mut both = other(&mut e2e);
    assert_eq!(contents(both.ui_mut()), ["layers", "search"]);
    let boxes = ["content layers", "content search"].map(|name| named(both.ui_mut(), name).bounds);
    assert!(boxes[0].max_x() <= boxes[1].x(), "side by side: {boxes:?}");
    assert_eq!(now.screen_rect("search"), now.screen_rect("layers"));
}

#[test]
fn escape_undoes_a_trip_to_another_screen() {
    let layout = State::new(start());
    let mut e2e = desktop(area(&layout));
    let from = tab(&mut e2e, "Layers");
    e2e.desktop_down(from);
    e2e.desktop_to(Point::new(1800.0, 300.0));
    e2e.key_down(Key::Escape, Modifiers::default());
    assert_eq!(layout.get(), start());
    assert!(e2e.windows().is_empty());
    e2e.desktop_up(Point::new(1800.0, 300.0));
    assert_eq!(layout.get(), start());

    // A window goes back to where it was.
    let window = layers_out(&mut e2e);
    let header = in_window(&mut e2e, "Layers", "Move Layers");
    e2e.desktop_down(header);
    e2e.desktop_to(Point::new(1000.0, 800.0));
    assert_ne!(opened(&e2e, "Layers").rect, window);
    e2e.key_down(Key::Escape, Modifiers::default());
    assert_eq!(opened(&e2e, "Layers").rect, window);
    assert_eq!(layout.get().screen_rect("layers"), Some(window));
}

#[test]
fn the_menu_opens_a_panel_in_a_window_and_only_where_there_are_windows() {
    let layout = State::new(start());
    let mut e2e = desktop(area(&layout));
    let choose = |ui: &mut Ui| {
        tab_to(ui, "Options of Layers");
        press(ui, Key::Enter, Modifiers::default());
        let items = of_role(ui, Role::MenuItem);
        items
            .into_iter()
            .any(|item| item.name.as_deref() == Some(Labels::default().dock_open_window.as_str()))
    };
    assert!(choose(e2e.ui_mut()));
    while focused_name(e2e.ui_mut()) != Some(Labels::default().dock_open_window) {
        e2e.press(Key::ArrowDown);
    }
    e2e.press(Key::Enter);
    let window = opened(&e2e, "Layers").rect;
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
    let e2e = desktop(area(&layout));
    let window = opened(&e2e, "Layers").rect;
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
    let mut e2e = desktop(area(&layout));
    layers_out(&mut e2e);
    e2e.window("Layers").unwrap().close();
    assert!(e2e.windows().is_empty());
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
    let mut e2e = desktop(view);
    layers_out(&mut e2e);
    assert_eq!(*asked.borrow(), [DockChange::OpenWindow { panel: "layers".into() }], "asked once");
    e2e.window("Layers").unwrap().close();
    assert!(e2e.windows().is_empty());
    assert!(layout.get().contains("layers") && !layout.get().is_floating("layers"), "back where it was");
}

#[test]
fn the_system_moving_or_resizing_a_window_is_kept() {
    let layout = State::new(start());
    let mut e2e = desktop(area(&layout));
    layers_out(&mut e2e);
    let to = Rect::new(1500.0, 50.0, 400.0, 500.0);
    e2e.window("Layers").unwrap().place(to);
    assert_eq!(layout.get().screen_rect("layers"), Some(to));
    // By its own edge, with the window going under the pointer.
    let edge = Point::new(to.x() + 2.0, to.y() + 250.0);
    e2e.desktop_down(edge);
    e2e.desktop_to(Point::new(edge.x - 40.0, edge.y));
    e2e.desktop_to(Point::new(edge.x - 60.0, edge.y));
    e2e.desktop_up(Point::new(edge.x - 60.0, edge.y));
    assert_eq!(layout.get().screen_rect("layers"), Some(Rect::new(1440.0, 50.0, 460.0, 500.0)));
}

#[test]
fn ctrl_tab_in_a_window_lists_there_and_only_there_the_panels_of_every_window() {
    let layout = State::new(start());
    let (mut e2e, window) = used(area(&layout));
    e2e.key_down(Key::Tab, ctrl());
    assert!(showing(&mut e2e, LIST).is_empty(), "not at once");
    let wake = e2e.window("Layers").unwrap().ui_mut().next_wake();
    assert_eq!(wake, Some(10.15), "that window is the one to wake");
    e2e.frame_at(10.15);
    assert_eq!(showing(&mut e2e, LIST), [window]);
    let mut layers = e2e.window("Layers").unwrap();
    let all =
        ["Layers, floating", "Photo, center", "Grid, center", "Folders, left dock", "Search, left dock"];
    assert_eq!(lines(layers.ui_mut()), all, "by how lately each was used, whatever window it is in");
    assert_eq!(chosen(layers.ui_mut()).as_deref(), Some("Photo, center"), "the one used before");
    drop(layers);
    // The app is built again, and there Ctrl is not held: it has no say.
    layout.set(layout.get());
    e2e.frame_at(10.15);
    assert_eq!(showing(&mut e2e, LIST), [window]);
}

#[test]
fn a_quick_ctrl_tab_goes_from_a_window_to_the_app_and_back_without_a_list() {
    let layout = State::new(start());
    let (mut e2e, window) = used(area(&layout));
    for (to, name) in [(WindowKey::MAIN, "Photo"), (window, "Move Layers")] {
        let (_, times) = front(&mut e2e);
        e2e.key_down(Key::Tab, ctrl());
        assert!(showing(&mut e2e, LIST).is_empty());
        e2e.hold(Modifiers::default());
        assert!(showing(&mut e2e, LIST).is_empty());
        assert_eq!(keyboard(&mut e2e), (to, Some(name.to_owned())), "the one used before");
        assert_eq!(front(&mut e2e), (to, times + 1), "called once");
    }
}

#[test]
fn a_panel_of_the_app_chosen_in_a_window_takes_the_keyboard_to_the_app() {
    let layout = State::new(start());
    let (mut e2e, window) = used(area(&layout));
    let (before, times) = front(&mut e2e);
    assert_eq!(before, window);
    e2e.key_down(Key::Tab, ctrl());
    e2e.key_down(Key::Tab, ctrl());
    assert_eq!(chosen(e2e.window("Layers").unwrap().ui_mut()).as_deref(), Some("Grid, center"));
    assert!(layout.get().is_active("photo"));
    assert_eq!(front(&mut e2e), (window, times), "nothing while Ctrl is held");
    e2e.hold(Modifiers::default());
    assert!(layout.get().is_active("grid"));
    assert_eq!(front(&mut e2e), (WindowKey::MAIN, times + 1));
    assert_eq!(keyboard(&mut e2e), (WindowKey::MAIN, Some("Grid".to_owned())));
    assert!(showing(&mut e2e, LIST).is_empty());
}

#[test]
fn a_panel_of_a_window_chosen_in_the_app_takes_the_keyboard_to_the_window() {
    let layout = State::new(start());
    let (mut e2e, window) = used(area(&layout));
    let photo = in_app(&mut e2e, "content photo");
    click(&mut e2e, photo);
    let (before, times) = front(&mut e2e);
    assert_eq!(before, WindowKey::MAIN);
    e2e.key_down(Key::Tab, ctrl());
    e2e.frame_at(10.2);
    assert_eq!(showing(&mut e2e, LIST), [WindowKey::MAIN], "where the keys were pressed");
    assert_eq!(chosen(e2e.ui_mut()).as_deref(), Some("Layers, floating"));
    e2e.hold(Modifiers::default());
    assert!(layout.get().is_active("layers"));
    assert_eq!(front(&mut e2e), (window, times + 1));
    assert_eq!(keyboard(&mut e2e), (window, Some("Move Layers".to_owned())));
    assert!(showing(&mut e2e, LIST).is_empty());
}

#[test]
fn a_panel_behind_another_tab_of_a_window_shows_when_it_is_chosen() {
    let mut now = start();
    assert!(now.float("layers", Rect::new(40.0, 40.0, 300.0, 240.0)));
    assert!(now.move_panel("search", DockDrop::Tab { beside: "layers".to_owned(), at: 1 }));
    assert!(now.activate("layers"));
    now.set_screen_rect("layers", Some(Rect::new(1500.0, 200.0, 300.0, 240.0)));
    let layout = State::new(now);
    let mut e2e = desktop(area(&layout));
    let window = e2e.windows()[0].key;
    assert_eq!(contents(other(&mut e2e).ui_mut()), ["layers"]);
    e2e.bring_to_front();
    let (_, times) = front(&mut e2e);
    // Backwards, from the last of those that float.
    e2e.key_down(Key::Tab, ctrl_shift());
    e2e.hold(Modifiers::default());
    assert!(layout.get().is_active("search"));
    assert_eq!(contents(other(&mut e2e).ui_mut()), ["search"]);
    assert_eq!(front(&mut e2e), (window, times + 1));
    assert_eq!(keyboard(&mut e2e), (window, Some("Search".to_owned())));
}

#[test]
fn a_click_on_a_line_of_the_list_of_a_window_chooses_it_too() {
    let layout = State::new(start());
    let (mut e2e, _) = used(area(&layout));
    e2e.key_down(Key::Tab, ctrl());
    e2e.frame_at(10.2);
    let line = in_window(&mut e2e, "Layers", "Grid, center");
    click(&mut e2e, line);
    assert!(layout.get().is_active("grid") && showing(&mut e2e, LIST).is_empty());
    assert_eq!(keyboard(&mut e2e), (WindowKey::MAIN, Some("Grid".to_owned())));
}

#[test]
fn escape_gives_up_the_list_of_a_window_and_nothing_changes() {
    let layout = State::new(start());
    let (mut e2e, window) = used(area(&layout));
    let (before, in_front) = (layout.get(), front(&mut e2e));
    e2e.key_down(Key::Tab, ctrl());
    e2e.frame_at(10.2);
    assert_eq!(showing(&mut e2e, LIST), [window]);
    e2e.key_down(Key::Escape, ctrl());
    assert!(showing(&mut e2e, LIST).is_empty());
    e2e.hold(Modifiers::default());
    // And before the list shows.
    e2e.key_down(Key::Tab, ctrl());
    e2e.key_down(Key::Escape, ctrl());
    e2e.hold(Modifiers::default());
    assert_eq!(layout.get(), before);
    assert!(layout.get().is_active("photo"));
    assert_eq!(front(&mut e2e), in_front);
    assert_eq!(keyboard(&mut e2e), (window, Some("Move Layers".to_owned())));
}

#[test]
fn ctrl_shift_tab_walks_the_list_of_a_window_backwards() {
    let layout = State::new(start());
    let (mut e2e, window) = used(area(&layout));
    e2e.key_down(Key::Tab, ctrl_shift());
    e2e.frame_at(10.2);
    assert_eq!(showing(&mut e2e, LIST), [window]);
    assert_eq!(chosen(e2e.window("Layers").unwrap().ui_mut()).as_deref(), Some("Search, left dock"));
    e2e.key_down(Key::Tab, ctrl_shift());
    assert_eq!(chosen(e2e.window("Layers").unwrap().ui_mut()).as_deref(), Some("Folders, left dock"));
    e2e.hold(Modifiers::default());
    assert_eq!(keyboard(&mut e2e), (WindowKey::MAIN, Some("Folders".to_owned())));
}

#[test]
fn panels_with_no_way_to_close_hidden_or_pinned_are_in_the_list_of_a_window() {
    let mut now = start();
    assert!(now.auto_hide("search") && now.auto_hide("folders") && now.pin("folders"));
    let layout = State::new(now);
    let (mut e2e, _) = used(area_with(&layout, |panel| panel.closable(false)));
    let (_, times) = front(&mut e2e);
    e2e.key_down(Key::Tab, ctrl_shift());
    e2e.frame_at(10.2);
    let all = [
        "Layers, floating",
        "Photo, center",
        "Grid, center",
        "Folders, left dock",
        "Search, hidden · left dock",
    ];
    assert_eq!(lines(e2e.window("Layers").unwrap().ui_mut()), all);
    e2e.hold(Modifiers::default());
    assert!(contents(e2e.ui_mut()).contains(&"search".to_owned()), "open over the rest, in the app");
    assert!(layout.get().is_auto_hidden("search"), "and still hidden");
    assert_eq!(front(&mut e2e), (WindowKey::MAIN, times + 1));
}

#[test]
fn a_window_that_closes_with_the_list_open_leaves_none_behind() {
    let layout = State::new(start());
    let (mut e2e, window) = used(area(&layout));
    e2e.key_down(Key::Tab, ctrl());
    e2e.frame_at(10.2);
    assert_eq!(showing(&mut e2e, LIST), [window]);
    e2e.window("Layers").unwrap().close();
    assert!(e2e.windows().is_empty() && showing(&mut e2e, LIST).is_empty());
    let (closed, in_front) = (layout.get(), front(&mut e2e));
    e2e.hold(Modifiers::default());
    assert_eq!(layout.get(), closed, "with the list went the choice");
    assert_eq!(front(&mut e2e), in_front);
    // The keys go on in the app.
    e2e.key_down(Key::Tab, ctrl());
    e2e.frame_at(10.4);
    assert_eq!(showing(&mut e2e, LIST), [WindowKey::MAIN]);
    let left = ["Photo, center", "Grid, center", "Folders, left dock", "Search, left dock"];
    assert_eq!(lines(e2e.ui_mut()), left);
    e2e.hold(Modifiers::default());
    assert!(layout.get().is_active("grid"));
}

#[test]
fn a_window_that_loses_the_keyboard_with_ctrl_held_keeps_no_list() {
    let layout = State::new(start());
    let (mut e2e, window) = used(area(&layout));
    e2e.key_down(Key::Tab, ctrl());
    e2e.key_down(Key::Tab, ctrl());
    assert_eq!(showing(&mut e2e, LIST), [window]);
    // As in the app, what the system tells is that Ctrl was let go.
    e2e.bring_to_front();
    assert!(showing(&mut e2e, LIST).is_empty(), "nor does it go on in the app");
    assert!(layout.get().is_active("grid"));
    assert_eq!(keyboard(&mut e2e), (WindowKey::MAIN, Some("Grid".to_owned())));
}

#[test]
fn ctrl_tab_starts_from_the_window_a_click_went_to() {
    let layout = State::new(start());
    let (mut e2e, _) = used(area(&layout));
    let grid = tab(&mut e2e, "Grid");
    click(&mut e2e, grid);
    // What a panel shows is the app's: the area does not hear of a click there.
    let body = in_window(&mut e2e, "Layers", "content layers");
    click(&mut e2e, body);
    e2e.key_down(Key::Tab, ctrl());
    e2e.hold(Modifiers::default());
    assert_eq!(keyboard(&mut e2e), (WindowKey::MAIN, Some("Grid".to_owned())), "not the Layers again");
}

#[test]
fn a_choice_the_app_refuses_calls_no_window_and_says_why_where_it_was_made() {
    let layout = State::new(start());
    let view = area(&layout).on_change(|_, _, change| match change {
        DockChange::Activate { .. } => Err("Not now".to_owned()),
        _ => Ok(()),
    });
    let mut e2e = desktop(view);
    layers_out(&mut e2e);
    let (window, times) = front(&mut e2e);
    assert_eq!(window, opened(&e2e, "Layers").key);
    e2e.key_down(Key::Tab, ctrl());
    e2e.key_down(Key::Tab, ctrl());
    assert_eq!(chosen(e2e.window("Layers").unwrap().ui_mut()).as_deref(), Some("Grid, center"));
    e2e.hold(Modifiers::default());
    assert!(layout.get().is_active("photo"));
    assert_eq!(showing(&mut e2e, "Not now"), [window]);
    assert_eq!(front(&mut e2e), (window, times));
    assert_eq!(keyboard(&mut e2e).0, window);
}

#[test]
fn the_way_back_chosen_in_a_window_takes_the_keyboard_to_the_app() {
    let layout = State::new(start());
    let (mut e2e, _) = used(area(&layout).default_layout(start));
    e2e.key_down(Key::Tab, ctrl());
    e2e.frame_at(10.2);
    // Shift+Tab from the second panel: the first one, and then the end of the list.
    e2e.key_down(Key::Tab, ctrl_shift());
    e2e.key_down(Key::Tab, ctrl_shift());
    let mut layers = e2e.window("Layers").unwrap();
    assert_eq!(chosen(layers.ui_mut()).as_deref(), Some("Restore layout"));
    // That window closes, and with it the keyboard would go to the app anyway. So the call is looked
    // at before the desktop takes it.
    hold(layers.ui_mut(), Modifiers::default());
    layers.ui_mut().update();
    let windows = layers.ui_mut().windows();
    assert_eq!(windows.take_called(), Some(WindowKey::MAIN));
    windows.call(WindowKey::MAIN);
    drop(layers);
    e2e.hold(Modifiers::default());
    assert_eq!(layout.get(), start());
    assert!(e2e.windows().is_empty());
    assert_eq!(front(&mut e2e).0, WindowKey::MAIN);
    assert_eq!(keyboard(&mut e2e), (WindowKey::MAIN, Some("Photo".to_owned())));
}

#[test]
fn in_a_small_window_the_list_has_the_lines_that_fit_and_the_chosen_one_is_always_there() {
    let layout = State::new(start());
    let view = area_with(&layout, |panel| {
        let document = matches!(panel.id.as_str(), "photo" | "grid");
        panel.kind(if document { DockPanelKind::Document } else { DockPanelKind::Tool })
    });
    let (mut e2e, _) = used(view);
    for (width, height, fit) in [(200.0, 120.0, 1), (200.0, 300.0, 5), (700.0, 500.0, 5)] {
        e2e.window("Layers").unwrap().place(Rect::new(1450.0, 50.0, width, height));
        e2e.key_down(Key::Tab, ctrl());
        for _ in 0..5 {
            e2e.key_down(Key::Tab, ctrl());
            let all = of_role(e2e.window("Layers").unwrap().ui_mut(), Role::ListBoxOption);
            assert_eq!(all.len(), fit, "in {width} by {height}");
            let line = all.iter().find(|line| line.selected == Some(true)).expect("the chosen one").bounds;
            assert!(
                line.x() >= 0.0 && line.y() >= 0.0 && line.max_x() <= width && line.max_y() <= height,
                "{line:?} in {width} by {height}"
            );
        }
        let apart = !showing(&mut e2e, "Documents").is_empty();
        assert_eq!(apart, width > 560.0, "documents and tools share a column in {width} by {height}");
        e2e.key_down(Key::Escape, ctrl());
        e2e.hold(Modifiers::default());
    }
}
