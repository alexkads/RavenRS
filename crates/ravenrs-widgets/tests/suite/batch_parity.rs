//! Behavior of the parity batch: dates, toggles, pagination, context menus,
//! hover cards, sheets, toasts, command palette, combobox, spinner, carousel,
//! splitter, OTP input and form fields.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

use ravenrs_core::{Event, Key, Modifiers, Point, PointerButton, Primitive, Quad, Role, Size};
use ravenrs_reactive::State;
use ravenrs_style::Theme;
use ravenrs_widgets::*;

fn ui(view: impl View + 'static) -> Ui {
    let mut ui = Ui::new(view, Theme::raven_dark());
    ui.set_viewport(Size::new(900.0, 700.0), 1.0);
    ui.update();
    ui
}

fn quads(ui: &Ui) -> Vec<Quad> {
    ui.scene()
        .primitives()
        .iter()
        .filter_map(|p| if let Primitive::Quad(q) = p { Some(*q) } else { None })
        .collect()
}

fn click(ui: &mut Ui, at: Point) {
    ui.handle_event(&Event::PointerMove { position: at });
    ui.handle_event(&Event::PointerDown { position: at, button: PointerButton::Primary });
    ui.handle_event(&Event::PointerUp { position: at, button: PointerButton::Primary });
    ui.update();
    ui.update();
}

fn key(ui: &mut Ui, key: Key, modifiers: Modifiers) {
    ui.handle_event(&Event::KeyDown { key, modifiers });
    ui.update();
    ui.update();
}

fn typ(ui: &mut Ui, text: &str) {
    for c in text.chars() {
        key(ui, Key::Character(c.to_string()), Modifiers::default());
    }
}

fn has_panel(ui: &Ui) -> bool {
    quads(ui).iter().any(|q| q.shadow.is_some_and(|s| s.blur >= 40.0))
}

#[test]
fn calendar_picks_a_day_and_changes_month() {
    let picked = State::new(None);
    let october = Date::new(2026, 10, 1).unwrap();
    let mut ui = ui(VStack::new((Calendar::new(picked.binding(), october),)));
    // Oct 2026 starts on a Thursday: the first grid row is Sep 27..Oct 3.
    // Header 32px + gap 10 + weekday row 28 + gap 2; cells are 36 + 2.
    let row0 = 32.0 + 10.0 + 28.0 + 2.0 + 18.0;
    click(&mut ui, Point::new(4.0 * 38.0 + 18.0, row0));
    assert_eq!(picked.get(), Date::new(2026, 10, 1));
    // Next month, then pick the first cell (Nov 1, 2026 is a Sunday).
    click(&mut ui, Point::new(7.0 * 38.0 - 4.0, 16.0));
    click(&mut ui, Point::new(18.0, row0));
    assert_eq!(picked.get(), Date::new(2026, 11, 1));
}

#[test]
fn date_picker_opens_picks_and_closes() {
    let value = State::new(None);
    let mut ui =
        ui(VStack::new((DatePicker::new(value.binding(), Date::new(2026, 10, 1).unwrap()),)).padding(10.0));
    click(&mut ui, Point::new(100.0, 30.0));
    assert!(has_panel(&ui), "calendar popover opened");
    let panel = quads(&ui).into_iter().find(|q| q.shadow.is_some_and(|s| s.blur >= 40.0)).unwrap().rect;
    click(
        &mut ui,
        Point::new(panel.x() + 12.0 + 4.0 * 38.0 + 18.0, panel.y() + 12.0 + 32.0 + 10.0 + 28.0 + 2.0 + 18.0),
    );
    assert_eq!(value.get(), Date::new(2026, 10, 1));
    assert!(!has_panel(&ui), "picking closes the popover");
}

#[test]
fn toggles_and_toggle_groups() {
    let bold = State::new(false);
    let align = State::new(0_usize);
    let styles = State::new(BTreeSet::new());
    let mut ui = ui(VStack::new((
        ToggleButton::new(bold.binding(), "Bold"),
        ToggleGroup::single(align.binding(), [(Some(IconName::Menu), ""), (Some(IconName::List), "")]),
        ToggleGroup::multiple(styles.binding(), [(None, "A"), (None, "B")]),
    )));
    click(&mut ui, Point::new(10.0, 17.0));
    assert!(bold.get());
    click(&mut ui, Point::new(34.0 + 4.0 + 17.0, 34.0 + 16.0 + 17.0));
    assert_eq!(align.get(), 1);
    click(&mut ui, Point::new(10.0, 2.0 * 50.0 + 17.0));
    assert_eq!(styles.get(), BTreeSet::from([0]));
}

#[test]
fn pagination_moves_between_pages() {
    let page = State::new(0_usize);
    let mut ui = ui(VStack::new((Pagination::new(page.binding(), 20),)));
    // Find the "Next" button: the right-most button-sized quad.
    let next = quads(&ui)
        .into_iter()
        .filter(|q| q.rect.height() == 32.0)
        .max_by(|a, b| a.rect.x().total_cmp(&b.rect.x()));
    // Ghost buttons have transparent fills, but they still paint a quad.
    click(&mut ui, next.expect("next button").rect.center());
    assert_eq!(page.get(), 1);
}

#[test]
fn context_menu_opens_at_the_pointer_and_runs_an_action() {
    let hit = Rc::new(Cell::new(false));
    let h = hit.clone();
    let mut ui = ui(VStack::new((ContextMenu::new(Text::new("Right-click me").padding(40.0))
        .item(MenuItem::new("Rename"))
        .item(MenuItem::new("Delete").on_select(move || h.set(true))),)));
    ui.handle_event(&Event::PointerDown {
        position: Point::new(60.0, 50.0),
        button: PointerButton::Secondary,
    });
    ui.update();
    let menu = quads(&ui).into_iter().find(|q| q.shadow.is_some()).expect("menu").rect;
    assert_eq!((menu.x(), menu.y()), (60.0, 50.0), "menu opens where the pointer is");
    click(&mut ui, Point::new(menu.x() + 30.0, menu.y() + 6.0 + 34.0 + 17.0));
    assert!(hit.get());
}

#[test]
fn a_disabled_menu_item_shows_why_and_nothing_chooses_it() {
    let (pasted, copied) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
    let (p, c) = (pasted.clone(), copied.clone());
    let mut ui = ui(VStack::new((ContextMenu::new(Text::new("Right-click me").padding(40.0))
        .item(MenuItem::new("Copy").shortcut("⌘C").on_select(move || c.set(true)))
        .item(
            MenuItem::new("Paste").shortcut("⌘V").disabled("Nothing copied").on_select(move || p.set(true)),
        ),)));
    ui.handle_event(&Event::PointerDown {
        position: Point::new(60.0, 50.0),
        button: PointerButton::Secondary,
    });
    ui.update();
    let menu = quads(&ui).into_iter().find(|q| q.shadow.is_some()).expect("menu").rect;
    let tree = ui.access_tree();
    let paste = tree.nodes.iter().find(|n| n.name.as_deref() == Some("Paste")).expect("still there");
    assert!(paste.disabled);
    assert_eq!(paste.description.as_deref(), Some("Nothing copied"), "the reason, in place of the shortcut");
    let copy = tree.nodes.iter().find(|n| n.name.as_deref() == Some("Copy")).expect("copy");
    assert!(!copy.disabled);
    assert_eq!(copy.description.as_deref(), Some("⌘C"));
    let on_paste = Point::new(menu.x() + 30.0, menu.y() + 6.0 + 34.0 + 17.0);
    click(&mut ui, on_paste);
    ui.update();
    assert!(!pasted.get(), "a click does not choose it");
    assert!(quads(&ui).iter().any(|q| q.shadow.is_some()), "nor close the menu");
    ui.handle_event(&Event::KeyDown { key: Key::ArrowDown, modifiers: Modifiers::default() });
    ui.update();
    ui.handle_event(&Event::KeyDown { key: Key::Enter, modifiers: Modifiers::default() });
    ui.update();
    assert!(!pasted.get(), "nor Enter");
}

#[test]
fn hover_card_stays_open_over_the_card() {
    let mut ui =
        ui(VStack::new((HoverCard::new(Text::new("@raven"), Text::new("Profile details").padding(20.0)),))
            .padding(20.0));
    ui.handle_event(&Event::PointerMove { position: Point::new(30.0, 30.0) });
    ui.update();
    let card = quads(&ui).into_iter().find(|q| q.shadow.is_some()).expect("hover card").rect;
    ui.handle_event(&Event::PointerMove { position: card.center() });
    ui.update();
    assert!(quads(&ui).iter().any(|q| q.shadow.is_some()), "moving onto the card keeps it open");
    ui.handle_event(&Event::PointerMove { position: Point::new(800.0, 600.0) });
    ui.update();
    assert!(quads(&ui).iter().all(|q| q.shadow.is_none()));
}

#[test]
fn sheet_slides_from_the_right_and_closes_on_backdrop() {
    let open = State::new(true);
    let mut ui = ui(VStack::new((Sheet::new(open.binding(), "Filters").width(300.0),)));
    let panel = quads(&ui).into_iter().find(|q| q.shadow.is_some()).expect("sheet").rect;
    assert_eq!((panel.x(), panel.width(), panel.height()), (600.0, 300.0, 700.0));
    click(&mut ui, Point::new(700.0, 300.0));
    assert!(open.get(), "clicks inside the sheet keep it open");
    click(&mut ui, Point::new(100.0, 300.0));
    assert!(!open.get());
}

/// Plays animations to their end from time `t`, at 60 frames a second.
fn settle(ui: &mut Ui, mut t: f64) -> f64 {
    for _ in 0..600 {
        ui.update();
        if !ui.is_animating() {
            break;
        }
        t += 1.0 / 60.0;
        ui.set_time(t);
    }
    t
}

#[test]
fn toasts_expire_on_the_clock() {
    let toasts = Toasts::new();
    let mut ui = ui(VStack::new((Toaster::new(toasts.clone()),)));
    ui.set_time(10.0);
    toasts.show("Saved", "Your changes are live.", Tone::Success);
    ui.update();
    assert!(has_panel(&ui));
    assert_eq!(ui.next_wake(), Some(14.0), "wakes when the toast expires");
    settle(&mut ui, 10.0);
    ui.set_time(13.9);
    assert!(!ui.needs_redraw());
    ui.set_time(14.0);
    assert!(ui.needs_redraw());
    ui.update();
    ui.update();
    settle(&mut ui, 14.0);
    assert!(!has_panel(&ui));
    assert!(toasts.is_empty());
}

#[test]
fn command_palette_opens_with_cmd_k_filters_and_runs() {
    let open = State::new(false);
    let ran = Rc::new(Cell::new(""));
    let (a, b) = (ran.clone(), ran.clone());
    let mut ui = ui(VStack::new((CommandPalette::new(open.binding())
        .command(Command::new("Open settings", move || a.set("settings")).icon(IconName::Settings))
        .command(Command::new("Toggle theme", move || b.set("theme")).icon(IconName::Moon)),)));
    key(&mut ui, Key::Character("k".into()), Modifiers { meta: true, ..Default::default() });
    assert!(open.get());
    typ(&mut ui, "tgth");
    key(&mut ui, Key::Enter, Modifiers::default());
    assert_eq!(ran.get(), "theme");
    assert!(!open.get());
}

#[test]
fn the_command_palette_sets_the_search_the_groups_and_the_options_apart() {
    let open = State::new(true);
    let mut ui = ui(VStack::new((CommandPalette::new(open.binding())
        .command(Command::new("Jobs", || {}).group("Go to"))
        .command(Command::new("Queue", || {}).group("Go to"))
        .command(Command::new("Nightly", || {}).group("Start")),)));
    settle(&mut ui, 1.0);
    let tree = ui.access_tree();
    let bounds = |role: Role, name: &str| {
        tree.nodes
            .iter()
            .find(|n| n.role == role && n.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("no {role:?} {name}"))
            .bounds
    };
    let card = bounds(Role::Dialog, "Command palette");
    let field = tree.nodes.iter().find(|n| n.role == Role::TextInput).expect("the search").bounds;
    assert!(field.x() - card.x() >= 12.0 && field.y() - card.y() >= 12.0, "{field:?} in {card:?}");
    assert!(card.max_x() - field.max_x() >= 12.0, "{field:?} in {card:?}");
    let line = tree.nodes.iter().find(|n| n.role == Role::Separator).expect("a line under the search").bounds;
    let (jobs, queue, nightly) = (
        bounds(Role::ListBoxOption, "Jobs"),
        bounds(Role::ListBoxOption, "Queue"),
        bounds(Role::ListBoxOption, "Nightly"),
    );
    assert!(field.max_y() < line.y() && line.max_y() < jobs.y(), "{field:?} {line:?} {jobs:?}");
    assert!((queue.y() - jobs.max_y()).abs() < 0.5, "options of a group are together");
    let heading = bounds(Role::Label, "START");
    assert!(heading.y() - queue.max_y() >= 11.5, "room above a group: {heading:?} after {queue:?}");
    assert!((heading.x() - (nightly.x() + 12.0)).abs() < 0.5, "the heading starts where the text does");
    assert!((field.x() - jobs.x()).abs() < 0.5 && (field.max_x() - jobs.max_x()).abs() < 0.5, "one margin");
}

#[test]
fn a_long_command_palette_scrolls_to_the_command_the_keys_are_on() {
    let open = State::new(true);
    let ran = Rc::new(Cell::new(0));
    let mut palette = CommandPalette::new(open.binding());
    for n in 1..=30 {
        let ran = ran.clone();
        palette = palette.command(Command::new(format!("Command {n}"), move || ran.set(n)));
    }
    let mut ui = ui(VStack::new((palette,)));
    settle(&mut ui, 1.0);
    let visible = |ui: &mut Ui, name: &str| {
        let tree = ui.access_tree();
        let node = tree.nodes.iter().find(|n| n.name.as_deref() == Some(name)).expect("the option");
        node.visible.height() >= node.bounds.height() - 0.5
    };
    assert!(visible(&mut ui, "Command 1") && !visible(&mut ui, "Command 30"));
    for _ in 0..40 {
        key(&mut ui, Key::ArrowDown, Modifiers::default());
    }
    assert!(visible(&mut ui, "Command 30") && !visible(&mut ui, "Command 1"));
    key(&mut ui, Key::Enter, Modifiers::default());
    assert_eq!(ran.get(), 30);
    assert!(!open.get());
}

/// A palette of `count` commands, "Command 1" on, that says in `ran` the one that ran.
fn numbered_palette(open: &State<bool>, count: usize, ran: &Rc<Cell<usize>>) -> CommandPalette {
    (1..=count).fold(CommandPalette::new(open.binding()), |palette, n| {
        let ran = ran.clone();
        palette.command(Command::new(format!("Command {n}"), move || ran.set(n)))
    })
}

/// How many commands the palette has in the tree, and which one the keys are on.
fn options(ui: &mut Ui) -> (usize, Option<String>) {
    let tree = ui.access_tree();
    let options = || tree.nodes.iter().filter(|n| n.role == Role::ListBoxOption);
    (options().count(), options().find(|n| n.selected == Some(true)).and_then(|n| n.name.clone()))
}

#[test]
fn a_command_palette_answers_only_to_the_key_it_was_given() {
    let (usual, files, quiet) = (State::new(false), State::new(false), State::new(false));
    let mut ui = ui(VStack::new((
        CommandPalette::new(usual.binding()),
        CommandPalette::new(files.binding()).hotkey(Hotkey::command("p")),
        CommandPalette::new(quiet.binding()).hotkey(None),
    )));
    let mut press = |letter: &str| {
        key(&mut ui, Key::Character(letter.into()), Modifiers { meta: true, ..Default::default() });
        let open = (usual.get(), files.get(), quiet.get());
        usual.set(false);
        files.set(false);
        ui.update();
        open
    };
    assert_eq!(press("k"), (true, false, false));
    assert_eq!(press("p"), (false, true, false));
}

#[test]
fn a_search_in_the_command_palette_starts_at_its_first_result() {
    let (open, ran) = (State::new(true), Rc::new(Cell::new(0)));
    let mut ui = ui(VStack::new((numbered_palette(&open, 30, &ran),)));
    settle(&mut ui, 1.0);
    for _ in 0..2 {
        key(&mut ui, Key::PageDown, Modifiers::default());
    }
    assert_eq!(options(&mut ui).1.as_deref(), Some("Command 17"));
    key(&mut ui, Key::PageUp, Modifiers::default());
    assert_eq!(options(&mut ui).1.as_deref(), Some("Command 9"));
    typ(&mut ui, "2");
    assert_eq!(options(&mut ui), (12, Some("Command 2".into())), "2, 12, 20 to 29");
    key(&mut ui, Key::Enter, Modifiers::default());
    assert_eq!(ran.get(), 2);
    // Opened again by whoever shows it, and not by its own key: the search is not the last one.
    open.set(true);
    ui.update();
    settle(&mut ui, 2.0);
    assert_eq!(options(&mut ui), (30, Some("Command 1".into())));
}

#[test]
fn a_command_palette_of_thousands_builds_only_the_commands_near() {
    let (open, ran) = (State::new(true), Rc::new(Cell::new(0)));
    let mut ui = ui(VStack::new((numbered_palette(&open, 3000, &ran),)));
    settle(&mut ui, 1.0);
    assert!((20..100).contains(&options(&mut ui).0), "{:?}", options(&mut ui));
    for _ in 0..375 {
        key(&mut ui, Key::PageDown, Modifiers::default());
    }
    let (built, chosen) = options(&mut ui);
    assert!((20..100).contains(&built), "{built} at the end");
    assert_eq!(chosen.as_deref(), Some("Command 3000"));
    let tree = ui.access_tree();
    let last = tree.nodes.iter().find(|n| n.name.as_deref() == Some("Command 3000")).expect("the last");
    assert!(last.visible.height() >= last.bounds.height() - 0.5, "{:?} of {:?}", last.visible, last.bounds);
    key(&mut ui, Key::Enter, Modifiers::default());
    assert_eq!(ran.get(), 3000);
}

#[test]
fn the_command_palette_has_the_width_and_the_keys_asked_of_it() {
    let card = |window: Size, change: fn(CommandPalette) -> CommandPalette| {
        let open = State::new(true);
        let palette = CommandPalette::new(open.binding()).command(Command::new("Jobs", || {}));
        let mut ui = ui(VStack::new((change(palette),)));
        ui.set_viewport(window, 1.0);
        settle(&mut ui, 1.0);
        ui.access_tree().nodes.iter().find(|n| n.role == Role::Dialog).expect("the palette").bounds
    };
    let desktop = Size::new(900.0, 700.0);
    let (usual, without) = (card(desktop, |p| p), card(desktop, |p| p.key_hints(false)));
    assert!(usual.height() > without.height() + 20.0, "{usual:?} {without:?}");
    assert_eq!(usual.width(), 560.0);
    assert_eq!(card(desktop, |p| p.width(720.0)).width(), 720.0);
    let phone = Size::new(375.0, 700.0);
    let narrow = card(phone, |p| p.width(720.0));
    assert_eq!(narrow.width(), 343.0, "inside the window");
    assert_eq!(narrow.height(), without.height(), "a phone has no keys to say");
}

#[test]
fn combobox_filters_and_picks_with_keyboard() {
    let sel = State::new(None);
    let mut ui =
        ui(VStack::new((Combobox::new(sel.binding(), ["Brazil", "Portugal", "Peru", "Chile"]),))
            .padding(10.0));
    click(&mut ui, Point::new(100.0, 30.0));
    typ(&mut ui, "pe");
    key(&mut ui, Key::ArrowDown, Modifiers::default());
    key(&mut ui, Key::Enter, Modifiers::default());
    assert_eq!(sel.get(), Some(2), "Portugal and Peru match; the second is Peru");
}

#[test]
fn spinner_and_carousel_schedule_frames() {
    let mut ui = ui(VStack::new((
        Spinner::new(),
        Carousel::new(vec![Box::new(Text::new("One")), Box::new(Text::new("Two"))]).autoplay(3.0),
    )));
    assert!(ui.next_wake().is_some_and(|w| w <= 1.0 / 30.0 + 1e-9), "the spinner animates");
    let runs = |ui: &Ui| {
        ui.scene()
            .primitives()
            .iter()
            .filter_map(|p| if let Primitive::Glyphs(g) = p { Some(g.glyphs.len()) } else { None })
            .collect::<Vec<_>>()
    };
    assert!(runs(&ui).contains(&3));
    ui.set_time(3.1);
    ui.update();
    ui.update();
    settle(&mut ui, 3.1);
    assert_eq!(
        runs(&ui).iter().filter(|&&n| n == 3).count(),
        1,
        "autoplay moved to slide two ('Two' has 3 glyphs too, 'One' is gone)"
    );
}

#[test]
fn splitter_drag_changes_the_ratio() {
    let mut ui =
        ui(VStack::new((Splitter::horizontal(Text::new("Left"), Text::new("Right")).height(200.0),)));
    // 900px wide, handle 10px at the middle of the remaining 890px.
    let handle = Point::new(445.0 + 5.0, 100.0);
    ui.handle_event(&Event::PointerMove { position: handle });
    assert_eq!(ui.cursor(), ravenrs_core::CursorIcon::ColResize);
    ui.handle_event(&Event::PointerDown { position: handle, button: PointerButton::Primary });
    ui.handle_event(&Event::PointerMove { position: Point::new(200.0, 100.0) });
    ui.handle_event(&Event::PointerUp { position: Point::new(200.0, 100.0), button: PointerButton::Primary });
    ui.update();
    ui.handle_event(&Event::PointerMove { position: Point::new(200.0, 100.0) });
    assert_eq!(ui.cursor(), ravenrs_core::CursorIcon::ColResize, "the handle followed the pointer");
}

#[test]
fn otp_accepts_digits_and_completes() {
    let code = State::new(String::new());
    let done = Rc::new(Cell::new(false));
    let d = done.clone();
    let mut ui = ui(VStack::new((InputOtp::new(code.binding(), 4).on_complete(move |_| d.set(true)),)));
    click(&mut ui, Point::new(20.0, 20.0));
    typ(&mut ui, "1a2");
    key(&mut ui, Key::Backspace, Modifiers::default());
    typ(&mut ui, "345");
    assert_eq!(code.get(), "1345");
    assert!(done.get());
}

#[test]
fn form_field_shows_validation_errors() {
    let email = State::new(String::new());
    let field = || {
        FormField::new("Email", Text::new("(field)")).required().validate(email.binding(), validate::email)
    };
    assert_eq!(field().error().as_deref(), Some("This field is required."));
    email.set("ana@raven".into());
    assert_eq!(field().error().as_deref(), Some("Enter an email like name@example.com."));
    email.set("ana@raven.rs".into());
    assert_eq!(field().error(), None);
}
