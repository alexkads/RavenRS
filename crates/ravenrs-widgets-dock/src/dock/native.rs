//! The windows of the system the panels open in: where each one is, what it shows, and what is in
//! the hand once it leaves the window of the app.
//!
//! The area asks for all of them, and each one shows the picture of the arrangement the area made:
//! the pointer may go from one to the other in the middle of a gesture, and they all follow the
//! same state.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use ravenrs_core::{Border, Point, Quad, Rect, Size};
use ravenrs_layout::{Align, Axis, LayoutStyle};
use ravenrs_reactive::State;
use ravenrs_style::Semantic;

use super::area::{Actions, DockArea, FLOAT_MIN, Frames, Parts, Sizing, placed};
use super::drag::{self, PanelDrag, Shown, WindowBox};
use super::geometry::{Arranged, arrange_inside};
use super::layout::{DockLayout, Tree};
use crate::context::{BuildCx, NodeId, Paint, QuadPaint, Semantics};
use crate::view::View;
use crate::{ChildWindow, WindowKey, WindowPlace, Windows};

/// How far from the edges of a screen a window stays when it is let go or opens again.
pub(super) const SCREEN_MARGIN: f32 = 12.0;
/// How far from the place of its panel a window opens from a menu.
const BESIDE: f32 = 24.0;

/// What the pointer is over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Over {
    /// The window the area is in.
    #[default]
    Area,
    /// A window of the system with panels.
    Window(u32),
    /// Another app, or nothing.
    Desktop,
}

/// The pointer on the desktop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct OnDesktop {
    pub at: Point,
    /// Desktop units in a logical pixel there.
    pub unit: f32,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl OnDesktop {
    /// A box given relative to something the pointer is at `at` of, on the desktop.
    pub(super) fn rect(&self, at: Point, rect: Rect) -> Rect {
        Rect::new(
            self.at.x + (rect.x() - at.x) * self.unit,
            self.at.y + (rect.y() - at.y) * self.unit,
            rect.width(),
            rect.height(),
        )
    }
}

/// What is kept of the windows from one build to the next.
#[derive(Debug, Default)]
struct Kept {
    /// What each window of the arrangement is asked for with. A panel let go outside keeps the
    /// window that carried it, so the keys are not the ids.
    keys: HashMap<u32, u64>,
    frames: HashMap<u32, Rc<Frames>>,
    /// The last key given.
    last: u64,
    /// The one of what is in the hand.
    hand: Option<u64>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Kept {
    fn next(&mut self) -> u64 {
        self.last += 1;
        self.last
    }
}

/// The desktop as a part of the dock sees it.
#[derive(Clone)]
pub(super) struct Desk {
    pub windows: Windows,
    /// The window the area is in.
    main: WindowKey,
    /// What the part is in.
    pub here: Over,
    kept: Rc<RefCell<Kept>>,
    /// How many times each window was asked to come to the front.
    called: State<HashMap<u32, u32>>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Desk {
    /// Call it in every build of the area, in the same order.
    pub(super) fn of(cx: &mut BuildCx<'_>) -> Self {
        let kept: Rc<RefCell<Kept>> = cx.use_state(Rc::<RefCell<Kept>>::default).get();
        let called: State<HashMap<u32, u32>> = cx.use_state(HashMap::new);
        let windows = cx.windows();
        Self { main: windows.current(), windows, here: Over::Area, kept, called }
    }

    pub(super) fn supported(&self) -> bool {
        self.windows.supported()
    }

    /// Where the window of the area is, when the system tells.
    pub(super) fn main(&self) -> Option<WindowPlace> {
        self.windows.place_of(self.main).filter(|_| self.supported())
    }

    /// Where the window this part is in is.
    pub(super) fn place(&self) -> Option<WindowPlace> {
        self.windows.place().filter(|_| self.supported())
    }

    fn unit(&self, window: WindowKey) -> f32 {
        self.windows.place_of(window).or_else(|| self.main()).map_or(1.0, |place| place.unit)
    }

    fn key(&self, id: u32) -> u64 {
        let mut kept = self.kept.borrow_mut();
        if let Some(key) = kept.keys.get(&id) {
            return *key;
        }
        let key = kept.next();
        kept.keys.insert(id, key);
        key
    }

    fn hand(&self) -> u64 {
        let mut kept = self.kept.borrow_mut();
        if let Some(key) = kept.hand {
            return key;
        }
        let key = kept.next();
        kept.hand = Some(key);
        key
    }

    /// The window that carried a panel is the one it stays in.
    pub(super) fn adopt(&self, id: u32) {
        let mut kept = self.kept.borrow_mut();
        if let Some(key) = kept.hand.take() {
            kept.keys.insert(id, key);
        }
    }

    fn frames(&self, id: u32) -> Rc<Frames> {
        self.kept.borrow_mut().frames.entry(id).or_default().clone()
    }

    /// The window a panel shows in: one of the system, or the one the area is in.
    pub(super) fn window_of(&self, layout: &DockLayout, id: &str) -> Over {
        match layout.tree_of(id) {
            Some(Tree::Window(window)) if self.supported() && layout.screen_rect(id).is_some() => {
                Over::Window(window)
            }
            _ => Over::Area,
        }
    }

    /// Brings a window to the front, with the keyboard, unless this part is in it.
    pub(super) fn call(&self, window: Over) {
        if window == self.here {
            return;
        }
        match window {
            Over::Area => self.windows.call(self.main),
            Over::Window(id) => {
                let mut called = self.called.get();
                *called.entry(id).or_default() += 1;
                self.called.set(called);
            }
            Over::Desktop => {}
        }
    }

    /// Where a window let go at `rect` stays: whole on a screen.
    pub(super) fn visible(&self, rect: Rect, unit: f32) -> Rect {
        self.windows.visible(rect, unit, SCREEN_MARGIN)
    }

    /// Where a panel that is at `from` in the area opens in a window of `size`.
    pub(super) fn beside(&self, root: Rect, from: Rect, size: Size) -> Rect {
        let Some(place) = self.main() else { return Rect::new(0.0, 0.0, size.width, size.height) };
        let at = Point::new(root.x() + from.x() + BESIDE, root.y() + from.y() + BESIDE);
        let at = place.to_desktop(at);
        self.visible(Rect { origin: at, size }, place.unit)
    }

    /// Puts the windows that open now where they can be seen, as the screen they were on may be
    /// gone, saying whether one moved. Forgets those that are gone.
    pub(super) fn reopen(&self, layout: &mut DockLayout) -> bool {
        if !self.supported() {
            return false;
        }
        let ids = layout.window_ids();
        let fronts: Vec<String> = layout.floating_windows().into_iter().map(str::to_owned).collect();
        let mut moved = false;
        for (id, front) in ids.iter().zip(&fronts) {
            let Some(rect) = layout.screen_rect(front) else { continue };
            if self.kept.borrow().keys.contains_key(id) {
                continue;
            }
            let seen = self.visible(rect, self.unit(self.main));
            if seen != rect {
                layout.set_screen_rect(front, Some(seen));
                moved = true;
            }
        }
        let mut kept = self.kept.borrow_mut();
        let opened = |id: &u32| {
            let at = ids.iter().position(|other| other == id);
            at.and_then(|at| fronts.get(at)).is_some_and(|front| layout.screen_rect(front).is_some())
        };
        kept.frames.retain(|id, _| opened(id));
        kept.keys.retain(|id, _| ids.contains(id));
        moved
    }
}

/// A window of the system with panels.
#[derive(Clone, Debug)]
pub(super) struct Native {
    key: u64,
    pub window: WindowKey,
    /// Its id, its name, and its box at zero, as everything in it is relative to itself.
    pub inner: WindowBox,
    /// Its box on the desktop.
    pub screen: Rect,
    pub arranged: Arranged,
    pub frames: Rc<Frames>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose(part = "part3"))]
impl DockArea {
    /// The window `id` of the arrangement as one of the system, at `screen`.
    pub(super) fn native(
        &self,
        cx: &BuildCx<'_>,
        desk: &Desk,
        layout: &DockLayout,
        (id, front): (u32, &str),
        screen: Rect,
        sizing: Option<&Sizing>,
    ) -> Option<Native> {
        let key = desk.key(id);
        let window = cx.window_key(key);
        let mut screen = screen;
        if let Some(sizing) = sizing.filter(|sizing| sizing.window == id) {
            let (now, unit) = (sizing.rect, sizing.unit);
            screen = Rect::new(now.x() * unit, now.y() * unit, now.width(), now.height());
        }
        let rect = Rect { origin: Point::ZERO, size: screen.size };
        let arranged = arrange_inside(layout.tree(Tree::Window(id))?, id, rect, &self.metrics);
        let inner = WindowBox { id, front: front.to_owned(), rect };
        Some(Native { key, window, inner, screen, arranged, frames: desk.frames(id) })
    }

    /// Asks for the windows of the system, and for the one that carries what is in the hand.
    pub(super) fn build_natives(&self, cx: &mut BuildCx<'_>, parts: Parts<'_>) {
        let desk = &parts.actions.desk;
        if !desk.supported() {
            return;
        }
        let labels = cx.labels();
        let held = parts.drag.get().filter(PanelDrag::outside);
        let carried = held.as_ref().and_then(|held| {
            let pointer = held.pointer?;
            let settled = self.settled(cx, held, None);
            Some(pointer.rect(held.at, settled))
        });
        let called = desk.called.get();
        let mut natives: Vec<(Native, bool)> =
            parts.arranged.natives.iter().map(|native| (native.clone(), false)).collect();
        if let (Some(held), Some(rect)) = (&held, carried) {
            let front = &held.held.front;
            let id = parts.layout.window_ids().into_iter().zip(parts.layout.floating_windows());
            let id = id.into_iter().find(|(_, panel)| held.holds(panel)).filter(|_| held.held.window);
            if let Some((native, carries)) =
                natives.iter_mut().find(|(native, _)| held.held.window && held.holds(&native.inner.front))
            {
                (native.screen, *carries) = (rect, true);
            } else if let Some(id) = id {
                // One of those over the area, on its way out.
                let whole = Rect { origin: rect.origin, size: held.size };
                let mut native = self.native(cx, desk, parts.layout, id, whole, None);
                if let Some(native) = &mut native {
                    native.screen = rect;
                }
                natives.extend(native.map(|native| (native, true)));
            } else {
                let view = HandView { area: self.clone(), picture: Picture::of(parts), size: rect.size };
                let title = self.title_of(front).to_owned();
                cx.window(ChildWindow::new(desk.hand(), title, rect, view).held(true));
            }
        }
        for (native, carries) in natives {
            let panels: Vec<String> =
                native.arranged.groups.iter().flat_map(|group| group.panels.iter().cloned()).collect();
            let front = native.inner.front.clone();
            let title = self.name_of(&labels, &panels, &front);
            let (moved, closed, id) = (parts.actions.clone(), parts.actions.clone(), front.clone());
            let closing: Option<Vec<(String, String)>> = panels
                .iter()
                .map(|id| Some((id.clone(), self.panel(id).filter(|panel| panel.closable)?.title.clone())))
                .collect();
            let calls = called.get(&native.inner.id).copied().unwrap_or(0);
            let view = NativeView {
                area: self.clone(),
                picture: Picture::of(parts),
                native: native.clone(),
                carries,
            };
            let mut window = ChildWindow::new(native.key, title, native.screen, view)
                .held(carries)
                .called(calls)
                .on_rect(move |rect| {
                    moved.place_on_screen(&id, rect);
                })
                .on_close(move || match &closing {
                    // One by one, each asked; the first the app keeps stops the rest.
                    Some(all) => {
                        for (id, title) in all {
                            if !closed.close(id, None, title) {
                                break;
                            }
                        }
                    }
                    None => {
                        closed.dock_window(&panels, &front);
                    }
                });
            if !carries {
                window = window.min_size(FLOAT_MIN);
            }
            cx.window(window);
        }
    }
}

/// The arrangement as the area made it, for the windows to show.
struct Picture {
    layout: Rc<DockLayout>,
    actions: Actions,
    drag: State<Option<PanelDrag>>,
    sizing: State<Option<Sizing>>,
    arranged: Rc<Shown>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Picture {
    fn of(parts: Parts<'_>) -> Self {
        Self {
            layout: Rc::new(parts.layout.clone()),
            actions: parts.actions.clone(),
            drag: parts.drag.clone(),
            sizing: parts.sizing.clone(),
            arranged: parts.arranged.clone(),
        }
    }

    /// The same, seen from the window this build is in.
    fn actions(&self, cx: &BuildCx<'_>, here: Over, frames: &Rc<Frames>) -> Actions {
        let mut actions = self.actions.clone();
        actions.desk.windows = cx.windows();
        actions.desk.here = here;
        actions.frames = frames.clone();
        actions
    }

    fn parts<'a>(&'a self, actions: &'a Actions, frames: &'a Rc<Frames>) -> Parts<'a> {
        Parts {
            layout: &self.layout,
            actions,
            frames,
            drag: &self.drag,
            sizing: &self.sizing,
            arranged: &self.arranged,
        }
    }
}

/// What a window of the system shows: its header, its panels, and the guide when something is
/// held over it.
struct NativeView {
    area: DockArea,
    picture: Picture,
    native: Native,
    /// It is in the hand.
    carries: bool,
}

impl View for NativeView {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let (native, here) = (&self.native, Over::Window(self.native.inner.id));
        let actions = self.picture.actions(cx, here, &native.frames);
        let parts = self.picture.parts(&actions, &native.frames);
        let look = Rect { origin: Point::ZERO, size: native.screen.size };
        let mut nodes = vec![self.area.build_native(cx, parts, native, look, self.carries)];
        self.area.build_guide(cx, parts, &mut nodes);
        self.area.switch_panels(cx, parts, &mut nodes);
        self.area.build_notice(cx, &actions, &mut nodes);
        let held = parts.drag.get().filter(|drag| drag.moving && drag.over == here && !self.carries);
        if let Some(held) = held {
            let labels = cx.labels();
            let words = drag::words(&labels, &held, &|id| self.area.title_of(id).to_owned());
            let settled = self.area.settled(cx, &held, None);
            nodes.push(drag::tip(cx, &words, settled));
        }
        let theme = *cx.theme();
        // The system draws no frame around it, and over the app its edge would not be seen.
        let edge = QuadPaint {
            border: Some(Border { width: 1.0, color: theme.color(Semantic::Border) }),
            ..QuadPaint::new(theme.color(Semantic::Surface).with_alpha(0.0))
        };
        let edge = cx.container(placed(look), &[], Paint::Quad(edge));
        cx.semantics(edge, Semantics::hidden());
        nodes.push(edge);
        let ground = theme.color(Semantic::Surface);
        let frames = native.frames.clone();
        surface(cx, &nodes, move |frame, scene| {
            frames.root.set(frame);
            scene.push_quad(Quad::new(frame, ground));
        })
    }
}

/// A tab in the hand, outside the window of the app.
struct HandView {
    area: DockArea,
    picture: Picture,
    size: Size,
}

impl View for HandView {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let frames = Rc::default();
        let actions = self.picture.actions(cx, Over::Desktop, &frames);
        let parts = self.picture.parts(&actions, &frames);
        let Some(held) = parts.drag.get() else { return cx.empty() };
        let card = self.area.build_card(cx, &held, Rect { origin: Point::ZERO, size: self.size });
        surface(cx, &[card], |_, _| {})
    }
}

/// All of a window.
fn surface(
    cx: &mut BuildCx<'_>,
    nodes: &[NodeId],
    paint: impl Fn(Rect, &mut ravenrs_core::Scene) + 'static,
) -> NodeId {
    let style = LayoutStyle {
        grow: 1.0,
        min_width: Some(0.0),
        min_height: Some(0.0),
        align: Align::Stretch,
        align_self: Some(Align::Stretch),
        overflow_hidden: true,
        ..LayoutStyle::stack(Axis::Vertical)
    };
    let node = cx.container(style, nodes, Paint::Custom(Rc::new(paint)));
    cx.clip(node);
    node
}
