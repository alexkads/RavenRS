//! More than one window of the same app, sharing its state: what a view asks for and what it
//! can know about where the windows are.

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use ravenrs_core::{Point, Rect, Size};
use ravenrs_reactive::State;

use crate::{BuildCx, NodeId, View, WidgetId};

/// What a view gives the views inside it, one value per type.
pub(crate) type Scoped = HashMap<TypeId, Rc<dyn Any>>;

/// One window of the app, as [`Windows`] knows it. The main window has its own key,
/// [`WindowKey::MAIN`]; the others get theirs from [`BuildCx::window`].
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
/// where the screens are. A view gets it from [`BuildCx::windows`].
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
    /// otherwise: [`BuildCx::window`] does nothing then, so the view shows the content itself.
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

/// A window that shows a view, next to the one that asks for it: what [`BuildCx::window`] opens
/// and keeps open while it is asked for.
///
/// It has no frame of the system: the view fills it whole, title and buttons included, and moves
/// or resizes it by asking for another rectangle.
#[derive(Clone)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ChildWindow {
    pub(crate) key: u64,
    title: String,
    rect: Rect,
    min_size: Option<Size>,
    held: bool,
    called: u32,
    view: Rc<dyn View>,
    on_rect: Option<Rc<dyn Fn(Rect)>>,
    on_close: Option<Rc<dyn Fn()>>,
}

impl fmt::Debug for ChildWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChildWindow")
            .field("key", &self.key)
            .field("title", &self.title)
            .field("rect", &self.rect)
            .field("held", &self.held)
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ChildWindow {
    /// A window showing `view` at `rect`, whose origin is on the desktop (see [`WindowPlace`])
    /// and whose size is in logical pixels. `key` tells it from the others the same view asks
    /// for, and `title` is what the system lists it as.
    pub fn new(key: u64, title: impl Into<String>, rect: Rect, view: impl View + 'static) -> Self {
        Self {
            key,
            title: title.into(),
            rect,
            min_size: None,
            held: false,
            called: 0,
            view: Rc::new(view),
            on_rect: None,
            on_close: None,
        }
    }

    /// The smallest size the system may give it.
    pub fn min_size(mut self, size: Size) -> Self {
        self.min_size = Some(size);
        self
    }

    /// The pointer is carrying it: it stays above every window and does not take the keyboard,
    /// so the gesture that carries it goes on. Let go of, it comes to the front as any other.
    pub fn held(mut self, held: bool) -> Self {
        self.held = held;
        self
    }

    /// Each time the number changes, the window comes to the front and takes the keyboard.
    pub fn called(mut self, times: u32) -> Self {
        self.called = times;
        self
    }

    /// Called when the system moved or resized it, with the rectangle it has now. Ask for that
    /// one from then on, or it goes back.
    pub fn on_rect(mut self, changed: impl Fn(Rect) + 'static) -> Self {
        self.on_rect = Some(Rc::new(changed));
        self
    }

    /// Called when the system asks to close it, as with a keyboard shortcut. It closes when the
    /// view stops asking for it.
    pub fn on_close(mut self, close: impl Fn() + 'static) -> Self {
        self.on_close = Some(Rc::new(close));
        self
    }
}

/// A [`ChildWindow`] a build asked for, with what its content takes from around it: what the
/// platform opens, moves and closes windows by.
#[doc(hidden)]
#[derive(Clone)]
pub struct WindowRequest {
    pub key: WindowKey,
    window: ChildWindow,
    labels: Rc<crate::Labels>,
    scoped: Rc<Scoped>,
}

impl fmt::Debug for WindowRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WindowRequest").field("key", &self.key).field("window", &self.window).finish()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl WindowRequest {
    pub(crate) fn new(
        key: WindowKey,
        window: ChildWindow,
        labels: Rc<crate::Labels>,
        scoped: Scoped,
    ) -> Self {
        Self { key, window, labels, scoped: Rc::new(scoped) }
    }

    /// Whether `other` is this same request: the view was not built again in between.
    pub fn same(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.window.view, &other.window.view)
    }

    pub fn title(&self) -> &str {
        &self.window.title
    }

    pub fn rect(&self) -> Rect {
        self.window.rect
    }

    pub fn min_size(&self) -> Option<Size> {
        self.window.min_size
    }

    pub fn is_held(&self) -> bool {
        self.window.held
    }

    pub fn calls(&self) -> u32 {
        self.window.called
    }

    /// The system gave the window another rectangle.
    pub fn moved(&self, rect: Rect) {
        if let Some(on_rect) = &self.window.on_rect {
            on_rect(rect);
        }
    }

    /// The system asked to close it.
    pub fn close(&self) {
        if let Some(on_close) = &self.window.on_close {
            on_close();
        }
    }
}

/// What a child window shows: the view of its latest request, with the words and the values the
/// views around it have.
#[derive(Clone)]
pub(crate) struct WindowRoot(pub(crate) Rc<RefCell<WindowRequest>>);

impl View for WindowRoot {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let request = self.0.borrow().clone();
        cx.in_the_place_of(&request.labels, &request.scoped);
        cx.child(&*request.window.view)
    }
}
