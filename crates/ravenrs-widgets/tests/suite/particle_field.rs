//! `ParticleField`: a living picture that rests with reduced motion, says nothing unless named,
//! and answers the pointer.
#![allow(clippy::expect_used, reason = "test helpers fail loudly")]

use ravenrs_core::{Event, Point, Primitive, Role, Size};
use ravenrs_style::Theme;
use ravenrs_widgets::*;

fn ui(view: impl View + 'static) -> Ui {
    let mut ui = Ui::new(view, Theme::raven_dark());
    ui.set_viewport(Size::new(600.0, 300.0), 1.0);
    ui.update();
    ui
}

fn picture(ui: &mut Ui, time: f64) -> String {
    ui.set_time(time);
    ui.update();
    format!("{:?}", ui.scene().primitives())
}

fn field() -> ParticleField {
    ParticleField::new(ParticleShape::cloud())
        .morph_to(ParticleShape::text("RAVEN"), None)
        .count(500)
        .twinkle(0.5)
        .trail(0.4)
        .bloom(0.8)
}

#[test]
fn with_reduced_motion_the_points_rest_in_their_shape() {
    let mut ui = ui(field());
    ui.set_reduced_motion(true);
    ui.update();
    assert_eq!(picture(&mut ui, 1.0), picture(&mut ui, 7.5));
    // Moving, the same two moments differ.
    let mut moving = self::ui(field());
    assert_ne!(picture(&mut moving, 1.0), picture(&mut moving, 7.5));
}

#[test]
fn it_is_decoration_unless_it_has_a_name() {
    let mut plain = ui(field());
    assert!(plain.access_tree().nodes.iter().all(|n| n.role != Role::Image), "decoration is not heard");
    let mut named = ui(field().label("Raven, in light"));
    let image = named.access_tree().nodes.into_iter().find(|n| n.role == Role::Image).expect("an image");
    assert_eq!(image.name.as_deref(), Some("Raven, in light"));
}

#[test]
fn no_points_draw_nothing() {
    let mut ui = ui(ParticleField::new(ParticleShape::sphere()).count(0));
    ui.set_time(1.0);
    ui.update();
    assert!(!ui.scene().primitives().iter().any(|p| matches!(p, Primitive::Quad(_))));
}

#[test]
fn the_pointer_moves_the_points_it_passes() {
    let still =
        ParticleField::new(ParticleShape::grid(1, 1)).count(800).spread(0.0).physics(ParticlePhysics::none());
    let lively = ParticleField::new(ParticleShape::grid(1, 1)).count(800).spread(0.0);
    let run = |field: ParticleField| {
        let mut ui = ui(field);
        for (k, x) in [200.0, 260.0, 320.0, 380.0].into_iter().enumerate() {
            ui.handle_event(&Event::PointerMove { position: Point::new(x, 150.0) });
            ui.set_time(1.0 + k as f64 / 60.0);
            ui.update();
        }
        format!("{:?}", ui.scene().primitives())
    };
    assert_ne!(run(still), run(lively), "the lively field moved where the pointer went");
}

#[test]
fn it_grows_with_the_height_its_column_has_and_keeps_its_own_without_it() {
    let height = |field: ParticleField| {
        let column = VStack::new((field.label("Dust"),)).align(ravenrs_layout::Align::Stretch).height(500.0);
        let mut ui =
            Ui::new(VStack::new((column,)).align(ravenrs_layout::Align::Stretch), Theme::raven_dark());
        ui.set_viewport(Size::new(600.0, 800.0), 1.0);
        ui.update();
        let tree = ui.access_tree();
        tree.nodes.iter().find(|n| n.role == Role::Image).expect("the field").bounds.height()
    };
    let dust = || ParticleField::new(ParticleShape::cloud()).count(50);
    assert_eq!(height(dust()), 240.0);
    assert_eq!(height(dust().grow(1.0)), 500.0);
    for odd in [f32::NAN, f32::INFINITY, -1.0] {
        assert_eq!(height(dust().grow(odd)), 240.0, "{odd} is no growth");
    }
}
