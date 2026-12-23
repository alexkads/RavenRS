//! Checks of the whole screen: that nothing spoils its layout, and that it comes to rest.

use ravenrs_widgets_base::LayoutIssue;

use crate::{E2e, E2eResult, ErrorCode};

/// How far [`E2e::expect_still`] moves the clock between looks, in seconds.
const LOOK: f64 = 0.5;
/// How many looks it takes at a screen that keeps moving.
const LOOKS: u32 = 4;

impl E2e {
    /// Checks that nothing on the screen spoils its layout, as
    /// [`Ui::layout_audit`](ravenrs_widgets_base::Ui::layout_audit) looks at it: no part with no
    /// size costs its stack's spacing, and what is made to fill its place gets to the end of it. It
    /// fails with everything found: where, what and how many pixels.
    ///
    /// ```
    /// use ravenrs_e2e::{E2e, E2eResult};
    /// use ravenrs_style::Theme;
    /// use ravenrs_widgets::{Button, Text, VStack};
    ///
    /// # fn main() -> E2eResult {
    /// let page = VStack::new((Text::new("Plugins"), Button::new("Reload")));
    /// let mut e2e = E2e::new(page, Theme::raven_dark());
    /// e2e.expect_layout()?;
    /// e2e.expect_still()
    /// # }
    /// ```
    ///
    /// Parts still sliding to their place count too, when the clock has just moved: nothing slides
    /// before [`Self::advance`]. For movement over time there is [`Self::expect_still`].
    pub fn expect_layout(&mut self) -> E2eResult {
        let audit = self.ui_mut().layout_audit();
        let Some(first) = audit.findings().first() else { return Ok(()) };
        Err(self.failure(ErrorCode::Expectation, audit.to_string()).hint(fix(first.issue())))
    }

    /// Checks that the screen comes to rest with nothing done to it: it moves the clock until no
    /// animation runs, for 2 s at most, and fails with the parts still sliding when one goes on.
    /// Drawing that never ends on purpose, as in a progress ring that turns, is not movement.
    pub fn expect_still(&mut self) -> E2eResult {
        for _ in 0..LOOKS {
            self.advance(LOOK);
            if !self.ui_mut().is_animating() {
                return Ok(());
            }
        }
        let mut message =
            format!("the screen still moves after {} s with nothing done to it", LOOK * f64::from(LOOKS));
        for finding in self.ui_mut().layout_audit().findings() {
            if finding.issue() == LayoutIssue::StillMoving {
                message.push_str(&format!("\n{finding}"));
            }
        }
        Err(self
            .failure(ErrorCode::Expectation, message)
            .hint("look for a value that never gets to its target, or a layout that changes at every build"))
    }
}

/// How to fix what a finding is about.
fn fix(issue: LayoutIssue) -> &'static str {
    match issue {
        LayoutIssue::EmptyInFlow => {
            "leave the whole part out when it has nothing to show, with `None` or `Nothing` in its place"
        }
        LayoutIssue::RoomLeft => {
            "give `.grow(1.0)` to each stack around the part, or a height to the part when it should not fill"
        }
        LayoutIssue::StillMoving => "put the part in its place on the first frame, not a moment later",
        _ => "see what `LayoutIssue` says of it",
    }
}
