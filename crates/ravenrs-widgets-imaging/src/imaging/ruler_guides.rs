//! Guides pulled out of the rulers of an editor, across a picture: made by a drag from the ruler
//! at the top (a level guide) or at the left (an upright one), moved, removed by dropping them
//! back on a ruler, and locked. They tell where they are in the units of the picture.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use ravenrs_core::{CursorIcon, Key, Point, Quad, Rect, Role, Size};
use ravenrs_layout::{Align, Axis, LayoutStyle};
use ravenrs_reactive::{Binding, Observer};
use ravenrs_style::Semantic;

use super::Ruler;
use super::overlays::{ContentMap, ContentSpace, OverlayBox, gesture_paint, overlay_builders, picture_inks};
use crate::View;
use crate::context::{BuildCx, DragPhase, NodeId, Paint, Semantics};

/// How near, in logical pixels, the pointer must be to take a guide.
const GRAB: f32 = 5.0;

/// Which way a [`RulerGuide`] runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum GuideAxis {
    /// Level, across the picture at a height: pulled from the ruler at the top.
    #[default]
    Horizontal,
    /// Upright, down the picture at a distance from the left: pulled from the ruler at the left.
    Vertical,
}

/// One guide out of a ruler: which way it runs and where, in the units of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct RulerGuide {
    /// Which way it runs.
    pub axis: GuideAxis,
    /// Its height (level) or its distance from the left (upright), in units of the picture.
    pub at: f32,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl RulerGuide {
    /// A level guide at this height.
    pub fn horizontal(at: f32) -> Self {
        Self { axis: GuideAxis::Horizontal, at }
    }

    /// An upright guide at this distance from the left.
    pub fn vertical(at: f32) -> Self {
        Self { axis: GuideAxis::Vertical, at }
    }

    /// Where it is on screen, along its own axis.
    fn on_screen(&self, map: &ContentMap) -> f32 {
        match self.axis {
            GuideAxis::Horizontal => map.screen(Point::new(0.0, self.at)).y,
            GuideAxis::Vertical => map.screen(Point::new(self.at, 0.0)).x,
        }
    }

    /// The same guide moved to where `at` is on screen.
    fn moved_to(self, map: &ContentMap, at: Point) -> Self {
        let content = map.content(at);
        let to = match self.axis {
            GuideAxis::Horizontal => content.y,
            GuideAxis::Vertical => content.x,
        };
        Self { at: to.round(), ..self }
    }
}

/// The guide nearest `at` on screen, within reach: the newest first.
fn guide_at(guides: &[RulerGuide], map: &ContentMap, at: Point) -> Option<usize> {
    guides
        .iter()
        .enumerate()
        .rev()
        .map(|(i, guide)| {
            let along = match guide.axis {
                GuideAxis::Horizontal => at.y,
                GuideAxis::Vertical => at.x,
            };
            (i, (guide.on_screen(map) - along).abs())
        })
        .filter(|(_, off)| *off <= GRAB)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Rulers along the top and the left of a picture, and the guides pulled out of them, bound to
/// the guides in the units of the [space](Self::space). The rulers follow the space: with a
/// [`ContentSpace::View`](crate::ContentSpace::View) they move with the zoom and the pan.
///
/// A drag from the ruler at the top draws a level guide, and one from the ruler at the left an
/// upright one, where it is let go. A drag on a guide moves it, and letting it go back over a
/// ruler, or out of the picture, removes it. [Locked](Self::locked), the guides still show and
/// nothing moves them. The guide last taken is chosen: Delete removes it, the arrows move it a
/// pixel at a time (ten with Shift) and Escape puts back a guide being dragged.
///
/// ```
/// use ravenrs_core::Size;
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{ContentSpace, RulerGuide, RulerGuides};
///
/// let guides = State::new(vec![RulerGuide::horizontal(1200.0)]);
/// let rulers = RulerGuides::new(guides.binding())
///     .locked(false)
///     .on_change(|guides| println!("{} guides", guides.len()))
///     .space(ContentSpace::Fit(Size::new(6000.0, 4000.0)))
///     .size(600.0, 400.0);
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct RulerGuides {
    guides: Binding<Vec<RulerGuide>>,
    frame: OverlayBox,
    locked: bool,
    thickness: f32,
    on_change: Option<Rc<dyn Fn(Vec<RulerGuide>)>>,
    disabled: bool,
    label: Option<String>,
}

impl fmt::Debug for RulerGuides {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RulerGuides")
            .field("locked", &self.locked)
            .field("frame", &self.frame)
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl RulerGuides {
    /// Rulers and guides bound to `guides`, in the units of the [space](Self::space).
    pub fn new(guides: Binding<Vec<RulerGuide>>) -> Self {
        Self {
            guides,
            frame: OverlayBox::default(),
            locked: false,
            thickness: 18.0,
            on_change: None,
            disabled: false,
            label: None,
        }
    }

    /// Keeps the guides where they are: they show, and no drag or key moves, makes or removes
    /// one.
    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    /// The thickness of the rulers, in logical pixels (18 by default).
    pub fn thickness(mut self, thickness: f32) -> Self {
        self.thickness = thickness.max(8.0);
        self
    }

    /// Runs `handler` with all the guides when a drag or a key is done: one step of history.
    pub fn on_change(mut self, handler: impl Fn(Vec<RulerGuide>) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Takes no input while disabled; the rulers and the guides still show.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The name screen readers announce, instead of the one in [`Labels`](crate::Labels).
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

overlay_builders!(RulerGuides, frame);

/// The guide a drag took (none yet when pulled from a ruler), which way a new one runs, and the
/// guides when the drag began.
type Grab = (Option<usize>, GuideAxis, Vec<RulerGuide>);

/// What the guides keep between frames without building again.
#[derive(Default)]
struct RulerMemory {
    /// The guide taken (none yet when pulled from a ruler), which way a new one runs, and the
    /// guides when the drag began.
    grab: RefCell<Option<Grab>>,
    /// Where the picture's box was last painted, on screen.
    frame: Cell<Rect>,
}

/// One drag, from a ruler or on the picture: the guide follows the pointer, and is removed when
/// let go outside the picture.
fn drag_guide(
    memory: &RulerMemory,
    guides: &Binding<Vec<RulerGuide>>,
    space: &ContentSpace,
    chosen: &ravenrs_reactive::State<Option<usize>>,
    phase: DragPhase,
    at: Point,
) -> Option<Vec<RulerGuide>> {
    let frame = memory.frame.get();
    let map = space.map(frame);
    match phase {
        DragPhase::Move => {
            let (taken, axis, before) = memory.grab.borrow().clone()?;
            let mut next = before.clone();
            match taken {
                Some(i) if i < next.len() => next[i] = next[i].moved_to(&map, at),
                _ => {
                    // Pulled out of a ruler: it shows once the pointer is over the picture.
                    if !frame.contains(at) {
                        return None;
                    }
                    let guide = RulerGuide { axis, at: 0.0 }.moved_to(&map, at);
                    next.push(guide);
                    memory.grab.borrow_mut().replace((Some(next.len() - 1), axis, before));
                    chosen.set_if_changed(Some(next.len() - 1));
                }
            }
            if next != guides.get() {
                guides.set(next);
            }
            None
        }
        DragPhase::End => {
            let (taken, _, before) = memory.grab.borrow_mut().take()?;
            let mut now = guides.get();
            if let Some(i) = taken.filter(|i| *i < now.len())
                && !frame.contains(at)
            {
                // Let go over a ruler or out of the picture: it goes.
                now.remove(i);
                chosen.set(None);
                guides.set(now.clone());
            }
            (now != before).then_some(now)
        }
        _ => None,
    }
}

impl View for RulerGuides {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let live = cx.use_state(|| false);
        let is_live = live.get();
        // During a drag it paints from the binding on its own: reading it here too would make
        // every step of the drag a rebuild.
        let current = if is_live {
            Observer::untracked(|| self.guides.get())
        } else {
            self.frame.space.watch();
            self.guides.get()
        };
        let chosen = cx.use_state(|| None::<usize>);
        let memory = cx.use_state(|| Rc::new(RulerMemory::default())).get();
        let (light, dark) = picture_inks(&theme);
        let accent = theme.color(Semantic::Accent);
        let (space, guides, remembered, picked_now) =
            (self.frame.space.clone(), self.guides.clone(), memory.clone(), chosen.clone());
        let paint = gesture_paint(is_live, move |frame, scene| {
            remembered.frame.set(frame);
            let map = space.map(frame);
            let picked = picked_now.get();
            scene.push_clip(frame);
            for (i, guide) in guides.get().iter().enumerate() {
                let at = guide.on_screen(&map).round();
                let width = if Some(i) == picked { 2.0 } else { 1.0 };
                let (line, shade) = match guide.axis {
                    GuideAxis::Horizontal => (
                        Rect::new(frame.x(), at, frame.width(), width),
                        Rect::new(frame.x(), at + width, frame.width(), 1.0),
                    ),
                    GuideAxis::Vertical => (
                        Rect::new(at, frame.y(), width, frame.height()),
                        Rect::new(at + width, frame.y(), 1.0, frame.height()),
                    ),
                };
                scene.push_quad(Quad::new(shade, dark.with_alpha(0.4)));
                scene.push_quad(Quad::new(line, if Some(i) == picked { light } else { accent }));
            }
            scene.pop_clip();
        });
        let (overlay, surface) = self.frame.build(cx, paint);

        // The rulers, in the units of the picture as the box was last laid out.
        let measured = cx.scroll_viewport().unwrap_or(Size::ZERO);
        let map = self.frame.space.map(Rect::new(0.0, 0.0, measured.width, measured.height));
        let origin = map.content(Point::ZERO);
        let scale = map.scale.max(f32::EPSILON);
        let t = self.thickness;
        let horizontal = Ruler::horizontal().scale(scale).origin(origin.x).thickness(t).whole_units();
        let vertical = Ruler::vertical().scale(scale).origin(origin.y).thickness(t).whole_units();
        let pulls = if self.disabled || self.locked {
            [None, None]
        } else {
            [GuideAxis::Horizontal, GuideAxis::Vertical].map(|axis| {
                let (guides, space, memory, chosen, live, on_change) = (
                    self.guides.clone(),
                    self.frame.space.clone(),
                    memory.clone(),
                    chosen.clone(),
                    live.clone(),
                    self.on_change.clone(),
                );
                let pull: Rc<dyn Fn(DragPhase, Point)> = Rc::new(move |phase, at| {
                    if phase == DragPhase::Start {
                        *memory.grab.borrow_mut() = Some((None, axis, guides.get()));
                        live.set_if_changed(true);
                        return;
                    }
                    let done = drag_guide(&memory, &guides, &space, &chosen, phase, at);
                    if phase == DragPhase::End {
                        live.set_if_changed(false);
                    }
                    if let (Some(all), Some(handler)) = (done, &on_change) {
                        handler(all);
                    }
                });
                Some(pull)
            })
        };
        let [pull_top, pull_left] = pulls;
        let top = cx.child(&RulerPull {
            ruler: horizontal,
            axis: GuideAxis::Horizontal,
            thickness: t,
            pull: pull_top,
        });
        let left = cx.child(&RulerPull {
            ruler: vertical,
            axis: GuideAxis::Vertical,
            thickness: t,
            pull: pull_left,
        });
        let corner = cx.container(
            LayoutStyle { width: Some(t), height: Some(t), ..LayoutStyle::leaf() },
            &[],
            Paint::Quad(crate::context::QuadPaint::new(theme.color(Semantic::Surface))),
        );
        let sized = self.frame.width.is_some();
        let top_row = cx.container(
            LayoutStyle { align_self: Some(Align::Stretch), ..LayoutStyle::stack(Axis::Horizontal) },
            &[corner, top],
            Paint::None,
        );
        let body = cx.container(
            LayoutStyle {
                grow: if sized { 0.0 } else { 1.0 },
                align_self: Some(Align::Stretch),
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &[left, overlay],
            Paint::None,
        );
        let root = cx.container(
            LayoutStyle {
                width: self.frame.width.map(|w| w + t),
                grow: if sized { 0.0 } else { self.frame.grow.unwrap_or(1.0) },
                align_self: Some(if sized { Align::Start } else { Align::Stretch }),
                align: Align::Stretch,
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &[top_row, body],
            Paint::None,
        );

        let name = self.label.clone().unwrap_or_else(|| labels.ruler_guides.clone());
        let mut value = labels.ruler_guides_count.replace("{count}", &current.len().to_string());
        if self.locked {
            value = format!("{value}, {}", labels.ruler_guides_locked);
        }
        cx.semantics(surface, Semantics::new(Role::Group).name(name).value(value).disabled(self.disabled));
        if self.disabled || self.locked {
            return root;
        }
        cx.focusable(surface, 0.0);

        // A drag on the picture moves the guide under it.
        let (guides, space, grabbed, choose, dragging, on_change) = (
            self.guides.clone(),
            self.frame.space.clone(),
            memory.clone(),
            chosen.clone(),
            live.clone(),
            self.on_change.clone(),
        );
        cx.on_drag(
            surface,
            Rc::new(move |d| {
                if d.phase == DragPhase::Start {
                    let before = guides.get();
                    let taken = guide_at(&before, &space.map(d.frame), d.position);
                    choose.set_if_changed(taken);
                    if let Some(i) = taken {
                        *grabbed.grab.borrow_mut() = Some((Some(i), before[i].axis, before));
                        dragging.set_if_changed(true);
                    }
                    return;
                }
                let done = drag_guide(&grabbed, &guides, &space, &choose, d.phase, d.position);
                if d.phase == DragPhase::End {
                    dragging.set_if_changed(false);
                }
                if let (Some(all), Some(handler)) = (done, &on_change) {
                    handler(all);
                }
            }),
        );
        let (guides, space, on_change) =
            (self.guides.clone(), self.frame.space.clone(), self.on_change.clone());
        cx.on_key(
            surface,
            Rc::new(move |key, modifiers| {
                if *key == Key::Escape {
                    if let Some((_, _, before)) = memory.grab.borrow_mut().take() {
                        guides.set(before);
                        live.set_if_changed(false);
                        return true;
                    }
                    return chosen.get().is_some() && {
                        chosen.set(None);
                        true
                    };
                }
                let all = guides.get();
                let Some(i) = chosen.get().filter(|i| *i < all.len()) else { return false };
                let far = (if modifiers.shift { 10.0 } else { 1.0 })
                    / space.map(memory.frame.get()).scale.max(f32::EPSILON);
                let mut next = all.clone();
                let guide = all[i];
                match (key, guide.axis) {
                    (Key::Delete | Key::Backspace, _) => {
                        next.remove(i);
                        chosen.set(None);
                    }
                    (Key::ArrowUp, GuideAxis::Horizontal) | (Key::ArrowLeft, GuideAxis::Vertical) => {
                        next[i].at = guide.at - far;
                    }
                    (Key::ArrowDown, GuideAxis::Horizontal) | (Key::ArrowRight, GuideAxis::Vertical) => {
                        next[i].at = guide.at + far;
                    }
                    _ => return false,
                }
                guides.set(next.clone());
                if let Some(handler) = &on_change {
                    handler(next);
                }
                true
            }),
        );
        root
    }
}

/// One ruler, as a view of its own so that a drag on it reaches its own handler: it pulls out a
/// guide.
struct RulerPull {
    ruler: Ruler,
    axis: GuideAxis,
    thickness: f32,
    pull: Option<Rc<dyn Fn(DragPhase, Point)>>,
}

impl View for RulerPull {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let ruler = cx.child(&self.ruler);
        let style = match self.axis {
            GuideAxis::Horizontal => LayoutStyle {
                grow: 1.0,
                height: Some(self.thickness),
                align: Align::Stretch,
                ..LayoutStyle::stack(Axis::Vertical)
            },
            GuideAxis::Vertical => LayoutStyle {
                width: Some(self.thickness),
                align_self: Some(Align::Stretch),
                align: Align::Stretch,
                ..LayoutStyle::stack(Axis::Horizontal)
            },
        };
        let node = cx.container(style, &[ruler], Paint::None);
        if let Some(pull) = &self.pull {
            let pull = pull.clone();
            cx.on_drag(node, Rc::new(move |d| pull(d.phase, d.position)));
            cx.cursor(
                node,
                if self.axis == GuideAxis::Horizontal {
                    CursorIcon::RowResize
                } else {
                    CursorIcon::ColResize
                },
            );
        }
        node
    }
}
