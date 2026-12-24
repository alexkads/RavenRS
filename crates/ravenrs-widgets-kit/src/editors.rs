//! Editors for values a plain text field cannot hold well: long text, numbers,
//! masked text and times.

use std::fmt;
use std::rc::Rc;

use ravenrs_core::{Border, CursorIcon, Insets, Key, Modifiers, Point, Quad, Rect, Role};
use ravenrs_layout::{Align, Axis, LayoutStyle};
use ravenrs_reactive::{Binding, State};
use ravenrs_style::{Semantic, TextStyle};

use crate::context::{BuildCx, DragPhase, NodeId, Paint, Placement, QuadPaint, Semantics};
use crate::date::Date;
use crate::overlay::Options;
use crate::text_field::{
    ClipboardAccess, Cursor, TextField, TextHistory, byte_index, edit, index_at, insert, word_at,
};
use crate::{ButtonSize, DatePicker, IconButton, IconName, VStack, View, util};

// ---------------------------------------------------------------- TextArea

/// Lines shown by default in a [`TextArea`].
const DEFAULT_ROWS: usize = 4;
/// Width assumed until the first layout says how wide a [`TextArea`] is.
const FIRST_GUESS_WIDTH: f32 = 320.0;
const AREA_PADDING: f32 = 12.0;
/// What the area's border takes at its edge, focused or not, kept clear of the gutter.
const BORDER_ROOM: f32 = 1.5;

/// Breaks `text` into lines that fit `width`, as ranges of char indices. Line
/// breaks in the text always break, the break itself belongs to no line, and
/// long lines break after a space, or anywhere in a word wider than `width`.
#[doc(hidden)]
pub fn wrap_lines(text: &str, width: f32, mut measure: impl FnMut(&str) -> f32) -> Vec<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let mut lines = Vec::new();
    let mut paragraph = 0;
    loop {
        let end = chars[paragraph..].iter().position(|c| *c == '\n').map_or(chars.len(), |n| paragraph + n);
        wrap_paragraph(&chars, paragraph, end, width, &mut measure, &mut lines);
        if end == chars.len() {
            return lines;
        }
        paragraph = end + 1;
    }
}

fn wrap_paragraph(
    chars: &[char],
    start: usize,
    end: usize,
    width: f32,
    measure: &mut impl FnMut(&str) -> f32,
    lines: &mut Vec<(usize, usize)>,
) {
    let piece = |a: usize, b: usize| chars[a..b].iter().collect::<String>();
    let mut line = start;
    let mut used = 0.0;
    let mut at = start;
    while at < end {
        // A word with the spaces after it.
        let mut next = at;
        while next < end && !chars[next].is_whitespace() {
            next += 1;
        }
        while next < end && chars[next].is_whitespace() {
            next += 1;
        }
        let w = measure(&piece(at, next));
        if used + w > width && line < at {
            lines.push((line, at));
            line = at;
            used = 0.0;
        }
        if w > width {
            // Wider than a whole line: cut the word where it stops fitting.
            let mut from = at;
            loop {
                let mut to = from + 1;
                while to < next && measure(&piece(from, to + 1)) <= width {
                    to += 1;
                }
                if to == next {
                    line = from;
                    used = measure(&piece(from, to));
                    break;
                }
                lines.push((from, to));
                from = to;
            }
        } else {
            used += w;
        }
        at = next;
    }
    lines.push((line, end));
}

/// The line holding char index `caret`. A caret at a soft break belongs to the
/// next line, where typing would continue.
fn line_of(lines: &[(usize, usize)], caret: usize) -> usize {
    lines.iter().rposition(|(start, _)| *start <= caret).unwrap_or(0)
}

/// What a code area can put at the caret: what the list shows, a muted detail beside it (a
/// type, say), and the text that goes in, read where whoever offers them keeps them.
#[doc(hidden)]
pub trait Suggestions {
    /// The ones that fit `word`, the word being typed in small letters, in the order to show.
    fn narrow(&self, word: &str) -> Rc<Narrowed>;
    /// The label, the detail and what goes in, of the one at `index`.
    fn at(&self, index: usize) -> Option<(&str, Option<&str>, &str)>;
}

/// The suggestions that fit the word being typed.
#[derive(Debug, Default)]
#[doc(hidden)]
pub struct Narrowed {
    /// The index of each one the list goes through.
    #[doc(hidden)]
    pub shown: Vec<usize>,
    /// How many more fit, past the limit of the list.
    #[doc(hidden)]
    pub more: usize,
}

/// Something asked at a char index of the text: suggestions there, a tip about what is there,
/// or where it is defined.
#[doc(hidden)]
pub type AtIndex = Rc<dyn Fn(usize)>;

/// How many suggestions the list shows at once.
const SHOWN_SUGGESTIONS: usize = 12;

/// How long the pointer rests on code before a tip is asked for, in seconds.
const HOVER_DELAY: f64 = 0.5;

/// Colored stretches of a text, as `(from, to, color)` in char indices, sorted and apart.
#[doc(hidden)]
pub type Highlighter = Rc<dyn Fn(&str) -> Vec<(usize, usize, Semantic)>>;

/// A line a code area marks: its index from 0, the color, and the char columns to underline.
#[doc(hidden)]
pub type LineMark = (usize, Semantic, Option<(usize, usize)>);

/// How a text area shows code, set by [`crate::CodeEditor`]: a monospaced font, no
/// wrapping, line numbers, colors and marks, and keys for indenting.
#[allow(missing_debug_implementations)] // internal: shared with the families' crates, hidden
#[derive(Clone)]
#[doc(hidden)]
pub struct CodeLook {
    #[doc(hidden)]
    pub highlight: Option<Highlighter>,
    #[doc(hidden)]
    pub line_numbers: bool,
    #[doc(hidden)]
    pub marks: Rc<Vec<LineMark>>,
    /// Spaces Tab inserts and Enter carries on; Ctrl or Cmd with Enter is left to shortcuts.
    #[doc(hidden)]
    pub indent: usize,
    /// Takes the height its parent gives instead of a number of rows.
    #[doc(hidden)]
    pub fill: bool,
    #[doc(hidden)]
    pub background: Semantic,
    /// Stretches found by a search, as char indices, shown under the text.
    #[doc(hidden)]
    pub found: Rc<Vec<(usize, usize)>>,
    /// Scrolls to the caret when it moves even without the focus, as while a find bar has it.
    #[doc(hidden)]
    pub follow_caret: bool,
    /// Keeps the end in sight as the text grows, while it was in sight: a log, a terminal.
    #[doc(hidden)]
    pub follow_end: bool,
    /// Asked for suggestions at the caret: Ctrl+Space, or `.` and `::` typed.
    #[doc(hidden)]
    pub on_complete: Option<AtIndex>,
    /// What the list under the caret offers, narrowed by the word being typed.
    #[doc(hidden)]
    pub suggestions: Option<Rc<dyn Suggestions>>,
    /// Asked for a tip about what is under the pointer once it rests there.
    #[doc(hidden)]
    pub on_hover: Option<AtIndex>,
    /// The tip shown by the pointer, once asked.
    #[doc(hidden)]
    pub hover: Option<String>,
    /// Asked to go where what is at the caret (F12) or under a Cmd/Ctrl click is defined.
    #[doc(hidden)]
    pub on_go_to: Option<AtIndex>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl CodeLook {
    /// A look with nothing but `background`: no colors, numbers, marks or help.
    #[doc(hidden)]
    pub fn plain(background: Semantic) -> Self {
        Self {
            highlight: None,
            line_numbers: false,
            marks: Rc::new(Vec::new()),
            indent: 0,
            fill: false,
            background,
            found: Rc::new(Vec::new()),
            follow_caret: false,
            follow_end: false,
            on_complete: None,
            suggestions: None,
            on_hover: None,
            hover: None,
            on_go_to: None,
        }
    }
}

/// The list of suggestions under the caret of a code area.
struct SuggestionList {
    offered: Rc<dyn Suggestions>,
    narrowed: Rc<Narrowed>,
    chosen: usize,
    pick: Rc<dyn Fn(usize)>,
}

impl View for SuggestionList {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let mut attrs = util::attrs(&theme, TextStyle::Body, None);
        attrs.family = Some("monospace".to_owned());
        attrs.size -= 1.0;
        let caption = util::attrs(&theme, TextStyle::Caption, None);
        // Twelve at most, with the chosen one among them.
        let first = self.chosen.saturating_sub(SHOWN_SUGGESTIONS - 1);
        let mut rows: Vec<NodeId> = self
            .narrowed
            .shown
            .iter()
            .enumerate()
            .skip(first)
            .take(SHOWN_SUGGESTIONS)
            .filter_map(|(i, index)| {
                let (label, detail, _) = self.offered.at(*index)?;
                let name = cx.text(label, &attrs, theme.color(Semantic::Ink), LayoutStyle::leaf());
                let mut parts = vec![name];
                if let Some(detail) = detail {
                    let muted = theme.color(Semantic::InkMuted);
                    let style = LayoutStyle { grow: 1.0, min_width: Some(0.0), ..LayoutStyle::leaf() };
                    parts.push(cx.text_truncated(detail, &caption, muted, style));
                }
                let fill = if i == self.chosen {
                    theme.color(Semantic::Accent).with_alpha(0.22)
                } else {
                    ravenrs_core::Color::TRANSPARENT
                };
                let row = cx.container(
                    LayoutStyle {
                        padding: Insets::symmetric(3.0, 8.0),
                        spacing: 12.0,
                        align: Align::Center,
                        align_self: Some(Align::Stretch),
                        ..LayoutStyle::stack(Axis::Horizontal)
                    },
                    &parts,
                    Paint::Quad(QuadPaint { corner_radius: theme.radii.sm, ..QuadPaint::new(fill) }),
                );
                let pick = self.pick.clone();
                cx.on_click(row, Rc::new(move || pick(i)));
                cx.cursor(row, CursorIcon::Pointer);
                cx.semantics(row, Semantics::new(Role::ListBoxOption).name(label).selected(i == self.chosen));
                Some(row)
            })
            .collect();
        if self.narrowed.more > 0 {
            let words = cx.labels().code_more_suggestions.replace("{count}", &self.narrowed.more.to_string());
            let note = cx.text(&words, &caption, theme.color(Semantic::InkMuted), LayoutStyle::leaf());
            rows.push(cx.container(
                LayoutStyle {
                    padding: Insets::symmetric(3.0, 8.0),
                    align_self: Some(Align::Stretch),
                    ..LayoutStyle::stack(Axis::Horizontal)
                },
                &[note],
                Paint::None,
            ));
        }
        let list = cx.container(
            LayoutStyle {
                padding: Insets::uniform(4.0),
                width: Some(360.0),
                overflow_hidden: true,
                align: Align::Stretch,
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &rows,
            Paint::Quad(QuadPaint {
                corner_radius: theme.radii.md,
                border: Some(Border { width: 1.0, color: theme.color(Semantic::Border) }),
                ..QuadPaint::new(theme.color(Semantic::Surface))
            }),
        );
        cx.semantics(list, Semantics::new(Role::ListBox).name(cx.labels().code_suggestions.clone()));
        list
    }
}

/// The tip a code area shows by the pointer.
struct HoverTip(String);

impl View for HoverTip {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let mut attrs = util::attrs(&theme, TextStyle::Caption, None);
        attrs.family = Some("monospace".to_owned());
        let lines: Vec<NodeId> = self
            .0
            .lines()
            .take(24)
            .map(|line| cx.text(line, &attrs, theme.color(Semantic::Ink), LayoutStyle::leaf()))
            .collect();
        let tip = cx.container(
            LayoutStyle {
                padding: Insets::symmetric(6.0, 10.0),
                max_width: Some(560.0),
                overflow_hidden: true,
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &lines,
            Paint::Quad(QuadPaint {
                corner_radius: theme.radii.md,
                border: Some(Border { width: 1.0, color: theme.color(Semantic::Border) }),
                ..QuadPaint::new(theme.color(Semantic::Surface))
            }),
        );
        cx.semantics(tip, Semantics::new(Role::Tooltip).name(self.0.clone()));
        tip
    }
}

/// Where the word that ends at `caret` starts: what a suggestion replaces.
fn word_before(chars: &[char], caret: usize) -> usize {
    let mut at = caret.min(chars.len());
    while at > 0 && (chars[at - 1].is_alphanumeric() || chars[at - 1] == '_') {
        at -= 1;
    }
    at
}

/// A marked line as drawn: its top, color, and the span to underline in pixels.
type DrawnMark = (f32, ravenrs_core::Color, Option<(f32, f32)>);

/// Room between the line numbers and the code.
const GUTTER_GAP: f32 = 16.0;

/// A multi-line text input bound to a `String`. Enter starts a new line, the
/// arrows move between lines, and it scrolls past [`Self::rows`] lines.
///
/// ```
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{TextArea, Ui};
///
/// let notes = State::new(String::new());
/// let field = TextArea::new(notes.binding()).placeholder("Notes").rows(6);
/// let mut ui = Ui::new(field, ravenrs_style::Theme::raven_dark());
/// ui.update();
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct TextArea {
    value: Binding<String>,
    placeholder: String,
    rows: usize,
    grows: Option<(usize, usize)>,
    width: Option<f32>,
    state: util::EditorState,
    /// Caret and selection kept by whoever built the area, so it can insert at the caret.
    cursor: Option<State<Cursor>>,
    /// Turned on by whoever built the area to give it the keyboard focus; it turns back off.
    focus_request: Option<State<bool>>,
    /// What can be undone, kept by whoever built the area; the area keeps its own otherwise.
    history: Option<State<TextHistory>>,
    code: Option<CodeLook>,
}

impl fmt::Debug for TextArea {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextArea").field("rows", &self.rows).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl TextArea {
    /// An empty-placeholder area bound to `value`.
    pub fn new(value: Binding<String>) -> Self {
        Self {
            value,
            placeholder: String::new(),
            rows: DEFAULT_ROWS,
            grows: None,
            width: None,
            state: util::EditorState::default(),
            cursor: None,
            focus_request: None,
            history: None,
            code: None,
        }
    }

    /// Keeps what can be undone in `history`, for an editor whose app undoes from a button
    /// or keeps the steps while the area comes and goes.
    #[doc(hidden)]
    pub fn history(mut self, history: State<TextHistory>) -> Self {
        self.history = Some(history);
        self
    }

    /// Takes the keyboard focus whenever `request` turns on, and turns it back off, for a
    /// component that moves the caret from outside, as a list of problems does.
    #[doc(hidden)]
    pub fn focus_request(mut self, request: State<bool>) -> Self {
        self.focus_request = Some(request);
        self
    }

    /// Shows the text as code. Only `CodeEditor`, of the `code` feature, asks for it.
    #[doc(hidden)]
    pub fn code(mut self, look: CodeLook) -> Self {
        self.code = Some(look);
        self
    }

    /// Keeps the caret and selection in `cursor`, for a component that inserts text where
    /// the caret is.
    #[doc(hidden)]
    pub fn cursor(mut self, cursor: State<Cursor>) -> Self {
        self.cursor = Some(cursor);
        self
    }

    /// Muted text shown while the value is empty.
    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// How many lines are visible; more than that scroll. 4 by default.
    pub fn rows(mut self, rows: usize) -> Self {
        self.rows = rows.max(1);
        self
    }

    /// Grows with the text from `min` to `max` lines, and scrolls past that, as a message
    /// box does. It replaces the fixed height of [`Self::rows`].
    pub fn grows(mut self, min: usize, max: usize) -> Self {
        let min = min.max(1);
        self.grows = Some((min, max.max(min)));
        self
    }

    /// Fixed width in logical pixels; by default the area stretches.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Turns the area off: it fades, leaves the tab order and ignores input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.state.disabled = disabled;
        self
    }

    /// Shows the text without letting it change; it can still be focused, selected and copied.
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.state.read_only = read_only;
        self
    }
}

/// Moves the caret to the same column of another line.
fn move_lines(lines: &[(usize, usize)], c: &mut Cursor, down: bool, extend: bool) {
    let here = line_of(lines, c.caret);
    let column = c.caret - lines[here].0;
    let there = if down { here + 1 } else { here.wrapping_sub(1) };
    let to = match lines.get(there) {
        Some((start, end)) => (start + column).min(*end),
        None if down => lines[here].1,
        None => lines[here].0,
    };
    c.move_to(to, extend);
}

/// Applies a key to a text area. Returns false for keys it does not handle.
fn edit_area(
    text: &mut String,
    c: &mut Cursor,
    lines: &[(usize, usize)],
    key: &Key,
    modifiers: Modifiers,
    access: ClipboardAccess<'_>,
    indent: usize,
) -> bool {
    let len = text.chars().count();
    c.caret = c.caret.min(len);
    let plain = !modifiers.ctrl && !modifiers.meta;
    match key {
        Key::Enter if indent > 0 && !plain => return false,
        Key::Enter if indent > 0 => {
            let chars: Vec<char> = text.chars().collect();
            let start = lines[line_of(lines, c.caret)].0;
            let before = &chars[start..c.caret.max(start)];
            let mut spaces = before.iter().take_while(|ch| **ch == ' ').count();
            if before
                .iter()
                .rev()
                .find(|ch| !ch.is_whitespace())
                .is_some_and(|ch| matches!(ch, '{' | '(' | '['))
            {
                spaces += indent;
            }
            insert(text, c, &format!("\n{}", " ".repeat(spaces)));
        }
        Key::Tab if indent > 0 && modifiers.shift => {
            let start = lines[line_of(lines, c.caret)].0;
            let leading = text.chars().skip(start).take(indent).take_while(|ch| *ch == ' ').count();
            if leading > 0 {
                let from = byte_index(text, start);
                text.replace_range(from..byte_index(text, start + leading), "");
                c.caret = c.caret.saturating_sub(leading).max(start);
                c.anchor = None;
            }
        }
        Key::Tab if indent > 0 => {
            let column = c.caret - lines[line_of(lines, c.caret)].0;
            insert(text, c, &" ".repeat(indent - column % indent));
        }
        Key::Enter => insert(text, c, "\n"),
        Key::ArrowUp | Key::ArrowDown if plain => {
            move_lines(lines, c, *key == Key::ArrowDown, modifiers.shift)
        }
        Key::Home if plain => c.move_to(lines[line_of(lines, c.caret)].0, modifiers.shift),
        Key::End if plain => c.move_to(lines[line_of(lines, c.caret)].1, modifiers.shift),
        Key::Character(s) if plain && s.contains(['\n', '\r']) => {
            insert(text, c, &s.replace("\r\n", "\n").replace('\r', "\n"));
        }
        _ => return edit(text, c, key, modifiers, Some(access)),
    }
    true
}

impl View for TextArea {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let state = self.state;
        let own: State<Cursor> = cx.use_state(|| Cursor::at(usize::MAX));
        let cursor = self.cursor.clone().unwrap_or(own);
        let own_request: State<bool> = cx.use_state(|| false);
        let focus_request = self.focus_request.clone().unwrap_or(own_request);
        let own_history: State<TextHistory> = cx.use_state(TextHistory::new);
        let history = self.history.clone().unwrap_or(own_history);
        let suggesting: State<bool> = cx.use_state(|| false);
        let chosen: State<usize> = cx.use_state(|| 0);
        // Where the pointer is over the code, and where it came to rest and since when.
        let pointer: State<Option<(usize, Point)>> = cx.use_state(|| None);
        let resting: State<Option<(usize, f64)>> = cx.use_state(|| None);
        // The length and height of the text last time, to keep its end in sight.
        let end_seen: State<(usize, f32)> = cx.use_state(|| (0, 0.0));
        if focus_request.get() && !state.disabled {
            focus_request.set(false);
            cx.request_focus();
        }
        let followed: State<usize> = cx.use_state(|| usize::MAX);
        let focused = cx.is_focused() && !state.disabled;
        let hovered = cx.is_hovered() && !state.disabled;
        let text = self.value.get();
        let chars: Vec<char> = text.chars().collect();
        let code = self.code.clone();
        let mut attrs = util::attrs(&theme, TextStyle::Body, None);
        if code.is_some() {
            attrs.family = Some("monospace".to_owned());
            attrs.size -= 1.0;
        }
        let attrs = attrs;
        let line_height = attrs.line_height;

        // The width of the last layout, known from the second build on.
        let viewport = cx.scroll_viewport();
        let outer = self.width.or(viewport.map(|v| v.width)).unwrap_or(FIRST_GUESS_WIDTH);
        let inner = (outer - 2.0 * AREA_PADDING).max(1.0);
        let lines = if code.is_some() {
            // Code does not wrap: a line is what lies between line breaks.
            wrap_lines(&text, f32::INFINITY, |_| 0.0)
        } else {
            let attrs = attrs.clone();
            wrap_lines(&text, inner, |s| cx.measure_text(s, &attrs).width)
        };
        let lines = Rc::new(lines);
        let fill = code.as_ref().is_some_and(|c| c.fill);
        let rows_shown = if fill {
            viewport.map_or(self.rows, |v| ((v.height - AREA_PADDING) / line_height).ceil().max(1.0) as usize)
        } else {
            self.grows.map_or(self.rows, |(min, max)| lines.len().clamp(min, max))
        };
        let height = rows_shown as f32 * line_height + AREA_PADDING;
        // In a monospaced font a character's place is its column times one advance, which
        // also counts the spaces a measured piece would leave out at its end.
        let advance = code.is_some().then(|| cx.measure_text("0000000000", &attrs).width / 10.0);
        // The line numbers' width, and the room they keep beside the code.
        let gutter_width = code.as_ref().filter(|c| c.line_numbers).map(|_| {
            let digits = lines.len().max(1).to_string().len().max(2);
            digits as f32 * cx.measure_text("0", &attrs).width
        });
        let gutter_room = gutter_width.map_or(0.0, |w| w + GUTTER_GAP);
        let cur = cursor.get();
        let caret = cur.caret.min(chars.len());
        let caret_line = line_of(&lines, caret);

        // Keep the caret in view after it moves, and leave the wheel alone otherwise.
        let scrolled = cx.scroll_offset();
        let mut offset = scrolled.y;
        if code.as_ref().is_some_and(|c| c.follow_end) {
            let total = lines.len() as f32 * line_height;
            let (seen_len, seen_total) = *end_seen.peek();
            if seen_len != chars.len() {
                let visible = viewport.map_or(height, |v| v.height) - AREA_PADDING;
                // Only when the end was in sight: someone who scrolled up to read stays there.
                if offset + visible >= seen_total - line_height * 1.5 {
                    offset = (total - visible).max(0.0);
                    cx.set_scroll_offset(Point::new(scrolled.x, offset));
                }
                end_seen.set_if_changed((chars.len(), total));
            }
        }
        // Code scrolls sideways too, since it does not wrap.
        let mut sideways = if code.is_some() { scrolled.x } else { 0.0 };
        // Everything fits again once text is deleted, and nothing is left to scroll.
        if self.grows.is_some() && lines.len() <= rows_shown && offset > 0.0 {
            offset = 0.0;
            cx.set_scroll_offset(Point::new(sideways, 0.0));
        }
        let follow = focused || code.as_ref().is_some_and(|c| c.follow_caret);
        if follow && followed.get() != caret {
            followed.set_if_changed(caret);
            let top = caret_line as f32 * line_height;
            // While it grows, the last layout's height is already out of date.
            let last_height = viewport.filter(|_| self.grows.is_none()).map_or(height, |v| v.height);
            let visible = last_height - AREA_PADDING;
            let next = if top < offset {
                top
            } else if top + line_height > offset + visible {
                top + line_height - visible
            } else {
                offset
            };
            // Sideways, the caret's column stays in view, between the line numbers and the edge.
            let across = match (advance, viewport) {
                (Some(advance), Some(v)) => {
                    let column = caret - lines[caret_line].0;
                    let x = column as f32 * advance;
                    let visible = (v.width - 2.0 * AREA_PADDING - gutter_room).max(advance);
                    if x < sideways {
                        (x - advance * 4.0).max(0.0)
                    } else if x + advance > sideways + visible {
                        x + advance * 4.0 - visible
                    } else {
                        sideways
                    }
                }
                _ => sideways,
            };
            if next != offset || across != sideways {
                offset = next;
                sideways = across;
                cx.set_scroll_offset(Point::new(across, next));
            }
        }

        // Only the lines in view are built; spacers hold the place of the rest.
        let first = ((offset / line_height).floor() as usize).min(lines.len().saturating_sub(1));
        let last = (first + rows_shown + 2).min(lines.len());
        let piece = |a: usize, b: usize| chars[a..b].iter().collect::<String>();
        let mut boundaries: Vec<(usize, Vec<f32>)> = Vec::with_capacity(last - first);
        let mut rows = Vec::with_capacity(last - first + 2);
        if first > 0 {
            rows.push(cx.container(
                LayoutStyle { height: Some(first as f32 * line_height), ..LayoutStyle::leaf() },
                &[],
                Paint::None,
            ));
        }
        if text.is_empty() {
            let color = state.ink(theme.color(Semantic::InkMuted));
            rows.push(cx.text(&self.placeholder, &attrs, color, LayoutStyle::leaf()));
            boundaries.push((0, vec![0.0]));
        } else {
            let spans =
                code.as_ref().and_then(|c| c.highlight.as_ref()).map(|h| h(&text)).unwrap_or_default();
            for &(a, b) in &lines[first..last] {
                let shown = piece(a, b);
                let color = state.ink(theme.color(Semantic::Ink));
                let line = LayoutStyle { height: Some(line_height), ..LayoutStyle::leaf() };
                let xs: Vec<f32> = match advance {
                    Some(advance) => (a..=b).map(|i| (i - a) as f32 * advance).collect(),
                    None => (a..=b).map(|i| cx.measure_text(&piece(a, i), &attrs).width).collect(),
                };
                rows.push(if shown.is_empty() {
                    cx.container(line, &[], Paint::None)
                } else if spans.is_empty() {
                    cx.text(&shown, &attrs, color, line)
                } else {
                    // Each colored stretch sits where its first character falls.
                    let mut pieces = Vec::new();
                    let mut at = a;
                    let mut push = |cx: &mut BuildCx<'_>, from: usize, to: usize, semantic: Semantic| {
                        let words = piece(from, to);
                        if words.trim().is_empty() {
                            return;
                        }
                        let place =
                            LayoutStyle { absolute: Some((xs[from - a], 0.0)), ..LayoutStyle::leaf() };
                        pieces.push(cx.text(&words, &attrs, state.ink(theme.color(semantic)), place));
                    };
                    for &(from, to, semantic) in spans.iter().filter(|(from, to, _)| *to > a && *from < b) {
                        let (from, to) = (from.max(a), to.min(b));
                        if from > at {
                            push(cx, at, from, Semantic::Ink);
                        }
                        push(cx, from, to, semantic);
                        at = to;
                    }
                    if at < b {
                        push(cx, at, b, Semantic::Ink);
                    }
                    cx.container(line, &pieces, Paint::None)
                });
                boundaries.push((a, xs));
            }
        }
        if last < lines.len() {
            rows.push(cx.container(
                LayoutStyle {
                    height: Some((lines.len() - last) as f32 * line_height),
                    ..LayoutStyle::leaf()
                },
                &[],
                Paint::None,
            ));
        }
        let boundaries = Rc::new(boundaries);

        // The selection on each visible line, and the caret, under the text.
        let x_at = |i: usize, line: usize| -> f32 {
            let Some((start, xs)) = boundaries.get(line.wrapping_sub(first)) else { return 0.0 };
            xs.get(i.saturating_sub(*start)).copied().unwrap_or(0.0)
        };
        let selected: Vec<(f32, f32, f32)> = cur
            .selection()
            .map(|(a, b)| {
                (first..last)
                    .filter(|&n| lines[n].0 <= b && a <= lines[n].1)
                    .map(|n| {
                        let (from, to) = (a.max(lines[n].0), b.min(lines[n].1));
                        (n as f32 * line_height, x_at(from, n), x_at(to, n).max(x_at(from, n) + 4.0))
                    })
                    .collect()
            })
            .unwrap_or_default();
        // What a search found, on the visible lines, under the selection.
        let in_view: &[(usize, usize)] = &lines;
        let found_bands: Vec<(f32, f32, f32)> = code
            .as_ref()
            .map(|c| {
                c.found
                    .iter()
                    .flat_map(|&(a, b)| {
                        (first..last)
                            .filter(move |&n| in_view[n].0 <= b && a <= in_view[n].1 && a < b)
                            .map(move |n| (n, a.max(in_view[n].0), b.min(in_view[n].1)))
                    })
                    .map(|(n, from, to)| {
                        (n as f32 * line_height, x_at(from, n), x_at(to, n).max(x_at(from, n) + 4.0))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let found_color = theme.color(Semantic::Warning).with_alpha(0.28);
        let caret_spot = (focused && cur.selection().is_none() && state.accepts_input())
            .then(|| (x_at(caret, caret_line), caret_line as f32 * line_height));
        let accent = theme.color(Semantic::Accent);
        // A search's current match is the selection: stronger than the other matches under it.
        let searching = code.as_ref().is_some_and(|c| c.follow_caret);
        let highlight = accent.with_alpha(if searching {
            0.45
        } else if focused {
            0.32
        } else {
            0.16
        });
        // Marked lines: a band across the line, and a wavy-free underline under the columns.
        let marks: Vec<DrawnMark> = code
            .as_ref()
            .map(|c| {
                c.marks
                    .iter()
                    .filter(|(n, _, _)| (first..last).contains(n))
                    .map(|&(n, semantic, columns)| {
                        let under = columns.map(|(from, to)| {
                            let start = lines[n].0;
                            let (from, to) = ((start + from).min(lines[n].1), (start + to).min(lines[n].1));
                            (x_at(from, n), x_at(to, n).max(x_at(from, n) + 8.0))
                        });
                        (n as f32 * line_height, theme.color(semantic), under)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let gutter_marks: Vec<(f32, ravenrs_core::Color)> = marks.iter().map(|(y, c, _)| (*y, *c)).collect();
        // Code is as wide as its longest line, and the area scrolls to it; room for the caret after.
        let widest = advance.map(|advance| {
            let columns = lines.iter().map(|&(a, b)| b - a).max().unwrap_or(0);
            columns as f32 * advance + 2.0
        });
        // The suggestions that fit the word being typed, and a point under its start for them.
        let prefix_start = word_before(&chars, caret);
        let typed_word: String = chars[prefix_start..caret].iter().collect::<String>().to_lowercase();
        let offered: Option<(Rc<dyn Suggestions>, Rc<Narrowed>)> = match &code {
            Some(look) if focused && suggesting.get() => look.suggestions.clone(),
            _ => None,
        }
        .map(|offered| {
            let narrowed = offered.narrow(&typed_word);
            (offered, narrowed)
        })
        .filter(|(_, narrowed)| !narrowed.shown.is_empty());
        let offered_count = offered.as_ref().map_or(0, |(_, narrowed)| narrowed.shown.len());
        let list_anchor = offered.is_some().then(|| {
            let spot = (x_at(prefix_start, caret_line), (caret_line + 1) as f32 * line_height);
            cx.container(
                LayoutStyle {
                    absolute: Some(spot),
                    width: Some(1.0),
                    height: Some(1.0),
                    ..LayoutStyle::leaf()
                },
                &[],
                Paint::None,
            )
        });
        rows.extend(list_anchor);
        let content = cx.container(
            LayoutStyle {
                align: Align::Start,
                grow: if code.is_some() { 1.0 } else { 0.0 },
                min_width: widest,
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &rows,
            Paint::Custom(Rc::new(move |f: Rect, scene| {
                for (y, color, under) in &marks {
                    let band = Rect::new(
                        f.x() - AREA_PADDING / 2.0,
                        f.y() + y,
                        f.width() + AREA_PADDING,
                        line_height,
                    );
                    scene.push_quad(Quad::new(band, color.with_alpha(0.14)));
                    if let Some((a, b)) = under {
                        let line = Rect::new(f.x() + a, f.y() + y + line_height - 3.0, b - a, 2.0);
                        scene.push_quad(Quad::new(line, *color).radius(1.0));
                    }
                }
                for (y, a, b) in &found_bands {
                    let band = Rect::new(f.x() + a, f.y() + y + 2.0, b - a, line_height - 4.0);
                    scene.push_quad(Quad::new(band, found_color).radius(2.0));
                }
                for (y, a, b) in &selected {
                    let band = Rect::new(f.x() + a, f.y() + y + 2.0, b - a, line_height - 4.0);
                    scene.push_quad(Quad::new(band, highlight).radius(2.0));
                }
                if let Some((x, y)) = caret_spot {
                    let bar = Rect::new(f.x() + x, f.y() + y + 2.0, 1.5, line_height - 4.0);
                    scene.push_quad(Quad::new(bar, accent).radius(0.75));
                }
            })),
        );
        cx.semantics(content, Semantics::hidden());

        // A tip about what the pointer rests on, asked once it has rested a moment.
        let on_hover = code.as_ref().and_then(|c| c.on_hover.clone());
        if !cx.is_hover_within() && pointer.peek().is_some() {
            pointer.set(None);
            resting.set(None);
        }
        let mut tip = None;
        if let (Some(ask), Some((at, spot))) = (&on_hover, pointer.get()) {
            let now = cx.now();
            match resting.get() {
                Some((rested, since)) if rested == at => {
                    if now - since >= HOVER_DELAY {
                        tip = code.as_ref().and_then(|c| c.hover.clone()).map(|text| (text, spot));
                    } else {
                        cx.wake_at(since + HOVER_DELAY);
                    }
                }
                _ => {
                    resting.set(Some((at, now)));
                    cx.wake_at(now + HOVER_DELAY);
                }
            }
            // Asked once per place: the build after the delay asks, the app answers later.
            if resting.peek().is_some_and(|(rested, since)| rested == at && now - since >= HOVER_DELAY)
                && tip.is_none()
            {
                ask(at);
            }
        }
        if let Some((text, spot)) = tip {
            cx.overlay(content, Placement::At(Point::new(spot.x, spot.y + 18.0)), &HoverTip(text), None);
        }

        // Line numbers, built for the same lines in view, with spacers for the rest.
        let gutter_fill = state.fill(theme.color(code.as_ref().map_or(Semantic::Control, |c| c.background)));
        let gutter = gutter_width.map(|width| {
            let mut numbers = Vec::with_capacity(last - first + 2);
            if first > 0 {
                numbers.push(cx.container(
                    LayoutStyle { height: Some(first as f32 * line_height), ..LayoutStyle::leaf() },
                    &[],
                    Paint::None,
                ));
            }
            let marked: Vec<(usize, Semantic)> =
                code.as_ref().map(|c| c.marks.iter().map(|(n, s, _)| (*n, *s)).collect()).unwrap_or_default();
            for n in first..last.max(first + 1).min(lines.len().max(1)) {
                let label = (n + 1).to_string();
                let semantic = marked.iter().find(|(m, _)| *m == n).map_or(Semantic::InkMuted, |(_, s)| *s);
                let x = width - cx.measure_text(&label, &attrs).width;
                let place = LayoutStyle { absolute: Some((x, 0.0)), ..LayoutStyle::leaf() };
                let number = cx.text(&label, &attrs, state.ink(theme.color(semantic)), place);
                let row = cx.container(
                    LayoutStyle { height: Some(line_height), width: Some(width), ..LayoutStyle::leaf() },
                    &[number],
                    Paint::None,
                );
                // A marked line number takes the caret to the mark, with the focus.
                let mark = code.as_ref().and_then(|c| c.marks.iter().find(|(m, _, _)| *m == n).cloned());
                if let (Some((_, _, columns)), Some(&(start, end))) = (mark, lines.get(n))
                    && !state.disabled
                {
                    let (to, focus) = (cursor.clone(), focus_request.clone());
                    let at = (start + columns.map_or(0, |(a, _)| a)).min(end);
                    cx.on_click(
                        row,
                        Rc::new(move || {
                            to.set(Cursor::at(at));
                            focus.set(true);
                        }),
                    );
                    cx.cursor(row, CursorIcon::Pointer);
                }
                numbers.push(row);
            }
            if last < lines.len() {
                numbers.push(cx.container(
                    LayoutStyle {
                        height: Some((lines.len() - last) as f32 * line_height),
                        ..LayoutStyle::leaf()
                    },
                    &[],
                    Paint::None,
                ));
            }
            let column = cx.container(
                LayoutStyle {
                    width: Some(width + GUTTER_GAP),
                    // Down to the area's bottom border, even when the code ends higher.
                    min_height: viewport.map(|v| (v.height - AREA_PADDING / 2.0 - BORDER_ROOM).max(0.0)),
                    padding: Insets { right: GUTTER_GAP, ..Insets::default() },
                    ..LayoutStyle::stack(Axis::Vertical)
                },
                &numbers,
                Paint::Custom(Rc::new(move |f: Rect, scene| {
                    // Over the code that scrolls under it, from inside the area's border to the gap.
                    let under = Rect::new(
                        f.x() - AREA_PADDING + BORDER_ROOM,
                        f.y(),
                        f.width() + AREA_PADDING - BORDER_ROOM - 4.0,
                        f.height(),
                    );
                    scene.push_quad(Quad::new(under, gutter_fill));
                    for (y, color) in &gutter_marks {
                        let bar = Rect::new(f.x() - AREA_PADDING, f.y() + y, 3.0, line_height);
                        scene.push_quad(Quad::new(bar, *color));
                    }
                })),
            );
            cx.semantics(column, Semantics::hidden());
            // Drawn after the code and over it, and moved back by what the code scrolled
            // sideways, so the numbers stay put.
            let pinned = cx.container(
                LayoutStyle { absolute: Some((AREA_PADDING, AREA_PADDING / 2.0)), ..LayoutStyle::leaf() },
                &[column],
                Paint::None,
            );
            cx.translate(pinned, Point::new(sideways, 0.0));
            pinned
        });
        // What the line numbers take in the row, beside the code.
        let gutter_space = gutter.map(|_| {
            cx.container(LayoutStyle { width: Some(gutter_room), ..LayoutStyle::leaf() }, &[], Paint::None)
        });

        let border = if focused {
            Border { width: 1.5, color: accent }
        } else {
            let base = theme.color(Semantic::ControlBorder);
            Border {
                width: 1.0,
                color: state.ink(if hovered { base.lerp(theme.color(Semantic::Ink), 0.25) } else { base }),
            }
        };
        let children: Vec<NodeId> = gutter_space.into_iter().chain([content]).chain(gutter).collect();
        let background = code.as_ref().map_or(Semantic::Control, |c| c.background);
        let node = cx.container(
            LayoutStyle {
                padding: Insets::symmetric(AREA_PADDING / 2.0, AREA_PADDING),
                height: if fill { None } else { Some(height) },
                min_height: fill.then_some(line_height + AREA_PADDING),
                grow: if fill { 1.0 } else { 0.0 },
                width: self.width,
                min_width: Some(160.0),
                overflow_hidden: true,
                align_self: Some(if self.width.is_some() { Align::Start } else { Align::Stretch }),
                ..LayoutStyle::stack(if code.is_some() { Axis::Horizontal } else { Axis::Vertical })
            },
            &children,
            Paint::Quad(QuadPaint {
                corner_radius: theme.radii.md,
                border: Some(border),
                ..QuadPaint::new(state.fill(theme.color(background)))
            }),
        );
        cx.scrollable_virtual(node, code.is_some());
        crate::motion::control(cx, node);
        let mut semantics = Semantics::new(Role::TextInput).value(text.clone());
        if !self.placeholder.is_empty() {
            semantics = semantics.name(self.placeholder.clone());
            semantics.fallback_name = true;
        }
        cx.semantics(node, state.semantics(semantics));
        if state.disabled {
            return node;
        }
        if state.accepts_input() {
            // Takes the whole text at once, as a screen reader or a test asks.
            let whole = self.value.clone();
            cx.on_access(node, &[ravenrs_core::AccessAction::SetValue], move |_, text| {
                whole.set(text.unwrap_or_default().to_owned());
                true
            });
        }

        // Press places the caret, dragging selects, Shift-click extends.
        let accept: Rc<dyn Fn(usize)> = {
            let (value, cursor, history, suggesting) =
                (self.value.clone(), cursor.clone(), history.clone(), suggesting.clone());
            let offered = offered.clone();
            Rc::new(move |i| {
                let Some((all, narrowed)) = &offered else { return };
                let Some((_, _, put)) = narrowed.shown.get(i).and_then(|index| all.at(*index)) else {
                    return;
                };
                let before = value.get();
                let c = cursor.get();
                let chars: Vec<char> = before.chars().collect();
                let caret = c.caret.min(chars.len());
                let start = word_before(&chars, caret);
                let mut after = before.clone();
                after.replace_range(byte_index(&before, start)..byte_index(&before, caret), put);
                history.update(|h| h.record_change(&before, &after, c));
                value.set(after);
                cursor.set(Cursor::at(start + put.chars().count()));
                suggesting.set(false);
            })
        };
        if let (Some(anchor), Some((all, narrowed))) = (list_anchor, offered) {
            let close: Rc<dyn Fn()> = {
                let suggesting = suggesting.clone();
                Rc::new(move || suggesting.set(false))
            };
            let list = SuggestionList {
                offered: all,
                narrowed,
                chosen: chosen.get().min(offered_count - 1),
                pick: accept.clone(),
            };
            cx.overlay(anchor, Placement::Below, &list, Some(close));
        }
        let hit = {
            let (lines, boundaries) = (lines.clone(), boundaries.clone());
            move |p: Point, frame: Rect| -> usize {
                let n = (((p.y - frame.y()) / line_height).max(0.0) as usize).min(lines.len() - 1);
                let Some((start, xs)) = n.checked_sub(first).and_then(|i| boundaries.get(i)) else {
                    return lines[n].0;
                };
                start + index_at(xs, p.x - frame.x())
            }
        };
        let go_to = code.as_ref().and_then(|c| c.on_go_to.clone());
        if on_hover.is_some() {
            let (pointer, hit, value) = (pointer.clone(), hit.clone(), self.value.clone());
            cx.on_pointer_move(
                content,
                Rc::new(move |p, frame| {
                    // Kept by the word under the pointer, so moving inside it asks nothing new.
                    let word = word_at(&value.get(), hit(p, frame)).0;
                    if pointer.peek().map(|(at, _)| at) != Some(word) {
                        pointer.set(Some((word, p)));
                    }
                }),
            );
        }
        let (drag_cursor, mods, click_go) = (cursor.clone(), cx.modifiers(), go_to.clone());
        cx.on_drag(
            content,
            Rc::new(move |d| {
                let at = hit(d.position, d.frame);
                let held = mods.get();
                if let (DragPhase::Start, Some(go), true) = (d.phase, &click_go, held.meta || held.ctrl) {
                    go(at);
                    return;
                }
                match d.phase {
                    DragPhase::Start => drag_cursor.update(|c| {
                        if mods.get().shift {
                            c.move_to(at, true);
                        } else {
                            *c = Cursor { caret: at, anchor: Some(at) };
                        }
                    }),
                    DragPhase::Move => drag_cursor.update(|c| c.move_to(at, true)),
                    _ => {}
                }
            }),
        );
        let (word_cursor, word_value) = (cursor.clone(), self.value.clone());
        cx.on_double_click(
            content,
            Rc::new(move || {
                let caret = word_cursor.get().caret;
                let (a, b) = word_at(&word_value.get(), caret);
                word_cursor.set(Cursor { caret: b, anchor: Some(a) });
            }),
        );
        cx.cursor(content, CursorIcon::Text);

        let (value, clipboard) = (self.value.clone(), cx.clipboard());
        let indent = code.as_ref().map_or(0, |c| c.indent);
        let complete = code.as_ref().and_then(|c| c.on_complete.clone());
        // Tab indents code, so Escape and then Tab leaves it, as code editors do: the keyboard is
        // never held inside (WCAG 2.1.2). A second Escape takes the focus away, as in any field.
        let leaving = cx.use_state(|| false);
        if indent > 0 && !leaving.get() {
            cx.keep_focus_on_escape(node);
        }
        cx.on_key(
            node,
            Rc::new(move |key, modifiers| {
                if *key == Key::Tab && indent > 0 {
                    let left = leaving.get();
                    leaving.set(false);
                    // With nothing to type, there is nothing to indent. With Ctrl or Cmd, Tab is for
                    // what is around the code, such as the panels of a dock.
                    if left || !state.accepts_input() || modifiers.ctrl || modifiers.meta {
                        return false;
                    }
                } else if !matches!(key, Key::Other(_)) {
                    // Any other key stays in the code, but for Shift on its way to Shift+Tab.
                    let armed = indent > 0 && *key == Key::Escape && offered_count == 0 && !leaving.get();
                    if armed != leaving.get() {
                        leaving.set(armed);
                    }
                }
                let caret_now = cursor.get().caret.min(value.get().chars().count());
                if *key == Key::Function(12)
                    && let Some(go) = &go_to
                {
                    go(caret_now);
                    return true;
                }
                if *key == Key::Space
                    && modifiers.ctrl
                    && let Some(ask) = &complete
                {
                    ask(caret_now);
                    suggesting.set(true);
                    chosen.set(0);
                    return true;
                }
                if offered_count > 0 {
                    let at = chosen.get().min(offered_count - 1);
                    let took = match key {
                        Key::ArrowDown => {
                            chosen.set((at + 1) % offered_count);
                            true
                        }
                        Key::ArrowUp => {
                            chosen.set((at + offered_count - 1) % offered_count);
                            true
                        }
                        Key::Enter | Key::Tab => {
                            accept(at);
                            true
                        }
                        Key::Escape => {
                            suggesting.set(false);
                            true
                        }
                        _ => false,
                    };
                    if took {
                        return true;
                    }
                }
                let mut text = value.get();
                let mut c = cursor.get();
                let access = ClipboardAccess { clipboard: &clipboard, secure: false, multiline: true };
                let handled = if state.accepts_input() {
                    let mut handled = false;
                    history.update(|steps| {
                        handled = steps.apply(&mut text, &mut c, key, modifiers, |t, c| {
                            edit_area(t, c, &lines, key, modifiers, access, indent)
                        });
                    });
                    handled
                } else {
                    edit_area(&mut text, &mut c, &lines, key, modifiers, access, indent)
                };
                if handled {
                    let changed = text != value.get();
                    if changed && !state.accepts_input() {
                        return true;
                    }
                    cursor.set(c);
                    // `.` and `::` ask for suggestions; a word keeps them open, anything else closes.
                    if let Some(ask) = complete.as_ref().filter(|_| changed) {
                        let before = c.caret.checked_sub(2).and_then(|i| text.chars().nth(i));
                        match key {
                            Key::Character(typed)
                                if typed == "." || (typed == ":" && before == Some(':')) =>
                            {
                                ask(c.caret);
                                suggesting.set(true);
                                chosen.set(0);
                            }
                            Key::Character(typed)
                                if typed.chars().all(|ch| ch.is_alphanumeric() || ch == '_') =>
                            {
                                chosen.set(0);
                            }
                            Key::Backspace => {}
                            _ => suggesting.set(false),
                        }
                    } else if !changed && suggesting.get() {
                        suggesting.set(false);
                    }
                    if changed {
                        value.set(text);
                    }
                }
                handled
            }),
        );
        cx.focusable(node, theme.radii.md);
        cx.cursor(node, CursorIcon::Text);
        node
    }
}

// ------------------------------------------------------------- NumberField

/// Reads a number typed with these separators. Besides the exact format it
/// takes the other common way to write a decimal, so "12.5" works where the
/// decimal separator is a comma: a lone group separator counts as decimal unless
/// exactly three digits follow it.
#[doc(hidden)]
pub fn parse_number(text: &str, decimal: char, group: char) -> Option<f64> {
    let trimmed = text.trim();
    let normal: String = if trimmed.contains(decimal) {
        trimmed.chars().filter(|c| *c != group).map(|c| if c == decimal { '.' } else { c }).collect()
    } else if trimmed.matches(group).count() == 1 {
        let (_, after) = trimmed.split_once(group)?;
        if after.chars().count() == 3 {
            trimmed.chars().filter(|c| *c != group).collect()
        } else {
            trimmed.replace(group, ".")
        }
    } else {
        trimmed.chars().filter(|c| *c != group).collect()
    };
    let valid = !normal.is_empty()
        && normal.chars().enumerate().all(|(i, c)| c.is_ascii_digit() || c == '.' || (i == 0 && c == '-'));
    if !valid {
        return None;
    }
    normal.parse().ok().filter(|n: &f64| n.is_finite())
}

/// A typed number. While it has focus it shows what is being typed, and without
/// focus the formatted value, such as `R$ 1.234,50`. Text that is not a number in
/// range stays visible for fixing and leaves the value alone. Up and Down step.
///
/// The separators come from [`crate::Labels`], through [`crate::Localized`].
///
/// ```
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{NumberField, Ui};
///
/// let price = State::new(Some(1234.5));
/// let field = NumberField::new(price.binding()).decimals(2).range(0.0, 1e9).prefix("R$ ");
/// let mut ui = Ui::new(field, ravenrs_style::Theme::raven_dark());
/// ui.update();
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct NumberField {
    value: Binding<Option<f64>>,
    min: f64,
    max: f64,
    step: f64,
    decimals: usize,
    grouping: bool,
    prefix: String,
    suffix: String,
    placeholder: String,
    width: Option<f32>,
    spin_buttons: bool,
    label: Option<String>,
    on_leave: Option<Rc<dyn Fn()>>,
    state: util::EditorState,
    /// Read as money, with the framework's reading of cents, in place of a plain number.
    money: bool,
}

/// The most cents a money field takes, so every amount goes through `f64` and back exactly.
const MOST_CENTS: i64 = 1 << 50;

impl std::fmt::Debug for NumberField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NumberField").field("label", &self.label).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl NumberField {
    /// Called when the keyboard goes elsewhere after being here.
    pub fn on_leave(mut self, handler: impl Fn() + 'static) -> Self {
        self.on_leave = Some(Rc::new(handler));
        self
    }

    /// A field bound to `value`, unbounded, with no decimals; `None` is empty.
    pub fn new(value: Binding<Option<f64>>) -> Self {
        Self {
            value,
            min: f64::NEG_INFINITY,
            max: f64::INFINITY,
            step: 1.0,
            decimals: 0,
            grouping: true,
            prefix: String::new(),
            suffix: String::new(),
            placeholder: String::new(),
            width: None,
            spin_buttons: false,
            label: None,
            on_leave: None,
            state: util::EditorState::default(),
            money: false,
        }
    }

    /// A field for money held as a whole number of cents: exact, two decimals,
    /// showing `prefix`, such as `"R$ "`. It reads what is typed as the rest of the framework
    /// does (`ravenrs_criteria::Culture::parse_signed_cents`), so `1.000` is a thousand, and
    /// text that is not an amount says what to fix to screen readers. Amounts past 2⁵⁰ cents
    /// are refused, not cut.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    pub fn money(cents: Binding<Option<i64>>, prefix: impl Into<String>) -> Self {
        let value = cents.map(
            |c| c.map(|c| c as f64 / 100.0),
            |c, v: Option<f64>| match v {
                None => *c = None,
                Some(v) => {
                    let whole = (v * 100.0).round();
                    if whole.abs() <= MOST_CENTS as f64 {
                        *c = Some(whole as i64);
                    }
                }
            },
        );
        let most = MOST_CENTS as f64 / 100.0;
        let mut field = Self::new(value).decimals(2).step(1.0).prefix(prefix).range(-most, most);
        field.money = true;
        field
    }

    /// Accepts only `min..=max`.
    pub fn range(mut self, min: f64, max: f64) -> Self {
        self.min = min;
        self.max = max.max(min);
        self
    }

    /// How much Up, Down and the buttons change the value. 1 by default.
    pub fn step(mut self, step: f64) -> Self {
        self.step = step;
        self
    }

    /// Digits shown after the decimal separator without focus. 0 by default.
    pub fn decimals(mut self, decimals: usize) -> Self {
        self.decimals = decimals;
        self
    }

    /// Whether thousands are separated without focus. On by default.
    pub fn grouping(mut self, grouping: bool) -> Self {
        self.grouping = grouping;
        self
    }

    /// Text before the number without focus, such as a currency.
    pub fn prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = prefix.into();
        self
    }

    /// Text after the number without focus, such as `%`.
    pub fn suffix(mut self, suffix: impl Into<String>) -> Self {
        self.suffix = suffix.into();
        self
    }

    /// Muted text shown while the field is empty.
    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// Fixed width in logical pixels; by default the field stretches.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// The name screen readers announce. Inside a [`crate::FormField`], its label is used instead.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Shows buttons that take a step away and add one.
    pub fn spin_buttons(mut self) -> Self {
        self.spin_buttons = true;
        self
    }

    /// Turns the field off: it fades, leaves the tab order and ignores input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.state.disabled = disabled;
        self
    }

    /// Shows the value without letting it change; it can still be focused and read.
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.state.read_only = read_only;
        self
    }
}

impl View for NumberField {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let labels = cx.labels();
        let (decimal, group) = (labels.decimal_separator, labels.group_separator);
        // What was typed, with the value it was typed over; a value that changed
        // from outside since then wins over the old text.
        let draft: State<Option<(String, Option<f64>)>> = cx.use_state(|| None);
        let value = self.value.get();
        if draft.get().is_some_and(|(_, over)| over != value) {
            draft.set(None);
        }
        let plain = move |n: f64| {
            ravenrs_criteria::NumberStyle {
                decimals: fraction_digits(n),
                group: None,
                decimal,
                prefix: "",
                suffix: "",
            }
            .format(n)
        };
        let (min, max) = (self.min, self.max);
        let typed = draft.get();
        let formatted = value.map_or_else(String::new, |n| {
            ravenrs_criteria::NumberStyle {
                decimals: self.decimals,
                group: self.grouping.then_some(group),
                decimal,
                prefix: &self.prefix,
                suffix: &self.suffix,
            }
            .format(n)
        });
        // Money is read in cents by the framework's one reading; anything else as a number.
        let money = self.money.then(|| {
            Rc::new(ravenrs_criteria::Culture {
                decimal,
                group,
                ..ravenrs_criteria::Culture::named(&labels.culture)
            })
        });
        let prefix = self.prefix.trim().to_owned();
        let culture = money.clone();
        let reading = move |text: &str| -> Result<f64, Option<String>> {
            match &culture {
                Some(culture) => {
                    let bare = text.trim().strip_prefix(prefix.as_str()).unwrap_or(text);
                    let cents = culture.parse_signed_cents(bare).and_then(|cents| {
                        if cents.abs() <= MOST_CENTS {
                            Ok(cents)
                        } else {
                            Err(ravenrs_criteria::MoneyError::TooLarge)
                        }
                    });
                    #[allow(clippy::cast_precision_loss)]
                    cents.map(|cents| cents as f64 / 100.0).map_err(|error| Some(error.message(culture)))
                }
                None => parse_number(text, decimal, group).ok_or(None),
            }
        };
        let reading = Rc::new(reading);
        let problem = typed.as_ref().and_then(|(text, _)| {
            if text.trim().is_empty() {
                return None;
            }
            match reading(text) {
                Ok(n) if (min..=max).contains(&n) => None,
                Ok(_) => Some(None),
                Err(message) => Some(message),
            }
        });
        let invalid = problem.is_some();

        let (read, write, target) = (draft.clone(), draft.clone(), self.value.clone());
        let parse = reading.clone();
        let current = self.value.clone();
        let text = Binding::new(
            move || read.get().map(|(text, _)| text).or_else(|| current.get().map(plain)).unwrap_or_default(),
            move |text: String| {
                let parsed = parse(&text).ok().filter(|n| (min..=max).contains(n));
                let next = if text.trim().is_empty() { None } else { parsed.or(target.get()) };
                write.set(Some((text, next)));
                if next != target.get() {
                    target.set(next);
                }
            },
        );
        let (step, stepped, cleared) = (self.step, self.value.clone(), draft.clone());
        let bump = Rc::new(move |up: bool| {
            let base = stepped.get().unwrap_or(if min.is_finite() { min } else { 0.0 });
            let next = if up { base + step } else { base - step };
            cleared.set(None);
            stepped.set(Some(next.clamp(min, max)));
        });
        let keys = bump.clone();
        let accepts = self.state.accepts_input();
        let mut field = TextField::new(text)
            .placeholder(self.placeholder.clone())
            .disabled(self.state.disabled)
            .read_only(self.state.read_only)
            .intercept_keys(Rc::new(move |key, _| match key {
                Key::ArrowUp | Key::ArrowDown if accepts => {
                    keys(*key == Key::ArrowUp);
                    true
                }
                _ => false,
            }));
        if let Some(left) = self.on_leave.clone() {
            field = field.on_leave(move || left());
        }
        // Bad text stays on show so it can be fixed; otherwise the formatted value.
        if !invalid {
            field.idle_text = Some(formatted);
        }
        if let Some(width) = self.width {
            field = field.width(width);
        }
        let node = cx.child(&field);
        if let Some(label) = &self.label {
            cx.update_semantics(node, |s| s.name = Some(label.clone()));
        }
        if let Some(Some(message)) = problem {
            cx.update_semantics(node, |s| s.description = Some(message));
        }
        if !self.spin_buttons {
            return node;
        }
        let (down, up) = (bump.clone(), bump);
        let minus = cx.child(
            &IconButton::new(IconName::Minus)
                .label(labels.step_down.clone())
                .size(ButtonSize::Small)
                .disabled(!accepts)
                .on_click(move || down(false)),
        );
        let plus = cx.child(
            &IconButton::new(IconName::Plus)
                .label(labels.step_up.clone())
                .size(ButtonSize::Small)
                .disabled(!accepts)
                .on_click(move || up(true)),
        );
        cx.container(
            LayoutStyle {
                spacing: 4.0,
                align: Align::Center,
                align_self: Some(if self.width.is_some() { Align::Start } else { Align::Stretch }),
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &[node, minus, plus],
            Paint::None,
        )
    }
}

/// The fewest decimals that show `n` as it is, when editing it.
pub(crate) fn fraction_digits(n: f64) -> usize {
    let text = n.to_string();
    text.split_once('.').map_or(0, |(_, fraction)| fraction.len())
}

// ------------------------------------------------------------- MaskedField

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MaskSlot {
    Digit,
    Letter,
    Any,
    Literal(char),
    /// One of the field's own rules, by its place among them.
    Rule(usize),
}

/// A character of a mask that the app gives a meaning, with [`MaskedField::rule`].
#[derive(Clone)]
struct MaskRule {
    token: char,
    accepts: Rc<dyn Fn(char) -> bool>,
    optional: bool,
}

impl fmt::Debug for MaskRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MaskRule").field("token", &self.token).field("optional", &self.optional).finish()
    }
}

/// A mask read: its slots and the rules some of them follow.
struct Mask {
    slots: Vec<MaskSlot>,
    rules: Vec<MaskRule>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl MaskSlot {
    /// Whether it is for a character of the value, and not one of the mask's own.
    fn open(self) -> bool {
        !matches!(self, Self::Literal(_))
    }

    fn accepts(self, c: char, rules: &[MaskRule]) -> bool {
        match self {
            Self::Digit => c.is_ascii_digit(),
            Self::Letter => c.is_alphabetic(),
            Self::Any => c.is_alphanumeric(),
            Self::Literal(_) => false,
            Self::Rule(i) => rules.get(i).is_some_and(|r| (r.accepts)(c)),
        }
    }

    fn optional(self, rules: &[MaskRule]) -> bool {
        matches!(self, Self::Rule(i) if rules.get(i).is_some_and(|r| r.optional))
    }
}

/// `0` is a digit, `a` a letter and `*` a letter or digit. `\` makes the next
/// character plain, and any other character is shown as it is, unless the field
/// gives it a meaning of its own with [`MaskedField::rule`].
fn parse_mask(mask: &str, rules: &[MaskRule]) -> Mask {
    let mut chars = mask.chars();
    let mut slots = Vec::new();
    while let Some(c) = chars.next() {
        slots.push(if let Some(i) = rules.iter().position(|r| r.token == c) {
            MaskSlot::Rule(i)
        } else {
            match c {
                '0' => MaskSlot::Digit,
                'a' => MaskSlot::Letter,
                '*' => MaskSlot::Any,
                '\\' => MaskSlot::Literal(chars.next().unwrap_or('\\')),
                other => MaskSlot::Literal(other),
            }
        });
    }
    Mask { slots, rules: rules.to_vec() }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Mask {
    /// How many slots must be filled, and how many may be.
    fn counts(&self) -> (usize, usize) {
        let open = self.slots.iter().filter(|s| s.open());
        let optional = open.clone().filter(|s| s.optional(&self.rules)).count();
        (open.count() - optional, optional)
    }

    /// The slots that take a character when `filled` were given, in order: every required one,
    /// and the optional ones from the left, as many as the extra characters.
    fn used(&self, filled: usize) -> Vec<bool> {
        let (required, _) = self.counts();
        let mut extra = filled.saturating_sub(required);
        self.slots
            .iter()
            .map(|s| match s {
                MaskSlot::Literal(_) => false,
                s if s.optional(&self.rules) => {
                    let take = extra > 0;
                    extra = extra.saturating_sub(1);
                    take
                }
                _ => true,
            })
            .collect()
    }

    /// Whether `raw` fills every required slot.
    fn complete(&self, raw: &str) -> bool {
        raw.chars().count() >= self.counts().0
    }

    /// What the text of `filled` characters is made of, up to the last of them: the slots that
    /// take one, and the mask's own characters between them.
    fn layout(&self, filled: usize) -> Vec<MaskSlot> {
        let mut layout = Vec::new();
        let (mut left, mut end) = (filled, 0);
        for (slot, take) in self.slots.iter().zip(self.used(filled)) {
            if left == 0 {
                break;
            }
            if take {
                left -= 1;
                end = layout.len() + 1;
            } else if slot.open() {
                continue;
            }
            layout.push(*slot);
        }
        layout.truncate(end);
        layout
    }

    /// Where each of `filled` characters is in their text, and then where the text ends.
    fn places(&self, filled: usize) -> Vec<usize> {
        let layout = self.layout(filled);
        let open = layout.iter().enumerate().filter(|(_, slot)| slot.open());
        open.map(|(at, _)| at).chain([layout.len()]).collect()
    }

    /// The characters in the slots of a text in the mask's format, each with its place, or `None`
    /// for any other text. Only the place tells them from a character of the mask that a slot
    /// would take too, as the `5` of `+55 (00)`.
    fn read_by_place(&self, text: &str) -> Option<Vec<(usize, char)>> {
        let chars: Vec<char> = text.chars().collect();
        let (required, optional) = self.counts();
        let layout = (0..=required + optional).map(|n| self.layout(n)).find(|l| l.len() == chars.len())?;
        let mut held = Vec::new();
        for (at, (slot, c)) in layout.iter().zip(chars).enumerate() {
            match slot {
                MaskSlot::Literal(own) if *own == c => {}
                slot if slot.accepts(c, &self.rules) => held.push((at, c)),
                _ => return None,
            }
        }
        Some(held)
    }

    /// The characters of `text` that go in the slots past the ones `kept` fills, each with its
    /// place. What the slots refuse is left out, so a text with or without the mask's own
    /// characters gives the same.
    fn pick(&self, kept: &str, text: &str) -> Vec<(usize, char)> {
        let open: Vec<MaskSlot> = self.slots.iter().copied().filter(|s| s.open()).collect();
        let skipped = kept.chars().count();
        let mut picked = Vec::new();
        let mut next = 0;
        for (at, c) in kept.chars().chain(text.chars()).enumerate() {
            let takes = |slot: &usize| open[*slot].accepts(c, &self.rules);
            // An optional slot that refuses the character is passed by if the next one takes it.
            let slot = (next..open.len()).find(|slot| takes(slot) || !open[*slot].optional(&self.rules));
            if let Some(slot) = slot.filter(takes) {
                next = slot + 1;
                if at >= skipped {
                    picked.push((at - skipped, c));
                }
            }
        }
        picked
    }

    /// The characters of `text` that the slots take, each with its place.
    fn read(&self, text: &str) -> Vec<(usize, char)> {
        self.read_by_place(text).unwrap_or_else(|| self.pick("", text))
    }

    /// Whether every character of `raw` has a slot that takes it.
    fn holds(&self, raw: &str) -> bool {
        mask_extract(self, &mask_fill(self, raw)) == raw
    }

    /// Puts in the mask's format what a key did: it found `old` and the cursor `before`, and left
    /// `text` and a caret at `caret`. `None` when the key has nothing to do: there is no character
    /// to put in or take out, or those after it would no longer have a slot.
    fn retype(&self, old: &str, before: Cursor, text: &str, caret: usize) -> Option<(String, usize)> {
        // The key put `typed` where `from..to` of the old text was.
        let start = before.selection().map_or(before.caret, |(start, _)| start);
        let from = start.min(caret);
        let to = old.chars().count() + caret - text.chars().count();
        let typed: String = text.chars().skip(from).take(caret - from).collect();
        let held = self.read(old);
        let held_before = |at: usize| held.partition_point(|(place, _)| *place < at);
        let (mut first, mut last) = (held_before(from), held_before(to));
        if typed.is_empty() && first == last && before.selection().is_none() {
            // Only the mask's own characters went, and they come back: the key is for the
            // character past them, before the caret with Backspace and after it with Delete.
            if from < start {
                first = first.checked_sub(1)?;
            } else {
                last = Some(last + 1).filter(|last| *last <= held.len())?;
            }
        }
        let chars = |held: &[(usize, char)]| held.iter().map(|(_, c)| *c).collect::<String>();
        let (head, tail) = (chars(&held[..first]), chars(&held[last..]));
        let settle = |middle: &str| {
            let raw = format!("{head}{middle}{tail}");
            self.holds(&raw).then(|| (mask_fill(self, &raw), self.places(raw.chars().count())))
        };
        if typed.is_empty() {
            let (shown, places) = settle("")?;
            // The caret stays where it was, between the characters now around it.
            let at = if first < last { from.min(held[first].0) } else { from };
            let after = first.checked_sub(1).map_or(0, |n| places[n] + 1);
            return Some((shown, at.clamp(after, places[first])));
        }
        let picked = if head.is_empty() { self.read(&typed) } else { self.pick(&head, &typed) };
        // As many as fit without pushing out what comes after them. The caret goes where the next
        // character does, past the mask's own.
        (1..=picked.len()).rev().find_map(|n| {
            let (shown, places) = settle(&chars(&picked[..n]))?;
            Some((shown, places[first + n]))
        })
    }

    /// Where a caret at `at` in the text of `filled` characters goes, when the mask was `before`:
    /// beside the same character.
    fn follow(&self, before: &Mask, filled: usize, at: usize) -> usize {
        let (was, now) = (before.places(filled), self.places(filled));
        let passed = was.partition_point(|place| *place < at);
        match now.get(passed) {
            _ if at == 0 => 0,
            Some(place) if passed + 1 < was.len() => *place,
            _ => usize::MAX,
        }
    }
}

/// Pulls what the slots accept out of text in the mask's format, or any text.
fn mask_extract(mask: &Mask, text: &str) -> String {
    mask.read(text).into_iter().map(|(_, c)| c).collect()
}

/// Puts `raw` in the mask, stopping where it runs out.
fn mask_fill(mask: &Mask, raw: &str) -> String {
    let mut chars = raw.chars();
    let layout = mask.layout(raw.chars().count());
    let shown = |slot: MaskSlot| if let MaskSlot::Literal(own) = slot { Some(own) } else { chars.next() };
    layout.into_iter().filter_map(shown).collect()
}

/// A text input that follows a pattern, such as `(00) 00000-0000`, in which `0`
/// is a digit, `a` a letter and `*` either; `\` makes the next character plain.
/// The binding holds only what was typed, without the pattern's own characters,
/// unless [`Self::keep_literals`] asks for them. [`Self::rule`] and [`Self::optional_rule`]
/// give characters of the pattern a meaning of the field's own, such as a slot that may stay
/// empty, and [`Self::complete`] says when every slot that must be filled is.
///
/// Typing, deleting and pasting in the middle leave the caret beside the same character, past the
/// pattern's own. No key pushes out what was typed after it: in a full pattern, or where a
/// character would be left without a slot that takes it, the key changes nothing. Over a
/// selection, it takes the selection's place.
///
/// ```
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{MaskedField, Ui};
///
/// let phone = State::new(String::from("11987654321"));
/// let field = MaskedField::new(phone.binding(), "(00) 00000-0000");
/// let mut ui = Ui::new(field, ravenrs_style::Theme::raven_dark());
/// ui.update();
/// ```
#[derive(Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct MaskedField {
    value: Binding<String>,
    mask: String,
    keep_literals: bool,
    placeholder: Option<String>,
    width: Option<f32>,
    label: Option<String>,
    state: util::EditorState,
    rules: Vec<MaskRule>,
    complete: Option<Binding<bool>>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl MaskedField {
    /// A field bound to `value`, following `mask`.
    pub fn new(value: Binding<String>, mask: impl Into<String>) -> Self {
        Self {
            value,
            mask: mask.into(),
            keep_literals: false,
            placeholder: None,
            width: None,
            label: None,
            state: util::EditorState::default(),
            rules: Vec::new(),
            complete: None,
        }
    }

    /// Makes `token` a slot of the pattern that takes the characters `accepts` lets through, in
    /// place of what it means by default (a plain character, or `0`, `a` and `*`). Only this
    /// field reads it so: other masks keep their meaning.
    pub fn rule(mut self, token: char, accepts: impl Fn(char) -> bool + 'static) -> Self {
        self.rules.retain(|r| r.token != token);
        self.rules.push(MaskRule { token, accepts: Rc::new(accepts), optional: false });
        self
    }

    /// Like [`Self::rule`], for a slot that may stay empty, as the ninth digit of a phone: the
    /// optional slots take characters from the left, once every slot that must be filled has
    /// one.
    pub fn optional_rule(mut self, token: char, accepts: impl Fn(char) -> bool + 'static) -> Self {
        self.rules.retain(|r| r.token != token);
        self.rules.push(MaskRule { token, accepts: Rc::new(accepts), optional: true });
        self
    }

    /// Keeps here whether every slot that must be filled is: `false` while typing is not wrong,
    /// only not done yet. [`FormField::complete`](crate::FormField::complete) takes the same
    /// binding, to say so once the field is left.
    pub fn complete(mut self, complete: Binding<bool>) -> Self {
        self.complete = Some(complete);
        self
    }

    /// The name screen readers announce. Inside a [`crate::FormField`], its label is used instead.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The binding holds the text as shown, with the pattern's own characters.
    pub fn keep_literals(mut self) -> Self {
        self.keep_literals = true;
        self
    }

    /// Muted text shown while empty; by default the pattern with `_` in its slots.
    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = Some(text.into());
        self
    }

    /// Fixed width in logical pixels; by default the field stretches.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Turns the field off: it fades, leaves the tab order and ignores input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.state.disabled = disabled;
        self
    }

    /// Shows the value without letting it change; it can still be focused and read.
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.state.read_only = read_only;
        self
    }
}

impl View for MaskedField {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let mask = Rc::new(parse_mask(&self.mask, &self.rules));
        let hint = self.placeholder.clone().unwrap_or_else(|| {
            mask.slots
                .iter()
                .filter(|s| !s.optional(&mask.rules))
                .map(|s| if let MaskSlot::Literal(l) = s { *l } else { '_' })
                .collect::<String>()
        });
        let (read, write) = (self.value.clone(), self.value.clone());
        let keep = self.keep_literals;
        let value = self.value.get();
        let raw = if keep { mask_extract(&mask, &value) } else { value };
        if let Some(complete) = &self.complete {
            let done = mask.complete(&raw);
            if complete.get() != done {
                complete.set(done);
            }
        }
        // In another mask, the caret stays beside the same character.
        let cursor = cx.use_state(|| Cursor::at(usize::MAX));
        let last = cx.use_state(|| mask.clone());
        let before = last.peek().clone();
        if before.slots != mask.slots {
            let filled = raw.chars().count();
            let follow = |at: usize| mask.follow(&before, filled, at);
            cursor.update(|c| *c = Cursor { caret: follow(c.caret), anchor: c.anchor.map(follow) });
            last.set(mask.clone());
        }
        let (from_raw, to_raw, typing) = (mask.clone(), mask.clone(), mask);
        let told = self.complete.clone();
        let shown = Binding::new(
            move || {
                let value = read.get();
                let raw = if keep { mask_extract(&from_raw, &value) } else { value };
                mask_fill(&from_raw, &raw)
            },
            move |text: String| {
                let raw = mask_extract(&to_raw, &text);
                if let Some(told) = &told {
                    let done = to_raw.complete(&raw);
                    if told.get() != done {
                        told.set(done);
                    }
                }
                let next = if keep { mask_fill(&to_raw, &raw) } else { raw };
                if next != write.get() {
                    write.set(next);
                }
            },
        );
        let mut field = TextField::new(shown)
            .placeholder(hint)
            .disabled(self.state.disabled)
            .read_only(self.state.read_only)
            .cursor(cursor)
            .reformat(Rc::new(move |old, before, text, cursor| {
                (*text, *cursor) = match typing.retype(old, before, text, cursor.caret) {
                    Some((shown, caret)) => (shown, Cursor::at(caret)),
                    None => (old.to_owned(), before),
                };
            }));
        if let Some(width) = self.width {
            field = field.width(width);
        }
        let node = cx.child(&field);
        if let Some(label) = &self.label {
            cx.update_semantics(node, |s| s.name = Some(label.clone()));
        }
        node
    }
}

// ------------------------------------------------------------ Time editors

/// A time of day, with no date or time zone.
///
/// ```
/// use ravenrs_widgets::Time;
///
/// let t = Time::new(9, 30).unwrap();
/// assert_eq!(t.to_string(), "09:30");
/// assert!(Time::new(24, 0).is_none());
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Time {
    hour: u8,
    minute: u8,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Time {
    /// Returns `None` for an impossible time.
    pub fn new(hour: u8, minute: u8) -> Option<Self> {
        (hour < 24 && minute < 60).then_some(Self { hour, minute })
    }

    /// The hour, from 0 to 23.
    pub fn hour(self) -> u8 {
        self.hour
    }

    /// The minute, from 0 to 59.
    pub fn minute(self) -> u8 {
        self.minute
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.hour, self.minute)
    }
}

/// A date and a time of day, with no time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct DateTime {
    /// The day.
    pub date: Date,
    /// The time on that day.
    pub time: Time,
}

/// A 24-hour time field: type it, or choose from a list in steps of
/// [`Self::step_minutes`].
///
/// ```
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{Time, TimePicker, Ui};
///
/// let at = State::new(Time::new(9, 30));
/// let mut ui = Ui::new(TimePicker::new(at.binding()), ravenrs_style::Theme::raven_dark());
/// ui.update();
/// ```
#[derive(Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct TimePicker {
    value: Binding<Option<Time>>,
    step: u16,
    width: f32,
    label: Option<String>,
    state: util::EditorState,
    min: Option<Time>,
    max: Option<Time>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl TimePicker {
    /// A picker bound to `value`; `None` is empty.
    pub fn new(value: Binding<Option<Time>>) -> Self {
        Self {
            value,
            step: 30,
            width: 120.0,
            label: None,
            state: util::EditorState::default(),
            min: None,
            max: None,
        }
    }

    /// The first and the last time that can be chosen, both included: the list offers only those,
    /// and a time typed outside them is not taken. A value outside them set by the app is shown as
    /// it is, and screen readers hear it is outside.
    pub fn range(mut self, min: Option<Time>, max: Option<Time>) -> Self {
        self.min = min;
        self.max = max;
        self
    }

    /// The minutes between the times in the list. 30 by default.
    pub fn step_minutes(mut self, minutes: u16) -> Self {
        self.step = minutes.clamp(1, 720);
        self
    }

    /// The name screen readers announce. Inside a [`crate::FormField`], its label is used instead.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Field width in logical pixels. 120 by default.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Turns the picker off: it fades, leaves the tab order and ignores input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.state.disabled = disabled;
        self
    }

    /// Shows the time without letting it change; it can still be focused and read.
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.state.read_only = read_only;
        self
    }
}

/// Reads the four digits a time field holds, once they are all there.
fn time_from_digits(digits: &str) -> Option<Time> {
    if digits.len() != 4 {
        return None;
    }
    Time::new(digits[..2].parse().ok()?, digits[2..].parse().ok()?)
}

impl View for TimePicker {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let open: State<bool> = cx.use_state(|| false);
        // Unfinished digits live here until they make a time.
        let draft: State<Option<String>> = cx.use_state(|| None);
        let labels = cx.labels();
        let (min, max) = (self.min, self.max);
        let allowed = move |t: Time| min.is_none_or(|m| t >= m) && max.is_none_or(|m| t <= m);
        let (read, write, target, value) =
            (draft.clone(), draft.clone(), self.value.clone(), self.value.clone());
        let digits = Binding::new(
            move || {
                read.get().unwrap_or_else(|| {
                    value.get().map_or_else(String::new, |t| format!("{:02}{:02}", t.hour, t.minute))
                })
            },
            move |text: String| {
                // A time outside the limits stays as typed, and is not taken.
                let time = time_from_digits(&text).filter(|t| allowed(*t));
                write.set(if time.is_some() || text.is_empty() { None } else { Some(text.clone()) });
                if time.is_some() || text.is_empty() {
                    target.set(time);
                }
            },
        );
        let mut field = MaskedField::new(digits, "00:00")
            .width(self.width)
            .disabled(self.state.disabled)
            .read_only(self.state.read_only);
        if let Some(label) = &self.label {
            field = field.label(label.clone());
        }
        let field = cx.child(&field);
        let accepts = self.state.accepts_input();
        let toggle = open.clone();
        let button = cx.child(
            &IconButton::new(IconName::Clock)
                .label(labels.pick_time.clone())
                .disabled(!accepts)
                .on_click(move || toggle.update(|o| *o = !*o)),
        );
        let node = cx.container(
            LayoutStyle {
                spacing: 4.0,
                align: Align::Center,
                align_self: Some(Align::Fit),
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &[field, button],
            Paint::None,
        );
        if let Some(outside) = self.value.get().filter(|t| !allowed(*t)) {
            let mut semantics = Semantics::new(Role::Group).description(labels.time_out_of_range.clone());
            if let Some(label) = &self.label {
                semantics = semantics.name(label.clone());
            }
            cx.semantics(node, semantics.value(outside.to_string()));
        }
        if open.get() && accepts {
            let slots: Vec<Time> = (0..24 * 60)
                .step_by(self.step as usize)
                .filter_map(|m: u16| Time::new((m / 60) as u8, (m % 60) as u8))
                .filter(|t| allowed(*t))
                .collect();
            let options: Vec<String> = slots.iter().map(Time::to_string).collect();
            let chosen = self.value.clone();
            let near = self.value.get().map_or(0, |t| slots.iter().rposition(|s| *s <= t).unwrap_or(0));
            let (clear, closing) = (draft, open.clone());
            let selected = Binding::new(
                move || near,
                move |i: usize| {
                    clear.set(None);
                    chosen.set(slots.get(i).copied());
                },
            );
            let close: Rc<dyn Fn()> = Rc::new(move || closing.set(false));
            let list = Options { options: &options, selected, close: close.clone(), width: self.width };
            cx.overlay(node, Placement::Below, &list, Some(close));
        }
        node
    }
}

/// A [`DatePicker`] beside a [`TimePicker`], over one value. Picking a date first
/// sets the time to midnight, and clearing the time clears both.
#[derive(Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct DateTimePicker {
    value: Binding<Option<DateTime>>,
    month: Date,
    step: u16,
    label: Option<String>,
    state: util::EditorState,
    min: Option<DateTime>,
    max: Option<DateTime>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl DateTimePicker {
    /// `month` is shown when no date is selected yet.
    pub fn new(value: Binding<Option<DateTime>>, month: Date) -> Self {
        Self {
            value,
            month,
            step: 30,
            label: None,
            state: util::EditorState::default(),
            min: None,
            max: None,
        }
    }

    /// The first and the last moment that can be chosen, both included: its calendar offers the
    /// days between them, and on the first and the last day its times start or end there.
    pub fn range(mut self, min: Option<DateTime>, max: Option<DateTime>) -> Self {
        self.min = min;
        self.max = max;
        self
    }

    /// The name screen readers announce. Both of its fields use it.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The minutes between the times in the list. 30 by default.
    pub fn step_minutes(mut self, minutes: u16) -> Self {
        self.step = minutes.clamp(1, 720);
        self
    }

    /// Turns the picker off: it fades, leaves the tab order and ignores input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.state.disabled = disabled;
        self
    }

    /// Shows the value without letting it change; it can still be focused and read.
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.state.read_only = read_only;
        self
    }
}

impl View for DateTimePicker {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let date = self.value.map(
            |v| v.map(|v| v.date),
            |v, date: Option<Date>| {
                *v = date.map(|date| DateTime { date, time: v.map_or_else(Time::default, |old| old.time) });
            },
        );
        let time = self.value.map(
            |v| v.map(|v| v.time),
            |v, time: Option<Time>| {
                *v = match (*v, time) {
                    (Some(old), Some(time)) => Some(DateTime { date: old.date, time }),
                    _ => None,
                };
            },
        );
        let chosen = self.value.get().map(|v| v.date);
        let mut day = DatePicker::new(date, self.month)
            .fill()
            .range(self.min.map(|m| m.date), self.max.map(|m| m.date))
            .disabled(self.state.disabled)
            .read_only(self.state.read_only);
        // On the first and the last day, the times start and end with the limits.
        let earliest = self.min.filter(|m| Some(m.date) == chosen).map(|m| m.time);
        let latest = self.max.filter(|m| Some(m.date) == chosen).map(|m| m.time);
        let mut hour = TimePicker::new(time)
            .step_minutes(self.step)
            .range(earliest, latest)
            .disabled(self.state.disabled)
            .read_only(self.state.read_only);
        if let Some(label) = &self.label {
            day = day.label(label.clone());
            hour = hour.label(label.clone());
        }
        let (day, hour) =
            (cx.child(&VStack::new((day,)).spacing(0.0).align(Align::Stretch).grow(1.0)), cx.child(&hour));
        cx.container(
            LayoutStyle {
                spacing: 8.0,
                align: Align::Center,
                align_self: Some(Align::Stretch),
                wrap: true,
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &[day, hour],
            Paint::None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by_char(s: &str) -> f32 {
        s.chars().count() as f32 * 10.0
    }

    fn pieces(text: &str, width: f32) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        wrap_lines(text, width, by_char).iter().map(|&(a, b)| chars[a..b].iter().collect()).collect()
    }

    #[test]
    fn lines_break_at_line_breaks_and_after_spaces() {
        assert_eq!(pieces("", 100.0), [""]);
        assert_eq!(pieces("one\ntwo", 100.0), ["one", "two"]);
        assert_eq!(pieces("one\n", 100.0), ["one", ""]);
        assert_eq!(pieces("\n\n", 100.0), ["", "", ""]);
        assert_eq!(pieces("aaaa bbbb cccc", 100.0), ["aaaa bbbb ", "cccc"]);
    }

    #[test]
    fn a_word_wider_than_the_line_is_cut() {
        assert_eq!(pieces("abcdefghijkl", 50.0), ["abcde", "fghij", "kl"]);
        assert_eq!(pieces("hi abcdefghijkl yo", 50.0), ["hi ", "abcde", "fghij", "kl yo"]);
    }

    #[test]
    fn lines_cover_every_char_but_the_breaks() {
        let text = "the quick brown fox\njumps over\n\nthe lazy dog";
        let lines = wrap_lines(text, 70.0, by_char);
        let count: usize = lines.iter().map(|(a, b)| b - a).sum();
        assert_eq!(count + text.matches('\n').count(), text.chars().count());
        assert!(lines.windows(2).all(|w| w[0].1 <= w[1].0));
    }

    #[test]
    fn numbers_in_both_ways_of_writing_them() {
        let pt = |s| parse_number(s, ',', '.');
        assert_eq!(pt("1.234,50"), Some(1234.5));
        assert_eq!(pt("12,5"), Some(12.5));
        assert_eq!(pt("12.5"), Some(12.5), "a dot that cannot be thousands is the decimal");
        assert_eq!(pt("1.234"), Some(1234.0), "three digits after it are thousands");
        assert_eq!(pt("-3"), Some(-3.0));
        assert_eq!(pt(" 7 "), Some(7.0));
        for bad in ["", "abc", "1-2", "1,2,3", "--1", "1e5"] {
            assert_eq!(pt(bad), None, "{bad}");
        }
        let en = |s| parse_number(s, '.', ',');
        assert_eq!(en("1,234.50"), Some(1234.5));
        assert_eq!(en("12,5"), Some(12.5));
    }

    #[test]
    fn masks_fill_and_extract() {
        let phone = parse_mask("(00) 00000-0000", &[]);
        assert_eq!(mask_fill(&phone, "11987654321"), "(11) 98765-4321");
        assert_eq!(mask_fill(&phone, "119"), "(11) 9");
        assert_eq!(mask_fill(&phone, ""), "");
        assert_eq!(mask_extract(&phone, "(11) 98765-4321"), "11987654321");
        assert_eq!(mask_extract(&phone, "11x9"), "119", "what a slot refuses is skipped");
        assert_eq!(mask_extract(&phone, "(11) 98765-43219999"), "11987654321", "no more than it holds");
        let plate = parse_mask("aaa-0*00", &[]);
        assert_eq!(mask_extract(&plate, "ABC1D23"), "ABC1D23");
        assert_eq!(mask_fill(&plate, "ABC1D23"), "ABC-1D23");
        assert_eq!(
            parse_mask(r"\0-0", &[]).slots,
            [MaskSlot::Literal('0'), MaskSlot::Literal('-'), MaskSlot::Digit]
        );
    }

    #[test]
    fn masks_take_rules_of_their_own_and_optional_slots() {
        let ninth = |c: char| c.is_ascii_digit();
        let rules = [MaskRule { token: '9', accepts: Rc::new(ninth), optional: true }];
        let phone = parse_mask("(00) 90000-0000", &rules);
        assert_eq!(phone.counts(), (10, 1));
        assert_eq!(mask_fill(&phone, "1198765432"), "(11) 9876-5432", "the optional slot stays empty");
        assert_eq!(mask_fill(&phone, "11987654321"), "(11) 98765-4321", "and takes the extra digit");
        assert!(!phone.complete("119876543"));
        assert!(phone.complete("1198765432"));
        assert_eq!(mask_extract(&phone, "(11) 98765-4321"), "11987654321");
        let vowel =
            [MaskRule { token: 'v', accepts: Rc::new(|c| "aeiouáéíóú".contains(c)), optional: false }];
        let word = parse_mask("v-v", &vowel);
        assert_eq!(mask_extract(&word, "xáyé"), "áé", "a rule takes Unicode it allows");
        assert_eq!(mask_fill(&word, "áé"), "á-é");
        assert_eq!(
            parse_mask(r"\v", &vowel).slots,
            [MaskSlot::Literal('v')],
            "an escape keeps the token plain"
        );
        assert_eq!(parse_mask("aa", &[]).counts(), (2, 0), "a mask without rules means what it did");
    }

    #[test]
    fn the_characters_of_a_text_in_the_mask_are_told_by_their_place() {
        let phone = parse_mask("+55 (00) 0000", &[]);
        assert_eq!(mask_extract(&phone, "+55 (11) 9876"), "119876", "the country's digits are the mask's");
        assert_eq!(mask_extract(&phone, "+55 (1"), "1");
        assert_eq!(mask_extract(&phone, "119876"), "119876", "any other text goes in the slots");
        let code = parse_mask(r"\0\0-00", &[]);
        assert_eq!(mask_extract(&code, "00-12"), "12");
        assert_eq!(code.places(2), [3, 4, 5], "of each character, and of the end");
        let ninth = [MaskRule { token: '9', accepts: Rc::new(|c: char| c.is_ascii_digit()), optional: true }];
        let phone = parse_mask("(00) 90000-0000", &ninth);
        assert_eq!(mask_extract(&phone, "11.98765.4321"), "11987654321", "a dot fills no optional slot");
    }

    /// What `key` does to a text of `mask`, where `|` is the caret, or two of them a selection.
    /// `None` when the mask takes the key back.
    fn press(mask: &Mask, shown: &str, key: Key) -> Option<String> {
        let old = shown.replace('|', "");
        let anchor = shown.chars().position(|c| c == '|').expect("a caret");
        let caret = anchor + shown.chars().skip(anchor + 1).position(|c| c == '|').unwrap_or(0);
        let before = Cursor { caret, anchor: Some(anchor) };
        let (mut text, mut cursor) = (old.clone(), before);
        edit(&mut text, &mut cursor, &key, Modifiers::default(), None);
        let (text, caret) = mask.retype(&old, before, &text, cursor.caret)?;
        let at = byte_index(&text, caret);
        Some(format!("{}|{}", &text[..at], &text[at..]))
    }

    fn typed(text: &str) -> Key {
        Key::Character(text.to_owned())
    }

    #[test]
    fn a_key_in_a_mask_leaves_the_caret_beside_the_same_character() {
        let phone = parse_mask("(00) 00000-0000", &[]);
        for (shown, key, then) in [
            ("|(11) 98", typed("2"), "(2|1) 198"),
            ("(1|1) 98", typed("2"), "(12) |198"),
            ("(11) 98765|-|432", typed("0"), "(11) 98765-0|432"),
            ("(11) 98765|-|4321", Key::Backspace, "(11) 98765|-4321"),
            ("|(11) 98|", typed("(21) 9"), "(21) 9|"),
            ("|(11) 98|", Key::Backspace, "|"),
        ] {
            assert_eq!(press(&phone, shown, key).as_deref(), Some(then), "{shown}");
        }
        let vowel =
            [MaskRule { token: 'v', accepts: Rc::new(|c| "aeiouáéíóú".contains(c)), optional: false }];
        let word = parse_mask("v-v-v", &vowel);
        assert_eq!(press(&word, "á-|í", typed("éó")).as_deref(), Some("á-é-|í"), "as many as fit");
        assert_eq!(press(&word, "á|-é|-í", typed("ú")).as_deref(), Some("á-ú-|í"));
    }

    #[test]
    fn a_mask_takes_back_a_key_that_would_cost_another_character() {
        let phone = parse_mask("(00) 00000-0000", &[]);
        assert_eq!(press(&phone, "(11) 98765|-|4321", typed("0")), None, "no slot is left for it");
        assert_eq!(press(&phone, "(|11) 98", Key::Backspace), None, "there is only the mask's own before");
        let plate = parse_mask("aaa-0*00", &[]);
        assert_eq!(press(&plate, "A|BC-1D23", Key::Backspace), None, "the 1 would go where a letter does");
        assert_eq!(press(&plate, "ABC-1D|23", Key::Backspace).as_deref(), Some("ABC-1|23"));
        assert_eq!(press(&plate, "|A|BC-1D23", typed("X")).as_deref(), Some("X|BC-1D23"));
    }

    #[test]
    fn a_caret_follows_its_character_to_another_mask() {
        let (person, company) = (parse_mask("000.000.000-00", &[]), parse_mask("00.000.000/0000-00", &[]));
        assert_eq!(company.follow(&person, 11, 0), 0);
        assert_eq!(company.follow(&person, 11, 4), 4, "after the third digit, past the dot");
        assert_eq!(company.follow(&person, 11, 11), 12, "after the ninth");
        assert_eq!(company.follow(&person, 11, 14), usize::MAX, "the end stays the end");
    }

    #[test]
    fn four_digits_make_a_time() {
        assert_eq!(time_from_digits("0930"), Time::new(9, 30));
        assert_eq!(time_from_digits("093"), None);
        assert_eq!(time_from_digits("2460"), None);
    }
}
