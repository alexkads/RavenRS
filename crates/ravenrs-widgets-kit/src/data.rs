//! Data display: lists and tables.

use std::fmt;
use std::rc::Rc;

use ravenrs_core::{Border, Color, CursorIcon, Insets, Role};
use ravenrs_layout::{Align, Axis, Justify, LayoutStyle};
use ravenrs_style::{Density, Semantic, TextStyle, Weight};

use crate::context::{BuildCx, NodeId, Paint, QuadPaint, Semantics};
use crate::{AnyView, Avatar, IconName, Tone, View, ViewSeq, util};

/// How tall a row of a [`List::compact`] is, in logical pixels.
const COMPACT_ROW: f32 = 48.0;

/// How tall a row of a [`List::dense`] is.
const DENSE_ROW: f32 = 32.0;

/// What a [`List::compact`] or a [`List::dense`] tells the rows built inside it: how tall they are.
struct CompactRows(f32);

/// A bordered list; rows are separated by hairlines. In a theme with [`Density::Compact`] its rows
/// are those of [`dense`](Self::dense).
pub struct List<C> {
    rows: C,
    row_height: Option<f32>,
}

impl<C> fmt::Debug for List<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("List")
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl<C: ViewSeq> List<C> {
    /// A list of `rows`, usually [`ListItem`]s.
    pub fn new(rows: C) -> Self {
        Self { rows, row_height: None }
    }

    /// Rows of 48 from edge to edge, for a list of stages or a queue: the icon without its tile
    /// and in the color of its [`ListItem::tone`], the subtitle beside the title, and no arrow.
    pub fn compact(mut self) -> Self {
        self.row_height = Some(COMPACT_ROW);
        self
    }

    /// The rows of [`compact`](Self::compact), 32 tall, for a narrow panel with many of them. A
    /// row with [`ListItem::on_click`] still answers in the theme's
    /// [`min_target`](ravenrs_style::Interaction::min_target): it reaches below itself, where the
    /// row after it, if there is one, comes first.
    pub fn dense(mut self) -> Self {
        self.row_height = Some(DENSE_ROW);
        self
    }
}

impl<C: ViewSeq> View for List<C> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let row_height = self.row_height.or((theme.density == Density::Compact).then_some(DENSE_ROW));
        let outer = row_height.map(|height| cx.replace_scoped(Some(Rc::new(CompactRows(height)))));
        let rows = cx.children(&self.rows);
        if let Some(outer) = outer {
            cx.replace_scoped::<CompactRows>(outer);
        }
        let mut children = Vec::with_capacity(rows.len() * 2);
        for (i, row) in rows.into_iter().enumerate() {
            if i > 0 {
                let line = cx.child(&crate::Divider::horizontal());
                cx.semantics(line, Semantics::hidden());
                children.push(line);
            }
            cx.semantics_if_none(row, Semantics::new(Role::ListItem));
            children.push(row);
        }
        // Compact rows reach the hairline around them.
        let style = LayoutStyle {
            padding: Insets::uniform(if row_height.is_some() { 1.0 } else { 4.0 }),
            align: Align::Stretch,
            ..LayoutStyle::stack(Axis::Vertical)
        };
        let paint = QuadPaint {
            corner_radius: theme.radii.lg,
            border: Some(Border { width: 1.0, color: theme.color(Semantic::Border) }),
            ..QuadPaint::new(theme.color(Semantic::Surface))
        };
        let node = cx.container(style, &children, Paint::Quad(paint));
        cx.semantics(node, Semantics::new(Role::List));
        node
    }
}

enum Leading {
    None,
    Icon(IconName),
    Avatar(String),
}

/// A list row: leading icon or avatar, title, subtitle, trailing text and an action.
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ListItem {
    title: String,
    subtitle: Option<String>,
    leading: Leading,
    tone: Option<Tone>,
    trailing: Option<String>,
    trailing_tone: Option<Tone>,
    tag: Option<String>,
    tag_tone: Option<Tone>,
    muted: bool,
    action: Option<AnyView>,
    selected: bool,
    on_click: Option<Rc<dyn Fn()>>,
}

impl fmt::Debug for ListItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ListItem").field("title", &self.title).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ListItem {
    /// A row with this title.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            leading: Leading::None,
            tone: None,
            trailing: None,
            trailing_tone: None,
            tag: None,
            tag_tone: None,
            muted: false,
            action: None,
            selected: false,
            on_click: None,
        }
    }

    /// A short tag before the title ("S4", "04"), in a column of the same width on every row,
    /// so the titles line up. Screen readers hear it before the title.
    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    /// The tag's color (muted by default).
    pub fn tag_tone(mut self, tone: Tone) -> Self {
        self.tag_tone = Some(tone);
        self
    }

    /// The text at the end in the color of a tone, for a value that means something: a time
    /// that went well in [`Tone::Success`], one that ran over in [`Tone::Danger`].
    pub fn trailing_tone(mut self, tone: Tone) -> Self {
        self.trailing_tone = Some(tone);
        self
    }

    /// A quiet title, muted and in the regular weight: a step that is done, or still ahead.
    pub fn muted(mut self) -> Self {
        self.muted = true;
        self
    }

    /// A row that is done: a quiet title and, unless it has one, a check in the success color.
    pub fn done(mut self) -> Self {
        self.muted = true;
        if matches!(self.leading, Leading::None) {
            self.leading = Leading::Icon(IconName::CircleCheck);
        }
        if self.tone.is_none() {
            self.tone = Some(Tone::Success);
        }
        self
    }

    /// A muted second line under the title.
    pub fn subtitle(mut self, text: impl Into<String>) -> Self {
        self.subtitle = Some(text.into());
        self
    }

    /// A leading icon.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.leading = Leading::Icon(icon);
        self
    }

    /// A leading avatar showing the initials of `name`.
    pub fn avatar(mut self, name: impl Into<String>) -> Self {
        self.leading = Leading::Avatar(name.into());
        self
    }

    /// Muted text at the end of the row.
    pub fn trailing(mut self, text: impl Into<String>) -> Self {
        self.trailing = Some(text.into());
        self
    }

    /// The color of the leading icon, for what the row's state means: a stage that passed in
    /// [`Tone::Success`], a build that waits in [`Tone::Warning`].
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = Some(tone);
        self
    }

    /// A view at the very end of the row, usually a small button: "Turn the plugin on".
    pub fn action(mut self, view: impl View + 'static) -> Self {
        self.action = Some(Box::new(view));
        self
    }

    /// Highlights the row as selected.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Runs `handler` when the row is clicked; also makes it hoverable.
    pub fn on_click(mut self, handler: impl Fn() + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl View for ListItem {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let row_height = cx.scoped::<CompactRows>().map(|rows| rows.0);
        let compact = row_height.is_some();
        let least_target = theme.interaction.min_target;
        let hovered = cx.is_hovered() && self.on_click.is_some();
        let icon_color = self.tone.map_or(theme.color(Semantic::InkMuted), |tone| tone.color(&theme));
        let mut children = Vec::new();
        match &self.leading {
            Leading::None => {}
            // In a compact list the icon stands alone, in the color of the row's state.
            Leading::Icon(icon) if compact => children.push(util::icon(cx, *icon, 16.0, icon_color)),
            Leading::Icon(icon) => {
                let i = util::icon(cx, *icon, 18.0, icon_color);
                children.push(cx.container(
                    LayoutStyle {
                        width: Some(36.0),
                        height: Some(36.0),
                        align: Align::Center,
                        justify: Justify::Center,
                        ..LayoutStyle::stack(Axis::Horizontal)
                    },
                    &[i],
                    Paint::Quad(QuadPaint {
                        corner_radius: 10.0,
                        ..QuadPaint::new(theme.color(Semantic::Control))
                    }),
                ));
            }
            Leading::Avatar(name) => children.push(cx.child(&Avatar::new(name.clone()))),
        }
        if let Some(tag) = &self.tag {
            // A column of the same width on every row, so the titles line up.
            let attrs = util::attrs(&theme, TextStyle::Caption, Some(Weight::SEMIBOLD));
            let width = cx.measure_text(tag, &attrs).width.ceil().max(attrs.size * 2.6);
            let color = self.tag_tone.map_or(theme.color(Semantic::InkMuted), |tone| tone.color(&theme));
            let style = LayoutStyle { width: Some(width), min_width: Some(width), ..LayoutStyle::leaf() };
            let node = cx.text(tag, &attrs, color, style);
            cx.semantics(node, Semantics::hidden());
            children.push(node);
        }
        let (title_ink, title_weight) = if self.muted {
            (theme.color(Semantic::InkMuted), None)
        } else {
            (theme.color(Semantic::Ink), Some(Weight::SEMIBOLD))
        };
        let mut text = vec![util::label(cx, &self.title, TextStyle::Body, title_weight, title_ink)];
        if let Some(s) = &self.subtitle {
            let attrs = util::attrs(&theme, TextStyle::Callout, None);
            let muted = theme.color(Semantic::InkMuted);
            // Beside the title, a long subtitle ends in an ellipsis instead of a second line.
            text.push(if compact {
                cx.text_truncated(
                    s,
                    &attrs,
                    muted,
                    LayoutStyle { min_width: Some(0.0), ..LayoutStyle::leaf() },
                )
            } else {
                util::label(cx, s, TextStyle::Callout, None, muted)
            });
        }
        children.push(cx.container(
            LayoutStyle {
                grow: 1.0,
                min_width: Some(0.0),
                spacing: if compact { 12.0 } else { 2.0 },
                align: if compact { Align::Center } else { Align::Start },
                ..LayoutStyle::stack(if compact { Axis::Horizontal } else { Axis::Vertical })
            },
            &text,
            Paint::None,
        ));
        if let Some(t) = &self.trailing {
            // It keeps its width: the text beside it is what wraps in a narrow list.
            let attrs = util::attrs(&theme, TextStyle::Callout, None);
            let width = cx.measure_text(t, &attrs).width.ceil();
            let style = LayoutStyle { min_width: Some(width), ..LayoutStyle::leaf() };
            let ink = self.trailing_tone.map_or(theme.color(Semantic::InkMuted), |tone| tone.color(&theme));
            children.push(cx.text(t, &attrs, ink, style));
        }
        if let Some(action) = &self.action {
            children.push(cx.child(action.as_ref()));
        }
        if self.on_click.is_some() && !compact {
            children.push(util::icon(cx, IconName::ChevronRight, 16.0, theme.color(Semantic::InkMuted)));
        }
        let fill = if self.selected {
            theme.color(Semantic::Control)
        } else if hovered {
            theme.color(Semantic::Ink).with_alpha(0.04)
        } else {
            Color::TRANSPARENT
        };
        // A row shorter than a target is reached below itself too. It comes first among the
        // children, under what is in the row, and before the next row, which goes over it.
        let reach = self.on_click.as_ref().zip(row_height).filter(|(_, height)| *height < least_target);
        if let Some((handler, _)) = reach
            && let Some(size) = cx.scroll_viewport().filter(|size| size.height < least_target)
        {
            let below = cx.container(
                LayoutStyle {
                    absolute: Some((0.0, size.height)),
                    width: Some(size.width),
                    height: Some(least_target - size.height),
                    ..LayoutStyle::leaf()
                },
                &[],
                Paint::None,
            );
            cx.semantics(below, Semantics::hidden());
            cx.on_click(below, handler.clone());
            cx.cursor(below, CursorIcon::Pointer);
            children.insert(0, below);
        }
        let style = if compact {
            LayoutStyle {
                min_height: row_height,
                // What reaches below the row is not part of its size.
                overflow_hidden: reach.is_some(),
                padding: Insets::symmetric(0.0, 16.0),
                spacing: 12.0,
                align: Align::Center,
                ..LayoutStyle::stack(Axis::Horizontal)
            }
        } else {
            LayoutStyle {
                padding: Insets::symmetric(10.0, 12.0),
                spacing: 12.0,
                align: Align::Center,
                ..LayoutStyle::stack(Axis::Horizontal)
            }
        };
        let radius = if compact { 0.0 } else { 10.0 };
        let node = cx.container(
            style,
            &children,
            Paint::Quad(QuadPaint { corner_radius: radius, ..QuadPaint::new(fill) }),
        );
        // The title names the row; the subtitle and the words at its end describe it.
        let said: Vec<&str> = self.subtitle.iter().chain(&self.trailing).map(String::as_str).collect();
        let mut semantics =
            Semantics::new(if self.on_click.is_some() { Role::Button } else { Role::ListItem }).name(
                self.tag.as_ref().map_or_else(|| self.title.clone(), |tag| format!("{tag}, {}", self.title)),
            );
        if !said.is_empty() {
            semantics = semantics.description(said.join(" · "));
        }
        cx.semantics(node, semantics);
        if reach.is_some() {
            cx.report_frame(node);
        }
        if let Some(h) = &self.on_click {
            cx.on_click(node, h.clone());
            cx.focusable(node, radius);
            cx.cursor(node, CursorIcon::Pointer);
        }
        node
    }
}

/// A table column: title, relative width and alignment.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Column {
    title: String,
    weight: f32,
    align_end: bool,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Column {
    /// A column with this header title, weight 1.0, left-aligned.
    pub fn new(title: impl Into<String>) -> Self {
        Self { title: title.into(), weight: 1.0, align_end: false }
    }

    /// Relative width (default 1.0).
    pub fn weight(mut self, weight: f32) -> Self {
        self.weight = weight.max(0.1);
        self
    }

    /// Right-aligns the column, for numbers.
    pub fn numeric(mut self) -> Self {
        self.align_end = true;
        self
    }
}

/// A simple data table with a header, hover-highlighted rows and numeric columns.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Table {
    columns: Vec<Column>,
    rows: Vec<Vec<String>>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Table {
    /// An empty table with these columns.
    pub fn new(columns: impl IntoIterator<Item = Column>) -> Self {
        Self { columns: columns.into_iter().collect(), rows: Vec::new() }
    }

    /// Appends a row; cells map to columns in order.
    pub fn row(mut self, cells: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.rows.push(cells.into_iter().map(Into::into).collect());
        self
    }
}

struct TableRow<'a> {
    columns: &'a [Column],
    cells: &'a [String],
    header: bool,
}

impl View for TableRow<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let cells: Vec<NodeId> = self
            .columns
            .iter()
            .enumerate()
            .map(|(i, col)| {
                let text = if self.header {
                    col.title.to_uppercase()
                } else {
                    self.cells.get(i).cloned().unwrap_or_default()
                };
                let (style, color, weight) = if self.header {
                    (TextStyle::Caption, theme.color(Semantic::InkMuted), None)
                } else if i == 0 {
                    (TextStyle::Body, theme.color(Semantic::Ink), Some(Weight::SEMIBOLD))
                } else {
                    (TextStyle::Body, theme.color(Semantic::InkMuted), None)
                };
                let label = util::label(cx, &text, style, weight, color);
                let header = self.header;
                let cell = cx.container(
                    LayoutStyle {
                        grow: col.weight,
                        width: Some(0.0),
                        min_width: Some(0.0),
                        justify: if col.align_end { Justify::End } else { Justify::Start },
                        ..LayoutStyle::stack(Axis::Horizontal)
                    },
                    &[label],
                    Paint::None,
                );
                let semantics = if header {
                    Semantics::new(Role::ColumnHeader).name(col.title.clone())
                } else {
                    Semantics::new(Role::Cell)
                };
                cx.semantics(cell, semantics);
                cell
            })
            .collect();
        let hovered = !self.header && cx.is_hovered();
        let fill = if hovered { theme.color(Semantic::Ink).with_alpha(0.04) } else { Color::TRANSPARENT };
        let style = LayoutStyle {
            padding: Insets::symmetric(if self.header { 10.0 } else { 12.0 }, 16.0),
            spacing: 16.0,
            align: Align::Center,
            ..LayoutStyle::stack(Axis::Horizontal)
        };
        let node = cx.container(style, &cells, Paint::Quad(QuadPaint::new(fill)));
        cx.semantics(node, Semantics::new(Role::Row));
        if !self.header {
            cx.cursor(node, CursorIcon::Default);
        }
        node
    }
}

impl View for Table {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let mut children = vec![cx.child(&TableRow { columns: &self.columns, cells: &[], header: true })];
        for (i, row) in self.rows.iter().enumerate() {
            let line = cx.child(&crate::Divider::horizontal());
            cx.semantics(line, Semantics::hidden());
            children.push(line);
            children.push(
                cx.keyed_child(i as u64, &TableRow { columns: &self.columns, cells: row, header: false }),
            );
        }
        let style = LayoutStyle {
            align: Align::Stretch,
            align_self: Some(Align::Stretch),
            ..LayoutStyle::stack(Axis::Vertical)
        };
        let node = cx.container(
            style,
            &children,
            Paint::Quad(QuadPaint {
                corner_radius: theme.radii.lg,
                border: Some(Border { width: 1.0, color: theme.color(Semantic::Border) }),
                ..QuadPaint::new(theme.color(Semantic::Surface))
            }),
        );
        cx.semantics(node, Semantics::new(Role::Table));
        cx.clip(node);
        node
    }
}
