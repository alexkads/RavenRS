//! The brush over a picture: the circle of its size and feather that follows the pointer, the
//! stroke a drag paints, told in the units of the picture, and the mask painted so far, shown
//! over it.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use ravenrs_core::{Color, CursorIcon, ImageData, ImageQuad, Key, Point, Quad, Rect, Role};
use ravenrs_reactive::Binding;

use super::overlays::{ContentSpace, OverlayBox, gesture_paint, overlay_builders, picture_inks};
use crate::View;
use crate::context::{BuildCx, DragPhase, NodeId, Semantics};

/// How much a press of `[` or `]`, or a notch of the wheel, changes the size: a tenth of it, so
/// that small and large brushes take the same number of steps.
const SIZE_STEP: f32 = 0.1;

/// The brush of a retouch or a local adjustment, over a picture: a circle of the
/// [`radius`](Self::new) and the [feather](Self::feather) follows the pointer, and a drag tells
/// each point of the stroke in the units of the [space](Self::space), at any zoom. The
/// [mask](Self::mask) painted so far shows over the picture, while [shown](Self::mask_shown).
///
/// `[` and `]` make it smaller and larger, as does the wheel with Alt held; the size stays between
/// [`min_radius`](Self::min_radius) and [`max_radius`](Self::max_radius). `O` shows and hides the
/// mask. What a stroke does to the picture is the app's: nothing here paints pixels.
///
/// ```
/// use ravenrs_core::Size;
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{BrushOverlay, ContentSpace};
///
/// let radius = State::new(40.0_f32);
/// let brush = BrushOverlay::new(radius.binding())
///     .feather(0.5)
///     .on_stroke_point(|at| println!("paint at {at:?}"))
///     .on_stroke_end(|| println!("one step of history"))
///     .space(ContentSpace::Fit(Size::new(6000.0, 4000.0)))
///     .size(600.0, 400.0);
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct BrushOverlay {
    radius: Binding<f32>,
    feather: f32,
    min_radius: f32,
    max_radius: f32,
    frame: OverlayBox,
    mask: Option<ImageData>,
    mask_shown: Option<Binding<bool>>,
    mask_opacity: f32,
    on_stroke_point: Option<Rc<dyn Fn(Point)>>,
    on_stroke_end: Option<Rc<dyn Fn()>>,
    disabled: bool,
    label: Option<String>,
}

impl fmt::Debug for BrushOverlay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BrushOverlay")
            .field("radius", &self.radius.get())
            .field("feather", &self.feather)
            .field("frame", &self.frame)
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl BrushOverlay {
    /// A brush whose radius, in the units of its [space](Self::space), is bound to `radius`:
    /// `[`, `]` and Alt with the wheel change it there.
    pub fn new(radius: Binding<f32>) -> Self {
        Self {
            radius,
            feather: 0.0,
            min_radius: 1.0,
            max_radius: 2500.0,
            frame: OverlayBox::default(),
            mask: None,
            mask_shown: None,
            mask_opacity: 0.5,
            on_stroke_point: None,
            on_stroke_end: None,
            disabled: false,
            label: None,
        }
    }

    /// How much of the radius fades, from 0 (a hard edge, by default) to 1 (soft from the
    /// middle): a second circle shows where the fade starts.
    pub fn feather(mut self, feather: f32) -> Self {
        self.feather = feather.clamp(0.0, 1.0);
        self
    }

    /// The smallest radius the keys and the wheel reach (1 by default).
    pub fn min_radius(mut self, radius: f32) -> Self {
        self.min_radius = radius.max(0.0);
        self
    }

    /// The largest radius the keys and the wheel reach (2500 by default).
    pub fn max_radius(mut self, radius: f32) -> Self {
        self.max_radius = radius.max(self.min_radius);
        self
    }

    /// The mask painted so far, laid over the whole content: an image the size of the
    /// picture, or smaller and stretched over it. [`mask_image`](Self::mask_image) makes one from
    /// the coverage of a mask.
    pub fn mask(mut self, mask: ImageData) -> Self {
        self.mask = Some(mask);
        self
    }

    /// Whether the [mask](Self::mask) shows, which `O` turns over. Without it, the mask always
    /// shows.
    pub fn mask_shown(mut self, shown: Binding<bool>) -> Self {
        self.mask_shown = Some(shown);
        self
    }

    /// How opaque the [mask](Self::mask) is drawn (0.5 by default), so the picture shows through.
    pub fn mask_opacity(mut self, opacity: f32) -> Self {
        self.mask_opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// Runs `handler` with each point of a stroke, from the press on, in the units of the
    /// [space](Self::space). Points out of the content are told too: a brush at the edge paints
    /// over it.
    pub fn on_stroke_point(mut self, handler: impl Fn(Point) + 'static) -> Self {
        self.on_stroke_point = Some(Rc::new(handler));
        self
    }

    /// Runs `handler` when a stroke ends: one step of history.
    pub fn on_stroke_end(mut self, handler: impl Fn() + 'static) -> Self {
        self.on_stroke_end = Some(Rc::new(handler));
        self
    }

    /// Takes no input and draws no circle while disabled, which leaves the pointer to what is
    /// underneath; the mask still shows.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The name screen readers announce, instead of the one in [`Labels`](crate::Labels).
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// A mask to show from its coverage, one byte a pixel (0 untouched, 255 fully painted),
    /// in `color`: what a mask is drawn with, red as a rubylith by default in most editors.
    /// Returns `None` when the coverage does not match the size.
    pub fn mask_image(width: u32, height: u32, coverage: &[u8], color: Color) -> Option<ImageData> {
        if coverage.len() != width as usize * height as usize {
            return None;
        }
        let to8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let (r, g, b) = (to8(color.r), to8(color.g), to8(color.b));
        let pixels: Vec<u8> = coverage.iter().flat_map(|&a| [r, g, b, a]).collect();
        ImageData::from_rgba8(width, height, pixels)
    }
}

overlay_builders!(BrushOverlay, frame);

/// What hears each point of a stroke.
type PointHandler = Rc<dyn Fn(Point)>;

/// What a brush keeps between frames without building again.
#[derive(Default)]
struct BrushMemory {
    /// Where the pointer is, on screen, while over the brush.
    pointer: Cell<Option<Point>>,
    /// Whether a stroke is being drawn.
    painting: Cell<bool>,
    frame: Cell<Rect>,
    /// The handlers, read when the gesture comes, so that a build in the middle of a stroke does
    /// not lose it.
    on_point: RefCell<Option<PointHandler>>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose(part = "part1"))]
impl BrushOverlay {
    /// The radius one step larger (`grow`) or smaller, inside the limits.
    fn stepped(radius: f32, grow: bool, least: f32, most: f32) -> f32 {
        let step = (radius * SIZE_STEP).max(1.0);
        let next = if grow { radius + step } else { radius - step };
        next.clamp(least, most)
    }
}

impl View for BrushOverlay {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let hovered = cx.is_hover_within();
        let memory = cx.use_state(|| Rc::new(BrushMemory::default())).get();
        *memory.on_point.borrow_mut() = self.on_stroke_point.clone();
        // Over it, the circle follows the pointer on its own: a move costs no build. The radius
        // and the view are read here, so that a new size is said at once; they change on a key or
        // a zoom, not on each move.
        let live = hovered || memory.painting.get();
        self.frame.space.watch();
        let radius = self.radius.get();
        let shown = self.mask_shown.as_ref().is_none_or(Binding::get);
        let (light, dark) = picture_inks(&theme);
        let (space, radius_of, remembered, feather) =
            (self.frame.space.clone(), self.radius.clone(), memory.clone(), self.feather);
        let mask = self.mask.clone().filter(|_| shown);
        let (opacity, draws_circle) = (self.mask_opacity, !self.disabled);
        let paint = gesture_paint(live, move |frame, scene| {
            remembered.frame.set(frame);
            let map = space.map(frame);
            scene.push_clip(frame);
            if let Some(mask) = &mask {
                let mut quad = ImageQuad::new(map.placed, mask.clone());
                quad.opacity = opacity;
                scene.push_image(quad);
            }
            let at = remembered.pointer.get().filter(|_| draws_circle);
            if let Some(at) = at {
                let r = radius_of.get().max(0.0) * map.scale;
                let circle = |r: f32, width: f32, color: Color| {
                    Quad::new(Rect::new(at.x - r, at.y - r, 2.0 * r, 2.0 * r), Color::TRANSPARENT)
                        .radius(r)
                        .border(width, color)
                };
                // Two inks, so it reads over a light and a dark picture alike.
                scene.push_quad(circle(r + 1.0, 1.0, dark.with_alpha(0.6)));
                scene.push_quad(circle(r, 1.0, light));
                if feather > 0.0 {
                    let inner = r * (1.0 - feather);
                    if inner >= 1.0 {
                        scene.push_quad(circle(inner, 1.0, light.with_alpha(0.6)));
                    }
                }
            }
            scene.pop_clip();
        });
        let (root, surface) = self.frame.build(cx, paint);
        let name = self.label.clone().unwrap_or_else(|| labels.brush.clone());
        let semantics = Semantics::new(Role::Group)
            .name(name)
            .value(labels.brush_size.replace("{size}", &format!("{radius:.0}")))
            .disabled(self.disabled);
        cx.semantics(surface, semantics);
        if !hovered {
            memory.pointer.set(None);
        }
        if self.disabled {
            return root;
        }
        cx.focusable(surface, 0.0);
        cx.cursor(surface, CursorIcon::Default);
        let tracked = memory.clone();
        cx.on_pointer_move(surface, Rc::new(move |at, _| tracked.pointer.set(Some(at))));
        let (space, stroke, on_end) = (self.frame.space.clone(), memory.clone(), self.on_stroke_end.clone());
        cx.on_drag(
            surface,
            Rc::new(move |d| {
                stroke.pointer.set(Some(d.position));
                let told = || {
                    let at = space.map(d.frame).content(d.position);
                    if let Some(handler) = stroke.on_point.borrow().clone() {
                        handler(at);
                    }
                };
                match d.phase {
                    DragPhase::Start => {
                        stroke.painting.set(true);
                        told();
                    }
                    DragPhase::Move if stroke.painting.get() => told(),
                    DragPhase::End if stroke.painting.replace(false) => {
                        told();
                        if let Some(handler) = &on_end {
                            handler();
                        }
                    }
                    // The base may add more; they act as nothing here.
                    _ => {}
                }
            }),
        );
        let (radius, least, most) = (self.radius.clone(), self.min_radius, self.max_radius);
        let shown = self.mask_shown.clone();
        cx.on_key(
            surface,
            Rc::new(move |key, modifiers| {
                if modifiers.ctrl || modifiers.meta || modifiers.alt {
                    return false;
                }
                match key {
                    Key::Character(c) if c == "[" || c == "]" => {
                        let next = Self::stepped(radius.get(), c == "]", least, most);
                        radius.set(next);
                        true
                    }
                    Key::Character(c) if c.eq_ignore_ascii_case("o") => {
                        let Some(shown) = &shown else { return false };
                        shown.set(!shown.get());
                        true
                    }
                    _ => false,
                }
            }),
        );
        // The wheel sizes the brush only with Alt held: without it, it is left to the view under
        // the brush, which zooms or scrolls.
        if cx.held().alt {
            let (radius, least, most) = (self.radius.clone(), self.min_radius, self.max_radius);
            cx.on_wheel(
                surface,
                Rc::new(move |delta| {
                    if delta.y.abs() < f32::EPSILON {
                        return;
                    }
                    radius.set(Self::stepped(radius.get(), delta.y < 0.0, least, most));
                }),
            );
        }
        root
    }
}
