//! `ParticleField`, every feature: a name that forms out of dust and scatters, in the colors, the
//! light and the physics picked; a circuit of points with its sectors, a car and a trail; solids seen
//! from a camera that turns, with fog and focus; and snow that keeps falling behind a text. Lines say
//! what each field is showing.

use ravenrs::core::Point;
use ravenrs::prelude::*;

/// The control's name, as the session knows it.
pub const ID: &str = "ParticleFieldDemo";
/// The page's name, as the navigation shows it.
pub const PAGE: &str = "Partículas";

/// What the points of the first field form, in the order of the picker.
pub const SHAPES: [&str; 5] = ["Nome", "Círculo", "Grade", "Onda", "Nuvem"];
/// How the points are colored, in the order of the picker.
pub const COLORS: [&str; 3] = ["Uma cor", "Várias", "Degradê"];
/// How the points answer the pointer, in the order of the picker.
pub const TOUCHES: [&str; 4] = ["Viva", "Suave", "Água", "Nenhuma"];
/// The solids of the camera, in the order of the picker.
pub const SOLIDS: [&str; 3] = ["Esfera", "Terreno", "Hipercubo"];

fn heading(text: &str) -> Text {
    Text::new(text.to_owned()).style(TextStyle::Headline)
}

/// A wave from one side of the field to the other.
fn wave() -> Vec<Point> {
    (0..=60)
        .map(|i| {
            let x = i as f32 / 60.0;
            Point::new(x, 0.5 + 0.3 * (x * std::f32::consts::TAU * 2.0).sin())
        })
        .collect()
}

/// A small circuit, closed.
fn circuit() -> Vec<Point> {
    (0..48)
        .map(|i| {
            let turn = i as f32 / 48.0 * std::f32::consts::TAU;
            let far = 0.38 + 0.08 * (turn * 3.0).sin();
            Point::new(0.5 + far * turn.cos(), 0.5 + far * turn.sin())
        })
        .collect()
}

fn shape(index: usize) -> ParticleShape {
    match index {
        0 => ParticleShape::text("RAVEN"),
        1 => ParticleShape::circle(),
        2 => ParticleShape::grid(40, 12),
        3 => ParticleShape::path(wave()),
        _ => ParticleShape::cloud(),
    }
}

/// A picker that is a list where there is little room.
fn picker<const N: usize>(
    narrow: bool,
    chosen: Binding<usize>,
    names: [&'static str; N],
    label: &str,
) -> AnyView {
    if narrow {
        Box::new(Select::new(chosen, names).label(label.to_owned()))
    } else {
        Box::new(SegmentedControl::new(chosen, names).label(label.to_owned()))
    }
}

/// The page.
#[derive(Debug, Default)]
pub struct ParticleFieldPage;

impl View for ParticleFieldPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let room = cx.viewport().width;
        let narrow = room < 720.0;
        let formed = cx.use_state(|| 0_usize);
        let colors = cx.use_state(|| 2_usize);
        let touch = cx.use_state(|| 0_usize);
        let many = cx.use_state(|| false);
        let halo = cx.use_state(|| true);
        let apart = cx.use_state(|| false);
        let way = cx.use_state(|| 50.0_f32);
        let lap = cx.use_state(|| 25.0_f32);
        let solid = cx.use_state(|| 0_usize);
        let near = cx.use_state(|| 30.0_f32);

        // The name: out of dust, into what the picker says.
        let count = if many.get() { 4_000 } else { 1_500 };
        let first = ParticleField::new(ParticleShape::cloud())
            .morph_to(
                shape(formed.get()),
                Some(Transition::Tween { duration: 0.9, easing: Easing::EaseInOut }),
            )
            .stagger(0.4)
            .swell(0.12)
            .count(count)
            .seed(7)
            .size(1.0, 2.4)
            .spread(1.0)
            .padding(12.0)
            .glow(halo.get())
            .intensity(1.2)
            .twinkle(0.3)
            .scatter(if apart.get() { 0.7 } else { 0.0 })
            .physics(match touch.get() {
                0 => ParticlePhysics::lively(),
                1 => ParticlePhysics::gentle(),
                2 => ParticlePhysics::fluid(),
                _ => ParticlePhysics::none(),
            })
            .height(if narrow { 180.0 } else { 240.0 })
            .label(format!("Pontos de luz: {}", SHAPES[formed.get().min(SHAPES.len() - 1)]));
        let first = match colors.get() {
            0 => first.color(Semantic::Accent),
            1 => first.palette(vec![Semantic::Accent, Semantic::Success, Semantic::Warning]),
            _ => first.gradient(vec![Semantic::Accent, Semantic::Success], GradientAxis::Horizontal),
        };
        let pickers = HStack::new((
            picker(narrow, formed.binding(), SHAPES, "Forma"),
            picker(narrow, colors.binding(), COLORS, "Cores"),
            picker(narrow, touch.binding(), TOUCHES, "Resposta ao ponteiro"),
        ))
        .spacing(12.0)
        .wrap();
        let switches = HStack::new((
            Toggle::new(many.binding()).label("Mais pontos"),
            Toggle::new(halo.binding()).label("Halo"),
            Toggle::new(apart.binding()).label("Espalhar"),
        ))
        .spacing(16.0)
        .wrap();

        // A change of shape held where the slider is, instead of running.
        let held = ParticleField::new(ParticleShape::circle())
            .morph_to(ParticleShape::grid(24, 10), None)
            .morph_progress(way.get() / 100.0)
            .count(900)
            .width(if narrow { (room - 48.0).max(240.0) } else { 360.0 })
            .height(160.0)
            .label("Do círculo à grade");

        // The circuit: sectors in color, points that run, and the car.
        let track = ParticleField::new(ParticleShape::racetrack(circuit()))
            .count(2_000)
            .lane(0.05)
            .flow(0.04)
            .segments(vec![
                (0.0, 0.33, Semantic::Success),
                (0.33, 0.66, Semantic::Warning),
                (0.66, 1.0, Semantic::Accent),
            ])
            .marker(lap.get() / 100.0)
            .trail(0.5)
            .bloom(0.8)
            .height(220.0)
            .label("Circuito de pontos");

        // A solid, from a camera that turns around it.
        let body = match solid.get() {
            0 => ParticleShape::sphere(),
            1 => ParticleShape::terrain(0.6),
            _ => ParticleShape::tesseract(0.1),
        };
        let space = ParticleField::new(body)
            .count(2_000)
            .camera(ParticleCamera::orbit(0.4, 0.5).distance(3.2).zoom(1.1).spin(0.03))
            .gradient(vec![Semantic::Accent, Semantic::Success], GradientAxis::Depth)
            .fog(0.5, 1.0)
            .depth_of_field(near.get() / 100.0, 0.6)
            .height(240.0)
            .label(format!("Sólido: {}", SOLIDS[solid.get().min(SOLIDS.len() - 1)]));

        // Decoration: no name, so screen readers skip it.
        let snow = ParticleField::new(ParticleShape::cloud())
            .count(400)
            .drift(0.01, 0.06)
            .color(Semantic::InkMuted)
            .physics(ParticlePhysics::none())
            .grow(1.0)
            .height(90.0);

        let slider = |value: Binding<f32>, label: &str| {
            Slider::new(value)
                .range(0.0, 100.0)
                .step(5.0)
                .width(if narrow { 220.0 } else { 320.0 })
                .label(label.to_owned())
                .value_format(|v| format!("{v:.0}%"))
        };
        cx.child(
            &VStack::new((
                Text::new(PAGE).style(TextStyle::Title),
                heading("Uma forma que nasce da poeira"),
                first,
                pickers,
                switches,
                Text::new(format!(
                    "Forma: {} · {count} pontos · cores: {} · ponteiro: {}",
                    SHAPES[formed.get().min(SHAPES.len() - 1)],
                    COLORS[colors.get().min(COLORS.len() - 1)],
                    TOUCHES[touch.get().min(TOUCHES.len() - 1)]
                )),
                VStack::new((
                    heading("A mudança presa ao controle"),
                    slider(way.binding(), "Caminho da mudança"),
                    held,
                ))
                .spacing(8.0)
                .align(Align::Start),
                VStack::new((
                    heading("Um circuito em setores"),
                    slider(lap.binding(), "Lugar do carro"),
                    track,
                ))
                .spacing(8.0)
                .align(Align::Stretch),
                VStack::new((
                    heading("Em três dimensões"),
                    picker(narrow, solid.binding(), SOLIDS, "Sólido"),
                    slider(near.binding(), "Distância do foco"),
                    space,
                ))
                .spacing(8.0)
                .align(Align::Stretch),
                heading("Só enfeite"),
                VStack::new((snow, Text::new("Cai sem parar, e o leitor de tela a ignora.")))
                    .spacing(8.0)
                    .align(Align::Stretch),
            ))
            .spacing(12.0)
            .padding(if narrow { 0.0 } else { 16.0 })
            .align(Align::Stretch),
        )
    }
}
