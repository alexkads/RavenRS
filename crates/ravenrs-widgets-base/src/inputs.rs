//! Form controls bound to state through [`Binding`].

use std::rc::Rc;

use ravenrs_core::{
    AccessAction, Border, Color, CursorIcon, Effect, Insets, Key, LinearGradient, Point, Quad, Rect, Role,
    Scene, Shadow, Toggled,
};
use ravenrs_layout::{Align, Axis, Justify, LayoutStyle};
use ravenrs_reactive::Binding;
use ravenrs_style::{Semantic, TextStyle, Theme, Weight};

use crate::context::{BuildCx, DragPhase, NodeId, Paint, QuadPaint, Semantics, WidgetId};
use crate::{IconName, Motion, View, ViewExt, motion, util};

fn row(cx: &mut BuildCx<'_>, children: &[NodeId]) -> NodeId {
    let style = LayoutStyle {
        spacing: 10.0,
        align: Align::Center,
        align_self: Some(Align::Fit),
        ..LayoutStyle::stack(Axis::Horizontal)
    };
    cx.container(style, children, Paint::None)
}

fn make_interactive(cx: &mut BuildCx<'_>, node: NodeId, radius: f32, on_click: Rc<dyn Fn()>) {
    cx.on_click(node, on_click);
    cx.focusable(node, radius);
    cx.cursor(node, CursorIcon::Pointer);
}

/// Option of a single-choice group (radio buttons, segments): arrow keys select
/// and focus the neighbor, following the WAI-ARIA radio group pattern.
struct ChoiceOption {
    roving: util::Roving,
    selected: Binding<usize>,
    /// The state of the whole group.
    state: util::EditorState,
    /// Which options can be chosen, by index.
    available: Rc<[bool]>,
}

/// The option the arrows reach from `from`, going `forward` and skipping those that cannot be
/// chosen, wrapping around; `None` when no other one can.
fn next_available(available: &[bool], from: usize, forward: bool) -> Option<usize> {
    let count = available.len();
    (1..=count)
        .map(|step| if forward { (from + step) % count } else { (from + count * 2 - step) % count })
        .find(|&i| available[i])
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ChoiceOption {
    fn index(&self) -> usize {
        self.roving.index
    }

    /// Whether this option can be chosen now.
    fn open(&self) -> bool {
        self.state.accepts_input() && self.available.get(self.index()).copied().unwrap_or(false)
    }

    /// The state this option is drawn and announced with.
    fn own_state(&self) -> util::EditorState {
        let available = self.available.get(self.index()).copied().unwrap_or(false);
        util::EditorState { disabled: self.state.disabled || !available, read_only: self.state.read_only }
    }

    fn wire(&self, cx: &mut BuildCx<'_>, node: NodeId, radius: f32) {
        let index = self.index();
        if self.own_state().disabled {
            // Off: out of the tab order and of every input.
            return;
        }
        if self.roving.focus_to.take(index) {
            cx.request_focus_node(node);
        }
        cx.focusable(node, radius);
        if self.open() {
            let selected = self.selected.clone();
            cx.on_click(node, Rc::new(move || selected.set(index)));
            cx.cursor(node, CursorIcon::Pointer);
            let chosen = self.selected.clone();
            cx.on_access(node, &[AccessAction::Select], move |_, _| {
                chosen.set(index);
                true
            });
        }
        // The arrows go over what cannot be chosen; read only, they move the focus and choose nothing.
        let (available, focus_to, selected, choose) = (
            self.available.clone(),
            self.roving.focus_to.clone(),
            self.selected.clone(),
            self.state.accepts_input(),
        );
        cx.on_key(
            node,
            Rc::new(move |key, _| {
                let target = match key {
                    Key::ArrowRight | Key::ArrowDown => next_available(&available, index, true),
                    Key::ArrowLeft | Key::ArrowUp => next_available(&available, index, false),
                    Key::Home => available.iter().position(|a| *a),
                    Key::End => available.iter().rposition(|a| *a),
                    _ => return false,
                };
                let Some(target) = target else { return true };
                focus_to.request(target);
                if choose {
                    selected.set(target);
                }
                true
            }),
        );
    }
}

/// An on/off switch.
#[derive(Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Toggle {
    value: Binding<bool>,
    label: Option<String>,
    accessible_name: Option<String>,
    small: bool,
    state: util::EditorState,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Toggle {
    /// A switch bound to `value`.
    pub fn new(value: Binding<bool>) -> Self {
        Self { value, label: None, accessible_name: None, small: false, state: util::EditorState::default() }
    }

    /// What a screen reader and a test call it, as "Ligar docker", with no text on the screen: for
    /// a switch in a cell of a grid, where the row already says what it is about. A visible
    /// [`label`](Self::label) stays as it is; this one is what is read.
    pub fn accessible_name(mut self, name: impl Into<String>) -> Self {
        self.accessible_name = Some(name.into());
        self
    }

    /// A smaller switch, 32 by 18 logical pixels instead of 40 by 24, for dense lists.
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// Text after the switch; clicking it toggles too.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Turns the control off: it fades, leaves the tab order and ignores input.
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

impl View for Toggle {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let on = self.value.get();
        let state = self.state;
        let hovered = cx.is_hovered() && state.accepts_input();
        let track = if on {
            theme.color(if hovered { Semantic::AccentHover } else { Semantic::Accent })
        } else {
            theme.color(Semantic::Control).lerp(theme.color(Semantic::Ink), if hovered { 0.08 } else { 0.0 })
        };
        let track = state.fill(track);
        let border =
            (!on).then(|| Border { width: 1.0, color: state.ink(theme.color(Semantic::ControlBorder)) });
        let (track_width, track_height, knob, inset) =
            if self.small { (32.0, 18.0, 14.0, 2.0) } else { (40.0, 24.0, 18.0, 3.0) };
        // The thumb stretches while held and glides from one end to the other. Only its place
        // inside the track eases, never its place on the screen: a switch that a grid or a page
        // lays out again (a column that settles, a row that comes into view) stays where it is
        // instead of sliding in from where the layout first put it.
        let thumb_width = if cx.is_pressed() && state.accepts_input() { knob + 4.0 } else { knob };
        let travel = track_width - 2.0 * inset - thumb_width;
        let offset = cx.animated(if on { travel } else { 0.0 }, theme.motion.snappy).clamp(0.0, travel);
        let thumb = cx.container(
            LayoutStyle { width: Some(thumb_width), height: Some(knob), ..LayoutStyle::leaf() },
            &[],
            Paint::Quad(QuadPaint {
                corner_radius: knob / 2.0,
                shadow: Some(Shadow {
                    offset: Point::new(0.0, 1.0),
                    blur: 3.0,
                    color: Color::rgba(0.0, 0.0, 0.0, 0.3),
                }),
                ..QuadPaint::new(state.ink(Color::WHITE))
            }),
        );
        let switch = cx.container(
            LayoutStyle {
                width: Some(track_width),
                height: Some(track_height),
                padding: Insets { left: inset + offset, ..Insets::uniform(inset) },
                justify: Justify::Start,
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &[thumb],
            Paint::Quad(QuadPaint { corner_radius: track_height / 2.0, border, ..QuadPaint::new(track) }),
        );
        motion::control(cx, switch);
        let mut children = vec![switch];
        if let Some(label) = &self.label {
            children.push(util::label(
                cx,
                label,
                TextStyle::Body,
                None,
                state.ink(theme.color(Semantic::Ink)),
            ));
        }
        let node = row(cx, &children);
        let semantics = Semantics::new(Role::Switch).toggled(on);
        let semantics = match &self.accessible_name {
            Some(name) => semantics.name(name.clone()),
            None => semantics,
        };
        cx.semantics(node, state.semantics(semantics));
        if state.accepts_input() {
            let value = self.value.clone();
            make_interactive(cx, node, 8.0, Rc::new(move || value.update(|v| *v = !*v)));
        } else if !state.disabled {
            cx.focusable(node, 8.0);
        }
        node
    }
}

/// A check box with a label.
///
/// It has three looks: off, on and mixed (a dash), which screen readers hear as "partly
/// checked". Mixed comes two ways, never to be confused:
///
/// - **Computed** ([`Checkbox::mixed`]): a "select all" over children some of which are
///   checked. The value stays a `bool`; clicking or pressing Space on a mixed box checks it,
///   and the app checks every child. Off and on then alternate as usual.
/// - **Editable** ([`Checkbox::optional`]): a field whose answer may be unknown, as a yes, no or
///   "not said" of a model. Each click or Space goes from unknown to on, to off, and back to
///   unknown.
///
/// Disabled ignores every input and leaves the tab order; read only keeps the focus and the
/// value read aloud, and changes nothing.
#[derive(Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Checkbox {
    value: CheckValue,
    mixed: bool,
    label: String,
    leading: Option<f32>,
    state: util::EditorState,
}

/// What a [`Checkbox`] edits.
#[derive(Debug)]
enum CheckValue {
    Plain(Binding<bool>),
    Optional(Binding<Option<bool>>),
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Checkbox {
    /// A check box bound to `value`, with this label.
    pub fn new(label: impl Into<String>, value: Binding<bool>) -> Self {
        plain_checkbox(label.into(), CheckValue::Plain(value))
    }

    /// A check box for an answer that may be unknown: `None` shows mixed. Clicking or pressing
    /// Space goes from `None` to `Some(true)`, to `Some(false)`, and back to `None`.
    pub fn optional(label: impl Into<String>, value: Binding<Option<bool>>) -> Self {
        plain_checkbox(label.into(), CheckValue::Optional(value))
    }

    /// Shows the box mixed, as a "select all" whose children are partly checked, whatever its
    /// value. The app computes it from the children; clicking or pressing Space then checks
    /// the box, for the app to check every child.
    pub fn mixed(mut self, mixed: bool) -> Self {
        self.mixed = mixed;
        self
    }

    /// Reserves this width for the box, so labels line up in a column. A list
    /// that mixes check boxes with [`Toggle`]s passes the toggle's width, 40.
    pub fn leading(mut self, width: f32) -> Self {
        self.leading = Some(width);
        self
    }

    /// Turns the control off: it fades, leaves the tab order and ignores input.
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

/// Off, on or mixed, as a [`Checkbox`] draws it and screen readers hear it.
fn check_toggled(check: &Checkbox) -> Toggled {
    match &check.value {
        CheckValue::Plain(_) if check.mixed => Toggled::Mixed,
        CheckValue::Plain(value) => value.get().into(),
        CheckValue::Optional(value) => match value.get() {
            None => Toggled::Mixed,
            Some(on) => on.into(),
        },
    }
}

/// What a click or Space does to a [`Checkbox`].
fn check_advance(check: &Checkbox) -> Rc<dyn Fn()> {
    match &check.value {
        CheckValue::Plain(value) => {
            let (value, mixed) = (value.clone(), check.mixed);
            Rc::new(move || value.update(|v| *v = mixed || !*v))
        }
        CheckValue::Optional(value) => {
            let value = value.clone();
            Rc::new(move || {
                value.update(|v| {
                    *v = match *v {
                        None => Some(true),
                        Some(true) => Some(false),
                        Some(false) => None,
                    }
                });
            })
        }
    }
}

/// A [`Checkbox`] over `value`, with nothing else set.
fn plain_checkbox(label: String, value: CheckValue) -> Checkbox {
    Checkbox { value, mixed: false, label, leading: None, state: util::EditorState::default() }
}

#[doc(hidden)]
pub fn check_box(cx: &mut BuildCx<'_>, theme: &Theme, checked: bool, hovered: bool) -> NodeId {
    let mark = if checked {
        vec![util::icon(cx, IconName::Check, 14.0, theme.color(Semantic::OnAccent))]
    } else {
        vec![]
    };
    check_box_around(cx, theme, checked, hovered, util::EditorState::default(), &mark)
}

#[doc(hidden)]
pub fn check_box_around(
    cx: &mut BuildCx<'_>,
    theme: &Theme,
    checked: bool,
    hovered: bool,
    state: util::EditorState,
    mark: &[NodeId],
) -> NodeId {
    let paint = if checked {
        QuadPaint { corner_radius: 5.0, ..QuadPaint::new(state.fill(theme.color(Semantic::Accent))) }
    } else {
        let edge = if hovered { theme.color(Semantic::Ink) } else { theme.color(Semantic::ControlBorder) };
        QuadPaint {
            corner_radius: 5.0,
            border: Some(Border { width: 1.5, color: state.ink(edge) }),
            ..QuadPaint::new(Color::TRANSPARENT)
        }
    };
    let style = LayoutStyle {
        width: Some(18.0),
        height: Some(18.0),
        align: Align::Center,
        justify: Justify::Center,
        ..LayoutStyle::stack(Axis::Horizontal)
    };
    cx.container(style, mark, Paint::Quad(paint))
}

/// The check or dot inside a selected control pops in and fades away.
fn pop_mark(cx: &mut BuildCx<'_>, mark: NodeId) {
    let m = cx.theme().motion;
    cx.motion(
        mark,
        Motion::new()
            .enter(Effect::hidden().with_scale(0.5), m.snappy)
            .exit(Effect::hidden().with_scale(0.5), m.fast),
    );
}

impl View for Checkbox {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let toggled = check_toggled(self);
        let checked = toggled != Toggled::False;
        let state = self.state;
        let icon = if toggled == Toggled::Mixed { IconName::Minus } else { IconName::Check };
        let mark = checked.then(|| util::icon(cx, icon, 14.0, theme.color(Semantic::OnAccent)));
        let hovered = cx.is_hovered() && state.accepts_input();
        let mut b = check_box_around(cx, &theme, checked, hovered, state, mark.as_slice());
        motion::control(cx, b);
        if let Some(mark) = mark {
            pop_mark(cx, mark);
        }
        if let Some(width) = self.leading {
            b = cx.container(
                LayoutStyle { width: Some(width), ..LayoutStyle::stack(Axis::Horizontal) },
                &[b],
                Paint::None,
            );
        }
        let label =
            util::label(cx, &self.label, TextStyle::Body, None, state.ink(theme.color(Semantic::Ink)));
        let node = row(cx, &[b, label]);
        cx.semantics(node, state.semantics(Semantics::new(Role::CheckBox).toggled(toggled)));
        if state.accepts_input() {
            make_interactive(cx, node, 6.0, check_advance(self));
        } else if !state.disabled {
            cx.focusable(node, 6.0);
        }
        node
    }
}

/// One choice among several, shown as radio buttons. Arrow keys move the
/// selection and the focus together (wrapping); Home and End jump to the ends.
#[derive(Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct RadioGroup {
    selected: Binding<usize>,
    options: Vec<String>,
    label: Option<String>,
    state: util::EditorState,
    unavailable: Vec<usize>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl RadioGroup {
    /// Radio buttons for `options`; `selected` holds the zero-based index.
    pub fn new(selected: Binding<usize>, options: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            selected,
            options: options.into_iter().map(Into::into).collect(),
            label: None,
            state: util::EditorState::default(),
            unavailable: Vec::new(),
        }
    }

    /// The name screen readers announce for the group, such as "Plan".
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Turns the whole group off: it fades, leaves the tab order and ignores input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.state.disabled = disabled;
        self
    }

    /// Shows the choice without letting it change: the focus and the arrows still go along the
    /// options, and nothing is chosen.
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.state.read_only = read_only;
        self
    }

    /// Makes the option at `index` one that cannot be chosen now: it fades, the arrows go over it,
    /// and screen readers hear it is off. Chosen already, it stays shown as chosen.
    pub fn disable_option(mut self, index: usize) -> Self {
        self.unavailable.push(index);
        self
    }
}

struct RadioOption {
    choice: ChoiceOption,
    label: String,
}

impl View for RadioOption {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let on = self.choice.selected.get() == self.choice.index();
        let hovered = cx.is_hovered();
        let dot = if on {
            vec![cx.container(
                LayoutStyle { width: Some(8.0), height: Some(8.0), ..LayoutStyle::leaf() },
                &[],
                Paint::Quad(QuadPaint {
                    corner_radius: 4.0,
                    ..QuadPaint::new(theme.color(Semantic::OnAccent))
                }),
            )]
        } else {
            vec![]
        };
        let state = self.choice.own_state();
        let hovered = hovered && self.choice.open();
        let edge = if hovered { theme.color(Semantic::Ink) } else { theme.color(Semantic::ControlBorder) };
        let paint = if on {
            QuadPaint { corner_radius: 9.0, ..QuadPaint::new(state.fill(theme.color(Semantic::Accent))) }
        } else {
            QuadPaint {
                corner_radius: 9.0,
                border: Some(Border { width: 1.5, color: state.ink(edge) }),
                ..QuadPaint::new(Color::TRANSPARENT)
            }
        };
        let circle = cx.container(
            LayoutStyle {
                width: Some(18.0),
                height: Some(18.0),
                align: Align::Center,
                justify: Justify::Center,
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &dot,
            Paint::Quad(paint),
        );
        motion::control(cx, circle);
        if let Some(&dot) = dot.first() {
            pop_mark(cx, dot);
        }
        let label =
            util::label(cx, &self.label, TextStyle::Body, None, state.ink(theme.color(Semantic::Ink)));
        let node = row(cx, &[circle, label]);
        cx.semantics(node, state.semantics(Semantics::new(Role::RadioButton).selected(on).toggled(on)));
        // Found by its label, which stays with it when the options change order.
        cx.test_id(node, &format!("option:{}", self.label));
        self.choice.wire(cx, node, 6.0);
        node
    }
}

impl View for RadioGroup {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let focus_to = util::roving_cell(cx, None);
        let count = self.options.len();
        let available: Rc<[bool]> = (0..count).map(|i| !self.unavailable.contains(&i)).collect();
        let options: Vec<NodeId> = self
            .options
            .iter()
            .enumerate()
            .map(|(index, label)| {
                let roving = util::Roving { index, count, focus_to: focus_to.clone() };
                let choice = ChoiceOption {
                    roving,
                    selected: self.selected.clone(),
                    state: self.state,
                    available: available.clone(),
                };
                cx.child(&RadioOption { choice, label: label.clone() })
            })
            .collect();
        let node = cx.container(
            LayoutStyle { spacing: 10.0, ..LayoutStyle::stack(Axis::Vertical) },
            &options,
            Paint::None,
        );
        cx.semantics(node, self.state.semantics(group_semantics(self.label.as_deref())));
        node
    }
}

fn group_semantics(label: Option<&str>) -> Semantics {
    let semantics = Semantics::new(Role::RadioGroup);
    match label {
        Some(l) => semantics.name(l),
        None => semantics,
    }
}

/// A draggable value between `min` and `max`. Arrow keys adjust it by `step`.
///
/// ```
/// use ravenrs_reactive::State;
/// use ravenrs_widgets::{Slider, Ui};
///
/// let volume = State::new(40.0_f32);
/// let slider = Slider::new(volume.binding()).range(0.0, 100.0).step(5.0).width(240.0).show_value();
/// let mut ui = Ui::new(slider, ravenrs_style::Theme::raven_dark());
/// ui.update();
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Slider {
    value: Binding<f32>,
    min: f32,
    max: f32,
    step: f32,
    width: Option<f32>,
    label: Option<String>,
    marks: Vec<f32>,
    track_colors: Vec<Color>,
    neutral: Option<f32>,
    show_value: bool,
    format: Option<Rc<dyn Fn(f32) -> String>>,
    inline_label: Option<String>,
    label_width: Option<f32>,
    state: util::EditorState,
}

/// How tall a [`Slider`] with its label in the same row is, as in a panel of adjustments.
const INLINE_ROW_HEIGHT: f32 = 32.0;

impl std::fmt::Debug for Slider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Slider").field("min", &self.min).field("max", &self.max).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Slider {
    /// A slider over 0.0–1.0 bound to `value`, stepping by 0.01.
    pub fn new(value: Binding<f32>) -> Self {
        Self {
            value,
            min: 0.0,
            max: 1.0,
            step: 0.01,
            width: None,
            label: None,
            marks: Vec::new(),
            track_colors: Vec::new(),
            neutral: None,
            show_value: false,
            format: None,
            inline_label: None,
            label_width: None,
            state: util::EditorState::default(),
        }
    }

    /// Shows `text` at the left of the track, in the same row, with the value at the right when
    /// it shows: a row of fixed height, as in a panel of adjustments (Exposure, Contrast…). It is
    /// also the name screen readers hear, unless [`label`](Self::label) gives another. Without it,
    /// the slider is drawn as before.
    pub fn inline_label(mut self, text: impl Into<String>) -> Self {
        self.inline_label = Some(text.into());
        self
    }

    /// How wide the column of the [`inline_label`](Self::inline_label) is, so the tracks of a
    /// panel of sliders start at the same place; by default it is as wide as its text. A text
    /// longer than it is cut with `…`.
    pub fn label_width(mut self, width: f32) -> Self {
        self.label_width = Some(width.max(0.0));
        self
    }

    /// Turns the slider off: it fades, leaves the tab order and ignores the pointer and the keys.
    /// A value changed by the app still shows.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.state.disabled = disabled;
        self
    }

    /// Shows the value without letting it change: it can still be focused and read, and neither
    /// a click, a drag nor a key moves it.
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.state.read_only = read_only;
        self
    }

    /// The value range; also resets the step to 1/100 of the range.
    pub fn range(mut self, min: f32, max: f32) -> Self {
        self.min = min;
        self.max = max.max(min + f32::EPSILON);
        self.step = (self.max - self.min) / 100.0;
        self
    }

    /// The keyboard increment (call after [`Slider::range`]).
    pub fn step(mut self, step: f32) -> Self {
        self.step = step.max(f32::EPSILON);
        self
    }

    /// Fixed width in logical pixels; by default the slider stretches.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// The name screen readers announce, such as "Volume".
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Notches on the track at these values, such as where chapters begin.
    pub fn marks(mut self, marks: impl IntoIterator<Item = f32>) -> Self {
        self.marks = marks.into_iter().collect();
        self
    }

    /// Paints the track with these colors, evenly spaced from one end to the other, when
    /// the colors are what the value means, as from cold to warm. There is then no fill.
    /// The colors are data, so they come from whoever knows what they mean.
    pub fn track_colors(mut self, colors: impl IntoIterator<Item = Color>) -> Self {
        self.track_colors = colors.into_iter().collect();
        self
    }

    /// The value at rest, such as zero in the middle of the range. The fill starts there
    /// instead of at the minimum, and a double click, Backspace or Delete return to it.
    pub fn neutral(mut self, neutral: f32) -> Self {
        self.neutral = Some(neutral);
        self
    }

    /// Shows the value at the right of the track, with as many decimals as the step has.
    pub fn show_value(mut self) -> Self {
        self.show_value = true;
        self
    }

    /// Shows the value at the right of the track as this function writes it, which screen
    /// readers read too.
    pub fn value_format(mut self, format: impl Fn(f32) -> String + 'static) -> Self {
        self.show_value = true;
        self.format = Some(Rc::new(format));
        self
    }

    fn value_text(&self, value: f32) -> String {
        match &self.format {
            Some(format) => format(value),
            None => {
                let decimals = step_decimals(self.step);
                format!("{value:.decimals$}")
            }
        }
    }
}

/// As many decimals as a value moving by `step` needs.
#[doc(hidden)]
pub fn step_decimals(step: f32) -> usize {
    // Less a hair, since the logarithm of 0.1 can land just above 1.
    (-step.log10() - 1e-3).ceil().clamp(0.0, 4.0) as usize
}

/// Draws a track through `colors`. Gradients have two stops and square ends: one for each
/// pair of colors, between round caps in the end colors.
fn paint_color_track(scene: &mut Scene, track: Rect, colors: &[Color]) {
    let (Some(first), Some(last)) = (colors.first(), colors.last()) else { return };
    let radius = track.height() / 2.0;
    let cap = track.height();
    scene.push_quad(Quad::new(Rect::new(track.x(), track.y(), cap, cap), *first).radius(radius));
    scene.push_quad(Quad::new(Rect::new(track.max_x() - cap, track.y(), cap, cap), *last).radius(radius));
    let inner = (track.width() - cap).max(0.0);
    let bands = colors.len().saturating_sub(1);
    if bands == 0 {
        scene.push_quad(Quad::new(Rect::new(track.x() + radius, track.y(), inner, cap), *first));
        return;
    }
    let band = inner / bands as f32;
    for (i, pair) in colors.windows(2).enumerate() {
        // A little overlap, so that no seam shows between bands on fractional pixels.
        let overlap = if i + 1 < bands { 0.5 } else { 0.0 };
        let rect = Rect::new(track.x() + radius + band * i as f32, track.y(), band + overlap, track.height());
        let gradient = LinearGradient {
            start: Point::new(0.0, 0.5),
            end: Point::new(1.0, 0.5),
            from: pair[0],
            to: pair[1],
        };
        scene.push_quad(Quad::new(rect, gradient));
    }
}

/// The part of a [`Slider`] that is dragged. Its own view when the value sits beside it, so
/// that hover and focus are about the track.
struct SliderTrack<'a> {
    slider: &'a Slider,
    /// Takes what the row leaves it, instead of being the whole slider.
    in_row: bool,
}

impl View for SliderTrack<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let slider = self.slider;
        let theme = *cx.theme();
        let (min, max, step) = (slider.min, slider.max, slider.step);
        let value = slider.value.get().clamp(min, max);
        let t = (value - min) / (max - min);
        let rest = slider.neutral.map_or(0.0, |n| ((n - min) / (max - min)).clamp(0.0, 1.0));
        let state = slider.state;
        let (track, fill) =
            (state.fill(theme.color(Semantic::Control)), state.fill(theme.color(Semantic::Accent)));
        let lit = state.accepts_input() && (cx.is_pressed() || cx.is_hovered());
        let ring = theme.color(Semantic::Accent).with_alpha(if lit { 0.25 } else { 0.0 });
        let knob = state.ink(Color::WHITE);
        let style = LayoutStyle {
            width: if self.in_row { None } else { slider.width },
            height: Some(24.0),
            min_width: Some(120.0),
            grow: if self.in_row { 1.0 } else { 0.0 },
            align_self: Some(if slider.width.is_some() && !self.in_row {
                Align::Start
            } else {
                Align::Stretch
            }),
            ..LayoutStyle::leaf()
        };
        let notch = theme.color(Semantic::InkMuted);
        let marks: Vec<f32> =
            slider.marks.iter().map(|m| ((m - min) / (max - min)).clamp(0.0, 1.0)).collect();
        let colors = slider.track_colors.clone();
        let node = cx.container(
            style,
            &[],
            Paint::Custom(Rc::new(move |f: Rect, scene| {
                let usable = f.width() - 18.0;
                let cy = f.center().y;
                let bar = Rect::new(f.x() + 9.0, cy - 2.0, usable, 4.0);
                if colors.is_empty() {
                    scene.push_quad(Quad::new(bar, track).radius(2.0));
                    let (from, to) = (rest.min(t), rest.max(t));
                    scene.push_quad(
                        Quad::new(
                            Rect::new(bar.x() + usable * from, bar.y(), usable * (to - from), 4.0),
                            fill,
                        )
                        .radius(2.0),
                    );
                } else {
                    paint_color_track(scene, bar, &colors);
                }
                for mark in &marks {
                    let x = f.x() + 9.0 + usable * mark;
                    scene.push_quad(Quad::new(Rect::new(x - 1.0, cy - 5.0, 2.0, 10.0), notch).radius(1.0));
                }
                let cx_ = f.x() + 9.0 + usable * t;
                if ring.a > 0.0 {
                    scene.push_quad(
                        Quad::new(Rect::new(cx_ - 14.0, cy - 14.0, 28.0, 28.0), ring).radius(14.0),
                    );
                }
                scene.push_quad(
                    Quad::new(Rect::new(cx_ - 9.0, cy - 9.0, 18.0, 18.0), knob).radius(9.0).shadow(Shadow {
                        offset: Point::new(0.0, 1.0),
                        blur: 4.0,
                        color: Color::rgba(0.0, 0.0, 0.0, 0.35),
                    }),
                );
            })),
        );
        let mut semantics =
            Semantics::new(Role::Slider).numeric(value as f64, min as f64, max as f64, Some(step as f64));
        if let Some(label) = slider.label.as_ref().or(slider.inline_label.as_ref()) {
            semantics = semantics.name(label.clone());
        }
        if slider.show_value {
            semantics = semantics.value(slider.value_text(value));
        }
        cx.semantics(node, state.semantics(semantics));
        if state.disabled {
            return node;
        }
        if state.read_only {
            // Read and focused, never moved.
            cx.focusable(node, 12.0);
            return node;
        }
        let snap = move |v: f32| ((v - min) / step).round() * step + min;
        // Takes a number as its value, on its steps and inside its range, as a test asks.
        let typed = slider.value.clone();
        cx.on_access(node, &[AccessAction::SetValue], move |_, text| {
            let Some(v) = text.and_then(|t| t.trim().replace(',', ".").parse::<f32>().ok()) else {
                return false;
            };
            typed.set(snap(v.clamp(min, max)).clamp(min, max));
            true
        });
        let drag_value = slider.value.clone();
        cx.on_drag(
            node,
            Rc::new(move |d| {
                if d.phase == DragPhase::End {
                    return;
                }
                let usable = (d.frame.width() - 18.0).max(1.0);
                let frac = ((d.position.x - d.frame.x() - 9.0) / usable).clamp(0.0, 1.0);
                drag_value.set(snap(min + frac * (max - min)).clamp(min, max));
            }),
        );
        let neutral = slider.neutral.map(|n| n.clamp(min, max));
        if let Some(neutral) = neutral {
            let reset = slider.value.clone();
            cx.on_double_click(node, Rc::new(move || reset.set(neutral)));
        }
        let key_value = slider.value.clone();
        cx.on_key(
            node,
            Rc::new(move |key, _| {
                if let (Key::Backspace | Key::Delete, Some(neutral)) = (key, neutral) {
                    key_value.set(neutral);
                    return true;
                }
                let delta = match key {
                    Key::ArrowLeft | Key::ArrowDown => -step,
                    Key::ArrowRight | Key::ArrowUp => step,
                    Key::Home => -(max - min),
                    Key::End => max - min,
                    _ => return false,
                };
                key_value.update(|v| *v = snap(*v + delta).clamp(min, max));
                true
            }),
        );
        cx.focusable(node, 12.0);
        cx.cursor(node, CursorIcon::Pointer);
        node
    }
}

impl View for Slider {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        if !self.show_value && self.inline_label.is_none() {
            return SliderTrack { slider: self, in_row: false }.build(cx);
        }
        let theme = *cx.theme();
        let mut row = Vec::with_capacity(3);
        if let Some(text) = &self.inline_label {
            let ink = self.state.ink(theme.color(Semantic::Ink));
            let label = cx.child(
                &crate::Text::new(text.clone())
                    .style(TextStyle::Callout)
                    .foreground(ink)
                    .truncate()
                    .grow(1.0),
            );
            // Part of the track's semantics, as its name.
            cx.semantics(label, Semantics::hidden());
            row.push(cx.container(
                LayoutStyle {
                    width: self.label_width,
                    min_width: Some(0.0),
                    align: Align::Center,
                    ..LayoutStyle::stack(Axis::Horizontal)
                },
                &[label],
                Paint::None,
            ));
        }
        row.push(cx.child(&SliderTrack { slider: self, in_row: true }));
        if self.show_value {
            let value = self.value.get().clamp(self.min, self.max);
            let text = util::label(
                cx,
                &self.value_text(value),
                TextStyle::Callout,
                None,
                theme.color(Semantic::InkMuted),
            );
            // Part of the track's semantics, as its value.
            cx.semantics(text, Semantics::hidden());
            // As wide as the widest value, so that the track does not move while it is dragged.
            let attrs = util::attrs(&theme, TextStyle::Callout, None);
            let widest = cx
                .measure_text(&self.value_text(self.min), &attrs)
                .width
                .max(cx.measure_text(&self.value_text(self.max), &attrs).width);
            row.push(cx.container(
                LayoutStyle {
                    min_width: Some(widest.ceil()),
                    justify: Justify::End,
                    ..LayoutStyle::stack(Axis::Horizontal)
                },
                &[text],
                Paint::None,
            ));
        }
        let inline = self.inline_label.is_some();
        cx.container(
            LayoutStyle {
                width: self.width,
                height: inline.then_some(INLINE_ROW_HEIGHT),
                spacing: if inline { theme.spacing.s3 } else { theme.spacing.s2 },
                align: Align::Center,
                align_self: Some(if self.width.is_some() { Align::Start } else { Align::Stretch }),
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &row,
            Paint::None,
        )
    }
}

/// Decrement / value / increment, for small integer quantities. When focused,
/// arrow keys step by one and Home / End jump to the limits.
#[derive(Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Stepper {
    value: Binding<i32>,
    min: i32,
    max: i32,
    label: Option<String>,
    state: util::EditorState,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Stepper {
    /// A stepper bound to `value`, unbounded.
    pub fn new(value: Binding<i32>) -> Self {
        Self { value, min: i32::MIN, max: i32::MAX, label: None, state: util::EditorState::default() }
    }

    /// Clamps the value to `min..=max`.
    pub fn range(mut self, min: i32, max: i32) -> Self {
        self.min = min;
        self.max = max.max(min);
        self
    }

    /// The name screen readers announce, such as "Seats".
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Turns the control off: it fades, leaves the tab order and ignores input.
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

impl View for Stepper {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let v = self.value.get();
        let (min, max, state) = (self.min, self.max, self.state);
        let dec = self.value.clone();
        let inc = self.value.clone();
        let minus = cx.child(
            &crate::IconButton::new(IconName::Minus)
                .label(cx.labels().decrease.clone())
                .size(crate::ButtonSize::Small)
                .disabled(!state.accepts_input())
                .on_click(move || dec.update(|v| *v = (*v - 1).max(min))),
        );
        let mut attrs = util::attrs(&theme, TextStyle::Body, Some(Weight::SEMIBOLD));
        attrs.size = 15.0;
        let text =
            cx.text(&v.to_string(), &attrs, state.ink(theme.color(Semantic::Ink)), LayoutStyle::leaf());
        let value = cx.container(
            LayoutStyle {
                min_width: Some(36.0),
                justify: Justify::Center,
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &[text],
            Paint::None,
        );
        // Read through the spin button's value instead.
        cx.semantics(value, Semantics::hidden());
        let plus = cx.child(
            &crate::IconButton::new(IconName::Plus)
                .label(cx.labels().increase.clone())
                .size(crate::ButtonSize::Small)
                .disabled(!state.accepts_input())
                .on_click(move || inc.update(|v| *v = (*v + 1).min(max))),
        );
        let style = LayoutStyle {
            padding: Insets::uniform(3.0),
            spacing: 2.0,
            align: Align::Center,
            align_self: Some(Align::Fit),
            ..LayoutStyle::stack(Axis::Horizontal)
        };
        let paint = QuadPaint {
            corner_radius: theme.radii.md,
            border: Some(Border { width: 1.0, color: state.ink(theme.color(Semantic::ControlBorder)) }),
            ..QuadPaint::new(state.fill(theme.color(Semantic::Control)))
        };
        let node = cx.container(style, &[minus, value, plus], Paint::Quad(paint));
        let mut semantics =
            Semantics::new(Role::SpinButton).numeric(v as f64, min as f64, max as f64, Some(1.0));
        if let Some(label) = &self.label {
            semantics = semantics.name(label.clone());
        }
        cx.semantics(node, state.semantics(semantics));
        if state.disabled {
            return node;
        }
        if state.accepts_input() {
            // Takes a whole number as its value, kept inside its range.
            let typed = self.value.clone();
            cx.on_access(node, &[AccessAction::SetValue], move |_, text| {
                let Some(v) = text.and_then(|t| t.trim().parse::<i32>().ok()) else { return false };
                typed.set(v.clamp(min, max));
                true
            });
        }
        let value = self.value.clone();
        cx.on_key(
            node,
            Rc::new(move |key, _| {
                if !state.accepts_input() {
                    return false;
                }
                let next = |v: i32| match key {
                    Key::ArrowUp | Key::ArrowRight => Some(v.saturating_add(1)),
                    Key::ArrowDown | Key::ArrowLeft => Some(v.saturating_sub(1)),
                    Key::Home => Some(min),
                    Key::End => Some(max),
                    _ => None,
                };
                let Some(v) = next(value.get()) else { return false };
                value.set(v.clamp(min, max));
                true
            }),
        );
        cx.focusable(node, theme.radii.md);
        node
    }
}

/// A row of mutually exclusive segments, like a compact tab bar. Arrow keys
/// move the selection and the focus together (wrapping); Home and End jump to the ends.
#[derive(Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct SegmentedControl {
    selected: Binding<usize>,
    options: Vec<(Option<IconName>, String)>,
    label: Option<String>,
    state: util::EditorState,
    unavailable: Vec<usize>,
    icons_only: bool,
    fill: bool,
    or_select: bool,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl SegmentedControl {
    /// Segments for `options`; `selected` holds the zero-based index.
    pub fn new(selected: Binding<usize>, options: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            selected,
            options: options.into_iter().map(|o| (None, o.into())).collect(),
            label: None,
            state: util::EditorState::default(),
            unavailable: Vec::new(),
            icons_only: false,
            fill: false,
            or_select: false,
        }
    }

    /// Segments with an icon before each label.
    pub fn with_icons(
        selected: Binding<usize>,
        options: impl IntoIterator<Item = (IconName, impl Into<String>)>,
    ) -> Self {
        Self {
            selected,
            options: options.into_iter().map(|(i, l)| (Some(i), l.into())).collect(),
            label: None,
            state: util::EditorState::default(),
            unavailable: Vec::new(),
            icons_only: false,
            fill: false,
            or_select: false,
        }
    }

    /// Segments of an icon each and no label, for a bar of modes in a narrow panel: each takes
    /// only its icon's room, and its `name` is what screen readers hear, what tests find it by
    /// (`option:<name>`) and what its tooltip says.
    ///
    /// ```
    /// use ravenrs_reactive::State;
    /// use ravenrs_widgets::{IconName, SegmentedControl};
    ///
    /// let view = State::new(0_usize);
    /// let modes = SegmentedControl::icons(view.binding(), [(IconName::LayoutDashboard, "Grid"), (IconName::List, "List")]);
    /// ```
    pub fn icons(
        selected: Binding<usize>,
        options: impl IntoIterator<Item = (IconName, impl Into<String>)>,
    ) -> Self {
        Self { icons_only: true, ..Self::with_icons(selected, options) }
    }

    /// The segments share the width of the parent, instead of each taking its content's.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    /// Becomes a [`Select`](crate::Select) with the same options where the segments do not fit, as
    /// on a phone, and goes back to segments when there is room. It goes by the room its place
    /// gives it, not by the window. A control with an [option turned off](Self::disable_option)
    /// stays in segments, as a list has no way to show that.
    ///
    /// ```
    /// use ravenrs_reactive::State;
    /// use ravenrs_widgets::SegmentedControl;
    ///
    /// let every = State::new(0_usize);
    /// let repeats = SegmentedControl::new(every.binding(), ["Once", "Daily", "Weekly", "Monthly", "Yearly"])
    ///     .label("Repeats")
    ///     .or_select();
    /// ```
    pub fn or_select(mut self) -> Self {
        self.or_select = true;
        self
    }

    /// The name screen readers announce for the group, such as "Density".
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Turns the whole control off: it fades, leaves the tab order and ignores input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.state.disabled = disabled;
        self
    }

    /// Shows the choice without letting it change: the focus and the arrows still go along the
    /// segments, and nothing is chosen.
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.state.read_only = read_only;
        self
    }

    /// Makes the segment at `index` one that cannot be chosen now: it fades, the arrows go over
    /// it, and screen readers hear it is off. Chosen already, it stays shown as chosen.
    pub fn disable_option(mut self, index: usize) -> Self {
        self.unavailable.push(index);
        self
    }
}

struct Segment {
    scope: WidgetId,
    choice: ChoiceOption,
    icon: Option<IconName>,
    label: String,
    icon_only: bool,
    grow: bool,
}

impl View for Segment {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let on = self.choice.selected.get() == self.choice.index();
        let state = self.choice.own_state();
        let hovered = cx.is_hovered() && self.choice.open();
        let color = state.ink(if on || hovered {
            theme.color(Semantic::Ink)
        } else {
            theme.color(Semantic::InkMuted)
        });
        let mut children = Vec::new();
        if let Some(icon) = self.icon {
            children.push(util::icon(cx, icon, SEGMENT_ICON.0, color));
        }
        if !self.icon_only {
            let label = util::label(cx, &self.label, TextStyle::Callout, Some(Weight::SEMIBOLD), color);
            motion::control(cx, label);
            children.push(label);
        }
        let style = LayoutStyle {
            padding: Insets::symmetric(
                0.0,
                if self.icon_only { SEGMENT_PADDING.1 } else { SEGMENT_PADDING.0 },
            ),
            height: Some(30.0),
            spacing: SEGMENT_ICON.1,
            align: Align::Center,
            justify: Justify::Center,
            grow: if self.grow { 1.0 } else { 0.0 },
            ..LayoutStyle::stack(Axis::Horizontal)
        };
        let paint = if on {
            Paint::Quad(QuadPaint {
                corner_radius: 7.0,
                border: Some(Border { width: 1.0, color: theme.color(Semantic::Border) }),
                shadow: Some(Shadow {
                    offset: Point::new(0.0, 1.0),
                    blur: 4.0,
                    color: Color::rgba(0.0, 0.0, 0.0, 0.25),
                }),
                ..QuadPaint::new(theme.color(Semantic::SurfaceElevated))
            })
        } else {
            Paint::None
        };
        let node = cx.container(style, &children, paint);
        if on {
            // The selected pill is one object that slides under the labels.
            cx.motion(
                node,
                Motion::new().shared_layout(self.scope, 0, theme.motion.snappy).shape_only().underlay(),
            );
        }
        let mut semantics = Semantics::new(Role::RadioButton).selected(on).toggled(on);
        if self.icon_only {
            semantics = semantics.name(self.label.clone());
        }
        cx.semantics(node, state.semantics(semantics));
        // Found by its label, which stays with it when the segments change order.
        cx.test_id(node, &format!("option:{}", self.label));
        self.choice.wire(cx, node, 7.0);
        node
    }
}

/// The padding of a segment on each side, with a label and with only an icon.
const SEGMENT_PADDING: (f32, f32) = (14.0, 8.0);
/// The width of the icon of a segment, and the gap to its label.
const SEGMENT_ICON: (f32, f32) = (14.0, 6.0);
/// The padding around the segments, and the gap between them.
const SEGMENTS_PADDING: (f32, f32) = (3.0, 2.0);

#[cfg_attr(feature = "live", ravenrs_live::expose(part = "part1"))]
impl SegmentedControl {
    /// How wide the segments are side by side.
    fn whole_width(&self, cx: &mut BuildCx<'_>) -> f32 {
        let attrs = util::attrs(cx.theme(), TextStyle::Callout, Some(Weight::SEMIBOLD));
        let segments: f32 = self
            .options
            .iter()
            .map(|(icon, label)| {
                if self.icons_only {
                    return SEGMENT_ICON.0 + 2.0 * SEGMENT_PADDING.1;
                }
                let icon = if icon.is_some() { SEGMENT_ICON.0 + SEGMENT_ICON.1 } else { 0.0 };
                icon + cx.measure_text(label, &attrs).width + 2.0 * SEGMENT_PADDING.0
            })
            .sum();
        let gaps = self.options.len().saturating_sub(1) as f32 * SEGMENTS_PADDING.1;
        (segments + gaps + 2.0 * SEGMENTS_PADDING.0).ceil()
    }

    /// The segments where they fit, or a list of the same options, under a ruler as wide as the
    /// segments: the ruler yields like them, so its box says how much room there is for them even
    /// while the list, which is narrower, is the one that shows.
    fn fitted(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let whole = self.whole_width(cx);
        let fits = cx.scroll_viewport().is_none_or(|room| room.width + 0.5 >= whole);
        let inner = if fits {
            cx.keyed_child(0, &Segments(self))
        } else {
            let names = self.options.iter().map(|(_, label)| label.clone());
            let mut list = crate::Select::new(self.selected.clone(), names)
                .disabled(self.state.disabled)
                .read_only(self.state.read_only)
                .fill();
            if let Some(label) = &self.label {
                list = list.label(label.clone());
            }
            cx.keyed_child(1, &list)
        };
        let mark = cx.container(
            LayoutStyle { width: Some(whole), height: Some(0.0), ..LayoutStyle::leaf() },
            &[],
            Paint::None,
        );
        let ruler = cx.container(
            LayoutStyle {
                overflow_hidden: true,
                min_width: Some(0.0),
                ..LayoutStyle::stack(Axis::Horizontal)
            },
            &[mark],
            Paint::None,
        );
        let node = cx.container(
            LayoutStyle {
                spacing: 0.0,
                align: Align::Stretch,
                align_self: Some(if self.fill { Align::Stretch } else { Align::Fit }),
                min_width: Some(0.0),
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &[ruler, inner],
            Paint::None,
        );
        cx.report_frame(node);
        node
    }
}

impl View for SegmentedControl {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        if self.or_select && self.unavailable.is_empty() { self.fitted(cx) } else { Segments(self).build(cx) }
    }
}

/// The segments of a [`SegmentedControl`], side by side.
struct Segments<'a>(&'a SegmentedControl);

impl View for Segments<'_> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let control = self.0;
        let theme = *cx.theme();
        let focus_to = util::roving_cell(cx, None);
        let count = control.options.len();
        let scope = cx.widget_id();
        let available: Rc<[bool]> = (0..count).map(|i| !control.unavailable.contains(&i)).collect();
        let segments: Vec<NodeId> = control
            .options
            .iter()
            .enumerate()
            .map(|(index, (icon, label))| {
                let roving = util::Roving { index, count, focus_to: focus_to.clone() };
                let choice = ChoiceOption {
                    roving,
                    selected: control.selected.clone(),
                    state: control.state,
                    available: available.clone(),
                };
                let segment = Segment {
                    scope,
                    choice,
                    icon: *icon,
                    label: label.clone(),
                    icon_only: control.icons_only,
                    grow: control.fill,
                };
                if control.icons_only {
                    // Its name, shown under the pointer, since no label says it.
                    let tip = crate::Tooltip::new(segment, label.clone()).open_delay(0.4);
                    cx.child(&if control.fill { tip.fill() } else { tip })
                } else {
                    cx.child(&segment)
                }
            })
            .collect();
        let style = LayoutStyle {
            padding: Insets::uniform(SEGMENTS_PADDING.0),
            spacing: SEGMENTS_PADDING.1,
            align_self: Some(if control.fill { Align::Stretch } else { Align::Fit }),
            ..LayoutStyle::stack(Axis::Horizontal)
        };
        let paint =
            QuadPaint { corner_radius: theme.radii.md, ..QuadPaint::new(theme.color(Semantic::Control)) };
        let node = cx.container(style, &segments, Paint::Quad(paint));
        cx.semantics(node, control.state.semantics(group_semantics(control.label.as_deref())));
        node
    }
}

/// Switches the app between its dark, light and glass themes: Raven Dark, Raven Light and
/// Raven Glass, unless the app has its own.
#[derive(Clone)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ThemeSwitcher {
    themes: [Theme; 3],
    on_change: Option<Rc<dyn Fn(Theme)>>,
}

impl std::fmt::Debug for ThemeSwitcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThemeSwitcher")
            .field("themes", &self.themes.map(|theme| theme.name))
            .field("on_change", &self.on_change.is_some())
            .finish()
    }
}

impl Default for ThemeSwitcher {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ThemeSwitcher {
    /// A switcher over the themes that come with RavenRS.
    pub fn new() -> Self {
        Self { themes: [Theme::raven_dark(), Theme::raven_light(), Theme::raven_glass()], on_change: None }
    }

    /// Offers the application's own themes in the same three places. Each is told apart by
    /// its name, so it needs one of its own.
    pub fn themes(mut self, dark: Theme, light: Theme, glass: Theme) -> Self {
        self.themes = [dark, light, glass];
        self
    }

    /// Runs `action` with the theme the user picks, after the app switches to it, so the
    /// app can remember the choice for the next launch.
    pub fn on_change(mut self, action: impl Fn(Theme) + 'static) -> Self {
        self.on_change = Some(Rc::new(action));
        self
    }
}

impl View for ThemeSwitcher {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let themes = self.themes;
        let on_change = self.on_change.clone();
        let labels = cx.labels();
        let state = cx.theme_state();
        let read = state.clone();
        let binding = Binding::new(
            move || read.with(|t| themes.iter().position(|x| x.name == t.name).unwrap_or(0)),
            move |i: usize| {
                let theme = themes[i.min(themes.len() - 1)];
                state.set(theme);
                if let Some(action) = &on_change {
                    action(theme);
                }
            },
        );
        cx.child(
            &SegmentedControl::with_icons(
                binding,
                [
                    (IconName::Moon, labels.theme_dark.as_str()),
                    (IconName::Sun, labels.theme_light.as_str()),
                    (IconName::Layers, labels.theme_glass.as_str()),
                ],
            )
            .label(labels.theme.clone()),
        )
    }
}

#[cfg(test)]
mod choice_arrows {
    use super::next_available;

    #[test]
    fn the_arrows_go_over_what_cannot_be_chosen_and_stop_when_nothing_else_can() {
        let some = [true, false, true, false];
        assert_eq!(next_available(&some, 0, true), Some(2));
        assert_eq!(next_available(&some, 2, true), Some(0), "wrapping");
        assert_eq!(next_available(&some, 0, false), Some(2));
        assert_eq!(next_available(&[true, false], 0, true), Some(0), "only itself");
        assert_eq!(next_available(&[false, false], 0, true), None, "none at all");
        assert_eq!(next_available(&[], 0, true), None, "an empty list");
    }
}
