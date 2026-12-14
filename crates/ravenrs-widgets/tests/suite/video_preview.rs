//! `VideoPreview` (#1287): plays the frames the app makes on one texture, pauses where it was,
//! goes to a frame by dragging or with the keys, keeps the last frame while the next is not
//! ready, and says when there is nothing to play.
#![allow(clippy::expect_used, reason = "test helpers fail loudly")]

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use ravenrs_core::{
    AccessAction, Event, ImageData, Key, Modifiers, Point, PointerButton, Primitive, Role, Size,
};
use ravenrs_style::Theme;
use ravenrs_widgets::*;

/// Frame `n` of 48 at 24 a second: its number in the red of every pixel.
fn numbered(ms: u64) -> Option<ImageData> {
    let n = ((ms * 24 + 500) / 1_000).min(47) as u8;
    ImageData::from_rgba8(8, 6, [n, 0, 0, 255].repeat(48))
}

fn running(view: impl View + 'static) -> Ui {
    let mut ui = Ui::new(view, Theme::raven_dark());
    ui.set_viewport(Size::new(640.0, 420.0), 1.0);
    ui.set_time(0.0);
    ui.update();
    ui
}

/// Moves the clock on to `to`, a frame of the screen at a time.
fn play_until(ui: &mut Ui, from: f64, to: f64) {
    let mut now = from;
    while now < to {
        now = (now + 1.0 / 60.0).min(to);
        ui.set_time(now);
        ui.update();
    }
}

/// The pictures on the stage: their id, their revision and the number of the frame.
fn shown(ui: &Ui) -> Vec<(u64, u64, u8)> {
    ui.scene()
        .primitives()
        .iter()
        .filter_map(|p| match p {
            Primitive::Image(image) => {
                Some((image.image.id(), image.image.revision(), image.image.pixels()[0]))
            }
            _ => None,
        })
        .collect()
}

fn frame(ui: &Ui) -> u8 {
    shown(ui).first().map(|s| s.2).expect("a frame on the stage")
}

fn key(ui: &mut Ui, key: Key) {
    ui.handle_event(&Event::KeyDown { key, modifiers: Modifiers::default() });
    ui.update();
}

fn focus(ui: &mut Ui, name: &str) {
    let id = ui.access_tree().find(Role::Group, name).map(|n| n.id).expect(name);
    ui.perform_action(id, AccessAction::Focus);
    ui.update();
}

#[test]
fn space_plays_the_frames_in_order_and_pauses_where_it_was() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let mut ui = running(VideoPreview::new(2_000, move |ms| {
        log.borrow_mut().push(ms);
        numbered(ms)
    }));
    assert_eq!(frame(&ui), 0, "the first frame before it plays");
    focus(&mut ui, "Video preview");
    key(&mut ui, Key::Space);
    play_until(&mut ui, 0.0, 0.5);
    let playing = frame(&ui);
    assert!((10..=14).contains(&playing), "half a second is about frame 12: {playing}");
    let asked = seen.borrow().clone();
    assert!(asked.windows(2).all(|w| w[0] < w[1]), "frames asked in order: {asked:?}");
    key(&mut ui, Key::Space);
    let paused = frame(&ui);
    play_until(&mut ui, 0.5, 1.5);
    assert_eq!(frame(&ui), paused, "paused on the frame it was on");
}

#[test]
fn dragging_the_position_to_the_middle_shows_frame_24_and_says_its_time() {
    let seeks = Rc::new(RefCell::new(Vec::new()));
    let out = seeks.clone();
    let mut ui = running(VideoPreview::new(2_000, numbered).on_seek(move |ms| out.borrow_mut().push(ms)));
    let bar = ui.access_tree().find(Role::Slider, "Position").map(|n| n.bounds).expect("the position");
    // The track runs between the middles of the knob at each end, 9 points in.
    let middle = Point::new(bar.x() + 9.0 + (bar.width() - 18.0) / 2.0, bar.center().y);
    let start = Point::new(bar.x() + 9.0, bar.center().y);
    ui.handle_event(&Event::PointerMove { position: start });
    ui.handle_event(&Event::PointerDown { position: start, button: PointerButton::Primary });
    ui.handle_event(&Event::PointerMove { position: middle });
    ui.handle_event(&Event::PointerUp { position: middle, button: PointerButton::Primary });
    ui.update();
    ui.update();
    assert_eq!(frame(&ui), 24, "{:?}", seeks.borrow());
    assert_eq!(seeks.borrow().last().copied(), Some(1_000), "{:?}", seeks.borrow());
    // The arrows go to the frame after and before, and say so too.
    focus(&mut ui, "Video preview");
    key(&mut ui, Key::ArrowRight);
    assert_eq!((frame(&ui), seeks.borrow().last().copied()), (25, Some(1_042)));
    key(&mut ui, Key::ArrowLeft);
    assert_eq!((frame(&ui), seeks.borrow().last().copied()), (24, Some(1_000)), "{:?}", seeks.borrow());
    key(&mut ui, Key::ArrowLeft);
    assert_eq!((frame(&ui), seeks.borrow().last().copied()), (23, Some(958)), "{:?}", seeks.borrow());
}

#[test]
fn a_source_that_takes_its_time_leaves_the_last_frame_on_the_stage() {
    let ready = Rc::new(Cell::new(true));
    let gate = ready.clone();
    let mut ui = running(VideoPreview::new(2_000, move |ms| if gate.get() { numbered(ms) } else { None }));
    assert_eq!(frame(&ui), 0);
    ready.set(false);
    focus(&mut ui, "Video preview");
    key(&mut ui, Key::Space);
    play_until(&mut ui, 0.0, 0.5);
    assert_eq!(frame(&ui), 0, "the last frame ready, never an empty stage");
    ready.set(true);
    play_until(&mut ui, 0.5, 0.6);
    assert!(frame(&ui) > 10, "and the one of the moment when it comes");
}

#[test]
fn ten_seconds_of_playing_keep_one_picture_on_one_texture() {
    let mut ui = running(VideoPreview::new(2_000, numbered).looping(true));
    focus(&mut ui, "Video preview");
    key(&mut ui, Key::Space);
    let mut ids = BTreeSet::new();
    let mut revisions = BTreeSet::new();
    let mut now = 0.0;
    while now < 10.0 {
        now += 1.0 / 30.0;
        ui.set_time(now);
        ui.update();
        for (id, revision, _) in shown(&ui) {
            ids.insert(id);
            revisions.insert(revision);
        }
    }
    assert_eq!(ids.len(), 1, "one picture, so the renderer makes one texture");
    assert!(revisions.len() > 200, "its frames written over it: {}", revisions.len());
}

#[test]
fn nothing_to_play_says_so_without_panic() {
    for view in [VideoPreview::empty(), VideoPreview::new(0, numbered), VideoPreview::new(2_000, |_| None)] {
        let mut ui = running(view);
        focus(&mut ui, "Video preview");
        key(&mut ui, Key::Space);
        play_until(&mut ui, 0.0, 0.3);
        assert!(shown(&ui).is_empty(), "no picture");
    }
    let ui = running(VideoPreview::empty());
    let said =
        ui.scene().primitives().iter().any(|p| matches!(p, Primitive::Glyphs(g) if !g.glyphs.is_empty()));
    assert!(said, "the stage says there is nothing to play");
}
