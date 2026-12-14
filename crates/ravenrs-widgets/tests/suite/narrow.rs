//! What these components do in the width of a phone: 327 px is a 375 px screen less its margins.
#![allow(clippy::expect_used, reason = "test helpers fail loudly")]

use std::rc::Rc;

use ravenrs_core::{AccessAction, AccessNode, Rect, Role, Size};
use ravenrs_layout::Align;
use ravenrs_reactive::State;
use ravenrs_style::Theme;
use ravenrs_widgets::*;

const PHONE: f32 = 327.0;

/// `view` in a box of this width at the start of a wide window, where a component that goes by the
/// window and not by its own room gets it wrong.
fn inside(width: f32, view: impl View + 'static) -> Ui {
    let whole = VStack::new((VStack::new((view,)).align(Align::Stretch).width(width),));
    let mut ui = Ui::new(whole, Theme::raven_dark());
    ui.set_viewport(Size::new(1200.0, 800.0), 1.0);
    for _ in 0..4 {
        ui.update();
    }
    ui
}

fn nodes(ui: &mut Ui) -> Vec<AccessNode> {
    ui.access_tree().nodes
}

fn named(ui: &mut Ui, name: &str) -> AccessNode {
    let all = nodes(ui);
    let found = all.iter().find(|n| n.name.as_deref() == Some(name)).cloned();
    found.unwrap_or_else(|| {
        panic!("no {name} in {:?}", all.iter().filter_map(|n| n.name.as_deref()).collect::<Vec<_>>())
    })
}

fn has(ui: &mut Ui, name: &str) -> bool {
    nodes(ui).iter().any(|n| n.name.as_deref() == Some(name))
}

fn act(ui: &mut Ui, name: &str) {
    let id = named(ui, name).id;
    assert!(ui.perform_action(id, AccessAction::Click), "{name} answers");
    for _ in 0..4 {
        ui.update();
    }
}

fn apart(a: Rect, b: Rect) -> bool {
    a.max_x() <= b.x() + 0.5
        || b.max_x() <= a.x() + 0.5
        || a.max_y() <= b.y() + 0.5
        || b.max_y() <= a.y() + 0.5
}

/// One line of text at the size of the body.
const ONE_LINE: f32 = 26.0;

#[test]
fn segments_become_a_list_where_they_do_not_fit_and_come_back() {
    let options = ["Once", "Daily", "Weekly", "Monthly", "Yearly"];
    let every = State::new(1_usize);
    let wide = State::new(false);
    let (value, room) = (every.clone(), wide.clone());
    let mut ui = inside(
        600.0,
        Resizable {
            wide: room,
            make: Rc::new(move || {
                Box::new(SegmentedControl::new(value.binding(), options).label("Repeats").or_select())
            }),
        },
    );
    let list = named(&mut ui, "Repeats");
    assert_eq!((list.role, list.value.as_deref()), (Role::ComboBox, Some("Daily")));
    assert!(list.bounds.max_x() <= PHONE + 0.5, "{:?}", list.bounds);
    wide.set(true);
    for _ in 0..4 {
        ui.update();
    }
    assert_eq!(nodes(&mut ui).iter().filter(|n| n.role == Role::RadioButton).count(), 5, "back to segments");
    wide.set(false);
    for _ in 0..4 {
        ui.update();
    }
    assert_eq!(named(&mut ui, "Repeats").role, Role::ComboBox, "and to the list again");
}

/// A box that goes from the width of a phone to one with room to spare.
struct Resizable {
    wide: State<bool>,
    make: Rc<dyn Fn() -> AnyView>,
}

impl View for Resizable {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let width = if self.wide.get() { 560.0 } else { PHONE };
        cx.child(&VStack::new(((self.make)(),)).align(Align::Stretch).width(width))
    }
}

#[test]
fn a_control_with_an_option_off_stays_in_segments() {
    let every = State::new(0_usize);
    let control = SegmentedControl::new(every.binding(), ["Once", "Daily", "Weekly", "Monthly", "Yearly"])
        .disable_option(2)
        .or_select();
    let mut ui = inside(PHONE, control);
    assert_eq!(nodes(&mut ui).iter().filter(|n| n.role == Role::RadioButton).count(), 5);
}

#[test]
fn the_recurrence_editor_fits_a_phone_with_every_frequency_at_hand() {
    let rule = State::new(RecurrenceRule { frequency: Frequency::Weekly, ..RecurrenceRule::default() });
    let start = Date::new(2026, 11, 5).expect("a date");
    let mut ui = inside(PHONE, RecurrenceEditor::new(rule.binding(), start));
    for node in nodes(&mut ui).iter().filter(|n| n.name.is_some()) {
        assert!(node.bounds.max_x() <= PHONE + 0.5, "{:?} at {:?}", node.name, node.bounds);
    }
    let labels = Labels::default();
    for (name, frequency) in labels.recurrence_frequencies.iter().zip([
        Frequency::Once,
        Frequency::Daily,
        Frequency::Weekly,
        Frequency::Monthly,
        Frequency::Yearly,
    ]) {
        let name = name.clone();
        act(&mut ui, &labels.recurrence_name);
        act(&mut ui, &name);
        assert_eq!(rule.get().frequency, frequency, "{name}");
    }
}

#[test]
fn every_label_of_a_ticker_stays_on_one_line() {
    let names =
        ["Orders shipped today", "Boxes in stock", "People online now", "Late deliveries", "New clients"];
    let strip: Vec<AnyView> = names.iter().map(|name| Box::new(Text::new(*name)) as AnyView).collect();
    let mut ui = inside(PHONE, Ticker::new(HStack::new(strip).spacing(24.0)));
    let mut end = 0.0;
    for name in names {
        let at = named(&mut ui, name).bounds;
        assert!(at.height() <= ONE_LINE, "{name} on one line: {at:?}");
        assert!(at.x() >= end, "{name} after the one before: {at:?}");
        end = at.max_x();
    }
    assert!(end > PHONE, "it runs past the edge, to come by as it moves");
}

#[test]
fn a_compact_header_keeps_its_parts_apart() {
    let mut ui = inside(
        PHONE,
        PageHeader::new("Sessions")
            .description("Every shoot of the year, with the people and the pictures of each")
            .badge(Badge::new("12 new today"))
            .compact(),
    );
    let title = named(&mut ui, "Sessions").bounds;
    let line = named(&mut ui, "Every shoot of the year, with the people and the pictures of each").bounds;
    let badge = named(&mut ui, "12 new today").bounds;
    assert!(line.x() >= title.max_x() + 4.0, "{title:?} {line:?}");
    assert!(line.width() > 20.0 && apart(line, badge), "{line:?} {badge:?}");
    assert!(title.height() <= 40.0 && badge.height() <= ONE_LINE, "each on one line: {title:?} {badge:?}");
    assert!(badge.max_x() <= PHONE + 0.5, "{badge:?}");
}

#[test]
fn a_long_hint_stays_on_the_line_of_its_field() {
    let pick = State::new(None);
    let field = Combobox::new(pick.binding(), ["One"])
        .placeholder("Choose the city where the order is to be delivered this week")
        .width(160.0);
    let mut ui = inside(PHONE, field);
    let glyphs = text_rects(&ui);
    let (top, bottom) = glyphs.iter().fold((f32::MAX, 0.0_f32), |(a, b), y| (a.min(*y), b.max(*y)));
    assert!(bottom - top < 4.0, "one baseline: {glyphs:?}");
    let field = nodes(&mut ui).into_iter().find(|n| n.role == Role::ComboBox).expect("the field");
    assert!(field.bounds.width() <= 160.5);
}

/// The baseline of every letter painted.
fn text_rects(ui: &Ui) -> Vec<f32> {
    ui.scene()
        .primitives()
        .iter()
        .filter_map(|p| match p {
            // An icon is a run of one glyph.
            ravenrs_core::Primitive::Glyphs(run) if run.glyphs.len() > 1 => Some(&run.glyphs),
            _ => None,
        })
        .flatten()
        .map(|glyph| glyph.y)
        .collect()
}

#[test]
fn the_bar_of_a_document_puts_the_zoom_on_its_own_line() {
    let make = || PagedDocumentView::new(120, |_| Size::new(400.0, 500.0), |_| None).height(600.0);
    let labels = Labels::default();
    let parts = |ui: &mut Ui| {
        (
            named(ui, &labels.page_name(1, 120)).bounds,
            named(ui, &labels.zoom_out).bounds,
            named(ui, &labels.zoom_in).bounds,
        )
    };
    let (page, out, more) = parts(&mut inside(PHONE, make()));
    assert!(page.height() <= ONE_LINE, "{page:?}");
    assert!(out.y() >= page.max_y() && more.max_x() <= PHONE + 0.5, "{page:?} {out:?} {more:?}");
    let (page, out, _) = parts(&mut inside(700.0, make()));
    assert!((page.center().y - out.center().y).abs() < 2.0, "side by side where there is room");
}

#[cfg(feature = "code")]
#[test]
fn a_playground_goes_by_its_own_room() {
    let make = || {
        Playground::new(|code: &str| -> Result<AnyView, Vec<CodeDiagnostic>> {
            Ok(Box::new(Text::new(code.to_owned())))
        })
        .title("Rules of the shop")
        .example("Discount", "ten")
        .example("Freight", "two")
        .action("Copy the link", IconName::Link, |_| {})
        .download(|_| Ok(("shop.txt".to_owned(), Vec::new())))
        .height(600.0)
    };
    let labels = Labels::default();
    let mut ui = inside(760.0, make());
    let title = named(&mut ui, "Rules of the shop").bounds;
    let picker = named(&mut ui, &labels.playground_example).bounds;
    let run = named(&mut ui, &labels.playground_run).bounds;
    assert!(apart(title, picker) && apart(picker, run) && apart(title, run), "{title:?} {picker:?} {run:?}");
    assert!(title.height() <= 40.0 && run.max_x() <= 760.5, "{title:?} {run:?}");
    assert!(!has(&mut ui, "Copy the link"), "the actions are in the menu");
    act(&mut ui, &labels.playground_more);
    assert!(has(&mut ui, "Copy the link") && has(&mut ui, &labels.playground_download));

    let mut ui = inside(1150.0, make());
    assert!(has(&mut ui, "Copy the link") && !has(&mut ui, &labels.playground_more), "with room, buttons");

    let mut ui = inside(PHONE, make());
    let run = named(&mut ui, &labels.playground_run).bounds;
    assert!(run.max_x() <= PHONE + 0.5 && run.y() > 400.0, "at the bottom, as on a phone: {run:?}");
}

#[test]
fn a_toolbar_beside_something_folds_and_opens_again() {
    let wide = State::new(true);
    let mut ui = inside(
        600.0,
        Resizable {
            wide: wide.clone(),
            make: Rc::new(|| {
                let bar = ["New part", "Take out of the stock", "Print the label"]
                    .iter()
                    .fold(Toolbar::new(), |bar, name| bar.action(ToolbarAction::new(*name).on_click(|| {})));
                Box::new(HStack::new((bar, Button::new("Close"))).spacing(8.0))
            }),
        },
    );
    for open in [true, false, true, false] {
        wide.set(open);
        for _ in 0..4 {
            ui.update();
        }
        assert_eq!(has(&mut ui, "Print the label"), open, "with room: {open}");
        assert!(has(&mut ui, "New part"));
    }
}

#[test]
fn a_toolbar_beside_something_never_cuts_a_command() {
    let names = ["New part", "Take out of the stock", "Print the label"];
    for width in (160..=520).step_by(8) {
        let width = width as f32;
        let bar = names.iter().fold(Toolbar::new(), |bar, name| {
            bar.action(ToolbarAction::new(*name).icon(IconName::Plus).on_click(|| {}))
        });
        let mut ui = inside(width, HStack::new((bar, Button::new("Close"))).spacing(8.0));
        let close = named(&mut ui, "Close").bounds;
        assert!(close.max_x() <= width + 0.5, "{width}: {close:?}");
        let shown: Vec<_> = nodes(&mut ui)
            .into_iter()
            .filter(|n| n.role == Role::Button && n.name.as_deref() != Some("Close"))
            .collect();
        for button in &shown {
            assert!(
                button.bounds.max_x() <= close.x() + 0.5,
                "{width}: {:?} {:?}",
                button.name,
                button.bounds
            );
            assert!(button.bounds.height() <= 34.0);
        }
        let commands =
            shown.iter().filter(|n| names.contains(&n.name.as_deref().unwrap_or_default())).count();
        assert!(commands == names.len() || shown.len() == commands + 1, "{width}: the rest is in the menu");
    }
}

#[test]
fn the_bars_of_a_grouped_grid_stay_above_its_header() {
    let labels = Labels::default();
    let make = |groups: usize| {
        let columns = vec![
            GridColumn::text("Customer"),
            GridColumn::text("Plan"),
            GridColumn::text("City where it ships"),
        ];
        let rows: Vec<Vec<Value>> = (0..60)
            .map(|i| {
                let plan = if i % 2 == 0 { "Yearly" } else { "Monthly" };
                vec![Value::from(format!("Customer {i:02}")), Value::from(plan), Value::from("Recife")]
            })
            .collect();
        (0..groups)
            .fold(DataGrid::new(GridData::new(rows), columns), |grid, i| grid.group_by(i + 1))
            .height(420.0)
    };
    for groups in [1, 2] {
        let mut ui = inside(PHONE, make(groups));
        let all = nodes(&mut ui);
        let header = all
            .iter()
            .filter(|n| n.role == Role::ColumnHeader)
            .map(|n| n.bounds.y())
            .fold(f32::MAX, f32::min);
        let bars: Vec<_> = all.iter().filter(|n| n.role == Role::Button && n.bounds.y() < header).collect();
        for name in [&labels.grid_collapse_all, &labels.grid_expand_all] {
            let found = bars.iter().find(|n| n.name.as_ref() == Some(name));
            assert!(found.is_some(), "{groups}: {name} above the header at {header}");
        }
        for (i, one) in bars.iter().enumerate() {
            assert!(one.bounds.max_y() <= header + 0.5, "{groups}: {:?} at {:?}", one.name, one.bounds);
            assert!(one.bounds.max_x() <= PHONE + 0.5, "{groups}: {:?} at {:?}", one.name, one.bounds);
            for other in &bars[i + 1..] {
                let nested = one.bounds.contains(other.bounds.center()) && one.name != other.name;
                assert!(nested || apart(one.bounds, other.bounds), "{:?} {:?}", one.name, other.name);
            }
        }
        // The rows still go to the last one, of the last group.
        let body = ravenrs_core::Point::new(100.0, 400.0);
        for _ in 0..40 {
            ui.handle_event(&ravenrs_core::Event::PointerMove { position: body });
            ui.handle_event(&ravenrs_core::Event::Scroll {
                position: body,
                delta: ravenrs_core::Point::new(0.0, -200.0),
            });
            ui.update();
        }
        assert!(has(&mut ui, "Customer 58"), "{groups}: the last row");
    }
    let mut ui = inside(1150.0, make(1));
    let (one, two) = (named(&mut ui, &labels.grid_collapse_all), named(&mut ui, &labels.grid_expand_all));
    assert_eq!(one.bounds.y(), two.bounds.y(), "one line where there is room");
}

#[test]
fn the_buttons_of_the_theme_editor_are_all_at_hand() {
    let labels = Labels::default();
    let buttons = [&labels.theme_restore, &labels.theme_copy, &labels.theme_paste];
    let mut ui = inside(PHONE, ThemeEditor::new());
    let at: Vec<Rect> = buttons.iter().map(|name| named(&mut ui, name).bounds).collect();
    let words = named(&mut ui, &labels.theme_changed(0)).bounds;
    for (i, one) in at.iter().enumerate() {
        assert!(one.max_x() <= PHONE + 0.5 && one.height() <= 34.0, "{one:?}");
        assert!(apart(*one, words), "{one:?} {words:?}");
        assert!(at[i + 1..].iter().all(|other| apart(*one, *other)), "{at:?}");
    }
    let mut ui = inside(1150.0, ThemeEditor::new());
    let at: Vec<Rect> = buttons.iter().map(|name| named(&mut ui, name).bounds).collect();
    assert!(at.iter().all(|b| b.y() == at[0].y()), "one line where there is room: {at:?}");
    assert_eq!(at[2].max_x(), 1150.0, "at the end of it");
}
