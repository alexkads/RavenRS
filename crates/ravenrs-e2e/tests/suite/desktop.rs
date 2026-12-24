//! More than one window: the session plays the desktop for an app that opens others.

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs_core::{Modifiers, Point, Primitive, Rect, Size};
use ravenrs_e2e::{E2e, ErrorCode, FrameObserver};
use ravenrs_reactive::State;
use ravenrs_style::Theme;
use ravenrs_widgets::{
    BuildCx, Button, ChildWindow, Drag, DragPhase, NodeId, Text, TextField, VStack, View, ViewExt,
};

const LEFT: Rect = Rect::new(0.0, 0.0, 1440.0, 900.0);
const RIGHT: Rect = Rect::new(1440.0, 0.0, 1920.0, 1080.0);
/// Where the app's window is, and where it opens another.
const APP: Rect = Rect::new(100.0, 50.0, 800.0, 600.0);
const BESIDE: Rect = Rect::new(1000.0, 100.0, 300.0, 200.0);
/// The smallest the window of [`Counter`] gets.
const LEAST: Size = Size::new(200.0, 120.0);

/// A view made by a function, for what only one test shows.
struct Built<F>(F);

impl<F: Fn(&mut BuildCx<'_>) -> NodeId> View for Built<F> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        (self.0)(cx)
    }
}

fn built(build: impl Fn(&mut BuildCx<'_>) -> NodeId + 'static) -> impl View + 'static {
    Built(build)
}

/// An app that counts in its own window and in another, "Counter", which it opens and closes.
#[derive(Clone, Default)]
struct App {
    count: State<u32>,
    /// Where the other window is, while it is open.
    counter: State<Option<Rect>>,
    /// Whether the other window refuses to close.
    stays: State<bool>,
}

impl App {
    fn counts(&self, words: &str) -> Button {
        let count = self.count.clone();
        Button::new(format!("{words}: {}", count.get())).on_click(move || count.update(|n| *n += 1))
    }
}

impl View for App {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        if let Some(rect) = self.counter.get() {
            let (moved, closed) = (self.counter.clone(), self.counter.clone());
            let window = ChildWindow::new(1, "Counter", rect, Counter(self.clone()))
                .min_size(LEAST)
                .on_rect(move |rect| moved.set(Some(rect)))
                .on_close(move || closed.set(None));
            cx.window(window);
        }
        let counter = self.counter.clone();
        cx.child(&VStack::new((
            self.counts("Total").test_id("total"),
            Button::new("Open").on_click(move || counter.set(Some(BESIDE))).test_id("open"),
        )))
    }
}

/// What the other window shows.
struct Counter(App);

impl View for Counter {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let (stays, counter) = (self.0.stays.clone(), self.0.counter.clone());
        cx.on_close_request(move || !stays.get());
        cx.child(&VStack::new((
            self.0.counts("Count").test_id("count"),
            Button::new("Done").on_click(move || counter.set(None)).test_id("done"),
        )))
    }
}

/// A session with two screens, and the app's window on the first.
fn session(view: impl View + 'static) -> E2e {
    E2e::new(view, Theme::raven_dark()).viewport(APP.size, 1.0).with_desktop([LEFT, RIGHT], APP.origin)
}

/// One with the window of [`Counter`] open.
fn counting() -> (E2e, App) {
    let app = App::default();
    app.counter.set(Some(BESIDE));
    (session(app.clone()), app)
}

fn titles(e2e: &E2e) -> Vec<String> {
    e2e.windows().into_iter().map(|window| window.title).collect()
}

#[test]
fn without_screens_the_session_has_one_window() {
    let app = App::default();
    let mut e2e = E2e::new(app.clone(), Theme::raven_dark());
    e2e.by_test_id("open").click().unwrap();
    assert!(app.counter.get().is_some(), "the view asks for it");
    assert!(e2e.windows().is_empty(), "and nothing opens it");
    let error = e2e.window("Counter").unwrap_err();
    assert_eq!(error.code(), ErrorCode::NotFound);
    assert!(error.message().contains("one window only"), "{error}");
    assert!(error.fix().is_some_and(|fix| fix.contains("with_desktop")), "{error}");
    // Its window is the whole desktop.
    let at = e2e.by_test_id("total").node().unwrap().bounds.center();
    e2e.desktop_down(at);
    e2e.desktop_up(at);
    assert_eq!(app.count.get(), 1);
}

#[test]
fn a_window_opens_and_closes_as_the_view_asks() {
    let mut e2e = session(App::default());
    assert!(e2e.windows().is_empty());
    let error = e2e.window("Counter").unwrap_err();
    assert_eq!(error.code(), ErrorCode::NotFound);
    assert!(error.message().contains("no window is open besides the app's"), "{error}");

    e2e.by_test_id("open").click().unwrap();
    let open = e2e.windows();
    assert_eq!(open.len(), 1);
    assert_eq!((open[0].title.as_str(), open[0].rect), ("Counter", BESIDE));
    assert!(open[0].focused && !open[0].held, "it opens with the keyboard: {open:?}");
    let error = e2e.window("Print").unwrap_err();
    assert!(error.message().contains("open: \"Counter\""), "{error}");

    e2e.window("Counter").unwrap().by_test_id("done").click().unwrap();
    assert!(e2e.windows().is_empty());
}

#[test]
fn a_step_in_a_window_shows_in_the_app_and_the_session_comes_back() {
    let (mut e2e, _) = counting();
    let mut counter = e2e.window("Counter").unwrap();
    counter.by_test_id("count").click().unwrap();
    counter.by_test_id("count").expect().to_have_name("Count: 1").unwrap();
    assert_eq!(counter.size(), BESIDE.size);
    drop(counter);
    assert_eq!(e2e.size(), APP.size);
    e2e.by_test_id("total").expect().to_have_name("Total: 1").unwrap();
    e2e.by_test_id("total").click().unwrap();
    e2e.window("Counter").unwrap().by_test_id("count").expect().to_have_name("Count: 2").unwrap();
}

#[test]
fn two_windows_with_the_same_title_are_ambiguous() {
    let mut e2e = session(built(|cx| {
        for key in [1, 2] {
            cx.window(ChildWindow::new(key, "Note", BESIDE, Text::new("Buy milk")));
        }
        cx.child(&Text::new("Notes"))
    }));
    let error = e2e.window("Note").unwrap_err();
    assert_eq!(error.code(), ErrorCode::Ambiguous);
    assert!(error.message().contains("2 windows"), "{error}");
}

#[test]
fn a_click_takes_the_keyboard_and_keys_go_where_it_is() {
    let (name, note) = (State::new(String::new()), State::new(String::new()));
    let (name_field, note_field) = (name.binding(), note.binding());
    let mut e2e = session(built(move |cx| {
        let field = TextField::new(note_field.clone()).test_id("note");
        cx.window(ChildWindow::new(1, "Notes", BESIDE, VStack::new((field,))));
        cx.child(&VStack::new((TextField::new(name_field.clone()).test_id("name"),)))
    }));
    assert!(e2e.windows()[0].focused, "since it opened");
    e2e.by_test_id("name").type_text("a").unwrap();
    assert!(!e2e.windows()[0].focused, "the click took it to the app's window");
    e2e.window("Notes").unwrap().by_test_id("note").type_text("b").unwrap();
    assert!(e2e.windows()[0].focused);

    // Back in the app's window, a key still goes to the one with the keyboard.
    e2e.type_text("c");
    assert_eq!((name.get().as_str(), note.get().as_str()), ("a", "bc"));
    let error = e2e.by_test_id("name").expect().to_be_focused().unwrap_err();
    assert!(error.message().contains("the keyboard is in the window \"Notes\""), "{error}");
    e2e.bring_to_front();
    e2e.by_test_id("name").expect().to_be_focused().unwrap();
    e2e.type_text("d");
    assert_eq!(name.get(), "ad");

    // One pressed in a window gives it the keyboard first.
    e2e.window("Notes").unwrap().type_text("e");
    assert_eq!((name.get().as_str(), note.get().as_str()), ("ad", "bce"));
}

/// Says whether Shift is held, as its own window hears it.
fn shift() -> impl View + 'static {
    built(|cx| {
        let held = cx.held().shift;
        cx.child(&Text::new(if held { "held" } else { "free" }).test_id("shift"))
    })
}

#[test]
fn the_keys_held_go_with_the_keyboard() {
    let mut e2e = session(built(|cx| {
        cx.window(ChildWindow::new(1, "Other", BESIDE, shift()));
        cx.child(&shift())
    }));
    let says = |e2e: &mut E2e, app: &str, other: &str| {
        e2e.by_test_id("shift").expect().to_have_name(app).unwrap();
        e2e.window("Other").unwrap().by_test_id("shift").expect().to_have_name(other).unwrap();
    };
    e2e.hold(Modifiers { shift: true, ..Modifiers::default() });
    says(&mut e2e, "free", "held");
    e2e.bring_to_front();
    says(&mut e2e, "held", "free");
    e2e.hold(Modifiers::default());
    says(&mut e2e, "free", "free");
}

/// Says the session's time and the one on the wall, in seconds.
struct Times;

impl View for Times {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        cx.wake_at(cx.now() + 0.25);
        let (now, wall) = (cx.now(), cx.wall_ms() / 1000.0);
        cx.child(&Text::new(format!("{now:.0} {wall:.0}")).test_id("times"))
    }
}

#[test]
fn the_clock_and_the_wall_are_the_same_in_every_window() {
    let open = State::new(true);
    let asked = open.clone();
    let mut e2e = session(built(move |cx| {
        if asked.get() {
            cx.window(ChildWindow::new(1, "Clock", BESIDE, Times));
        }
        cx.child(&Times)
    }));
    let say = |e2e: &mut E2e, times: &str| {
        e2e.by_test_id("times").expect().to_have_name(times).unwrap();
        e2e.window("Clock").unwrap().by_test_id("times").expect().to_have_name(times).unwrap();
    };
    say(&mut e2e, "0 1767268800");
    e2e.advance(60.0);
    say(&mut e2e, "60 1767268860");
    e2e.set_wall_ms(1_795_450_502_000.0);
    say(&mut e2e, "60 1795450502");
    // One that opens later is not behind.
    open.set(false);
    e2e.advance(10.0);
    open.set(true);
    e2e.advance(10.0);
    say(&mut e2e, "80 1795450522");
}

/// The content of a window that the pointer carries by it, and where the app asks for that window.
#[derive(Clone)]
struct Carried {
    rect: State<Rect>,
    /// Where in the window the pointer holds it.
    taken: State<Option<Point>>,
}

impl View for Carried {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let (carried, windows) = (self.clone(), cx.windows());
        let bar = cx.child(&Text::new("Colors").test_id("bar"));
        let carry = move |drag: Drag| {
            let taken = carried.taken.get().unwrap_or(drag.position);
            if let Some(place) = windows.place() {
                let at = place.to_desktop(drag.position);
                carried.rect.update(|rect| rect.origin = Point::new(at.x - taken.x, at.y - taken.y));
            }
            let over = matches!(drag.phase, DragPhase::End | DragPhase::Cancel);
            carried.taken.set((!over).then_some(taken));
        };
        cx.on_drag(bar, Rc::new(carry));
        bar
    }
}

#[test]
fn a_drag_follows_the_window_it_moves_to_another_screen() {
    let carried = Carried { rect: State::new(BESIDE), taken: State::new(None) };
    let mut e2e = session(built(move |cx| {
        let held = carried.taken.get().is_some();
        cx.window(ChildWindow::new(1, "Colors", carried.rect.get(), carried.clone()).held(held));
        cx.child(&Text::new("Canvas"))
    }));
    let bar = e2e.window("Colors").unwrap().by_test_id("bar").node().unwrap().bounds.center();
    // The window goes where the pointer is, as it was taken by the middle of the bar.
    let is_by = |e2e: &E2e, pointer: Point| {
        let rect = e2e.windows()[0].rect;
        let off = Point::new(rect.x() + bar.x - pointer.x, rect.y() + bar.y - pointer.y);
        assert!(off.x.abs() < 0.01 && off.y.abs() < 0.01, "{rect:?} with the pointer at {pointer:?}");
        assert_eq!(rect.size, BESIDE.size);
    };

    let there = Point::new(2000.0, 500.0);
    assert!(RIGHT.contains(there));
    e2e.window("Colors").unwrap().by_test_id("bar").drag_to_desktop(there).unwrap();
    is_by(&e2e, there);
    let let_go = e2e.windows().remove(0);
    assert!(let_go.focused && !let_go.held, "{let_go:?}");

    // And back, step by step.
    let (half, back) = (Point::new(1300.0, 420.0), Point::new(600.0, 300.0));
    e2e.desktop_down(there);
    e2e.desktop_to(half);
    is_by(&e2e, half);
    assert!(e2e.windows()[0].held, "in the hand");
    e2e.desktop_up(back);
    is_by(&e2e, back);
    assert!(!e2e.windows()[0].held);
}

#[test]
fn the_system_closes_moves_and_resizes_a_window() {
    let (mut e2e, app) = counting();
    let there = Rect::new(1500.0, 40.0, 640.0, 480.0);
    let mut counter = e2e.window("Counter").unwrap();
    counter.place(there);
    assert_eq!(counter.size(), there.size);
    assert_eq!(app.counter.get(), Some(there), "the view hears of it");
    counter.place(Rect::new(1500.0, 40.0, 10.0, 10.0));
    assert_eq!(counter.size(), LEAST, "no smaller than the view lets it be");

    app.stays.set(true);
    counter.close();
    assert_eq!(titles(&e2e), ["Counter"], "a view in it holds it");
    app.stays.set(false);
    e2e.window("Counter").unwrap().close();
    assert!(e2e.windows().is_empty());
    assert_eq!(app.counter.get(), None);
}

#[test]
fn a_window_fills_the_screen_the_view_picks_and_comes_back() {
    let on = State::new(true);
    let shown = on.clone();
    let mut e2e = session(built(move |cx| {
        let projector = cx.windows().screen_info().pop().map(|screen| screen.id);
        let screen = projector.filter(|_| shown.get());
        cx.window(ChildWindow::new(1, "Slides", BESIDE, Text::new("Slide 1")).full_screen(screen));
        cx.child(&Text::new("Presenter"))
    }));
    assert_eq!(e2e.windows()[0].rect, RIGHT);
    let mut slides = e2e.window("Slides").unwrap();
    slides.place(BESIDE);
    assert_eq!(slides.size(), RIGHT.size, "the system does not move it from there");
    drop(slides);
    on.set(false);
    e2e.advance(0.1);
    assert_eq!(e2e.windows()[0].rect, BESIDE);
}

#[test]
fn a_window_asked_for_by_another_window_opens_too() {
    let open = State::new(true);
    let asked = open.clone();
    let mut e2e = session(built(move |cx| {
        if asked.get() {
            // The same key as the window it is in: each window counts its own.
            let settings = built(|cx| {
                let at = Rect::new(1500.0, 40.0, 200.0, 100.0);
                cx.window(ChildWindow::new(1, "Help", at, Button::new("Got it").test_id("got-it")));
                cx.child(&Button::new("Save").test_id("save"))
            });
            cx.window(ChildWindow::new(1, "Settings", BESIDE, settings));
        }
        cx.child(&Text::new("Canvas"))
    }));
    assert_eq!(titles(&e2e), ["Settings", "Help"]);
    e2e.window("Help").unwrap().by_test_id("got-it").click().unwrap();
    // From a window into another, and back to it.
    let mut settings = e2e.window("Settings").unwrap();
    settings.window("Help").unwrap().by_test_id("got-it").click().unwrap();
    settings.by_test_id("save").click().unwrap();
    drop(settings);
    open.set(false);
    e2e.advance(0.1);
    assert!(e2e.windows().is_empty(), "it goes with the one that asks for it");
}

#[test]
fn a_window_that_closes_in_the_middle_fails_the_next_step() {
    let (mut e2e, app) = counting();
    let mut counter = e2e.window("Counter").unwrap();
    counter.by_test_id("done").click().unwrap();
    let error = counter.by_test_id("count").click().unwrap_err();
    assert_eq!(error.code(), ErrorCode::NotFound);
    assert!(error.message().contains("the window the session is in closed"), "{error}");
    // Open again, it is the same window, and the session is in it.
    app.counter.set(Some(BESIDE));
    counter.advance(0.1);
    counter.by_test_id("count").click().unwrap();
    counter.by_test_id("done").click().unwrap();
    drop(counter);
    e2e.by_test_id("total").expect().to_have_name("Total: 1").unwrap();
}

#[test]
fn a_part_in_another_window_says_which() {
    let (mut e2e, _) = counting();
    let error = e2e.by_test_id("count").click().unwrap_err();
    assert_eq!(error.code(), ErrorCode::NotFound);
    assert_eq!(
        error.message(),
        "test id #count: it is not in the window of the app, but in the window \"Counter\""
    );
    assert_eq!(error.fix(), Some("take the session there with `E2e::window(\"Counter\")`"));

    let mut counter = e2e.window("Counter").unwrap();
    let error = counter.by_test_id("total").click().unwrap_err();
    assert!(error.message().contains("but in the window of the app"), "{error}");
    // A reference is of one part of one window.
    let there = counter.snapshot();
    let reference = there.split("[ref=").nth(1).and_then(|rest| rest.split(']').next()).unwrap();
    drop(counter);
    let error = e2e.by_ref(reference).click().unwrap_err();
    assert!(error.message().contains("but in the window \"Counter\""), "{error}");
}

/// Keeps where the clicks it is told of went.
struct Clicks(Rc<RefCell<Vec<Point>>>);

impl FrameObserver for Clicks {
    fn frame(&mut self, _: &[Primitive]) {}

    fn click(&mut self, at: Point) {
        self.0.borrow_mut().push(at);
    }
}

#[test]
fn who_watches_sees_only_the_window_the_app_opened_with() {
    let (mut e2e, app) = counting();
    let clicks: Rc<RefCell<Vec<Point>>> = Rc::default();
    e2e.observe(Box::new(Clicks(clicks.clone())));
    e2e.window("Counter").unwrap().by_test_id("count").click().unwrap();
    assert!(clicks.borrow().is_empty(), "that one is not in the picture");
    e2e.by_test_id("total").click().unwrap();
    assert_eq!(clicks.borrow().len(), 1);
    assert_eq!(app.count.get(), 2);
}
