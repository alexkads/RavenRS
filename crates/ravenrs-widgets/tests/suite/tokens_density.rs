//! The tokens a component paints with (the ink tone, the soft accent, a live canvas) and the
//! density of a theme or of one component.
#![allow(clippy::expect_used, reason = "test helpers fail loudly")]

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs_core::{Color, Event, Point, PointerButton, Primitive, Quad, Rect, Role, Size};
use ravenrs_layout::Align;
use ravenrs_style::{Density, Semantic, TextStyle, Theme};
use ravenrs_widgets::*;

const THEMES: [Theme; 3] = [Theme::raven_dark(), Theme::raven_light(), Theme::raven_glass()];

fn in_theme(view: impl View + 'static, theme: Theme) -> Ui {
    let mut ui = Ui::new(VStack::new((view,)).align(Align::Start), theme);
    ui.set_viewport(Size::new(800.0, 600.0), 1.0);
    ui.update();
    ui
}

fn ui(view: impl View + 'static) -> Ui {
    in_theme(view, Theme::raven_dark())
}

fn compact_theme() -> Theme {
    Theme { density: Density::Compact, ..Theme::raven_dark() }
}

fn quads(ui: &Ui) -> Vec<Quad> {
    ui.scene()
        .primitives()
        .iter()
        .filter_map(|p| if let Primitive::Quad(q) = p { Some(*q) } else { None })
        .collect()
}

/// The color and the size of each run of glyphs.
fn runs(ui: &Ui) -> Vec<(Color, f32)> {
    ui.scene()
        .primitives()
        .iter()
        .filter_map(|p| if let Primitive::Glyphs(run) = p { Some((run.color, run.size)) } else { None })
        .collect()
}

fn click(ui: &mut Ui, at: Point) {
    ui.handle_event(&Event::PointerMove { position: at });
    ui.handle_event(&Event::PointerDown { position: at, button: PointerButton::Primary });
    ui.handle_event(&Event::PointerUp { position: at, button: PointerButton::Primary });
    ui.update();
}

fn bounds(ui: &mut Ui, role: Role, name: &str) -> Rect {
    ui.access_tree().find(role, name).expect(name).bounds
}

fn list_height(ui: &mut Ui) -> f32 {
    let tree = ui.access_tree();
    tree.nodes.iter().find(|n| n.role == Role::List).expect("a list").bounds.height()
}

#[test]
fn the_ink_tone_is_the_color_of_the_text() {
    for theme in THEMES {
        let ink = theme.color(Semantic::Ink);
        let badge = in_theme(Badge::new("Running").tone(Tone::Ink), theme);
        assert_eq!(runs(&badge).first().map(|(color, _)| *color), Some(ink), "{}: the badge", theme.name);
        let dot = in_theme(Dot::new().tone(Tone::Ink), theme);
        assert!(quads(&dot).iter().any(|q| q.fill == ink.into()), "{}: the dot", theme.name);
        // The title is muted, so the one thing in ink is the icon.
        let row = ListItem::new("Build").icon(IconName::LoaderCircle).muted().tone(Tone::Ink);
        let row = in_theme(List::new((row,)), theme);
        assert_eq!(runs(&row).iter().filter(|(color, _)| *color == ink).count(), 1, "{}", theme.name);
    }
}

#[test]
fn the_accent_tone_and_the_soft_accent_are_one_color() {
    for theme in THEMES {
        let soft = theme.color(Semantic::AccentSoft);
        assert_eq!(Tone::Accent.color(&theme), soft, "{}", theme.name);
        // What the tone was before the token had a name.
        assert_eq!(soft, theme.palette.focus_ring.lerp(theme.palette.accent, 0.35), "{}", theme.name);
        let dot = in_theme(Dot::new().tone(Tone::Accent), theme);
        assert!(quads(&dot).iter().any(|q| q.fill == soft.into()), "{}: as painted", theme.name);
    }
}

#[test]
fn a_live_canvas_changes_color_with_the_theme() {
    let canvas = Canvas::live(|frame, _, theme, scene| {
        scene.push_quad(Quad::new(frame, theme.color(Semantic::Highlight)));
    })
    .size(40.0, 10.0);
    let mut ui = ui(canvas);
    let (dark, light) = (Theme::raven_dark(), Theme::raven_light());
    let painted = |ui: &Ui, theme: &Theme| {
        quads(ui).iter().any(|q| q.fill == theme.color(Semantic::Highlight).into() && q.rect.width() == 40.0)
    };
    assert!(painted(&ui, &dark));
    ui.set_theme(light);
    ui.update();
    assert!(painted(&ui, &light) && !painted(&ui, &dark), "the same canvas, in the new colors");
}

#[test]
fn a_live_canvas_goes_with_the_clock() {
    let mut ui = ui(Canvas::live(|frame, time, theme, scene| {
        let at = Rect::new(frame.x() + time as f32, frame.y(), 4.0, 4.0);
        scene.push_quad(Quad::new(at, theme.color(Semantic::Track)));
    })
    .size(40.0, 10.0));
    let track = Theme::raven_dark().color(Semantic::Track);
    let mut x = |time: f64| {
        ui.set_time(time);
        ui.update();
        quads(&ui).iter().find(|q| q.fill == track.into()).expect("painted").rect.x()
    };
    let start = x(1.0);
    assert!((x(9.0) - start - 8.0).abs() < 0.01);
}

fn six_rows(clicked: &Rc<RefCell<Vec<usize>>>) -> Vec<AnyView> {
    (0..6)
        .map(|i| {
            let clicked = clicked.clone();
            let row = ListItem::new(format!("Sector {i}")).icon(IconName::Circle);
            Box::new(row.on_click(move || clicked.borrow_mut().push(i))) as AnyView
        })
        .collect()
}

#[test]
fn a_dense_list_has_rows_of_32() {
    let clicked = Rc::default();
    // Five hairlines between the rows and one on each side.
    let dense = 6.0 * 32.0 + 5.0 + 2.0;
    let mut ui = ui(List::new(six_rows(&clicked)).dense());
    assert!((list_height(&mut ui) - dense).abs() < 0.5, "{}", list_height(&mut ui));
    for i in 0..6 {
        let row = bounds(&mut ui, Role::Button, &format!("Sector {i}"));
        assert!((row.height() - 32.0).abs() < 0.5, "row {i}: {row:?}");
    }
    let mut compact = self::ui(List::new(six_rows(&clicked)).compact());
    assert!((list_height(&mut compact) - (6.0 * 48.0 + 5.0 + 2.0)).abs() < 0.5, "compact is as it was");
}

#[test]
fn a_dense_row_is_reached_in_the_least_target_and_never_takes_the_next_ones_place() {
    let clicked = Rc::new(RefCell::new(Vec::new()));
    let mut ui = ui(List::new(six_rows(&clicked)).dense());
    let least = Theme::raven_dark().interaction.min_target;
    let last = bounds(&mut ui, Role::Button, "Sector 5");
    click(&mut ui, Point::new(last.center().x, last.y() + least - 1.0));
    assert_eq!(*clicked.borrow(), [5], "below the last row, inside its 40");
    click(&mut ui, Point::new(last.center().x, last.y() + least + 1.0));
    assert_eq!(*clicked.borrow(), [5], "and no further");
    // Where two rows meet, each answers for what it shows.
    let second = bounds(&mut ui, Role::Button, "Sector 1");
    click(&mut ui, Point::new(second.center().x, second.y() + 1.0));
    click(&mut ui, Point::new(second.center().x, second.max_y() - 1.0));
    assert_eq!(*clicked.borrow(), [5, 1, 1]);
}

#[test]
fn a_compact_stat_has_its_value_in_the_headline_size() {
    let theme = Theme::raven_dark();
    let headline = theme.text(TextStyle::Headline).size;
    let has = |ui: &Ui, size: f32| runs(ui).iter().any(|(_, s)| *s == size);
    let compact = ui(Stat::new("Cost", "US$ 12").compact());
    assert!(has(&compact, headline) && !has(&compact, 30.0));
    let plain = ui(Stat::new("Cost", "US$ 12"));
    assert!(has(&plain, 30.0) && !has(&plain, headline), "without it, as it was");
    // In a compact theme every stat is one, but the number a screen is about.
    let by_theme = in_theme(Stat::new("Cost", "US$ 12"), compact_theme());
    assert!(has(&by_theme, headline));
    let large = in_theme(Stat::new("Cost", "US$ 12").large(), compact_theme());
    assert!(has(&large, theme.text(TextStyle::Metric).size));
}

#[test]
fn a_compact_card_pads_its_content_by_10() {
    let inset = |card: Card<Text>, theme: Theme| {
        let mut ui = in_theme(card, theme);
        let card = quads(&ui).first().expect("the card").rect;
        let text = ui.access_tree().nodes.into_iter().find(|n| n.name.as_deref() == Some("One"));
        let text = text.expect("the text").bounds;
        (text.x() - card.x(), text.y() - card.y())
    };
    let card = || Card::new(Text::new("One"));
    let dark = Theme::raven_dark();
    assert_eq!(inset(card().compact(), dark), (10.0, 10.0));
    assert_eq!(inset(card(), dark), (24.0, 24.0), "without it, as it was");
    assert_eq!(inset(card(), compact_theme()), (10.0, 10.0));
    assert_eq!(inset(card().compact().padding(16.0), dark), (16.0, 16.0), "a padding of its own wins");
}

#[test]
fn in_a_compact_theme_a_list_is_dense_unless_it_says_how_tall_its_rows_are() {
    let clicked = Rc::default();
    let mut dense = in_theme(List::new(six_rows(&clicked)), compact_theme());
    assert!((list_height(&mut dense) - 199.0).abs() < 0.5, "{}", list_height(&mut dense));
    let mut compact = in_theme(List::new(six_rows(&clicked)).compact(), compact_theme());
    assert!((list_height(&mut compact) - 295.0).abs() < 0.5, "{}", list_height(&mut compact));
}
