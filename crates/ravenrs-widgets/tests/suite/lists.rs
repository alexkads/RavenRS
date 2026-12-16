//! Long lists: each test fails if its feature is removed.
#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test helpers fail loudly")]

use super::lists_support;

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use ravenrs_core::{ImageData, Key, Modifiers, Point, Primitive, Role, Size};
use ravenrs_reactive::State;
use ravenrs_widgets::*;

use lists_support::*;

fn height_of(index: usize) -> f32 {
    20.0 + (index % 5) as f32 * 30.0
}

fn tall_list(count: usize) -> VirtualList {
    VirtualList::new(count, |i| Tall(format!("row {i}"), height_of(i))).height(300.0).key(|i| i as u64)
}

#[test]
fn only_what_shows_is_built() {
    let mut ui = ui(tall_list(10_000));
    assert!(has(&mut ui, "row 0"));
    assert!(!has(&mut ui, "row 500"));
    assert!(ui.element_count() < 200, "built {} elements", ui.element_count());
    assert_eq!(of_role(&mut ui, Role::List)[0].description.as_deref(), Some("10000"));
}

#[test]
fn rows_are_placed_by_their_measured_height() {
    let mut ui = ui(tall_list(100));
    let mut y = |i: usize| named(&mut ui, &format!("row {i}")).bounds.y();
    for i in 1..4 {
        assert!((y(i) - y(i - 1) - height_of(i - 1)).abs() < 0.5, "row {i}");
    }
}

#[test]
fn scrolling_reaches_the_last_row_with_a_true_length() {
    let mut ui = ui(tall_list(1000));
    tab_to(&mut ui, "List");
    press(&mut ui, Key::End, Modifiers::default());
    settle(&mut ui);
    let last = named(&mut ui, "row 999");
    let bottom = last.bounds.y() + last.bounds.height();
    assert!(bottom <= 300.5 && bottom > 200.0, "last row ends at {bottom}");
}

#[test]
fn jump_goes_to_a_row_and_stays_on_it_as_the_rows_above_are_measured() {
    let target = State::new(None::<usize>);
    let mut ui = ui(tall_list(5000).scroll_to(target.binding()));
    target.set(Some(4000));
    settle(&mut ui);
    assert_eq!(target.get(), None);
    assert!(named(&mut ui, "row 4000").bounds.y().abs() < 1.0, "{:?}", named(&mut ui, "row 4000").bounds);
}

#[test]
fn a_fixed_height_needs_no_measuring_and_scrolls_by_arithmetic() {
    let target = State::new(None::<usize>);
    let mut ui = ui(VirtualList::new(10_000, |i| Tall(format!("row {i}"), 30.0))
        .row_height(30.0)
        .height(300.0)
        .scroll_to(target.binding()));
    target.set(Some(5000));
    settle(&mut ui);
    assert!(named(&mut ui, "row 5000").bounds.y().abs() < 0.5);
    assert!((named(&mut ui, "row 5001").bounds.y() - 30.0).abs() < 0.5);
}

/// Rows that come from the app, which can grow on either side.
fn keyed_rows(rows: State<Vec<u64>>) -> impl View {
    view_fn(move || {
        let shown = rows.get();
        let (keys, count) = (shown.clone(), shown.len());
        VirtualList::new(count, move |i| Tall(format!("row {}", shown[i]), 40.0))
            .key(move |i| keys[i])
            .estimated_height(40.0)
            .height(300.0)
    })
}

#[test]
fn rows_entering_above_leave_what_is_on_screen_still() {
    let rows = State::new((100..300).collect::<Vec<u64>>());
    let mut ui = ui(keyed_rows(rows.clone()));
    wheel(&mut ui, Point::new(100.0, 100.0), Point::new(0.0, -800.0));
    let before = named(&mut ui, "row 125").bounds.y();
    rows.update(|v| {
        for key in (50..100).rev() {
            v.insert(0, key);
        }
    });
    settle(&mut ui);
    let after = named(&mut ui, "row 125").bounds.y();
    assert!((before - after).abs() < 1.0, "moved from {before} to {after}");
}

#[test]
fn following_the_end_keeps_new_rows_in_view_until_the_user_scrolls_away() {
    let rows = State::new((0..50).collect::<Vec<u64>>());
    let list = {
        let rows = rows.clone();
        view_fn(move || {
            let shown = rows.get();
            let (keys, count) = (shown.clone(), shown.len());
            VirtualList::new(count, move |i| Tall(format!("row {}", shown[i]), 40.0))
                .key(move |i| keys[i])
                .height(300.0)
                .follow_end(true)
        })
    };
    let mut ui = ui(list);
    assert!(has(&mut ui, "row 49"), "it starts at the end");
    rows.update(|v| v.push(50));
    settle(&mut ui);
    let last = named(&mut ui, "row 50");
    assert!((last.bounds.y() + 40.0 - 300.0).abs() < 1.0, "{:?}", last.bounds);
    wheel(&mut ui, Point::new(100.0, 100.0), Point::new(0.0, 400.0));
    rows.update(|v| v.push(51));
    settle(&mut ui);
    assert!(!has(&mut ui, "row 51"), "scrolled away, it stays put");
}

#[test]
fn arrows_select_and_reveal_and_enter_activates() {
    let selected = State::new(None::<usize>);
    let opened = Rc::new(Cell::new(None));
    let seen = opened.clone();
    let mut ui = ui(VirtualList::new(100, |i| Tall(format!("row {i}"), 50.0))
        .row_height(50.0)
        .height(200.0)
        .selection(selected.binding())
        .on_activate(move |i| seen.set(Some(i))));
    tab_to(&mut ui, "List");
    for _ in 0..8 {
        press(&mut ui, Key::ArrowDown, Modifiers::default());
    }
    assert_eq!(selected.get(), Some(8));
    assert!(named(&mut ui, "row 8").bounds.y() < 200.0 - 49.0);
    press(&mut ui, Key::Enter, Modifiers::default());
    assert_eq!(opened.get(), Some(8));
    press(&mut ui, Key::Home, Modifiers::default());
    assert_eq!(selected.get(), Some(0));
    assert!(has(&mut ui, "row 0"));
    let items = of_role(&mut ui, Role::ListItem);
    assert!(items.iter().any(|n| n.selected == Some(true)));
}

#[test]
fn a_list_with_nothing_to_select_scrolls_from_the_keyboard() {
    let mut ui = ui(tall_list(500));
    tab_to(&mut ui, "List");
    press(&mut ui, Key::PageDown, Modifiers::default());
    press(&mut ui, Key::PageDown, Modifiers::default());
    assert!(!has(&mut ui, "row 0"));
    press(&mut ui, Key::Home, Modifiers::default());
    assert!(has(&mut ui, "row 0"));
}

#[test]
fn nothing_to_show_and_no_room_are_not_a_problem() {
    let mut ui = ui(VirtualList::new(0, |i| Tall(format!("row {i}"), 30.0)).height(100.0));
    tab_to(&mut ui, "List");
    press(&mut ui, Key::ArrowDown, Modifiers::default());
    let selection = State::new(BTreeSet::new());
    let mut strip = self::ui(
        Filmstrip::new(0, |_: FilmstripCell| Tall(String::new(), 1.0)).selection(selection.binding()),
    );
    assert!(cells(&mut strip).is_empty());
    tab_to(&mut strip, "Thumbnails");
    press(&mut strip, Key::End, Modifiers::default());
    strip.set_viewport(Size::new(0.0, 0.0), 1.0);
    settle(&mut strip);
    let document = PagedDocumentView::new(0, |_| Size::new(1.0, 1.0), |_| None);
    let mut empty = self::ui(document);
    settle(&mut empty);
}

#[test]
fn it_says_which_rows_show() {
    let seen = Rc::new(RefCell::new(0..0));
    let out = seen.clone();
    let mut ui = ui(tall_list(500).on_visible(move |range| *out.borrow_mut() = range));
    assert_eq!(seen.borrow().start, 0);
    wheel(&mut ui, Point::new(100.0, 100.0), Point::new(0.0, -2000.0));
    assert!(seen.borrow().start > 10, "{:?}", seen.borrow());
}

fn strip(selection: &State<BTreeSet<usize>>, mode: SelectionMode) -> Filmstrip {
    Filmstrip::new(3000, |cell: FilmstripCell| Tall(format!("photo {}", cell.index), 60.0))
        .cell_name(|i| format!("cell {i}"))
        .selection(selection.binding())
        .mode(mode)
        .cell_width(100.0)
        .height(80.0)
}

fn cells(ui: &mut Ui) -> Vec<ravenrs_core::AccessNode> {
    of_role(ui, Role::ListBoxOption)
}

#[test]
fn a_strip_builds_little_however_long_it_is() {
    let selection = State::new(BTreeSet::new());
    let mut ui = ui(strip(&selection, SelectionMode::Single));
    assert!(cells(&mut ui).len() < 16, "{}", cells(&mut ui).len());
    assert!(has(&mut ui, "photo 0"));
    assert!(!has(&mut ui, "photo 2000"));
}

#[test]
fn modifiers_choose_how_a_click_selects() {
    let selection = State::new(BTreeSet::new());
    let mut ui = ui(strip(&selection, SelectionMode::Multiple));
    let at = |ui: &mut Ui, i: usize| center(&named(ui, &format!("cell {i}")));
    let first = at(&mut ui, 1);
    click_at(&mut ui, first, Modifiers::default());
    assert_eq!(selection.get(), BTreeSet::from([1]));
    let third = at(&mut ui, 3);
    click_at(&mut ui, third, ctrl());
    assert_eq!(selection.get(), BTreeSet::from([1, 3]));
    let fifth = at(&mut ui, 5);
    click_at(&mut ui, fifth, shift());
    assert_eq!(selection.get(), BTreeSet::from([3, 4, 5]));
    let again = at(&mut ui, 4);
    click_at(&mut ui, again, Modifiers::default());
    assert_eq!(selection.get(), BTreeSet::from([4]));
    assert_eq!(named(&mut ui, "cell 4").selected, Some(true));
}

#[test]
fn single_selection_ignores_the_modifiers() {
    let selection = State::new(BTreeSet::new());
    let mut ui = ui(strip(&selection, SelectionMode::Single));
    let one = center(&named(&mut ui, "cell 1"));
    let two = center(&named(&mut ui, "cell 2"));
    click_at(&mut ui, one, Modifiers::default());
    click_at(&mut ui, two, ctrl());
    assert_eq!(selection.get(), BTreeSet::from([2]));
}

#[test]
fn the_keyboard_walks_the_strip_and_keeps_the_selection_in_view() {
    let selection = State::new(BTreeSet::new());
    let mut ui = ui(strip(&selection, SelectionMode::Multiple));
    tab_to(&mut ui, "Thumbnails");
    press(&mut ui, Key::End, Modifiers::default());
    assert_eq!(selection.get(), BTreeSet::from([2999]));
    assert!(has(&mut ui, "cell 2999"), "the end came into view");
    let bounds = named(&mut ui, "cell 2999").bounds;
    assert!(bounds.max_x() <= 800.5, "{bounds:?}");
    press(&mut ui, Key::ArrowLeft, shift());
    assert_eq!(selection.get(), BTreeSet::from([2998, 2999]));
    press(&mut ui, Key::Home, Modifiers::default());
    assert_eq!(selection.get(), BTreeSet::from([0]));
    assert!(has(&mut ui, "cell 0"));
    press(&mut ui, Key::ArrowRight, ctrl());
    assert_eq!(selection.get(), BTreeSet::from([0]), "Ctrl moves without selecting");
    press(&mut ui, Key::Space, Modifiers::default());
    assert_eq!(selection.get(), BTreeSet::from([0, 1]));
    press(&mut ui, Key::Character("a".into()), ctrl());
    assert_eq!(selection.get().len(), 3000);
}

#[test]
fn a_selection_changed_from_outside_comes_into_view() {
    let selection = State::new(BTreeSet::new());
    let mut ui = ui(strip(&selection, SelectionMode::Single));
    selection.set(BTreeSet::from([1500]));
    settle(&mut ui);
    assert!(has(&mut ui, "cell 1500"));
}

#[test]
fn arrows_show_only_on_the_ends_with_more_and_move_the_strip() {
    let selection = State::new(BTreeSet::new());
    let mut ui = ui(strip(&selection, SelectionMode::Single));
    assert!(!has(&mut ui, "Scroll back"));
    let forward = center(&named(&mut ui, "Scroll forward"));
    click_at(&mut ui, forward, Modifiers::default());
    assert!(has(&mut ui, "Scroll back"));
    assert!(!has(&mut ui, "cell 0"));
}

#[test]
fn a_plain_wheel_moves_the_strip_sideways() {
    let selection = State::new(BTreeSet::new());
    let mut ui = ui(strip(&selection, SelectionMode::Single));
    wheel(&mut ui, Point::new(300.0, 30.0), Point::new(0.0, -1500.0));
    assert!(!has(&mut ui, "cell 0"));
}

#[test]
fn each_cell_is_told_its_state() {
    let selection = State::new(BTreeSet::from([2]));
    let told = Rc::new(RefCell::new(Vec::new()));
    let out = told.clone();
    let mut ui = ui(Filmstrip::new(5, move |cell: FilmstripCell| {
        out.borrow_mut().push((cell.index, cell.selected));
        Tall(String::new(), 10.0)
    })
    .selection(selection.binding()));
    settle(&mut ui);
    assert!(told.borrow().contains(&(2, true)));
    assert!(told.borrow().contains(&(1, false)));
}

fn document(
    page: &State<usize>,
    zoom: &State<ZoomView>,
    asked: Rc<RefCell<BTreeSet<usize>>>,
) -> PagedDocumentView {
    let picture = ImageData::from_fn(8, 8, |_, _| ravenrs_core::Color::rgb(1.0, 1.0, 1.0)).unwrap();
    PagedDocumentView::new(
        200,
        |_| Size::new(400.0, 500.0),
        move |index| {
            asked.borrow_mut().insert(index);
            (index != 1).then(|| picture.clone())
        },
    )
    .page(page.binding())
    .zoom(zoom.binding())
    .height(600.0)
}

/// A page, not the line in the bar that says the same.
fn sheet(ui: &mut Ui, name: &str) -> ravenrs_core::AccessNode {
    of_role(ui, Role::Image).into_iter().find(|n| n.name.as_deref() == Some(name)).expect("that page")
}

#[test]
fn only_the_pages_that_show_are_asked_for() {
    let (page, zoom) = (State::new(0), State::new(ZoomView::at(1.0)));
    let asked = Rc::new(RefCell::new(BTreeSet::new()));
    let mut ui = ui(document(&page, &zoom, asked.clone()));
    assert!(asked.borrow().contains(&0));
    assert!(asked.borrow().len() < 12, "{:?}", asked.borrow());
    assert!(has(&mut ui, "Page 1 of 200"));
}

#[test]
fn the_page_follows_the_scroll_and_going_to_a_page_scrolls() {
    let (page, zoom) = (State::new(0), State::new(ZoomView::at(1.0)));
    let mut ui = ui(document(&page, &zoom, Rc::default()));
    page.set(100);
    settle(&mut ui);
    assert!(has(&mut ui, "Page 101 of 200"));
    assert_eq!(page.get(), 100, "going there does not move the page again");
    wheel(&mut ui, Point::new(400.0, 300.0), Point::new(0.0, -1100.0));
    assert_eq!(page.get(), 102);
}

#[test]
fn a_document_takes_the_room_of_its_parent_and_scrolls_inside_it() {
    let picture = ImageData::from_fn(8, 8, |_, _| ravenrs_core::Color::rgb(1.0, 1.0, 1.0)).unwrap();
    let page = State::new(0);
    let mut ui = ui(PagedDocumentView::new(40, |_| Size::new(400.0, 500.0), move |_| Some(picture.clone()))
        .page(page.binding()));
    wheel(&mut ui, Point::new(400.0, 300.0), Point::new(0.0, -5000.0));
    assert!(page.get() > 3, "{}", page.get());
}

#[test]
fn the_bar_and_the_keys_change_the_page_and_the_zoom() {
    let (page, zoom) = (State::new(0), State::new(ZoomView::at(1.0)));
    let mut ui = ui(document(&page, &zoom, Rc::default()));
    let next = center(&named(&mut ui, "Next page"));
    click_at(&mut ui, next, Modifiers::default());
    assert_eq!(page.get(), 1);
    let more = center(&named(&mut ui, "Zoom in"));
    click_at(&mut ui, more, Modifiers::default());
    assert!(zoom.get().scale > 1.0);
    let width = sheet(&mut ui, "Page 2 of 200").bounds.width();
    assert!((width - 400.0 * zoom.get().scale).abs() < 1.0, "{width}");
    tab_to(&mut ui, "Document");
    press(&mut ui, Key::PageDown, Modifiers::default());
    assert_eq!(page.get(), 2);
    press(&mut ui, Key::End, Modifiers::default());
    assert_eq!(page.get(), 199);
    let before = zoom.get().scale;
    press(&mut ui, Key::Character("-".into()), Modifiers::default());
    assert!(zoom.get().scale < before);
    press(&mut ui, Key::Character("0".into()), Modifiers::default());
    assert!(zoom.get().fit);
}

#[test]
fn the_fit_follows_the_width_of_the_view() {
    let (page, zoom) = (State::new(0), State::new(ZoomView::fit()));
    let mut ui = ui(document(&page, &zoom, Rc::default()));
    let wide = sheet(&mut ui, "Page 1 of 200").bounds.width();
    assert!((wide - (800.0 - 32.0)).abs() < 2.0, "{wide}");
    assert!((zoom.get().scale - 768.0 / 400.0).abs() < 0.01);
    ui.set_viewport(Size::new(500.0, 600.0), 1.0);
    settle(&mut ui);
    let narrow = sheet(&mut ui, "Page 1 of 200").bounds.width();
    assert!((narrow - (500.0 - 32.0)).abs() < 2.0, "{narrow}");
}

#[test]
fn a_page_without_its_picture_keeps_its_place() {
    let (page, zoom) = (State::new(0), State::new(ZoomView::at(1.0)));
    let mut ui = ui(document(&page, &zoom, Rc::default()));
    let pictures = ui.scene().primitives().iter().filter(|p| matches!(p, Primitive::Image(_))).count();
    assert!(pictures >= 1);
    assert!((sheet(&mut ui, "Page 2 of 200").bounds.height() - 500.0).abs() < 1.0);
}

/// A measured list keeps the frames of the rows near the view, not of every row it ever showed.
#[test]
fn a_measured_list_does_not_remember_every_row_it_ever_showed() {
    let list = VirtualList::new(5_000, |_| Text::new("row")).height(300.0).key(|i| i as u64);
    let mut ui = Ui::new(list, ravenrs_style::Theme::raven_dark());
    ui.set_viewport(Size::new(400.0, 400.0), 1.0);
    ui.update();
    ui.update();
    let at_rest = ui.scroll_state().viewports.len();
    assert!(at_rest > 1, "a measured row reports its frame, or this test proves nothing");
    for _ in 0..100 {
        ui.handle_event(&ravenrs_core::Event::Scroll {
            position: Point::new(100.0, 100.0),
            delta: Point::new(0.0, -600.0),
        });
        ui.update();
        ui.update();
    }
    assert!(ui.scroll_state().offsets.values().any(|o| o.y > 10_000.0), "the list did scroll");
    let scrolled = ui.scroll_state().viewports.len();
    assert!(scrolled <= at_rest + 4, "{scrolled} frames kept, {at_rest} at rest");
}

fn history(opened: &Rc<RefCell<Vec<u64>>>) -> Chronology {
    let log = opened.clone();
    Chronology::new(vec![
        ChronologyItem::new(1, "02/03/2024", "Batismo").tone(Tone::Accent),
        ChronologyItem::new(2, "10/08/2025", "Membro ativo")
            .detail("Pela assembleia")
            .badge("Aprovado")
            .tone(Tone::Success),
        ChronologyItem::new(3, "14/11/2026", "Transferência"),
    ])
    .label("Marcos")
    .on_open(move |id| log.borrow_mut().push(id))
}

#[test]
fn a_chronology_is_a_list_of_moments_that_open_and_go_by_the_arrows() {
    let opened = Rc::new(RefCell::new(Vec::new()));
    let mut ui = ui(history(&opened));
    let list = of_role(&mut ui, Role::List);
    assert_eq!(list[0].name.as_deref(), Some("Marcos"));
    let items = of_role(&mut ui, Role::ListItem);
    let names: Vec<_> = items.iter().filter_map(|n| n.name.clone()).collect();
    assert_eq!(names, ["Batismo", "Membro ativo", "Transferência"], "in the order given");
    assert_eq!(items[1].description.as_deref(), Some("10/08/2025 · Pela assembleia · Aprovado"));
    assert!(!has(&mut ui, "Aprovado"), "the parts are heard with their item, not apart");
    // The dates go down the left, each above the next.
    assert!(items[0].bounds.y() < items[1].bounds.y() && items[1].bounds.y() < items[2].bounds.y());

    click_at(&mut ui, center(&items[1]), Modifiers::default());
    assert_eq!(*opened.borrow(), [2], "a click opens it");
    tab_to(&mut ui, "Batismo");
    press(&mut ui, Key::ArrowDown, Modifiers::default());
    assert_eq!(focused_name(&mut ui).as_deref(), Some("Membro ativo"));
    press(&mut ui, Key::ArrowDown, Modifiers::default());
    press(&mut ui, Key::ArrowDown, Modifiers::default());
    assert_eq!(focused_name(&mut ui).as_deref(), Some("Transferência"), "it stops at the last");
    press(&mut ui, Key::ArrowUp, Modifiers::default());
    press(&mut ui, Key::Enter, Modifiers::default());
    assert_eq!(*opened.borrow(), [2, 2], "Enter opens the one with the focus");
}

#[test]
fn a_chronology_draws_a_mark_in_each_tone_and_a_line_between_them() {
    let opened = Rc::new(RefCell::new(Vec::new()));
    let ui = ui(history(&opened));
    let theme = ravenrs_style::Theme::raven_dark();
    let quads: Vec<_> = ui
        .scene()
        .primitives()
        .iter()
        .filter_map(|p| if let Primitive::Quad(q) = p { Some(*q) } else { None })
        .collect();
    let marks: Vec<_> = quads.iter().filter(|q| q.rect.width() == 10.0 && q.rect.height() == 10.0).collect();
    assert_eq!(marks.len(), 3, "one mark each");
    assert_eq!(marks[0].fill, Tone::Accent.color(&theme).into());
    assert_eq!(marks[2].fill, Tone::Neutral.color(&theme).into());
    let lines = quads.iter().filter(|q| q.rect.width() == 2.0 && q.rect.height() > 4.0).count();
    assert_eq!(lines, 2, "a line between each two, none after the last");
}

#[test]
fn status_rows_line_up_their_tags_color_their_times_and_quiet_their_titles() {
    use ravenrs_core::Primitive;
    let theme = ravenrs_style::Theme::raven_dark();
    let list = List::new((
        ListItem::new("Read").tag("S1").trailing("4:00").trailing_tone(Tone::Success).done(),
        ListItem::new("Write the long step").tag("S12").icon(IconName::Circle).trailing("19:00"),
    ))
    .compact();
    let mut ui = Ui::new(list, theme);
    ui.set_viewport(ravenrs_core::Size::new(420.0, 300.0), 1.0);
    ui.update();
    let tree = ui.access_tree();
    let first =
        tree.nodes.iter().find(|n| n.name.as_deref() == Some("S1, Read")).expect("the tag before the title");
    assert!(first.description.as_deref().is_some_and(|d| d.contains("4:00")));
    let second =
        tree.nodes.iter().find(|n| n.name.as_deref() == Some("S12, Write the long step")).expect("second");
    let _ = second;
    // The titles start at the same x: the tag column has one width.
    let runs: Vec<(f32, ravenrs_core::Color, usize)> = ui
        .scene()
        .primitives()
        .iter()
        .filter_map(|p| match p {
            Primitive::Glyphs(g) if !g.glyphs.is_empty() => Some((g.glyphs[0].x, g.color, g.glyphs.len())),
            _ => None,
        })
        .collect();
    let read = runs
        .iter()
        .find(|r| r.2 == 4 && r.1 == theme.color(ravenrs_style::Semantic::InkMuted))
        .expect("the quiet title");
    let write = runs
        .iter()
        .find(|r| r.2 == "Write the long step".chars().filter(|c| !c.is_whitespace()).count() || r.2 == 19)
        .expect("the other title");
    assert!((read.0 - write.0).abs() < 0.5, "titles line up: {} and {}", read.0, write.0);
    assert!(
        runs.iter().any(|r| r.1 == theme.color(ravenrs_style::Semantic::Success)),
        "the time in the success color"
    );
}

/// A strip of slides whose order the app keeps, told by `on_reorder` (#1287).
fn slides(order: &State<Vec<usize>>, told: &Rc<RefCell<Vec<(usize, usize)>>>) -> Filmstrip {
    let (shown, names, moved, out) = (order.get(), order.get(), order.clone(), told.clone());
    Filmstrip::new(shown.len(), move |cell: FilmstripCell| {
        Tall(format!("slide {}", shown[cell.index] + 1), 60.0)
    })
    .cell_name(move |i| format!("Slide {}", names[i] + 1))
    .cell_width(80.0)
    .height(80.0)
    .reorderable(true)
    .on_reorder(move |from, to| {
        out.borrow_mut().push((from, to));
        moved.update(|v| {
            let slide = v.remove(from);
            v.insert(to, slide);
        });
    })
}

fn drag(ui: &mut Ui, from: Point, through: &[Point]) -> bool {
    use ravenrs_core::{Event, PointerButton};
    ui.handle_event(&Event::PointerMove { position: from });
    ui.handle_event(&Event::PointerDown { position: from, button: PointerButton::Primary });
    let mut line = false;
    for at in through {
        ui.handle_event(&Event::PointerMove { position: *at });
        ui.update();
        line |= ui
            .scene()
            .primitives()
            .iter()
            .any(|p| matches!(p, Primitive::Quad(q) if q.rect.width() <= 2.0 && q.rect.height() > 40.0));
    }
    let last = *through.last().unwrap_or(&from);
    ui.handle_event(&Event::PointerUp { position: last, button: PointerButton::Primary });
    settle(ui);
    line
}

#[test]
fn a_reorderable_strip_moves_a_cell_by_dragging_with_a_line_where_it_lands() {
    let order = State::new((0..12).collect::<Vec<_>>());
    let told = Rc::new(RefCell::new(Vec::new()));
    let mut ui = ui(slides(&order, &told));
    let (seven, three) = (named(&mut ui, "Slide 7").bounds, named(&mut ui, "Slide 3").bounds);
    let line = drag(&mut ui, seven.center(), &[Point::new(three.x() + 5.0, three.center().y)]);
    assert!(line, "the line where it lands shows while it is held");
    assert_eq!(*told.borrow(), [(6, 2)]);
    assert_eq!(order.get()[2], 6, "slide 7 is third");
    let heard = of_role(&mut ui, Role::Status)
        .iter()
        .any(|n| n.name.as_deref() == Some("Slide 7 moved to position 3 of 12"));
    assert!(heard, "screen readers hear where it went");

    // Let go away from the strip: nothing moves, and no line shows there.
    let four = named(&mut ui, "Slide 4").bounds;
    let away = Point::new(four.x() - 200.0, four.max_y() + 150.0);
    drag(&mut ui, four.center(), &[Point::new(away.x, four.center().y), away]);
    assert_eq!(told.borrow().len(), 1, "called off");
    let shown = ui
        .scene()
        .primitives()
        .iter()
        .any(|p| matches!(p, Primitive::Quad(q) if q.rect.width() <= 2.0 && q.rect.height() > 40.0));
    assert!(!shown, "no line after it is let go");
}

#[test]
fn alt_and_the_arrows_move_the_cell_the_keyboard_is_on_never_to_its_own_place() {
    let order = State::new((0..5).collect::<Vec<_>>());
    let told = Rc::new(RefCell::new(Vec::new()));
    let selection = State::new(BTreeSet::from([0_usize]));
    let mut ui = ui(slides(&order, &told).selection(selection.binding()));
    tab_to(&mut ui, "Thumbnails");
    press(&mut ui, Key::ArrowLeft, alt());
    assert!(told.borrow().is_empty(), "the first has nowhere to go");
    press(&mut ui, Key::ArrowRight, Modifiers::default());
    press(&mut ui, Key::ArrowRight, Modifiers::default());
    press(&mut ui, Key::ArrowLeft, alt());
    assert_eq!(*told.borrow(), [(2, 1)]);
    assert_eq!(selection.get(), BTreeSet::from([1]), "the selection goes with the cell");
    press(&mut ui, Key::End, alt());
    assert_eq!(*told.borrow(), [(2, 1), (1, 4)]);
    press(&mut ui, Key::ArrowRight, alt());
    assert_eq!(told.borrow().len(), 2, "the last has nowhere to go");
    assert!(told.borrow().iter().all(|(from, to)| from != to));
}

#[test]
fn a_strip_that_is_not_reorderable_does_not_move_its_cells() {
    let order = State::new((0..5).collect::<Vec<_>>());
    let told = Rc::new(RefCell::new(Vec::new()));
    let selection = State::new(BTreeSet::from([2_usize]));
    let mut ui = ui(slides(&order, &told).reorderable(false).selection(selection.binding()));
    let (two, one) = (named(&mut ui, "Slide 3").bounds, named(&mut ui, "Slide 1").bounds);
    let line = drag(&mut ui, two.center(), &[Point::new(one.x() + 5.0, one.center().y)]);
    assert!(!line);
    tab_to(&mut ui, "Thumbnails");
    press(&mut ui, Key::ArrowLeft, alt());
    assert!(told.borrow().is_empty(), "no drag and no Alt");
    assert_eq!(named(&mut ui, "Slide 3").description, None, "and no hint of a drag");
}

fn grid(selection: &State<BTreeSet<usize>>, count: usize) -> ImageGrid {
    // 800 wide, cells of 100 and gaps of 10: seven columns.
    ImageGrid::new(count, |cell: ImageGridCell| Tall(format!("picture {}", cell.index), 60.0))
        .cell_name(|i| format!("cell {i}"))
        .selection(selection.binding())
        .cell_size(100.0)
        .spacing(10.0)
}

#[test]
fn a_grid_builds_only_the_rows_that_show() {
    let selection = State::new(BTreeSet::new());
    let mut ui = ui(grid(&selection, 5_000));
    let built = of_role(&mut ui, Role::ListBoxOption).len();
    // 600 high, rows of 110: six in view and the overscan around them, of seven cells each.
    assert!(built > 0 && built <= 7 * 12, "{built}");
    assert!(has(&mut ui, "cell 0"));
    assert!(has(&mut ui, "cell 6"));
    assert!(!has(&mut ui, "cell 4000"));
}

#[test]
fn a_grid_lays_out_as_many_columns_as_fit() {
    let selection = State::new(BTreeSet::new());
    let mut ui = ui(grid(&selection, 50));
    let first = named(&mut ui, "cell 0").bounds;
    let seventh = named(&mut ui, "cell 6").bounds;
    let eighth = named(&mut ui, "cell 7").bounds;
    assert!((seventh.y() - first.y()).abs() < 0.5, "the seventh cell is on the first row");
    assert!(eighth.y() > first.y() + 100.0, "the eighth starts the second row");
    assert!((eighth.x() - first.x()).abs() < 0.5);
}

#[test]
fn a_grid_selects_with_click_shift_and_ctrl() {
    let selection = State::new(BTreeSet::new());
    let mut ui = ui(grid(&selection, 50));
    let at = |ui: &mut Ui, i: usize| center(&named(ui, &format!("cell {i}")));
    let one = at(&mut ui, 1);
    click_at(&mut ui, one, Modifiers::default());
    assert_eq!(selection.get(), BTreeSet::from([1]));
    let nine = at(&mut ui, 9);
    click_at(&mut ui, nine, shift());
    assert_eq!(selection.get(), (1..=9).collect());
    let three = at(&mut ui, 3);
    click_at(&mut ui, three, ctrl());
    assert!(!selection.get().contains(&3));
    assert_eq!(selection.get().len(), 8);
    assert_eq!(named(&mut ui, "cell 9").selected, Some(true));
}

#[test]
fn a_grid_moves_by_rows_and_keeps_the_cell_in_view() {
    let selection = State::new(BTreeSet::from([0]));
    let mut ui = ui(grid(&selection, 5_000));
    tab_to(&mut ui, "Thumbnails");
    press(&mut ui, Key::ArrowDown, Modifiers::default());
    assert_eq!(selection.get(), BTreeSet::from([7]), "down goes a whole row");
    press(&mut ui, Key::ArrowRight, Modifiers::default());
    press(&mut ui, Key::ArrowUp, Modifiers::default());
    assert_eq!(selection.get(), BTreeSet::from([1]));
    press(&mut ui, Key::End, Modifiers::default());
    assert_eq!(selection.get(), BTreeSet::from([4_999]));
    assert!(has(&mut ui, "cell 4999"), "the last cell is brought into view");
    press(&mut ui, Key::Home, Modifiers::default());
    assert!(has(&mut ui, "cell 0"));
    press(&mut ui, Key::Character("a".into()), ctrl());
    assert_eq!(selection.get().len(), 5_000);
}

#[test]
fn the_last_short_row_is_reached_from_above() {
    let selection = State::new(BTreeSet::from([5]));
    // Ten cells: a row of seven and one of three.
    let mut ui = ui(grid(&selection, 10));
    tab_to(&mut ui, "Thumbnails");
    press(&mut ui, Key::ArrowDown, Modifiers::default());
    assert_eq!(selection.get(), BTreeSet::from([9]));
    press(&mut ui, Key::ArrowDown, Modifiers::default());
    assert_eq!(selection.get(), BTreeSet::from([9]), "nothing below the last row");
}

#[test]
fn a_grid_with_no_selection_mode_ignores_clicks_and_keys() {
    let selection = State::new(BTreeSet::new());
    let mut ui = ui(grid(&selection, 50).mode(SelectionMode::None));
    let one = center(&named(&mut ui, "cell 1"));
    click_at(&mut ui, one, Modifiers::default());
    tab_to(&mut ui, "Thumbnails");
    press(&mut ui, Key::ArrowDown, Modifiers::default());
    press(&mut ui, Key::Character("a".into()), ctrl());
    assert!(selection.get().is_empty());
}

#[test]
fn a_grid_zoom_keeps_the_selection() {
    let selection = State::new(BTreeSet::from([30]));
    let size = State::new(100.0_f32);
    let (s, z) = (selection.clone(), size.clone());
    let mut ui = ui(view_fn(move || grid(&s, 500).cell_size(z.get())));
    size.set(200.0);
    settle(&mut ui);
    assert_eq!(selection.get(), BTreeSet::from([30]));
    assert!(has(&mut ui, "cell 30"), "the selected cell stays in view");
    // 800 wide, cells of 200: three to a row now, so 30 starts a row and 33 is under it.
    let row = named(&mut ui, "cell 30").bounds;
    let next = named(&mut ui, "cell 32").bounds;
    let under = named(&mut ui, "cell 33").bounds;
    assert!((next.y() - row.y()).abs() < 0.5);
    assert!(under.y() > row.y() + 150.0 && (under.x() - row.x()).abs() < 0.5);
}

#[test]
fn a_right_click_selects_the_cell_and_asks_for_the_menu() {
    let selection = State::new(BTreeSet::from([1, 2]));
    let asked = Rc::new(Cell::new(None));
    let told = asked.clone();
    let mut ui = ui(grid(&selection, 50).on_context_menu(move |index, _| told.set(Some(index))));
    let two = center(&named(&mut ui, "cell 2"));
    right_click(&mut ui, two);
    assert_eq!(asked.get(), Some(2));
    assert_eq!(selection.get(), BTreeSet::from([1, 2]), "inside the selection, it stays");
    let five = center(&named(&mut ui, "cell 5"));
    right_click(&mut ui, five);
    assert_eq!(asked.get(), Some(5));
    assert_eq!(selection.get(), BTreeSet::from([5]), "outside, the cell is taken alone");
}

#[test]
fn a_grid_says_which_cells_show() {
    let seen = Rc::new(RefCell::new(0..0));
    let out = seen.clone();
    let selection = State::new(BTreeSet::new());
    let mut ui = ui(grid(&selection, 5_000).on_visible(move |range| *out.borrow_mut() = range));
    assert_eq!(seen.borrow().start, 0);
    assert_eq!(seen.borrow().end % 7, 0, "whole rows: {:?}", seen.borrow());
    wheel(&mut ui, Point::new(100.0, 100.0), Point::new(0.0, -3000.0));
    assert!(seen.borrow().start >= 70, "{:?}", seen.borrow());
}

fn right_click(ui: &mut Ui, at: Point) {
    ui.handle_event(&ravenrs_core::Event::PointerMove { position: at });
    ui.handle_event(&ravenrs_core::Event::PointerDown {
        position: at,
        button: ravenrs_core::PointerButton::Secondary,
    });
    ui.handle_event(&ravenrs_core::Event::PointerUp {
        position: at,
        button: ravenrs_core::PointerButton::Secondary,
    });
    settle(ui);
}
