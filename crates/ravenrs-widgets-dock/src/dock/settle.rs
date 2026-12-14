//! The panels going to their places after a change: each part starts where it was and takes its
//! new box in a moment. What the pointer hits is always the new arrangement.

use std::collections::HashMap;
use std::rc::Rc;

use ravenrs_animation::{Easing, Transition};
use ravenrs_core::Rect;

use super::area::Frames;
use super::drag::WindowBox;
use super::geometry::GroupPlace;
use crate::context::BuildCx;

/// How long a panel takes to get to its place, in seconds.
const SECONDS: f32 = 0.2;

/// What was in the hand, and where it was last shown, relative to the area.
#[derive(Clone, Debug)]
pub(super) struct Look {
    pub panels: Vec<String>,
    pub title: String,
    pub rect: Rect,
}

/// Where things were before the last change.
#[derive(Clone, Debug, Default)]
pub(super) struct Settle {
    /// Counts the changes, and is what the animation follows.
    epoch: u32,
    from: Rc<HashMap<String, Rect>>,
    look: Option<Look>,
    /// Where the empty box of what was in the hand goes back to.
    back: Option<Rect>,
}

/// Remembers where everything is, just before a change.
pub(super) fn start(frames: &Frames) {
    let mut from = HashMap::new();
    if let Some(shown) = &*frames.shown.borrow() {
        for group in &shown.area.groups {
            from.extend(group.panels.iter().map(|id| (id.clone(), group.rect)));
        }
        for (window, all) in shown.boxes.iter().zip(&shown.windows) {
            from.extend(all.groups.iter().flat_map(|g| &g.panels).map(|id| (id.clone(), window.rect)));
        }
    }
    let look = frames.look.borrow_mut().take();
    if let Some(look) = &look {
        from.extend(look.panels.iter().map(|id| (id.clone(), look.rect)));
    }
    let mut settle = frames.settle.borrow_mut();
    *settle = Settle { epoch: settle.epoch.wrapping_add(1) & 0xffff, from: Rc::new(from), look, back: None };
}

/// Sends what was in the hand back to `to`, after a drag that changed nothing.
pub(super) fn back(frames: &Frames, to: Rect, window: bool) {
    start(frames);
    let mut settle = frames.settle.borrow_mut();
    if window {
        settle.look = None;
    } else {
        settle.back = Some(to);
    }
}

/// How far the parts are on their way in this build.
pub(super) struct Settling {
    t: f32,
    was: Settle,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Settling {
    /// Call it in every build, in the same order.
    pub(super) fn now(cx: &mut BuildCx<'_>, frames: &Frames) -> Self {
        let was = frames.settle.borrow().clone();
        let epoch = was.epoch as f32;
        let at = cx.animated(epoch, Transition::tween(SECONDS, Easing::EaseOut));
        let t = (1.0 - (epoch - at)).clamp(0.0, 1.0);
        if t >= 1.0 {
            let mut settle = frames.settle.borrow_mut();
            (settle.look, settle.back) = (None, None);
        }
        Self { t, was }
    }

    pub(super) fn done(&self) -> bool {
        self.t >= 1.0
    }

    /// Where a group of the area shows now.
    pub(super) fn group(&self, group: &GroupPlace) -> Rect {
        // With the panels that came, a group starts from where those that stayed were.
        let held = |id: &&String| self.was.look.as_ref().is_some_and(|look| look.panels.contains(id));
        let stayed = group.panels.iter().find(|id| !held(id)).or_else(|| group.panels.first());
        self.between(stayed, group.rect)
    }

    /// Where a window over the area shows now.
    pub(super) fn window(&self, window: &WindowBox) -> Rect {
        self.between(Some(&window.front), window.rect)
    }

    fn between(&self, id: Option<&String>, to: Rect) -> Rect {
        if self.done() {
            return to;
        }
        let from = id.and_then(|id| self.was.from.get(id)).copied().unwrap_or(to);
        blend(from, to, self.t)
    }

    /// The empty box that goes from the hand to a group which already had panels, or back to where
    /// it came from, with how strongly it shows.
    pub(super) fn flying<'a>(&self, groups: impl Iterator<Item = &'a GroupPlace>) -> Option<(Look, f32)> {
        let look = self.was.look.as_ref().filter(|_| !self.done())?;
        let to = match self.was.back {
            Some(to) => to,
            None => {
                let held = |id: &String| look.panels.contains(id);
                let mut groups = groups;
                groups.find(|g| g.panels.iter().any(held) && !g.panels.iter().all(held))?.rect
            }
        };
        Some((Look { rect: blend(look.rect, to, self.t), ..look.clone() }, 1.0 - self.t))
    }
}

fn blend(from: Rect, to: Rect, t: f32) -> Rect {
    let mix = |a: f32, b: f32| a + (b - a) * t;
    Rect::new(
        mix(from.x(), to.x()),
        mix(from.y(), to.y()),
        mix(from.width(), to.width()),
        mix(from.height(), to.height()),
    )
}
