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

#[derive(Debug)]
struct Shared {
    supported: State<bool>,
    screens: RefCell<Vec<Rect>>,
    places: RefCell<HashMap<WindowKey, WindowPlace>>,
    raised: Cell<u64>,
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
                places: RefCell::default(),
                raised: Cell::new(0),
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
        self.shared.screens.borrow().clone()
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
        for screen in screens.iter() {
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

    /// The platform says it opens more windows.
    #[doc(hidden)]
    pub fn set_supported(&self, supported: bool) {
        self.shared.supported.set_if_changed(supported);
    }

    /// The platform says where the screens are, the main one first.
    #[doc(hidden)]
    pub fn set_screens(&self, screens: Vec<Rect>) {
        *self.shared.screens.borrow_mut() = screens;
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
    }

    fn next_front(&self) -> u64 {
        self.shared.raised.set(self.shared.raised.get() + 1);
        self.shared.raised.get()
    }

    pub(crate) fn seen_from(&self, window: WindowKey) -> Self {
        Self { shared: self.shared.clone(), me: window }
    }
}
