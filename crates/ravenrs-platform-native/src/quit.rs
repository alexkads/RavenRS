//! macOS asking the app to quit: Cmd+Q, Quit in the app's menu or in the Dock, and the end of the
//! session. It goes through the views that hold a window, as the close button does.

use std::cell::Cell;

use ravenrs_macos_quit::Reply;
use ravenrs_widgets::WindowKey;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};

use crate::pane::Pane;
use crate::{App, Driving, UserEvent};

thread_local! {
    /// The app is inside an event, and hears the next one only after it.
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

/// The app is inside an event until this is dropped.
pub(crate) struct Busy(bool);

impl Busy {
    pub(crate) fn new() -> Self {
        Self(BUSY.replace(true))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.set(self.0);
    }
}

/// Turns the system's question into a [`UserEvent::Quit`].
pub(crate) fn listen(proxy: EventLoopProxy<UserEvent>) {
    let heard = ravenrs_macos_quit::listen(move || {
        match proxy.send_event(UserEvent::Quit) {
            // The loop is gone, and with it whoever could hold the app.
            Err(_) => Reply::Quit,
            // Waiting here would be waiting for an event that comes only after this one.
            Ok(()) if BUSY.get() => Reply::Stay,
            Ok(()) => Reply::Later,
        }
    });
    if let Err(e) = heard {
        tracing::warn!(error = %e, "quitting from the system will not ask the views first");
    }
}

/// The windows whose views hold them. Every one is asked, even after one says no, so each can
/// raise its own question.
fn held<'a>(panes: impl Iterator<Item = &'a Pane>) -> Vec<WindowKey> {
    panes.filter(|pane| !pane.ui.may_close()).map(|pane| pane.key).collect()
}

impl App {
    /// The system asked the app to quit.
    pub(crate) fn asked_to_quit(&mut self, event_loop: &ActiveEventLoop) {
        if self.driving == Driving::Driven {
            if let Some(driver) = &mut self.driver {
                driver.window_closed();
            }
            return quit(event_loop);
        }
        let held = held(self.panes());
        if held.is_empty() {
            return quit(event_loop);
        }
        ravenrs_macos_quit::reply(false);
        self.quitting = true;
        // The questions must be seen, wherever their windows were.
        if self.in_tray || held.contains(&WindowKey::MAIN) {
            self.open_window(event_loop);
        }
        for pane in self.panes().filter(|pane| pane.key != WindowKey::MAIN && held.contains(&pane.key)) {
            if let Some(state) = &pane.window {
                state.window.set_minimized(false);
                state.window.focus_window();
                state.window.request_redraw();
            }
        }
    }
}

/// Ends the app: through the system when it waits for the answer, so that the end of a session
/// goes on.
fn quit(event_loop: &ActiveEventLoop) {
    if !ravenrs_macos_quit::reply(true) {
        event_loop.exit();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use ravenrs_style::Theme;
    use ravenrs_widgets::{BuildCx, NodeId, Text, Ui, View};

    use super::*;

    /// Answers `may_close` with `answer`, and counts the questions.
    struct Guarded {
        answer: bool,
        asked: Rc<Cell<u32>>,
    }

    impl View for Guarded {
        fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
            let (answer, asked) = (self.answer, self.asked.clone());
            cx.on_close_request(move || {
                asked.set(asked.get() + 1);
                answer
            });
            cx.child(&Text::new("Work"))
        }
    }

    fn pane(view: impl View + 'static) -> Pane {
        let mut ui = Ui::new(view, Theme::default());
        ui.update();
        Pane::new(WindowKey::MAIN, ui)
    }

    #[test]
    fn any_window_holds_the_app_and_all_are_asked() {
        let asked = Rc::new(Cell::new(0));
        let guarded = |answer| Guarded { answer, asked: asked.clone() };
        let panes = [pane(guarded(false)), pane(guarded(true)), pane(guarded(false))];
        assert_eq!(held(panes.iter()).len(), 2);
        assert_eq!(asked.get(), 3);
    }

    #[test]
    fn with_no_view_holding_a_window_the_app_may_quit() {
        let panes = [pane(Text::new("Nothing to lose"))];
        assert_eq!(held(panes.iter()), []);
    }

    #[test]
    fn an_event_inside_another_leaves_the_app_busy_until_the_outer_one_ends() {
        let outer = Busy::new();
        drop(Busy::new());
        assert!(BUSY.get());
        drop(outer);
        assert!(!BUSY.get());
    }
}
