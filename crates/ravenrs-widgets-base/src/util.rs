//! Small helpers shared by the built-in components.

use std::rc::Rc;

use ravenrs_core::{Color, PathElement, Point, Quad, Rect};
use ravenrs_layout::LayoutStyle;
use ravenrs_style::{TextStyle, Theme, Weight};
use ravenrs_text::{ICON_FAMILY, TextAttrs};

use crate::IconName;
use crate::context::{BuildCx, NodeId, Paint, Semantics};

/// A stable number for a text key, for [`BuildCx::keyed_child`].
#[doc(hidden)]
pub fn hash_text(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// A disabled control's color.
#[doc(hidden)]
pub fn faded(color: Color) -> Color {
    color.with_alpha(color.a * 0.45)
}

/// Black or white, whichever has more contrast on `fill`: one of them always reaches 4.5:1.
#[doc(hidden)]
pub fn ink_on(fill: Color) -> Color {
    let fill = fill.with_alpha(1.0);
    if fill.contrast_ratio(Color::BLACK) >= fill.contrast_ratio(Color::WHITE) {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

/// Whether an editor takes input. Disabled ones are out of the tab order and
/// fade; read-only ones can still be focused and read, on a lighter fill.
#[derive(Clone, Copy, Debug, Default)]
#[doc(hidden)]
pub struct EditorState {
    pub disabled: bool,
    pub read_only: bool,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl EditorState {
    pub fn accepts_input(self) -> bool {
        !self.disabled && !self.read_only
    }

    pub fn ink(self, color: Color) -> Color {
        if self.disabled { faded(color) } else { color }
    }

    pub fn fill(self, color: Color) -> Color {
        if self.disabled {
            faded(color)
        } else if self.read_only {
            color.with_alpha(color.a * 0.5)
        } else {
            color
        }
    }

    pub fn semantics(self, semantics: Semantics) -> Semantics {
        semantics.disabled(self.disabled).read_only(self.read_only)
    }
}

#[doc(hidden)]
pub fn attrs(theme: &Theme, style: TextStyle, weight: Option<Weight>) -> TextAttrs {
    let t = theme.text(style);
    TextAttrs {
        size: t.size,
        line_height: t.line_height,
        weight: weight.unwrap_or(t.weight).0,
        letter_spacing: t.letter_spacing,
        family: None,
    }
}

/// A one-line label in the type scale.
#[doc(hidden)]
pub fn label(
    cx: &mut BuildCx<'_>,
    text: &str,
    style: TextStyle,
    weight: Option<Weight>,
    color: Color,
) -> NodeId {
    let a = attrs(cx.theme(), style, weight);
    cx.text(text, &a, color, LayoutStyle::leaf())
}

#[doc(hidden)]
pub fn icon_attrs(size: f32) -> TextAttrs {
    TextAttrs {
        size,
        line_height: size,
        weight: 400.0,
        letter_spacing: 0.0,
        family: Some(ICON_FAMILY.into()),
    }
}

/// An icon glyph of `size` logical pixels.
#[doc(hidden)]
pub fn icon(cx: &mut BuildCx<'_>, name: IconName, size: f32, color: Color) -> NodeId {
    let mut glyph = [0u8; 4];
    let s = name.glyph().encode_utf8(&mut glyph);
    let style = LayoutStyle { width: Some(size), height: Some(size), ..LayoutStyle::leaf() };
    cx.text(s, &icon_attrs(size), color, style)
}

/// A few words in a box whose corner is at `at`, outlined in `tone`, which screen readers
/// announce as a status: why a change was refused, or what to do next. `ink` is the color of the
/// words and `fill` the color of the box, so each component keeps its own palette.
#[doc(hidden)]
#[allow(clippy::too_many_arguments, reason = "the parts of one box, each chosen by the caller")]
pub fn bubble(
    cx: &mut BuildCx<'_>,
    icon_name: IconName,
    tone: Color,
    text: &str,
    at: Point,
    ink: Color,
    fill: Color,
) -> NodeId {
    let theme = *cx.theme();
    let words_attrs = attrs(&theme, TextStyle::Callout, None);
    let glyph = icon(cx, icon_name, 16.0, tone);
    let words =
        cx.text(text, &words_attrs, ink, LayoutStyle { max_width: Some(280.0), ..LayoutStyle::leaf() });
    let node = cx.container(
        LayoutStyle {
            absolute: Some((at.x, at.y)),
            padding: ravenrs_core::Insets::symmetric(theme.spacing.s2, theme.spacing.s3),
            spacing: theme.spacing.s2,
            align: ravenrs_layout::Align::Start,
            ..LayoutStyle::stack(ravenrs_layout::Axis::Horizontal)
        },
        &[glyph, words],
        Paint::Quad(crate::context::QuadPaint {
            corner_radius: theme.radii.md,
            border: Some(ravenrs_core::Border { width: 1.0, color: tone }),
            shadow: Some(theme.elevation.raised),
            ..crate::context::QuadPaint::new(fill)
        }),
    );
    cx.semantics(node, Semantics::new(ravenrs_core::Role::Status).name(text.to_owned()));
    node
}

/// A pending focus move inside a group: which item takes focus on its next
/// build. Requesting one also bumps a reactive tick, so the group rebuilds even
/// when nothing else changed (arrow keys in a toolbar only move focus).
#[derive(Clone, Debug)]
#[doc(hidden)]
pub struct FocusTarget {
    target: std::rc::Rc<std::cell::Cell<Option<usize>>>,
    tick: ravenrs_reactive::State<u32>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl FocusTarget {
    #[doc(hidden)]
    pub fn new(initial: Option<usize>) -> Self {
        Self {
            target: std::rc::Rc::new(std::cell::Cell::new(initial)),
            tick: ravenrs_reactive::State::new(0),
        }
    }

    #[doc(hidden)]
    pub fn request(&self, index: usize) {
        self.target.set(Some(index));
        self.tick.update(|t| *t = t.wrapping_add(1));
    }

    /// True once if focus should move to `index`; reading subscribes the build.
    #[doc(hidden)]
    pub fn take(&self, index: usize) -> bool {
        let _ = self.tick.get();
        let hit = self.target.get() == Some(index);
        if hit {
            self.target.set(None);
        }
        hit
    }
}

/// Roving focus for item `index` of `count` in a row or column (radio buttons,
/// tabs, toolbar buttons, menu items): arrow keys move focus to the neighbor,
/// wrapping; Home and End jump to the ends.
#[derive(Clone, Debug)]
#[doc(hidden)]
pub struct Roving {
    #[doc(hidden)]
    pub index: usize,
    #[doc(hidden)]
    pub count: usize,
    #[doc(hidden)]
    pub focus_to: FocusTarget,
}

/// The shared [`FocusTarget`] of a group; call once per build of the group.
/// `initial` focuses that item when the group first appears (an opened menu).
#[doc(hidden)]
pub fn roving_cell(cx: &mut BuildCx<'_>, initial: Option<usize>) -> FocusTarget {
    cx.use_state(|| FocusTarget::new(initial)).get()
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Roving {
    /// Takes focus if an arrow key moved it here, and handles arrow keys on
    /// `node`. `on_move` runs with the new index (to select it, for patterns
    /// where selection follows focus).
    #[doc(hidden)]
    pub fn wire(&self, cx: &mut BuildCx<'_>, node: NodeId, on_move: Option<std::rc::Rc<dyn Fn(usize)>>) {
        self.wire_with(cx, node, on_move, None);
    }

    /// Like [`Self::wire`], with `before` seeing keys first (a menubar title
    /// opens its menu with Down; menu items switch menus with Left and Right).
    #[doc(hidden)]
    pub fn wire_with(
        &self,
        cx: &mut BuildCx<'_>,
        node: NodeId,
        on_move: Option<std::rc::Rc<dyn Fn(usize)>>,
        before: Option<crate::KeyHandler>,
    ) {
        if self.focus_to.take(self.index) {
            // By node: the focusable element may belong to a child widget (a button).
            cx.request_focus_node(node);
        }
        let (index, count, focus_to) = (self.index, self.count, self.focus_to.clone());
        cx.on_key(
            node,
            std::rc::Rc::new(move |key, modifiers| {
                use ravenrs_core::Key;
                if let Some(before) = &before
                    && before(key, modifiers)
                {
                    return true;
                }
                if count == 0 {
                    return false;
                }
                let target = match key {
                    Key::ArrowRight | Key::ArrowDown => (index + 1) % count,
                    Key::ArrowLeft | Key::ArrowUp => (index + count - 1) % count,
                    Key::Home => 0,
                    Key::End => count - 1,
                    _ => return false,
                };
                focus_to.request(target);
                if let Some(on_move) = &on_move {
                    on_move(target);
                }
                true
            }),
        );
    }
}

/// The outline of a five-pointed star, for what the icon font only has as a line.
#[doc(hidden)]
pub fn star_path(center: ravenrs_core::Point, radius: f32) -> Vec<ravenrs_core::PathElement> {
    use ravenrs_core::{PathElement, Point};
    let mut path = Vec::with_capacity(11);
    for point in 0..10 {
        let reach = if point % 2 == 0 { radius } else { radius * 0.45 };
        let angle = -std::f32::consts::FRAC_PI_2 + point as f32 * std::f32::consts::PI / 5.0;
        let at = Point::new(center.x + reach * angle.cos(), center.y + reach * angle.sin());
        path.push(if point == 0 { PathElement::MoveTo(at) } else { PathElement::LineTo(at) });
    }
    path.push(PathElement::Close);
    path
}

/// The outline of a heart that fills `frame`, from a drawing on a grid of 24.
#[doc(hidden)]
pub fn heart_path(frame: ravenrs_core::Rect) -> Vec<ravenrs_core::PathElement> {
    use ravenrs_core::{PathElement, Point};
    let at = |x: f32, y: f32| {
        Point::new(frame.x() + x / 24.0 * frame.width(), frame.y() + y / 24.0 * frame.height())
    };
    vec![
        PathElement::MoveTo(at(12.0, 21.0)),
        PathElement::CubicTo(at(5.0, 15.5), at(2.0, 12.0), at(2.0, 8.0)),
        PathElement::CubicTo(at(2.0, 5.0), at(4.5, 3.0), at(7.0, 3.0)),
        PathElement::CubicTo(at(9.0, 3.0), at(11.0, 4.0), at(12.0, 6.0)),
        PathElement::CubicTo(at(13.0, 4.0), at(15.0, 3.0), at(17.0, 3.0)),
        PathElement::CubicTo(at(19.5, 3.0), at(22.0, 5.0), at(22.0, 8.0)),
        PathElement::CubicTo(at(22.0, 12.0), at(19.0, 15.5), at(12.0, 21.0)),
        PathElement::Close,
    ]
}

/// The outline of a dashed rounded rectangle, just inside `frame`: each corner in one piece,
/// and on each side as many dashes as fit, evenly spread, so that no corner gets a stub.
#[doc(hidden)]
pub fn dashed_outline(
    frame: ravenrs_core::Rect,
    radius: f32,
    width: f32,
    dash: f32,
    gap: f32,
) -> Vec<ravenrs_core::PathElement> {
    use ravenrs_core::{PathElement, Point};

    let mut path = Vec::new();
    if frame.width() <= 0.0 || frame.height() <= 0.0 {
        return path;
    }
    let outer = radius.min(frame.width() / 2.0).min(frame.height() / 2.0).max(0.0);
    let corner = outer.max(width);
    let mut rectangle = |x: f32, y: f32, w: f32, h: f32| {
        path.extend([
            PathElement::MoveTo(Point::new(x, y)),
            PathElement::LineTo(Point::new(x + w, y)),
            PathElement::LineTo(Point::new(x + w, y + h)),
            PathElement::LineTo(Point::new(x, y + h)),
            PathElement::Close,
        ]);
    };
    // Where the dashes of a side of this length start, and how far apart.
    let dashes = |length: f32| {
        let length = length.max(0.0);
        let count = if length > 0.0 { ((length - gap) / (dash + gap)).round().max(1.0) } else { 0.0 };
        let dash = dash.min(length);
        let space = ((length - count * dash) / (count + 1.0)).max(0.0);
        (0..count as u32).map(move |i| space + (dash + space) * i as f32).map(move |from| (from, dash))
    };
    let across = frame.width() - corner * 2.0;
    for (from, long) in dashes(across) {
        let x = frame.x() + corner + from;
        rectangle(x, frame.y(), long, width);
        rectangle(x, frame.max_y() - width, long, width);
    }
    let down = frame.height() - corner * 2.0;
    for (from, long) in dashes(down) {
        let y = frame.y() + corner + from;
        rectangle(frame.x(), y, width, long);
        rectangle(frame.max_x() - width, y, width, long);
    }
    // A quarter of a circle as a cubic curve.
    const K: f32 = 0.552_284_8;
    let centers = [
        (frame.x() + corner, frame.y() + corner, -1.0, -1.0),
        (frame.max_x() - corner, frame.y() + corner, 1.0, -1.0),
        (frame.max_x() - corner, frame.max_y() - corner, 1.0, 1.0),
        (frame.x() + corner, frame.max_y() - corner, -1.0, 1.0),
    ];
    for (cx, cy, sx, sy) in centers {
        let at = |dx: f32, dy: f32| Point::new(cx + sx * dx, cy + sy * dy);
        path.push(PathElement::MoveTo(at(corner, 0.0)));
        path.push(PathElement::CubicTo(at(corner, corner * K), at(corner * K, corner), at(0.0, corner)));
        let rest = corner - width;
        path.push(PathElement::LineTo(at(0.0, rest)));
        path.push(PathElement::CubicTo(at(rest * K, rest), at(rest, rest * K), at(rest, 0.0)));
        path.push(PathElement::Close);
    }
    path
}

/// Paints a spinner of `size` at the center of the element's frame. Being only a paint, it
/// can sit behind content that must keep its size, as in a loading button.
#[doc(hidden)]
pub fn spinner_paint(size: f32, color: Color) -> Paint {
    Paint::Live(Rc::new(move |f: Rect, time, scene| {
        let c = f.center();
        let dot = (size * 0.18).max(2.0);
        let r = size / 2.0 - dot / 2.0;
        // One turn every 0.8 s; the brightness moves continuously around the ring.
        let head = (time / 0.8).fract() as f32 * 8.0;
        for i in 0..8 {
            let a = i as f32 / 8.0 * std::f32::consts::TAU;
            let age = (i as f32 - head).rem_euclid(8.0);
            let alpha = 1.0 - age / 9.0;
            let rect = Rect::new(c.x + r * a.cos() - dot / 2.0, c.y + r * a.sin() - dot / 2.0, dot, dot);
            scene.push_quad(Quad::new(rect, color.with_alpha(color.a * alpha)).radius(dot / 2.0));
        }
    }))
}

/// `#RRGGBB`, or `#RRGGBBAA` when it is not opaque.
#[doc(hidden)]
pub fn to_hex(color: Color) -> String {
    let byte = |channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8;
    let rgb = format!("#{:02X}{:02X}{:02X}", byte(color.r), byte(color.g), byte(color.b));
    if byte(color.a) == 255 { rgb } else { format!("{rgb}{:02X}", byte(color.a)) }
}

/// The outline of a line through `points`: a stroke is a fill of its expanded outline.
#[doc(hidden)]
pub fn stroke_outline(points: &[Point], width: f32) -> Vec<PathElement> {
    let half = width / 2.0;
    let normal = |i: usize| {
        let (a, b) = (points[i.saturating_sub(1)], points[(i + 1).min(points.len() - 1)]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let length = dx.hypot(dy).max(f32::EPSILON);
        (-dy / length * half, dx / length * half)
    };
    let mut outline = Vec::with_capacity(points.len() * 2 + 2);
    for (i, p) in points.iter().enumerate() {
        let (nx, ny) = normal(i);
        let at = Point::new(p.x + nx, p.y + ny);
        outline.push(if i == 0 { PathElement::MoveTo(at) } else { PathElement::LineTo(at) });
    }
    for (i, p) in points.iter().enumerate().rev() {
        let (nx, ny) = normal(i);
        outline.push(PathElement::LineTo(Point::new(p.x - nx, p.y - ny)));
    }
    outline.push(PathElement::Close);
    outline
}

#[cfg(test)]
mod ink_tests {
    use ravenrs_core::Color;

    use super::ink_on;

    #[test]
    fn the_ink_on_any_color_is_black_or_white_and_reads_at_4_5_to_1() {
        let levels = || (0..=16_u8).map(|step| f32::from(step) / 16.0);
        for r in levels() {
            for g in levels() {
                for b in levels() {
                    let fill = Color::rgb(r, g, b);
                    let ink = ink_on(fill);
                    assert!(ink == Color::BLACK || ink == Color::WHITE, "{ink:?} on {fill:?}");
                    assert!(fill.contrast_ratio(ink) >= 4.5, "{ink:?} on {fill:?}");
                    // What is under a translucent color is not known here, so it counts as opaque.
                    assert_eq!(ink_on(fill.with_alpha(0.2)), ink);
                }
            }
        }
    }
}

#[cfg(test)]
mod dash_tests {
    use ravenrs_core::{PathElement, Point, Rect};

    use super::dashed_outline;

    fn points(path: &[PathElement]) -> Vec<Point> {
        path.iter()
            .flat_map(|element| match *element {
                PathElement::MoveTo(p) | PathElement::LineTo(p) => vec![p],
                PathElement::CubicTo(a, b, c) => vec![a, b, c],
                PathElement::Close => vec![],
            })
            .collect()
    }

    #[test]
    fn dashes_stay_inside_the_frame_at_any_size() {
        for (w, h) in [(400.0, 200.0), (30.0, 30.0), (9.0, 200.0), (1.0, 1.0), (0.5, 40.0)] {
            let frame = Rect::new(10.0, 20.0, w, h);
            let path = dashed_outline(frame, 8.0, 1.0, 6.0, 4.0);
            assert!(!path.is_empty());
            for p in points(&path) {
                let inside = p.x >= frame.x() - 2.0
                    && p.x <= frame.max_x() + 2.0
                    && p.y >= frame.y() - 2.0
                    && p.y <= frame.max_y() + 2.0;
                assert!(inside, "{p:?} out of {frame:?}");
            }
        }
    }

    #[test]
    fn a_long_side_has_as_many_dashes_as_fit_and_an_empty_frame_has_none() {
        let path = dashed_outline(Rect::new(0.0, 0.0, 216.0, 16.0), 8.0, 1.0, 6.0, 4.0);
        let contours = path.iter().filter(|e| matches!(e, PathElement::MoveTo(_))).count();
        // 20 dashes on the top and on the bottom, none on the sides, four corners.
        assert_eq!(contours, 44);
        assert!(dashed_outline(Rect::new(0.0, 0.0, 0.0, 40.0), 8.0, 1.0, 6.0, 4.0).is_empty());
    }
}
