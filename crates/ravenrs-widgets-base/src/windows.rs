//! More than one window of the same app, sharing its state: what a view can know about where the
//! windows are. What it asks for is [`ChildWindow`](crate::ChildWindow).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use ravenrs_core::{Point, Rect, Size};
use ravenrs_reactive::State;

use crate::ids::WidgetId;

/// One window of the app, as [`Windows`] knows it. The main window has its own key,
/// [`WindowKey::MAIN`]; the others get theirs from [`BuildCx::window`](crate::BuildCx::window).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct WindowKey(u64);

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl WindowKey {
    /// The window the app opened with.
    pub const MAIN: Self = Self(0);

    pub(crate) fn of(window: Self, widget: WidgetId, key: u64) -> Self {
        Self(widget.child(key ^ window.0).get())
    }
}

/// Where a window is on the desktop, which is every screen together.
///
/// Points of the desktop are in the system's own unit: points on macOS, pixels on Windows and
/// X11. Sizes of windows are in logical pixels everywhere, as all sizes of the interface, and
/// `unit` is how many desktop units one of them takes, which changes from screen to screen.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct WindowPlace {
    /// Top-left corner of the window's content on the desktop.
    pub origin: Point,
    /// Size of the content, in logical pixels.
    pub size: Size,
    /// Desktop units in a logical pixel.
    pub unit: f32,
    /// Grows each time a window comes to the front: the highest one is above the others.
    pub front: u64,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl WindowPlace {
    /// A point of the window's content, on the desktop.
    pub fn to_desktop(&self, point: Point) -> Point {
        Point::new(self.origin.x + point.x * self.unit, self.origin.y + point.y * self.unit)
    }

    /// A point of the desktop, in the window's content. It may be outside it.
    pub fn from_desktop(&self, point: Point) -> Point {
        Point::new((point.x - self.origin.x) / self.unit, (point.y - self.origin.y) / self.unit)
    }

    /// Whether a point of the desktop is over the window's content.
    pub fn contains(&self, point: Point) -> bool {
        Rect { origin: Point::ZERO, size: self.size }.contains(self.from_desktop(point))
    }
}

/// What tells one screen from the others, the same each time the app opens and after another
/// screen is plugged or unplugged: the system's name of it and its size in pixels, and, between
/// screens with both the same, their order from left to right. An app keeps it to open a window
/// on the screen of the last time.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ScreenId(String);

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ScreenId {
    /// One kept from before, as [`as_str`](Self::as_str) gave it.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// The text to keep it by.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ScreenId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One screen of the desktop, as the system tells it: what [`Windows::screen_info`] lists, to
/// show each by name and open a window on the one chosen.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ScreenInfo {
    /// What tells it from the others, the same from one opening to the next.
    pub id: ScreenId,
    /// The system's name of it, such as "LG FULL HD" or "Built-in Retina Display"; empty when
    /// the system has none.
    pub name: String,
    /// Where it is, in desktop units, as [`Windows::screens`] gives it.
    pub rect: Rect,
    /// Its size in the pixels of the device.
    pub pixels: (u32, u32),
    /// Pixels of the device in a logical pixel.
    pub scale: f32,
    /// The system's main screen, the one with the menu bar on macOS. Wayland names none, and
    /// there every screen says false.
    pub main: bool,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ScreenInfo {
    /// A screen as the platform sees it; [`Windows::set_screen_info`] gives it its id.
    pub fn new(name: impl Into<String>, rect: Rect, pixels: (u32, u32), scale: f32, main: bool) -> Self {
        let name = name.into();
        let id = ScreenId(format!("{} · {} × {}", name.trim(), pixels.0, pixels.1));
        Self { id, name, rect, pixels, scale, main }
    }

    /// Its name and size, as a person picks it from a list: "LG FULL HD · 1920 × 1080". The
    /// size is in desktop units, which on macOS is the size the system shows.
    pub fn label(&self) -> String {
        let size = format!("{} × {}", self.rect.width().round(), self.rect.height().round());
        match self.name.trim() {
            "" => size,
            name => format!("{name} · {size}"),
        }
    }
}

/// Screens with the same name and size get their order from left to right, then top to bottom,
/// after the id: the first keeps it as it is, the next ones end in " #2", " #3".
fn identify(screens: &mut [ScreenInfo]) {
    let mut order: Vec<usize> = (0..screens.len()).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (&screens[a], &screens[b]);
        a.id.cmp(&b.id).then(a.rect.x().total_cmp(&b.rect.x())).then(a.rect.y().total_cmp(&b.rect.y()))
    });
    let mut nth = 1;
    for at in 1..order.len() {
        let (before, here) = (order[at - 1], order[at]);
        let base = |i: usize| screens[i].id.0.split(" #").next().unwrap_or_default().to_owned();
        if base(before) == base(here) {
            nth += 1;
            screens[here].id.0 = format!("{} #{nth}", base(here));
        } else {
            nth = 1;
        }
    }
}

#[derive(Debug)]
struct Shared {
    supported: State<bool>,
    screens: RefCell<Vec<ScreenInfo>>,
    /// The screen each window is on, where the system says so (Wayland, which tells no place).
    on_screen: RefCell<HashMap<WindowKey, ScreenId>>,
    places: RefCell<HashMap<WindowKey, WindowPlace>>,
    raised: Cell<u64>,
    /// The window a view called to the front, until the platform brings it.
    called: Cell<Option<WindowKey>>,
}

/// The app's windows on the desktop: whether there can be more than one, where each one is and
/// where the screens are. A view gets it from
/// [`BuildCx::windows`](crate::BuildCx::windows).
///
/// ```
/// use ravenrs_core::Rect;
/// use ravenrs_widgets::{BuildCx, ChildWindow, NodeId, Text, View};
///
/// /// A clock in a window of its own, where the system has windows.
/// struct Clock;
///
/// impl View for Clock {
///     fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
///         if cx.windows().supported() {
///             cx.window(ChildWindow::new(1, "Clock", Rect::new(80.0, 80.0, 240.0, 120.0), Text::new("12:00")));
///             return cx.child(&Text::new("The clock is in its own window"));
///         }
///         cx.child(&Text::new("12:00"))
///     }
/// }
/// ```
#[derive(Clone)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Windows {
    shared: Rc<Shared>,
    me: WindowKey,
}

impl Default for Windows {
    fn default() -> Self {
        Self {
            shared: Rc::new(Shared {
                supported: State::new(false),
                screens: RefCell::default(),
                on_screen: RefCell::default(),
                places: RefCell::default(),
                raised: Cell::new(0),
                called: Cell::new(None),
            }),
            me: WindowKey::MAIN,
        }
    }
}

impl fmt::Debug for Windows {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Windows")
            .field("me", &self.me)
            .field("supported", &*self.shared.supported.peek())
            .field("places", &self.shared.places.borrow())
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Windows {
    /// Whether the platform opens more windows. False on the web and in tests that do not say
    /// otherwise: [`BuildCx::window`](crate::BuildCx::window) does nothing then, so the view shows the content itself.
    pub fn supported(&self) -> bool {
        self.shared.supported.get()
    }

    /// The window this view is in.
    pub fn current(&self) -> WindowKey {
        self.me
    }

    /// Where the window of this view is; `None` where the system does not tell, as on Wayland,
    /// and there a window cannot be put somewhere either.
    pub fn place(&self) -> Option<WindowPlace> {
        self.place_of(self.me)
    }

    /// Where another window is, while it is open.
    pub fn place_of(&self, window: WindowKey) -> Option<WindowPlace> {
        self.shared.places.borrow().get(&window).copied()
    }

    /// Where each screen is, in desktop units; the main one is first.
    pub fn screens(&self) -> Vec<Rect> {
        self.shared.screens.borrow().iter().map(|screen| screen.rect).collect()
    }

    /// Each screen with its name, size, scale and id, the main one first; empty where the
    /// system has no windows, as on the web and in tests.
    pub fn screen_info(&self) -> Vec<ScreenInfo> {
        self.shared.screens.borrow().clone()
    }

    /// The screen with this id, while it is plugged in.
    pub fn screen(&self, id: &ScreenId) -> Option<ScreenInfo> {
        self.shared.screens.borrow().iter().find(|screen| &screen.id == id).cloned()
    }

    /// The screen a window is on: the one the system says it entered, or else the one under the
    /// middle of it, or the nearest. `None` when the screens are not known, or when there is more
    /// than one and the system tells neither.
    pub fn screen_of(&self, window: WindowKey) -> Option<ScreenInfo> {
        let told = self.shared.on_screen.borrow().get(&window).cloned();
        if let Some(screen) = told.and_then(|id| self.screen(&id)) {
            return Some(screen);
        }
        let screens = self.shared.screens.borrow();
        if let [only] = screens.as_slice() {
            return Some(only.clone());
        }
        let place = self.place_of(window)?;
        let middle = place.to_desktop(Point::new(place.size.width / 2.0, place.size.height / 2.0));
        let distance = |screen: &ScreenInfo| {
            let r = screen.rect;
            let dx = (r.x() - middle.x).max(middle.x - (r.x() + r.width())).max(0.0);
            let dy = (r.y() - middle.y).max(middle.y - (r.y() + r.height())).max(0.0);
            dx * dx + dy * dy
        };
        screens.iter().min_by(|a, b| distance(a).total_cmp(&distance(b))).cloned()
    }

    /// `rect` moved so that it can be seen and taken by its top, `margin` logical pixels away
    /// from the edges: for a window that reopens after its screen is gone, or is let go at an
    /// edge. Its origin is on the desktop and its size in logical pixels, with `unit` desktop
    /// units in each. When no screen shows it, it goes to the nearest one. Unchanged when the
    /// screens are not known.
    pub fn visible(&self, rect: Rect, unit: f32, margin: f32) -> Rect {
        let screens = self.shared.screens.borrow();
        let (width, height) = (rect.size.width * unit, rect.size.height * unit);
        // How much of it each screen shows, below zero the farther it is from one that shows none.
        let shared = |screen: &Rect| {
            let x = (rect.x() + width).min(screen.x() + screen.width()) - rect.x().max(screen.x());
            let y = (rect.y() + height).min(screen.y() + screen.height()) - rect.y().max(screen.y());
            if x > 0.0 && y > 0.0 { x * y } else { x.min(0.0) + y.min(0.0) }
        };
        let mut best: Option<(&Rect, f32)> = None;
        for screen in screens.iter().map(|screen| &screen.rect) {
            let area = shared(screen);
            if best.is_none_or(|(_, most)| area > most) {
                best = Some((screen, area));
            }
        }
        let Some((screen, _)) = best else { return rect };
        let margin = margin * unit;
        // Larger than the screen: its top-left corner stays, which is where it is taken by.
        let fit =
            |at: f32, size: f32, from: f32, room: f32| at.min(from + room - margin - size).max(from + margin);
        Rect::new(
            fit(rect.x(), width, screen.x(), screen.width()),
            fit(rect.y(), height, screen.y(), screen.height()),
            rect.width(),
            rect.height(),
        )
    }

    /// Brings an open window to the front and gives it the keyboard, the one the app opened with
    /// ([`WindowKey::MAIN`]) as any other. A view that asks for a window can say it there instead,
    /// with [`ChildWindow::called`](crate::ChildWindow::called).
    ///
    /// The platform does it once the event or the build at hand is over, and of several calls until
    /// then the last one counts. Nothing happens where there is only one window
    /// ([`supported`](Self::supported)), and on Wayland the system may leave the window where it is.
    ///
    /// ```
    /// use ravenrs_widgets::{BuildCx, Button, NodeId, View, WindowKey};
    ///
    /// /// In a window of its own, the way back to the one the app opened with.
    /// struct Back;
    ///
    /// impl View for Back {
    ///     fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
    ///         let windows = cx.windows();
    ///         cx.child(&Button::new("Back to the app").on_click(move || windows.call(WindowKey::MAIN)))
    ///     }
    /// }
    /// ```
    pub fn call(&self, window: WindowKey) {
        if self.supported() {
            self.shared.called.set(Some(window));
        }
    }

    /// The platform takes the window a view called, once.
    #[doc(hidden)]
    pub fn take_called(&self) -> Option<WindowKey> {
        self.shared.called.take()
    }

    /// The platform says it opens more windows.
    #[doc(hidden)]
    pub fn set_supported(&self, supported: bool) {
        self.shared.supported.set_if_changed(supported);
    }

    /// The platform says where the screens are, the main one first, with nothing else known of
    /// them.
    #[doc(hidden)]
    pub fn set_screens(&self, screens: Vec<Rect>) {
        let screens = screens.into_iter().enumerate().map(|(at, rect)| {
            let pixels = (rect.width().round() as u32, rect.height().round() as u32);
            ScreenInfo::new(format!("Screen {}", at + 1), rect, pixels, 1.0, at == 0)
        });
        self.set_screen_info(screens.collect());
    }

    /// The platform says which screens there are, the main one first, and they get their ids.
    #[doc(hidden)]
    pub fn set_screen_info(&self, mut screens: Vec<ScreenInfo>) {
        identify(&mut screens);
        *self.shared.screens.borrow_mut() = screens;
    }

    /// The platform says which screen a window is on, where it knows.
    #[doc(hidden)]
    pub fn set_screen_of(&self, window: WindowKey, screen: Option<ScreenId>) {
        let mut on_screen = self.shared.on_screen.borrow_mut();
        match screen {
            Some(id) => on_screen.insert(window, id),
            None => on_screen.remove(&window),
        };
    }

    /// The platform says where a window is, keeping what is in front of what.
    #[doc(hidden)]
    pub fn set_place(&self, window: WindowKey, origin: Point, size: Size, unit: f32) {
        let mut places = self.shared.places.borrow_mut();
        let front = places.get(&window).map(|place| place.front);
        let front = front.unwrap_or_else(|| self.next_front());
        places.insert(window, WindowPlace { origin, size, unit, front });
    }

    /// The platform says a window came to the front.
    #[doc(hidden)]
    pub fn raised(&self, window: WindowKey) {
        let front = self.next_front();
        if let Some(place) = self.shared.places.borrow_mut().get_mut(&window) {
            place.front = front;
        }
    }

    /// The platform says a window closed.
    #[doc(hidden)]
    pub fn forget(&self, window: WindowKey) {
        self.shared.places.borrow_mut().remove(&window);
        self.shared.on_screen.borrow_mut().remove(&window);
    }

    fn next_front(&self) -> u64 {
        self.shared.raised.set(self.shared.raised.get() + 1);
        self.shared.raised.get()
    }

    pub(crate) fn seen_from(&self, window: WindowKey) -> Self {
        Self { shared: self.shared.clone(), me: window }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(name: &str, x: f32, pixels: (u32, u32), main: bool) -> ScreenInfo {
        ScreenInfo::new(name, Rect::new(x, 0.0, pixels.0 as f32, pixels.1 as f32), pixels, 1.0, main)
    }

    #[test]
    fn the_id_is_the_name_and_the_pixels() {
        let windows = Windows::default();
        windows.set_screen_info(vec![
            screen("Built-in", 0.0, (2704, 1756), true),
            screen("LG FULL HD", 2704.0, (1920, 1080), false),
        ]);
        let ids: Vec<_> = windows.screen_info().into_iter().map(|s| s.id.as_str().to_owned()).collect();
        assert_eq!(ids, ["Built-in · 2704 × 1756", "LG FULL HD · 1920 × 1080"]);
        assert_eq!(windows.screens()[1], Rect::new(2704.0, 0.0, 1920.0, 1080.0));
    }

    #[test]
    fn twin_screens_take_their_order_from_left_to_right() {
        let windows = Windows::default();
        // The main one is first in the list, but the twin on the left keeps the plain id.
        windows.set_screen_info(vec![
            screen("Dell", 1920.0, (1920, 1080), true),
            screen("Dell", 0.0, (1920, 1080), false),
            screen("Dell", 3840.0, (1920, 1080), false),
        ]);
        let ids: Vec<_> = windows.screen_info().into_iter().map(|s| s.id.as_str().to_owned()).collect();
        assert_eq!(ids, ["Dell · 1920 × 1080 #2", "Dell · 1920 × 1080", "Dell · 1920 × 1080 #3"]);
        assert!(windows.screen_info()[0].main);
    }

    #[test]
    fn an_id_is_the_same_after_another_screen_comes_and_goes() {
        let windows = Windows::default();
        let lg = screen("LG FULL HD", 1440.0, (1920, 1080), false);
        windows.set_screen_info(vec![screen("Built-in", 0.0, (2880, 1800), true), lg.clone()]);
        let id = windows.screen_info()[1].id.clone();
        windows.set_screen_info(vec![screen("Built-in", 0.0, (2880, 1800), true)]);
        assert_eq!(windows.screen(&id), None);
        windows.set_screen_info(vec![
            screen("Built-in", 0.0, (2880, 1800), true),
            screen("Samsung", 3360.0, (2560, 1440), false),
            lg,
        ]);
        assert_eq!(windows.screen(&id).map(|s| s.name), Some("LG FULL HD".to_owned()));
        assert_eq!(ScreenId::new(id.as_str()), id);
    }

    #[test]
    fn the_label_is_the_name_and_the_desktop_size() {
        let retina = ScreenInfo::new(
            "Built-in Retina Display",
            Rect::new(0.0, 0.0, 1352.0, 878.0),
            (2704, 1756),
            2.0,
            true,
        );
        assert_eq!(retina.label(), "Built-in Retina Display · 1352 × 878");
        let nameless = ScreenInfo::new(" ", Rect::new(0.0, 0.0, 800.0, 600.0), (800, 600), 1.0, false);
        assert_eq!(nameless.label(), "800 × 600");
    }

    #[test]
    fn a_call_waits_for_the_platform_and_the_last_one_counts() {
        let windows = Windows::default();
        windows.call(WindowKey::MAIN);
        assert_eq!(windows.take_called(), None, "with one window there is nothing to bring");
        windows.set_supported(true);
        windows.call(WindowKey(7));
        // From another window, the same desktop.
        windows.seen_from(WindowKey(7)).call(WindowKey::MAIN);
        assert_eq!(windows.take_called(), Some(WindowKey::MAIN));
        assert_eq!(windows.take_called(), None, "once");
    }

    #[test]
    fn a_window_is_on_the_screen_under_its_middle() {
        let windows = Windows::default();
        assert_eq!(windows.screen_of(WindowKey::MAIN), None);
        windows.set_screen_info(vec![
            screen("A", 0.0, (1000, 800), true),
            screen("B", 1000.0, (1000, 800), false),
        ]);
        // Unknown place and two screens: there is no telling.
        assert_eq!(windows.screen_of(WindowKey::MAIN), None);
        windows.set_place(WindowKey::MAIN, Point::new(900.0, 100.0), Size::new(400.0, 300.0), 1.0);
        assert_eq!(windows.screen_of(WindowKey::MAIN).map(|s| s.name), Some("B".to_owned()));
        // Off every screen, the nearest.
        windows.set_place(WindowKey::MAIN, Point::new(-900.0, 100.0), Size::new(400.0, 300.0), 1.0);
        assert_eq!(windows.screen_of(WindowKey::MAIN).map(|s| s.name), Some("A".to_owned()));
        // Where the system tells the screen, as Wayland does with no place, that is the one.
        let wayland = Windows::default();
        wayland.set_screen_info(vec![
            screen("eDP-1", 0.0, (1000, 800), false),
            screen("HDMI-1", 1000.0, (1920, 1080), false),
        ]);
        let hdmi = wayland.screen_info()[1].id.clone();
        wayland.set_screen_of(WindowKey::MAIN, Some(hdmi));
        assert_eq!(wayland.screen_of(WindowKey::MAIN).map(|s| s.name), Some("HDMI-1".to_owned()));
        wayland.forget(WindowKey::MAIN);
        assert_eq!(wayland.screen_of(WindowKey::MAIN), None);
        windows.set_screen_info(vec![screen("A", 0.0, (1000, 800), true)]);
        assert_eq!(windows.screen_of(WindowKey(99)).map(|s| s.name), Some("A".to_owned()));
    }
}
