//! `Timeline` and `ToolRail`: blocks on tracks, what is done to them, and tools.
#![allow(clippy::expect_used, reason = "test helpers fail loudly")]

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs_core::{AccessNode, AccessTree, Event, Key, Modifiers, Point, PointerButton, Size};
use ravenrs_reactive::State;
use ravenrs_style::Theme;
use ravenrs_widgets::*;

fn node<'a>(tree: &'a AccessTree, name: &str) -> &'a AccessNode {
    tree.nodes.iter().find(|n| n.name.as_deref() == Some(name)).expect(name)
}

fn ui(view: impl View + 'static) -> Ui {
    let mut ui = Ui::new(view, Theme::raven_dark());
    ui.set_viewport(Size::new(1000.0, 400.0), 1.0);
    ui.update();
    ui
}

fn drag(ui: &mut Ui, from: Point, to: Point) {
    ui.handle_event(&Event::PointerMove { position: from });
    ui.handle_event(&Event::PointerDown { position: from, button: PointerButton::Primary });
    ui.handle_event(&Event::PointerMove { position: to });
    ui.handle_event(&Event::PointerUp { position: to, button: PointerButton::Primary });
    ui.update();
}

type Log = Rc<RefCell<Vec<TimelineEdit>>>;

fn timeline(edits: &Log, seeks: &Rc<RefCell<Vec<u64>>>, picks: &Rc<RefCell<Vec<u64>>>) -> Timeline {
    let (edits, seeks, picks) = (edits.clone(), seeks.clone(), picks.clone());
    Timeline::new(vec![
        TimelineTrack::new(
            "Notes",
            34.0,
            vec![TimelineItem::new(1, 2_000, 2_000, "Callout").movable().trimmable()],
        ),
        TimelineTrack::new("Film", 56.0, vec![TimelineItem::new(2, 0, 10_000, "Take").tone(Tone::Accent)]),
    ])
    .markers(vec![TimelineMarker { at_ms: 5_000, title: "Chapter".to_owned() }])
    .position_ms(1_000)
    .pixels_per_second(100.0)
    .on_seek(move |ms| seeks.borrow_mut().push(ms))
    .on_select(move |id| picks.borrow_mut().push(id))
    .on_edit(move |edit| edits.borrow_mut().push(edit))
}

#[test]
fn blocks_sit_by_time_on_their_tracks_and_select_with_a_click() {
    let (edits, seeks, picks): (Log, _, _) = (Log::default(), Rc::default(), Rc::default());
    let mut ui = ui(timeline(&edits, &seeks, &picks));
    let tree = ui.access_tree();
    let (note, film) = (node(&tree, "Callout").bounds, node(&tree, "Take").bounds);
    assert!((note.x() - film.x() - 200.0).abs() < 1.0, "two seconds at 100 pixels each");
    assert!(note.y() < film.y());
    let id = node(&tree, "Take").id;
    ui.perform_action(id, ravenrs_core::AccessAction::Click);
    assert_eq!(*picks.borrow(), [2]);
}

#[test]
fn a_marker_takes_the_playhead_to_it() {
    let (edits, seeks, picks): (Log, _, _) = (Log::default(), Rc::default(), Rc::default());
    let mut ui = ui(timeline(&edits, &seeks, &picks));
    let tree = ui.access_tree();
    ui.perform_action(node(&tree, "Chapter").id, ravenrs_core::AccessAction::Click);
    assert_eq!(*seeks.borrow(), [5_000]);
}

#[test]
fn each_marker_has_a_focus_of_its_own() {
    let seeks: Rc<RefCell<Vec<u64>>> = Rc::default();
    let told = seeks.clone();
    let marker = |at_ms: u64, title: &str| TimelineMarker { at_ms, title: title.to_owned() };
    let mut ui = ui(Timeline::new(vec![TimelineTrack::new("Film", 56.0, Vec::new())])
        .markers(vec![marker(1_000, "One"), marker(2_000, "Two"), marker(3_000, "Three")])
        .pixels_per_second(100.0)
        .on_seek(move |ms| told.borrow_mut().push(ms)));
    let mut walked = Vec::new();
    for _ in 0..8 {
        ui.handle_event(&Event::KeyDown { key: Key::Tab, modifiers: Modifiers::default() });
        ui.update();
        let tree = ui.access_tree();
        let on = tree.focus.and_then(|id| tree.get(id)).and_then(|n| n.name.clone()).unwrap_or_default();
        if ["One", "Two", "Three"].contains(&on.as_str()) && !walked.contains(&on) {
            walked.push(on);
            ui.handle_event(&Event::KeyDown { key: Key::Enter, modifiers: Modifiers::default() });
            ui.update();
        }
    }
    assert_eq!(walked, ["One", "Two", "Three"], "Tab walks the markers in turn");
    assert_eq!(*seeks.borrow(), [1_000, 2_000, 3_000], "and Enter takes the playhead to each");
}

#[test]
fn dragging_moves_and_trims_what_allows_it() {
    let (edits, seeks, picks): (Log, _, _) = (Log::default(), Rc::default(), Rc::default());
    let mut ui = ui(timeline(&edits, &seeks, &picks));
    let tree = ui.access_tree();
    let note = node(&tree, "Callout").bounds;
    let film = node(&tree, "Take").bounds;

    let middle = note.center();
    drag(&mut ui, middle, Point::new(middle.x + 100.0, middle.y));
    assert!(edits.borrow().contains(&TimelineEdit::Began { id: 1 }));
    assert!(
        edits
            .borrow()
            .iter()
            .any(|e| matches!(e, TimelineEdit::Moved { id: 1, start_ms } if start_ms.abs_diff(3_000) < 20))
    );

    edits.borrow_mut().clear();
    let end = Point::new(note.max_x() - 3.0, note.center().y);
    drag(&mut ui, end, Point::new(end.x + 50.0, end.y));
    assert!(
        edits
            .borrow()
            .iter()
            .any(|e| matches!(e, TimelineEdit::TrimmedEnd { id: 1, by_ms } if by_ms.abs_diff(500) < 20))
    );

    edits.borrow_mut().clear();
    let start = Point::new(note.x() + 3.0, note.center().y);
    drag(&mut ui, start, Point::new(start.x - 50.0, start.y));
    assert!(
        edits
            .borrow()
            .iter()
            .any(|e| matches!(e, TimelineEdit::TrimmedStart { id: 1, by_ms } if by_ms.abs_diff(-500) < 20))
    );

    edits.borrow_mut().clear();
    drag(&mut ui, film.center(), Point::new(film.center().x + 100.0, film.center().y));
    assert!(edits.borrow().is_empty(), "this one allows neither");
}

#[test]
fn dragging_the_ruler_moves_the_playhead() {
    let (edits, seeks, picks): (Log, _, _) = (Log::default(), Rc::default(), Rc::default());
    let mut ui = ui(timeline(&edits, &seeks, &picks));
    let tree = ui.access_tree();
    let film = node(&tree, "Take").bounds;
    let on_ruler = Point::new(film.x() + 100.0, film.y() - 34.0 - 26.0 + 2.0);
    drag(&mut ui, on_ruler, Point::new(film.x() + 400.0, on_ruler.y));
    assert!(seeks.borrow().iter().any(|ms| ms.abs_diff(4_000) < 50), "{:?}", seeks.borrow());
}

#[test]
fn a_tool_rail_opens_the_tool_clicked() {
    let open = State::new(0);
    let mut ui = ui(ToolRail::new(open.binding(), [(IconName::Type, "Text"), (IconName::ZoomIn, "Zoom")]));
    let tree = ui.access_tree();
    ui.perform_action(node(&tree, "Zoom").id, ravenrs_core::AccessAction::Click);
    assert_eq!(open.get(), 1);
    assert!(node(&ui.access_tree(), "Zoom").focusable);
}

const MIN: u64 = 60_000;

/// A session of 70 minutes in 280 points beside names 100 wide, in minutes, fitted.
fn session(items: Vec<TimelineTrack>) -> Ui {
    let timeline =
        Timeline::new(items).unit(TimeUnit::Minutes).fit().heads_width(100.0).position_ms(30 * MIN);
    let mut ui = Ui::new(timeline, Theme::raven_dark());
    ui.set_viewport(Size::new(380.0, 300.0), 1.0);
    ui.update();
    ui.update();
    ui
}

fn runs(ui: &Ui) -> Vec<(usize, f32, f32, f32)> {
    ui.scene()
        .primitives()
        .iter()
        .filter_map(|p| match p {
            ravenrs_core::Primitive::Glyphs(g) if !g.glyphs.is_empty() => {
                let xs = g.glyphs.iter().map(|g| g.x);
                let (left, right) = (xs.clone().fold(f32::MAX, f32::min), xs.fold(f32::MIN, f32::max));
                Some((g.glyphs.len(), left, right, g.glyphs[0].y))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_session_in_minutes_fits_the_width_with_an_hours_ruler() {
    let ui = session(vec![
        TimelineTrack::new("Read", 30.0, vec![TimelineItem::new(1, 0, 20 * MIN, "20:00")]),
        TimelineTrack::new("Write", 30.0, vec![TimelineItem::new(2, 20 * MIN, 50 * MIN, "50:00")]),
    ]);
    let mut ui = ui;
    let tree = ui.access_tree();
    let last = node(&tree, "50:00").bounds;
    assert!(last.max_x() <= 380.0 + 0.5, "the last block ends inside the width: {last:?}");
    assert!(last.max_x() > 360.0, "and the span takes the width: {last:?}");
    // 0:00 0:15 0:30 0:45 1:00: five labels of four characters on the ruler, all inside.
    let ruler: Vec<_> = runs(&ui).into_iter().filter(|r| r.3 < 26.0).collect();
    assert_eq!(ruler.iter().filter(|r| r.0 == 4).count(), 5, "{ruler:?}");
    assert!(ruler.iter().all(|r| r.1 >= 100.0 && r.2 < 380.0), "{ruler:?}");
}

#[test]
fn a_long_track_name_is_cut_on_screen_and_whole_for_screen_readers() {
    let long = "Bring the pending pull requests up to date";
    let mut ui =
        session(vec![TimelineTrack::new(long, 30.0, vec![TimelineItem::new(1, 0, 70 * MIN, "70:00")])]);
    node(&ui.access_tree(), long);
    let head = runs(&ui).into_iter().find(|r| r.1 < 100.0 && r.3 > 26.0).expect("the name on screen");
    assert!(head.0 < long.chars().count(), "cut, with an ellipsis: {head:?}");
    assert!(head.2 < 100.0, "inside the column of names: {head:?}");
}

#[test]
fn planned_blocks_are_outlined_and_said_so_and_progress_fills_in() {
    let mut ui = session(vec![
        TimelineTrack::new("Now", 30.0, vec![TimelineItem::new(1, 0, 40 * MIN, "40:00").progress(0.7)]),
        TimelineTrack::new("Next", 30.0, vec![TimelineItem::new(2, 40 * MIN, 30 * MIN, "~30:00").planned()]),
    ]);
    let tree = ui.access_tree();
    let planned = node(&tree, "~30:00");
    assert_eq!(planned.value.as_deref(), Some("Planned"));
    let now = node(&tree, "40:00");
    assert_eq!(now.value.as_deref(), Some("70%"));
    let quads: Vec<_> = ui
        .scene()
        .primitives()
        .iter()
        .filter_map(|p| if let ravenrs_core::Primitive::Quad(q) = p { Some(q.rect) } else { None })
        .collect();
    let (block, done) = (now.bounds, now.bounds.width() * 0.7);
    assert!(quads.iter().any(|r| (r.width() - done).abs() < 1.0 && (r.x() - block.x()).abs() < 1.0));
    let outline = planned.bounds;
    assert!(
        !quads.iter().any(|r| (r.width() - outline.width()).abs() < 0.5 && (r.y() - outline.y()).abs() < 0.5),
        "no fill under a planned block"
    );
    let paths =
        ui.scene().primitives().iter().filter(|p| matches!(p, ravenrs_core::Primitive::Path(_))).count();
    assert!(paths > 0, "its dashed outline");
}

#[test]
fn a_short_block_shows_its_label_beside_it() {
    let mut ui = session(vec![TimelineTrack::new(
        "Steps",
        30.0,
        vec![TimelineItem::new(1, 0, 2 * MIN, "2:00"), TimelineItem::new(2, 40 * MIN, 30 * MIN, "30:00")],
    )]);
    let short = node(&ui.access_tree(), "2:00").bounds;
    let label = runs(&ui)
        .into_iter()
        .find(|r| r.0 == 4 && r.3 > short.y() && r.3 < short.max_y() && r.1 > short.x())
        .expect("the label of the short block");
    assert!(label.1 >= short.max_x(), "after the block, not cut inside it: {label:?} {short:?}");
}

#[test]
fn ranges_icons_and_the_playhead_time_are_heard() {
    let timeline = Timeline::new(vec![
        TimelineTrack::new(
            "Steps",
            30.0,
            vec![TimelineItem::new(1, 0, 60 * MIN, "Work").tooltip("All of it")],
        )
        .icon(IconName::CircleCheck, Tone::Success),
    ])
    .ranges(vec![TimelineRange { from_ms: 0, to_ms: 30 * MIN, tone: Tone::Neutral, title: "Done".into() }])
    .unit(TimeUnit::Minutes)
    .fit()
    .grid(true)
    .striped(true)
    .position_ms(75 * MIN)
    .playhead_label(true);
    let mut ui = Ui::new(timeline, Theme::raven_dark());
    ui.set_viewport(Size::new(500.0, 200.0), 1.0);
    ui.update();
    ui.update();
    let tree = ui.access_tree();
    node(&tree, "Done");
    node(&tree, "1:15");
    assert_eq!(node(&tree, "Work").description.as_deref(), Some("All of it"));
}

/// A moment on a track, such as the click of a change of slide (#1287): a line at its exact time,
/// its title under the pointer, a click that takes the playhead there, and the blocks as before.
#[test]
fn a_mark_on_a_track_sits_at_its_time_with_its_title_and_takes_the_playhead() {
    let seeks: Rc<RefCell<Vec<u64>>> = Rc::default();
    let heard = seeks.clone();
    let timeline = Timeline::new(vec![
        TimelineTrack::new("Film", 56.0, vec![TimelineItem::new(2, 0, 10_000, "Take").tone(Tone::Accent)]),
        TimelineTrack::new("Clack", 34.0, Vec::new())
            .marks(vec![TimelineMarker { at_ms: 5_000, title: "Slide 2".to_owned() }]),
    ])
    .pixels_per_second(100.0)
    .on_seek(move |ms| heard.borrow_mut().push(ms));
    let mut ui = ui(timeline);
    let tree = ui.access_tree();
    let (film, mark) = (node(&tree, "Take").bounds, node(&tree, "Slide 2").bounds);
    // The blocks start at the left of the rows: 5 s at 100 points a second is 500 further.
    let middle = mark.x() + mark.width() / 2.0;
    assert!((middle - film.x() - 500.0).abs() < 1.0, "at 5 s: {middle} from {}", film.x());
    assert!(mark.y() >= film.max_y(), "on its own track, under the film: {mark:?} {film:?}");
    assert!(mark.width() < 12.0, "a line, not a block: {mark:?}");
    // The line is drawn there, as thin as a line.
    let line = ui.scene().primitives().iter().any(|p| match p {
        ravenrs_core::Primitive::Quad(q) => {
            q.rect.width() <= 2.0 && (q.rect.center().x - middle).abs() < 0.5 && q.rect.height() > 20.0
        }
        _ => false,
    });
    assert!(line, "a thin line at the time of the mark");
    // Its title shows under the pointer.
    let before = runs(&ui).len();
    ui.handle_event(&Event::PointerMove { position: Point::new(middle, mark.y() + mark.height() / 2.0) });
    for frame in 1..=60 {
        ui.set_time(f64::from(frame) / 60.0);
        ui.update();
    }
    assert_eq!(runs(&ui).len(), before + 1, "the tooltip with its title");
    let id = node(&ui.access_tree(), "Slide 2").id;
    ui.perform_action(id, ravenrs_core::AccessAction::Click);
    assert_eq!(*seeks.borrow(), [5_000]);
}
