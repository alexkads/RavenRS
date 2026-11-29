//! Asking for a frame from another thread. Everything else in the runtime
//! belongs to one thread, so this is the one handle that may leave it.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

type Notify = Box<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Shared {
    /// Set by [`UiWaker::wake`] and cleared by the build it causes.
    dirty: AtomicBool,
    /// How the platform gets out of its sleep; absent in tests and on the web.
    notify: OnceLock<Notify>,
}

/// Rebuilds the UI from any thread, when background work has something to show.
///
/// Get one with [`BuildCx::ui_waker`](crate::BuildCx::ui_waker) and move it to
/// the thread. Send the result through a channel and call [`UiWaker::wake`]; the
/// next build runs on the UI thread and reads the channel. Between wakes the app
/// stays asleep, so there is nothing to poll.
///
/// ```
/// use std::sync::mpsc::channel;
/// use ravenrs_widgets::{BuildCx, NodeId, View};
///
/// struct Pump;
///
/// impl View for Pump {
///     fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
///         let waker = cx.ui_waker();
///         let (send, _receive) = channel();
///         std::thread::spawn(move || {
///             let _ = send.send(21 * 2);
///             waker.wake();
///         });
///         cx.empty()
///     }
/// }
/// ```
///
/// The web build has no other threads to wake it from; there, change a
/// [`State`](ravenrs_reactive::State) as usual.
#[derive(Clone, Default)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct UiWaker(Arc<Shared>);

impl fmt::Debug for UiWaker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UiWaker").field("dirty", &self.is_dirty()).finish()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl UiWaker {
    /// Asks for a rebuild. Calls made before it happens count as one.
    pub fn wake(&self) {
        self.0.dirty.store(true, Ordering::Release);
        if let Some(notify) = self.0.notify.get() {
            notify();
        }
    }

    #[doc(hidden)]
    pub fn is_dirty(&self) -> bool {
        self.0.dirty.load(Ordering::Acquire)
    }

    #[doc(hidden)]
    pub fn clear(&self) {
        self.0.dirty.store(false, Ordering::Release);
    }

    #[doc(hidden)]
    pub fn set_notify(&self, notify: Notify) {
        if self.0.notify.set(notify).is_err() {
            tracing::warn!("the UI waker was already connected to a platform");
        }
    }
}

/// Closes the window a view is in, from a click handler or later; see
/// [`BuildCx::window_closer`](crate::context::BuildCx::window_closer).
#[derive(Clone, Default)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct WindowCloser(std::rc::Rc<std::cell::Cell<bool>>);

impl fmt::Debug for WindowCloser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WindowCloser").field("asked", &self.0.get()).finish()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl WindowCloser {
    /// Closes the window once the event being handled is over.
    pub fn close(&self) {
        self.0.set(true);
    }

    /// Whether a close was asked, forgetting it: the platform reads it.
    #[doc(hidden)]
    pub fn take(&self) -> bool {
        self.0.replace(false)
    }
}

/// Keeps the window above the others, or lets it go behind them again, while it is open: what a
/// "pin on top" button calls; see [`BuildCx::window_pin`](crate::context::BuildCx::window_pin).
///
/// ```
/// use ravenrs_widgets::{BuildCx, IconButton, IconName, NodeId, View};
///
/// struct Pin;
///
/// impl View for Pin {
///     fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
///         let pin = cx.window_pin();
///         let pinned = pin.is_pinned();
///         cx.child(&IconButton::new(IconName::Pin).label("Keep on top").selected(pinned).on_click(move || pin.toggle()))
///     }
/// }
/// ```
#[derive(Clone, Default)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct WindowPin(std::rc::Rc<PinState>);

#[derive(Debug)]
struct PinState {
    /// Reactive, so that a button showing it is built again when it changes.
    pinned: ravenrs_reactive::State<bool>,
    asked: std::cell::Cell<Option<bool>>,
}

impl Default for PinState {
    fn default() -> Self {
        Self { pinned: ravenrs_reactive::State::new(false), asked: std::cell::Cell::new(None) }
    }
}

impl fmt::Debug for WindowPin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WindowPin").field("pinned", &*self.0.pinned.peek()).finish()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl WindowPin {
    /// Keeps the window above the others (`true`) or lets it go behind them (`false`).
    pub fn pin(&self, on_top: bool) {
        self.0.pinned.set(on_top);
        self.0.asked.set(Some(on_top));
    }

    /// Pins it when it is not, and lets it go when it is.
    pub fn toggle(&self) {
        let pinned = *self.0.pinned.peek();
        self.pin(!pinned);
    }

    /// Whether the window is kept above the others now.
    pub fn is_pinned(&self) -> bool {
        self.0.pinned.get()
    }

    /// What was asked since the last call, forgetting it: the platform reads it.
    #[doc(hidden)]
    pub fn take(&self) -> Option<bool> {
        self.0.asked.take()
    }

    /// Tells the handle how the window opened, without asking anything.
    #[doc(hidden)]
    pub fn opened(&self, on_top: bool) {
        self.0.pinned.set(on_top);
    }
}
