//! The runtime's motion guarantees: what animates, what it costs, and that it stops.

use std::cell::Cell;
use std::rc::Rc;

use ravenrs_animation::Transition;
use ravenrs_core::{Brush, Color, Effect, Event, Point, PointerButton, Primitive, Quad, Rect, Role, Size};
use ravenrs_layout::{Align, Axis, LayoutStyle};
use ravenrs_reactive::State;
use ravenrs_style::{Semantic, Theme};
use ravenrs_widgets::*;

const FRAME: f64 = 1.0 / 60.0;

fn running(root: impl View + 'static) -> Ui {
    let mut ui = Ui::new(root, Theme::raven_dark());
    ui.set_viewport(Size::new(800.0, 600.0), 1.0);
    ui.set_time(0.0);
    ui.update();
    ui
}

/// Advances `n` frames from time `t`.
fn frames(ui: &mut Ui, t: &mut f64, n: u32) {
    for _ in 0..n {
        *t += FRAME;
        ui.set_time(*t);
        ui.update();
    }
}

fn settle(ui: &mut Ui, t: &mut f64) {
    for _ in 0..600 {
        ui.update();
        if !ui.is_animating() {
            return;
        }
        frames(ui, t, 1);
    }
    panic!("animations never finished");
}

fn quads(ui: &Ui) -> Vec<Quad> {
    ui.scene()
        .primitives()
        .iter()
        .filter_map(|p| if let Primitive::Quad(q) = p { Some(*q) } else { None })
        .collect()
}

fn fill(q: &Quad) -> Color {
    match q.fill {
        Brush::Solid(c) => c,
        _ => Color::TRANSPARENT,
    }
}

fn hover(ui: &mut Ui, p: Point) {
    ui.handle_event(&Event::PointerMove { position: p });
}

fn click(ui: &mut Ui, p: Point) {
    ui.handle_event(&Event::PointerMove { position: p });
    ui.handle_event(&Event::PointerDown { position: p, button: PointerButton::Primary });
    ui.handle_event(&Event::PointerUp { position: p, button: PointerButton::Primary });
}

/// Counts how many times it is built.
struct Counting<V>(V, Rc<Cell<u32>>);

impl<V: View> View for Counting<V> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        self.1.set(self.1.get() + 1);
        self.0.build(cx)
    }
}

/// A view after an empty box of its stack that is as long as the state says, and pushes it along.
struct After<V>(Axis, State<f32>, V);

impl<V: View> View for After<V> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let long = Some(self.1.get());
        let (width, height) = if self.0 == Axis::Horizontal { (long, None) } else { (None, long) };
        let gap = cx.container(LayoutStyle { width, height, ..LayoutStyle::leaf() }, &[], Paint::None);
        let view = cx.child(&self.2);
        let style = LayoutStyle { align: Align::Stretch, ..LayoutStyle::stack(self.0) };
        cx.container(style, &[gap, view], Paint::None)
    }
}

/// A white square that glides when it changes place.
struct Glider;

impl View for Glider {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let t = cx.theme().motion.snappy;
        let node = cx.container(
            LayoutStyle { width: Some(20.0), height: Some(20.0), ..LayoutStyle::leaf() },
            &[],
            Paint::Quad(QuadPaint::new(Color::WHITE)),
        );
        cx.motion(node, Motion::new().layout(t));
        node
    }
}

/// Where the [`Glider`] shows.
fn glider(ui: &Ui) -> Point {
    let Some(square) = quads(ui).into_iter().find(|q| fill(q) == Color::WHITE) else {
        panic!("the glider is not on the screen");
    };
    square.rect.origin
}

#[test]
fn an_idle_app_asks_for_no_frames() {
    let mut ui = running(Button::new("Save"));
    let mut t = 0.0;
    settle(&mut ui, &mut t);
    assert!(!ui.needs_redraw());
    assert_eq!(ui.next_wake(), None);
    t += 100.0;
    ui.set_time(t);
    assert!(!ui.needs_redraw(), "time passing alone changes nothing");
}

#[test]
fn hover_eases_the_color_and_ends_exactly_on_the_token() {
    let theme = Theme::raven_dark();
    let mut ui = running(Button::new("Save"));
    let mut t = 0.0;
    let rest = theme.color(Semantic::Accent);
    let hovered = theme.color(Semantic::AccentHover);
    let button = quads(&ui).into_iter().find(|q| fill(q) == rest).expect("button").rect;
    hover(&mut ui, button.center());
    ui.update();
    assert!(ui.is_animating());
    let start = fill(&quads(&ui)[0]);
    assert!((start.r - rest.r).abs() + (start.g - rest.g).abs() < 0.01, "starts from where it was");
    frames(&mut ui, &mut t, 3);
    let mid = fill(&quads(&ui)[0]);
    assert_ne!(mid, rest);
    assert_ne!(mid, hovered);
    settle(&mut ui, &mut t);
    assert_eq!(fill(&quads(&ui)[0]), hovered, "no rounding error at rest");
    assert!(!ui.needs_redraw());
}

#[test]
fn animation_frames_do_not_rebuild_the_tree() {
    let builds = Rc::new(Cell::new(0));
    let mut ui = running(Counting(Button::new("Save"), builds.clone()));
    let mut t = 0.0;
    let button = quads(&ui)[0].rect;
    hover(&mut ui, button.center());
    ui.update();
    let after_hover = builds.get();
    frames(&mut ui, &mut t, 4);
    assert!(ui.is_animating(), "still animating");
    assert_eq!(builds.get(), after_hover, "only the paint phase ran");
}

#[test]
fn input_uses_the_final_layout_while_things_move() {
    let on = State::new(false);
    let mut ui = running(VStack::new((Toggle::new(on.binding()),)));
    let frame_before = quads(&ui)[0].rect;
    let thumb = |ui: &Ui| quads(ui).iter().find(|q| fill(q) == Color::WHITE).expect("thumb").rect;
    let start = thumb(&ui);
    let mut t = 0.0;
    click(&mut ui, frame_before.center());
    assert!(on.get());
    ui.update();
    frames(&mut ui, &mut t, 3);
    let mid = thumb(&ui);
    assert!(mid.x() > start.x(), "moving right");
    settle(&mut ui, &mut t);
    let end = thumb(&ui);
    assert!(mid.x() < end.x(), "still short of the end midway");
    assert!((end.max_x() - (frame_before.max_x() - 3.0)).abs() < 0.01);
    assert_eq!(end.width(), 18.0);
    // Clicking mid-flight works and turns it around.
    click(&mut ui, frame_before.center());
    assert!(!on.get());
}

#[test]
fn a_switch_that_the_layout_moves_does_not_slide_into_place() {
    // A switch in a grid's cell is laid out again as the columns settle: it is put where it
    // belongs at once, and only a change of value makes the thumb glide.
    struct Shifted(State<f32>, State<bool>);
    impl View for Shifted {
        fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
            let gap = cx.container(
                LayoutStyle { width: Some(self.0.get()), height: Some(1.0), ..LayoutStyle::leaf() },
                &[],
                Paint::None,
            );
            let toggle = cx.child(&Toggle::new(self.1.binding()));
            cx.container(LayoutStyle::stack(Axis::Horizontal), &[gap, toggle], Paint::None)
        }
    }
    let (gap, on) = (State::new(0.0_f32), State::new(true));
    let mut ui = running(Shifted(gap.clone(), on.clone()));
    let thumb = |ui: &Ui| quads(ui).iter().find(|q| fill(q) == Color::WHITE).expect("thumb").rect;
    let track = |ui: &Ui| quads(ui).iter().find(|q| fill(q) != Color::WHITE).expect("track").rect;
    let mut t = 0.0;
    settle(&mut ui, &mut t);
    assert!((thumb(&ui).max_x() - (track(&ui).max_x() - 3.0)).abs() < 0.01, "on from the first frame");
    gap.set(200.0);
    ui.update();
    frames(&mut ui, &mut t, 1);
    assert!(!ui.is_animating(), "moving with the layout is no animation");
    assert!((thumb(&ui).max_x() - (track(&ui).max_x() - 3.0)).abs() < 0.01, "already at its end");
}

#[test]
fn the_selection_marker_of_tabs_slides_between_tabs() {
    let selected = State::new(0_usize);
    let mut ui =
        running(Tabs::new(selected.binding()).tab("One", Text::new("a")).tab("A second", Text::new("b")));
    let accent = Theme::raven_dark().color(Semantic::Accent);
    let marker = |ui: &Ui| quads(ui).into_iter().find(|q| fill(q) == accent).expect("marker").rect;
    let first = marker(&ui);
    let mut t = 0.0;
    selected.set(1);
    ui.update();
    frames(&mut ui, &mut t, 3);
    let mid = quads(&ui).iter().find(|q| q.rect.height() == 2.0 && fill(q).a > 0.5).expect("marker").rect;
    assert!(mid.x() > first.x());
    settle(&mut ui, &mut t);
    let last = marker(&ui);
    assert!(mid.x() < last.x(), "{mid:?} {last:?}");
    assert!(last.width() != first.width(), "takes the size of the new tab");
    assert!(!ui.needs_redraw());
}

#[test]
fn a_closed_dialog_keeps_fading_but_takes_no_input() {
    let open = State::new(true);
    let clicks = State::new(0);
    let counter = clicks.clone();
    let mut ui = running(VStack::new((
        Button::new("Behind").on_click(move || counter.update(|c| *c += 1)),
        Dialog::new(open.binding(), "Hello"),
    )));
    let mut t = 0.0;
    settle(&mut ui, &mut t);
    let count = quads(&ui).len();
    let button = quads(&ui)[0].rect;
    open.set(false);
    ui.update();
    frames(&mut ui, &mut t, 2);
    assert!(ui.is_animating());
    assert!(quads(&ui).len() >= count - 1, "the dialog is still on screen");
    assert!(
        !ui.access_tree().nodes.iter().any(|n| n.name.as_deref() == Some("Hello")),
        "screen readers no longer see it"
    );
    click(&mut ui, button.center());
    assert_eq!(clicks.get(), 1, "the app underneath already works");
    settle(&mut ui, &mut t);
    assert_eq!(quads(&ui).len(), 1, "only the button remains");
    assert!(!ui.needs_redraw());
}

#[test]
fn reopening_during_the_exit_continues_from_where_it_was() {
    let open = State::new(true);
    let mut ui = running(VStack::new((Dialog::new(open.binding(), "Hello"),)));
    let mut t = 0.0;
    settle(&mut ui, &mut t);
    open.set(false);
    ui.update();
    frames(&mut ui, &mut t, 3);
    let alpha = |ui: &Ui| quads(ui).first().map(|q| fill(q).a);
    let fading = alpha(&ui).expect("still visible");
    let full = Theme::raven_dark().color(Semantic::Scrim).a;
    assert!(fading < full);
    open.set(true);
    ui.update();
    let revived = alpha(&ui).expect("visible");
    assert!((revived - fading).abs() < 0.05, "{revived} vs {fading}");
    assert_eq!(quads(&ui).iter().filter(|q| q.rect.width() >= 800.0).count(), 1, "no second copy");
    settle(&mut ui, &mut t);
    assert_eq!(alpha(&ui), Some(full));
}

#[test]
fn a_closing_dialog_stays_over_its_backdrop() {
    // The order that broke this came from a map, different from one run to another.
    for _ in 0..32 {
        let open = State::new(true);
        let mut ui = running(VStack::new((Dialog::new(open.binding(), "Hello"),)));
        let mut t = 0.0;
        settle(&mut ui, &mut t);
        open.set(false);
        ui.update();
        frames(&mut ui, &mut t, 3);
        let backdrop = quads(&ui).iter().position(|q| q.rect.width() >= 800.0);
        assert_eq!(backdrop, Some(0), "the backdrop goes under the card");
    }
}

#[test]
fn popups_grow_from_their_anchor() {
    let open = State::new(false);
    let mut ui = running(VStack::new((Popover::new(open.binding(), Button::new("Open"), Text::new("Hi")),)));
    let anchor = quads(&ui)[0].rect;
    let mut t = 0.0;
    open.set(true);
    ui.update();
    frames(&mut ui, &mut t, 2);
    let growing = quads(&ui).into_iter().find(|q| q.shadow.is_some()).expect("panel").rect;
    settle(&mut ui, &mut t);
    let done = quads(&ui).into_iter().find(|q| q.shadow.is_some()).expect("panel").rect;
    assert!(growing.width() < done.width());
    assert!((growing.y() - done.y()).abs() < 0.01, "the edge next to the anchor stays put");
    assert!(done.y() >= anchor.max_y());
}

#[test]
fn stalls_do_not_make_animations_jump() {
    let on = State::new(false);
    let mut ui = running(VStack::new((Toggle::new(on.binding()),)));
    let track = quads(&ui)[0].rect;
    let thumb = |ui: &Ui| quads(ui).iter().find(|q| fill(q) == Color::WHITE).expect("thumb").rect;
    let start = thumb(&ui);
    let mut t = 0.0;
    click(&mut ui, track.center());
    ui.update();
    frames(&mut ui, &mut t, 1);
    t += 30.0; // The window was hidden for half a minute.
    ui.set_time(t);
    ui.update();
    let after = thumb(&ui);
    assert!(ui.is_animating());
    assert!(after.x() - start.x() < 10.0, "continues instead of finishing unseen");
    // A machine this slow still gets through it, rather than almost freezing.
    for _ in 0..40 {
        t += 0.5;
        ui.set_time(t);
        ui.update();
    }
    assert!(!ui.is_animating());
}

#[test]
fn scrolling_does_not_count_as_layout_motion() {
    struct Row;
    impl View for Row {
        fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
            let t = cx.theme().motion.snappy;
            let node = cx.container(
                LayoutStyle { height: Some(100.0), ..LayoutStyle::leaf() },
                &[],
                Paint::Quad(QuadPaint::new(Color::WHITE)),
            );
            cx.motion(node, Motion::new().layout(t));
            node
        }
    }
    struct Rows;
    impl View for Rows {
        fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
            let rows: Vec<NodeId> = (0..30).map(|i| cx.keyed_child(i, &Row)).collect();
            cx.container(LayoutStyle::stack(Axis::Vertical), &rows, Paint::None)
        }
    }
    let mut ui = running(ScrollView::new((Rows,)).height(300.0));
    let mut t = 0.0;
    settle(&mut ui, &mut t);
    let y = quads(&ui)[0].rect.y();
    ui.handle_event(&Event::Scroll { position: Point::new(10.0, 10.0), delta: Point::new(0.0, -50.0) });
    ui.update();
    assert!(!ui.is_animating());
    assert_eq!(quads(&ui)[0].rect.y(), y - 50.0, "follows the finger exactly");
}

#[test]
fn what_moves_with_its_stack_does_not_animate_and_what_changes_place_in_it_does() {
    let (above, before) = (State::new(10.0_f32), State::new(10.0_f32));
    let row = After(Axis::Horizontal, before.clone(), Glider);
    let mut ui = running(After(Axis::Vertical, above.clone(), row));
    let start = glider(&ui);
    let mut t = 0.0;
    above.set(60.0);
    ui.update();
    assert!(!ui.is_animating(), "it only went along with its row");
    assert_eq!(glider(&ui), Point::new(start.x, start.y + 50.0));
    before.set(110.0);
    ui.update();
    frames(&mut ui, &mut t, 3);
    let mid = glider(&ui);
    assert!(mid.x > start.x && mid.x < start.x + 100.0, "on its way along the row: {mid:?}");
    // The row moves with the slide half way, and the rest of the way stays the same.
    above.set(10.0);
    ui.update();
    let along = glider(&ui);
    assert!((along.x - mid.x).abs() < 0.01 && (along.y - start.y).abs() < 0.01, "{mid:?} to {along:?}");
    settle(&mut ui, &mut t);
    assert_eq!(glider(&ui), Point::new(start.x + 100.0, start.y));
}

#[test]
fn a_node_that_goes_from_one_box_to_another_still_glides() {
    struct Board(State<bool>);
    impl View for Board {
        fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
            let card = vec![cx.keyed_child(7, &Glider)];
            let columns = if self.0.get() { [vec![], card] } else { [card, vec![]] };
            let columns = columns.map(|cards| {
                let style = LayoutStyle { width: Some(200.0), ..LayoutStyle::stack(Axis::Vertical) };
                cx.container(style, &cards, Paint::None)
            });
            cx.container(LayoutStyle::stack(Axis::Horizontal), &columns, Paint::None)
        }
    }
    let over = State::new(false);
    let mut ui = running(Board(over.clone()));
    let mut t = 0.0;
    assert_eq!(glider(&ui).x, 0.0);
    over.set(true);
    ui.update();
    frames(&mut ui, &mut t, 3);
    let mid = glider(&ui).x;
    assert!(mid > 0.0 && mid < 200.0, "on its way between the columns: {mid}");
    settle(&mut ui, &mut t);
    assert_eq!(glider(&ui).x, 200.0);
}

#[test]
fn a_child_that_stays_put_while_its_stack_moves_does_not_jump() {
    // Against the end of the column, the row grows the other way and leaves the glider in place.
    let before = State::new(10.0_f32);
    let row = After(Axis::Horizontal, before.clone(), Glider);
    let mut ui = running(VStack::new((row,)).align(Align::End).width(400.0));
    let start = glider(&ui);
    assert_eq!(start.x, 380.0);
    before.set(60.0);
    ui.update();
    assert!(!ui.is_animating());
    assert_eq!(glider(&ui), start);
}

#[test]
fn what_glides_inside_a_box_that_glides_does_not_travel_twice() {
    struct Tray;
    impl View for Tray {
        fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
            let t = cx.theme().motion.snappy;
            let inside = cx.child(&Glider);
            let node = cx.container(
                LayoutStyle { width: Some(60.0), height: Some(60.0), ..LayoutStyle::stack(Axis::Horizontal) },
                &[inside],
                Paint::Quad(QuadPaint::new(Color::BLACK)),
            );
            cx.motion(node, Motion::new().layout(t));
            node
        }
    }
    let before = State::new(0.0_f32);
    let mut ui = running(After(Axis::Horizontal, before.clone(), Tray));
    let mut t = 0.0;
    before.set(200.0);
    ui.update();
    frames(&mut ui, &mut t, 3);
    let tray = quads(&ui)[0].rect.x();
    assert!(tray > 0.0 && tray < 200.0, "the tray is on its way: {tray}");
    let inside = glider(&ui).x;
    assert!((inside - tray).abs() < 0.01, "and carries what is in it: {inside} in {tray}");
}

#[test]
fn a_layer_goes_along_with_its_anchor_and_glides_when_the_anchor_changes_place() {
    struct Hinted(State<f32>);
    impl View for Hinted {
        fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
            let mut block = |width| {
                let style = LayoutStyle { width: Some(width), height: Some(10.0), ..LayoutStyle::leaf() };
                cx.container(style, &[], Paint::None)
            };
            let (gap, anchor) = (block(self.0.get()), block(10.0));
            cx.overlay(anchor, Placement::Right, &Glider, None);
            cx.container(LayoutStyle::stack(Axis::Horizontal), &[gap, anchor], Paint::None)
        }
    }
    let before = State::new(10.0_f32);
    let room = |height| Spacer::new().frame(Some(10.0), Some(height));
    let page = ScrollView::new((room(100.0), Hinted(before.clone()), room(1000.0))).height(300.0);
    let mut ui = running(page);
    let start = glider(&ui);
    let mut t = 0.0;
    ui.handle_event(&Event::Scroll { position: Point::new(10.0, 10.0), delta: Point::new(0.0, -50.0) });
    ui.update();
    assert!(!ui.is_animating(), "it is on the page that scrolled");
    assert_eq!(glider(&ui), Point::new(start.x, start.y - 50.0));
    before.set(110.0);
    ui.update();
    frames(&mut ui, &mut t, 3);
    let mid = glider(&ui).x;
    assert!(mid > start.x && mid < start.x + 100.0, "on its way from one place to the next: {mid}");
    settle(&mut ui, &mut t);
    assert_eq!(glider(&ui).x, start.x + 100.0);
}

#[test]
fn what_a_tooltip_a_menu_or_a_hover_card_is_around_still_slides() {
    let around: [AnyView; 3] = [
        Box::new(Tooltip::new(Glider, "Tip")),
        Box::new(ContextMenu::new(Glider).item(MenuItem::new("Copy"))),
        Box::new(HoverCard::new(Glider, Text::new("More"))),
    ];
    for view in around {
        let before = State::new(0.0_f32);
        let mut ui = running(After(Axis::Horizontal, before.clone(), view));
        let mut t = 0.0;
        before.set(200.0);
        ui.update();
        frames(&mut ui, &mut t, 3);
        let mid = glider(&ui).x;
        assert!(mid > 0.0 && mid < 200.0, "on its way: {mid}");
        settle(&mut ui, &mut t);
        assert_eq!(glider(&ui).x, 200.0);
    }
}

#[test]
fn the_marker_of_tabs_goes_along_with_a_bar_that_moves() {
    let (above, selected) = (State::new(0.0_f32), State::new(0_usize));
    let tabs = Tabs::new(selected.binding()).tab("One", Text::new("a")).tab("A second", Text::new("b"));
    let mut ui = running(After(Axis::Vertical, above.clone(), tabs));
    let marker = |ui: &Ui| {
        quads(ui).into_iter().find(|q| q.rect.height() == 2.0 && fill(q).a > 0.5).expect("marker").rect
    };
    let first = marker(&ui);
    let mut t = 0.0;
    selected.set(1);
    ui.update();
    frames(&mut ui, &mut t, 3);
    let mid = marker(&ui);
    assert!(mid.x() > first.x(), "on its way to the other tab");
    above.set(80.0);
    ui.update();
    let along = marker(&ui);
    assert!((along.x() - mid.x()).abs() < 0.01, "{mid:?} to {along:?}: still on its way");
    assert!((along.y() - mid.y() - 80.0).abs() < 0.01, "{mid:?} to {along:?}: down with the bar at once");
    settle(&mut ui, &mut t);
    let last = marker(&ui);
    assert!(mid.x() < last.x() && last.y() == first.y() + 80.0, "{last:?}");
    // Both in one build: it slides from tab to tab, and the bar takes it along.
    selected.set(0);
    above.set(0.0);
    ui.update();
    frames(&mut ui, &mut t, 3);
    let back = marker(&ui);
    assert!((back.y() - first.y()).abs() < 0.01, "{back:?}");
    assert!(back.x() > first.x() && back.x() < last.x(), "{back:?}");
}

#[test]
fn toasts_at_the_bottom_still_slide_to_make_room() {
    let toasts = Toasts::new();
    let mut ui = running(VStack::new((Toaster::new(toasts.clone()),)));
    let mut t = 0.0;
    let top_card =
        |ui: &Ui| quads(ui).into_iter().map(|q| q.rect).find(|rect| rect.width() == 360.0).expect("a toast");
    toasts.show_until_closed("Saved", "The first one.", Tone::Success);
    settle(&mut ui, &mut t);
    let alone = top_card(&ui);
    toasts.show_until_closed("Sent", "The second one.", Tone::Success);
    ui.update();
    frames(&mut ui, &mut t, 3);
    let moving = top_card(&ui);
    settle(&mut ui, &mut t);
    let above = top_card(&ui);
    assert!(above.y() < alone.y() - alone.height(), "{alone:?} to {above:?}: over the new one");
    assert!(moving.y() < alone.y() && moving.y() > above.y(), "on its way: {moving:?}");
}

#[test]
fn the_dots_of_a_carousel_go_along_when_it_moves() {
    let above = State::new(0.0_f32);
    let slides = ["a", "b", "c"].map(|word| -> AnyView { Box::new(Text::new(word)) });
    let mut ui = running(After(Axis::Vertical, above.clone(), Carousel::new(slides.into())));
    let dots = |ui: &Ui| -> Vec<Rect> {
        quads(ui).into_iter().map(|q| q.rect).filter(|rect| rect.height() == 8.0).collect()
    };
    settle(&mut ui, &mut 0.0);
    let down: Vec<Rect> = dots(&ui).iter().map(|dot| dot.translate(Point::new(0.0, 80.0))).collect();
    assert_eq!(down.len(), 3);
    above.set(80.0);
    ui.update();
    assert!(!ui.is_animating());
    assert_eq!(dots(&ui), down);
}

#[cfg(feature = "charts")]
#[test]
fn the_hint_of_a_chart_goes_along_with_a_chart_that_moves() {
    use ravenrs_core::{Key, Modifiers};
    let above = State::new(40.0_f32);
    let chart = Chart::new(ChartKind::Bar).categories(["A", "B", "C"]).series("S", [1.0, 3.0, 2.0]);
    let mut ui = running(After(Axis::Vertical, above.clone(), chart));
    let mut t = 0.0;
    for key in [Key::Tab, Key::ArrowRight] {
        ui.handle_event(&Event::KeyDown { key, modifiers: Modifiers::default() });
        ui.update();
    }
    settle(&mut ui, &mut t);
    let hint = |ui: &Ui| quads(ui).into_iter().find(|q| q.shadow.is_some()).expect("the hint").rect;
    let before = hint(&ui);
    above.set(100.0);
    ui.update();
    let after = hint(&ui);
    assert!(!ui.is_animating());
    assert_eq!((after.x(), after.y()), (before.x(), before.y() + 60.0));
}

#[test]
fn a_dock_tab_still_slides_to_make_room_for_the_one_dragged() {
    let layout = State::new(DockLayout::new().center(DockNode::tabs(["photo", "layers"])));
    let panels = vec![DockPanel::new("photo", "Photo"), DockPanel::new("layers", "Layers")];
    let content = |id: &str| -> AnyView { Box::new(Text::new(id.to_owned())) };
    let mut ui = running(DockArea::new(layout.binding(), panels, content).height(600.0));
    let mut t = 0.0;
    frames(&mut ui, &mut t, 6);
    let place = |ui: &mut Ui, name: &str| {
        let tree = ui.access_tree();
        let tab = tree.nodes.iter().find(|n| n.role == Role::Tab && n.name.as_deref() == Some(name));
        tab.expect("the tab").bounds
    };
    let (photo, layers) = (place(&mut ui, "Photo"), place(&mut ui, "Layers"));
    // The open tab is the one with a ground of its own.
    let ground = Theme::raven_dark().color(Semantic::Surface);
    let shown = |ui: &Ui| {
        let open = quads(ui).into_iter().find(|q| fill(q) == ground && q.rect.height() == photo.height());
        open.expect("the open tab").rect.x()
    };
    let hold = layers.center();
    ui.handle_event(&Event::PointerMove { position: hold });
    ui.handle_event(&Event::PointerDown { position: hold, button: PointerButton::Primary });
    ui.update();
    // Far enough to be a drag, still in its own place, and then over the first tab.
    for x in [hold.x - 6.0, photo.x() + 2.0] {
        ui.handle_event(&Event::PointerMove { position: Point::new(x, hold.y) });
        frames(&mut ui, &mut t, 2);
    }
    let there = place(&mut ui, "Photo").x();
    let mid = shown(&ui);
    assert!(there > photo.x(), "it makes room: {there}");
    assert!(mid > photo.x() && mid < there, "on its way: {mid}");
    frames(&mut ui, &mut t, 12);
    assert_eq!(shown(&ui), there);
}

#[test]
fn reduced_motion_stops_travel_but_keeps_fades() {
    let on = State::new(false);
    let open = State::new(false);
    let mut ui = running(VStack::new((Toggle::new(on.binding()), Dialog::new(open.binding(), "Hi"))));
    ui.set_reduced_motion(true);
    ui.update();
    let track = quads(&ui)[0].rect;
    let thumb = |ui: &Ui| quads(ui).iter().find(|q| fill(q) == Color::WHITE).expect("thumb").rect;
    let mut t = 0.0;
    click(&mut ui, track.center());
    ui.update();
    let end = thumb(&ui);
    assert!((end.max_x() - (track.max_x() - 3.0)).abs() < 0.01, "lands at once");
    settle(&mut ui, &mut t);
    open.set(true);
    ui.update();
    let scrim = quads(&ui).into_iter().find(|q| q.rect.width() >= 800.0).expect("backdrop");
    let full = Theme::raven_dark().color(Semantic::Scrim).a;
    assert!(fill(&scrim).a < full * 0.5, "the fade still plays");
    let card = quads(&ui).into_iter().find(|q| q.shadow.is_some()).expect("card");
    settle(&mut ui, &mut t);
    let done = quads(&ui).into_iter().find(|q| q.shadow.is_some()).expect("card");
    assert_eq!(card.rect, done.rect, "but nothing moves or scales");
}

#[test]
fn live_drawing_paints_without_rebuilding_and_is_capped() {
    let builds = Rc::new(Cell::new(0));
    let mut ui = running(Counting(Spinner::new(), builds.clone()));
    let built = builds.get();
    let first = ui.scene().primitives().to_vec();
    assert!(!ui.needs_redraw(), "waits for the next tick");
    let wake = ui.next_wake().expect("scheduled");
    assert!(wake <= FRAME + 1e-9);
    ui.set_time(wake);
    assert!(ui.needs_redraw());
    ui.update();
    assert_eq!(builds.get(), built);
    assert_ne!(ui.scene().primitives(), &first[..], "it moved");
}

#[test]
fn live_drawing_stops_under_reduced_motion() {
    let mut ui = running(Skeleton::line(20.0));
    ui.set_reduced_motion(true);
    ui.update();
    assert_eq!(ui.next_wake(), None);
    assert!(!ui.needs_redraw());
}

#[test]
fn a_theme_change_crossfades_the_whole_picture_and_lands_on_the_new_tokens() {
    let mut ui = running(Button::new("Save"));
    let mut t = 0.0;
    settle(&mut ui, &mut t);
    let light = Theme::raven_light();
    let old_canvas = Theme::raven_dark().color(Semantic::Canvas);
    ui.set_theme(light);
    ui.update();
    assert!(ui.is_animating());
    let cover = quads(&ui).into_iter().find(|q| q.rect.width() >= 800.0).expect("old picture");
    assert_eq!(fill(&cover).r, old_canvas.r, "starts showing the old theme");
    settle(&mut ui, &mut t);
    assert_eq!(ui.scene().clear_color(), light.color(Semantic::Canvas));
    assert_eq!(fill(&quads(&ui)[0]), light.color(Semantic::Accent));
    assert_eq!(quads(&ui).len(), 1);
}

#[test]
fn without_a_clock_everything_lands_at_once() {
    let open = State::new(false);
    let mut ui = Ui::new(VStack::new((Dialog::new(open.binding(), "Hi"),)), Theme::raven_dark());
    ui.update();
    open.set(true);
    ui.update();
    assert!(!ui.is_animating());
    open.set(false);
    ui.update();
    assert!(quads(&ui).is_empty());
    ui.update(); // Focus goes back to where it was.
    assert!(!ui.needs_redraw());
}

#[test]
fn collapse_animates_height_and_unbuilds_when_closed() {
    let open = State::new(false);
    let o = open.clone();
    struct Page(State<bool>);
    impl View for Page {
        fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
            let body = VStack::new((Text::new("line"), Text::new("line"), Text::new("line")));
            let collapse = cx.child(&Collapse::new(self.0.get(), body));
            let below = cx.container(
                LayoutStyle { height: Some(10.0), width: Some(10.0), ..LayoutStyle::leaf() },
                &[],
                Paint::Quad(QuadPaint::new(Color::WHITE)),
            );
            cx.container(LayoutStyle::stack(Axis::Vertical), &[collapse, below], Paint::None)
        }
    }
    let mut ui = running(Page(o));
    let y = |ui: &Ui| quads(ui).first().expect("marker below").rect.y();
    let closed = y(&ui);
    let mut t = 0.0;
    open.set(true);
    ui.update();
    frames(&mut ui, &mut t, 6);
    let mid = y(&ui);
    assert!(mid > closed, "pushes what is below");
    settle(&mut ui, &mut t);
    let full = y(&ui);
    assert!(mid < full);
    assert!(!ui.needs_redraw());
    open.set(false);
    ui.update();
    settle(&mut ui, &mut t);
    assert_eq!(y(&ui), closed);
    let glyphs = ui.scene().primitives().iter().filter(|p| matches!(p, Primitive::Glyphs(_))).count();
    assert_eq!(glyphs, 0);
}

#[test]
fn effects_and_exits_are_available_to_third_party_views() {
    struct Mine(State<bool>);
    impl View for Mine {
        fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
            let node = cx.container(
                LayoutStyle { width: Some(10.0), height: Some(10.0), ..LayoutStyle::leaf() },
                &[],
                Paint::Quad(QuadPaint::new(Color::WHITE)),
            );
            let e = if self.0.get() { Effect::moved(100.0, 0.0) } else { Effect::IDENTITY };
            cx.motion(node, Motion::new().effect(e, Transition::base()));
            node
        }
    }
    let on = State::new(false);
    let o = on.clone();
    let mut ui = running(Mine(o));
    let x = |ui: &Ui| quads(ui)[0].rect.x();
    let start = x(&ui);
    let mut t = 0.0;
    on.set(true);
    ui.update();
    frames(&mut ui, &mut t, 6);
    assert!(x(&ui) > start && x(&ui) < start + 100.0);
    settle(&mut ui, &mut t);
    assert_eq!(x(&ui), start + 100.0);
}

#[test]
fn a_dialog_stays_solid_while_it_opens_and_only_its_backdrop_fades() {
    let theme = Theme::raven_light();
    let white = theme.color(Semantic::SurfaceElevated);
    let open = State::new(false);
    let dialog = Dialog::new(open.binding(), "Title").content(Text::new("Body"));
    let mut ui = Ui::new(dialog, theme);
    ui.set_viewport(Size::new(800.0, 600.0), 1.0);
    ui.set_time(0.0);
    ui.update();
    open.set(true);
    ui.update();
    ui.set_time(0.05);
    ui.update();
    let panels: Vec<Color> = quads(&ui)
        .iter()
        .filter(|q| q.rect.width() > 200.0 && q.rect.width() < 700.0)
        .filter_map(|q| if let Brush::Solid(c) = q.fill { Some(c) } else { None })
        .collect();
    assert!(panels.contains(&white), "the panel is at full strength in mid-flight: {panels:?}");
}

#[test]
fn a_dialog_opens_without_a_long_tail_and_leaves_as_one_surface() {
    let open = State::new(false);
    let shown = open.clone();
    let view = view_fn(move || {
        Dialog::new(shown.binding(), "Title").content(Text::new("Inside")).action(Button::new("Save"))
    });
    let mut ui = Ui::new(view, Theme::raven_dark());
    ui.set_viewport(Size::new(800.0, 600.0), 1.0);
    let mut now = 0.0;
    ui.set_time(now);
    ui.update();
    let frame = |ui: &mut Ui, now: &mut f64| {
        *now += 1.0 / 60.0;
        ui.set_time(*now);
        ui.update();
    };
    frame(&mut ui, &mut now);

    open.set(true);
    frame(&mut ui, &mut now);
    let mut frames = 0;
    while ui.is_animating() && frames < 120 {
        frame(&mut ui, &mut now);
        frames += 1;
    }
    assert!(frames <= 20, "it settles at once, and text does not shiver: {frames} frames");

    open.set(false);
    frame(&mut ui, &mut now);
    let mut faded_content_over_a_solid_panel = false;
    for _ in 0..30 {
        frame(&mut ui, &mut now);
        let alphas: Vec<f32> = ui
            .scene()
            .primitives()
            .iter()
            .filter_map(|p| match p {
                ravenrs_core::Primitive::Glyphs(g) => Some(g.color.a),
                _ => None,
            })
            .collect();
        if alphas.iter().any(|a| *a > 0.05 && *a < 0.9) {
            faded_content_over_a_solid_panel = true;
        }
    }
    assert!(faded_content_over_a_solid_panel, "its content fades on the way out");
    assert!(!ui.is_animating(), "and then it is gone");
}
