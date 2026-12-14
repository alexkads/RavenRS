//! What a drag holds and what it shows: the guide, the mark, and what is in the hand with the
//! words under it. The places it can land in are found by [`targets`](super::targets).

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use ravenrs_animation::{Easing, Transition};
use ravenrs_core::{Border, Effect, Insets, Modifiers, Point, Quad, Rect, Size};
use ravenrs_layout::{Align, Axis, Justify, LayoutStyle};
use ravenrs_reactive::State;
use ravenrs_style::{Semantic, TextStyle, Weight};

use super::area::{Actions, DockTabBar, FLOAT_MIN, MAGNET, Notice, TAB_HEIGHT, placed, strip_height};
use super::geometry::{self, Arranged, GroupPlace};
use super::layout::{DockChange, DockEdge, DockSide, Tree};
use super::native::{Native, OnDesktop, Over};
use super::settle;
use super::targets::{Aim, Button, Field, Found, Held, On, Spot, What};
use crate::context::{BuildCx, DragHandler, DragPhase, NodeId, Paint, QuadPaint, Semantics};
use crate::motion::Motion;
use crate::{Labels, reorder, util};

/// The room under the pointer for what is in the hand.
const BESIDE: Point = Point::new(16.0, 18.0);
/// Its height while nothing under the pointer takes it and it does not float.
const LOOSE_HEIGHT: f32 = 56.0;
/// The gap between what is in the hand and the words under it, and their height.
const TIP_GAP: f32 = 6.0;
const TIP_HEIGHT: f32 = 28.0;

/// A tab or a window being dragged.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PanelDrag {
    pub held: Held,
    /// Where the button went down, in the window of the app.
    pub pressed_at: Point,
    /// It went far enough not to be a click.
    pub moving: bool,
    /// What it started in, and what the pointer is over.
    pub started: Over,
    pub over: Over,
    /// The pointer, relative to the panels of what it is over.
    pub at: Point,
    /// The pointer on the desktop, when the system tells where the windows are.
    pub pointer: Option<OnDesktop>,
    pub found: Found,
    /// The tab or the window it came from, relative to the panels around it.
    pub from: Rect,
    /// The window it makes when let go over nothing.
    pub size: Size,
    /// From the corner of `from` to the pointer.
    pub grab: Point,
    /// Where it would float if let go now, relative to the same as `at`.
    pub float: Option<Rect>,
    /// Where it touches an edge it was drawn to.
    pub lines: Vec<Rect>,
    /// Where the tabs were when it started, so a strip that makes room does not move its own
    /// targets.
    pub tabs: Rc<HashMap<String, Rect>>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl PanelDrag {
    pub(super) fn holds(&self, id: &str) -> bool {
        self.held.panels.iter().any(|panel| panel == id)
    }

    /// What is held shows in a window of its own: it is one, or it is out of the window of the app.
    pub(super) fn outside(&self) -> bool {
        self.moving && self.pointer.is_some() && (self.over != Over::Area || self.is_native())
    }

    /// A whole window of the system is held.
    pub(super) fn is_native(&self) -> bool {
        self.held.window && self.started != Over::Area
    }

    /// The panel is out of its group: it shows in the hand, and the group shows another.
    pub(super) fn lifts(&self, id: &str) -> bool {
        self.moving && !self.held.window && self.holds(id) && !self.reorders()
    }

    /// It only changes places with the other tabs of its group.
    pub(super) fn reorders(&self) -> bool {
        self.found.aim.as_ref().is_some_and(|aim| aim.what == What::Reorder)
    }

    pub(super) fn refused(&self) -> bool {
        self.found.aim.as_ref().is_some_and(|aim| aim.refused.is_some())
    }

    /// The target is a place in a row of tabs.
    pub(super) fn in_strip(&self) -> bool {
        self.found.aim.as_ref().is_some_and(|aim| matches!(aim.on, On::Tabs { .. }))
    }
}

/// A window over the area: the panel it is named after and its box.
#[derive(Clone, Debug)]
pub(super) struct WindowBox {
    pub id: u32,
    pub front: String,
    pub rect: Rect,
}

/// Everything that is laid out: the area, the windows over it from the back to the front, and
/// those of the system.
#[derive(Debug)]
pub(super) struct Shown {
    pub area: Arranged,
    pub windows: Vec<Arranged>,
    pub boxes: Vec<WindowBox>,
    pub natives: Vec<Native>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Shown {
    pub(super) fn groups(&self) -> impl Iterator<Item = &GroupPlace> {
        let windows = self.windows.iter().chain(self.natives.iter().map(|native| &native.arranged));
        self.area.groups.iter().chain(windows.flat_map(|window| &window.groups))
    }

    pub(super) fn group_of(&self, id: &str) -> Option<&GroupPlace> {
        self.groups().find(|group| group.panels.iter().any(|panel| panel == id))
    }
}

/// What a tab or the header of a window needs to be dragged.
pub(super) struct Dragger {
    pub actions: Actions,
    pub state: State<Option<PanelDrag>>,
    pub shown: Rc<Shown>,
    pub tab_bar: DockTabBar,
    pub modifiers: Rc<Cell<Modifiers>>,
    /// Let go over nothing, it becomes a window.
    pub floats: bool,
    pub panels: Vec<String>,
    pub front: String,
    pub title: String,
    /// It is a whole window, with the box it has now, relative to the area or to itself when it
    /// is one of the system.
    pub window: Option<Rect>,
    /// The window is divided, and only moves.
    pub divided: bool,
    /// The window it makes when let go over nothing.
    pub size: Size,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Dragger {
    pub(super) fn handler(self) -> DragHandler {
        Rc::new(move |drag| match drag.phase {
            DragPhase::Start => self.start(drag.position, drag.frame),
            DragPhase::Move => self.go(drag.position),
            DragPhase::End => self.end(),
            _ => call_off(&self.actions, &self.state),
        })
    }

    fn start(&self, position: Point, frame: Rect) {
        if self.window.is_some() {
            self.actions.raise(&self.front);
        }
        self.actions.forget_notice();
        let root = self.actions.frames.root.get();
        let local = |rect: Rect| relative(rect, root);
        // Those of every window, each relative to its own panels.
        let mut tabs = HashMap::new();
        let natives = self.shown.natives.iter().map(|native| &native.frames);
        for frames in natives.chain([&self.actions.home]) {
            let root = frames.root.get();
            tabs.extend(frames.tabs.borrow().iter().map(|(id, tab)| (id.clone(), relative(*tab, root))));
        }
        let at = Point::new(position.x - root.x(), position.y - root.y());
        let from = self.window.unwrap_or_else(|| local(frame));
        let tab =
            if self.window.is_some() { tabs.get(&self.front).copied().unwrap_or(from) } else { local(frame) };
        let held = Held {
            panels: self.panels.clone(),
            front: self.front.clone(),
            window: self.window.is_some(),
            tab: tab.width().clamp(80.0, 260.0),
            grab: (at.x - tab.x()).clamp(0.0, 60.0),
        };
        self.state.set(Some(PanelDrag {
            held,
            pressed_at: position,
            moving: false,
            started: self.actions.desk.here,
            over: self.actions.desk.here,
            at,
            pointer: None,
            found: Found::default(),
            from,
            size: self.size,
            grab: Point::new(at.x - from.x(), at.y - from.y()),
            float: None,
            lines: Vec::new(),
            tabs: Rc::new(tabs),
        }));
    }

    fn go(&self, position: Point) {
        // Called off with Escape while the button is still down.
        let Some(mut now) = self.state.get() else {
            return;
        };
        now.moving |=
            (position.x - now.pressed_at.x).hypot(position.y - now.pressed_at.y) > reorder::DRAG_THRESHOLD;
        if now.moving {
            if self.actions.opened.peek().is_some() {
                self.actions.opened.set(None);
            }
            let keys = self.modifiers.get();
            let floats = self.floats || self.window.is_some();
            let was = now.over;
            self.follow(&mut now, position, floats);
            if now.over != was {
                now.found = Found::default();
            }
            let lost = now.over == Over::Desktop || (now.is_native() && now.pointer.is_none());
            now.found = if lost || self.divided || (floats && (keys.ctrl || keys.meta)) {
                Found::default()
            } else {
                self.find(&now, floats)
            };
            (now.float, now.lines) =
                if now.found.aim.is_some() || !floats || (now.over != Over::Area && now.pointer.is_none()) {
                    (None, Vec::new())
                } else {
                    self.float_at(&now)
                };
        }
        self.state.set_if_changed(Some(now));
    }

    /// Finds what the pointer is over, and where in it.
    fn follow(&self, now: &mut PanelDrag, position: Point, floats: bool) {
        let desk = &self.actions.desk;
        let place = desk.place();
        now.pointer = place.map(|place| OnDesktop { at: place.to_desktop(position), unit: place.unit });
        let Some(pointer) = now.pointer else {
            let root = self.actions.frames.root.get();
            (now.over, now.at) = (desk.here, Point::new(position.x - root.x(), position.y - root.y()));
            return;
        };
        // The window in the hand is under the pointer all the time.
        let natives =
            self.shown.natives.iter().filter(|native| !now.held.window || !now.holds(&native.inner.front));
        let natives = natives.filter_map(|native| {
            let place = desk.windows.place_of(native.window)?;
            Some((place, Over::Window(native.inner.id), native.frames.root.get()))
        });
        let main = desk.main().map(|place| (place, Over::Area, self.actions.home.root.get()));
        let under = main.into_iter().chain(natives).filter(|(place, ..)| place.contains(pointer.at));
        let (place, over, root) = match (under.max_by_key(|(place, ..)| place.front), place) {
            (Some(under), _) => under,
            (None, Some(place)) if floats => (place, Over::Desktop, Rect::ZERO),
            (None, Some(place)) => (place, desk.here, self.actions.frames.root.get()),
            (None, None) => return,
        };
        let at = place.from_desktop(pointer.at);
        (now.over, now.at) = (over, Point::new(at.x - root.x(), at.y - root.y()));
    }

    fn find(&self, now: &PanelDrag, floats: bool) -> Found {
        let layout = self.actions.layout.get();
        let native = match now.over {
            Over::Window(id) => self.shown.natives.iter().find(|native| native.inner.id == id),
            _ => None,
        };
        Field {
            layout: &layout,
            metrics: &self.actions.metrics,
            arranged: native.map_or(&self.shown.area, |native| &native.arranged),
            windows: if native.is_some() { &[] } else { &self.shown.windows },
            strip: &|group| match group.tree {
                Tree::Window(_) => TAB_HEIGHT,
                Tree::Side(_) => strip_height(self.tab_bar, group.panels.len()),
            },
            tab: &|id| now.tabs.get(id).copied(),
            refusal: &|side| {
                self.panels.iter().find_map(|id| self.actions.places.refusal(&self.actions.labels, id, side))
            },
            borders: native.is_none(),
            floats,
            collapsed: &self.actions.collapsed,
        }
        .find(&now.held, now.at, now.found.aim.as_ref())
    }

    /// The box it would have as a window, drawn to the edges near it, and those edges.
    fn float_at(&self, now: &PanelDrag) -> (Option<Rect>, Vec<Rect>) {
        let size = now.size;
        let rect = Rect::new(
            now.at.x - now.grab.x.min(size.width - 60.0),
            now.at.y - now.grab.y.min(30.0),
            size.width,
            size.height,
        );
        if now.over != Over::Area {
            return (Some(rect), Vec::new());
        }
        let held = |window: &&WindowBox| self.window.is_none() || window.front != self.front;
        let others: Vec<Rect> = self.shown.boxes.iter().filter(held).map(|window| window.rect).collect();
        let area = self.shown.area.size;
        let (rect, lines) = geometry::snap_floating(rect, area, &others, MAGNET);
        (Some(geometry::clamp_floating(rect, area, FLOAT_MIN)), lines)
    }

    fn end(&self) {
        let done = self.state.get();
        self.state.set(None);
        let Some(done) = done.filter(|done| done.moving) else {
            return;
        };
        match (&done.found.aim, done.float) {
            (Some(Aim { refused: Some(reason), target, .. }), _) => {
                let change = DockChange::Move { panel: self.front.clone(), to: target.clone() };
                let here = done.over == self.actions.desk.here;
                let at = if here { self.actions.notice_at(&change) } else { Point::new(8.0, 8.0) };
                self.actions.notice.set(Some(Notice {
                    reason: reason.clone(),
                    at,
                    since: Rc::default(),
                    on: done.over,
                }));
                back(&self.actions, &done);
            }
            (Some(aim), _) => {
                self.actions.land(&done.held, &self.title, &aim.target);
            }
            (None, Some(rect)) if done.over != Over::Area => {
                let Some(pointer) = done.pointer else { return };
                let screen = self.actions.desk.visible(pointer.rect(done.at, rect), pointer.unit);
                if done.is_native() {
                    self.actions.place_on_screen(&self.front, screen);
                } else {
                    self.actions.open_window(&self.front, &self.title, done.held.window, screen);
                }
            }
            (None, Some(rect)) if self.window.is_some() => {
                if done.is_native() {
                    self.actions.bring_in(&self.front, rect);
                } else if rect != done.from {
                    self.actions.place(&self.front, rect);
                }
            }
            (None, Some(rect)) => {
                self.actions.float(&self.front, &self.title, rect);
            }
            (None, None) => back(&self.actions, &done),
        }
    }
}

/// Ends a drag with nothing changed, and sends what was in the hand back.
pub(super) fn call_off(actions: &Actions, state: &State<Option<PanelDrag>>) {
    let done = state.peek().clone();
    if let Some(done) = done {
        state.set(None);
        if done.moving {
            back(actions, &done);
        }
    }
}

/// Sends what was in the hand back to where it was. From another window, it is there at once.
fn back(actions: &Actions, done: &PanelDrag) {
    if done.started == Over::Area && done.over == Over::Area {
        settle::back(&actions.home, done.from, done.held.window);
    } else {
        actions.home.look.borrow_mut().take();
    }
}

fn relative(rect: Rect, root: Rect) -> Rect {
    Rect::new(rect.x() - root.x(), rect.y() - root.y(), rect.width(), rect.height())
}

/// Where what is held shows, relative to the area. `view` is the window of the app, also
/// relative to the area; `card` is the width it has over a target, and `tip` that of its words.
pub(super) fn look(drag: &PanelDrag, view: Rect, card: f32, tip: f32) -> Rect {
    if !drag.moving {
        return drag.from;
    }
    if let Some(rect) = drag.float {
        return rect;
    }
    let at = drag.at;
    if drag.in_strip() {
        return Rect::new(at.x - drag.held.grab.min(drag.held.tab - 10.0), at.y + BESIDE.y, card, TAB_HEIGHT);
    }
    // It goes to the other side of the pointer rather than off the window.
    let wide = card.max(tip);
    let tall = TAB_HEIGHT + TIP_GAP + TIP_HEIGHT;
    let x = if at.x + BESIDE.x + wide > view.max_x() - 8.0 { at.x - 14.0 - wide } else { at.x + BESIDE.x };
    let y =
        if at.y + BESIDE.y + tall > view.max_y() - 8.0 { at.y - BESIDE.y - tall } else { at.y + BESIDE.y };
    Rect::new(x, y, card, if drag.found.aim.is_some() { TAB_HEIGHT } else { LOOSE_HEIGHT })
}

/// What letting go here does, in words.
pub(super) fn words(labels: &Labels, drag: &PanelDrag, title_of: &dyn Fn(&str) -> String) -> String {
    let Some(aim) = &drag.found.aim else {
        return match (drag.float, drag.held.window) {
            (Some(_), true) => labels.dock_move_window.clone(),
            (Some(_), false) => labels.dock_float_here.clone(),
            (None, _) => labels.dock_no_change.clone(),
        };
    };
    if aim.refused.is_some() {
        return labels.dock_not_here.clone();
    }
    match &aim.what {
        What::Join(id) => labels.dock_join_name(&title_of(id)),
        What::Split(DockEdge::Left) => labels.dock_split_to_left.clone(),
        What::Split(DockEdge::Right) => labels.dock_split_to_right.clone(),
        What::Split(DockEdge::Top) => labels.dock_split_to_top.clone(),
        What::Split(DockEdge::Bottom) => labels.dock_split_to_bottom.clone(),
        What::Border(DockSide::Left) => labels.dock_border_left.clone(),
        What::Border(DockSide::Right) => labels.dock_border_right.clone(),
        What::Border(DockSide::Top) => labels.dock_border_top.clone(),
        What::Border(_) => labels.dock_border_bottom.clone(),
        What::Center => labels.dock_to_center.clone(),
        What::Between => labels.dock_between.clone(),
        What::Reorder => labels.dock_reorder.clone(),
    }
}

/// A button of the guide: a picture of the panel it lands in, with the part it would take filled.
pub(super) fn guide_button(cx: &mut BuildCx<'_>, button: &Button, on: bool) -> NodeId {
    let theme = *cx.theme();
    let refused = button.refused.is_some();
    let (background, line, ink) = if refused {
        (
            theme.color(Semantic::Surface),
            theme.color(Semantic::Border),
            theme.color(Semantic::Ink).with_alpha(0.4),
        )
    } else if on {
        (theme.color(Semantic::Accent), theme.color(Semantic::Accent), theme.color(Semantic::OnAccent))
    } else {
        (theme.color(Semantic::SurfaceElevated), theme.color(Semantic::Border), theme.color(Semantic::Ink))
    };
    let small = button.rect.width() < 30.0;
    let icon = if small { 14.0 } else { 16.0 };
    let picture = cx.container(
        LayoutStyle { width: Some(icon), height: Some(icon), ..LayoutStyle::leaf() },
        &[],
        Paint::Custom(picture(button.spot, ink)),
    );
    let style = LayoutStyle {
        align: Align::Center,
        justify: Justify::Center,
        axis: Some(Axis::Horizontal),
        ..placed(button.rect)
    };
    let paint = QuadPaint {
        corner_radius: if small { theme.radii.sm } else { theme.radii.md },
        border: Some(Border { width: 1.0, color: line }),
        shadow: (!refused).then_some(theme.elevation.soft),
        ..QuadPaint::new(background)
    };
    let node = cx.container(style, &[picture], Paint::Quad(paint));
    cx.semantics(node, Semantics::hidden());
    cx.motion(
        node,
        Motion::new()
            .key(super::area::key_of(super::area::KEY_GUIDE, &format!("{:?}", button.spot)))
            .paint(Transition::tween(0.12, Easing::EaseOut))
            .enter(Effect::hidden(), Transition::tween(0.12, Easing::EaseOut)),
    );
    node
}

/// The outline of a panel and the part a drop takes, on a grid of 24 as the icons.
fn picture(spot: Spot, ink: ravenrs_core::Color) -> crate::context::DrawFn {
    Rc::new(move |frame: Rect, scene: &mut ravenrs_core::Scene| {
        let unit = frame.width() / 24.0;
        let at = |x: f32, y: f32, width: f32, height: f32| {
            Rect::new(frame.x() + x * unit, frame.y() + y * unit, width * unit, height * unit)
        };
        let side = match spot {
            Spot::Middle => None,
            Spot::Edge(DockEdge::Left) | Spot::Border(DockSide::Left) => Some(DockEdge::Left),
            Spot::Edge(DockEdge::Right) | Spot::Border(DockSide::Right) => Some(DockEdge::Right),
            Spot::Edge(DockEdge::Top) | Spot::Border(DockSide::Top) => Some(DockEdge::Top),
            Spot::Edge(DockEdge::Bottom) | Spot::Border(_) => Some(DockEdge::Bottom),
        };
        let (fill, line) = match side {
            None => (at(4.0, 4.0, 16.0, 16.0), None),
            Some(DockEdge::Left) => (at(4.0, 4.0, 5.0, 16.0), Some(at(8.0, 3.0, 2.0, 18.0))),
            Some(DockEdge::Right) => (at(15.0, 4.0, 5.0, 16.0), Some(at(14.0, 3.0, 2.0, 18.0))),
            Some(DockEdge::Top) => (at(4.0, 4.0, 16.0, 5.0), Some(at(3.0, 8.0, 18.0, 2.0))),
            Some(DockEdge::Bottom) => (at(4.0, 15.0, 16.0, 5.0), Some(at(3.0, 14.0, 18.0, 2.0))),
        };
        scene.push_quad(Quad::new(fill, ink.with_alpha(ink.a * 0.45)));
        if let Some(line) = line {
            scene.push_quad(Quad::new(line, ink));
        }
        scene.push_quad(
            Quad::new(at(2.0, 2.0, 20.0, 20.0), ravenrs_core::Color::TRANSPARENT)
                .radius(3.0 * unit)
                .border(2.0 * unit, ink),
        );
    })
}

/// The mark of where a drop lands: a line between tabs, or the room a panel would take.
pub(super) fn mark(cx: &mut BuildCx<'_>, rect: Rect, refused: bool) -> NodeId {
    let theme = *cx.theme();
    let accent = theme.color(Semantic::Accent);
    let line = rect.width() <= 2.5;
    let paint = if line {
        QuadPaint { corner_radius: 1.0, ..QuadPaint::new(accent) }
    } else if refused {
        QuadPaint {
            corner_radius: theme.radii.sm,
            border: Some(Border { width: 2.0, color: theme.color(Semantic::Border) }),
            ..QuadPaint::new(theme.color(Semantic::Ink).with_alpha(0.05))
        }
    } else {
        QuadPaint {
            corner_radius: theme.radii.sm,
            border: Some(Border { width: 2.0, color: accent }),
            ..QuadPaint::new(accent.with_alpha(0.18))
        }
    };
    let node = cx.container(placed(rect), &[], Paint::Quad(paint));
    cx.semantics(node, Semantics::hidden());
    node
}

/// The width of the words under what is in the hand.
pub(super) fn tip_width(cx: &mut BuildCx<'_>, text: &str) -> f32 {
    let attrs = util::attrs(cx.theme(), TextStyle::Callout, Some(Weight::MEDIUM));
    cx.measure_text(text, &attrs).width + 20.0
}

/// The words under what is in the hand, as a tooltip.
pub(super) fn tip(cx: &mut BuildCx<'_>, text: &str, card: Rect) -> NodeId {
    let theme = *cx.theme();
    let width = tip_width(cx, text).ceil();
    let label =
        util::label(cx, text, TextStyle::Callout, Some(Weight::MEDIUM), theme.color(Semantic::Canvas));
    let style = LayoutStyle {
        axis: Some(Axis::Horizontal),
        align: Align::Center,
        padding: Insets::symmetric(0.0, 10.0),
        ..placed(Rect::new(card.x(), card.max_y() + TIP_GAP, width, TIP_HEIGHT))
    };
    let paint = QuadPaint { corner_radius: 7.0, ..QuadPaint::new(theme.color(Semantic::Ink)) };
    let node = cx.container(style, &[label], Paint::Quad(paint));
    cx.semantics(node, Semantics::hidden());
    node
}

/// A dashed box: the place something was taken from, or will go to.
pub(super) fn dashed(
    rect: Rect,
    radius: f32,
    width: f32,
    color: ravenrs_core::Color,
    scene: &mut ravenrs_core::Scene,
) {
    let (dash, gap) = (4.0_f32, 3.0);
    let mut x = rect.x() + radius;
    while x < rect.max_x() - radius {
        let w = dash.min(rect.max_x() - radius - x);
        scene.push_quad(Quad::new(Rect::new(x, rect.y(), w, width), color));
        scene.push_quad(Quad::new(Rect::new(x, rect.max_y() - width, w, width), color));
        x += dash + gap;
    }
    let mut y = rect.y() + radius;
    while y < rect.max_y() - radius {
        let h = dash.min(rect.max_y() - radius - y);
        scene.push_quad(Quad::new(Rect::new(rect.x(), y, width, h), color));
        scene.push_quad(Quad::new(Rect::new(rect.max_x() - width, y, width, h), color));
        y += dash + gap;
    }
}
