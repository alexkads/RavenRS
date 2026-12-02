//! A second window of the same app: what it shares with the first, and what is its own.

#![allow(clippy::unwrap_used, reason = "test helpers fail loudly")]

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs_core::{Event, Point, PointerButton, Rect, Size};
use ravenrs_reactive::State;
use ravenrs_style::Theme;
use ravenrs_widgets::*;

#[derive(Clone)]
struct App {
    count: State<i32>,
    open: State<bool>,
    rects: Rc<RefCell<Vec<Rect>>>,
}

impl App {
    fn new() -> Self {
        Self { count: State::new(0), open: State::new(true), rects: Rc::default() }
    }
}

struct Counter(State<i32>);

impl View for Counter {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let count = self.0.clone();
        let words = cx.labels().close.clone();
        cx.child(&VStack::new((
            Button::new(format!("{words}: {}", count.get())).on_click(move || count.update(|n| *n += 1)),
        )))
    }
}

impl View for App {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        if cx.windows().supported() && self.open.get() {
            let (rects, open) = (self.rects.clone(), self.open.clone());
            let rect = Rect::new(900.0, 40.0, 300.0, 200.0);
            cx.window(
                ChildWindow::new(7, "Counter", rect, Counter(self.count.clone()))
                    .on_rect(move |rect| rects.borrow_mut().push(rect))
                    .on_close(move || open.set(false)),
            );
        }
        cx.child(&Text::new(format!("total {}", self.count.get())))
    }
}

fn labels(ui: &mut Ui) -> Vec<String> {
    ui.access_tree().nodes.into_iter().filter_map(|node| node.name).collect()
}

#[test]
fn a_child_window_shares_the_state_the_words_and_the_theme() {
    let app = App::new();
    let mut main = Ui::new(Localized::new(Labels::pt_br(), app.clone()), Theme::raven_dark());
    main.update();
    assert!(main.child_windows().is_empty(), "no platform, no window");
    main.windows().set_supported(true);
    main.update();
    let request = main.child_windows()[0].clone();
    assert_eq!((request.title(), request.rect()), ("Counter", Rect::new(900.0, 40.0, 300.0, 200.0)));

    let mut child = main.for_window(&request);
    child.update();
    let close = Labels::pt_br().close;
    assert!(labels(&mut child).contains(&format!("{close}: 0")), "{:?}", labels(&mut child));
    // Pressing the button there changes what both show.
    let at = Point::new(20.0, 12.0);
    child.handle_event(&Event::PointerMove { position: at });
    child.handle_event(&Event::PointerDown { position: at, button: PointerButton::Primary });
    child.handle_event(&Event::PointerUp { position: at, button: PointerButton::Primary });
    assert!(main.needs_redraw(), "the first window hears of it");
    main.update();
    child.update();
    assert!(labels(&mut main).contains(&"total 1".to_owned()));
    assert!(labels(&mut child).contains(&format!("{close}: 1")));

    main.set_theme(Theme::raven_light());
    child.update();
    assert_eq!(child.theme().palette, Theme::raven_light().palette);

    request.moved(Rect::new(1.0, 2.0, 3.0, 4.0));
    assert_eq!(*app.rects.borrow(), [Rect::new(1.0, 2.0, 3.0, 4.0)]);
    request.close();
    main.update();
    assert!(main.child_windows().is_empty());
}

#[test]
fn the_key_of_a_window_is_the_same_on_every_build() {
    let app = App::new();
    let mut main = Ui::new(app.clone(), Theme::raven_dark());
    main.windows().set_supported(true);
    main.update();
    let first = main.child_windows()[0].key;
    app.count.set(5);
    main.update();
    assert_eq!(main.child_windows()[0].key, first);
    assert_ne!(first, WindowKey::MAIN);
}

#[test]
fn the_desktop_tells_where_each_window_is_and_which_is_in_front() {
    let ui = Ui::new(Spacer::new(), Theme::raven_dark());
    let windows = ui.windows();
    assert_eq!(windows.place(), None);
    let size = Size::new(400.0, 300.0);
    windows.set_place(WindowKey::MAIN, Point::new(100.0, 50.0), size, 2.0);
    let place = windows.place().unwrap();
    let on_desktop = place.to_desktop(Point::new(10.0, 20.0));
    assert_eq!(on_desktop, Point::new(120.0, 90.0));
    assert_eq!(place.from_desktop(on_desktop), Point::new(10.0, 20.0));
    assert!(place.contains(Point::new(899.0, 649.0)) && !place.contains(Point::new(901.0, 100.0)));
    windows.raised(WindowKey::MAIN);
    let front = windows.place().unwrap().front;
    assert!(front > place.front);
    // Moving it does not bring it to the front.
    windows.set_place(WindowKey::MAIN, Point::ZERO, size, 2.0);
    assert_eq!(windows.place().unwrap().front, front);
    windows.forget(WindowKey::MAIN);
    assert_eq!(windows.place(), None);
}

#[test]
fn a_window_whose_screen_is_gone_comes_back_to_one_that_can_be_seen() {
    let windows = Ui::new(Spacer::new(), Theme::raven_dark()).windows();
    let away = Rect::new(5000.0, -300.0, 400.0, 300.0);
    assert_eq!(windows.visible(away, 1.0, 12.0), away, "no screens known, nothing to do");
    windows.set_screens(vec![Rect::new(0.0, 0.0, 1000.0, 800.0), Rect::new(1000.0, 0.0, 2000.0, 1600.0)]);
    let back = windows.visible(away, 1.0, 12.0);
    assert_eq!(back, Rect::new(2588.0, 12.0, 400.0, 300.0), "on the one nearest to where it was");
    // Half on the second screen, where most of it is, at two pixels for each of the interface's.
    let edge = windows.visible(Rect::new(2500.0, 100.0, 400.0, 300.0), 2.0, 12.0);
    assert_eq!(edge, Rect::new(3000.0 - 24.0 - 800.0, 100.0, 400.0, 300.0));
    // Larger than the screen: the top-left corner is the part that stays.
    let large = windows.visible(Rect::new(-50.0, -50.0, 1500.0, 900.0), 1.0, 0.0);
    assert_eq!((large.x(), large.y()), (0.0, 0.0));
}
