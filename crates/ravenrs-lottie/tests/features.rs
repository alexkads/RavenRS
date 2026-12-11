//! What a file asks for reaches the curves.
#![allow(clippy::expect_used, reason = "test helpers fail loudly")]

use ravenrs_core::{Color, PathElement, PathFill, PathPaint};
use ravenrs_lottie::Animation;

fn file(layers: &str, assets: &str) -> Vec<PathFill> {
    let json = format!(
        r#"{{"v":"5.7.0","fr":10,"ip":0,"op":10,"w":100,"h":100,"assets":[{assets}],"layers":[{layers}]}}"#
    );
    let animation = Animation::from_json(json.as_bytes()).expect("a Lottie");
    assert_eq!(animation.unsupported(), Vec::<String>::new());
    animation.paths_at(0.0, 1.0)
}

const SOLID_RED_SHAPE: &str = r#"{"ty":"fl","c":{"a":0,"k":[1,0,0,1]},"o":{"a":0,"k":100}}"#;

/// The middle of the first curve of a shape's outline, from its center.
fn star_with(outer_round: f32) -> Vec<PathFill> {
    let star = format!(
        r#"{{"ty":"sr","sy":1,"p":{{"a":0,"k":[50,50]}},"r":{{"a":0,"k":0}},"pt":{{"a":0,"k":5}},
        "ir":{{"a":0,"k":20}},"or":{{"a":0,"k":40}},"is":{{"a":0,"k":0}},"os":{{"a":0,"k":{outer_round}}}}}"#
    );
    file(&format!(r#"{{"ty":4,"ks":{{}},"ip":0,"op":10,"st":0,"shapes":[{star},{SOLID_RED_SHAPE}]}}"#), "")
}

#[test]
fn a_star_bends_its_corners_when_asked() {
    let handles = |paths: &[PathFill]| -> Option<(f32, f32, f32, f32)> {
        paths[0].elements.iter().find_map(|e| match e {
            PathElement::CubicTo(c1, _, p) => Some((c1.x, c1.y, p.x, p.y)),
            _ => None,
        })
    };
    let sharp = star_with(0.0);
    let round = star_with(100.0);
    let Some((x, y, ..)) = handles(&round) else { panic!("curves") };
    // The first corner is at the top; a round one leaves it sideways, along its circle.
    assert!((y - 10.0).abs() < 1e-3, "leaves level: {y}");
    assert!(x > 55.0, "and to the right: {x}");
    if let Some((x, y, px, py)) = handles(&sharp) {
        let straight = (x - 50.0) * (py - 10.0) - (y - 10.0) * (px - 50.0);
        assert!(straight.abs() < 1e-2, "a sharp corner leaves along its side");
    }
}

#[test]
fn the_fill_effect_paints_everything_in_the_layer() {
    let effect = r#"{"ty":21,"ef":[{"ty":3,"ix":1,"v":{"k":0}},{"ty":2,"ix":3,"v":{"k":[0,1,0,1]}},{"ty":0,"ix":7,"v":{"k":0.5}}]}"#;
    let paths = file(
        &format!(
            r#"{{"ty":4,"ks":{{}},"ip":0,"op":10,"st":0,"ef":[{effect}],"shapes":[{{"ty":"rc","p":{{"a":0,"k":[50,50]}},
            "s":{{"a":0,"k":[20,20]}},"r":{{"a":0,"k":0}}}},{SOLID_RED_SHAPE}]}}"#
        ),
        "",
    );
    assert_eq!(paths[0].paint, PathPaint::Solid(Color::rgba(0.0, 1.0, 0.0, 1.0)));
    assert!((paths[0].opacity - 0.5).abs() < 1e-3);
}

#[test]
fn an_image_in_the_file_shows_where_its_layer_puts_it() {
    // One red pixel, as a PNG.
    let png =
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
    let paths = file(
        r#"{"ty":2,"refId":"pic","ks":{"p":{"a":0,"k":[10,20]},"a":{"a":0,"k":[0,0]},"s":{"a":0,"k":[200,100]}},"ip":0,"op":10,"st":0}"#,
        &format!(r#"{{"id":"pic","w":30,"h":40,"e":1,"u":"","p":"data:image/png;base64,{png}"}}"#),
    );
    let PathPaint::Image { image, placement } = &paths[0].paint else { panic!("an image") };
    assert_eq!((image.width(), image.height()), (1, 1));
    assert_eq!(*placement, [60.0, 0.0, 0.0, 40.0, 10.0, 20.0]);
}

#[test]
fn an_image_kept_outside_the_file_is_said_and_not_guessed() {
    let json = br#"{"v":"5.7.0","fr":10,"ip":0,"op":10,"w":100,"h":100,
        "assets":[{"id":"pic","w":30,"h":40,"u":"images/","p":"a.png"}],
        "layers":[{"ty":2,"refId":"pic","ks":{},"ip":0,"op":10,"st":0}]}"#;
    let animation = Animation::from_json(json).expect("a Lottie");
    assert_eq!(animation.unsupported(), ["imagens fora do arquivo"]);
    assert!(animation.paths_at(0.0, 1.0).is_empty());
}

/// The box of every point of these paths: left, top, right, bottom.
fn extent(paths: &[PathFill]) -> (f32, f32, f32, f32) {
    let mut found = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for element in paths.iter().flat_map(|p| p.elements.iter()) {
        let points: Vec<ravenrs_core::Point> = match element {
            PathElement::MoveTo(p) | PathElement::LineTo(p) => vec![*p],
            PathElement::CubicTo(a, b, p) => vec![*a, *b, *p],
            PathElement::Close => vec![],
        };
        for p in points {
            found = (found.0.min(p.x), found.1.min(p.y), found.2.max(p.x), found.3.max(p.y));
        }
    }
    found
}

/// A text layer at (50, 60) with these documents (`"t"` keys), in Inter.
fn text_layer(documents: &str) -> String {
    format!(
        r#"{{"ty":5,"ks":{{"p":{{"a":0,"k":[50,60]}}}},"ip":0,"op":10,"st":0,"t":{{"a":[],"d":{{"k":[{documents}]}}}}}}"#
    )
}

fn text_file(documents: &str, fonts: &str) -> Animation {
    let json = format!(
        r#"{{"v":"5.7.0","fr":10,"ip":0,"op":10,"w":100,"h":100,"fonts":{{"list":[{fonts}]}},"layers":[{}]}}"#,
        text_layer(documents)
    );
    Animation::from_json(json.as_bytes()).expect("a Lottie")
}

const INTER: &str = r#"{"fName":"Inter-Regular","fFamily":"Inter","fStyle":"Regular","ascent":75}"#;

#[test]
fn a_text_layer_is_drawn_as_curves_on_its_baseline_in_its_colour() {
    let centred = r#"{"s":{"t":"Olá","f":"Inter-Regular","s":20,"fc":[1,0.5,0],"j":2,"lh":24,"tr":0},"t":0}"#;
    let animation = text_file(centred, INTER);
    assert_eq!(animation.unsupported(), Vec::<String>::new());
    let paths = animation.paths_at(0.0, 1.0);
    assert_eq!(paths.len(), 1);
    assert_eq!(paths[0].paint, PathPaint::Solid(Color::rgba(1.0, 0.5, 0.0, 1.0)));
    let (left, top, right, bottom) = extent(&paths);
    assert!(((left + right) / 2.0 - 50.0).abs() < 1.5, "centred on the layer: {left}..{right}");
    assert!((bottom - 60.0).abs() < 0.5, "sitting on the baseline: {bottom}");
    assert!(top > 60.0 - 20.0 && top < 60.0 - 12.0, "as tall as its capitals and accent: {top}");
    assert!(right - left > 25.0 && right - left < 45.0, "three letters of 20: {}", right - left);
}

#[test]
fn text_ends_at_the_origin_when_right_justified_and_changes_with_its_documents() {
    let documents = r#"{"s":{"t":"Um","f":"Inter-Regular","s":20,"fc":[1,1,1],"j":1,"lh":24},"t":0},
        {"s":{"t":"Um\rDois","f":"Inter-Regular","s":20,"fc":[1,1,1],"j":1,"lh":24},"t":5}"#;
    let animation = text_file(documents, INTER);
    let (_, top, right, bottom) = extent(&animation.paths_at(0.0, 1.0));
    // The line's advance ends at the origin; the ink stops a side bearing before it.
    assert!(right <= 50.0 && right > 47.0, "ends at the origin: {right}");
    let (_, later_top, _, later_bottom) = extent(&animation.paths_at(0.6, 1.0));
    assert!((later_top - top).abs() < 0.5, "the first line stays where it was");
    assert!(
        (later_bottom - bottom - 24.0).abs() < 1.0,
        "the second line a line height below: {later_bottom}"
    );
}

#[test]
fn box_text_wraps_at_its_width_and_another_family_is_said() {
    let boxed = r#"{"s":{"t":"uma frase longa que quebra","f":"Arial-BoldMT","s":10,"fc":[0,0,0],"j":0,"lh":12,"sz":[40,80],"ps":[-20,-10]},"t":0}"#;
    let arial = r#"{"fName":"Arial-BoldMT","fFamily":"Arial","fStyle":"Bold","ascent":72}"#;
    let animation = text_file(boxed, arial);
    assert_eq!(animation.unsupported(), vec!["fonte Arial, desenhada com Inter".to_owned()]);
    let (left, top, right, bottom) = extent(&animation.paths_at(0.0, 1.0));
    assert!(left >= 30.0 - 0.5 && right <= 70.5, "inside the box: {left}..{right}");
    assert!(top >= 50.0 - 0.5, "below the box's top: {top}");
    assert!(bottom - top > 24.0, "on several lines: {}", bottom - top);
}
