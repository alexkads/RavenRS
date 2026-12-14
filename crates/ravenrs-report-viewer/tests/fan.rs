//! The fan of report pages: real pages, a lifted page under the pointer or focus, links.
#![allow(clippy::expect_used, reason = "test helpers fail loudly")]

use ravenrs_core::{AccessTree, Brush, Event, Key, Modifiers, Point, PointerButton, Primitive, Rect, Size};
use ravenrs_report::{ReportEngine, samples};
use ravenrs_report_viewer::PageFan;
use ravenrs_style::Theme;
use ravenrs_widgets::{Ui, VStack};

fn fan() -> PageFan {
    let mut engine = ReportEngine::new();
    let invoice = engine.render(&samples::invoice(), &samples::invoice_data());
    let customers = samples::customer_list();
    let data = customers.embedded_data().cloned().unwrap_or_default();
    let list = engine.render(&customers, &data);
    PageFan::new().page(&list, 0, "Customer list", "designer/#customers").page(
        &invoice,
        0,
        "Invoice",
        "designer/#invoice",
    )
}

fn ui() -> Ui {
    let mut ui = Ui::new(VStack::new((fan(),)), Theme::raven_dark());
    ui.set_viewport(Size::new(900.0, 700.0), 1.0);
    ui.set_time(0.0);
    ui.update();
    ui
}

fn names(ui: &mut Ui) -> Vec<String> {
    let tree: AccessTree = ui.access_tree();
    tree.nodes.iter().filter_map(|n| n.name.clone()).collect()
}

fn bounds(ui: &mut Ui, name: &str) -> Rect {
    let tree: AccessTree = ui.access_tree();
    tree.nodes.iter().find(|n| n.name.as_deref() == Some(name)).expect(name).bounds
}

/// How many pages are lifted with an accent ring, and how many are dimmed behind them.
fn lifted(ui: &Ui) -> (usize, usize) {
    let quads = || {
        ui.scene().primitives().iter().filter_map(|p| match p {
            Primitive::Quad(q) => Some(*q),
            _ => None,
        })
    };
    // The accent ring, not the keyboard's focus ring; it grows with the lifted page.
    let rings = quads()
        .filter(|q| q.border.is_some_and(|b| (1.9..2.4).contains(&b.width) && b.color.r < 0.45))
        .count();
    let dims = quads().filter(|q| matches!(q.fill, Brush::Solid(c) if (c.a - 0.22).abs() < 0.01)).count();
    (rings, dims)
}

fn settle(ui: &mut Ui) {
    for n in 1..30 {
        ui.set_time(f64::from(n) / 60.0);
        ui.update();
    }
}

#[test]
fn every_page_is_a_named_link() {
    let mut ui = ui();
    let names = names(&mut ui);
    assert!(names.iter().any(|n| n == "Invoice. Open in the designer"), "{names:?}");
    assert_eq!(lifted(&ui), (0, 0), "at rest no page is lifted");
    assert!(names.iter().any(|n| n == "Customer list. Open in the designer"));
}

#[test]
fn the_page_under_the_pointer_comes_forward_and_a_click_opens_it() {
    let mut ui = ui();
    // The invoice is the last page: it lies on top, on the right.
    let page = bounds(&mut ui, "Invoice. Open in the designer");
    let at = Point::new(page.max_x() - 20.0, page.center().y);
    ui.handle_event(&Event::PointerMove { position: at });
    ui.update();
    settle(&mut ui);
    assert_eq!(lifted(&ui), (1, 1), "one page lifts with its ring, the other steps back");
    ui.handle_event(&Event::PointerDown { position: at, button: PointerButton::Primary });
    ui.handle_event(&Event::PointerUp { position: at, button: PointerButton::Primary });
    ui.update();
    assert_eq!(ui.links().opened(), ["designer/#invoice"]);
}

#[test]
fn keyboard_focus_brings_a_page_forward() {
    let mut ui = ui();
    ui.handle_event(&Event::KeyDown { key: Key::Tab, modifiers: Modifiers::default() });
    ui.update();
    ui.update();
    assert_eq!(lifted(&ui), (1, 1), "the focused page comes forward");
}

#[test]
fn shadows_lie_under_opaque_sheets_never_over_a_page() {
    let mut ui = ui();
    let page = bounds(&mut ui, "Invoice. Open in the designer");
    ui.handle_event(&Event::PointerMove { position: Point::new(page.max_x() - 20.0, page.center().y) });
    ui.update();
    settle(&mut ui);
    let shadowed: Vec<_> = ui
        .scene()
        .primitives()
        .iter()
        .filter_map(|p| match p {
            Primitive::Quad(q) if q.shadow.is_some() => Some(*q),
            _ => None,
        })
        .collect();
    assert!(shadowed.len() >= 2, "every page casts a shadow: {}", shadowed.len());
    assert!(
        shadowed.iter().all(|q| matches!(q.fill, Brush::Solid(c) if c.a > 0.99)),
        "a shadow on a see-through quad would grey the page under it"
    );
}

#[test]
fn the_caption_sits_under_every_page() {
    let mut ui = ui();
    let invoice = bounds(&mut ui, "Invoice. Open in the designer");
    let customers = bounds(&mut ui, "Customer list. Open in the designer");
    ui.handle_event(&Event::PointerMove { position: Point::new(invoice.max_x() - 20.0, invoice.center().y) });
    ui.update();
    settle(&mut ui);
    let tree: AccessTree = ui.access_tree();
    let caption = tree
        .nodes
        .iter()
        .find(|n| n.name.as_deref().is_some_and(|s| s.contains("Invoice · Open in the designer")))
        .map(|n| n.bounds)
        .expect("the caption names the page in front");
    let lowest = invoice.max_y().max(customers.max_y());
    assert!(caption.y() >= lowest, "caption {caption:?} overlaps a page ending at {lowest}");
}

/// The turns of the white sheets under each page, left to right.
fn sheet_turns(ui: &Ui) -> Vec<(f32, f32)> {
    let mut turns: Vec<(f32, f32)> = ui
        .scene()
        .primitives()
        .iter()
        .filter_map(|p| match p {
            Primitive::Quad(q) if q.shadow.is_some() => Some((q.rect.center().x, q.rotation)),
            _ => None,
        })
        .collect();
    turns.sort_by(|a, b| a.0.total_cmp(&b.0));
    turns
}

#[test]
fn the_open_pages_turn_into_an_arc() {
    let mut ui = ui();
    settle(&mut ui);
    let turns = sheet_turns(&ui);
    // The report page paints its own paper too: compare the outermost sheets.
    let (left, right) = (turns.first().expect("a left page").1, turns.last().expect("a right page").1);
    assert!(left < -0.05 && right > 0.05, "the left page leans left, the right one right: {turns:?}");
    assert!((left + right).abs() < 1e-3, "the arc is even: {turns:?}");
}

#[test]
fn a_tilt_of_zero_lays_the_pages_flat() {
    let mut engine = ReportEngine::new();
    let invoice = engine.render(&samples::invoice(), &samples::invoice_data());
    let fan = PageFan::new().tilt(0.0).page(&invoice, 0, "A", "a/").page(&invoice, 0, "B", "b/");
    let mut ui = Ui::new(VStack::new((fan,)), Theme::raven_dark());
    ui.set_viewport(Size::new(900.0, 700.0), 1.0);
    ui.set_time(0.0);
    ui.update();
    settle(&mut ui);
    assert!(sheet_turns(&ui).iter().all(|t| t.1.abs() < 1e-4));
}

/// Where the accent ring of the page in front is, if a page is in front.
fn ring_center(ui: &Ui) -> Option<f32> {
    ui.scene().primitives().iter().find_map(|p| match p {
        Primitive::Quad(q) if q.border.is_some_and(|b| (1.9..2.4).contains(&b.width) && b.color.r < 0.45) => {
            Some(q.rect.center().x)
        }
        _ => None,
    })
}

#[test]
fn sweeping_right_brings_every_page_forward_in_turn() {
    let mut engine = ReportEngine::new();
    let invoice = engine.render(&samples::invoice(), &samples::invoice_data());
    let mut fan = PageFan::new();
    for name in ["A", "B", "C", "D", "E"] {
        fan = fan.page(&invoice, 0, name, "designer/");
    }
    let mut ui = Ui::new(VStack::new((fan,)), Theme::raven_dark());
    ui.set_viewport(Size::new(900.0, 700.0), 1.0);
    ui.set_time(0.0);
    ui.update();
    settle(&mut ui);
    let (left, right) =
        (bounds(&mut ui, "A. Open in the designer"), bounds(&mut ui, "E. Open in the designer"));
    let y = left.center().y;
    let mut seen: Vec<f32> = Vec::new();
    let mut x = left.x() + 4.0;
    while x < right.max_x() - 4.0 {
        ui.handle_event(&Event::PointerMove { position: Point::new(x, y) });
        ui.update();
        settle(&mut ui);
        if let Some(c) = ring_center(&ui)
            && seen.last().is_none_or(|last| (last - c).abs() > 1.0)
        {
            seen.push(c);
        }
        x += 6.0;
    }
    assert_eq!(seen.len(), 5, "each page comes forward once, left to right: {seen:?}");
    assert!(seen.windows(2).all(|w| w[0] < w[1]), "in order: {seen:?}");
}
