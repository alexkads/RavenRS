//! The windows a build asks for next to its own, and what goes with them from around the view that
//! asks.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use ravenrs_core::{Rect, Size};

use super::{BuildCx, NodeId};
use crate::View;
use crate::windows::{ScreenId, WindowKey};

/// What a view gives the views inside it, one value per type.
pub(crate) type Scoped = HashMap<TypeId, Rc<dyn Any>>;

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
    full_screen: Option<ScreenId>,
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
            .field("full_screen", &self.full_screen)
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ChildWindow {
    /// A window showing `view` at `rect`, whose origin is on the desktop (see [`WindowPlace`](crate::WindowPlace))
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
            full_screen: None,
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

    /// Fills the screen with this id, over the menu bar and the Dock or the panels of the
    /// system, as the borderless full screen of [`FullScreen`](crate::FullScreen) does for the
    /// main window: for what is shown to other people on a screen of its own, as the slides of
    /// a projector in a church or a classroom, or the photos a client picks at a shop counter,
    /// while the app goes on in the main window. The rectangle is set aside while it is so, and `None` puts the
    /// window back in it. A screen that is not plugged in leaves it in the rectangle. The ids
    /// are those of [`Windows::screen_info`](crate::Windows::screen_info).
    ///
    /// On Wayland (GNOME, KDE) filling a screen is the only way a window goes to the screen
    /// chosen: the system places windows itself, and one that leaves full screen goes back to
    /// the screen it picks, which is usually the main one. What must stay on another screen
    /// stays in full screen there ([`Windows::place`](crate::Windows::place) is `None` on such a
    /// system).
    pub fn full_screen(mut self, screen: Option<ScreenId>) -> Self {
        self.full_screen = screen;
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

    /// The screen it fills, if any.
    pub fn full_screen(&self) -> Option<&ScreenId> {
        self.window.full_screen.as_ref()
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
