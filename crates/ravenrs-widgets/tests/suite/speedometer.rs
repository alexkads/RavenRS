//! `Speedometer`: a dial with its scale, a red line and a needle, heard with its unit.
#![allow(clippy::expect_used, reason = "test helpers fail loudly")]

use ravenrs_core::{PathPaint, Primitive, Rect, Role, Size};
use ravenrs_layout::Align;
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
    let large = ui(Speedometer::new(142.0).range(0.0, 240.0).unit("km/h").size(220.0));
    assert_eq!(runs(&large), 13 + 2);
    // At the usual size those at the top would touch, so it goes by 40: seven of them.
    let usual = ui(Speedometer::new(142.0).range(0.0, 240.0).unit("km/h"));
    assert_eq!(runs(&usual), 7 + 2);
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

/// The dial and a line of text under it, as a panel puts them.
fn over_a_line(dial: Speedometer) -> (Ui, f32) {
    let mut ui = ui(VStack::new((dial.label("Dial"), Text::new("Below"))).spacing(0.0).align(Align::Start));
    let foot = ui
        .access_tree()
        .nodes
        .iter()
        .find(|n| n.role == Role::ProgressIndicator)
        .map(|n| n.bounds.max_y())
        .expect("the dial");
    (ui, foot)
}

/// The texts over the dial, as boxes of what is inked: from the first letter to the last, up from
/// the baseline.
fn inked(ui: &Ui) -> Vec<Rect> {
    let runs = ui.scene().primitives().iter().filter_map(|p| match p {
        Primitive::Glyphs(run) if !run.glyphs.is_empty() => Some(run),
        _ => None,
    });
    runs.map(|run| {
        let (first, last) = (run.glyphs[0], run.glyphs[run.glyphs.len() - 1]);
        // A digit is at least half as wide as the letters are tall.
        Rect::new(first.x, first.y - run.size * 0.7, last.x - first.x + run.size * 0.5, run.size * 0.7)
    })
    .collect()
}

#[test]
fn the_number_and_its_unit_stay_in_the_box_of_a_small_dial() {
    for size in [64.0, 100.0, 120.0, 150.0, 180.0, 240.0] {
        for sweep in [240.0, 180.0] {
            let dial = Speedometer::new(88.0).range(0.0, 240.0).size(size).sweep(sweep).unit("km/h");
            let (ui, foot) = over_a_line(dial);
            let texts = inked(&ui);
            let (below, dial) = texts.split_last().expect("texts");
            assert!(below.y() >= foot, "the line starts under the dial");
            for text in dial {
                assert!(text.max_y() <= foot, "{size} {sweep}: {text:?} past {foot}");
            }
        }
    }
}

#[test]
fn only_a_readout_past_the_foot_makes_the_dial_taller() {
    let foot = |dial: Speedometer| over_a_line(dial).1;
    let usual = 150.0 * 0.82;
    assert!((foot(Speedometer::new(88.0).size(150.0)) - usual).abs() < 0.5, "no unit");
    for style in [SpeedometerStyle::Racing, SpeedometerStyle::Arc, SpeedometerStyle::Digital] {
        let dial = Speedometer::new(88.0).size(150.0).unit("km/h").style(style);
        assert!((foot(dial) - usual).abs() < 0.5, "{style:?}");
    }
    assert!(foot(Speedometer::new(88.0).size(150.0).unit("km/h")) > usual + 5.0);
    let large = Speedometer::new(88.0).size(300.0).unit("km/h");
    assert!((foot(large) - 300.0 * 0.82).abs() < 0.5, "a large one has the room already");
}

#[test]
fn the_numbers_of_a_small_scale_clear_one_another() {
    for size in [120.0, 150.0, 180.0, 260.0] {
        for (max, sweep) in [(240.0, 240.0), (240.0, 180.0), (100.0, 240.0), (8_000.0, 240.0)] {
            let dial = Speedometer::new(0.0).range(0.0, max).size(size).sweep(sweep);
            let ui = ui(dial);
            let texts = inked(&ui);
            // The last is the value, in the middle.
            let scale = &texts[..texts.len() - 1];
            assert!(scale.len() >= 3, "{size} {max} {sweep}: {}", scale.len());
            for pair in scale.windows(2) {
                assert!(
                    pair[0].max_x() <= pair[1].x()
                        || pair[1].max_x() <= pair[0].x()
                        || pair[0].max_y() <= pair[1].y()
                        || pair[1].max_y() <= pair[0].y(),
                    "{size} {max} {sweep}: {pair:?}"
                );
            }
        }
    }
    // A step the app asked for stays, whatever the size.
    let asked = ui(Speedometer::new(0.0).range(0.0, 240.0).size(150.0).ticks(20.0, 3));
    assert_eq!(runs(&asked), 13 + 1);
    let asked = ui(Speedometer::new(0.0).range(0.0, 240.0).size(150.0).ticks(40.0, 3));
    assert_eq!(runs(&asked), 7 + 1);
}
