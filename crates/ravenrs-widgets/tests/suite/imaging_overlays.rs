//! What is drawn over a picture: each test fails if its feature is removed.
#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test helpers fail loudly")]

use ravenrs_core::{
    Brush, Color, CursorIcon, Event, ImageData, Key, Modifiers, Point, PointerButton, Primitive, Rect, Role,
    Size,
};
use ravenrs_reactive::State;
use ravenrs_style::Theme;
use ravenrs_widgets::*;

fn ui(view: impl View + 'static) -> Ui {
    let mut ui = Ui::new(view, Theme::raven_dark());
    ui.set_viewport(Size::new(800.0, 600.0), 1.0);
    ui.update();
    ui.update();
    ui
}

fn settle(ui: &mut Ui) {
    ui.update();
    ui.update();
}

fn quads(ui: &Ui) -> Vec<Rect> {
    ui.scene()
        .primitives()
        .iter()
        .filter_map(|p| match p {
            Primitive::Quad(q) if matches!(q.fill, Brush::Solid(_)) => Some(q.rect),
            _ => None,
        })
        .collect()
}

fn paths(ui: &Ui) -> usize {
    ui.scene().primitives().iter().filter(|p| matches!(p, Primitive::Path(_))).count()
}

fn press(ui: &mut Ui, key: Key, modifiers: Modifiers) {
    ui.handle_event(&Event::KeyDown { key, modifiers });
    settle(ui);
}

fn shift() -> Modifiers {
    Modifiers { shift: true, ..Modifiers::default() }
}

fn alt() -> Modifiers {
    Modifiers { alt: true, ..Modifiers::default() }
}

fn down(ui: &mut Ui, at: Point) {
    ui.handle_event(&Event::PointerMove { position: at });
    ui.handle_event(&Event::PointerDown { position: at, button: PointerButton::Primary });
    ui.update();
}

fn drag_to(ui: &mut Ui, at: Point) {
    ui.handle_event(&Event::PointerMove { position: at });
    ui.update();
}

fn up(ui: &mut Ui, at: Point) {
    ui.handle_event(&Event::PointerUp { position: at, button: PointerButton::Primary });
    settle(ui);
}

fn drag(ui: &mut Ui, from: Point, to: Point) {
    down(ui, from);
    drag_to(ui, to);
    up(ui, to);
}

fn hover(ui: &mut Ui, at: Point) {
    ui.handle_event(&Event::PointerMove { position: at });
    settle(ui);
}

fn node(ui: &mut Ui, role: Role) -> ravenrs_core::AccessNode {
    let tree = ui.access_tree();
    tree.nodes.iter().find(|n| n.role == role).cloned().expect("a node of that role")
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.51
}

fn picture() -> ImageData {
    ImageData::from_fn(100, 50, |x, _| Color::rgb(x as f32 / 100.0, 0.2, 0.3)).unwrap()
}

// -- ContentSpace ------------------------------------------------------------------------------

#[test]
fn a_space_maps_both_ways() {
    let frame = Rect::new(10.0, 20.0, 200.0, 200.0);
    let fit = ContentSpace::Fit(Size::new(100.0, 50.0));
    // 100x50 fills the width at scale 2, centered vertically.
    assert_eq!(fit.placed(frame), Rect::new(10.0, 70.0, 200.0, 100.0));
    assert_eq!(fit.to_screen(frame, Point::new(50.0, 25.0)), Point::new(110.0, 120.0));
    assert_eq!(fit.to_content(frame, Point::new(110.0, 120.0)), Point::new(50.0, 25.0));

    let view = State::new(ZoomView::at(2.0).centered_on(Point::new(0.0, 0.0)));
    let over = ContentSpace::View(view.binding(), Size::new(100.0, 50.0));
    // The corner of the content is in the middle of the frame, at twice the size.
    assert_eq!(over.to_screen(frame, Point::ZERO), Point::new(110.0, 120.0));
    assert_eq!(over.to_screen(frame, Point::new(10.0, 10.0)), Point::new(130.0, 140.0));
    view.set(ZoomView::fit());
    assert_eq!(over.placed(frame), Rect::new(10.0, 70.0, 200.0, 100.0));
}

// -- RuleOfThirdsGrid --------------------------------------------------------------------------

#[test]
fn a_grid_draws_its_guide_where_asked() {
    let grid = ui(RuleOfThirdsGrid::new().size(300.0, 150.0));
    let lines = quads(&grid);
    let vertical: Vec<f32> = lines.iter().filter(|r| r.height() > 100.0).map(|r| r.x()).collect();
    assert!(vertical.iter().any(|x| near(*x, 100.0)), "a line at a third: {vertical:?}");
    assert!(vertical.iter().any(|x| near(*x, 200.0)), "a line at two thirds: {vertical:?}");

    let fine = ui(RuleOfThirdsGrid::new().guide(CompositionGuide::Divisions(8)).size(300.0, 150.0));
    assert!(quads(&fine).len() > lines.len(), "eight parts draw more lines than three");

    let golden = ui(RuleOfThirdsGrid::new().guide(CompositionGuide::GoldenRatio).size(300.0, 150.0));
    assert!(quads(&golden).iter().any(|r| r.height() > 100.0 && near(r.x(), 185.4)));

    let squares = ui(RuleOfThirdsGrid::new().guide(CompositionGuide::Squares(2)).size(300.0, 150.0));
    let cells = quads(&squares);
    assert!(cells.iter().any(|r| r.height() > 100.0 && near(r.x(), 75.0)), "cells as wide as they are tall");
    assert!(cells.iter().any(|r| r.width() > 200.0 && near(r.y(), 75.0)));

    let area = ui(RuleOfThirdsGrid::new().area(Rect::new(30.0, 0.0, 30.0, 30.0)).size(300.0, 150.0));
    assert!(quads(&area).iter().any(|r| near(r.x(), 40.0)), "thirds of the area, not of the box");
}

#[test]
fn a_grid_leaves_the_pointer_to_what_is_under_it() {
    let clicks = State::new(0);
    let counted = clicks.clone();
    let mut ui = ui(ZStack::new((
        Button::new("Under").on_click(move || counted.update(|c| *c += 1)),
        RuleOfThirdsGrid::new().size(300.0, 150.0),
    )));
    let at = Point::new(10.0, 10.0);
    down(&mut ui, at);
    up(&mut ui, at);
    assert_eq!(clicks.get(), 1);
}

#[test]
fn a_stage_gives_the_overlay_its_size() {
    let view = RuleOfThirdsGrid::new().stage(Image::new(picture()).size(300.0, 150.0));
    let grid = ui(view);
    let lines: Vec<f32> = quads(&grid).iter().filter(|r| r.height() > 100.0).map(|r| r.x()).collect();
    assert!(lines.iter().any(|x| near(*x, 100.0)), "over the image: {lines:?}");
    let on_image = grid.scene().primitives().iter().position(|p| matches!(p, Primitive::Image(_)));
    let on_line = grid.scene().primitives().iter().position(|p| matches!(p, Primitive::Quad(_)));
    assert!(on_image < on_line, "the image goes under the lines");
}

// -- RubberBand --------------------------------------------------------------------------------

#[test]
fn a_band_follows_a_drag_and_selects_on_release() {
    let selection = State::new(None::<Rect>);
    let chosen = State::new(None::<Rect>);
    let told = chosen.clone();
    let mut ui = ui(RubberBand::new(selection.binding())
        .on_select(move |rect| told.set(Some(rect)))
        .size(300.0, 200.0));
    down(&mut ui, Point::new(100.0, 100.0));
    drag_to(&mut ui, Point::new(40.0, 150.0));
    assert_eq!(selection.get(), Some(Rect::new(40.0, 100.0, 60.0, 50.0)), "any direction");
    assert_eq!(chosen.get(), None, "selects only on release");
    up(&mut ui, Point::new(40.0, 150.0));
    assert_eq!(chosen.get(), Some(Rect::new(40.0, 100.0, 60.0, 50.0)));
    assert_eq!(selection.get(), chosen.get(), "it stays by default");
    assert!(quads(&ui).iter().any(|r| *r == Rect::new(40.0, 100.0, 60.0, 50.0)));

    // Beyond the box it stops at the edge.
    drag(&mut ui, Point::new(100.0, 100.0), Point::new(900.0, 900.0));
    assert_eq!(selection.get(), Some(Rect::new(100.0, 100.0, 200.0, 100.0)));

    // A press and release is a click, which clears and selects nothing.
    chosen.set(None);
    down(&mut ui, Point::new(10.0, 10.0));
    up(&mut ui, Point::new(10.0, 10.0));
    assert_eq!(selection.get(), None);
    assert_eq!(chosen.get(), None);
}

#[test]
fn a_band_that_does_not_keep_goes_away_after_selecting() {
    let selection = State::new(None::<Rect>);
    let chosen = State::new(None::<Rect>);
    let told = chosen.clone();
    let mut ui = ui(RubberBand::new(selection.binding())
        .keep(false)
        .on_select(move |rect| told.set(Some(rect)))
        .size(300.0, 200.0));
    drag(&mut ui, Point::new(10.0, 10.0), Point::new(50.0, 50.0));
    assert!(chosen.get().is_some());
    assert_eq!(selection.get(), None);
}

#[test]
fn a_band_speaks_content_units_over_a_view() {
    let view = State::new(ZoomView::at(2.0).centered_on(Point::new(0.5, 0.5)));
    let selection = State::new(None::<Rect>);
    let mut ui = ui(RubberBand::new(selection.binding())
        .space(ContentSpace::View(view.binding(), Size::new(100.0, 100.0)))
        .size(200.0, 200.0));
    // At twice the size, the content starts at the corner of a box of 200.
    drag(&mut ui, Point::new(20.0, 40.0), Point::new(60.0, 100.0));
    assert_eq!(selection.get(), Some(Rect::new(10.0, 20.0, 20.0, 30.0)));
    // The same rectangle follows when the view zooms.
    view.set(ZoomView::at(1.0));
    settle(&mut ui);
    assert!(quads(&ui).contains(&Rect::new(60.0, 70.0, 20.0, 30.0)));
}

#[test]
fn a_band_drag_costs_no_builds_when_nobody_reads_it() {
    let selection = State::new(None::<Rect>);
    let mut ui = ui(RubberBand::new(selection.binding()).size(300.0, 200.0));
    down(&mut ui, Point::new(10.0, 10.0));
    settle(&mut ui);
    let before = ui.stats().builds;
    for i in 0..5 {
        ui.set_time(f64::from(i + 1));
        drag_to(&mut ui, Point::new(50.0 + i as f32 * 10.0, 60.0));
    }
    assert_eq!(ui.stats().builds, before, "a drag only repaints");
    assert!(quads(&ui).iter().any(|r| near(r.max_x(), 90.0)), "and the rectangle moved");
    up(&mut ui, Point::new(90.0, 60.0));
}

#[test]
fn a_band_works_from_the_keyboard() {
    let selection = State::new(None::<Rect>);
    let chosen = State::new(None::<Rect>);
    let told = chosen.clone();
    let mut ui = ui(RubberBand::new(selection.binding())
        .on_select(move |rect| told.set(Some(rect)))
        .size(200.0, 100.0));
    press(&mut ui, Key::Tab, Modifiers::default());
    press(&mut ui, Key::ArrowRight, Modifiers::default());
    assert_eq!(selection.get(), Some(Rect::new(50.0, 25.0, 100.0, 50.0)), "starts from the middle");
    press(&mut ui, Key::ArrowRight, shift());
    assert_eq!(selection.get(), Some(Rect::new(60.0, 25.0, 100.0, 50.0)));
    press(&mut ui, Key::ArrowDown, alt());
    assert_eq!(selection.get(), Some(Rect::new(60.0, 25.0, 100.0, 51.0)));
    press(&mut ui, Key::Enter, Modifiers::default());
    assert_eq!(chosen.get(), selection.get());
    press(&mut ui, Key::Escape, Modifiers::default());
    assert_eq!(selection.get(), None);
}

#[test]
fn escape_cancels_a_band_being_dragged() {
    let selection = State::new(None::<Rect>);
    let chosen = State::new(None::<Rect>);
    let told = chosen.clone();
    let mut ui = ui(RubberBand::new(selection.binding())
        .on_select(move |rect| told.set(Some(rect)))
        .size(300.0, 200.0));
    down(&mut ui, Point::new(10.0, 10.0));
    drag_to(&mut ui, Point::new(90.0, 90.0));
    press(&mut ui, Key::Escape, Modifiers::default());
    assert_eq!(selection.get(), None);
    drag_to(&mut ui, Point::new(120.0, 120.0));
    assert_eq!(selection.get(), None, "the rest of the drag does nothing");
    up(&mut ui, Point::new(120.0, 120.0));
    assert_eq!(chosen.get(), None);
}

#[test]
fn a_disabled_band_lets_the_pointer_through() {
    let selection = State::new(None::<Rect>);
    let mut ui = ui(RubberBand::new(selection.binding()).disabled(true).size(300.0, 200.0));
    drag(&mut ui, Point::new(10.0, 10.0), Point::new(90.0, 90.0));
    assert_eq!(selection.get(), None);
}

#[test]
fn a_band_says_what_it_holds() {
    let selection = State::new(Some(Rect::new(1.0, 2.0, 30.0, 40.0)));
    let mut ui = ui(RubberBand::new(selection.binding()).label("Zoom box").size(300.0, 200.0));
    let group = node(&mut ui, Role::Group);
    assert_eq!(group.name.as_deref(), Some("Zoom box"));
    assert!(group.value.as_deref().is_some_and(|v| v.contains("30 × 40")), "{:?}", group.value);
}

// -- Marquee -----------------------------------------------------------------------------------

#[test]
fn a_marquee_marches_and_stops_with_reduced_motion() {
    let rect = Rect::new(20.0, 20.0, 80.0, 80.0);
    let mut moving = ui(Marquee::rect(rect).size(200.0, 200.0));
    assert!(moving.next_wake().is_some(), "the dashes walk");
    let first = quads(&moving);
    moving.set_time(0.1);
    moving.update();
    assert_ne!(quads(&moving), first, "a moment later the dashes moved");

    let mut still = Ui::new(Marquee::rect(rect).size(200.0, 200.0), Theme::raven_dark());
    still.set_viewport(Size::new(800.0, 600.0), 1.0);
    still.set_reduced_motion(true);
    settle(&mut still);
    assert_eq!(still.next_wake(), None, "reduced motion asks for no frames");
    assert!(quads(&still).len() > 4, "and the dashes are still there");

    let off = ui(Marquee::rect(rect).animated(false).size(200.0, 200.0));
    assert_eq!(off.next_wake(), None);
}

#[test]
fn a_marquee_draws_a_rectangle_a_path_or_segments() {
    let rect = ui(Marquee::rect(Rect::new(20.0, 20.0, 80.0, 40.0)).animated(false).size(200.0, 200.0));
    let lines = quads(&rect);
    assert!(
        lines.iter().any(|r| near(r.width(), 80.0) && r.y() == 20.0 && r.height() == 1.0),
        "top edge: {lines:?}"
    );
    assert_eq!(paths(&rect), 0, "straight edges stay sharp quads");

    let triangle = [Point::new(10.0, 10.0), Point::new(90.0, 10.0), Point::new(50.0, 80.0)];
    let path = ui(Marquee::path(triangle).animated(false).size(200.0, 200.0));
    assert!(paths(&path) > 0, "slanted edges go in a path");

    let loose = ui(Marquee::segments([
        (Point::new(10.0, 10.0), Point::new(50.0, 10.0)),
        (Point::new(70.0, 70.0), Point::new(70.0, 90.0)),
    ])
    .animated(false)
    .size(200.0, 200.0));
    let lines = quads(&loose);
    assert!(lines.iter().any(|r| near(r.height(), 20.0) && r.x() == 70.0), "{lines:?}");
    assert!(!lines.iter().any(|r| near(r.y(), 40.0)), "nothing joins the segments");
}

#[test]
fn a_marquee_follows_a_view_and_takes_no_input() {
    let view = State::new(ZoomView::at(2.0).centered_on(Point::new(0.5, 0.5)));
    let clicks = State::new(0);
    let counted = clicks.clone();
    let mut ui = ui(ZStack::new((
        Button::new("Under").on_click(move || counted.update(|c| *c += 1)),
        Marquee::rect(Rect::new(0.0, 0.0, 50.0, 50.0))
            .animated(false)
            .space(ContentSpace::View(view.binding(), Size::new(100.0, 100.0)))
            .size(200.0, 200.0),
    )));
    assert!(quads(&ui).iter().any(|r| near(r.width(), 100.0)), "twice the size");
    view.set(ZoomView::at(1.0));
    settle(&mut ui);
    assert!(quads(&ui).iter().any(|r| near(r.width(), 50.0)));
    let at = Point::new(10.0, 10.0);
    down(&mut ui, at);
    up(&mut ui, at);
    assert_eq!(clicks.get(), 1);
    assert_eq!(ui.cursor(), CursorIcon::Pointer, "the button under it still answers");
}

#[test]
fn a_marquee_has_a_name() {
    let mut ui = ui(Marquee::rect(Rect::new(0.0, 0.0, 50.0, 50.0)).size(100.0, 100.0));
    assert_eq!(node(&mut ui, Role::Image).name.as_deref(), Some("Selection"));
}

// -- TransformHandles --------------------------------------------------------------------------

fn boxed(rect: Rect) -> State<BoxTransform> {
    State::new(BoxTransform::new(rect))
}

fn close(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() < 0.1 && (a.y - b.y).abs() < 0.1
}

const BOX: Rect = Rect::new(100.0, 100.0, 200.0, 100.0);

#[test]
fn a_transform_knows_its_geometry() {
    let t = BoxTransform::new(Rect::new(0.0, 0.0, 100.0, 50.0)).rotated(90.0);
    // A quarter turn clockwise around the middle (50, 25).
    assert!(close(t.to_world(Point::ZERO), Point::new(75.0, -25.0)));
    assert!(close(t.handle(BoxHandle::BottomRight), Point::new(25.0, 75.0)));
    assert!(close(t.to_local(t.to_world(Point::new(10.0, 20.0))), Point::new(10.0, 20.0)));
    assert_eq!(BoxHandle::ALL.len(), 8);
}

#[test]
fn handles_resize_from_the_opposite_side() {
    let value = boxed(BOX);
    let mut ui = ui(TransformHandles::new(value.binding()).keep_proportions(false).size(600.0, 400.0));
    // The right side grows and the left stays.
    drag(&mut ui, Point::new(300.0, 150.0), Point::new(340.0, 170.0));
    assert_eq!(value.get().rect, Rect::new(100.0, 100.0, 240.0, 100.0));
    // The top left corner moves both, and the bottom right stays.
    drag(&mut ui, Point::new(100.0, 100.0), Point::new(80.0, 90.0));
    assert_eq!(value.get().rect, Rect::new(80.0, 90.0, 260.0, 110.0));
}

#[test]
fn corners_keep_proportions_until_shift() {
    let value = boxed(BOX);
    let mut ui = ui(TransformHandles::new(value.binding()).size(600.0, 400.0));
    drag(&mut ui, Point::new(300.0, 200.0), Point::new(400.0, 210.0));
    let rect = value.get().rect;
    assert_eq!((rect.x(), rect.y()), (100.0, 100.0), "the opposite corner stays");
    assert!((rect.width() / rect.height() - 2.0).abs() < 0.01, "{rect:?}");
    assert!(near(rect.width(), 300.0));

    value.set(BoxTransform::new(BOX));
    settle(&mut ui);
    ui.handle_event(&Event::KeyDown { key: Key::Character("x".into()), modifiers: shift() });
    drag(&mut ui, Point::new(300.0, 200.0), Point::new(400.0, 210.0));
    assert_eq!(value.get().rect, Rect::new(100.0, 100.0, 300.0, 110.0), "Shift lets go");
}

#[test]
fn alt_resizes_around_the_pivot() {
    let value = boxed(BOX);
    let mut ui = ui(TransformHandles::new(value.binding()).keep_proportions(false).size(600.0, 400.0));
    ui.handle_event(&Event::KeyDown { key: Key::Character("x".into()), modifiers: alt() });
    drag(&mut ui, Point::new(300.0, 150.0), Point::new(320.0, 150.0));
    assert_eq!(value.get().rect, Rect::new(80.0, 100.0, 240.0, 100.0), "both sides move");
}

#[test]
fn inside_moves_and_the_knob_turns() {
    let value = boxed(BOX);
    let commits = State::new(0);
    let counted = commits.clone();
    let mut ui = ui(TransformHandles::new(value.binding())
        .on_commit(move |_| counted.update(|c| *c += 1))
        .size(600.0, 400.0));
    drag(&mut ui, Point::new(150.0, 130.0), Point::new(170.0, 120.0));
    assert_eq!(value.get().rect, Rect::new(120.0, 90.0, 200.0, 100.0));
    assert_eq!(commits.get(), 1, "one step to undo");

    // From above the middle, 24 pixels over the top side, to the right of the middle.
    let t = BoxTransform::new(BOX);
    value.set(t);
    settle(&mut ui);
    let middle = t.pivot_point();
    drag(&mut ui, Point::new(200.0, 76.0), Point::new(middle.x + 74.0, middle.y));
    assert!((value.get().angle - 90.0).abs() < 0.5, "a quarter turn: {:?}", value.get());
    assert_eq!(value.get().rect, BOX, "turning does not resize");

    // Shift holds it to steps.
    value.set(t);
    settle(&mut ui);
    ui.handle_event(&Event::KeyDown { key: Key::Character("x".into()), modifiers: shift() });
    drag(&mut ui, Point::new(200.0, 76.0), Point::new(middle.x + 20.0, middle.y - 74.0));
    assert_eq!(value.get().angle, 15.0);
}

#[test]
fn a_turned_box_resizes_along_its_own_axes() {
    let t = BoxTransform::new(BOX).rotated(90.0);
    let value = State::new(t);
    let mut ui = ui(TransformHandles::new(value.binding()).keep_proportions(false).size(600.0, 400.0));
    let right = t.handle(BoxHandle::Right);
    let left = t.handle(BoxHandle::Left);
    // Turned a quarter, the right side faces down.
    drag(&mut ui, right, Point::new(right.x, right.y + 30.0));
    let after = value.get();
    assert!(near(after.rect.width(), 230.0), "{after:?}");
    assert!(close(after.handle(BoxHandle::Left), left), "the opposite side stays on screen");
}

#[test]
fn the_pivot_moves_without_moving_the_box() {
    let t = BoxTransform::new(BOX).rotated(30.0);
    let value = State::new(t);
    let mut ui = ui(TransformHandles::new(value.binding()).size(600.0, 400.0));
    let before = t.corners();
    let from = t.pivot_point();
    drag(&mut ui, from, Point::new(from.x + 30.0, from.y + 10.0));
    let after = value.get();
    assert!(close(after.pivot_point(), Point::new(from.x + 30.0, from.y + 10.0)));
    for (a, b) in after.corners().into_iter().zip(before) {
        assert!(close(a, b), "the box stays: {a:?} {b:?}");
    }
    // A double click on it puts it back in the middle, again without moving the box.
    hover(&mut ui, after.pivot_point());
    ui.handle_event(&Event::DoubleClick { position: after.pivot_point() });
    settle(&mut ui);
    let back = value.get();
    assert!((back.pivot.x - 0.5).abs() < 0.001 && (back.pivot.y - 0.5).abs() < 0.001, "{back:?}");
    for (a, b) in back.corners().into_iter().zip(before) {
        assert!(close(a, b));
    }
}

#[test]
fn the_cursor_says_what_a_press_will_do() {
    let value = boxed(BOX);
    let mut ui = ui(TransformHandles::new(value.binding()).size(600.0, 400.0));
    hover(&mut ui, Point::new(300.0, 150.0));
    assert_eq!(ui.cursor(), CursorIcon::ColResize);
    hover(&mut ui, Point::new(200.0, 100.0));
    assert_eq!(ui.cursor(), CursorIcon::RowResize);
    hover(&mut ui, Point::new(100.0, 100.0));
    assert_eq!(ui.cursor(), CursorIcon::Pointer);
    hover(&mut ui, Point::new(500.0, 350.0));
    assert_eq!(ui.cursor(), CursorIcon::Default, "nothing to do out there");
    // A quarter turn swaps the two sides.
    value.set(BoxTransform::new(BOX).rotated(90.0));
    settle(&mut ui);
    let right = value.get().handle(BoxHandle::Right);
    hover(&mut ui, right);
    assert_eq!(ui.cursor(), CursorIcon::RowResize);
}

#[test]
fn the_keyboard_moves_resizes_and_turns() {
    let value = boxed(BOX);
    let commits = State::new(0);
    let counted = commits.clone();
    let mut ui = ui(TransformHandles::new(value.binding())
        .on_commit(move |_| counted.update(|c| *c += 1))
        .size(600.0, 400.0));
    press(&mut ui, Key::Tab, Modifiers::default());
    press(&mut ui, Key::ArrowRight, Modifiers::default());
    assert_eq!(value.get().rect.x(), 101.0);
    press(&mut ui, Key::ArrowDown, shift());
    assert_eq!(value.get().rect.y(), 110.0);
    press(&mut ui, Key::ArrowRight, alt());
    assert_eq!(value.get().rect, Rect::new(101.0, 110.0, 201.0, 100.0));
    press(&mut ui, Key::ArrowUp, alt());
    assert_eq!(value.get().rect, Rect::new(101.0, 110.0, 201.0, 99.0));
    press(&mut ui, Key::Character("]".into()), Modifiers::default());
    assert_eq!(value.get().angle, 1.0);
    press(&mut ui, Key::Character("[".into()), shift());
    assert_eq!(value.get().angle, -14.0);
    assert_eq!(commits.get(), 6);
    let group = node(&mut ui, Role::Group);
    assert_eq!(group.name.as_deref(), Some("Transform box"));
    assert!(group.value.is_some_and(|v| v.contains("201 × 99") && v.contains("-14")));
}

#[test]
fn escape_puts_a_dragged_box_back() {
    let value = boxed(BOX);
    let mut ui = ui(TransformHandles::new(value.binding()).size(600.0, 400.0));
    down(&mut ui, Point::new(150.0, 130.0));
    drag_to(&mut ui, Point::new(250.0, 230.0));
    assert_ne!(value.get().rect, BOX);
    press(&mut ui, Key::Escape, Modifiers::default());
    assert_eq!(value.get().rect, BOX);
    drag_to(&mut ui, Point::new(10.0, 10.0));
    assert_eq!(value.get().rect, BOX);
    up(&mut ui, Point::new(10.0, 10.0));
}

#[test]
fn a_confined_box_stays_in_the_content() {
    let value = boxed(BOX);
    let mut ui = ui(TransformHandles::new(value.binding())
        .confined(true)
        .keep_proportions(false)
        .rotatable(false)
        .pivot_handle(false)
        .size(400.0, 300.0));
    drag(&mut ui, Point::new(150.0, 130.0), Point::new(900.0, 130.0));
    assert_eq!(value.get().rect.max_x(), 400.0, "moving stops at the edge");
    // A corner past one edge still follows along the other.
    value.set(BoxTransform::new(BOX));
    settle(&mut ui);
    drag(&mut ui, Point::new(300.0, 200.0), Point::new(900.0, 250.0));
    let rect = value.get().rect;
    assert!(near(rect.max_x(), 400.0) && near(rect.max_y(), 250.0), "{rect:?}");
}

#[test]
fn a_box_has_a_least_size() {
    let value = boxed(BOX);
    let mut ui =
        ui(TransformHandles::new(value.binding()).keep_proportions(false).min_size(30.0).size(600.0, 400.0));
    drag(&mut ui, Point::new(300.0, 150.0), Point::new(10.0, 150.0));
    assert_eq!(value.get().rect, Rect::new(100.0, 100.0, 30.0, 100.0), "stops short and never flips");
}

#[test]
fn handles_follow_a_view_in_content_units() {
    let view = State::new(ZoomView::at(2.0));
    let content = Size::new(200.0, 200.0);
    let value = boxed(Rect::new(50.0, 50.0, 100.0, 100.0));
    let mut ui = ui(TransformHandles::new(value.binding())
        .keep_proportions(false)
        .space(ContentSpace::View(view.binding(), content))
        .size(400.0, 400.0));
    // At twice the size in a box of 400, a unit is two pixels from the corner.
    drag(&mut ui, Point::new(300.0, 200.0), Point::new(340.0, 200.0));
    assert_eq!(value.get().rect, Rect::new(50.0, 50.0, 120.0, 100.0), "40 pixels are 20 units");
}

#[test]
fn a_drag_of_handles_costs_no_builds_when_nobody_reads_it() {
    let value = boxed(BOX);
    let mut ui = ui(TransformHandles::new(value.binding()).size(600.0, 400.0));
    down(&mut ui, Point::new(150.0, 130.0));
    settle(&mut ui);
    let before = ui.stats().builds;
    for i in 0..5 {
        ui.set_time(f64::from(i + 1));
        drag_to(&mut ui, Point::new(160.0 + i as f32 * 10.0, 130.0));
    }
    assert_eq!(ui.stats().builds, before, "a drag only repaints");
    assert_eq!(value.get().rect.x(), 150.0);
    assert!(quads(&ui).iter().any(|r| near(r.x(), 150.0) && near(r.width(), 200.0)), "and the box moved");
    up(&mut ui, Point::new(200.0, 130.0));
}

#[test]
fn a_disabled_box_takes_nothing() {
    let value = boxed(BOX);
    let mut ui = ui(TransformHandles::new(value.binding()).disabled(true).size(600.0, 400.0));
    drag(&mut ui, Point::new(150.0, 130.0), Point::new(170.0, 130.0));
    assert_eq!(value.get().rect, BOX);
}

// -- Protractor --------------------------------------------------------------------------------

#[test]
fn a_protractor_follows_a_drag_from_anywhere() {
    let angle = State::new(5.0_f32);
    let commits = State::new(Vec::new());
    let told = commits.clone();
    let mut ui = ui(Protractor::new(angle.binding())
        .on_commit(move |a| told.update(|c: &mut Vec<f32>| c.push(a)))
        .width(278.0));
    // 278 wide with 14 of margin each side is 250 pixels for 90 degrees.
    let per_degree = 250.0 / 90.0;
    down(&mut ui, Point::new(30.0, 20.0));
    drag_to(&mut ui, Point::new(30.0 + per_degree * 10.0, 20.0));
    assert!((angle.get() - 15.0).abs() < 0.11, "relative to where it began: {}", angle.get());
    assert!(commits.get().is_empty());
    up(&mut ui, Point::new(30.0 + per_degree * 10.0, 20.0));
    assert_eq!(commits.get().len(), 1, "one step to undo");
    // It stops at the end of the range.
    drag(&mut ui, Point::new(30.0, 20.0), Point::new(780.0, 20.0));
    assert_eq!(angle.get(), 45.0);
    hover(&mut ui, Point::new(30.0, 20.0));
    assert_eq!(ui.cursor(), CursorIcon::ColResize);
}

#[test]
fn a_double_click_zeroes_a_protractor() {
    let angle = State::new(12.5_f32);
    let mut ui = ui(Protractor::new(angle.binding()));
    ui.handle_event(&Event::DoubleClick { position: Point::new(30.0, 20.0) });
    settle(&mut ui);
    assert_eq!(angle.get(), 0.0);
    assert!(angle.get().is_sign_positive());
}

#[test]
fn a_protractor_works_from_the_keyboard_and_says_its_value() {
    let angle = State::new(0.0_f32);
    let mut ui = ui(Protractor::new(angle.binding()).range(-10.0, 20.0));
    press(&mut ui, Key::Tab, Modifiers::default());
    press(&mut ui, Key::ArrowRight, Modifiers::default());
    assert!((angle.get() - 0.1).abs() < 0.001);
    press(&mut ui, Key::ArrowLeft, shift());
    assert!((angle.get() + 0.9).abs() < 0.001);
    let slider = node(&mut ui, Role::Slider);
    assert_eq!(slider.name.as_deref(), Some("Angle"));
    assert_eq!(slider.value.as_deref(), Some("-0.9°"));
    press(&mut ui, Key::End, Modifiers::default());
    assert_eq!(angle.get(), 20.0);
    press(&mut ui, Key::Home, Modifiers::default());
    assert_eq!(angle.get(), -10.0);
    press(&mut ui, Key::Delete, Modifiers::default());
    assert_eq!(angle.get(), 0.0);
    assert_eq!(node(&mut ui, Role::Slider).value.as_deref(), Some("0.0°"), "no sign, and never -0.0");
}

#[test]
fn a_disabled_protractor_stays_put() {
    let angle = State::new(3.0_f32);
    let mut ui = ui(Protractor::new(angle.binding()).disabled(true));
    drag(&mut ui, Point::new(30.0, 20.0), Point::new(130.0, 20.0));
    assert_eq!(angle.get(), 3.0);
    assert!(paths(&ui) > 0, "it still shows the angle");
}

// -- CropOverlay -------------------------------------------------------------------------------

const CROP: Rect = Rect::new(100.0, 100.0, 200.0, 100.0);

fn crop_ui(area: &State<CropArea>, tune: impl FnOnce(CropOverlay) -> CropOverlay) -> Ui {
    ui(tune(CropOverlay::new(area.binding())).size(400.0, 300.0))
}

fn veil_holes(ui: &Ui) -> usize {
    ui.scene()
        .primitives()
        .iter()
        .filter(|p| matches!(p, Primitive::Path(path) if path.rule == ravenrs_core::FillRule::EvenOdd))
        .count()
}

#[test]
fn a_crop_veils_outside_with_thirds_inside() {
    let area = State::new(CropArea::new(CROP));
    let ui = crop_ui(&area, |c| c);
    assert_eq!(veil_holes(&ui), 1, "what is out of the frame goes dark");
    let lines = quads(&ui);
    assert!(
        lines.iter().any(|r| near(r.x(), 167.0) && near(r.height(), 100.0)),
        "thirds of the crop: {lines:?}"
    );
    let off = crop_ui(&area, |c| c.guide(None));
    assert!(!quads(&off).iter().any(|r| near(r.x(), 167.0) && near(r.height(), 100.0)));
}

#[test]
fn a_crop_resizes_moves_and_stays_inside() {
    let area = State::new(CropArea::new(CROP));
    let mut ui = crop_ui(&area, |c| c);
    drag(&mut ui, Point::new(300.0, 200.0), Point::new(350.0, 220.0));
    assert_eq!(area.get().rect, Rect::new(100.0, 100.0, 250.0, 120.0), "free proportions by default");
    drag(&mut ui, Point::new(200.0, 150.0), Point::new(900.0, 150.0));
    assert_eq!(area.get().rect.max_x(), 400.0, "moving stops at the edge of the content");
    drag(&mut ui, Point::new(150.0, 100.0), Point::new(150.0, -50.0));
    assert_eq!(area.get().rect.y(), 0.0, "and so does a handle");
}

#[test]
fn a_crop_holds_its_proportion() {
    let area = State::new(CropArea::new(CROP));
    let mut ui = crop_ui(&area, |c| c.aspect(Some(2.0)));
    drag(&mut ui, Point::new(300.0, 150.0), Point::new(340.0, 150.0));
    let rect = area.get().rect;
    assert!((rect.width() / rect.height() - 2.0).abs() < 0.01, "a side moves both: {rect:?}");
    assert!(near(rect.width(), 240.0));
    // Past the edge it stops with the proportion intact.
    drag(&mut ui, Point::new(rect.max_x(), rect.max_y()), Point::new(900.0, 900.0));
    let rect = area.get().rect;
    assert!(rect.max_x() <= 400.01 && rect.max_y() <= 300.01, "{rect:?}");
    assert!((rect.width() / rect.height() - 2.0).abs() < 0.01, "{rect:?}");
}

#[test]
fn a_new_proportion_cuts_the_crop_down() {
    let area = State::new(CropArea::new(CROP));
    let ui = crop_ui(&area, |c| c.aspect(Some(1.0)));
    drop(ui);
    let rect = area.get().rect;
    assert_eq!(rect.width(), rect.height());
    assert_eq!(rect, Rect::new(150.0, 100.0, 100.0, 100.0), "around its middle");
}

#[test]
fn a_drag_outside_turns_the_crop_and_shows_a_fine_grid() {
    let area = State::new(CropArea::new(Rect::new(150.0, 125.0, 100.0, 50.0)));
    let mut ui = crop_ui(&area, |c| c);
    let middle = Point::new(200.0, 150.0);
    down(&mut ui, Point::new(middle.x + 150.0, middle.y));
    ui.set_time(1.0);
    drag_to(&mut ui, Point::new(middle.x + 140.0, middle.y + 40.0));
    let angle = area.get().angle;
    assert!(angle > 10.0 && angle < 20.0, "turned clockwise: {angle}");
    assert_eq!(area.get().rect, Rect::new(150.0, 125.0, 100.0, 50.0), "there is room to turn");
    // Slanted lines all go in one path while it turns, and there are more of them than thirds.
    let outlines: usize = ui
        .scene()
        .primitives()
        .iter()
        .map(|p| match p {
            Primitive::Path(path) => {
                path.elements.iter().filter(|e| matches!(e, ravenrs_core::PathElement::Close)).count()
            }
            _ => 0,
        })
        .max()
        .unwrap();
    assert!(outlines >= 14, "seven lines each way: {outlines}");
    up(&mut ui, Point::new(middle.x + 140.0, middle.y + 40.0));
    assert_eq!(area.get().angle, angle);
}

#[test]
fn turning_makes_a_tight_crop_smaller_and_the_limit_holds() {
    let whole = Rect::new(0.0, 0.0, 400.0, 300.0);
    let area = State::new(CropArea::new(whole));
    let mut ui = crop_ui(&area, |c| c.angle_limit(10.0));
    // No outside to drag from: the keys turn it, and the frame must shrink to stay in the picture.
    press(&mut ui, Key::Tab, Modifiers::default());
    press(&mut ui, Key::Character("]".into()), shift());
    let turned = area.get();
    assert_eq!(turned.angle, 10.0, "held at the limit");
    assert!(turned.rect.width() < 400.0, "{turned:?}");
    for corner in turned.corners() {
        assert!(corner.x >= -0.1 && corner.x <= 400.1 && corner.y >= -0.1 && corner.y <= 300.1, "{corner:?}");
    }
}

#[test]
fn an_angle_from_a_protractor_keeps_the_crop_in_the_picture() {
    let area = State::new(CropArea::new(Rect::new(0.0, 0.0, 400.0, 300.0)));
    let angle = area.binding().map(|c| c.angle, |c, a| c.angle = a);
    let mut ui =
        ui(VStack::new((CropOverlay::new(area.binding()).size(400.0, 300.0), Protractor::new(angle))));
    area.update(|a| a.angle = 5.0);
    settle(&mut ui);
    let turned = area.get();
    assert_eq!(turned.angle, 5.0);
    for corner in turned.corners() {
        assert!(corner.x >= -0.1 && corner.x <= 400.1 && corner.y >= -0.1 && corner.y <= 300.1, "{corner:?}");
    }
}

#[test]
fn a_crop_works_from_the_keyboard_and_commits_steps() {
    let area = State::new(CropArea::new(CROP));
    let seen = State::new(Vec::new());
    let told = seen.clone();
    let mut ui =
        crop_ui(&area, move |c| c.on_commit(move |a| told.update(|s: &mut Vec<CropArea>| s.push(a))));
    press(&mut ui, Key::Tab, Modifiers::default());
    press(&mut ui, Key::ArrowLeft, shift());
    assert_eq!(area.get().rect.x(), 90.0);
    press(&mut ui, Key::ArrowRight, alt());
    assert_eq!(area.get().rect.width(), 201.0);
    press(&mut ui, Key::Character("]".into()), Modifiers::default());
    assert_eq!(area.get().angle, 1.0);
    assert_eq!(seen.get().len(), 3);
    let group = node(&mut ui, Role::Group);
    assert_eq!(group.name.as_deref(), Some("Crop area"));
    assert!(group.value.is_some_and(|v| v.contains("+1.0°")));
}

#[test]
fn a_crop_over_a_fitted_picture_speaks_picture_units() {
    let area = State::new(CropArea::new(Rect::new(0.0, 0.0, 1000.0, 500.0)));
    let mut ui = ui(CropOverlay::new(area.binding())
        .space(ContentSpace::Fit(Size::new(2000.0, 1000.0)))
        .size(400.0, 300.0));
    // 2000x1000 at a fifth, centered: it starts 50 pixels down.
    drag(&mut ui, Point::new(200.0, 100.0), Point::new(220.0, 100.0));
    assert_eq!(area.get().rect.width(), 1100.0, "20 pixels are 100 units");
}

// -- Eyedropper --------------------------------------------------------------------------------

fn dropper_screen(state: &EyedropperState) -> Ui {
    ui(VStack::new((
        Eyedropper::new(state),
        EyedropperArea::new(state, |at| Some(Color::rgb(at.x / 100.0, 0.0, 0.0))).size(200.0, 100.0),
    )))
}

#[test]
fn an_armed_eyedropper_takes_a_color_and_disarms() {
    let picked = State::new(None::<Color>);
    let told = picked.clone();
    let state = EyedropperState::new().on_pick(move |c| told.set(Some(c)));
    let mut ui = dropper_screen(&state);
    let button = node(&mut ui, Role::Button);
    assert_eq!(button.name.as_deref(), Some("Pick a color"));
    let center = Point::new(button.bounds.x() + 4.0, button.bounds.y() + 4.0);

    // Not armed: the area does nothing.
    let below = button.bounds.max_y() + 50.0;
    drag(&mut ui, Point::new(50.0, below), Point::new(50.0, below));
    assert_eq!(picked.get(), None);

    down(&mut ui, center);
    up(&mut ui, center);
    assert!(state.is_armed());
    assert!(node(&mut ui, Role::Button).toggled.is_some(), "the button says it is on");
    hover(&mut ui, Point::new(50.0, below));
    assert_eq!(ui.cursor(), CursorIcon::Pointer, "the cursor changes as far as it can");

    drag(&mut ui, Point::new(50.0, below), Point::new(50.0, below));
    assert_eq!(picked.get(), Some(Color::rgb(0.5, 0.0, 0.0)));
    assert_eq!(state.picked(), picked.get());
    assert!(!state.is_armed(), "one color, then back to normal");
}

#[test]
fn escape_disarms_wherever_the_focus_is() {
    let state = EyedropperState::new();
    let mut ui = dropper_screen(&state);
    state.set_armed(true);
    settle(&mut ui);
    press(&mut ui, Key::Escape, Modifiers::default());
    assert!(!state.is_armed());
}

#[test]
fn the_keyboard_arms_it_too() {
    let state = EyedropperState::new();
    let mut ui = dropper_screen(&state);
    press(&mut ui, Key::Tab, Modifiers::default());
    press(&mut ui, Key::Enter, Modifiers::default());
    assert!(state.is_armed());
    press(&mut ui, Key::Space, Modifiers::default());
    assert!(!state.is_armed());
}

#[test]
fn whoever_uses_it_can_tell_the_color_directly() {
    let state = EyedropperState::new();
    assert!(!state.pick(Color::WHITE), "not while disarmed");
    assert_eq!(state.picked(), None);
    state.set_armed(true);
    assert!(state.pick(Color::WHITE));
    assert_eq!(state.picked(), Some(Color::WHITE));
    assert!(!state.is_armed());

    let repeating = EyedropperState::new().stay_armed(true);
    repeating.set_armed(true);
    assert!(repeating.pick(Color::WHITE));
    assert!(repeating.is_armed());
}

#[test]
fn a_point_out_of_the_picture_picks_nothing() {
    let state = EyedropperState::new();
    let mut ui = ui(EyedropperArea::new(&state, |_| Some(Color::WHITE))
        .space(ContentSpace::Fit(Size::new(100.0, 100.0)))
        .size(300.0, 100.0));
    state.set_armed(true);
    settle(&mut ui);
    drag(&mut ui, Point::new(10.0, 50.0), Point::new(10.0, 50.0));
    assert_eq!(state.picked(), None, "beside the fitted picture");
    assert!(state.is_armed());
    drag(&mut ui, Point::new(150.0, 50.0), Point::new(150.0, 50.0));
    assert_eq!(state.picked(), Some(Color::WHITE));
}

// -- CompareView -------------------------------------------------------------------------------

fn flat(r: f32) -> ImageData {
    ImageData::from_fn(100, 100, |_, _| Color::rgb(r, r, r)).unwrap()
}

fn shown_images(ui: &Ui) -> Vec<(Rect, [f32; 4], f32)> {
    ui.scene()
        .primitives()
        .iter()
        .filter_map(|p| match p {
            Primitive::Image(q) => Some((q.rect, q.uv, f32::from(q.image.pixels()[0]) / 255.0)),
            _ => None,
        })
        .collect()
}

#[test]
fn side_by_side_shows_both_fitted_in_their_half() {
    let ui = ui(CompareView::new(flat(0.2), flat(0.8)).size(402.0, 100.0));
    let images = shown_images(&ui);
    assert_eq!(images.len(), 2);
    assert_eq!(images[0].0, Rect::new(50.0, 0.0, 100.0, 100.0), "centered in the left half");
    assert_eq!(images[1].0, Rect::new(252.0, 0.0, 100.0, 100.0), "centered in the right half");
    assert!(images[0].2 < 0.5 && images[1].2 > 0.5, "each in its place");
}

#[test]
fn the_divider_shows_part_of_each_through_uv() {
    let share = State::new(0.25_f32);
    let mut ui = ui(CompareView::new(flat(0.2), flat(0.8))
        .mode(CompareMode::Divider)
        .divider(share.binding())
        .size(400.0, 400.0));
    let images = shown_images(&ui);
    assert_eq!(images[0].0, Rect::new(0.0, 0.0, 100.0, 400.0));
    assert_eq!(images[0].1, [0.0, 0.0, 0.25, 1.0], "the first from its left edge");
    assert_eq!(images[1].0, Rect::new(100.0, 0.0, 300.0, 400.0));
    assert_eq!(images[1].1, [0.25, 0.0, 1.0, 1.0], "the second, the same picture position");

    // A drag from anywhere puts it there.
    down(&mut ui, Point::new(200.0, 50.0));
    assert_eq!(share.get(), 0.5);
    drag_to(&mut ui, Point::new(300.0, 80.0));
    assert_eq!(share.get(), 0.75);
    up(&mut ui, Point::new(300.0, 80.0));
    drag(&mut ui, Point::new(100.0, 50.0), Point::new(900.0, 50.0));
    assert_eq!(share.get(), 1.0, "and it stops at the ends");
    hover(&mut ui, Point::new(100.0, 50.0));
    assert_eq!(ui.cursor(), CursorIcon::ColResize);
    ui.handle_event(&Event::DoubleClick { position: Point::new(100.0, 50.0) });
    settle(&mut ui);
    assert_eq!(share.get(), 0.5, "a double click goes to the middle");
}

#[test]
fn the_divider_answers_the_keys_and_keeps_its_own_place() {
    let mut ui = ui(CompareView::new(flat(0.2), flat(0.8)).mode(CompareMode::Divider).size(400.0, 400.0));
    assert_eq!(shown_images(&ui)[0].0.width(), 200.0, "starts in the middle");
    press(&mut ui, Key::Tab, Modifiers::default());
    press(&mut ui, Key::ArrowRight, shift());
    assert!(near(shown_images(&ui)[0].0.width(), 240.0));
    press(&mut ui, Key::ArrowLeft, Modifiers::default());
    assert!(near(shown_images(&ui)[0].0.width(), 236.0));
    let slider = node(&mut ui, Role::Slider);
    assert_eq!(slider.name.as_deref(), Some("Comparison"));
    assert_eq!(slider.value.as_deref(), Some("59%"));
    press(&mut ui, Key::Home, Modifiers::default());
    assert_eq!(shown_images(&ui).len(), 1, "all of the second");
    press(&mut ui, Key::End, Modifiers::default());
    assert_eq!(shown_images(&ui).len(), 1, "all of the first");
}

#[test]
fn a_divider_drag_costs_no_builds_when_nobody_reads_it() {
    let mut ui = ui(CompareView::new(flat(0.2), flat(0.8)).mode(CompareMode::Divider).size(400.0, 400.0));
    down(&mut ui, Point::new(100.0, 50.0));
    settle(&mut ui);
    let before = ui.stats().builds;
    for i in 0..5 {
        ui.set_time(f64::from(i + 1));
        drag_to(&mut ui, Point::new(120.0 + 20.0 * i as f32, 50.0));
    }
    assert_eq!(ui.stats().builds, before, "a drag only repaints");
    assert!(near(shown_images(&ui)[0].0.width(), 200.0));
    up(&mut ui, Point::new(200.0, 50.0));
}

#[test]
fn a_chosen_side_follows_clicks_and_keys_and_is_not_only_a_color() {
    let chosen = State::new(CompareSide::First);
    let mut ui = ui(CompareView::new(flat(0.2), flat(0.8)).chosen(chosen.binding()).size(402.0, 100.0));
    assert_eq!(node(&mut ui, Role::Group).value.as_deref(), Some("Before"));
    let checks_before = glyphs(&ui);
    drag(&mut ui, Point::new(300.0, 50.0), Point::new(300.0, 50.0));
    assert_eq!(chosen.get(), CompareSide::Second);
    assert_eq!(node(&mut ui, Role::Group).value.as_deref(), Some("After"));
    assert_eq!(glyphs(&ui), checks_before, "the check moved with it");
    press(&mut ui, Key::ArrowLeft, Modifiers::default());
    assert_eq!(chosen.get(), CompareSide::First);
    press(&mut ui, Key::ArrowRight, Modifiers::default());
    assert_eq!(chosen.get(), CompareSide::Second);
}

fn glyphs(ui: &Ui) -> usize {
    ui.scene().primitives().iter().filter(|p| matches!(p, Primitive::Glyphs(_))).count()
}

#[test]
fn captions_can_change_or_go() {
    let plain = ui(CompareView::new(flat(0.2), flat(0.8)).no_captions().size(402.0, 100.0));
    assert_eq!(glyphs(&plain), 0);
    let named = ui(CompareView::new(flat(0.2), flat(0.8)).captions("Mine", "Theirs").size(402.0, 100.0));
    assert_eq!(glyphs(&named), 2);
}

#[test]
fn a_picture_of_other_proportions_is_fitted_across_the_divider() {
    let ui = ui(CompareView::new(picture(), flat(0.8))
        .mode(CompareMode::Divider)
        .no_captions()
        .size(400.0, 400.0));
    // 100x50 fills the width and is centered in the height.
    let first = shown_images(&ui)[0];
    assert_eq!(first.0, Rect::new(0.0, 100.0, 200.0, 200.0));
    assert_eq!(first.1, [0.0, 0.0, 0.5, 1.0]);
}

// -- ImageLightbox -----------------------------------------------------------------------------

fn pictures() -> Vec<LightboxItem> {
    vec![
        LightboxItem::new(flat(0.2)).caption("First picture"),
        LightboxItem::new(flat(0.5)),
        LightboxItem::new(flat(0.8)).caption("Last picture"),
    ]
}

fn button_named(ui: &mut Ui, name: &str) -> ravenrs_core::AccessNode {
    let tree = ui.access_tree();
    tree.nodes.iter().find(|n| n.name.as_deref() == Some(name)).cloned().expect("a node with that name")
}

fn click_named(ui: &mut Ui, name: &str) {
    let found = button_named(ui, name);
    let at = found.bounds.center();
    down(ui, at);
    up(ui, at);
}

#[test]
fn a_lightbox_shows_only_while_it_holds_an_index() {
    let open = State::new(None::<usize>);
    let mut ui = ui(ImageLightbox::new(open.binding(), pictures()));
    assert!(shown_images(&ui).is_empty());
    open.set(Some(1));
    settle(&mut ui);
    let images = shown_images(&ui);
    assert_eq!(images.len(), 1);
    assert!(near(images[0].2, 0.5));
    assert!(near(images[0].0.height(), 600.0), "as large as the window allows: {images:?}");
    open.set(Some(9));
    settle(&mut ui);
    assert!(shown_images(&ui).is_empty(), "an index out of range shows nothing");
}

#[test]
fn a_lightbox_says_where_it_is_with_caption_and_counter() {
    let open = State::new(Some(0));
    let mut ui = ui(ImageLightbox::new(open.binding(), pictures()));
    let dialog = node(&mut ui, Role::Dialog);
    assert_eq!(dialog.name.as_deref(), Some("First picture"));
    assert_eq!(dialog.value.as_deref(), Some("1 of 3"));
    assert!(dialog.modal);
    open.set(Some(1));
    settle(&mut ui);
    let dialog = node(&mut ui, Role::Dialog);
    assert_eq!(dialog.name.as_deref(), Some("Picture viewer"), "no caption of its own");
    assert_eq!(dialog.value.as_deref(), Some("2 of 3"));
}

#[test]
fn the_arrows_go_through_the_pictures_and_stop_at_the_ends() {
    let open = State::new(Some(0));
    let mut ui = ui(ImageLightbox::new(open.binding(), pictures()));
    press(&mut ui, Key::ArrowLeft, Modifiers::default());
    assert_eq!(open.get(), Some(0), "nothing before the first");
    press(&mut ui, Key::ArrowRight, Modifiers::default());
    assert_eq!(open.get(), Some(1));
    click_named(&mut ui, "Next picture");
    assert_eq!(open.get(), Some(2));
    assert!(button_named(&mut ui, "Next picture").disabled, "the last has no next");
    press(&mut ui, Key::ArrowRight, Modifiers::default());
    assert_eq!(open.get(), Some(2));
    click_named(&mut ui, "Previous picture");
    assert_eq!(open.get(), Some(1));
    press(&mut ui, Key::Home, Modifiers::default());
    assert_eq!(open.get(), Some(0));
    press(&mut ui, Key::End, Modifiers::default());
    assert_eq!(open.get(), Some(2));
}

#[test]
fn a_lightbox_can_wrap() {
    let open = State::new(Some(2));
    let mut ui = ui(ImageLightbox::new(open.binding(), pictures()).wrap(true));
    press(&mut ui, Key::ArrowRight, Modifiers::default());
    assert_eq!(open.get(), Some(0));
    press(&mut ui, Key::ArrowLeft, Modifiers::default());
    assert_eq!(open.get(), Some(2));
}

#[test]
fn escape_and_the_x_close_it() {
    let open = State::new(Some(0));
    let mut ui = ui(ImageLightbox::new(open.binding(), pictures()));
    press(&mut ui, Key::Escape, Modifiers::default());
    assert_eq!(open.get(), None);
    open.set(Some(0));
    settle(&mut ui);
    click_named(&mut ui, "Close");
    assert_eq!(open.get(), None);
}

#[test]
fn a_lightbox_zooms_and_each_picture_starts_fitted() {
    let open = State::new(Some(0));
    let mut ui = ui(ImageLightbox::new(open.binding(), pictures()));
    let fitted = shown_images(&ui)[0].0.height();
    press(&mut ui, Key::Character("+".into()), Modifiers::default());
    press(&mut ui, Key::Character("+".into()), Modifiers::default());
    assert_ne!(shown_images(&ui)[0].1, [0.0, 0.0, 1.0, 1.0], "zoomed in, part of it shows");
    // Zoomed in, an arrow pans instead of leaving the picture.
    let shown = shown_images(&ui)[0].1;
    press(&mut ui, Key::ArrowRight, Modifiers::default());
    assert_eq!(open.get(), Some(0));
    assert_ne!(shown_images(&ui)[0].1, shown);
    press(&mut ui, Key::Character("0".into()), Modifiers::default());
    press(&mut ui, Key::ArrowRight, Modifiers::default());
    assert_eq!(open.get(), Some(1), "fitted again, it goes on to the next");
    assert_eq!(shown_images(&ui)[0].0.height(), fitted);
}

#[test]
fn the_zoom_of_a_picture_does_not_follow_to_the_next() {
    let open = State::new(Some(0));
    let mut ui = ui(ImageLightbox::new(open.binding(), pictures()));
    press(&mut ui, Key::Character("+".into()), Modifiers::default());
    open.set(Some(1));
    settle(&mut ui);
    assert_eq!(shown_images(&ui)[0].1, [0.0, 0.0, 1.0, 1.0]);
}

#[test]
fn a_lightbox_speaks_portuguese_with_labels() {
    let labels = Labels::pt_br();
    assert_eq!(labels.lightbox_counter(2, 7), "2 de 7");
    assert_eq!(labels.compare_first, "Antes");
}

// -- RulerGuides -------------------------------------------------------------------------------

/// A picture of 600 by 400 in a box of 300 by 200, half a pixel per unit, under a ruler of 18 at
/// the top and one at the left: the box starts at (18, 18).
fn rulers(guides: &State<Vec<RulerGuide>>, locked: bool) -> Ui {
    ui(RulerGuides::new(guides.binding())
        .locked(locked)
        .space(ContentSpace::Fit(Size::new(600.0, 400.0)))
        .size(300.0, 200.0))
}

#[test]
fn a_drag_from_the_top_ruler_makes_a_level_guide_where_it_is_let_go() {
    let guides = State::new(Vec::<RulerGuide>::new());
    let changes = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = changes.clone();
    let mut ui = ui(RulerGuides::new(guides.binding())
        .on_change(move |_| counted.set(counted.get() + 1))
        .space(ContentSpace::Fit(Size::new(600.0, 400.0)))
        .size(300.0, 200.0));
    settle(&mut ui);
    down(&mut ui, Point::new(100.0, 9.0));
    drag_to(&mut ui, Point::new(100.0, 60.0));
    drag_to(&mut ui, Point::new(100.0, 118.0));
    up(&mut ui, Point::new(100.0, 118.0));
    settle(&mut ui);
    assert_eq!(guides.get(), vec![RulerGuide::horizontal(200.0)], "100 pixels down is 200 units");
    assert_eq!(changes.get(), 1, "one step of history");
    // And one from the left ruler is upright.
    drag(&mut ui, Point::new(9.0, 100.0), Point::new(168.0, 100.0));
    settle(&mut ui);
    assert_eq!(guides.get()[1], RulerGuide::vertical(300.0));
    assert_eq!(node(&mut ui, Role::Group).value.as_deref(), Some("2 guides"));
}

#[test]
fn a_guide_moves_and_is_removed_when_let_go_over_the_ruler() {
    let guides = State::new(vec![RulerGuide::horizontal(200.0), RulerGuide::vertical(100.0)]);
    let mut ui = rulers(&guides, false);
    settle(&mut ui);
    drag(&mut ui, Point::new(200.0, 118.0), Point::new(200.0, 68.0));
    settle(&mut ui);
    assert_eq!(guides.get()[0], RulerGuide::horizontal(100.0), "moved up 50 pixels");
    // Back over the top ruler: it goes, and the other stays.
    drag(&mut ui, Point::new(200.0, 68.0), Point::new(200.0, 8.0));
    settle(&mut ui);
    assert_eq!(guides.get(), vec![RulerGuide::vertical(100.0)]);
    // A drag where there is no guide makes none.
    drag(&mut ui, Point::new(250.0, 150.0), Point::new(250.0, 190.0));
    settle(&mut ui);
    assert_eq!(guides.get().len(), 1);
}

#[test]
fn locked_guides_show_and_nothing_moves_makes_or_removes_them() {
    let guides = State::new(vec![RulerGuide::horizontal(200.0)]);
    let mut ui = rulers(&guides, true);
    settle(&mut ui);
    drag(&mut ui, Point::new(200.0, 118.0), Point::new(200.0, 8.0));
    drag(&mut ui, Point::new(100.0, 9.0), Point::new(100.0, 150.0));
    settle(&mut ui);
    assert_eq!(guides.get(), vec![RulerGuide::horizontal(200.0)]);
    assert!(
        quads(&ui).iter().any(|r| r.height() <= 2.0 && r.width() >= 299.0 && near(r.y(), 118.0)),
        "it shows"
    );
    assert_eq!(node(&mut ui, Role::Group).value.as_deref(), Some("1 guides, locked"));
}

#[test]
fn the_keys_move_and_remove_the_guide_last_taken_and_escape_puts_one_back() {
    let guides = State::new(vec![RulerGuide::vertical(100.0)]);
    let mut ui = rulers(&guides, false);
    settle(&mut ui);
    // Take it without moving it.
    down(&mut ui, Point::new(68.0, 100.0));
    up(&mut ui, Point::new(68.0, 100.0));
    settle(&mut ui);
    press(&mut ui, Key::ArrowRight, Modifiers::default());
    assert_eq!(guides.get()[0].at, 102.0, "a pixel is two units");
    press(&mut ui, Key::ArrowLeft, shift());
    assert_eq!(guides.get()[0].at, 82.0);
    // Escape during a drag puts it back.
    down(&mut ui, Point::new(59.0, 100.0));
    drag_to(&mut ui, Point::new(150.0, 100.0));
    press(&mut ui, Key::Escape, Modifiers::default());
    up(&mut ui, Point::new(150.0, 100.0));
    settle(&mut ui);
    assert_eq!(guides.get()[0].at, 82.0);
    press(&mut ui, Key::Delete, Modifiers::default());
    assert!(guides.get().is_empty());
}

#[test]
fn a_disabled_ruler_guides_moves_nothing_and_still_shows() {
    let guides = State::new(vec![RulerGuide::horizontal(200.0)]);
    let mut off = ui(RulerGuides::new(guides.binding())
        .disabled(true)
        .space(ContentSpace::Fit(Size::new(600.0, 400.0)))
        .size(300.0, 200.0));
    settle(&mut off);
    drag(&mut off, Point::new(100.0, 9.0), Point::new(100.0, 150.0));
    drag(&mut off, Point::new(200.0, 118.0), Point::new(200.0, 8.0));
    settle(&mut off);
    assert_eq!(guides.get(), vec![RulerGuide::horizontal(200.0)]);
    assert!(quads(&off).iter().any(|r| r.height() <= 2.0 && r.width() >= 299.0 && near(r.y(), 118.0)));
}

// -- GuideLines --------------------------------------------------------------------------------

fn guides_ui(lines: &State<Vec<GuideLine>>, max: usize) -> (Ui, State<u32>) {
    let changes = State::new(0_u32);
    let counted = changes.clone();
    let ui = ui(GuideLines::new(lines.binding())
        .max(max)
        .on_change(move |_| counted.update(|n| *n += 1))
        // At twice the size: a point of the picture is two on screen.
        .space(ContentSpace::Fit(Size::new(200.0, 150.0)))
        .size(400.0, 300.0));
    (ui, changes)
}

#[test]
fn a_drag_draws_a_guide_and_its_end_moves_it() {
    let lines = State::new(Vec::<GuideLine>::new());
    let (mut ui, changes) = guides_ui(&lines, 4);
    drag(&mut ui, Point::new(40.0, 20.0), Point::new(60.0, 260.0));
    assert_eq!(lines.get(), vec![GuideLine::new(Point::new(20.0, 10.0), Point::new(30.0, 130.0))]);
    assert_eq!(changes.get(), 1);
    // The end at (60, 260) on screen moves alone.
    drag(&mut ui, Point::new(60.0, 260.0), Point::new(40.0, 260.0));
    assert_eq!(lines.get(), vec![GuideLine::new(Point::new(20.0, 10.0), Point::new(20.0, 130.0))]);
    assert!(near(lines.get()[0].lean(), 0.0), "upright now: {}", lines.get()[0].lean());
    // The line between moves whole.
    drag(&mut ui, Point::new(40.0, 140.0), Point::new(80.0, 140.0));
    assert_eq!(lines.get(), vec![GuideLine::new(Point::new(40.0, 10.0), Point::new(40.0, 130.0))]);
    assert_eq!(changes.get(), 3);
}

#[test]
fn past_the_most_a_drag_draws_no_guide() {
    let lines = State::new(Vec::<GuideLine>::new());
    let (mut ui, changes) = guides_ui(&lines, 2);
    drag(&mut ui, Point::new(40.0, 20.0), Point::new(40.0, 260.0));
    drag(&mut ui, Point::new(20.0, 280.0), Point::new(380.0, 280.0));
    assert_eq!(lines.get().len(), 2);
    drag(&mut ui, Point::new(200.0, 20.0), Point::new(300.0, 200.0));
    assert_eq!((lines.get().len(), changes.get()), (2, 2), "the third is not drawn");
    assert_eq!(node(&mut ui, Role::Group).value.as_deref(), Some("2 of 2"));
}

#[test]
fn delete_removes_the_guide_chosen_and_nothing_without_one() {
    let lines = State::new(vec![
        GuideLine::new(Point::new(20.0, 10.0), Point::new(20.0, 130.0)),
        GuideLine::new(Point::new(10.0, 140.0), Point::new(190.0, 140.0)),
    ]);
    let (mut ui, changes) = guides_ui(&lines, 4);
    let n = node(&mut ui, Role::Group);
    ui.perform_action(n.id, ravenrs_core::AccessAction::Focus);
    settle(&mut ui);
    press(&mut ui, Key::Delete, Modifiers::default());
    assert_eq!((lines.get().len(), changes.get()), (2, 0), "none chosen: nothing goes");
    // A click on the second one chooses it, and Delete removes that one only.
    drag(&mut ui, Point::new(200.0, 280.0), Point::new(200.0, 280.0));
    assert!(node(&mut ui, Role::Group).value.unwrap().contains("0.0°"), "the chosen one says its lean");
    press(&mut ui, Key::Delete, Modifiers::default());
    assert_eq!(lines.get(), vec![GuideLine::new(Point::new(20.0, 10.0), Point::new(20.0, 130.0))]);
    assert_eq!(changes.get(), 1);
}

#[test]
fn the_arrows_move_the_guide_chosen_and_escape_lets_it_go() {
    let lines = State::new(vec![GuideLine::new(Point::new(20.0, 10.0), Point::new(20.0, 130.0))]);
    let (mut ui, _) = guides_ui(&lines, 4);
    drag(&mut ui, Point::new(40.0, 140.0), Point::new(40.0, 140.0));
    press(&mut ui, Key::ArrowRight, shift());
    assert_eq!(
        lines.get()[0],
        GuideLine::new(Point::new(25.0, 10.0), Point::new(25.0, 130.0)),
        "ten pixels are five points"
    );
    press(&mut ui, Key::Escape, Modifiers::default());
    press(&mut ui, Key::ArrowRight, Modifiers::default());
    assert_eq!(lines.get()[0].start.x, 25.0, "let go, the arrows do nothing to it");
}

#[test]
fn a_loupe_shows_the_picture_beside_the_end_being_dragged() {
    let lines = State::new(Vec::<GuideLine>::new());
    let mut ui = ui(GuideLines::new(lines.binding())
        .loupe(picture())
        .space(ContentSpace::Fit(Size::new(100.0, 50.0)))
        .size(400.0, 200.0));
    let images =
        |ui: &Ui| ui.scene().primitives().iter().filter(|p| matches!(p, Primitive::Image(_))).count();
    down(&mut ui, Point::new(200.0, 20.0));
    drag_to(&mut ui, Point::new(250.0, 150.0));
    ui.set_time(1.0);
    ui.update();
    assert_eq!(images(&ui), 1, "the loupe, while the end moves");
    up(&mut ui, Point::new(250.0, 150.0));
    assert_eq!(images(&ui), 0, "and gone after");
}

#[test]
fn disabled_guides_show_and_take_nothing() {
    let first = vec![GuideLine::new(Point::new(20.0, 10.0), Point::new(20.0, 130.0))];
    let lines = State::new(first.clone());
    let mut ui = ui(GuideLines::new(lines.binding())
        .disabled(true)
        .space(ContentSpace::Fit(Size::new(200.0, 150.0)))
        .size(400.0, 300.0));
    drag(&mut ui, Point::new(200.0, 20.0), Point::new(300.0, 200.0));
    drag(&mut ui, Point::new(40.0, 20.0), Point::new(90.0, 20.0));
    assert_eq!(lines.get(), first);
    assert!(paths(&ui) > 0, "it still shows");
}
// -- GradientHandles ---------------------------------------------------------------------------

fn near_point(a: Point, b: Point) -> bool {
    near(a.x, b.x) && near(a.y, b.y)
}

fn gradient_ui(value: &State<Option<Gradient>>, kind: GradientKind) -> (Ui, State<u32>) {
    let commits = State::new(0_u32);
    let counted = commits.clone();
    let ui = ui(GradientHandles::new(value.binding(), kind)
        .on_commit(move |_| counted.update(|n| *n += 1))
        // At twice the size: a point of the picture is two on screen.
        .space(ContentSpace::Fit(Size::new(200.0, 150.0)))
        .size(400.0, 300.0));
    (ui, commits)
}

#[test]
fn a_drag_draws_a_linear_gradient_from_where_it_starts_to_where_it_ends() {
    let value = State::new(None::<Gradient>);
    let (mut ui, commits) = gradient_ui(&value, GradientKind::Linear);
    drag(&mut ui, Point::new(100.0, 40.0), Point::new(100.0, 240.0));
    let Some(Gradient::Linear { start, end }) = value.get() else { panic!("{:?}", value.get()) };
    assert!(
        near_point(start, Point::new(50.0, 20.0)) && near_point(end, Point::new(50.0, 120.0)),
        "{start:?} {end:?}"
    );
    assert_eq!(commits.get(), 1);
    assert!(near(value.get().unwrap().angle(), 90.0), "pointing down");
}

#[test]
fn a_short_click_on_empty_ground_draws_nothing() {
    let value = State::new(None::<Gradient>);
    let (mut ui, commits) = gradient_ui(&value, GradientKind::Linear);
    drag(&mut ui, Point::new(100.0, 40.0), Point::new(101.0, 41.0));
    assert_eq!((value.get(), commits.get()), (None, 0));
}

#[test]
fn the_middle_pin_turns_a_linear_gradient_and_the_ends_move_alone() {
    let value = State::new(Some(Gradient::linear(Point::new(50.0, 20.0), Point::new(50.0, 120.0))));
    let (mut ui, _) = gradient_ui(&value, GradientKind::Linear);
    // The pin is in the middle, at (100, 140) on screen: a quarter turn around it.
    down(&mut ui, Point::new(100.0, 140.0));
    drag_to(&mut ui, Point::new(140.0, 140.0));
    drag_to(&mut ui, Point::new(100.0, 180.0));
    up(&mut ui, Point::new(100.0, 180.0));
    let turned = value.get().unwrap();
    assert!(near_point(turned.middle(), Point::new(50.0, 70.0)), "it turns around its middle: {turned:?}");
    assert!((turned.angle() - 90.0).abs() > 1.0, "the angle changed: {turned:?}");
    // The end line moves the end only.
    let before = value.get().unwrap();
    let Gradient::Linear { start, end } = before else { panic!() };
    let at = Point::new(end.x * 2.0, end.y * 2.0);
    drag(&mut ui, at, Point::new(at.x + 20.0, at.y));
    let Some(Gradient::Linear { start: s2, end: e2 }) = value.get() else { panic!() };
    assert!(near_point(s2, start) && near(e2.x, end.x + 10.0), "{s2:?} {e2:?}");
}

#[test]
fn a_radial_gradient_is_drawn_from_its_middle_and_its_handles_size_it() {
    let value = State::new(None::<Gradient>);
    let (mut ui, _) = gradient_ui(&value, GradientKind::Radial);
    drag(&mut ui, Point::new(200.0, 150.0), Point::new(280.0, 190.0));
    let Some(Gradient::Radial { center, radius, feather, inverted, .. }) = value.get() else { panic!() };
    assert!(near_point(center, Point::new(100.0, 75.0)), "{center:?}");
    assert!(near(radius.width, 40.0) && near(radius.height, 20.0), "{radius:?}");
    assert!(!inverted && (0.0..=1.0).contains(&feather));
    // The side handle at (280, 150) widens it.
    drag(&mut ui, Point::new(280.0, 150.0), Point::new(300.0, 150.0));
    let Some(Gradient::Radial { radius, .. }) = value.get() else { panic!() };
    assert!(near(radius.width, 50.0) && near(radius.height, 20.0), "{radius:?}");
    // The bottom one makes it taller.
    drag(&mut ui, Point::new(200.0, 190.0), Point::new(200.0, 210.0));
    let Some(Gradient::Radial { radius, .. }) = value.get() else { panic!() };
    assert!(near(radius.height, 30.0), "{radius:?}");
}

#[test]
fn the_feather_stays_between_none_and_all() {
    let value = State::new(Some(Gradient::radial(Point::new(100.0, 75.0), Size::new(40.0, 20.0))));
    let (mut ui, _) = gradient_ui(&value, GradientKind::Radial);
    // Half feathered: the inner handle is at half the width, (240, 150) on screen.
    drag(&mut ui, Point::new(240.0, 150.0), Point::new(500.0, 150.0));
    let Some(Gradient::Radial { feather, .. }) = value.get() else { panic!() };
    assert!(near(feather, 0.0), "dragged out past the edge: {feather}");
    let value = State::new(Some(Gradient::radial(Point::new(100.0, 75.0), Size::new(40.0, 20.0))));
    let (mut ui, _) = gradient_ui(&value, GradientKind::Radial);
    drag(&mut ui, Point::new(240.0, 150.0), Point::new(200.0, 150.0));
    let Some(Gradient::Radial { feather, .. }) = value.get() else { panic!() };
    assert!(near(feather, 1.0), "dragged to the middle: {feather}");
}

#[test]
fn the_knob_turns_a_radial_gradient_in_steps_with_shift() {
    let value = State::new(Some(Gradient::radial(Point::new(100.0, 75.0), Size::new(40.0, 20.0))));
    let (mut ui, commits) = gradient_ui(&value, GradientKind::Radial);
    // The knob is above the ellipse: 40 + 22 above the middle on screen.
    let knob = Point::new(200.0, 150.0 - 40.0 - 22.0);
    drag(&mut ui, knob, Point::new(262.0, 150.0));
    let Some(Gradient::Radial { angle, .. }) = value.get() else { panic!() };
    assert!(near(angle, 90.0), "a quarter turn clockwise: {angle}");
    assert_eq!(commits.get(), 1);
}

#[test]
fn the_keys_move_the_handle_last_taken() {
    let value = State::new(Some(Gradient::linear(Point::new(50.0, 20.0), Point::new(50.0, 120.0))));
    let (mut ui, commits) = gradient_ui(&value, GradientKind::Linear);
    let n = node(&mut ui, Role::Group);
    ui.perform_action(n.id, ravenrs_core::AccessAction::Focus);
    settle(&mut ui);
    // At first the arrows move it whole, half a point of the picture a pixel at 200%.
    press(&mut ui, Key::ArrowRight, Modifiers::default());
    let Some(Gradient::Linear { start, end }) = value.get() else { panic!() };
    assert!(near(start.x, 50.5) && near(end.x, 50.5), "{start:?} {end:?}");
    // Take the start, and the arrows move the start alone.
    drag(&mut ui, Point::new(101.0, 40.0), Point::new(101.0, 40.0));
    press(&mut ui, Key::ArrowDown, shift());
    let Some(Gradient::Linear { start, end }) = value.get() else { panic!() };
    assert!(near(start.y, 25.0) && near(end.y, 120.0), "{start:?} {end:?}");
    assert!(commits.get() >= 2);
    // Delete takes it away.
    press(&mut ui, Key::Delete, Modifiers::default());
    assert_eq!(value.get(), None);
}

#[test]
fn a_gradient_says_what_it_is_and_an_inverted_one_says_so() {
    let value = State::new(Some(Gradient::radial(Point::new(100.0, 75.0), Size::new(40.0, 20.0)).inverted()));
    let (mut ui, _) = gradient_ui(&value, GradientKind::Radial);
    let n = node(&mut ui, Role::Group);
    assert_eq!(n.name.as_deref(), Some("Radial gradient"));
    assert_eq!(n.value.as_deref(), Some("100, 75, 40 × 20, 0.0°, 50%, inverted"));
}

#[test]
fn a_disabled_gradient_shows_and_takes_nothing() {
    let line = Gradient::linear(Point::new(50.0, 20.0), Point::new(50.0, 120.0));
    let value = State::new(Some(line));
    let commits = State::new(0_u32);
    let counted = commits.clone();
    let mut ui = ui(GradientHandles::new(value.binding(), GradientKind::Linear)
        .on_commit(move |_| counted.update(|n| *n += 1))
        .disabled(true)
        .space(ContentSpace::Fit(Size::new(200.0, 150.0)))
        .size(400.0, 300.0));
    drag(&mut ui, Point::new(100.0, 140.0), Point::new(200.0, 200.0));
    press(&mut ui, Key::Delete, Modifiers::default());
    assert_eq!((value.get(), commits.get()), (Some(line), 0));
    assert!(paths(&ui) > 0, "it still shows");
}

// -- BrushOverlay ------------------------------------------------------------------------------

fn round_quads(ui: &Ui) -> Vec<Rect> {
    ui.scene()
        .primitives()
        .iter()
        .filter_map(|p| match p {
            Primitive::Quad(q) if q.border.is_some() && q.corner_radii[0] > 0.0 => Some(q.rect),
            _ => None,
        })
        .collect()
}

fn stroke_of(radius: &State<f32>) -> (BrushOverlay, std::rc::Rc<std::cell::RefCell<Vec<Point>>>, State<u32>) {
    let (points, ends) = (std::rc::Rc::new(std::cell::RefCell::new(Vec::new())), State::new(0_u32));
    let (seen, ended) = (points.clone(), ends.clone());
    let brush = BrushOverlay::new(radius.binding())
        .on_stroke_point(move |at| seen.borrow_mut().push(at))
        .on_stroke_end(move || ended.update(|n| *n += 1));
    (brush, points, ends)
}

#[test]
fn a_stroke_is_told_in_the_units_of_the_picture_at_300_percent() {
    let view = State::new(ZoomView::at(3.0).centered_on(Point::new(0.0, 0.0)));
    let radius = State::new(10.0_f32);
    let (brush, points, ends) = stroke_of(&radius);
    let mut ui =
        ui(brush.space(ContentSpace::View(view.binding(), Size::new(1000.0, 1000.0))).size(300.0, 300.0));
    // At 300%, centered on the corner: the corner of the picture is at the middle of the box.
    down(&mut ui, Point::new(150.0, 150.0));
    drag_to(&mut ui, Point::new(180.0, 150.0));
    drag_to(&mut ui, Point::new(180.0, 210.0));
    up(&mut ui, Point::new(180.0, 210.0));
    let told = points.borrow().clone();
    assert!(told.len() >= 3, "{told:?}");
    assert!(near(told[0].x, 0.0) && near(told[0].y, 0.0), "the press: {told:?}");
    let last = *told.last().unwrap();
    assert!(
        near(last.x, 10.0) && near(last.y, 20.0),
        "30 and 60 on screen are 10 and 20 of the picture: {told:?}"
    );
    assert_eq!(ends.get(), 1, "one stroke, one end");
}

#[test]
fn the_circle_has_the_radius_of_the_picture_at_any_zoom() {
    let view = State::new(ZoomView::at(2.0).centered_on(Point::new(0.5, 0.5)));
    let radius = State::new(15.0_f32);
    let mut ui = ui(BrushOverlay::new(radius.binding())
        .space(ContentSpace::View(view.binding(), Size::new(100.0, 100.0)))
        .size(300.0, 300.0));
    assert!(round_quads(&ui).is_empty(), "no circle until the pointer comes");
    hover(&mut ui, Point::new(150.0, 150.0));
    ui.set_time(1.0);
    ui.update();
    assert!(
        round_quads(&ui).iter().any(|r| near(r.width(), 60.0) && near(r.center().x, 150.0)),
        "15 of the picture at 200% is 30 on screen: {:?}",
        round_quads(&ui)
    );
    view.set(ZoomView::at(4.0).centered_on(Point::new(0.5, 0.5)));
    hover(&mut ui, Point::new(151.0, 150.0));
    ui.set_time(2.0);
    ui.update();
    assert!(round_quads(&ui).iter().any(|r| near(r.width(), 120.0)), "at 400%: {:?}", round_quads(&ui));
}

#[test]
fn a_feather_shows_where_the_fade_starts() {
    let radius = State::new(40.0_f32);
    let mut ui = ui(BrushOverlay::new(radius.binding()).feather(0.5).size(300.0, 300.0));
    hover(&mut ui, Point::new(150.0, 150.0));
    ui.set_time(1.0);
    ui.update();
    let widths: Vec<f32> = round_quads(&ui).iter().map(|r| r.width()).collect();
    assert!(widths.iter().any(|w| near(*w, 80.0)), "the size: {widths:?}");
    assert!(widths.iter().any(|w| near(*w, 40.0)), "half of it fades: {widths:?}");
}

#[test]
fn a_disabled_brush_paints_nothing_and_shows_no_circle() {
    let radius = State::new(10.0_f32);
    let (brush, points, ends) = stroke_of(&radius);
    let mut ui = ui(brush.disabled(true).size(300.0, 300.0));
    hover(&mut ui, Point::new(100.0, 100.0));
    drag(&mut ui, Point::new(100.0, 100.0), Point::new(150.0, 150.0));
    assert!(points.borrow().is_empty() && ends.get() == 0);
    assert!(round_quads(&ui).is_empty(), "{:?}", round_quads(&ui));
}

#[test]
fn the_brackets_and_alt_with_the_wheel_size_the_brush() {
    let radius = State::new(100.0_f32);
    let mut ui = ui(BrushOverlay::new(radius.binding()).min_radius(5.0).max_radius(120.0).size(300.0, 300.0));
    let n = node(&mut ui, Role::Group);
    ui.perform_action(n.id, ravenrs_core::AccessAction::Focus);
    settle(&mut ui);
    press(&mut ui, Key::Character("[".into()), Modifiers::default());
    assert!(near(radius.get(), 90.0), "a tenth smaller: {}", radius.get());
    press(&mut ui, Key::Character("]".into()), Modifiers::default());
    press(&mut ui, Key::Character("]".into()), Modifiers::default());
    press(&mut ui, Key::Character("]".into()), Modifiers::default());
    assert!(near(radius.get(), 120.0), "never past the largest: {}", radius.get());
    // The wheel sizes it only with Alt held.
    hover(&mut ui, Point::new(150.0, 150.0));
    ui.handle_event(&Event::Scroll { position: Point::new(150.0, 150.0), delta: Point::new(0.0, 10.0) });
    settle(&mut ui);
    assert!(near(radius.get(), 120.0), "without Alt the wheel is left alone");
    // Alt held, as a key let go with it still down tells.
    ui.handle_event(&Event::KeyUp { key: Key::Character("x".into()), modifiers: alt() });
    settle(&mut ui);
    ui.handle_event(&Event::Scroll { position: Point::new(150.0, 150.0), delta: Point::new(0.0, 10.0) });
    settle(&mut ui);
    assert!(radius.get() < 120.0, "with Alt: {}", radius.get());
    assert_eq!(
        node(&mut ui, Role::Group).value.as_deref(),
        Some(format!("{:.0} px radius", radius.get()).as_str())
    );
}

#[test]
fn the_mask_shows_over_the_picture_and_o_hides_it() {
    let radius = State::new(10.0_f32);
    let shown = State::new(true);
    let mask = BrushOverlay::mask_image(2, 1, &[255, 0], Color::rgb(1.0, 0.0, 0.0)).expect("a mask");
    assert_eq!(&mask.pixels()[..8], &[255, 0, 0, 255, 255, 0, 0, 0], "red where painted, clear elsewhere");
    assert!(BrushOverlay::mask_image(2, 2, &[0; 3], Color::WHITE).is_none(), "the wrong size is refused");
    let mut ui = ui(BrushOverlay::new(radius.binding())
        .mask(mask)
        .mask_shown(shown.binding())
        .mask_opacity(0.4)
        .space(ContentSpace::Fit(Size::new(200.0, 100.0)))
        .size(200.0, 100.0));
    let images = |ui: &Ui| {
        ui.scene()
            .primitives()
            .iter()
            .filter_map(|p| match p {
                Primitive::Image(q) => Some((q.rect, q.opacity)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(images(&ui), vec![(Rect::new(0.0, 0.0, 200.0, 100.0), 0.4)], "over the whole picture");
    let n = node(&mut ui, Role::Group);
    ui.perform_action(n.id, ravenrs_core::AccessAction::Focus);
    settle(&mut ui);
    press(&mut ui, Key::Character("o".into()), Modifiers::default());
    assert!(!shown.get());
    assert!(images(&ui).is_empty(), "hidden");
}

#[test]
fn the_circle_follows_the_pointer_without_building_again() {
    let radius = State::new(10.0_f32);
    let mut ui = ui(BrushOverlay::new(radius.binding()).size(300.0, 300.0));
    hover(&mut ui, Point::new(50.0, 50.0));
    let before = ui.stats().builds;
    for i in 0..5 {
        ui.set_time(f64::from(i + 1));
        drag_to(&mut ui, Point::new(60.0 + i as f32 * 20.0, 80.0));
    }
    assert_eq!(ui.stats().builds, before, "a move only repaints");
    assert!(
        round_quads(&ui).iter().any(|r| near(r.center().x, 140.0)),
        "and the circle moved: {:?}",
        round_quads(&ui)
    );
}

// -- LiquifyBrush ------------------------------------------------------------------------------

fn liquify(
    tool: &State<LiquifyTool>,
    strokes: &std::rc::Rc<std::cell::RefCell<Vec<LiquifyStroke>>>,
    off: bool,
) -> Ui {
    let radius = State::new(30.0_f32);
    let kept = strokes.clone();
    ui(LiquifyBrush::new(tool.binding(), radius.binding())
        .pressure(0.7)
        .on_stroke(move |stroke| kept.borrow_mut().push(stroke))
        .disabled(off)
        .stage(Canvas::new(|_, _| {}).size(400.0, 300.0)))
}

#[test]
fn a_drag_tells_one_stroke_with_the_tool_the_radius_the_pressure_and_its_points() {
    let tool = State::new(LiquifyTool::Push);
    let strokes = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut ui = liquify(&tool, &strokes, false);
    down(&mut ui, Point::new(100.0, 100.0));
    drag_to(&mut ui, Point::new(150.0, 120.0));
    drag_to(&mut ui, Point::new(200.0, 140.0));
    assert!(strokes.borrow().is_empty(), "told whole, when it ends");
    up(&mut ui, Point::new(200.0, 140.0));
    let told = strokes.borrow().clone();
    assert_eq!(told.len(), 1);
    let stroke = &told[0];
    assert_eq!((stroke.tool, stroke.radius, stroke.pressure), (LiquifyTool::Push, 30.0, 0.7));
    assert_eq!(stroke.points.first(), Some(&Point::new(100.0, 100.0)));
    assert_eq!(stroke.points.last(), Some(&Point::new(200.0, 140.0)));
    assert!(stroke.points.len() >= 3, "{:?}", stroke.points);
    // The next stroke takes the tool chosen meanwhile, and starts from nothing.
    tool.set(LiquifyTool::Bloat);
    settle(&mut ui);
    drag(&mut ui, Point::new(300.0, 200.0), Point::new(310.0, 210.0));
    let told = strokes.borrow().clone();
    assert_eq!(told.len(), 2);
    assert_eq!(told[1].tool, LiquifyTool::Bloat);
    assert_eq!(told[1].points.first(), Some(&Point::new(300.0, 200.0)));
}

#[test]
fn a_disabled_liquify_brush_tells_no_stroke() {
    let tool = State::new(LiquifyTool::Pucker);
    let strokes = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut off = liquify(&tool, &strokes, true);
    drag(&mut off, Point::new(100.0, 100.0), Point::new(200.0, 140.0));
    assert!(strokes.borrow().is_empty());
}

/// A pen over a box of 400 by 300 at the top left, one unit per pixel.
fn pen(path: &State<PenPath>) -> Ui {
    ui(PathEditor::new(path.binding()).size(400.0, 300.0))
}

fn click_at(ui: &mut Ui, at: Point) {
    down(ui, at);
    up(ui, at);
}

#[test]
fn a_click_a_drag_and_a_click_on_the_first_point_close_a_curved_path() {
    let path = State::new(PenPath::default());
    let steps = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = steps.clone();
    let mut ui = ui(PathEditor::new(path.binding())
        .on_change(move |_| counted.set(counted.get() + 1))
        .size(400.0, 300.0));
    click_at(&mut ui, Point::new(50.0, 50.0));
    assert_eq!(path.get().points, vec![PenPoint::corner(Point::new(50.0, 50.0))], "a click is a corner");
    down(&mut ui, Point::new(200.0, 50.0));
    drag_to(&mut ui, Point::new(200.0, 90.0));
    drag_to(&mut ui, Point::new(200.0, 120.0));
    up(&mut ui, Point::new(200.0, 120.0));
    let drawn = path.get();
    assert_eq!(
        drawn.points[1],
        PenPoint::smooth(Point::new(200.0, 50.0), Point::new(200.0, 120.0)),
        "a drag is a curve"
    );
    assert_eq!(drawn.points[1].handle_in, Some(Point::new(200.0, -20.0)), "its other handle opposite");
    click_at(&mut ui, Point::new(50.0, 50.0));
    let closed = path.get();
    assert!(closed.closed && closed.points.len() == 2, "{closed:?}");
    let segments = closed.segments();
    assert_eq!(segments.len(), 2);
    assert!(segments.iter().any(|s| matches!(s, PenSegment::Cubic(..))), "{segments:?}");
    assert_eq!(steps.get(), 3, "one step of history each");
    assert_eq!(node(&mut ui, Role::Group).value.as_deref(), Some("2 points, closed"));
    // Closed, a click on empty ground adds nothing.
    click_at(&mut ui, Point::new(300.0, 250.0));
    assert_eq!(path.get().points.len(), 2);
}

#[test]
fn moving_a_handle_changes_only_its_segment_and_moving_a_point_takes_its_handles() {
    let start = PenPath::new(
        [
            PenPoint::corner(Point::new(50.0, 150.0)),
            PenPoint::smooth(Point::new(200.0, 150.0), Point::new(250.0, 100.0)),
            PenPoint::corner(Point::new(350.0, 150.0)),
        ],
        false,
    );
    let path = State::new(start.clone());
    let mut ui = pen(&path);
    drag(&mut ui, Point::new(250.0, 100.0), Point::new(250.0, 40.0));
    let after = path.get().segments();
    assert_eq!(after[0], start.segments()[0], "the segment coming in is the same");
    assert_ne!(after[1], start.segments()[1], "the one going out changed");
    assert_eq!(path.get().points[1].handle_out, Some(Point::new(250.0, 40.0)));
    // The point moves with its handles.
    drag(&mut ui, Point::new(200.0, 150.0), Point::new(210.0, 160.0));
    let moved = path.get().points[1];
    assert_eq!(moved.at, Point::new(210.0, 160.0));
    assert_eq!(moved.handle_out, Some(Point::new(260.0, 50.0)));
    assert_eq!(path.get().points.len(), 3, "a drag on a point adds none");
}

#[test]
fn deleting_the_only_point_removes_the_path_and_a_closed_path_opens_below_three() {
    let path = State::new(PenPath::new([PenPoint::corner(Point::new(100.0, 100.0))], false));
    let mut ui = pen(&path);
    click_at(&mut ui, Point::new(100.0, 100.0));
    press(&mut ui, Key::Delete, Modifiers::default());
    assert!(path.get().is_empty() && path.get().segments().is_empty(), "{:?}", path.get());
    // Three points closed, one removed: two points, open, one segment and nothing loose.
    path.set(PenPath::new(
        [
            PenPoint::corner(Point::new(50.0, 50.0)),
            PenPoint::corner(Point::new(200.0, 50.0)),
            PenPoint::corner(Point::new(120.0, 200.0)),
        ],
        true,
    ));
    settle(&mut ui);
    click_at(&mut ui, Point::new(120.0, 200.0));
    press(&mut ui, Key::Delete, Modifiers::default());
    let left = path.get();
    assert!(!left.closed && left.points.len() == 2 && left.segments().len() == 1, "{left:?}");
}

#[test]
fn a_press_on_a_segment_adds_a_point_and_the_curve_keeps_its_shape() {
    let start = PenPath::new(
        [
            PenPoint {
                at: Point::new(50.0, 200.0),
                handle_in: None,
                handle_out: Some(Point::new(100.0, 50.0)),
            },
            PenPoint {
                at: Point::new(350.0, 200.0),
                handle_in: Some(Point::new(300.0, 50.0)),
                handle_out: None,
            },
        ],
        false,
    );
    let path = State::new(start.clone());
    let mut ui = pen(&path);
    let curve = start.segments()[0];
    click_at(&mut ui, curve.at(0.5));
    let split = path.get();
    assert_eq!(split.points.len(), 3, "{split:?}");
    let halves = split.segments();
    for (t, (half, u)) in [(0.25, (0, 0.5)), (0.75, (1, 0.5)), (0.1, (0, 0.2))] {
        let (a, b) = (curve.at(t), halves[half].at(u));
        assert!(near(a.x, b.x) && near(a.y, b.y), "{a:?} {b:?} at {t}");
    }
}

#[test]
fn a_double_click_turns_a_corner_smooth_and_back_and_enter_stops_drawing() {
    let path = State::new(PenPath::new(
        [
            PenPoint::corner(Point::new(50.0, 100.0)),
            PenPoint::corner(Point::new(200.0, 100.0)),
            PenPoint::corner(Point::new(350.0, 100.0)),
        ],
        false,
    ));
    let mut ui = pen(&path);
    let middle = Point::new(200.0, 100.0);
    click_at(&mut ui, middle);
    ui.handle_event(&Event::DoubleClick { position: middle });
    settle(&mut ui);
    let smooth = path.get().points[1];
    assert_eq!(smooth.handle_in, Some(Point::new(150.0, 100.0)));
    assert_eq!(smooth.handle_out, Some(Point::new(250.0, 100.0)));
    click_at(&mut ui, middle);
    ui.handle_event(&Event::DoubleClick { position: middle });
    settle(&mut ui);
    assert!(path.get().points[1].is_corner());
    // Enter stops adding points: the path stays open.
    press(&mut ui, Key::Enter, Modifiers::default());
    click_at(&mut ui, Point::new(300.0, 250.0));
    assert_eq!(path.get().points.len(), 3);
    assert!(!path.get().closed);
}

#[test]
fn escape_puts_back_a_point_being_dragged_and_a_disabled_pen_takes_nothing() {
    let path = State::new(PenPath::new([PenPoint::corner(Point::new(100.0, 100.0))], false));
    let mut drawn = pen(&path);
    down(&mut drawn, Point::new(100.0, 100.0));
    drag_to(&mut drawn, Point::new(180.0, 140.0));
    assert_eq!(path.get().points[0].at, Point::new(180.0, 140.0));
    press(&mut drawn, Key::Escape, Modifiers::default());
    up(&mut drawn, Point::new(180.0, 140.0));
    assert_eq!(path.get().points[0].at, Point::new(100.0, 100.0));

    let mut off = ui(PathEditor::new(path.binding()).disabled(true).size(400.0, 300.0));
    click_at(&mut off, Point::new(300.0, 200.0));
    drag(&mut off, Point::new(100.0, 100.0), Point::new(10.0, 10.0));
    assert_eq!(path.get().points, vec![PenPoint::corner(Point::new(100.0, 100.0))]);
    assert!(quads(&off).iter().any(|r| near(r.x(), 96.0) && near(r.y(), 96.0)), "the point still shows");
}

/// The handle of a mesh point toward its right neighbour.
const RIGHT_HANDLE: usize = 1;

/// A 2 by 2 mesh over the whole box of 300 by 300 at the top left, one unit per pixel: its
/// points every 150, the middle one at (150, 150).
fn warp(mesh: &State<WarpMesh>) -> Ui {
    ui(WarpHandles::new(mesh.binding()).size(300.0, 300.0))
}

#[test]
fn dragging_a_point_moves_only_it_and_its_own_handles() {
    let start = WarpMesh::grid(Rect::new(0.0, 0.0, 300.0, 300.0), 2, 2);
    let mesh = State::new(start.clone());
    let mut ui = warp(&mesh);
    drag(&mut ui, Point::new(150.0, 150.0), Point::new(170.0, 130.0));
    let after = mesh.get();
    assert_eq!(after.point(1, 1), Some(Point::new(170.0, 130.0)));
    assert_eq!(after.handles[4][RIGHT_HANDLE], Point::new(220.0, 130.0), "its handle went with it");
    for i in (0..9).filter(|i| *i != 4) {
        assert_eq!(after.points[i], start.points[i], "point {i} stays");
        assert_eq!(after.handles[i], start.handles[i], "the handles of point {i} stay");
    }
    assert_eq!(node(&mut ui, Role::Group).value.as_deref(), Some("Column 2, row 2"));
    // Its handle, now shown, moves alone.
    drag(&mut ui, Point::new(220.0, 130.0), Point::new(230.0, 100.0));
    assert_eq!(mesh.get().handles[4][RIGHT_HANDLE], Point::new(230.0, 100.0));
    assert_eq!(mesh.get().points[4], Point::new(170.0, 130.0));
}

#[test]
fn escape_puts_back_the_mesh_and_enter_commits_it() {
    let start = WarpMesh::grid(Rect::new(0.0, 0.0, 300.0, 300.0), 2, 2);
    let mesh = State::new(start.clone());
    let committed = std::rc::Rc::new(std::cell::RefCell::new(None));
    let kept = committed.clone();
    let mut ui = ui(WarpHandles::new(mesh.binding())
        .on_commit(move |m| *kept.borrow_mut() = Some(m))
        .size(300.0, 300.0));
    drag(&mut ui, Point::new(150.0, 150.0), Point::new(100.0, 100.0));
    drag(&mut ui, Point::new(150.0, 2.0), Point::new(170.0, 20.0));
    assert_ne!(mesh.get(), start);
    press(&mut ui, Key::Escape, Modifiers::default());
    assert_eq!(mesh.get(), start, "the mesh as it began");
    assert!(committed.borrow().is_none());
    drag(&mut ui, Point::new(150.0, 150.0), Point::new(160.0, 150.0));
    press(&mut ui, Key::Enter, Modifiers::default());
    let done = committed.borrow().clone().expect("committed");
    assert_eq!(done.points[4], Point::new(160.0, 150.0));
    // Escape after a commit goes back to the commit, not further.
    drag(&mut ui, Point::new(160.0, 150.0), Point::new(200.0, 150.0));
    press(&mut ui, Key::Escape, Modifiers::default());
    assert_eq!(mesh.get(), done);
}

#[test]
fn the_point_chosen_moves_with_the_arrows_and_page_down_chooses_the_next() {
    let mesh = State::new(WarpMesh::grid(Rect::new(0.0, 0.0, 300.0, 300.0), 2, 2));
    let mut ui = warp(&mesh);
    // Take the middle point without moving it.
    down(&mut ui, Point::new(150.0, 150.0));
    up(&mut ui, Point::new(150.0, 150.0));
    press(&mut ui, Key::ArrowRight, Modifiers::default());
    press(&mut ui, Key::ArrowDown, shift());
    assert_eq!(mesh.get().points[4], Point::new(151.0, 160.0));
    press(&mut ui, Key::PageDown, Modifiers::default());
    press(&mut ui, Key::ArrowLeft, Modifiers::default());
    assert_eq!(mesh.get().points[5], Point::new(299.0, 150.0), "the next point");
    assert_eq!(node(&mut ui, Role::Group).value.as_deref(), Some("Column 3, row 2"));
}

#[test]
fn a_handle_of_a_point_not_chosen_and_a_disabled_warp_take_nothing() {
    let start = WarpMesh::grid(Rect::new(0.0, 0.0, 300.0, 300.0), 2, 2);
    let mesh = State::new(start.clone());
    let mut shown = warp(&mesh);
    // The first point is chosen at first: the right handle of the middle one is not shown.
    drag(&mut shown, Point::new(200.0, 150.0), Point::new(200.0, 100.0));
    assert_eq!(mesh.get(), start);
    let mut off = ui(WarpHandles::new(mesh.binding()).disabled(true).size(300.0, 300.0));
    drag(&mut off, Point::new(150.0, 150.0), Point::new(10.0, 10.0));
    assert_eq!(mesh.get(), start);
    assert!(paths(&off) >= 12, "the twelve sides still show");
}
