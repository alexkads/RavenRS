//! The windows over the area, what is in the hand, and the guide under it.

use std::rc::Rc;

use ravenrs_animation::{Easing, Transition};
use ravenrs_core::{Border, CursorIcon, Effect, Insets, Key, Point, Quad, Rect, Role, Size};
use ravenrs_layout::{Align, Axis, LayoutStyle};
use ravenrs_reactive::State;
use ravenrs_style::{Semantic, TextStyle, Weight};

use super::area::{
    Actions, DockArea, FLOAT_MIN, GRAB, KEY_FLOATING, KEY_STRIP, Options, Parts, Sizing, TAB_HEIGHT,
    badge_of, float_key, heard, key_of, panel_items, placed, unsaved_dot,
};
use super::drag::{self, Dragger, Shown, WindowBox};
use super::geometry::{self, Arranged};
use super::layout::{DockLayout, Tree};
use super::native::{Desk, Native, Over};
use super::settle::{Look, Settling};
use super::targets::On;
use crate::context::{BuildCx, DragPhase, NodeId, Paint, Placement, QuadPaint, Semantics};
use crate::motion::Motion;
use crate::overlay::Entry;
use crate::util;
use crate::view::View;
use crate::{ButtonSize, ButtonStyle, IconButton, IconName, Labels};

/// What an overlay counts as the margin of the window, which keeps its corner there.
const OVERLAY_AT: f32 = 16.0;
/// How long what is in the hand takes to change its size, in seconds.
const CARD_SECONDS: f32 = 0.16;
/// How strongly the place of a window shows while the window is out in the hand.
const GONE: f32 = 0.35;

/// What is in the hand in this build: where it shows and the words under it.
pub(super) struct InHand {
    pub rect: Rect,
    /// Its place once it stops changing size, which the words go with.
    settled: Rect,
    words: String,
}

#[cfg_attr(feature = "live", ravenrs_live::expose(part = "part2"))]
impl DockArea {
    /// Where everything is in a room of `size`.
    pub(super) fn arrange(
        &self,
        cx: &BuildCx<'_>,
        desk: &Desk,
        layout: &DockLayout,
        size: Size,
        sizing: Option<&Sizing>,
    ) -> Shown {
        let area = geometry::arrange(layout, size, &self.metrics);
        let mut boxes = Vec::new();
        let mut windows = Vec::new();
        let mut natives = Vec::new();
        for (id, front) in layout.window_ids().into_iter().zip(layout.floating_windows()) {
            if let Some(screen) = layout.screen_rect(front).filter(|_| desk.supported()) {
                natives.extend(self.native(cx, desk, layout, (id, front), screen, sizing));
                continue;
            }
            let (Some(rect), Some(node)) = (layout.floating_rect(front), layout.tree(Tree::Window(id)))
            else {
                continue;
            };
            let rect = match sizing.filter(|sizing| sizing.window == id) {
                Some(sizing) => sizing.rect,
                None => geometry::clamp_floating(rect, size, FLOAT_MIN),
            };
            let arranged = geometry::arrange_inside(node, id, rect, &self.metrics);
            boxes.push(WindowBox { id, front: front.to_owned(), rect });
            windows.push(arranged);
        }
        Shown { area, windows, boxes, natives }
    }

    /// Where what is held goes once it stops changing size, relative to what the pointer is over.
    /// It stays inside `view`, if there is one.
    pub(super) fn settled(&self, cx: &mut BuildCx<'_>, held: &drag::PanelDrag, view: Option<Rect>) -> Rect {
        let words = drag::words(&cx.labels(), held, &|id| self.title_of(id).to_owned());
        let tip = drag::tip_width(cx, &words);
        let card = held.held.tab + if held.held.panels.len() > 1 { 70.0 } else { 6.0 };
        let view = view.unwrap_or(Rect::new(0.0, 0.0, f32::INFINITY, f32::INFINITY));
        drag::look(held, view, card, tip)
    }

    /// Follows the pointer with what is in the hand. Call it in every build, in the same order.
    pub(super) fn in_hand(&self, cx: &mut BuildCx<'_>, parts: Parts<'_>) -> Option<InHand> {
        let held = parts.drag.get().filter(|drag| drag.moving);
        let Some(held) = held else {
            // The next one starts from the box it is taken from.
            let from = parts.drag.get().map_or(Rect::ZERO, |drag| {
                Rect::new(
                    drag.from.x() - drag.at.x,
                    drag.from.y() - drag.at.y,
                    drag.from.width(),
                    drag.from.height(),
                )
            });
            cx.animated(from, Transition::Instant);
            return None;
        };
        let labels = cx.labels();
        let words = drag::words(&labels, &held, &|id| self.title_of(id).to_owned());
        let (root, window) = (parts.frames.root.get(), cx.viewport());
        let view = Rect::new(-root.x(), -root.y(), window.width, window.height);
        let outside = held.outside();
        let settled = self.settled(cx, &held, (!outside).then_some(view));
        // Only its shape takes time: its place follows the pointer at once.
        let (dx, dy) = (held.at.x, held.at.y);
        let shape = Rect::new(settled.x() - dx, settled.y() - dy, settled.width(), settled.height());
        // A window of the system has its size at once.
        let taking =
            if outside { Transition::Instant } else { Transition::tween(CARD_SECONDS, Easing::EaseOut) };
        let shape = cx.animated(shape, taking);
        let rect = Rect::new(shape.x() + dx, shape.y() + dy, shape.width(), shape.height());
        *parts.frames.look.borrow_mut() = (held.over == Over::Area).then(|| Look {
            panels: held.held.panels.clone(),
            title: self.name_of(&labels, &held.held.panels, &held.held.front),
            rect,
        });
        Some(InHand { rect, settled, words })
    }

    /// The name of a window, or of what is in the hand.
    pub(super) fn name_of(&self, labels: &Labels, panels: &[String], front: &str) -> String {
        let title = self.title_of(front);
        if panels.len() > 1 {
            format!("{title} {}", labels.dock_and_more_name(panels.len() - 1))
        } else {
            title.to_owned()
        }
    }

    /// The windows over the area, from the back to the front. The one in the hand is given back
    /// instead, as it shows over everything.
    pub(super) fn build_windows(
        &self,
        cx: &mut BuildCx<'_>,
        parts: Parts<'_>,
        settling: &Settling,
        hand: Option<&InHand>,
        nodes: &mut Vec<NodeId>,
    ) -> Option<NodeId> {
        let held = parts.drag.get().filter(|drag| drag.moving && drag.held.window);
        let mut lifted = None;
        for (window, placed) in parts.arranged.boxes.iter().zip(&parts.arranged.windows) {
            let held = held.as_ref().filter(|drag| drag.holds(&window.front));
            let in_hand = hand.filter(|_| held.is_some_and(|drag| !drag.outside()));
            let look = in_hand.map_or_else(|| settling.window(window), |hand| on_screen(parts, hand.rect));
            let how = match (held, in_hand) {
                (None, _) => How::Still,
                (_, Some(_)) => How::InHand,
                // It left in a window of its own. What started the drag stays, or the drag ends.
                _ => How::Gone,
            };
            let node = self.build_window(cx, parts, window, placed, look, how);
            if in_hand.is_some() {
                lifted = Some(node);
            } else {
                nodes.push(node);
            }
        }
        lifted
    }

    /// A window of the system, from inside it.
    pub(super) fn build_native(
        &self,
        cx: &mut BuildCx<'_>,
        parts: Parts<'_>,
        native: &Native,
        look: Rect,
        carries: bool,
    ) -> NodeId {
        let how = if carries { How::InHand } else { How::Still };
        self.build_window(cx, parts, &native.inner, &native.arranged, look, how)
    }

    fn build_window(
        &self,
        cx: &mut BuildCx<'_>,
        parts: Parts<'_>,
        window: &WindowBox,
        inside: &Arranged,
        look: Rect,
        how: How,
    ) -> NodeId {
        // Its panels are built under the area, so that each keeps what it holds wherever it goes.
        let (mut strip, mut body) = (None, Vec::new());
        match inside.groups.as_slice() {
            _ if how == How::Gone => {}
            [group] => {
                if group.panels.len() > 1 {
                    let first = group.panels.first().map(String::as_str).unwrap_or_default();
                    strip = Some(cx.keyed_child(key_of(KEY_STRIP, first), &self.strip(group, parts, true)));
                }
                body.push(self.build_body(cx, group, parts));
            }
            groups => {
                let (x, y) = (window.rect.x(), window.rect.y() + TAB_HEIGHT);
                let local = |rect: Rect| Rect::new(rect.x() - x, rect.y() - y, rect.width(), rect.height());
                let mut all: Vec<NodeId> = groups
                    .iter()
                    .map(|group| self.build_group(cx, group, local(group.rect), parts))
                    .collect();
                all.extend(inside.bars.iter().map(|bar| self.build_bar(cx, bar, local(bar.rect), parts)));
                let style = LayoutStyle {
                    grow: 1.0,
                    height: Some(0.0),
                    min_height: Some(0.0),
                    overflow_hidden: true,
                    ..LayoutStyle::stack(Axis::Vertical)
                };
                body.push(cx.container(style, &all, Paint::None));
            }
        }
        let view = WindowView {
            area: self,
            window,
            panels: inside.groups.iter().flat_map(|group| group.panels.iter().cloned()).collect(),
            divided: inside.groups.len() > 1,
            look,
            how,
            strip,
            body,
            parts,
        };
        cx.keyed_child(key_of(KEY_FLOATING, &window.id.to_string()), &view)
    }

    /// The buttons to let go on, the room a drop takes, and the edges it was drawn to.
    pub(super) fn build_guide(&self, cx: &mut BuildCx<'_>, parts: Parts<'_>, nodes: &mut Vec<NodeId>) {
        let here = parts.actions.desk.here;
        let Some(held) = parts.drag.get().filter(|drag| drag.moving && drag.over == here) else { return };
        let aim = held.found.aim.as_ref();
        if let Some(rect) = aim.and_then(|aim| aim.mark) {
            nodes.push(drag::mark(cx, rect, held.refused()));
        }
        for button in &held.found.buttons {
            let on = aim.is_some_and(|aim| matches!(&aim.on, On::Button(spot, rect) if *spot == button.spot && *rect == button.rect));
            nodes.push(drag::guide_button(cx, button, on));
        }
        let warning = cx.theme().color(Semantic::Warning);
        for line in &held.lines {
            let node = cx.container(placed(*line), &[], Paint::Quad(QuadPaint::new(warning)));
            cx.semantics(node, Semantics::hidden());
            nodes.push(node);
        }
    }

    /// What was in the hand, on its way to a group that had panels already, or back.
    pub(super) fn build_flying(
        &self,
        cx: &mut BuildCx<'_>,
        settling: &Settling,
        shown: &Shown,
        nodes: &mut Vec<NodeId>,
    ) {
        let Some((look, shows)) = settling.flying(shown.groups()) else { return };
        let theme = *cx.theme();
        let faded = |color: ravenrs_core::Color| color.with_alpha(color.a * shows);
        let attrs = util::attrs(&theme, TextStyle::Callout, Some(Weight::SEMIBOLD));
        let room = LayoutStyle { grow: 1.0, min_width: Some(0.0), ..LayoutStyle::leaf() };
        let name = cx.text_truncated(&look.title, &attrs, faded(theme.color(Semantic::Ink)), room);
        let style = LayoutStyle {
            axis: Some(Axis::Horizontal),
            padding: Insets::symmetric(theme.spacing.s2, theme.spacing.s3),
            overflow_hidden: true,
            ..placed(look.rect)
        };
        let node = cx.container(
            style,
            &[name],
            Paint::Quad(QuadPaint {
                corner_radius: theme.radii.md,
                border: Some(Border { width: 1.0, color: faded(theme.color(Semantic::Border)) }),
                ..QuadPaint::new(faded(theme.color(Semantic::SurfaceElevated)))
            }),
        );
        cx.clip(node);
        cx.semantics(node, Semantics::hidden());
        nodes.push(node);
    }

    /// Shows what is in the hand over everything in the window of the app, with the words under it.
    pub(super) fn build_hand(
        &self,
        cx: &mut BuildCx<'_>,
        parts: Parts<'_>,
        hand: Option<InHand>,
        window: Option<NodeId>,
        nodes: &mut Vec<NodeId>,
    ) {
        let (Some(hand), Some(held)) = (hand, parts.drag.get()) else { return };
        if held.outside() && held.over != Over::Area {
            return;
        }
        let card = match window {
            _ if held.outside() => None,
            Some(node) => Some(node),
            None => Some(self.build_card(cx, &held, on_screen(parts, hand.rect))),
        };
        // The words take the place the card is going to, and do not wait for it.
        let tip = drag::tip(cx, &hand.words, on_screen(parts, hand.settled));
        let style = LayoutStyle { width: Some(1.0), height: Some(1.0), ..LayoutStyle::stack(Axis::Vertical) };
        let all: Vec<NodeId> = card.into_iter().chain([tip]).collect();
        let root = cx.container(style, &all, Paint::None);
        let anchor = cx.empty();
        nodes.push(anchor);
        cx.floating_overlay(anchor, Placement::At(Point::new(OVERLAY_AT, OVERLAY_AT)), &Wrap(root));
    }

    /// A tab in the hand: its name, and its panel under it when it would float.
    pub(super) fn build_card(&self, cx: &mut BuildCx<'_>, held: &drag::PanelDrag, look: Rect) -> NodeId {
        let theme = *cx.theme();
        let front = &held.held.front;
        let lifted = held.lifts(front);
        let content = lifted.then(|| self.build_content(cx, Some(front)));
        let ink = theme.color(Semantic::Ink);
        let mut parts_of = vec![grip(cx)];
        if let Some(icon) = self.panel(front).and_then(|panel| panel.icon) {
            parts_of.push(util::icon(cx, icon, 14.0, ink));
        }
        let attrs = util::attrs(&theme, TextStyle::Callout, Some(Weight::SEMIBOLD));
        let room = LayoutStyle { grow: 1.0, min_width: Some(0.0), ..LayoutStyle::leaf() };
        parts_of.push(cx.text_truncated(self.title_of(front), &attrs, ink, room));
        parts_of.extend(self.panel(front).and_then(|panel| badge_of(cx, panel)));
        if self.panel(front).is_some_and(|panel| panel.unsaved) {
            parts_of.push(unsaved_dot(cx));
        }
        let header = cx.container(
            LayoutStyle {
                height: Some(TAB_HEIGHT),
                width: Some(look.width()),
                align: Align::Center,
                spacing: theme.spacing.s1,
                padding: Insets::symmetric(0.0, theme.spacing.s2),
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &parts_of,
            Paint::None,
        );
        let mut inside = vec![header];
        inside.extend(content);
        let column = LayoutStyle {
            width: Some(held.size.width.max(look.width())),
            height: Some(held.size.height.max(look.height())),
            align: Align::Stretch,
            ..LayoutStyle::stack(Axis::Vertical)
        };
        let column = cx.container(column, &inside, Paint::None);
        let fill = theme.color(Semantic::SurfaceElevated);
        let node = cx.container(
            LayoutStyle { overflow_hidden: true, ..placed(look) },
            &[column],
            Paint::Quad(QuadPaint {
                corner_radius: theme.radii.md,
                border: Some(Border { width: 1.0, color: theme.color(Semantic::Border) }),
                shadow: Some(theme.elevation.raised),
                ..QuadPaint::new(fill)
            }),
        );
        cx.clip(node);
        cx.semantics(node, Semantics::hidden());
        node
    }
}

/// From the area to the corner of the layer over the window of the app.
fn on_screen(parts: Parts<'_>, rect: Rect) -> Rect {
    let root = parts.frames.root.get();
    Rect::new(root.x() + rect.x() - OVERLAY_AT, root.y() + rect.y() - OVERLAY_AT, rect.width(), rect.height())
}

/// A node that is already built, as a view.
struct Wrap(NodeId);

impl View for Wrap {
    fn build(&self, _: &mut BuildCx<'_>) -> NodeId {
        self.0
    }
}

/// The dots that say something can be dragged.
fn grip(cx: &mut BuildCx<'_>) -> NodeId {
    let muted = cx.theme().color(Semantic::InkMuted);
    let grip = cx.container(
        LayoutStyle { width: Some(10.0), height: Some(14.0), ..LayoutStyle::leaf() },
        &[],
        Paint::Custom(Rc::new(move |frame, scene| {
            for row in 0..3 {
                for column in 0..2 {
                    let at =
                        Point::new(frame.x() + 2.0 + column as f32 * 4.0, frame.y() + 2.0 + row as f32 * 4.5);
                    scene.push_quad(Quad::new(Rect::new(at.x, at.y, 2.0, 2.0), muted).radius(1.0));
                }
            }
        })),
    );
    cx.semantics(grip, Semantics::hidden());
    grip
}

/// Which edges of a window a handle moves.
#[derive(Clone, Copy, Debug)]
struct Grab {
    left: bool,
    right: bool,
    top: bool,
    bottom: bool,
}

/// An edge or a corner of a window, which resizes it.
struct Sizer<'a> {
    window: &'a WindowBox,
    state: &'a State<Option<Sizing>>,
    actions: &'a Actions,
    /// The room it stays in, if it is not one of the system.
    room: Option<Size>,
    which: Grab,
    /// Where it is, relative to the window.
    at: Rect,
    cursor: CursorIcon,
    lit: bool,
}

impl View for Sizer<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let (which, lit, room) = (self.which, self.lit, self.room);
        let corner = (which.left || which.right) && (which.top || which.bottom);
        let (dot, ring) = (theme.color(Semantic::Ink), theme.color(Semantic::Accent));
        let at = Rect::new(self.at.x(), self.at.y(), self.at.width().max(0.0), self.at.height().max(0.0));
        let node = cx.container(
            placed(at),
            &[],
            Paint::Custom(Rc::new(move |frame, scene| {
                // The corners show a small square while the window is under the pointer.
                if lit && corner {
                    let square = Rect::new(frame.center().x - 4.0, frame.center().y - 4.0, 8.0, 8.0);
                    scene.push_quad(Quad::new(square, dot).radius(2.0).border(1.0, ring));
                }
            })),
        );
        cx.cursor(node, self.cursor);
        let (state, actions, window) = (self.state.clone(), self.actions.clone(), self.window.clone());
        // A window of the system moves under the pointer as it changes size, and the desktop does not.
        let desk = actions.desk.clone();
        let pointer = move |at: Point| match desk.place().filter(|_| room.is_none()) {
            Some(place) => {
                let on = place.to_desktop(at);
                Point::new(on.x / place.unit, on.y / place.unit)
            }
            None => at,
        };
        cx.on_drag(
            node,
            Rc::new(move |drag| match drag.phase {
                DragPhase::Start => {
                    actions.raise(&window.front);
                    actions.forget_notice();
                    let (mut from, pressed_at) = (window.rect, pointer(drag.position));
                    let mut unit = 1.0;
                    if let (None, Some(screen)) = (room, actions.layout.get().screen_rect(&window.front)) {
                        unit = actions.desk.place().map_or(1.0, |place| place.unit);
                        from = Rect {
                            origin: Point::new(screen.x() / unit, screen.y() / unit),
                            size: screen.size,
                        };
                    }
                    state.set(Some(Sizing { window: window.id, pressed_at, from, rect: from, unit }));
                }
                DragPhase::Move => {
                    // Nothing here when it was called off with Escape.
                    let Some(mut now) = state.get() else { return };
                    let at = pointer(drag.position);
                    let (dx, dy) = (at.x - now.pressed_at.x, at.y - now.pressed_at.y);
                    now.rect = resized(now.from, which, dx, dy, room);
                    state.set_if_changed(Some(now));
                }
                DragPhase::End => {
                    let done = state.get();
                    state.set(None);
                    if let Some(done) = done.filter(|done| done.rect != done.from) {
                        let (rect, unit) = (done.rect, done.unit);
                        if room.is_some() {
                            actions.place(&window.front, rect);
                        } else {
                            let at = Point::new(rect.x() * unit, rect.y() * unit);
                            actions.place_on_screen(&window.front, Rect { origin: at, size: rect.size });
                        }
                    }
                }
                _ => state.set(None),
            }),
        );
        cx.semantics(node, Semantics::hidden());
        node
    }
}

fn resized(from: Rect, which: Grab, dx: f32, dy: f32, room: Option<Size>) -> Rect {
    let least = if room.is_some() { 0.0 } else { f32::NEG_INFINITY };
    let room = room.unwrap_or(Size::new(f32::INFINITY, f32::INFINITY));
    let (mut x0, mut y0, mut x1, mut y1) = (from.x(), from.y(), from.max_x(), from.max_y());
    if which.left {
        x0 = (x0 + dx).min(x1 - FLOAT_MIN.width).max(least);
    }
    if which.right {
        x1 = (x1 + dx).max(x0 + FLOAT_MIN.width).min(room.width);
    }
    if which.top {
        y0 = (y0 + dy).min(y1 - FLOAT_MIN.height).max(least);
    }
    if which.bottom {
        y1 = (y1 + dy).max(y0 + FLOAT_MIN.height).min(room.height);
    }
    Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

/// How a window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    Still,
    InHand,
    /// It is in the hand, out of the window of the app: only its place shows.
    Gone,
}

/// A window over the area, or all of one of the system: a header that moves it, with its name or its tabs and its buttons, what
/// it shows, and edges that resize it.
struct WindowView<'a> {
    area: &'a DockArea,
    window: &'a WindowBox,
    panels: Vec<String>,
    divided: bool,
    /// Where it shows now: its own box, or where the hand has it.
    look: Rect,
    how: How,
    /// The tabs of its only group, when it has more than one panel.
    strip: Option<NodeId>,
    body: Vec<NodeId>,
    parts: Parts<'a>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl WindowView<'_> {
    fn header(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let parts = self.parts;
        let (id, actions) = (self.window.front.clone(), parts.actions);
        let title = self.area.title_of(&id).to_owned();
        let name = if self.divided { self.area.name_of(&labels, &self.panels, &id) } else { title.clone() };
        let single = self.panels.len() == 1;
        let mut inside = vec![grip(cx)];
        if let Some(strip) = self.strip {
            inside.push(strip);
        } else {
            let attrs = util::attrs(&theme, TextStyle::Callout, Some(Weight::SEMIBOLD));
            let room = LayoutStyle { grow: 1.0, min_width: Some(0.0), ..LayoutStyle::leaf() };
            let text = cx.text_truncated(&name, &attrs, theme.color(Semantic::Ink), room);
            cx.semantics(text, Semantics::hidden());
            // Where its tab would be, for what is dropped beside it.
            let (frames, recorded) = (parts.frames.clone(), id.clone());
            let style = LayoutStyle { axis: Some(Axis::Horizontal), align: Align::Center, ..room };
            let record = move |frame: Rect, _: &mut ravenrs_core::Scene| {
                frames.tabs.borrow_mut().insert(recorded.clone(), frame);
            };
            let paint = if single { Paint::Custom(Rc::new(record)) } else { Paint::None };
            inside.push(cx.container(style, &[text], paint));
            let only = self.area.panel(&id).filter(|_| single);
            inside.extend(only.and_then(|panel| badge_of(cx, panel)));
            if single && self.area.panel(&id).is_some_and(|panel| panel.unsaved) {
                inside.push(unsaved_dot(cx));
            }
        }
        let (back, all, front) = (actions.clone(), self.panels.clone(), id.clone());
        let home = Rc::new(move || {
            back.dock_window(&all, &front);
        });
        let button_home = home.clone();
        let button = IconButton::new(IconName::Minimize2)
            .label(labels.dock_dock_back_name(&name))
            .style(ButtonStyle::Ghost)
            .size(ButtonSize::Mini)
            .on_click(move || button_home());
        inside.push(cx.child(&button));
        let closable = self.area.panel(&id).is_some_and(|panel| panel.closable);
        if single {
            let items = panel_items(self.area, parts.layout, parts.arranged, actions, &id);
            if !items.is_empty() {
                let entries: Vec<Entry> = items.into_iter().map(Entry::Item).collect();
                inside.push(cx.child(&Options { entries, name: labels.dock_options_name(&title) }));
            }
            if closable {
                let (closer, gone, named) = (actions.clone(), id.clone(), title.clone());
                let button = IconButton::new(IconName::X)
                    .label(labels.dock_close_name(&title))
                    .style(ButtonStyle::Ghost)
                    .size(ButtonSize::Mini)
                    .on_click(move || {
                        closer.close(&gone, None, &named);
                    });
                inside.push(cx.child(&button));
            }
        }
        let radius = theme.radii.md;
        let header = cx.container(
            LayoutStyle {
                height: Some(TAB_HEIGHT),
                align: Align::Center,
                spacing: theme.spacing.s1,
                padding: Insets { top: 0.0, bottom: 0.0, left: theme.spacing.s2, right: theme.spacing.s1 },
                align_self: Some(Align::Stretch),
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &inside,
            Paint::Quad(QuadPaint {
                corner_radius: radius,
                ..QuadPaint::new(theme.color(Semantic::SurfaceElevated))
            }),
        );
        cx.focusable(header, radius);
        let in_hand = self.how != How::Still;
        let refused = in_hand && parts.drag.get().is_some_and(|drag| drag.refused());
        cx.cursor(
            header,
            match (in_hand, refused) {
                (_, true) => CursorIcon::NotAllowed,
                (true, _) => CursorIcon::Grabbing,
                _ => CursorIcon::Move,
            },
        );
        cx.semantics(header, Semantics::new(Role::Button).name(labels.dock_move_floating_name(&name)));
        cx.test_id(header, &format!("floating-move:{id}"));
        let dragger = Dragger {
            actions: actions.clone(),
            state: parts.drag.clone(),
            shown: parts.arranged.clone(),
            tab_bar: self.area.tab_bar,
            modifiers: cx.modifiers(),
            floats: true,
            panels: self.panels.clone(),
            front: id.clone(),
            title: title.clone(),
            window: Some(self.window.rect),
            divided: self.divided,
            size: self.window.rect.size,
        };
        cx.on_drag(header, dragger.handler());
        let double = home.clone();
        cx.on_double_click(header, Rc::new(move || double()));
        if single && actions.focus.borrow().as_deref() == Some(id.as_str()) {
            actions.focus.borrow_mut().take();
            cx.request_focus_node(header);
        }
        // From the keyboard: the arrows move it, Alt with them resizes it, Ctrl+Alt+F puts it back.
        let (keys, held, sizing) = (actions.clone(), parts.drag.clone(), parts.sizing.clone());
        let (rect, size) = (self.window.rect, parts.arranged.area.size);
        let native = self.native();
        cx.on_key(
            header,
            Rc::new(move |key, modifiers| {
                if *key == Key::Escape && (held.peek().is_some() || sizing.peek().is_some()) {
                    drag::call_off(&keys, &held);
                    sizing.set(None);
                    return true;
                }
                if float_key(key, modifiers) {
                    home();
                    return true;
                }
                if *key == Key::Delete && closable && single {
                    keys.close(&id, None, &title);
                    return true;
                }
                let step = if modifiers.shift { 32.0 } else { 8.0 };
                let (dx, dy) = match key {
                    Key::ArrowLeft => (-step, 0.0),
                    Key::ArrowRight => (step, 0.0),
                    Key::ArrowUp => (0.0, -step),
                    Key::ArrowDown => (0.0, step),
                    _ => return false,
                };
                let next = if modifiers.alt {
                    Rect::new(rect.x(), rect.y(), rect.width() + dx, rect.height() + dy)
                } else {
                    Rect::new(rect.x() + dx, rect.y() + dy, rect.width(), rect.height())
                };
                if !native {
                    keys.place(&id, geometry::clamp_floating(next, size, FLOAT_MIN));
                } else if let Some(screen) = keys.layout.get().screen_rect(&id) {
                    let unit = keys.desk.place().map_or(1.0, |place| place.unit);
                    let next = Rect::new(
                        screen.x() + next.x() * unit,
                        screen.y() + next.y() * unit,
                        next.width().max(FLOAT_MIN.width),
                        next.height().max(FLOAT_MIN.height),
                    );
                    keys.place_on_screen(&id, keys.desk.visible(next, unit));
                }
                true
            }),
        );
        header
    }
}

impl View for WindowView<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let labels = cx.labels();
        let parts = self.parts;
        let id = &self.window.front;
        let rect = self.window.rect;
        let sizing = parts.sizing.get().is_some_and(|sizing| sizing.window == self.window.id);
        let native = self.native();
        let lit = (cx.is_hover_within() || sizing) && self.how == How::Still;
        let mut inside = vec![self.header(cx)];
        inside.extend(&self.body);
        let column = LayoutStyle {
            width: Some(rect.width()),
            height: Some(rect.height()),
            align: Align::Stretch,
            ..LayoutStyle::stack(Axis::Vertical)
        };
        let column = cx.container(column, &inside, Paint::None);
        // The hand may hold less of it than there is.
        let look = self.look;
        let shown =
            LayoutStyle { overflow_hidden: true, ..placed(Rect::new(0.0, 0.0, look.width(), look.height())) };
        let shown = cx.container(shown, &[column], Paint::None);
        cx.clip(shown);
        let mut children = vec![shown];
        if self.how == How::Still {
            children.extend(self.handles(cx, lit));
        }
        let node = cx.container(
            placed(look),
            &children,
            Paint::Quad(QuadPaint {
                // The system gives its windows their shape and their shadow.
                corner_radius: if native { 0.0 } else { theme.radii.md },
                border: Some(Border { width: 1.0, color: theme.color(Semantic::Border) }),
                shadow: (!native && self.how != How::Gone).then_some(theme.elevation.raised),
                ..QuadPaint::new(theme.color(Semantic::Surface))
            }),
        );
        if self.how == How::Gone {
            cx.motion(node, Motion::new().effect(Effect::IDENTITY.with_opacity(GONE), Transition::Instant));
        }
        let name = self.area.name_of(&labels, &self.panels, id);
        let semantics = Semantics::new(Role::Dialog).name(labels.dock_floating_name(&name));
        let heard = match self.panels.as_slice() {
            [only] => self.area.panel(only).and_then(|panel| heard(panel, &labels)),
            // Each of several has its badge on its own tab.
            panels => {
                let unsaved = panels.iter().any(|id| self.area.panel(id).is_some_and(|panel| panel.unsaved));
                unsaved.then(|| labels.unsaved.clone())
            }
        };
        cx.semantics(
            node,
            match heard {
                Some(heard) => semantics.description(heard),
                None => semantics,
            },
        );
        cx.test_id(node, &format!("floating:{id}"));
        node
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose(part = "part1"))]
impl WindowView<'_> {
    fn native(&self) -> bool {
        self.parts.actions.desk.here != Over::Area
    }

    /// The edges and the corners that resize it, a little outside the box, or inside when the box
    /// is all of a window of the system.
    fn handles(&self, cx: &mut BuildCx<'_>, lit: bool) -> Vec<NodeId> {
        let (w, h, g) = (self.window.rect.width(), self.window.rect.height(), GRAB);
        let native = self.native();
        let grab = |left, right, top, bottom| Grab { left, right, top, bottom };
        let handles = [
            (grab(true, false, false, false), Rect::new(-g / 2.0, g, g, h - 2.0 * g), CursorIcon::ColResize),
            (
                grab(false, true, false, false),
                Rect::new(w - g / 2.0, g, g, h - 2.0 * g),
                CursorIcon::ColResize,
            ),
            (grab(false, false, true, false), Rect::new(g, -g / 2.0, w - 2.0 * g, g), CursorIcon::RowResize),
            (
                grab(false, false, false, true),
                Rect::new(g, h - g / 2.0, w - 2.0 * g, g),
                CursorIcon::RowResize,
            ),
            (grab(true, false, true, false), Rect::new(-g, -g, 2.0 * g, 2.0 * g), CursorIcon::NwseResize),
            (
                grab(false, true, false, true),
                Rect::new(w - g, h - g, 2.0 * g, 2.0 * g),
                CursorIcon::NwseResize,
            ),
            (grab(false, true, true, false), Rect::new(w - g, -g, 2.0 * g, 2.0 * g), CursorIcon::NeswResize),
            (grab(true, false, false, true), Rect::new(-g, h - g, 2.0 * g, 2.0 * g), CursorIcon::NeswResize),
        ];
        // Each its own view: a view drags by one element only.
        handles
            .into_iter()
            .map(|(which, at, cursor)| {
                let into = |start: bool, end: bool, by: f32| match (native, start, end) {
                    (true, true, _) => by,
                    (true, _, true) => -by,
                    _ => 0.0,
                };
                let by = if (which.left || which.right) && (which.top || which.bottom) { g } else { g / 2.0 };
                let (dx, dy) = (into(which.left, which.right, by), into(which.top, which.bottom, by));
                let at = Rect::new(at.x() + dx, at.y() + dy, at.width(), at.height());
                cx.child(&Sizer {
                    window: self.window,
                    state: self.parts.sizing,
                    actions: self.parts.actions,
                    room: (!native).then_some(self.parts.arranged.area.size),
                    which,
                    at,
                    cursor,
                    lit,
                })
            })
            .collect()
    }
}
