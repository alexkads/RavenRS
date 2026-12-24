//! Looks for what spoils a layout with no error to tell it: a part with no size that still takes
//! its stack's spacing, a grid that ends halfway down its page, a part that slides into place by
//! itself. A finding says where it is with the roles and names of the accessibility tree.

use std::collections::HashMap;
use std::fmt;

use ravenrs_core::{AccessNode, Rect, Role};
use ravenrs_layout::{Axis, Justify};

use super::Ui;
use crate::context::{NodeId, Paint};

/// How far apart two edges that touch may end: the layout rounds each to a whole pixel.
const ROUNDING: f32 = 1.0;

/// How much of a name a finding writes, in characters.
const LONGEST_NAME: usize = 40;

/// What a [`LayoutFinding`] is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum LayoutIssue {
    /// A part with no size stands in a stack, such as a container left with nothing in it. The
    /// stack puts its spacing around it all the same, so what comes next is further away.
    EmptyInFlow,
    /// A part made to fill its place, such as a data grid with no height of its own, ends before
    /// the room it is in does: a stack around it does not grow.
    RoomLeft,
    /// A part is still sliding to its place, as [`Motion::layout`](crate::Motion::layout) moves it.
    StillMoving,
}

/// One thing [`Ui::layout_audit`] found. Printed, it says where, what and how many pixels:
/// `Window > Grid "Data grid" fills its place, but 95 px stay empty under it`.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct LayoutFinding {
    issue: LayoutIssue,
    path: String,
    pixels: f32,
    text: String,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl LayoutFinding {
    /// What is wrong.
    pub fn issue(&self) -> LayoutIssue {
        self.issue
    }

    /// The way to the part in the accessibility tree, from the window in, each node by its role and
    /// name: `Window > Dialog "Branch" > Grid "Data grid"`. For a part the tree says nothing of, it
    /// ends at what is around it.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// What it costs, in logical pixels: the spacing around an empty part, or the room left under
    /// one that should fill it. Zero for a part that is still moving.
    pub fn pixels(&self) -> f32 {
        self.pixels
    }
}

impl fmt::Display for LayoutFinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// What [`Ui::layout_audit`] found in a frame. Printed, it has one finding on each line.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct LayoutAudit {
    findings: Vec<LayoutFinding>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl LayoutAudit {
    /// What was found, in the order of the screen.
    pub fn findings(&self) -> &[LayoutFinding] {
        &self.findings
    }

    /// Whether there is nothing to fix.
    pub fn is_empty(&self) -> bool {
        self.findings.is_empty()
    }
}

impl fmt::Display for LayoutAudit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, finding) in self.findings.iter().enumerate() {
            if i > 0 {
                f.write_str("\n")?;
            }
            write!(f, "{finding}")?;
        }
        Ok(())
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose(part = "part2"))]
impl Ui {
    /// Looks in the latest frame for what spoils a layout with no error to tell it:
    ///
    /// - a part with no size that still costs its stack's spacing, such as a container whose only
    ///   content is `None` ([`LayoutIssue::EmptyInFlow`]);
    /// - a part made to fill its place (a data grid or a dock area with no height of its own, a log
    ///   that fills) that ends before the room around it does, because a stack on the way does not
    ///   grow ([`LayoutIssue::RoomLeft`]);
    /// - a part still sliding to its place ([`LayoutIssue::StillMoving`]).
    ///
    /// Call it after [`Ui::update`]. It only reads: nothing is built, moved or painted again. While
    /// a modal layer is open it looks only at that layer, as [`Ui::access_tree`] does. A part with a
    /// height of its own, or in a stack that centers what it holds, is where the app wants it: that
    /// is no finding.
    ///
    /// What slides when a page opens does it in the first frames, with the clock of [`Ui::set_time`]
    /// going and no input. A test that wants to see it opens the page like this:
    ///
    /// ```
    /// use ravenrs_style::Theme;
    /// use ravenrs_widgets::{Button, Text, Ui, VStack};
    ///
    /// let page = VStack::new((Text::new("Plugins"), Button::new("Reload")));
    /// let mut ui = Ui::new(page, Theme::raven_dark());
    /// for frame in 0..3 {
    ///     ui.set_time(f64::from(frame) / 60.0);
    ///     ui.update();
    /// }
    /// let audit = ui.layout_audit();
    /// assert!(audit.is_empty(), "{audit}");
    /// ```
    pub fn layout_audit(&mut self) -> LayoutAudit {
        let tree = self.access_tree();
        let ui = &*self;
        let said = tree
            .nodes
            .iter()
            // A group with no name does not say where a part is.
            .filter(|said| said.role != Role::Group || is_named(said))
            .filter_map(|said| Some((ui.access_map.nodes.get(&said.id)?.0 as usize, said)))
            .collect();
        let roots: Vec<NodeId> = match ui.modal_root() {
            Some(modal) => ui.modal_layers(modal),
            None => ui.root_node.into_iter().chain(ui.overlays.iter().map(|overlay| overlay.root)).collect(),
        };
        let mut auditor = Auditor { ui, said, findings: Vec::new() };
        for root in roots {
            auditor.visit(root);
        }
        LayoutAudit { findings: auditor.findings }
    }
}

/// Goes over the elements of a frame, keeping what it finds.
struct Auditor<'a> {
    ui: &'a Ui,
    /// What the accessibility tree says of an element, by the element's index.
    said: HashMap<usize, &'a AccessNode>,
    findings: Vec<LayoutFinding>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Auditor<'_> {
    fn visit(&mut self, node: NodeId) {
        let ui = self.ui;
        let element = &ui.elements[node.0 as usize];
        if self.is_hidden(node) {
            return;
        }
        self.find_empty_parts(node);
        if element.fills {
            self.find_room_left(node);
        }
        let motion = element.motion.and_then(|entry| ui.motions.get(entry as usize));
        if motion.is_some_and(|entry| ui.motion.gliding(entry.key)) {
            self.find_movement(node);
        }
        for child in &element.children {
            self.visit(*child);
        }
    }

    /// Finds the parts with no size that cost the stack `node` its spacing, those side by side as
    /// one finding.
    fn find_empty_parts(&mut self, node: NodeId) {
        let ui = self.ui;
        let element = &ui.elements[node.0 as usize];
        let Some((axis, spacing, justify)) = ui.layout.stack_of(element.layout) else { return };
        // Spread over the stack, the parts are further apart than the spacing already.
        if spacing <= 0.0 || justify == Justify::SpaceBetween {
            return;
        }
        // The parts in the flow, each with its place among all the children, from 1.
        let placed: Vec<(usize, NodeId)> =
            (1..).zip(element.children.iter().copied()).filter(|(_, child)| self.in_flow(*child)).collect();
        let empty: Vec<bool> = placed.iter().map(|(_, child)| self.is_empty_part(*child, axis)).collect();
        // With nothing else in the stack, the first part has no spacing around it.
        let mut at = usize::from(empty.iter().all(|empty| *empty));
        while at < placed.len() {
            let count = empty[at..].iter().take_while(|empty| **empty).count();
            let before = at.checked_sub(1).map(|i| placed[i].1);
            let after = placed.get(at + count).map(|(_, child)| *child);
            // A spacer beside it gives the spacing back: nothing on the screen moves.
            if count > 0 && ![before, after].into_iter().flatten().any(|beside| self.is_spacer(beside)) {
                let named = |beside: Option<NodeId>| beside.and_then(|node| self.first_in(node, is_named));
                let place = match (named(before), named(after)) {
                    (Some(before), _) => format!(" after {}", words(before)),
                    (None, Some(after)) => format!(" before {}", words(after)),
                    (None, None) => {
                        let (first, last) = (placed[at].0, placed[at + count - 1].0);
                        let of = element.children.len();
                        if count == 1 {
                            format!(", child {first} of {of},")
                        } else {
                            format!(", children {first} to {last} of {of},")
                        }
                    }
                };
                let path = written(&self.trail(node));
                let pixels = px(spacing * count as f32);
                let text = if count == 1 {
                    format!("{path}: a part with no size{place} costs {pixels} px of spacing")
                } else {
                    format!("{path}: {count} parts with no size{place} cost {pixels} px of spacing")
                };
                self.findings.push(LayoutFinding { issue: LayoutIssue::EmptyInFlow, path, pixels, text });
            }
            at += count.max(1);
        }
    }

    /// Finds the room left under `node`, a part made to fill it.
    fn find_room_left(&mut self, node: NodeId) {
        let pixels = px(self.room_under(node));
        if pixels == 0.0 {
            return;
        }
        let mut trail = self.trail(node);
        let itself = self.said.contains_key(&(node.0 as usize));
        // The node that fills may only hold the one with the role and the name.
        let inside = if itself {
            None
        } else {
            self.first_in(node, is_collection).or_else(|| self.first_in(node, is_named))
        };
        trail.extend(inside);
        let path = written(&trail);
        let part = if itself || inside.is_some() { path.clone() } else { format!("{path}: a part") };
        let text = format!("{part} fills its place, but {pixels} px stay empty under it");
        self.findings.push(LayoutFinding { issue: LayoutIssue::RoomLeft, path, pixels, text });
    }

    /// Finds `node` on its way to its place.
    fn find_movement(&mut self, node: NodeId) {
        let trail = self.trail(node);
        let path = written(&trail);
        let itself = self.said.contains_key(&(node.0 as usize));
        let part = match self.first_in(node, is_named) {
            Some(inside) if !itself => format!("{path}: the part with {}", words(inside)),
            // A piece of a control with nothing of its own to say, as the thumb of a switch.
            _ if itself || trail.last().is_some_and(|around| around.focusable) => path.clone(),
            _ => format!("{path}: a part"),
        };
        let text = format!("{part} is still sliding into place");
        self.findings.push(LayoutFinding { issue: LayoutIssue::StillMoving, path, pixels: 0.0, text });
    }

    /// Whether `node` has no length in its stack along `axis`, shows nothing, and says nothing of
    /// being there on purpose: no size, no growth and no least size, not even zero. A text has a
    /// least width of its own, so that it wraps, and counts when it is empty.
    fn is_empty_part(&self, node: NodeId, axis: Axis) -> bool {
        let layout = &self.ui.layout;
        let element = &self.ui.elements[node.0 as usize];
        let (size, sized) = (self.frame(node).size, layout.sized(element.layout));
        let (length, given) =
            if axis == Axis::Horizontal { (size.width, sized.0) } else { (size.height, sized.1) };
        length <= 0.0
            && !given
            && layout.fill_of(element.layout).0 == 0.0
            && (element.text.is_some() || layout.yields(element.layout) == (false, false))
            && !self.is_hidden(node)
            && !self.draws(node)
    }

    /// How many pixels are empty under `node` in the boxes around it, which it would fill if each
    /// passed its room on.
    fn room_under(&self, node: NodeId) -> f32 {
        let ui = self.ui;
        let mut room = 0.0;
        let mut at = node;
        while !self.is_layer(at) && self.in_flow(at) {
            let Some(parent) = self.parent(at) else { break };
            let around = &ui.elements[parent.0 as usize];
            // It centers or spreads what it holds, so the room is where it wants it.
            if let Some((Axis::Vertical, _, justify)) = ui.layout.stack_of(around.layout)
                && justify != Justify::Start
            {
                break;
            }
            let own = self.frame(at).max_y();
            let siblings = around.children.iter().filter(|child| self.in_flow(**child));
            let bottom = siblings
                .map(|child| self.frame(*child))
                .filter(|frame| frame.height() > 0.0 && frame.y() >= own - ROUNDING)
                .fold(own, |bottom, frame| bottom.max(frame.max_y()));
            let left = ui.layout.content_box(around.layout).map_or(0.0, |inner| inner.max_y() - bottom);
            if left > ROUNDING {
                room += left;
            }
            // Past a box with a height of its own, or one that fills too, the room is not for `node`.
            if around.fills || ui.layout.sized(around.layout).1 {
                break;
            }
            at = parent;
        }
        room
    }

    /// Whether `node` takes the room left and shows nothing, as a [`Spacer`](crate::Spacer).
    fn is_spacer(&self, node: NodeId) -> bool {
        let element = &self.ui.elements[node.0 as usize];
        element.children.is_empty() && self.ui.layout.fill_of(element.layout).0 > 0.0 && !self.draws(node)
    }

    /// Whether `node` or anything in it shows on the screen.
    fn draws(&self, node: NodeId) -> bool {
        let element = &self.ui.elements[node.0 as usize];
        !matches!(element.paint, Paint::None)
            || element.text.as_deref().is_some_and(|text| !text.is_empty())
            || element.children.iter().any(|child| self.draws(*child))
    }

    /// Whether `node` is only for the eyes: with nothing said of it, no one could find it by name.
    fn is_hidden(&self, node: NodeId) -> bool {
        self.ui.elements[node.0 as usize].semantics.as_deref().is_some_and(|semantics| semantics.hidden)
    }

    fn in_flow(&self, node: NodeId) -> bool {
        self.ui.layout.in_flow(self.ui.elements[node.0 as usize].layout)
    }

    /// The frame of `node` in the box around it.
    fn frame(&self, node: NodeId) -> Rect {
        self.ui.layout.frame(self.ui.elements[node.0 as usize].layout).unwrap_or(Rect::ZERO)
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.ui.parents.get(node.0 as usize).copied().flatten()
    }

    /// Whether `node` is the whole of a layer over the page.
    fn is_layer(&self, node: NodeId) -> bool {
        self.ui.overlays.iter().any(|overlay| overlay.root == node)
    }

    /// What the accessibility tree says on the way to `node` and of itself, from the window in. The
    /// way to what is in a layer starts at that layer.
    fn trail(&self, node: NodeId) -> Vec<&AccessNode> {
        let mut trail: Vec<&AccessNode> = Vec::new();
        let mut next = Some(node);
        while let Some(at) = next {
            trail.extend(self.said.get(&(at.0 as usize)).copied());
            next = if self.is_layer(at) { None } else { self.parent(at) };
        }
        trail.reverse();
        trail
    }

    /// The first node of the accessibility tree that is `wanted`, of `node` and what is in it.
    fn first_in(&self, node: NodeId, wanted: fn(&AccessNode) -> bool) -> Option<&AccessNode> {
        let own = self.said.get(&(node.0 as usize)).copied().filter(|said| wanted(said));
        own.or_else(|| {
            let children = &self.ui.elements[node.0 as usize].children;
            children.iter().find_map(|child| self.first_in(*child, wanted))
        })
    }
}

fn is_named(said: &AccessNode) -> bool {
    said.name.as_deref().is_some_and(|name| !name.is_empty())
}

fn is_collection(said: &AccessNode) -> bool {
    matches!(said.role, Role::Grid | Role::Table | Role::Tree | Role::List | Role::ListBox)
}

/// A node by its role and name, as in `Button "Save"`.
fn words(said: &AccessNode) -> String {
    let Some(name) = said.name.as_deref().filter(|name| !name.is_empty()) else {
        return format!("{:?}", said.role);
    };
    let mut short: String = name.chars().take(LONGEST_NAME).collect();
    if short.len() < name.len() {
        short.push('…');
    }
    format!("{:?} {short:?}", said.role)
}

/// The way to a part as a finding writes it.
fn written(trail: &[&AccessNode]) -> String {
    trail.iter().fold("Window".to_owned(), |path, said| path + " > " + &words(said))
}

/// Pixels as a finding writes them, with one decimal at most.
fn px(length: f32) -> f32 {
    (length * 10.0).round() / 10.0
}
