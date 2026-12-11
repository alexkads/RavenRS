//! Text layers: laid out with the embedded Inter (`ravenrs-text`, the same shaping as the rest of
//! RavenRS), and each glyph's outline (`swash`) turned into curves of the layer, filled with the
//! text's colour, so text stays sharp at any size like every other shape.

use std::cell::RefCell;

use ravenrs_core::{PathElement, Point};
use ravenrs_text::{ShapedGlyph, TextAttrs, TextSystem};
use swash::scale::ScaleContext;
use swash::zeno::{Command, PathData};

use crate::geometry::Matrix;

/// One state of a text layer, from its frame on: what a text document keyframe holds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextStyle {
    /// The text; lines are split at `\r` (as After Effects writes them) or `\n`.
    pub text: String,
    /// The family of its font, from the file's font list.
    pub family: String,
    /// CSS weight of its font (400 regular, 600 and up bold).
    pub weight: f32,
    /// Size in units of the layer.
    pub size: f32,
    /// Fill colour, from 0 to 1; `None` when it has no fill.
    pub fill: Option<[f32; 3]>,
    /// 0 left, 1 right, 2 centre (and 3 to 6, justified, drawn as left).
    pub justify: i64,
    /// From one baseline to the next.
    pub line_height: f32,
    /// Extra space after each character, in thousandths of an em.
    pub tracking: f32,
    /// Box text: the box's top left and size in the layer; the lines wrap at its width.
    pub frame: Option<([f32; 2], [f32; 2])>,
}

thread_local! {
    /// Shaping keeps a font database and scratch space: made once per thread.
    static SHAPING: RefCell<(TextSystem, ScaleContext)> = RefCell::new((TextSystem::new(), ScaleContext::new()));
}

/// The state of a text layer at `frame`: the last one that has begun (the first before it).
pub(crate) fn style_at(states: &[(f32, TextStyle)], frame: f32) -> Option<&TextStyle> {
    states.iter().rev().find(|(at, _)| *at <= frame).or(states.first()).map(|(_, style)| style)
}

/// The outline of `style` through `matrix`. Point text has its first baseline at the layer's
/// origin and lines below it every `line_height`, placed by `justify` (left of the origin's
/// right, centred on it, or ending at it); box text wraps at the box's width, its first baseline
/// an ascent below the box's top.
pub(crate) fn outline(style: &TextStyle, matrix: Matrix) -> Vec<PathElement> {
    let semibold = style.weight >= 550.0;
    let Some(font) = swash::FontRef::from_index(ravenrs_text::inter_font(semibold), 0) else {
        return Vec::new();
    };
    let attrs = TextAttrs {
        size: style.size,
        line_height: style.line_height,
        weight: if semibold { 600.0 } else { 400.0 },
        letter_spacing: style.tracking / 1000.0 * style.size,
        family: None,
    };
    let wrap = style.frame.map(|(_, size)| size[0]);
    SHAPING.with(|cell| {
        let (system, context) = &mut *cell.borrow_mut();
        // Every line, its width and its glyphs, across the paragraphs.
        let mut lines: Vec<(f32, Vec<ShapedGlyph>)> = Vec::new();
        for paragraph in style.text.split(['\r', '\n', '\u{3}']) {
            let mut layout = system.layout(paragraph, &attrs);
            layout.measure(wrap);
            let glyphs = layout.glyphs();
            let broken = layout.lines();
            if broken.is_empty() {
                lines.push((0.0, Vec::new()));
            }
            for line in broken {
                let own = glyphs.iter().filter(|g| line.range.contains(&g.text.start)).cloned().collect();
                lines.push((line.width, own));
            }
        }
        let mut scaler = context.builder(font).size(style.size).hint(false).build();
        let (left, first_baseline, room) = match style.frame {
            Some((at, size)) => (at[0], at[1] + font.metrics(&[]).scale(style.size).ascent, Some(size[0])),
            None => (0.0, 0.0, None),
        };
        let mut out = Vec::new();
        for (number, (width, glyphs)) in lines.iter().enumerate() {
            let start = match (style.justify, room) {
                (1, Some(room)) => left + room - width,
                (2, Some(room)) => left + (room - width) / 2.0,
                (1, None) => -width,
                (2, None) => -width / 2.0,
                _ => left,
            };
            let baseline = first_baseline + number as f32 * style.line_height;
            for glyph in glyphs {
                let Ok(id) = u16::try_from(glyph.id) else { continue };
                let Some(drawn) = scaler.scale_outline(id) else { continue };
                let place = |x: f32, y: f32| matrix.apply((start + glyph.x + x, baseline - y));
                let mut pen = Point::new(0.0, 0.0);
                for command in drawn.path().commands() {
                    match command {
                        Command::MoveTo(p) => {
                            pen = place(p.x, p.y);
                            out.push(PathElement::MoveTo(pen));
                        }
                        Command::LineTo(p) => {
                            pen = place(p.x, p.y);
                            out.push(PathElement::LineTo(pen));
                        }
                        Command::CurveTo(a, b, p) => {
                            pen = place(p.x, p.y);
                            out.push(PathElement::CubicTo(place(a.x, a.y), place(b.x, b.y), pen));
                        }
                        Command::QuadTo(c, p) => {
                            // A quadratic is the cubic with its handles two thirds toward its control.
                            let (control, end) = (place(c.x, c.y), place(p.x, p.y));
                            let toward = |from: Point| {
                                Point::new(
                                    from.x + (control.x - from.x) * 2.0 / 3.0,
                                    from.y + (control.y - from.y) * 2.0 / 3.0,
                                )
                            };
                            out.push(PathElement::CubicTo(toward(pen), toward(end), end));
                            pen = end;
                        }
                        Command::Close => out.push(PathElement::Close),
                    }
                }
            }
        }
        out
    })
}
