//! A grid of thumbnails, as many as there are, that builds only the rows that show.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::fmt;
use std::ops::Range;
use std::rc::Rc;

use ravenrs_core::{Border, CursorIcon, Insets, Key, Point, Role};
use ravenrs_layout::{Align, Axis, LayoutStyle};
use ravenrs_reactive::{Binding, State};
use ravenrs_style::Semantic;

use super::selection;
use super::virtual_list::{ListProbe, ScrollCommand, VirtualList};
use crate::context::{BuildCx, NodeId, Paint, QuadPaint, Semantics};
use crate::selection_mode::SelectionMode;
use crate::view::{AnyView, View};

/// What a cell of an [`ImageGrid`] is told when it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ImageGridCell {
    /// Its position in the grid, counted along the rows.
    pub index: usize,
    /// It is in the selection.
    pub selected: bool,
    /// The keyboard is on it.
    pub active: bool,
}

/// How many columns of `cell` fit in `width`, with `spacing` between them and around them.
#[doc(hidden)]
pub fn columns_in(width: f32, cell: f32, spacing: f32) -> usize {
    let room = (width - spacing).max(0.0);
    ((room / (cell + spacing)).floor() as usize).max(1)
}

/// The cells shown by the rows in `rows`, with `columns` to a row.
fn cells_of(rows: Range<usize>, columns: usize, count: usize) -> Range<usize> {
    (rows.start * columns).min(count)..(rows.end * columns).min(count)
}

/// A grid of thumbnails that builds only the rows that show, so thousands cost the same as a
/// few: a contact sheet, a photo library, the pictures of a folder. As many columns of
/// [`cell_size`](Self::cell_size) as fit the width, and changing the size (a zoom slider) lays them
/// out again with the selection and the keyboard where they were. Each cell comes from whoever
/// uses it, with its own image, name, stars or badges; the grid draws the frame around it.
///
/// A click selects alone, Ctrl or Cmd adds, and Shift takes a range, as in
/// [`Filmstrip`](crate::Filmstrip). The arrows move by a cell and by a row, Page Up and Page Down
/// by a screen, Home and End to the ends, and the cell the keyboard is on stays in view; Space adds,
/// Ctrl or Cmd+A takes them all, Enter and a double click activate. A right click on a cell outside
/// the selection selects it first, then calls [`on_context_menu`](Self::on_context_menu).
///
/// ```
/// use std::collections::BTreeSet;
///
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{ImageGrid, ImageGridCell, SelectionMode, Text, Ui};
///
/// let selected = State::new(BTreeSet::from([0_usize]));
/// let grid = ImageGrid::new(5_000, |cell: ImageGridCell| Text::new(format!("{}", cell.index + 1)))
///     .cell_size(160.0)
///     .selection(selected.binding())
///     .mode(SelectionMode::Multiple);
/// let mut ui = Ui::new(grid, ravenrs_style::Theme::raven_dark());
/// ui.update();
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ImageGrid {
    count: usize,
    cell: Rc<dyn Fn(ImageGridCell) -> AnyView>,
    key: Option<Rc<dyn Fn(usize) -> u64>>,
    selection: Option<Binding<BTreeSet<usize>>>,
    mode: SelectionMode,
    on_activate: Option<Rc<dyn Fn(usize)>>,
    on_visible: Option<Rc<dyn Fn(Range<usize>)>>,
    on_context_menu: Option<Rc<dyn Fn(usize, Point)>>,
    cell_name: Option<Rc<dyn Fn(usize) -> String>>,
    cell_size: f32,
    cell_height: Option<f32>,
    spacing: f32,
    height: Option<f32>,
    label: Option<String>,
}

impl fmt::Debug for ImageGrid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImageGrid").field("count", &self.count).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ImageGrid {
    /// A grid of `count` cells, with `cell` making the view of each one when its row shows.
    pub fn new<V: View + 'static>(count: usize, cell: impl Fn(ImageGridCell) -> V + 'static) -> Self {
        Self {
            count,
            cell: Rc::new(move |info| Box::new(cell(info))),
            key: None,
            selection: None,
            mode: SelectionMode::Multiple,
            on_activate: None,
            on_visible: None,
            on_context_menu: None,
            cell_name: None,
            cell_size: 160.0,
            cell_height: None,
            spacing: 8.0,
            height: None,
            label: None,
        }
    }

    /// What identifies a cell, which is its position by default: with it, a cell keeps what it
    /// built when others come in before it.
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

    /// How cells can be selected ([`SelectionMode::Multiple`] by default).
    pub fn mode(mut self, mode: SelectionMode) -> Self {
        self.mode = mode;
        self
    }

    /// Called with a cell on a double click or on Enter.
    pub fn on_activate(mut self, handler: impl Fn(usize) + 'static) -> Self {
        self.on_activate = Some(Rc::new(handler));
        self
    }

    /// Called with the cells that show whenever they change: what to load, and nothing more.
    pub fn on_visible(mut self, handler: impl Fn(Range<usize>) + 'static) -> Self {
        self.on_visible = Some(Rc::new(handler));
        self
    }

    /// Called with a cell and where the pointer is on a right click, after the cell joined the
    /// selection if it was outside it: the place to open a [`ContextMenu`](crate::ContextMenu) for
    /// what is selected.
    pub fn on_context_menu(mut self, handler: impl Fn(usize, Point) + 'static) -> Self {
        self.on_context_menu = Some(Rc::new(handler));
        self
    }

    /// What screen readers call each cell.
    pub fn cell_name(mut self, name: impl Fn(usize) -> String + 'static) -> Self {
        self.cell_name = Some(Rc::new(name));
        self
    }

    /// The width of each cell (160 by default), which decides how many columns fit.
    pub fn cell_size(mut self, size: f32) -> Self {
        self.cell_size = size.max(16.0);
        self
    }

    /// The height of each cell, the same as its width by default: taller leaves room for a name
    /// or stars under the picture.
    pub fn cell_height(mut self, height: f32) -> Self {
        self.cell_height = Some(height.max(16.0));
        self
    }

    /// Gap between cells and around them (8 by default).
    pub fn spacing(mut self, spacing: f32) -> Self {
        self.spacing = spacing.max(0.0);
        self
    }

    /// A fixed height; by default the grid takes the room its parent gives it.
    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height.max(1.0));
        self
    }

    /// What screen readers call the grid, instead of the name in [`Labels`](crate::Labels).
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

/// The frame around a cell, and what makes it an option.
struct GridCell {
    index: usize,
    /// What the app identifies it by, for its test id.
    id: u64,
    selected: bool,
    active: bool,
    keyboard: bool,
    width: f32,
    height: f32,
    body: Rc<dyn Fn(ImageGridCell) -> AnyView>,
    name: Option<Rc<dyn Fn(usize) -> String>>,
    pick: Rc<dyn Fn(usize)>,
    open: Option<Rc<dyn Fn(usize)>>,
    menu: Option<Rc<dyn Fn(usize, Point)>>,
}

impl View for GridCell {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let hovered = cx.is_hovered();
        let body =
            (self.body)(ImageGridCell { index: self.index, selected: self.selected, active: self.active });
        let child = cx.child(&*body);
        // By its thickness as well as its color: the state is not left to color alone.
        let border = if self.selected {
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
                width: Some(self.width),
                height: Some(self.height),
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
        if let Some(menu) = self.menu.clone() {
            cx.on_context_menu(node, Rc::new(move |at| menu(index, at)));
        }
        cx.cursor(node, CursorIcon::Pointer);
        cx.test_id(node, &format!("cell:{}", self.id));
        let mut semantics = Semantics::new(Role::ListBoxOption).selected(self.selected).active(self.active);
        if let Some(name) = &self.name {
            semantics = semantics.name(name(index));
        }
        cx.semantics(node, semantics);
        node
    }
}

/// A row of cells.
struct GridRow {
    cells: Vec<(u64, GridCell)>,
    spacing: f32,
}

impl View for GridRow {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let nodes: Vec<NodeId> = self.cells.iter().map(|(key, cell)| cx.keyed_child(*key, cell)).collect();
        cx.container(
            LayoutStyle {
                spacing: self.spacing,
                padding: Insets::symmetric(0.0, self.spacing),
                align: Align::Start,
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &nodes,
            Paint::None,
        )
    }
}

impl View for ImageGrid {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let labels = cx.labels();
        let local: State<BTreeSet<usize>> = cx.use_state(BTreeSet::new);
        let selection = self.selection.clone().unwrap_or_else(|| local.binding());
        let commands: State<Option<ScrollCommand>> = cx.use_state(|| None);
        let cursor: State<usize> = cx.use_state(|| 0);
        let anchor: State<usize> = cx.use_state(|| 0);
        let probe = cx.use_state(|| Rc::new(Cell::new(ListProbe::default()))).peek().clone();
        // What the grid itself last made of the selection: anything else came from outside.
        let known: Rc<Cell<Option<usize>>> = cx.use_state(|| Rc::new(Cell::new(None))).peek().clone();
        // The columns of the last build: a zoom keeps the cell the keyboard is on in view.
        let laid: Rc<Cell<usize>> = cx.use_state(|| Rc::new(Cell::new(0))).peek().clone();

        let count = self.count;
        let spacing = self.spacing;
        let (width, height) = (self.cell_size, self.cell_height.unwrap_or(self.cell_size));
        // The first build has only the window to go by.
        let room = cx.scroll_viewport().map_or(cx.viewport().width, |size| size.width);
        let columns = columns_in(room, width, spacing);
        let rows = count.div_ceil(columns);
        let active = cursor.get().min(count.saturating_sub(1));
        if laid.replace(columns) != columns && count > 0 {
            commands.set(Some(ScrollCommand::Reveal(active / columns)));
        }

        let selected = Rc::new(selection.get());
        let single = (selected.len() == 1).then(|| selected.iter().next().copied()).flatten();
        if single != known.get() {
            known.set(single);
            if let Some(index) = single.filter(|&i| i < count) {
                if *cursor.peek() != index {
                    cursor.set(index);
                    anchor.set(index);
                }
                commands.set(Some(ScrollCommand::Reveal(index / columns)));
            }
        }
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
        // A right click outside the selection takes that cell alone first.
        let menu: Option<Rc<dyn Fn(usize, Point)>> = self.on_context_menu.clone().map(|handler| {
            let (selection, cursor, anchor, known) =
                (selection.clone(), cursor.clone(), anchor.clone(), known.clone());
            Rc::new(move |index: usize, at: Point| {
                if mode != SelectionMode::None && !selection.get().contains(&index) {
                    selection.set(BTreeSet::from([index]));
                    known.set(Some(index));
                    anchor.set(index);
                }
                cursor.set(index);
                handler(index, at);
            }) as Rc<dyn Fn(usize, Point)>
        });

        let (body, name, open, key, shown) = (
            self.cell.clone(),
            self.cell_name.clone(),
            self.on_activate.clone(),
            self.key.clone(),
            selected.clone(),
        );
        let row_of = move |row: usize| {
            let cells = (row * columns..((row + 1) * columns).min(count))
                .map(|index| {
                    let id = key.as_ref().map_or(index as u64, |key| key(index));
                    let cell = GridCell {
                        index,
                        id,
                        selected: shown.contains(&index),
                        active: index == active,
                        keyboard,
                        width,
                        height,
                        body: body.clone(),
                        name: name.clone(),
                        pick: pick.clone(),
                        open: open.clone(),
                        menu: menu.clone(),
                    };
                    (id, cell)
                })
                .collect();
            GridRow { cells, spacing }
        };
        let mut list = VirtualList::new(rows, row_of)
            .row_height(height)
            .spacing(spacing)
            .padding(spacing)
            .bare()
            .commands(commands.clone())
            .probe(probe.clone());
        if let Some(height) = self.height {
            list = list.height(height);
        }
        if let Some(handler) = self.on_visible.clone() {
            list = list.on_visible(move |seen| handler(cells_of(seen, columns, count)));
        }
        let grid = cx.child(&list);

        let root = cx.container(
            LayoutStyle {
                grow: 1.0,
                height: self.height,
                min_width: Some(0.0),
                min_height: Some(0.0),
                align: Align::Stretch,
                align_self: Some(Align::Stretch),
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &[grid],
            Paint::None,
        );
        cx.report_frame(root);
        let name = self.label.clone().unwrap_or_else(|| labels.filmstrip_name.clone());
        cx.semantics(root, Semantics::new(Role::ListBox).name(name).description(count.to_string()));
        cx.focusable(root, cx.theme().radii.sm);
        let open = self.on_activate.clone();
        let select_all = selection.clone();
        let page = ((probe.get().view / (height + spacing)).floor() as usize).max(1) * columns;
        cx.on_key(
            root,
            Rc::new(move |key, modifiers| {
                if count == 0 {
                    return false;
                }
                let last = count - 1;
                let to = match key {
                    Key::ArrowLeft => active.saturating_sub(1),
                    Key::ArrowRight => (active + 1).min(last),
                    Key::ArrowUp => active.checked_sub(columns).unwrap_or(active),
                    Key::ArrowDown => {
                        if active + columns <= last {
                            active + columns
                        } else if active / columns < last / columns {
                            // The last row is shorter: down goes to its end.
                            last
                        } else {
                            active
                        }
                    }
                    Key::PageUp => active.saturating_sub(page),
                    Key::PageDown => (active + page).min(last),
                    Key::Home => 0,
                    Key::End => last,
                    Key::Space => {
                        if mode == SelectionMode::Multiple {
                            let adding = ravenrs_core::Modifiers { ctrl: true, ..Default::default() };
                            let mut next = anchor.get();
                            selection.update(|set| {
                                next = selection::pick(set, mode, next, active, adding, |i| i);
                            });
                            anchor.set(next);
                        } else if mode == SelectionMode::Single {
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
                commands.set(Some(ScrollCommand::Reveal(to / columns)));
                true
            }),
        );
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_fit_the_width() {
        assert_eq!(columns_in(800.0, 160.0, 8.0), 4);
        assert_eq!(columns_in(1000.0, 160.0, 8.0), 5);
        assert_eq!(columns_in(100.0, 160.0, 8.0), 1);
        assert_eq!(columns_in(0.0, 160.0, 8.0), 1);
    }

    #[test]
    fn rows_say_which_cells_show() {
        assert_eq!(cells_of(2..4, 5, 100), 10..20);
        assert_eq!(cells_of(2..4, 5, 13), 10..13);
    }
}
