//! A strip of thumbnails, as long as it needs to be.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fmt;
use std::rc::Rc;

use ravenrs_core::{Border, CursorIcon, Insets, Key, Rect, Role};
use ravenrs_layout::{Align, Axis, LayoutStyle};
use ravenrs_reactive::{Binding, State};
use ravenrs_style::Semantic;

use super::selection;
use super::virtual_list::{ListProbe, ScrollCommand, VirtualList};
use crate::context::{BuildCx, Drag, DragHandler, DragPhase, NodeId, Paint, QuadPaint, Semantics};
use crate::reorder::{self, Extents, Reorder};
use crate::selection_mode::SelectionMode;
use crate::stack::EdgeArrow;
use crate::view::{AnyView, View};

/// How long an arrow at the end of the strip is.
const ARROW_LENGTH: f32 = 32.0;
/// How much of the view an arrow moves.
const ARROW_STEP: f32 = 0.8;
/// How far above or below the strip a dragged cell may go and still land: past it, letting go
/// calls the move off.
const DROP_SLACK: f32 = 24.0;

/// What a cell of a [`Filmstrip`] is told when it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct FilmstripCell {
    /// Its position in the strip.
    pub index: usize,
    /// It is in the selection.
    pub selected: bool,
    /// The keyboard is on it.
    pub active: bool,
}

/// A horizontal strip of thumbnails that builds only what shows, so thousands cost the same as
/// a few. Each cell comes from whoever uses it, with its own image, stars or badges; the strip
/// draws the frame around it. A click selects alone, Ctrl or Cmd adds, and Shift takes a range;
/// the arrows, Home and End move and keep the selected cell in view, Space adds, Enter
/// activates. Arrows appear on the ends that have more to show.
///
/// [`reorderable`](Self::reorderable) lets people change the order as in a
/// [`SortableList`](crate::SortableList): dragging a cell shows a line where it will land, and
/// letting it go away from the strip calls the move off; Alt and the arrows, Home and End move the
/// cell the keyboard is on. The order belongs to the app, which applies what
/// [`on_reorder`](Self::on_reorder) tells it, and screen readers hear where the cell went.
///
/// ```
/// use std::collections::BTreeSet;
///
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{Filmstrip, FilmstripCell, SelectionMode, Text, Ui};
///
/// let selected = State::new(BTreeSet::from([0_usize]));
/// let strip = Filmstrip::new(5_000, |cell: FilmstripCell| Text::new(format!("{}", cell.index + 1)))
///     .selection(selected.binding())
///     .mode(SelectionMode::Multiple);
/// let mut ui = Ui::new(strip, ravenrs_style::Theme::raven_dark());
/// ui.update();
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Filmstrip {
    count: usize,
    cell: Rc<dyn Fn(FilmstripCell) -> AnyView>,
    key: Option<Rc<dyn Fn(usize) -> u64>>,
    selection: Option<Binding<BTreeSet<usize>>>,
    mode: SelectionMode,
    on_activate: Option<Rc<dyn Fn(usize)>>,
    cell_name: Option<Rc<dyn Fn(usize) -> String>>,
    cell_width: f32,
    height: f32,
    spacing: f32,
    label: Option<String>,
    fade: Semantic,
    reorderable: bool,
    on_reorder: Option<Rc<dyn Fn(usize, usize)>>,
}

impl fmt::Debug for Filmstrip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Filmstrip").field("count", &self.count).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Filmstrip {
    /// A strip of `count` cells, with `cell` making the view of each one when it shows.
    pub fn new<V: View + 'static>(count: usize, cell: impl Fn(FilmstripCell) -> V + 'static) -> Self {
        Self {
            count,
            cell: Rc::new(move |info| Box::new(cell(info))),
            key: None,
            selection: None,
            mode: SelectionMode::Single,
            on_activate: None,
            cell_name: None,
            cell_width: 96.0,
            height: 96.0,
            spacing: 6.0,
            label: None,
            fade: Semantic::Canvas,
            reorderable: false,
            on_reorder: None,
        }
    }

    /// What identifies a cell, which is its position by default.
    pub fn key(mut self, key: impl Fn(usize) -> u64 + 'static) -> Self {
        self.key = Some(Rc::new(key));
        self
    }

    /// The selected cells, to read and to change from outside. A single one that changes from
    /// outside is brought into view.
    pub fn selection(mut self, selection: Binding<BTreeSet<usize>>) -> Self {
        self.selection = Some(selection);
        self
    }

    /// How cells can be selected ([`SelectionMode::Single`] by default).
    pub fn mode(mut self, mode: SelectionMode) -> Self {
        self.mode = mode;
        self
    }

    /// Called with a cell on a double click or on Enter.
    pub fn on_activate(mut self, handler: impl Fn(usize) + 'static) -> Self {
        self.on_activate = Some(Rc::new(handler));
        self
    }

    /// What screen readers call each cell.
    pub fn cell_name(mut self, name: impl Fn(usize) -> String + 'static) -> Self {
        self.cell_name = Some(Rc::new(name));
        self
    }

    /// The width of each cell (96 by default).
    pub fn cell_width(mut self, width: f32) -> Self {
        self.cell_width = width.max(1.0);
        self
    }

    /// The height of the strip (96 by default).
    pub fn height(mut self, height: f32) -> Self {
        self.height = height.max(1.0);
        self
    }

    /// Gap between cells (6 by default).
    pub fn spacing(mut self, spacing: f32) -> Self {
        self.spacing = spacing.max(0.0);
        self
    }

    /// What screen readers call the strip, instead of the name in [`Labels`](crate::Labels).
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The color the arrows fade from, which should be what is behind the strip.
    pub fn fade(mut self, fade: Semantic) -> Self {
        self.fade = fade;
        self
    }

    /// Lets people change the order of the cells: by dragging one, with a line where it will land
    /// (letting it go away from the strip calls it off), or with Alt and the arrows, Home and End
    /// on the cell the keyboard is on. What they do comes to [`on_reorder`](Self::on_reorder); the
    /// selection goes with the cells that move. Off by default.
    pub fn reorderable(mut self, reorderable: bool) -> Self {
        self.reorderable = reorderable;
        self
    }

    /// Called with where a cell was and where it should go, never the same place, when the strip
    /// is [`reorderable`](Self::reorderable). The app moves its item, and screen readers hear
    /// "Slide 7 moved to position 3 of 12", with the name of [`cell_name`](Self::cell_name).
    pub fn on_reorder(mut self, handler: impl Fn(usize, usize) + 'static) -> Self {
        self.on_reorder = Some(Rc::new(handler));
        self
    }
}

/// Where the item at `index` is after the one at `from` moved to `to`.
fn after_move(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if from < to && index > from && index <= to {
        index - 1
    } else if to < from && index >= to && index < from {
        index + 1
    } else {
        index
    }
}

/// What a cell of a reorderable strip needs to be dragged.
#[derive(Clone)]
struct Mover {
    drag: State<Option<Reorder>>,
    extents: Extents,
    spacing: f32,
    apply: Rc<dyn Fn(usize, usize)>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Mover {
    /// The drag of the cell at `index`: the one of [`reorder`], called off away from the strip.
    fn handler(&self, index: usize) -> DragHandler {
        let inner = reorder::drag_handler(
            self.drag.clone(),
            self.extents.clone(),
            index,
            self.spacing,
            false,
            self.apply.clone(),
        );
        let state = self.drag.clone();
        Rc::new(move |drag: Drag| {
            let away = drag.position.y < drag.frame.y() - DROP_SLACK
                || drag.position.y > drag.frame.max_y() + DROP_SLACK;
            match drag.phase {
                DragPhase::Start => inner(drag),
                DragPhase::Move if away => {
                    // Still held, nowhere to land: no line.
                    if let Some(mut now) = state.get() {
                        now.gap = now.from;
                        state.set_if_changed(Some(now));
                    }
                }
                DragPhase::End if away => state.set(None),
                _ => inner(drag),
            }
        })
    }
}

/// The frame around a cell, and what makes it an option.
struct FilmCell {
    index: usize,
    selected: bool,
    active: bool,
    keyboard: bool,
    body: Rc<dyn Fn(FilmstripCell) -> AnyView>,
    name: Option<Rc<dyn Fn(usize) -> String>>,
    pick: Rc<dyn Fn(usize)>,
    open: Option<Rc<dyn Fn(usize)>>,
    mover: Option<Mover>,
}

impl View for FilmCell {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let hovered = cx.is_hovered();
        let body =
            (self.body)(FilmstripCell { index: self.index, selected: self.selected, active: self.active });
        let child = cx.child(&*body);
        // By its thickness as well as its color: the state is not left to color alone.
        let dragged = self
            .mover
            .as_ref()
            .is_some_and(|m| m.drag.get().is_some_and(|d| d.moving && d.from == self.index));
        let border = if dragged {
            Border { width: 2.0, color: theme.color(Semantic::Accent).with_alpha(0.6) }
        } else if self.selected {
            Border { width: 2.0, color: theme.color(Semantic::Accent) }
        } else if self.active && self.keyboard {
            Border { width: 2.0, color: theme.color(Semantic::Ink) }
        } else if hovered {
            Border { width: 1.0, color: theme.color(Semantic::Ink).with_alpha(0.4) }
        } else {
            Border { width: 1.0, color: theme.color(Semantic::Border) }
        };
        let node = cx.container(
            LayoutStyle {
                grow: 1.0,
                overflow_hidden: true,
                align: Align::Stretch,
                padding: Insets::uniform(2.0),
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &[child],
            Paint::Quad(QuadPaint {
                corner_radius: theme.radii.sm,
                border: Some(border),
                ..QuadPaint::new(theme.color(Semantic::Surface))
            }),
        );
        let (pick, index) = (self.pick.clone(), self.index);
        cx.on_click(node, Rc::new(move || pick(index)));
        if let Some(open) = self.open.clone() {
            cx.on_double_click(node, Rc::new(move || open(index)));
        }
        cx.cursor(node, CursorIcon::Pointer);
        let mut semantics = Semantics::new(Role::ListBoxOption).selected(self.selected).active(self.active);
        if let Some(name) = &self.name {
            semantics = semantics.name(name(index));
        }
        if let Some(mover) = &self.mover {
            semantics = semantics.description(cx.labels().sortable_hint.clone());
            cx.on_drag(node, mover.handler(index));
        }
        cx.semantics(node, semantics);
        node
    }
}

impl View for Filmstrip {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let labels = cx.labels();
        let local: State<BTreeSet<usize>> = cx.use_state(BTreeSet::new);
        let selection = self.selection.clone().unwrap_or_else(|| local.binding());
        let commands: State<Option<ScrollCommand>> = cx.use_state(|| None);
        let cursor: State<usize> = cx.use_state(|| 0);
        let anchor: State<usize> = cx.use_state(|| 0);
        let probe = cx.use_state(|| Rc::new(Cell::new(ListProbe::default()))).peek().clone();
        // What the strip itself last made of the selection: anything else came from outside.
        let known: Rc<Cell<Option<usize>>> = cx.use_state(|| Rc::new(Cell::new(None))).peek().clone();
        let arrow_used: State<bool> = cx.use_state(|| false);
        let drag: State<Option<Reorder>> = cx.use_state(|| None);
        let extents: Extents = cx.use_state(|| Rc::new(RefCell::new(Vec::new()))).peek().clone();
        let spoken: State<String> = cx.use_state(String::new);

        let count = self.count;
        let selected = Rc::new(selection.get());
        let single = (selected.len() == 1).then(|| selected.iter().next().copied()).flatten();
        if single != known.get() {
            known.set(single);
            if let Some(index) = single {
                if *cursor.peek() != index {
                    cursor.set(index);
                    anchor.set(index);
                }
                commands.set(Some(ScrollCommand::Reveal(index)));
            }
        }
        let active = cursor.get().min(count.saturating_sub(1));
        let keyboard = cx.is_focus_visible();
        let mode = self.mode;
        let modifiers = cx.modifiers();

        let pick: Rc<dyn Fn(usize)> = {
            let (selection, cursor, anchor, known) =
                (selection.clone(), cursor.clone(), anchor.clone(), known.clone());
            Rc::new(move |index| {
                let mut next = anchor.get();
                selection.update(|set| {
                    next = selection::pick(set, mode, next, index, modifiers.get(), |i| i);
                    known.set((set.len() == 1).then(|| set.iter().next().copied()).flatten());
                });
                anchor.set(next);
                cursor.set(index);
            })
        };

        // Moving a cell: the app is told, the selection and the keyboard go with the cell, and
        // screen readers hear where it went.
        let mover = (self.reorderable && count > 1).then(|| {
            let extent = self.cell_width;
            {
                let mut sizes = extents.borrow_mut();
                sizes.clear();
                sizes.resize(count, extent);
            }
            let (handler, name, words) = (self.on_reorder.clone(), self.cell_name.clone(), labels.clone());
            let (selection, cursor, anchor, known, commands, spoken) = (
                selection.clone(),
                cursor.clone(),
                anchor.clone(),
                known.clone(),
                commands.clone(),
                spoken.clone(),
            );
            let apply: Rc<dyn Fn(usize, usize)> = Rc::new(move |from, to| {
                let Some(handler) = &handler else { return };
                if from == to || from >= count || to >= count {
                    return;
                }
                // Its name before the app moves it, while `from` is still where it is.
                let moved = name.as_ref().map(|name| name(from));
                handler(from, to);
                selection.update(|set| {
                    *set = set.iter().map(|&i| after_move(i, from, to)).collect();
                    known.set((set.len() == 1).then(|| set.iter().next().copied()).flatten());
                });
                anchor.set(after_move(anchor.get(), from, to));
                cursor.set(to);
                commands.set(Some(ScrollCommand::Reveal(to)));
                spoken.set(match moved {
                    Some(moved) => words.named_moved_to_position(&moved, to + 1, count),
                    None => words.moved_to_position(to + 1, count),
                });
            });
            Mover { drag: drag.clone(), extents: extents.clone(), spacing: self.spacing, apply }
        });

        let (body, name, open, picker, shown, cell_mover) = (
            self.cell.clone(),
            self.cell_name.clone(),
            self.on_activate.clone(),
            pick.clone(),
            selected.clone(),
            mover.clone(),
        );
        let mut list = VirtualList::new(count, move |index| FilmCell {
            index,
            selected: shown.contains(&index),
            active: index == active,
            keyboard,
            body: body.clone(),
            name: name.clone(),
            pick: picker.clone(),
            open: open.clone(),
            mover: cell_mover.clone(),
        })
        .horizontal()
        .row_height(self.cell_width)
        .spacing(self.spacing)
        .padding(self.spacing)
        .height(self.height)
        .bare()
        .commands(commands.clone())
        .probe(probe.clone());
        list.key = self.key.clone();
        let strip = cx.child(&list);

        let seen = probe.get();
        let last = (seen.total - seen.view).max(0.0);
        let step = (seen.view * ARROW_STEP).max(ARROW_LENGTH);
        let arrow = |forward: bool| {
            let at = if forward { seen.view - ARROW_LENGTH } else { 0.0 };
            let (commands, arrow_used) = (commands.clone(), arrow_used.clone());
            let by = if forward { step } else { -step };
            EdgeArrow {
                forward,
                vertical: false,
                frame: Rect::new(at, 0.0, ARROW_LENGTH, self.height),
                fade: self.fade,
                label: if forward { labels.scroll_forward.clone() } else { labels.scroll_back.clone() },
                on_click: Rc::new(move || {
                    commands.set(Some(ScrollCommand::By(by)));
                    arrow_used.set(true);
                }),
            }
        };
        let mut nodes = vec![strip];
        // The line where the dragged cell will land, between two cells, over the strip.
        if let Some(gap) = drag.get().and_then(|d| d.marked_gap()) {
            let at = self.spacing + gap as f32 * (self.cell_width + self.spacing)
                - self.spacing / 2.0
                - seen.offset;
            let line = reorder::marker(cx, false, self.height - self.spacing * 2.0, at);
            nodes.push(cx.container(
                LayoutStyle { absolute: Some((0.0, self.spacing)), ..LayoutStyle::stack(Axis::Vertical) },
                &[line],
                Paint::None,
            ));
        }
        nodes.push(reorder::announcer(cx, spoken.get()));
        let back = (seen.offset > 0.5).then(|| cx.keyed_child(1, &arrow(false)));
        let forward = (seen.offset < last - 0.5).then(|| cx.keyed_child(2, &arrow(true)));
        nodes.extend(back);
        nodes.extend(forward);
        // Reaching the end takes away the arrow that had the keyboard.
        if arrow_used.get() {
            arrow_used.set(false);
            match (back, forward) {
                (Some(other), None) | (None, Some(other)) => cx.request_focus_node(other),
                _ => {}
            }
        }
        let root = cx.container(
            LayoutStyle {
                height: Some(self.height),
                min_width: Some(0.0),
                align: Align::Stretch,
                align_self: Some(Align::Stretch),
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &nodes,
            Paint::None,
        );
        let name = self.label.clone().unwrap_or_else(|| labels.filmstrip_name.clone());
        cx.semantics(root, Semantics::new(Role::ListBox).name(name).description(count.to_string()));
        cx.focusable(root, cx.theme().radii.sm);
        let open = self.on_activate.clone();
        let select_all = selection.clone();
        let (moving, called_off) = (mover.map(|m| m.apply), drag.clone());
        cx.on_key(
            root,
            Rc::new(move |key, modifiers| {
                if count == 0 {
                    return false;
                }
                if let Some(apply) = &moving {
                    if *key == Key::Escape && called_off.peek().is_some() {
                        called_off.set(None);
                        return true;
                    }
                    if let Some(to) = reorder::key_target(key, modifiers, active, count, false) {
                        apply(active, to);
                    }
                    if reorder::is_move_key(key, modifiers) {
                        return true;
                    }
                }
                let to = match key {
                    Key::ArrowLeft => active.saturating_sub(1),
                    Key::ArrowRight => (active + 1).min(count - 1),
                    Key::Home => 0,
                    Key::End => count - 1,
                    Key::Space => {
                        if mode == SelectionMode::Multiple {
                            let adding = ravenrs_core::Modifiers { ctrl: true, ..Default::default() };
                            let mut next = anchor.get();
                            selection.update(|set| {
                                next = selection::pick(set, mode, next, active, adding, |i| i);
                            });
                            anchor.set(next);
                        } else {
                            selection.set(BTreeSet::from([active]));
                        }
                        return true;
                    }
                    Key::Enter => {
                        if let Some(open) = &open {
                            open(active);
                        }
                        return true;
                    }
                    Key::Character(c) if selection::adds(modifiers) && c.eq_ignore_ascii_case("a") => {
                        if mode != SelectionMode::Multiple {
                            return false;
                        }
                        select_all.set((0..count).collect());
                        return true;
                    }
                    _ => return false,
                };
                cursor.set(to);
                // Ctrl or Cmd moves without changing the selection.
                if !selection::adds(modifiers) && mode != SelectionMode::None {
                    let mut next = anchor.get();
                    selection.update(|set| {
                        next = selection::pick(set, mode, next, to, modifiers, |i| i);
                        known.set((set.len() == 1).then(|| set.iter().next().copied()).flatten());
                    });
                    anchor.set(next);
                }
                commands.set(Some(ScrollCommand::Reveal(to)));
                true
            }),
        );
        root
    }
}
