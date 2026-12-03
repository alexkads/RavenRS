//! The stories of `ParticleField`: the shapes, the camera, the light and the pointer.
//! Written by hand for #1115.

#[allow(unused_imports)]
use crate::*;
#[allow(unused_imports)]
use ravenrs_core::*;
#[allow(unused_imports)]
use ravenrs_layout::*;
#[allow(unused_imports)]
use ravenrs_reactive::*;
#[allow(unused_imports)]
use ravenrs_style::*;
#[allow(unused_imports)]
use ravenrs_widgets_base::book::{ArgType, ArgValue, Args, ComponentBook, Meta};
#[allow(unused_imports)]
use ravenrs_widgets_base::*;
#[allow(unused_imports)]
use ravenrs_widgets_kit::*;
#[allow(unused_imports)]
use std::collections::{BTreeMap, BTreeSet, HashMap};
#[allow(unused_imports)]
use std::rc::Rc;

/// Two frames of a runner in a dot matrix, drawn for this book.
const RUNNER: [&str; 2] = [
    "....##....\n....##....\n...####...\n..#.##.#..\n.#..##..#.\n....##....\n...#..#...\n..#....#..\n.#......#.\n#........#",
    "....##....\n....##....\n...####...\n...###.#..\n..#.##....\n....##....\n....##....\n...#.#....\n...#..#...\n..#...#...",
];

/// A circuit with straights, a hairpin and a chicane, from 0 to 1 across the field.
fn circuit() -> Vec<Point> {
    [
        (0.12, 0.70),
        (0.30, 0.82),
        (0.55, 0.84),
        (0.78, 0.80),
        (0.90, 0.62),
        (0.86, 0.40),
        (0.70, 0.34),
        (0.62, 0.22),
        (0.48, 0.16),
        (0.32, 0.22),
        (0.26, 0.38),
        (0.14, 0.46),
    ]
    .into_iter()
    .map(|(x, y)| Point::new(x, y))
    .collect()
}

fn shape(name: &str) -> ParticleShape {
    match name {
        "Text" => ParticleShape::text("RAVEN"),
        "Racetrack" => ParticleShape::racetrack(circuit()),
        "Track on terrain" => ParticleShape::layered(vec![
            (ParticleShape::terrain(0.5), 3.0),
            (ParticleShape::racetrack(circuit()).ground(0.5), 2.0),
        ]),
        "Terrain" => ParticleShape::terrain(0.6),
        "Tesseract" => ParticleShape::tesseract(6.0),
        "Sphere" => ParticleShape::sphere(),
        "Runner" => ParticleShape::sprite(RUNNER.iter().map(|f| (*f).to_owned()).collect(), 6.0),
        "Grid" => ParticleShape::grid(3, 2),
        "Circle" => ParticleShape::circle(),
        "Path" => ParticleShape::closed_path(circuit()),
        _ => ParticleShape::cloud(),
    }
}

/// The gallery's example of `ParticleField`, with its settings taken from the story.
#[allow(unused_variables, unused_mut, clippy::redundant_clone, clippy::let_and_return, clippy::clone_on_copy)]
fn render(args: &Args) -> AnyView {
    let first = shape(args.choice("from"));
    let second = shape(args.choice("shape"));
    let mut it = ParticleField::new(first)
        .morph_to(second, None)
        .count(args.number("count") as usize)
        .height(args.number("height") as f32)
        .bloom(args.number("bloom") as f32)
        .trail(args.number("trail") as f32)
        .twinkle(args.number("twinkle") as f32)
        .flow(args.number("flow") as f32)
        .scatter(args.number("scatter") as f32)
        .physics(match args.choice("physics") {
            "Gentle" => ParticlePhysics::gentle(),
            "Fluid" => ParticlePhysics::fluid(),
            "None" => ParticlePhysics::none(),
            _ => ParticlePhysics::lively(),
        });
    let progress = args.number("progress") as f32;
    if progress >= 0.0 {
        it = it.morph_progress(progress);
    }
    let marker = args.number("marker") as f32;
    if marker >= 0.0 {
        it = it.marker(marker);
    }
    if args.choice("camera") == "Orbit" {
        it = it
            .camera(ParticleCamera::orbit(0.35, args.number("pitch") as f32).spin(args.number("spin") as f32))
            .fog(0.6, 1.0);
    }
    it = match args.choice("colors") {
        "Gradient" => it
            .gradient(vec![Semantic::Accent, Semantic::Success, Semantic::Warning], GradientAxis::Horizontal),
        "Height" => {
            it.gradient(vec![Semantic::Success, Semantic::Accent, Semantic::Ink], GradientAxis::Height)
        }
        "Sectors" => it.segments(vec![
            (0.0, 0.33, Semantic::Success),
            (0.33, 0.66, Semantic::Warning),
            (0.66, 1.0, Semantic::Accent),
        ]),
        "Palette" => it.palette(vec![Semantic::Accent, Semantic::Success, Semantic::Danger, Semantic::Ink]),
        _ => it,
    };
    if args.number("drift") != 0.0 {
        it = it.drift(0.0, -(args.number("drift") as f32));
    }
    // With a label it is no longer decoration: screen readers hear it and a test finds it.
    let label = args.text("label");
    if !label.is_empty() {
        it = it.label(label);
    }
    Box::new(it)
}

/// As tall as the column it is in lets it.
fn growing(_: &Args) -> AnyView {
    Box::new(
        VStack::new((
            ParticleField::new(ParticleShape::sphere())
                .count(1_200)
                .physics(ParticlePhysics::gentle())
                .grow(1.0),
            Text::new("All quiet").style(TextStyle::Caption).foreground(Semantic::InkMuted),
        ))
        .spacing(12.0)
        .align(Align::Stretch)
        .height(420.0),
    )
}

const SHAPES: &[&str] = &[
    "Cloud",
    "Text",
    "Runner",
    "Circle",
    "Grid",
    "Path",
    "Racetrack",
    "Terrain",
    "Track on terrain",
    "Sphere",
    "Tesseract",
];

impl ComponentBook for ParticleField {
    fn book() -> Meta {
        Meta::new("Data/ParticleField", render)
            .summary("Thousands of points of light that form a shape, morph into another, flow along a path, show depth through a camera and answer the pointer with springs and a wake.")
            .arg(ArgType::choice("from", &["Cloud", "Circle"], "Cloud"))
            .arg(ArgType::choice("shape", SHAPES, "Text"))
            .arg(ArgType::number("progress", 1.0, -1.0, 1.0, 0.01).description("-1 lets the change run; 0 to 1 holds it there, as a scroll would."))
            .arg(ArgType::number("count", 2_000.0, 0.0, 20_000.0, 100.0))
            .arg(ArgType::number("height", 280.0, 80.0, 800.0, 1.0))
            .arg(ArgType::choice("camera", &["Flat", "Orbit"], "Flat"))
            .arg(ArgType::number("pitch", 0.55, -1.5, 1.5, 0.01))
            .arg(ArgType::number("spin", 0.0, -0.5, 0.5, 0.005))
            .arg(ArgType::choice("colors", &["Accent", "Gradient", "Height", "Sectors", "Palette"], "Accent"))
            .arg(ArgType::number("bloom", 0.8, 0.0, 3.0, 0.05))
            .arg(ArgType::number("trail", 0.0, 0.0, 1.0, 0.05))
            .arg(ArgType::number("twinkle", 0.0, 0.0, 1.0, 0.05))
            .arg(ArgType::number("flow", 0.0, -0.5, 0.5, 0.005))
            .arg(ArgType::number("marker", -1.0, -1.0, 1.0, 0.01).description("-1 shows no marker."))
            .arg(ArgType::number("drift", 0.0, -0.5, 0.5, 0.005))
            .arg(ArgType::number("scatter", 0.0, 0.0, 2.0, 0.05))
            .arg(ArgType::choice("physics", &["Lively", "Gentle", "Fluid", "None"], "Lively"))
            .arg(ArgType::text("label", "").description("Empty: decoration, hidden from screen readers."))
            // The first story is the card's picture in the design system: a thousand points keep
            // it under the 256 KB the design tool reads.
            .story(
                "Logo in particles",
                Args::new().with("count", 1_000.0).with("label", "RavenRS in points of light"),
            )
            .story(
                "Morph between two shapes",
                Args::new().with("from", ArgValue::choice("Circle")).with("shape", ArgValue::choice("Grid")).with("progress", 0.5),
            )
            .story(
                "Flow along a path with sectors",
                Args::new()
                    .with("shape", ArgValue::choice("Path"))
                    .with("colors", ArgValue::choice("Sectors"))
                    .with("flow", 0.04)
                    .with("marker", 0.42)
                    .with("trail", 0.4),
            )
            .story(
                "Dust",
                Args::new()
                    .with("shape", ArgValue::choice("Cloud"))
                    .with("count", 400.0)
                    .with("bloom", 0.4)
                    .with("twinkle", 0.6)
                    .with("drift", 0.02)
                    .with("physics", ArgValue::choice("Gentle")),
            )
            .story(
                "Race track",
                Args::new().with("shape", ArgValue::choice("Racetrack")).with("flow", 0.05).with("trail", 0.3),
            )
            .story(
                "Track on rolling ground",
                Args::new()
                    .with("shape", ArgValue::choice("Track on terrain"))
                    .with("count", 9_000.0)
                    .with("camera", ArgValue::choice("Orbit"))
                    .with("colors", ArgValue::choice("Height"))
                    .with("flow", 0.04)
                    .with("bloom", 0.5),
            )
            .story(
                "Tesseract",
                Args::new()
                    .with("shape", ArgValue::choice("Tesseract"))
                    .with("count", 4_000.0)
                    .with("camera", ArgValue::choice("Orbit"))
                    .with("pitch", 0.3)
                    .with("spin", 0.03)
                    .with("colors", ArgValue::choice("Gradient")),
            )
            .story(
                "Runner sprite",
                Args::new().with("shape", ArgValue::choice("Runner")).with("count", 1_200.0).with("bloom", 1.0),
            )
            .story(
                "Sphere",
                Args::new()
                    .with("shape", ArgValue::choice("Sphere"))
                    .with("count", 3_000.0)
                    .with("camera", ArgValue::choice("Orbit"))
                    .with("pitch", 0.25)
                    .with("spin", 0.02)
                    .with("colors", ArgValue::choice("Gradient")),
            )
            .story(
                "Rolling terrain",
                Args::new()
                    .with("shape", ArgValue::choice("Terrain"))
                    .with("count", 6_000.0)
                    .with("camera", ArgValue::choice("Orbit"))
                    .with("colors", ArgValue::choice("Height")),
            )
            .story(
                "Ring in a palette",
                Args::new()
                    .with("shape", ArgValue::choice("Circle"))
                    .with("colors", ArgValue::choice("Palette"))
                    .with("physics", ArgValue::choice("None")),
            )
            .story(
                "Fluid pointer",
                Args::new()
                    .with("shape", ArgValue::choice("Grid"))
                    .with("count", 5_000.0)
                    .with("physics", ArgValue::choice("Fluid"))
                    .with("trail", 0.5)
                    .with("colors", ArgValue::choice("Gradient")),
            )
            .story_with("Growing in a column", Args::new(), growing)
    }
}
