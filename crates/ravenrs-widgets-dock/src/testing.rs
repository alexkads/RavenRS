//! [`DockDriver`]: what a test does to a `DockArea` as a person does it with the keys, a menu or a
//! drag, by the panels' ids, never by pixels or by reading the layout.
//!
//! It only uses `ravenrs-e2e`'s public locators and actions on the ids the area gives a test:
//! `panel:<id>` on each tab, `rail:<id>` on the tab of a hidden panel, `floating:<id>` on a floating
//! panel and `floating-move:<id>` on its bar.
//!
//! ```no_run
//! use ravenrs_e2e::E2e;
//! use ravenrs_widgets_dock::testing::DockDriver;
//! # fn run(e2e: &mut E2e) -> ravenrs_e2e::E2eResult {
//! let mut dock = DockDriver::new(e2e);
//! dock.float("output")?;
//! dock.dock_back("output")?;
//! dock.join("output", "editor")?;
//! # Ok(()) }
//! ```
//!
//! In a session with screens a panel also goes to a window of its own, which the test takes the
//! session into by its title:
//!
//! ```no_run
//! use ravenrs_core::{Point, Rect};
//! use ravenrs_e2e::E2e;
//! use ravenrs_widgets_dock::testing::DockDriver;
//! # fn run(app: E2e) -> ravenrs_e2e::E2eResult {
//! let screens = [Rect::new(0.0, 0.0, 1440.0, 900.0), Rect::new(1440.0, 0.0, 1920.0, 1080.0)];
//! let mut e2e = app.with_desktop(screens, Point::new(40.0, 40.0));
//! DockDriver::new(&mut e2e).open_in_window("output")?;
//! e2e.window("Output")?.by_test_id("clear").click()?;
//! DockDriver::new(&mut e2e).move_to_screen("output", 1)?;
//! DockDriver::new(&mut e2e).dock_back("output")?;
//! # Ok(()) }
//! ```

use ravenrs_core::{Key, Modifiers, Point, Rect, Role};
use ravenrs_e2e::{E2e, E2eError, E2eResult, ErrorCode, Query, WindowInfo};

use crate::{Labels, WindowKey};

/// The most there is between two tabs that are next to each other.
const NEIGHBORS: f32 = 8.0;
/// How far from one another the points are where a panel may be let go on a screen.
const SPOT_STEP: f32 = 40.0;
/// What to check when the menu of a panel has no item that opens it in a window.
const NO_ITEM: &str = "the area must be floatable, and the panel in the window of the app; the item is \
                       looked for by the library's words, in English and Portuguese";

/// Floats and docks the panels of a `DockArea`, and opens them in windows, in an [`E2e`] session.
pub struct DockDriver<'a> {
    e2e: &'a mut E2e,
}

impl std::fmt::Debug for DockDriver<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DockDriver").finish_non_exhaustive()
    }
}

/// The key that floats a panel or docks it back: Ctrl+Alt+F, or Cmd+Alt+F with Apple's keys.
fn float_keys() -> Modifiers {
    let apple = crate::apple_keys();
    Modifiers { meta: apple, ctrl: !apple, alt: true, ..Modifiers::default() }
}

/// The tab of a panel.
fn tab_of(panel: &str) -> Query {
    Query::test_id(format!("panel:{panel}"))
}

/// The window a panel floats in, over the area or one of the system, when it is the one that shows.
fn window_of(panel: &str) -> Query {
    Query::test_id(format!("floating:{panel}"))
}

/// The bar of that window.
fn bar_of(panel: &str) -> Query {
    Query::test_id(format!("floating-move:{panel}"))
}

/// What the app says now in the window the session is in, such as why it refuses a change.
fn said(e2e: &E2e) -> Vec<String> {
    let shown = e2e.tree().nodes.iter().filter(|node| node.role == Role::Status && node.bounds.width() > 0.0);
    shown.filter_map(|node| node.name.clone()).collect()
}

/// Takes `step`, and returns what the app says because of it, if anything.
fn heard(e2e: &mut E2e, step: impl FnOnce(&mut E2e) -> E2eResult) -> E2eResult<Option<String>> {
    let before = said(e2e);
    step(e2e)?;
    Ok(said(e2e).into_iter().find(|words| !before.contains(words)))
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl<'a> DockDriver<'a> {
    /// Drives the dock area on the screen.
    pub fn new(e2e: &'a mut E2e) -> Self {
        Self { e2e }
    }

    /// Lifts the panel out of its group to float, with its tab's key, and checks it floats. A
    /// panel of an area that does not float fails with `E2E_EXPECTATION`.
    pub fn float(&mut self, panel: &str) -> E2eResult {
        self.e2e.locate(tab_of(panel)).click()?;
        self.e2e.press_with(Key::Character("f".into()), float_keys());
        if self.e2e.count(&window_of(panel))? == 1 {
            return Ok(());
        }
        Err(self
            .fail(format!("#panel:{panel}: it did not float"))
            .hint("the area floats panels only when it is floatable"))
    }

    /// Docks a floating panel back where it came from, with its bar's key, and checks its tab
    /// is back. One in a window of its own is taken there, and that window closes.
    pub fn dock_back(&mut self, panel: &str) -> E2eResult {
        let bar = bar_of(panel);
        let window = if self.e2e.count(&bar)? == 0 { self.window_with(&bar)? } else { None };
        let reason = self.step_in(window.as_ref(), |e2e| {
            e2e.locate(bar).click()?;
            e2e.press_with(Key::Character("f".into()), float_keys());
            Ok(())
        })?;
        let stays = if self.window_with(&window_of(panel))?.is_some() {
            "it is still in its own window"
        } else if self.e2e.count(&window_of(panel))? > 0 {
            "it is still floating"
        } else {
            return Ok(());
        };
        Err(self.refused(format!("#floating:{panel}: {stays}"), reason))
    }

    /// Opens the panel in a window of the system, with the item of its tab's menu, and checks it is
    /// there. The session needs screens, which [`E2e::with_desktop`] gives it. An area that does not
    /// float, and a change the app refuses, fail with `E2E_EXPECTATION` and say why.
    ///
    /// The item is found by its words, those of the library in English or in Portuguese. A panel
    /// that floats alone has no tab: [`Self::move_to_screen`] takes it by its bar.
    pub fn open_in_window(&mut self, panel: &str) -> E2eResult {
        self.screens(panel)?;
        let words = [Labels::default().dock_open_window, Labels::pt_br().dock_open_window];
        let reason = self.step_in(None, |e2e| {
            // Not by `show_menu`: a click gives this window the keyboard, which Escape needs.
            e2e.locate(tab_of(panel)).right_click()?;
            let mut items = words.iter().map(|words| Query::test_id(format!("item:{words}")));
            let Some(item) = items.find(|item| e2e.count(item).is_ok_and(|found| found == 1)) else {
                let what = format!("#panel:{panel}: its menu does not open it in a window");
                let missing = e2e.failure(ErrorCode::Expectation, what).hint(NO_ITEM);
                e2e.press(Key::Escape);
                return Err(missing);
            };
            e2e.locate(item).click()
        })?;
        if self.window_with(&window_of(panel))?.is_some() {
            return Ok(());
        }
        Err(self.unopened(panel, reason))
    }

    /// Drags the panel to a screen of the session, counted from 0, which is the main one, and checks
    /// its window is there. It is taken wherever it is: by its tab, or by the bar of a window it is
    /// alone in, which goes whole. It is let go where no window of the app is, near the middle.
    ///
    /// A screen that is not there or has no room left, and a change the app refuses, fail with
    /// `E2E_EXPECTATION` and say why.
    pub fn move_to_screen(&mut self, panel: &str, screen: usize) -> E2eResult {
        let screens = self.screens(panel)?;
        let Some(to) = screens.get(screen) else {
            let has = screens.len();
            let what = format!("there is no screen {screen}; the desktop has {has}, counted from 0");
            return Err(self.fail(format!("#panel:{panel}: {what}")));
        };
        let (handle, window) = self.whereabouts(panel)?;
        let here = self.e2e.ui_mut().windows().current();
        // A window taken by its bar goes along, so it is not in the way.
        let carried = (handle == bar_of(panel)).then(|| window.as_ref().map_or(here, |window| window.key));
        let Some(at) = self.free_spot(*to, carried) else {
            let what = format!("no free spot on screen {screen}: windows of the app cover it");
            return Err(self.fail(format!("#panel:{panel}: {what}")));
        };
        let reason = self.step_in(window.as_ref(), |e2e| e2e.locate(handle).drag_to_desktop(at))?;
        let Some(now) = self.window_with(&window_of(panel))? else {
            return Err(self.unopened(panel, reason));
        };
        if to.contains(now.rect.center()) {
            return Ok(());
        }
        let (x, y) = (now.rect.x(), now.rect.y());
        let what = format!("it did not go to screen {screen}; its window is at {x:.0},{y:.0}");
        Err(self.refused(format!("#panel:{panel}: {what}"), reason))
    }

    /// Drags a panel onto the tab of another, and checks they are in the same strip. One alone in
    /// its window has no tab, so its bar is used. A panel that goes nowhere, or that the app
    /// refuses, fails with `E2E_EXPECTATION`.
    pub fn join(&mut self, panel: &str, beside: &str) -> E2eResult {
        let (from, onto) = (self.handle(panel)?, self.handle(beside)?);
        self.e2e.locate(from).drag_to(&onto)?;
        // Neighbors in one strip: two tabs on the same line, one starting where the other ends.
        let joined = match (self.e2e.find(&tab_of(panel)), self.e2e.find(&tab_of(beside))) {
            (Ok(moved), Ok(to)) => {
                let (moved, to) = (moved.bounds, to.bounds);
                let gap = (moved.x() - to.max_x()).max(to.x() - moved.max_x());
                (moved.y() - to.y()).abs() < 1.0 && (-1.0..NEIGHBORS).contains(&gap)
            }
            _ => false,
        };
        if joined {
            return Ok(());
        }
        Err(self
            .fail(format!("#panel:{panel}: it did not join #panel:{beside}"))
            .hint("the app can refuse it in on_change, and a document and a tool stay apart unless the area has free_placement"))
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose(part = "part1"))]
impl DockDriver<'_> {
    /// What a person takes to move the panel: its tab, or the bar of a window it is alone in.
    fn handle(&mut self, panel: &str) -> E2eResult<Query> {
        let (tab, bar) = (tab_of(panel), bar_of(panel));
        Ok(if self.e2e.count(&tab)? == 0 && self.e2e.count(&bar)? == 1 { bar } else { tab })
    }

    /// The same, wherever the panel is, with its window when that is not the one the session is in.
    fn whereabouts(&mut self, panel: &str) -> E2eResult<(Query, Option<WindowInfo>)> {
        let here = self.handle(panel)?;
        if self.e2e.count(&here)? > 0 {
            return Ok((here, None));
        }
        for handle in [tab_of(panel), bar_of(panel)] {
            if let Some(window) = self.window_with(&handle)? {
                return Ok((handle, Some(window)));
            }
        }
        Ok((here, None))
    }

    /// The window that shows what `query` finds, besides the app's.
    fn window_with(&mut self, query: &Query) -> E2eResult<Option<WindowInfo>> {
        let mut unclear = None;
        for window in self.e2e.windows() {
            match self.e2e.window(&window.title) {
                Ok(there) if there.count(query)? > 0 => return Ok(Some(window)),
                Ok(_) => {}
                // Two with the same title: it may be in one of them, unless it is in another.
                Err(error) => unclear = Some(error),
            }
        }
        unclear.map_or(Ok(None), Err)
    }

    /// Takes `step` in `window`, or where the session is, and returns what the app says there
    /// because of it.
    fn step_in(
        &mut self,
        window: Option<&WindowInfo>,
        step: impl FnOnce(&mut E2e) -> E2eResult,
    ) -> E2eResult<Option<String>> {
        match window {
            Some(window) => {
                let mut there = self.e2e.window(&window.title)?;
                heard(&mut there, step)
            }
            None => heard(self.e2e, step),
        }
    }

    /// The screens of the session, which a panel needs to open in a window.
    fn screens(&mut self, panel: &str) -> E2eResult<Vec<Rect>> {
        let windows = self.e2e.ui_mut().windows();
        if windows.supported() {
            return Ok(windows.screens());
        }
        let what = format!("#panel:{panel}: it cannot open in a window: the session has one window only");
        Err(self.fail(what).hint("give it screens with `E2e::with_desktop`"))
    }

    /// The point of `screen` nearest to its middle with no window of the app under it, not counting
    /// the one `carried` names.
    fn free_spot(&mut self, screen: Rect, carried: Option<WindowKey>) -> Option<Point> {
        let windows = self.e2e.ui_mut().windows();
        let open = self.e2e.windows().into_iter().map(|window| window.key);
        let open = open.filter(|window| Some(*window) != carried).chain([WindowKey::MAIN]);
        let places: Vec<_> = open.filter_map(|window| windows.place_of(window)).collect();
        let middle = screen.center();
        let steps = |room: f32| {
            let most = (room / 2.0 / SPOT_STEP) as i32;
            (-most..=most).map(|step| step as f32 * SPOT_STEP)
        };
        // Each one as far as it is from the middle.
        let spots = steps(screen.height()).flat_map(|y| steps(screen.width()).map(move |x| Point::new(x, y)));
        let free = spots.filter(|away| {
            let at = middle + *away;
            screen.contains(at) && !places.iter().any(|place| place.contains(at))
        });
        free.min_by(|a, b| a.x.hypot(a.y).total_cmp(&b.x.hypot(b.y))).map(|away| middle + away)
    }

    fn fail(&self, what: String) -> E2eError {
        self.e2e.failure(ErrorCode::Expectation, what)
    }

    /// A change that did not happen, with the reason the app gave, if it gave one.
    fn refused(&self, what: String, reason: Option<String>) -> E2eError {
        let Some(reason) = reason else { return self.fail(what) };
        self.fail(format!("{what}; the app says {reason:?}")).hint("the app refuses it in `on_change`")
    }

    /// The panel has no window of its own: the app refused it, or the area does not float.
    fn unopened(&self, panel: &str, reason: Option<String>) -> E2eError {
        let floats = reason.is_some();
        let failure = self.refused(format!("#panel:{panel}: it did not open in a window"), reason);
        if floats { failure } else { failure.hint("the area floats panels only when it is floatable") }
    }
}
