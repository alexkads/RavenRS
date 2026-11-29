//! `LedBar`: lights that come on with a value, in zones, and blink at the alarm.
#![allow(clippy::expect_used, reason = "test helpers fail loudly")]

use ravenrs_core::{Primitive, Quad, Role, Size};
use ravenrs_style::{Semantic, Theme};
use ravenrs_widgets::*;

fn ui_in(view: impl View + 'static, theme: Theme) -> Ui {
    let mut ui = Ui::new(view, theme);
    ui.set_viewport(Size::new(600.0, 120.0), 1.0);
    ui.set_time(1.0);
    ui.update();
    // Past the change of value.
    ui.set_time(3.0);
    ui.update();
    ui
}

fn ui(view: impl View + 'static) -> Ui {
    ui_in(view, Theme::raven_dark())
}

fn lights(ui: &Ui) -> Vec<Quad> {
    ui.scene()
        .primitives()
        .iter()
        .filter_map(
            |p| if let Primitive::Quad(q) = p { (q.rect.width() == 14.0).then_some(*q) } else { None },
        )
        .collect()
}

fn lit(ui: &Ui, theme: &Theme) -> usize {
    let unlit = theme.color(Semantic::SurfaceElevated);
    lights(ui).iter().filter(|q| q.fill != unlit.into()).count()
}

#[test]
fn the_value_lights_its_share_of_the_lights() {
    let theme = Theme::raven_dark();
    for (value, expected) in [(0.49, 7), (0.0, 0), (1.0, 15)] {
        let ui = ui(LedBar::new(15).value(value));
        assert_eq!(lights(&ui).len(), 15);
        assert_eq!(lit(&ui, &theme), expected, "value {value}");
    }
}

#[test]
fn the_wheel_zones_are_green_red_and_blue_in_every_theme() {
    for theme in [Theme::raven_dark(), Theme::raven_light(), Theme::raven_glass()] {
        let ui = ui_in(LedBar::new(15).value(1.0), theme);
        let colors: Vec<_> = lights(&ui).iter().map(|q| q.fill).collect();
        for (index, color) in colors.iter().enumerate() {
            let role = match index {
                0..=4 => Semantic::Success,
                5..=9 => Semantic::Danger,
                _ => Semantic::Accent,
            };
            assert_eq!(*color, theme.color(role).into(), "light {} in {}", index + 1, theme.name);
        }
    }
}

#[test]
fn past_the_alarm_every_light_blinks_once_a_second() {
    let theme = Theme::raven_dark();
    let mut ui = ui(LedBar::new(15).value(0.91).alarm(0.8));
    ui.set_time(10.25);
    ui.update();
    assert_eq!(lit(&ui, &theme), 15, "on in the first half of a second");
    ui.set_time(10.75);
    ui.update();
    assert_eq!(lit(&ui, &theme), 0, "off in the second half");
}

#[test]
fn with_reduced_motion_the_alarm_stays_on() {
    let theme = Theme::raven_dark();
    let mut ui = ui(LedBar::new(15).value(0.91).alarm(0.8));
    ui.set_reduced_motion(true);
    for time in [20.25, 20.75, 21.6] {
        ui.set_time(time);
        ui.update();
        assert_eq!(lit(&ui, &theme), 15, "at {time}");
    }
}

#[test]
fn odd_values_and_no_lights_draw_safely() {
    let theme = Theme::raven_dark();
    let none = ui(LedBar::new(0).value(0.5));
    assert!(lights(&none).is_empty());
    assert_eq!(lit(&ui(LedBar::new(10).value(f32::NAN)), &theme), 0);
    assert_eq!(lit(&ui(LedBar::new(10).value(7.0)), &theme), 10);
    assert_eq!(lit(&ui(LedBar::new(10).value(-2.0)), &theme), 0);
}

#[test]
fn a_still_bar_asks_for_no_frames() {
    let mut still = ui(LedBar::new(15).value(0.4));
    for k in 0..30 {
        still.set_time(5.0 + f64::from(k) * 0.1);
        still.update();
    }
    assert!(!still.needs_redraw(), "nothing moves, nothing is drawn again");
    let mut blinking = ui(LedBar::new(15).value(0.9).alarm(0.8));
    blinking.set_time(5.6);
    blinking.update();
    blinking.set_time(6.7);
    assert!(blinking.needs_redraw(), "the alarm keeps drawing");
}

#[test]
fn screen_readers_hear_the_name_the_percent_and_the_limit() {
    let mut calm = ui(LedBar::new(15).value(0.72).label("Context"));
    let tree = calm.access_tree();
    let bar = tree.nodes.iter().find(|n| n.role == Role::ProgressIndicator).expect("a progress indicator");
    assert_eq!(bar.name.as_deref(), Some("Context"));
    assert_eq!(bar.value.as_deref(), Some("72%"));
    assert!(bar.description.is_none());
    let mut alarm =
        ui(Localized::new(Labels::pt_br(), LedBar::new(15).value(0.91).alarm(0.8).label("Contexto")));
    let tree = alarm.access_tree();
    let bar = tree.nodes.iter().find(|n| n.role == Role::ProgressIndicator).expect("a progress indicator");
    assert_eq!(bar.description.as_deref(), Some("No limite"));
}

#[test]
fn a_level_meter_keeps_its_peak_lit() {
    let theme = Theme::raven_dark();
    let ui = ui(LedBar::new(10).value(0.3).peak(0.8));
    assert_eq!(lit(&ui, &theme), 4, "three lit and the peak");
    let lights = lights(&ui);
    assert!(
        lights[7].fill != theme.color(Semantic::SurfaceElevated).into(),
        "the eighth light holds the peak"
    );
}
