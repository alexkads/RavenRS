//! The windows the app opens next to its main one, each with its own interface and the same
//! state behind it: what `BuildCx::window` asks for.

use std::sync::Arc;

use ravenrs_core::{Event, Point, Rect, Size};
use ravenrs_widgets::{ScreenId, ScreenInfo, WindowKey, WindowRequest};
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, Position};
use winit::event_loop::ActiveEventLoop;
use winit::monitor::MonitorHandle;
use winit::window::{Fullscreen, Window, WindowId, WindowLevel};

use crate::pane::{Access, Pane};
use crate::{App, PlatformError, UserEvent, with_app_id};

/// A window opened by a view, and what the view last asked of it.
pub(crate) struct Child {
    pub(crate) pane: Pane,
    request: WindowRequest,
    /// The rectangle last asked for or heard of, so that only a change of it moves the window.
    known: Rect,
    /// It fills a screen, and its rectangle waits.
    filling: bool,
}

/// The name of a screen as the system shows it. On macOS winit names a screen by its number
/// ("Monitor #23519"), which is neither what a person reads nor the same after a restart, so the
/// name comes from the `NSScreen` with the same number (#1371).
#[cfg(target_os = "macos")]
fn screen_name(monitor: &MonitorHandle) -> Option<String> {
    use objc2_foundation::{NSNumber, NSString};
    use winit::platform::macos::MonitorHandleExtMacOS;
    let main_thread = objc2::MainThreadMarker::new()?;
    let key = NSString::from_str("NSScreenNumber");
    let screens = objc2_app_kit::NSScreen::screens(main_thread);
    let numbers = screens.iter().map(|screen| {
        let number = screen.deviceDescription().objectForKey(&key);
        let number = number.and_then(|n| n.downcast::<NSNumber>().ok()).map(|n| n.unsignedIntValue());
        (number, screen.localizedName().to_string())
    });
    named(monitor.native_id(), numbers).or_else(|| monitor.name())
}

#[cfg(not(target_os = "macos"))]
fn screen_name(monitor: &MonitorHandle) -> Option<String> {
    monitor.name()
}

/// The name of the screen whose number is `number`, of the system's screens and their numbers.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn named(number: u32, screens: impl IntoIterator<Item = (Option<u32>, String)>) -> Option<String> {
    screens
        .into_iter()
        .find(|(n, _)| *n == Some(number))
        .map(|(_, name)| name)
        .filter(|n| !n.trim().is_empty())
}

/// The screens as the views know them, each with the monitor of winit it is.
pub(crate) type Monitors = Vec<(ScreenId, MonitorHandle)>;

/// Puts `window` in the borderless full screen of the screen `id`, or takes it out with `None`.
/// Whether it is in full screen now: a screen that is not plugged in leaves it out.
fn fill(window: &Window, id: Option<&ScreenId>, monitors: &[(ScreenId, MonitorHandle)]) -> bool {
    let monitor = id.and_then(|id| monitors.iter().find(|(screen, _)| screen == id));
    if id.is_some() && monitor.is_none() {
        tracing::warn!(screen = ?id, "that screen is not plugged in; the window stays where it was");
    }
    let monitor = monitor.map(|(_, monitor)| monitor.clone());
    let on = monitor.is_some();
    window.set_fullscreen(monitor.map(|monitor| Fullscreen::Borderless(Some(monitor))));
    on
}

/// A point of the desktop as winit takes it.
fn desktop(at: Point) -> Position {
    if cfg!(target_os = "macos") {
        LogicalPosition::new(at.x, at.y).into()
    } else {
        PhysicalPosition::new(at.x.round() as i32, at.y.round() as i32).into()
    }
}

/// Whether two rectangles are the same but for the rounding of pixels.
fn same_place(a: Rect, b: Rect) -> bool {
    let near = |a: f32, b: f32| (a - b).abs() <= 1.0;
    near(a.x(), b.x()) && near(a.y(), b.y()) && near(a.width(), b.width()) && near(a.height(), b.height())
}

impl Child {
    /// Follows what the view asks for now.
    fn follow(&mut self, request: WindowRequest, monitors: &[(ScreenId, MonitorHandle)]) {
        if self.request.same(&request) {
            return;
        }
        let Some(window) = self.pane.window.as_ref().map(|state| state.window.clone()) else { return };
        if request.title() != self.request.title() {
            window.set_title(request.title());
        }
        if request.full_screen() != self.request.full_screen() {
            let was = self.filling;
            self.filling = fill(&window, request.full_screen(), monitors);
            // Back from the full screen, the window goes to its rectangle again.
            if was && !self.filling {
                self.known = Rect::new(f32::NAN, f32::NAN, 0.0, 0.0);
            }
        }
        let rect = request.rect();
        if !self.filling && rect != self.known {
            if rect.size != self.known.size
                && let Some(size) = window.request_inner_size(LogicalSize::new(rect.width(), rect.height()))
            {
                self.pane.resized(size);
            }
            window.set_outer_position(desktop(rect.origin));
            self.known = rect;
            self.pane.tell_place();
        }
        if request.is_held() != self.request.is_held() {
            window.set_window_level(level(request.is_held()));
        }
        let released = self.request.is_held() && !request.is_held();
        if released || request.calls() != self.request.calls() {
            window.focus_window();
            self.pane.ui.windows().raised(self.pane.key);
        }
        self.pane.ui.show_window(&request);
        self.request = request;
        window.request_redraw();
    }

    /// The system moved or resized the window; `gesture` while a pointer drag goes on, when the
    /// view is the one that decides and what is heard may already be old.
    pub(crate) fn heard_place(&mut self, gesture: bool) {
        self.pane.tell_place();
        let Some(state) = &self.pane.window else { return };
        let size = state.window.inner_size();
        // Filling a screen is not a rectangle the view asked for.
        let filling = state.window.fullscreen().is_some();
        if gesture || filling || self.request.is_held() || size.width == 0 || size.height == 0 {
            return;
        }
        let size = size.to_logical::<f32>(state.window.scale_factor());
        let size = Size::new(size.width, size.height);
        // Where the system does not say where a window is, its size is all there is to hear.
        let now = match self.pane.place() {
            Some((rect, _)) => rect,
            None if state.window.is_minimized() == Some(true) => return,
            None => Rect { origin: self.known.origin, size },
        };
        if !same_place(now, self.known) {
            self.known = now;
            self.request.moved(now);
        }
    }

    /// The system asked to close the window; its view answers by not asking for it any more.
    pub(crate) fn close(&self) {
        self.request.close();
    }
}

fn level(held: bool) -> WindowLevel {
    if held { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal }
}

impl App {
    /// The window winit calls `id`.
    pub(crate) fn pane_mut(&mut self, id: WindowId) -> Option<&mut Pane> {
        self.panes_mut().find(|pane| pane.is(id))
    }

    pub(crate) fn panes_mut(&mut self) -> impl Iterator<Item = &mut Pane> {
        std::iter::once(&mut self.main).chain(self.children.iter_mut().map(|child| &mut child.pane))
    }

    pub(crate) fn panes(&self) -> impl Iterator<Item = &Pane> {
        std::iter::once(&self.main).chain(self.children.iter().map(|child| &child.pane))
    }

    /// The window a pointer drag started in, which keeps hearing the pointer and the keyboard
    /// wherever they are until the button is up.
    pub(crate) fn dragging_pane(&mut self) -> Option<&mut Pane> {
        self.panes_mut().find(|pane| pane.ui.is_dragging())
    }

    /// What the keyboard did in the window `id`. Escape gives up a drag whichever window the
    /// keyboard went to meanwhile.
    pub(crate) fn hear_key(&mut self, id: WindowId, event: Event) {
        let clock = self.clock();
        let dragging = self.dragging_pane().map(|pane| pane.key);
        let to = self.panes_mut().find(|pane| match dragging {
            Some(key) => pane.key == key,
            None => pane.is(id),
        });
        if let Some(pane) = to {
            pane.dispatch(event, clock);
        }
    }

    /// Tells the views which screens there are, the main one first, with their names, and keeps
    /// the monitor of each for the windows that fill one.
    pub(crate) fn tell_screens(&mut self, event_loop: &ActiveEventLoop) {
        let main = event_loop.primary_monitor();
        // Wayland names no main screen and lists them in no order: by place, they keep one.
        let mut others: Vec<MonitorHandle> =
            event_loop.available_monitors().filter(|monitor| Some(monitor) != main.as_ref()).collect();
        others.sort_by_key(|monitor| (monitor.position().x, monitor.position().y));
        let monitors: Vec<MonitorHandle> = main.iter().cloned().chain(others).collect();
        let screens = monitors.iter().enumerate().map(|(at, monitor)| {
            let (position, size, scale) = (monitor.position(), monitor.size(), monitor.scale_factor());
            let rect = if cfg!(target_os = "macos") {
                let (at, size) = (position.to_logical::<f32>(scale), size.to_logical::<f32>(scale));
                Rect::new(at.x, at.y, size.width, size.height)
            } else {
                Rect::new(position.x as f32, position.y as f32, size.width as f32, size.height as f32)
            };
            let name = screen_name(monitor).unwrap_or_default();
            ScreenInfo::new(name, rect, (size.width, size.height), scale as f32, at == 0 && main.is_some())
        });
        let windows = self.main.ui.windows();
        windows.set_screen_info(screens.collect());
        self.monitors = windows.screen_info().into_iter().map(|screen| screen.id).zip(monitors).collect();
        self.tell_screen_of_windows();
    }

    /// Tells the views which screen each window is on, as the system says: on Wayland, which
    /// tells no place, it is the only way to know (the screen the window's surface entered).
    pub(crate) fn tell_screen_of_windows(&self) {
        let windows = self.main.ui.windows();
        for pane in self.panes() {
            let Some(state) = &pane.window else { continue };
            let current = state.window.current_monitor();
            let id = current.and_then(|monitor| self.monitors.iter().find(|(_, m)| *m == monitor));
            windows.set_screen_of(pane.key, id.map(|(id, _)| id.clone()));
        }
    }

    /// Opens the windows the views ask for, moves those that changed and closes the ones no view
    /// asks for any more. A window can ask for others of its own.
    pub(crate) fn sync_children(&mut self, event_loop: &ActiveEventLoop) {
        if self.in_tray || self.main.window.is_none() {
            return;
        }
        let mut wanted = self.main.ui.child_windows().to_vec();
        if wanted.is_empty() && self.children.is_empty() {
            return;
        }
        let mut at = 0;
        while let Some(key) = wanted.get(at).map(|request| request.key) {
            if let Some(child) = self.children.iter().find(|child| child.pane.key == key) {
                wanted.extend(child.pane.ui.child_windows().iter().cloned());
            }
            at += 1;
        }
        let windows = self.main.ui.windows();
        self.children.retain(|child| {
            let asked = wanted.iter().any(|request| request.key == child.pane.key);
            if !asked {
                windows.forget(child.pane.key);
            }
            asked
        });
        for request in wanted {
            if let Some(child) = self.children.iter_mut().find(|child| child.pane.key == request.key) {
                child.follow(request, &self.monitors);
            } else if windows.supported()
                && let Err(e) = self.open_child(event_loop, request)
            {
                tracing::error!(error = %e, "could not open another window; the app stays in one");
                windows.set_supported(false);
            }
        }
    }

    fn open_child(
        &mut self,
        event_loop: &ActiveEventLoop,
        request: WindowRequest,
    ) -> Result<(), PlatformError> {
        let started = std::time::Instant::now();
        let wayland = self.on_wayland();
        let rect = request.rect();
        let mut attributes = Window::default_attributes()
            .with_visible(false)
            .with_active(!request.is_held())
            .with_title(request.title())
            .with_inner_size(LogicalSize::new(rect.width(), rect.height()))
            // The view moves and resizes it. On Wayland only the system can.
            .with_decorations(wayland)
            .with_resizable(wayland)
            .with_window_level(level(request.is_held()));
        if !wayland {
            attributes = attributes.with_position(desktop(rect.origin));
        }
        if let Some(id) = request.full_screen()
            && let Some((_, monitor)) = self.monitors.iter().find(|(screen, _)| screen == id)
        {
            attributes = attributes.with_fullscreen(Some(Fullscreen::Borderless(Some(monitor.clone()))));
        }
        if let Some(min) = request.min_size() {
            attributes = attributes.with_min_inner_size(LogicalSize::new(min.width, min.height));
        }
        if let Some(id) = &self.app_id {
            attributes = with_app_id(attributes, id);
        }
        attributes = attributes.with_window_icon(self.window_icon());
        let window =
            Arc::new(event_loop.create_window(attributes).map_err(|e| PlatformError::Window(e.to_string()))?);
        let mut pane = Pane::new(request.key, self.main.ui.for_window(&request));
        let wake = self.proxy.clone();
        pane.ui.set_remote_waker(move || {
            let _ = wake.send_event(UserEvent::Wake);
        });
        let adapter =
            accesskit_winit::Adapter::with_event_loop_proxy(event_loop, &window, self.proxy.clone());
        pane.access = Some(Access { adapter, active: false, last: None });
        let state = pane.init_gpu(&self.display, window.clone(), self.main.window.as_ref(), None)?;
        pane.window = Some(state);
        // Creating a window may put it elsewhere than where it was asked to be.
        if !wayland && window.fullscreen().is_none() {
            window.set_outer_position(desktop(rect.origin));
        }
        pane.tell_place();
        pane.ui.windows().raised(pane.key);
        let clock = self.clock();
        if cfg!(target_os = "macos") {
            pane.redraw(clock, self.started, &self.display, self.main.window.as_ref(), None);
        }
        window.set_visible(true);
        if !request.is_held() {
            window.focus_window();
        }
        window.request_redraw();
        tracing::info!(title = request.title(), took = ?started.elapsed(), "another window opened");
        let filling = window.fullscreen().is_some();
        self.children.push(Child { pane, request, known: rect, filling });
        Ok(())
    }

    /// The main window went behind the icon or came back, and the others go with it.
    pub(crate) fn show_children(&self, visible: bool) {
        for pane in self.panes().filter(|pane| pane.key != WindowKey::MAIN) {
            if let Some(state) = &pane.window {
                state.window.set_visible(visible);
            }
        }
    }

    /// A frame of another window than the main one.
    pub(crate) fn redraw_child(&mut self, id: WindowId) {
        let clock = self.clock();
        if !self.in_tray
            && let Some(child) = self.children.iter_mut().find(|child| child.pane.is(id))
        {
            child.pane.redraw(clock, self.started, &self.display, self.main.window.as_ref(), None);
        }
    }

    /// The system asked to close `id`, which its views can refuse as they can for the main one.
    pub(crate) fn close_child(&mut self, id: WindowId) {
        if let Some(child) = self.children.iter_mut().find(|child| child.pane.is(id)) {
            if child.pane.ui.may_close() {
                child.close();
            }
            child.pane.request_redraw();
        }
    }

    /// The system moved or resized `id`.
    pub(crate) fn heard_place(&mut self, id: WindowId) {
        let gesture = self.dragging_pane().is_some();
        self.tell_screen_of_windows();
        if self.main.is(id) {
            self.main.tell_place();
        } else if let Some(child) = self.children.iter_mut().find(|child| child.pane.is(id)) {
            child.heard_place(gesture);
        }
    }

    /// Brings to the front the window a view called, the main one as any other.
    fn raise_called(&self) {
        let windows = self.main.ui.windows();
        let Some(key) = windows.take_called().filter(|_| !self.in_tray) else { return };
        let called = self.panes().find(|pane| pane.key == key);
        let Some(state) = called.and_then(|pane| pane.window.as_ref()) else { return };
        // Wayland neither tells that a window is minimized nor brings one back.
        if state.window.is_minimized() == Some(true) {
            state.window.set_minimized(false);
        }
        state.window.focus_window();
        state.window.request_redraw();
        windows.raised(key);
    }

    /// Before the loop sleeps: what a view closed or called to the front, where the keyboard went,
    /// and the frames of a minimized main window, which the system does not ask for and the other
    /// windows still need.
    pub(crate) fn settle_children(&mut self, event_loop: &ActiveEventLoop) {
        self.raise_called();
        if self.children.is_empty() && !self.focus_moved {
            return;
        }
        for child in &mut self.children {
            if child.pane.ui.take_close() {
                child.close();
            }
        }
        self.settle_focus();
        let minimized =
            self.main.window.as_ref().is_some_and(|state| state.window.is_minimized() == Some(true));
        if minimized && self.main.ui.needs_redraw() {
            let clock = self.clock();
            self.main.ui.set_time(clock);
            self.main.ui.update();
            self.sync_children(event_loop);
        }
    }

    /// A window lost the keyboard while a pointer drag went on. Once it is known where the
    /// keyboard went, the drag goes on if that was another window of the app and is over if not.
    pub(crate) fn settle_focus(&mut self) {
        if !self.focus_moved {
            return;
        }
        let ours = self.panes().any(|pane| pane.window.as_ref().is_some_and(|s| s.window.has_focus()));
        let clock = self.clock();
        let dragging = self.dragging_pane().is_some();
        if dragging && ours {
            return;
        }
        self.focus_moved = false;
        for pane in self.panes_mut() {
            if pane.window.as_ref().is_some_and(|state| !state.window.has_focus()) {
                pane.dispatch(Event::FocusLost, clock);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_is_named_by_the_system_screen_of_the_same_number() {
        let screens = || {
            vec![
                (Some(1), "Built-in Retina Display".to_owned()),
                (None, "?".to_owned()),
                (Some(7), "LG FULL HD".to_owned()),
            ]
        };
        assert_eq!(named(7, screens()).as_deref(), Some("LG FULL HD"));
        assert_eq!(named(9, screens()), None, "a number the system does not list keeps winit's name");
        assert_eq!(named(3, vec![(Some(3), " ".to_owned())]), None, "nor does an empty name");
    }

    #[test]
    fn rounding_to_pixels_is_not_a_move() {
        let asked = Rect::new(100.0, 50.0, 300.0, 200.0);
        assert!(same_place(asked, Rect::new(100.5, 49.5, 300.4, 200.0)));
        assert!(!same_place(asked, Rect::new(103.0, 50.0, 300.0, 200.0)));
        assert!(!same_place(asked, Rect::new(100.0, 50.0, 300.0, 240.0)));
    }
}
