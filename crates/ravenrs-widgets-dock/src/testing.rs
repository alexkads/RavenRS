//! [`DockDriver`]: what a test does to a `DockArea` as a person does it with the keys or a drag, by
//! the panels' ids, never by pixels or by reading the layout.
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

use ravenrs_core::{Key, Modifiers};
use ravenrs_e2e::{E2e, E2eResult, ErrorCode, Query};

/// The most there is between two tabs that are next to each other.
const NEIGHBORS: f32 = 8.0;

/// Floats and docks the panels of a `DockArea` in an [`E2e`] session.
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

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl<'a> DockDriver<'a> {
    /// Drives the dock area on the screen.
    pub fn new(e2e: &'a mut E2e) -> Self {
        Self { e2e }
    }

    /// Lifts the panel out of its group to float, with its tab's key, and checks it floats. A
    /// panel of an area that does not float fails with `E2E_EXPECTATION`.
    pub fn float(&mut self, panel: &str) -> E2eResult {
        self.e2e.by_test_id(format!("panel:{panel}")).click()?;
        self.e2e.press_with(Key::Character("f".into()), float_keys());
        if self.e2e.by_test_id(format!("floating:{panel}")).count()? == 1 {
            return Ok(());
        }
        Err(self
            .e2e
            .failure(ErrorCode::Expectation, format!("#panel:{panel}: it did not float"))
            .hint("the area floats panels only when it is floatable"))
    }

    /// Docks a floating panel back where it came from, with its bar's key, and checks its tab
    /// is back.
    pub fn dock_back(&mut self, panel: &str) -> E2eResult {
        self.e2e.by_test_id(format!("floating-move:{panel}")).click()?;
        self.e2e.press_with(Key::Character("f".into()), float_keys());
        if self.e2e.by_test_id(format!("floating:{panel}")).count()? == 0 {
            return Ok(());
        }
        Err(self.e2e.failure(ErrorCode::Expectation, format!("#floating:{panel}: it is still floating")))
    }

    /// Drags a panel onto the tab of another, and checks they are in the same strip. One alone in
    /// its window has no tab, so its bar is used. A panel that goes nowhere, or that the app
    /// refuses, fails with `E2E_EXPECTATION`.
    pub fn join(&mut self, panel: &str, beside: &str) -> E2eResult {
        let (from, onto) = (self.handle(panel)?, self.handle(beside)?);
        self.e2e.locate(from).drag_to(&onto)?;
        // Neighbors in one strip: two tabs on the same line, one starting where the other ends.
        let tab = |id: &str| Query::test_id(format!("panel:{id}"));
        let joined = match (self.e2e.find(&tab(panel)), self.e2e.find(&tab(beside))) {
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
            .e2e
            .failure(ErrorCode::Expectation, format!("#panel:{panel}: it did not join #panel:{beside}"))
            .hint("the app can refuse it in on_change, and a document and a tool stay apart unless the area has free_placement"))
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose(part = "part1"))]
impl DockDriver<'_> {
    /// What a person takes to move the panel: its tab, or the bar of a window it is alone in.
    fn handle(&mut self, panel: &str) -> E2eResult<Query> {
        let bar = Query::test_id(format!("floating-move:{panel}"));
        let tab = Query::test_id(format!("panel:{panel}"));
        Ok(if self.e2e.count(&tab)? == 0 && self.e2e.count(&bar)? == 1 { bar } else { tab })
    }
}
