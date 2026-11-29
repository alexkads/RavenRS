//! `Speedometer`: a dial with its scale, a red line and a needle, heard with its unit.
#![allow(clippy::expect_used, reason = "test helpers fail loudly")]

use ravenrs_core::{PathPaint, Primitive, Role, Size};
use ravenrs_style::{Semantic, Theme};
use ravenrs_widgets::*;

fn ui(view: impl View + 'static) -> Ui {
    let mut ui = Ui::new(view, Theme::raven_dark());
    ui.set_viewport(Size::new(400.0, 300.0), 1.0);
    ui.set_time(1.0);
    ui.update();
    ui.set_time(6.0);
    ui.update();
    ui
}

fn runs(ui: &Ui) -> usize {
    ui.scene()
        .primitives()
        .iter()
        .filter(|p| matches!(p, Primitive::Glyphs(g) if !g.glyphs.is_empty()))
        .count()
}

/// Paths in `role`'s color, at any strength.
fn paths_in(ui: &Ui, role: Semantic) -> usize {
    let color = Theme::raven_dark().color(role);
    ui.scene()
        .primitives()
        .iter()
        .filter(|p| matches!(p, Primitive::Path(path) if matches!(path.paint, PathPaint::Solid(c) if c.with_alpha(1.0) == color.with_alpha(1.0))))
        .count()
}

#[test]
fn the_scale_has_a_number_at_each_big_mark_and_the_value_in_the_middle() {
    // 0, 20 … 240: thirteen numbers, the value and the unit.
    let ui = ui(Speedometer::new(142.0).range(0.0, 240.0).unit("km/h"));
    assert_eq!(runs(&ui), 13 + 2);
}

#[test]
fn the_red_line_is_red_and_heard() {
    let mut calm = ui(Speedometer::new(120.0).range(0.0, 240.0).redline(200.0).label("Speed").unit("km/h"));
    assert!(paths_in(&calm, Semantic::Danger) >= 1, "the red stretch of the scale");
    let tree = calm.access_tree();
    let dial = tree.nodes.iter().find(|n| n.role == Role::ProgressIndicator).expect("the dial");
    assert_eq!(dial.name.as_deref(), Some("Speed"));
    assert_eq!(dial.value.as_deref(), Some("120 km/h"));
    let numeric = dial.numeric.as_ref().expect("a number");
    assert_eq!((numeric.value, numeric.min, numeric.max), (120.0, 0.0, 240.0));
    assert!(dial.description.is_none());
    let mut red =
        ui(Localized::new(Labels::pt_br(), Speedometer::new(212.0).range(0.0, 240.0).redline(200.0)));
    let tree = red.access_tree();
    let dial = tree.nodes.iter().find(|n| n.role == Role::ProgressIndicator).expect("the dial");
    assert_eq!(dial.description.as_deref(), Some("Na faixa vermelha"));
}

#[test]
fn with_reduced_motion_the_needle_rests_on_the_value() {
    let mut ui = ui(Speedometer::new(212.0).range(0.0, 240.0).redline(200.0).sweep_on_appear(true));
    ui.set_reduced_motion(true);
    let at = |ui: &mut Ui, t: f64| {
        ui.set_time(t);
        ui.update();
        format!("{:?}", ui.scene().primitives())
    };
    assert_eq!(at(&mut ui, 10.0), at(&mut ui, 10.37));
}

#[test]
fn odd_values_stay_on_the_scale() {
    for value in [f32::NAN, -50.0, 1e9] {
        let mut ui = ui(Speedometer::new(value).range(0.0, 100.0));
        let tree = ui.access_tree();
        let dial = tree.nodes.iter().find(|n| n.role == Role::ProgressIndicator).expect("the dial");
        let v = dial.numeric.as_ref().expect("a number").value;
        assert!((0.0..=100.0).contains(&v), "{value} → {v}");
    }
    let _ = ui(Speedometer::new(5.0).range(5.0, 5.0));
}

#[test]
fn every_style_draws() {
    for style in [
        SpeedometerStyle::Classic,
        SpeedometerStyle::Racing,
        SpeedometerStyle::Arc,
        SpeedometerStyle::Digital,
    ] {
        let ui = ui(Speedometer::new(60.0).style(style).peak(80.0).target(70.0));
        assert!(ui.scene().primitives().iter().any(|p| matches!(p, Primitive::Path(_))), "{style:?}");
    }
}

#[test]
fn the_dial_takes_only_the_theme_colors() {
    let path = format!("{}/../ravenrs-widgets-kit/src/speedometer.rs", env!("CARGO_MANIFEST_DIR"));
    let code = std::fs::read_to_string(path).expect("the source");
    for literal in ["Color::rgb", "Color::rgba", "Color::from_hex", "Color::hex", "Color::new("] {
        assert!(!code.contains(literal), "a color of its own: {literal}");
    }
}
