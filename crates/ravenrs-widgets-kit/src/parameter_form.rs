//! A form made from a schema of parameters, for what a node, a connector or a credential asks:
//! text, numbers, yes or no, a choice, options the app loads (that may depend on another field),
//! named groups, lists of rows that grow and shrink, pairs of a name and a value, and JSON written
//! as text. The values are JSON; the form edits a copy and gives it back only on Aplicar, and
//! Descartar forgets the copy whole.
//!
//! Made of the editors there are (`FormField`, `TextField`, `TextArea`, `NumberField`, `Select`,
//! `Toggle`, `SegmentedControl`, `Alert`), so it looks and reads like any other form.
//!
//! A field that takes expressions can hold one instead of a value: it is kept as an object
//! with the key [`EXPRESSION_KEY`], `{"$expr": "[valor] > 100"}`, and the field shows the mode
//! it is in.
//!
//! The copy also holds what is written and is not a value yet: a pair with no name, a JSON half
//! typed. `meaning` says what it stands for, and only that leaves the form.

use std::collections::BTreeMap;
use std::rc::Rc;

use ravenrs_layout::Align;
use ravenrs_reactive::{Binding, State};
use ravenrs_style::{Semantic, TextStyle};
use serde_json::{Map, Value};

use crate::context::{BuildCx, NodeId};
use crate::editors::{NumberField, TextArea, fraction_digits};
use crate::json_text::{json_error, line_and_column};
use crate::{
    Alert, AnyView, Button, ButtonSize, ButtonStyle, FieldDrag, FormField, HStack, IconButton, IconName,
    LookupItem, SegmentedControl, Select, Spacer, Spinner, TagBox, Text, TextField, Toggle, Tone, VStack,
    View,
};

/// The key of the object a field holds when it holds an expression instead of a value.
pub const EXPRESSION_KEY: &str = "$expr";

/// The key, in the copy being edited, of what was written for a value and the value alone cannot
/// hold: the rows of pairs, `[name, value]` each, or the text typed for a JSON.
const WRITTEN: &str = "\0written";
/// Beside a text typed, the value it stood for the last time it was right.
const MEANS: &str = "\0means";
/// Beside a text typed, the line and the column where it is wrong.
const WRONG: &str = "\0wrong";

/// What a parameter holds, which picks its editor.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum ParamKind {
    /// A line of text.
    Text,
    /// Text of several lines.
    LongText,
    /// A number.
    Number,
    /// Yes or no.
    Boolean,
    /// One of these options, each its value and the words shown.
    Choice(Vec<(String, String)>),
    /// Several of these options, each its value and the words shown, kept as a list of the values
    /// chosen, in a [`TagBox`](crate::TagBox): the suites of a test run, the platforms of a build.
    MultiChoice(Vec<(String, String)>),
    /// One of the options the app loads with [`ParameterForm::on_load`] and gives with
    /// [`ParameterForm::options`].
    Loaded,
    /// A named group of fields, kept as an object.
    Group(Vec<ParamField>),
    /// Rows of these fields that the person adds and removes, kept as a list of objects.
    List(Vec<ParamField>),
    /// Rows of a name and a value that the person adds and removes, kept as an object: the headers
    /// of a call, the fields a node sets. While they are edited the rows stay in the order they
    /// were written. A name that is empty, or that another row has, is refused.
    ///
    /// A value that is not text, in a field of text, shows as JSON and stays what it is.
    Pairs {
        /// What the form calls the name of each row.
        key_label: String,
        /// The value of each row. The names are its keys, so its own `name` says nothing.
        value: Box<ParamField>,
    },
    /// Any JSON, written as text in the editor given to [`ParameterForm::json_editor`]. The text
    /// stays as it was typed even while it is not JSON, with the line and the column of what is
    /// wrong, and only JSON reaches the values. With nothing written, the values lack its key.
    Json,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ParamKind {
    /// Rows of a name, called `key_label`, and of a `value`, kept as an object.
    ///
    /// ```
    /// use ravenrs_widgets::{ParamField, ParamKind};
    ///
    /// let value = ParamField::new("value", "Value", ParamKind::Text).expressions();
    /// let headers = ParamField::new("headers", "Headers", ParamKind::pairs("Name", value));
    /// assert!(matches!(headers.kind, ParamKind::Pairs { .. }));
    /// ```
    pub fn pairs(key_label: impl Into<String>, value: ParamField) -> Self {
        Self::Pairs { key_label: key_label.into(), value: Box::new(value) }
    }
}

/// A parameter of a schema.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ParamField {
    /// Its key in the values.
    pub name: String,
    /// What the form calls it.
    pub label: String,
    /// What it holds.
    pub kind: ParamKind,
    /// Its value when the values have none.
    pub default: Option<Value>,
    /// Aplicar asks for a value.
    pub required: bool,
    /// A line under it.
    pub hint: Option<String>,
    /// Shown only while this other field has this value.
    pub shown_when: Option<(String, Value)>,
    /// The fields whose values its options depend on, for a [`ParamKind::Loaded`] field.
    pub depends_on: Vec<String>,
    /// It may hold an expression instead of a value.
    pub expressions: bool,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ParamField {
    /// A parameter `name`, called `label`, holding `kind`.
    pub fn new(name: impl Into<String>, label: impl Into<String>, kind: ParamKind) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
            kind,
            default: None,
            required: false,
            hint: None,
            shown_when: None,
            depends_on: Vec::new(),
            expressions: false,
        }
    }

    /// Its value when the values have none.
    pub fn default(mut self, value: impl Into<Value>) -> Self {
        self.default = Some(value.into());
        self
    }

    /// Aplicar asks for a value.
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    /// A line under it.
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Shown only while the field `field` holds `value`.
    pub fn shown_when(mut self, field: impl Into<String>, value: impl Into<Value>) -> Self {
        self.shown_when = Some((field.into(), value.into()));
        self
    }

    /// Its options depend on these fields: when one changes, they are asked for again.
    pub fn depends_on(mut self, fields: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.depends_on = fields.into_iter().map(Into::into).collect();
        self
    }

    /// It may hold an expression instead of a value.
    pub fn expressions(mut self) -> Self {
        self.expressions = true;
        self
    }
}

/// The options of a [`ParamKind::Loaded`] field, as the app has them now.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum ParamOptions {
    /// Being loaded.
    Loading,
    /// Loaded: each option's value and the words shown.
    Ready(Vec<(String, String)>),
    /// The load failed, with why.
    Failed(String),
}

/// The values of a [`ParameterForm`]: a JSON object, each field by its name.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ParamValues(pub Map<String, Value>);

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ParamValues {
    /// No values: each field starts at its default.
    pub fn new() -> Self {
        Self::default()
    }

    /// The value of the field `name`.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.0.get(name)
    }

    /// The values as the JSON object they are.
    pub fn into_map(self) -> Map<String, Value> {
        self.0
    }
}

impl From<Map<String, Value>> for ParamValues {
    fn from(map: Map<String, Value>) -> Self {
        Self(map)
    }
}

/// Takes the expression of a field of data carried to a field of the form.
type Take = Rc<dyn Fn(&str)>;

/// A field of the form as a place a field of data can be carried to: text takes it as an
/// expression, written where the value ends; anything else refuses it, saying why.
struct Takes {
    inner: AnyView,
    take: Option<Take>,
    refused: String,
}

impl View for Takes {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let node = cx.child(&*self.inner);
        let refused = self.refused.clone();
        match self.take.clone() {
            Some(take) => cx.drop_target(
                node,
                move |p| if FieldDrag::carried(p).is_some() { Ok(()) } else { Err(refused.clone()) },
                move |p, _| {
                    if let Some(field) = FieldDrag::carried(p) {
                        take(&field.expression);
                    }
                },
            ),
            None => cx.drop_target(node, move |_| Err(refused.clone()), |_, _| {}),
        }
        node
    }
}

/// One step into the values: a key of an object, a row of a list or the value of a pair.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    Key(String),
    Row(usize),
    Pair(usize),
}

fn read(root: &Value, path: &[Step]) -> Value {
    let mut at = root;
    for step in path {
        let next = match step {
            Step::Key(k) => at.get(k.as_str()),
            Step::Row(i) => at.get(*i),
            Step::Pair(i) => pair(at, *i),
        };
        match next {
            Some(v) => at = v,
            None => return Value::Null,
        }
    }
    at.clone()
}

fn write(root: &mut Value, path: &[Step], value: Value) {
    let Some((last, before)) = path.split_last() else {
        *root = value;
        return;
    };
    let mut at = root;
    for step in before {
        at = match step {
            Step::Key(k) => {
                if !at.is_object() {
                    *at = Value::Object(Map::new());
                }
                at.as_object_mut()
                    .map(|m| m.entry(k.clone()).or_insert(Value::Null))
                    .unwrap_or_else(|| unreachable!())
            }
            Step::Row(i) => {
                if !at.is_array() {
                    *at = Value::Array(Vec::new());
                }
                let Some(list) = at.as_array_mut() else { return };
                while list.len() <= *i {
                    list.push(Value::Object(Map::new()));
                }
                &mut list[*i]
            }
            Step::Pair(i) => {
                let Some(value) = pair_mut(at, *i) else { return };
                value
            }
        };
    }
    match last {
        Step::Key(k) => {
            if !at.is_object() {
                *at = Value::Object(Map::new());
            }
            if let Some(m) = at.as_object_mut() {
                m.insert(k.clone(), value);
            }
        }
        Step::Row(i) => {
            if let Some(list) = at.as_array_mut()
                && *i < list.len()
            {
                list[*i] = value;
            }
        }
        Step::Pair(i) => {
            if let Some(slot) = pair_mut(at, *i) {
                *slot = value;
            }
        }
    }
}

/// The name in each row of `pairs`.
fn names(pairs: &Value) -> Vec<String> {
    match pairs.get(WRITTEN).and_then(Value::as_array) {
        Some(rows) => rows.iter().map(|row| row[0].as_str().unwrap_or_default().to_owned()).collect(),
        None => pairs.as_object().into_iter().flat_map(Map::keys).cloned().collect(),
    }
}

/// The value in the row `i` of `pairs`.
fn pair(pairs: &Value, i: usize) -> Option<&Value> {
    match pairs.get(WRITTEN) {
        Some(rows) => rows.get(i)?.get(1),
        None => pairs.as_object()?.values().nth(i),
    }
}

/// The rows of `pairs`, to change them. From the first change on they are kept as rows: an object
/// holds neither the order they were written in nor a name that is empty or repeated.
fn rows_mut(pairs: &mut Value) -> Option<&mut Vec<Value>> {
    if !pairs.get(WRITTEN).is_some_and(Value::is_array) {
        let rows: Vec<Value> = pairs
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, value)| serde_json::json!([name, value]))
            .collect();
        *pairs = serde_json::json!({ WRITTEN: rows });
    }
    pairs.get_mut(WRITTEN)?.as_array_mut()
}

fn pair_mut(pairs: &mut Value, i: usize) -> Option<&mut Value> {
    rows_mut(pairs)?.get_mut(i)?.get_mut(1)
}

/// A text typed for a value: the value it stands for, if any, and where it is wrong, if it is.
fn written(text: String, means: Option<Value>, wrong: Option<(usize, usize)>) -> Value {
    let mut kept = Map::new();
    kept.insert(WRITTEN.to_owned(), Value::String(text));
    if let Some(means) = means {
        kept.insert(MEANS.to_owned(), means);
    }
    if let Some((line, column)) = wrong {
        kept.insert(WRONG.to_owned(), serde_json::json!([line, column]));
    }
    Value::Object(kept)
}

/// The value that what is in the copy stands for: rows of pairs, the object they make, without a
/// row that has no name or the name of one before it; a text typed, what it said the last time it
/// was right; anything else, itself. `None` when it stands for none, which leaves its key out.
fn meaning(draft: &Value) -> Option<Value> {
    let map = match draft {
        Value::Object(map) => map,
        Value::Array(list) => {
            return Some(list.iter().map(|v| meaning(v).unwrap_or(Value::Null)).collect());
        }
        other => return Some(other.clone()),
    };
    match map.get(WRITTEN) {
        Some(Value::Array(rows)) => {
            let mut pairs = Map::new();
            for row in rows {
                let name = row[0].as_str().unwrap_or_default();
                if !name.trim().is_empty() && !pairs.contains_key(name) {
                    pairs.insert(name.to_owned(), meaning(&row[1]).unwrap_or(Value::Null));
                }
            }
            Some(Value::Object(pairs))
        }
        Some(_) => map.get(MEANS).cloned(),
        None => Some(map.iter().filter_map(|(k, v)| Some((k.clone(), meaning(v)?))).collect()),
    }
}

/// The values the whole copy stands for.
fn values_of(draft: &Value) -> Map<String, Value> {
    match meaning(draft) {
        Some(Value::Object(values)) => values,
        _ => Map::new(),
    }
}

/// `values` with the default of each field it lacks, in groups too.
fn with_defaults(fields: &[ParamField], mut values: Map<String, Value>) -> Map<String, Value> {
    for field in fields {
        let missing = values.get(&field.name).is_none_or(Value::is_null);
        match &field.kind {
            ParamKind::Group(inner) => {
                let own = values.get(&field.name).and_then(Value::as_object).cloned().unwrap_or_default();
                values.insert(field.name.clone(), Value::Object(with_defaults(inner, own)));
            }
            _ if missing => {
                if let Some(default) = &field.default {
                    values.insert(field.name.clone(), default.clone());
                }
            }
            _ => {}
        }
    }
    values
}

/// Whether a value says nothing: null, empty text or an empty list.
fn empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        _ => false,
    }
}

/// Whether `field` shows, in the object `here` it belongs to.
fn shown(field: &ParamField, here: &Value) -> bool {
    match &field.shown_when {
        Some((other, value)) => here.get(other.as_str()).and_then(meaning).as_ref() == Some(value),
        None => true,
    }
}

/// Visits the `fields` that show in the object `here`, with what each holds, and those inside them.
fn each_shown(fields: &[ParamField], here: &Value, visit: &mut dyn FnMut(&ParamField, &Value)) {
    for field in fields.iter().filter(|f| shown(f, here)) {
        each_in(field, here.get(field.name.as_str()).unwrap_or(&Value::Null), visit);
    }
}

/// Visits `field`, which holds `value`, and the fields inside it: a group's, and those of each row.
fn each_in(field: &ParamField, value: &Value, visit: &mut dyn FnMut(&ParamField, &Value)) {
    visit(field, value);
    match &field.kind {
        ParamKind::Group(inner) => each_shown(inner, value, visit),
        ParamKind::List(inner) => {
            for row in value.as_array().into_iter().flatten() {
                each_shown(inner, row, visit);
            }
        }
        ParamKind::Pairs { value: inner, .. } => {
            for held in (0..names(value).len()).filter_map(|i| pair(value, i)) {
                each_in(inner, held, visit);
            }
        }
        _ => {}
    }
}

/// What is missing among the required fields that show, in `here` and what is inside it.
fn missing(fields: &[ParamField], here: &Value, words: &str) -> Vec<String> {
    let mut out = Vec::new();
    each_shown(fields, here, &mut |field, value| {
        let lacks = match &field.kind {
            // What is inside a group is asked for on its own.
            ParamKind::Group(_) => false,
            // So is what is inside each row, but a list with no row has nothing to ask for.
            ParamKind::List(_) => value.as_array().is_none_or(Vec::is_empty),
            ParamKind::Pairs { .. } => names(value).is_empty(),
            ParamKind::Json => json_words(value).trim().is_empty(),
            _ => meaning(value).is_none_or(|v| empty(&v)),
        };
        if field.required && lacks {
            out.push(words.replace("{0}", &field.label));
        }
    });
    out
}

/// What was written and cannot be given back, each after the label of its field: a pair with no
/// name or with the name of another, a text that is not JSON.
fn unfinished(fields: &[ParamField], here: &Value, labels: &crate::Labels) -> Vec<String> {
    let mut out = Vec::new();
    each_shown(fields, here, &mut |field, value| {
        let wrong_names = match &field.kind {
            ParamKind::Pairs { key_label, .. } => name_problems(value, key_label, labels),
            _ => Vec::new(),
        };
        for problem in wrong_names.into_iter().flatten().chain(text_problem(value, labels)) {
            out.push(format!("{}: {problem}", field.label));
        }
    });
    out
}

/// What is wrong with the name of each row of `pairs`, if anything.
fn name_problems(pairs: &Value, key_label: &str, labels: &crate::Labels) -> Vec<Option<String>> {
    let names = names(pairs);
    let problem = |(i, name): (usize, &String)| {
        if name.trim().is_empty() {
            Some(labels.param_required.replace("{0}", key_label))
        } else {
            names[..i].contains(name).then(|| labels.param_repeated.replace("{0}", name))
        }
    };
    names.iter().enumerate().map(problem).collect()
}

/// What is wrong with the text typed for `value`: the line and the column where it is not JSON.
fn text_problem(value: &Value, labels: &crate::Labels) -> Option<String> {
    let place = value.get(WRONG)?;
    let message = labels.code_json_error.replace("{line}", &place[0].to_string());
    Some(message.replace("{column}", &place[1].to_string()))
}

/// Asks for the options of a field, with the values being edited.
type Load = Rc<dyn Fn(&str, &ParamValues)>;

/// Hears the values given back.
type Apply = Rc<dyn Fn(&ParamValues)>;

/// Makes the editor of a JSON from its text.
type JsonEditor = Rc<dyn Fn(Binding<String>) -> AnyView>;

/// A form made from a schema of parameters, editing a copy of `values` that Aplicar gives back
/// and Descartar forgets.
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ParameterForm {
    fields: Vec<ParamField>,
    values: Binding<ParamValues>,
    options: BTreeMap<String, ParamOptions>,
    on_load: Option<Load>,
    on_apply: Option<Apply>,
    on_discard: Option<Rc<dyn Fn()>>,
    json_editor: Option<JsonEditor>,
    live: bool,
}

impl std::fmt::Debug for ParameterForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParameterForm").field("fields", &self.fields.len()).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ParameterForm {
    /// A form of `fields` over `values`. The fields' defaults fill what the values lack.
    pub fn new(fields: Vec<ParamField>, values: Binding<ParamValues>) -> Self {
        Self {
            fields,
            values,
            options: BTreeMap::new(),
            on_load: None,
            on_apply: None,
            on_discard: None,
            json_editor: None,
            live: false,
        }
    }

    /// Each change goes to `values` at once, with no Aplicar or Descartar: for a form inside a
    /// dialog whose own buttons decide, as Disparar. A required field left empty is still marked,
    /// and [`on_apply`](Self::on_apply) hears every change. What is not a value yet stays in the
    /// form: a pair with no name, or a JSON half typed, which leaves the last right one.
    pub fn live(mut self, live: bool) -> Self {
        self.live = live;
        self
    }

    /// The options the app has now for the [`ParamKind::Loaded`] field `field`; with none, it
    /// shows it is loading. A choice that is no longer among them is cleared.
    pub fn options(mut self, field: impl Into<String>, options: ParamOptions) -> Self {
        self.options.insert(field.into(), options);
        self
    }

    /// Asks the app for the options of a [`ParamKind::Loaded`] field, with the values being
    /// edited: the first time it shows, when a field it depends on changes, and on Tentar de
    /// novo after a failure.
    pub fn on_load(mut self, handler: impl Fn(&str, &ParamValues) + 'static) -> Self {
        self.on_load = Some(Rc::new(handler));
        self
    }

    /// Hears the values given back by Aplicar, which also sets them on the binding.
    pub fn on_apply(mut self, handler: impl Fn(&ParamValues) + 'static) -> Self {
        self.on_apply = Some(Rc::new(handler));
        self
    }

    /// Hears Descartar, after the copy went back to the values.
    pub fn on_discard(mut self, handler: impl Fn() + 'static) -> Self {
        self.on_discard = Some(Rc::new(handler));
        self
    }

    /// The editor of the [`ParamKind::Json`] fields, made from the text of each: a `CodeEditor`
    /// of `CodeLanguage::Json`, which colors it and marks where it is wrong, in an app that has
    /// one. Without it, a [`TextArea`].
    ///
    /// ```
    /// use ravenrs_reactive::State;
    /// use ravenrs_widgets::{ParamField, ParamKind, ParamValues, ParameterForm, TextArea};
    ///
    /// let values = State::new(ParamValues::new());
    /// let items = ParamField::new("items", "Items", ParamKind::Json);
    /// let form = ParameterForm::new(vec![items], values.binding())
    ///     .json_editor(|text| Box::new(TextArea::new(text).rows(12)));
    /// ```
    pub fn json_editor(mut self, editor: impl Fn(Binding<String>) -> AnyView + 'static) -> Self {
        self.json_editor = Some(Rc::new(editor));
        self
    }
}

/// What the parts of the form share while it builds.
struct Parts {
    draft: State<Value>,
    options: BTreeMap<String, ParamOptions>,
    on_load: Option<Load>,
    json_editor: Option<JsonEditor>,
    labels: Rc<crate::Labels>,
    /// The names of pairs that cannot be given back say why.
    tell_names: bool,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Parts {
    fn binding(&self, path: Vec<Step>) -> Binding<Value> {
        let (a, b, p) = (self.draft.clone(), self.draft.clone(), path.clone());
        Binding::new(move || a.with(|root| read(root, &path)), move |v| b.update(|root| write(root, &p, v)))
    }

    /// The editor of `field` at `path`, inside the object `here`.
    fn field(&self, field: &ParamField, path: Vec<Step>) -> AnyView {
        let value = self.binding(path.clone());
        let now = value.get();
        let is_expression = match &field.kind {
            // In these the key may be the person's own: a pair of that name, a JSON that has it.
            ParamKind::Pairs { .. } => false,
            ParamKind::Json => field.expressions && now.get(EXPRESSION_KEY).is_some(),
            _ => now.get(EXPRESSION_KEY).is_some(),
        };
        let editor: AnyView = if is_expression {
            let text = value.clone().map(
                |v| v.get(EXPRESSION_KEY).and_then(Value::as_str).unwrap_or_default().to_owned(),
                |v, text: String| *v = serde_json::json!({ EXPRESSION_KEY: text }),
            );
            Box::new(TextField::new(text).placeholder(self.labels.param_expression.clone()))
        } else {
            self.editor(field, value.clone(), &path)
        };
        // They have a title of their own, and what is carried goes to a field inside them.
        if matches!(field.kind, ParamKind::Group(_) | ParamKind::List(_) | ParamKind::Pairs { .. }) {
            return editor;
        }
        // A field of data carried here: an expression takes its expression at the end, text
        // takes it as `{{ … }}`; other kinds refuse it.
        let take: Option<Take> = match (&field.kind, is_expression) {
            (_, true) => {
                let value = value.clone();
                Some(Rc::new(move |expression: &str| {
                    value.update(|v| {
                        let before =
                            v.get(EXPRESSION_KEY).and_then(Value::as_str).unwrap_or_default().to_owned();
                        let joined = if before.trim().is_empty() {
                            expression.to_owned()
                        } else {
                            format!("{before} {expression}")
                        };
                        *v = serde_json::json!({ EXPRESSION_KEY: joined });
                    });
                }))
            }
            (ParamKind::Text | ParamKind::LongText, false) => {
                let value = value.clone();
                Some(Rc::new(move |expression: &str| {
                    value.update(|v| *v = Value::String(format!("{}{{{{ {expression} }}}}", words(v))));
                }))
            }
            _ => None,
        };
        let editor: AnyView =
            Box::new(Takes { inner: editor, take, refused: self.labels.param_no_field.clone() });
        let wrapped: AnyView = match &field.kind {
            // A switch carries its own label beside it, so a label above would say it twice.
            ParamKind::Boolean if !is_expression => match &field.hint {
                Some(hint) => Box::new(VStack::new((editor, caption(hint))).spacing(4.0).align(Align::Start)),
                None => editor,
            },
            _ => {
                let mut wrapped = FormField::new(field.label.clone(), editor);
                if field.required {
                    wrapped = wrapped.required();
                }
                if let Some(hint) = &field.hint {
                    wrapped = wrapped.hint(hint.clone());
                }
                wrapped = match text_problem(&now, &self.labels) {
                    // Under the row, as wide as it, what is wrong in a pair is said once.
                    Some(problem) if in_pair(&path) => wrapped.accessible_description(problem),
                    problem => wrapped.error_text(problem),
                };
                Box::new(wrapped)
            }
        };
        if !field.expressions {
            return wrapped;
        }
        // The switch between value and expression sits above the field, outside it, so the
        // field's label still names the field.
        let nothing = match &field.kind {
            ParamKind::Json => written(String::new(), None, None),
            _ => Value::Null,
        };
        let mode = value.map(
            |v| usize::from(v.get(EXPRESSION_KEY).is_some()),
            move |v, mode: usize| match (mode, v.get(EXPRESSION_KEY).is_some()) {
                // The value written becomes the expression's first words.
                (1, false) => *v = serde_json::json!({ EXPRESSION_KEY: words(v) }),
                (0, true) => *v = nothing.clone(),
                _ => {}
            },
        );
        Box::new(
            VStack::new((
                HStack::new((
                    Spacer::new(),
                    SegmentedControl::new(
                        mode,
                        [self.labels.param_fixed.clone(), self.labels.param_expression.clone()],
                    )
                    .label(format!("{}: {}", field.label, self.labels.param_mode)),
                )),
                wrapped,
            ))
            .spacing(4.0)
            .align(Align::Stretch),
        )
    }

    /// The editor of a value of `field`'s kind.
    fn editor(&self, field: &ParamField, value: Binding<Value>, path: &[Step]) -> AnyView {
        match &field.kind {
            ParamKind::Text => Box::new(TextField::new(text_of(value, path))),
            ParamKind::LongText => Box::new(TextArea::new(text_of(value, path))),
            ParamKind::Number => {
                // Out of focus the field shows the decimals the number has, and a whole one none:
                // with a fixed count, 2.5 would be kept and shown as 3.
                let decimals = value.get().as_f64().map_or(0, fraction_digits);
                Box::new(
                    NumberField::new(
                        value.map(|v| v.as_f64(), |v, n: Option<f64>| *v = n.map_or(Value::Null, number)),
                    )
                    .decimals(decimals),
                )
            }
            ParamKind::Boolean => Box::new(
                Toggle::new(value.map(|v| v.as_bool().unwrap_or(false), |v, b: bool| *v = Value::Bool(b)))
                    .label(field.label.clone()),
            ),
            ParamKind::Choice(options) => self.choice(field, value, options),
            ParamKind::MultiChoice(options) => self.choices(field, value, options),
            ParamKind::Loaded => match self.options.get(&field.name) {
                Some(ParamOptions::Ready(options)) => self.choice(field, value, options),
                Some(ParamOptions::Failed(why)) => {
                    let (load, name, draft) = (self.on_load.clone(), field.name.clone(), self.draft.clone());
                    Box::new(
                        Alert::new(self.labels.param_load_failed.clone(), why.clone())
                            .tone(Tone::Danger)
                            .action(self.labels.param_retry.clone(), move || {
                                if let Some(load) = &load {
                                    load(&name, &ParamValues(values_of(&draft.get())));
                                }
                            }),
                    )
                }
                _ => Box::new(
                    HStack::new((
                        Spinner::new(),
                        Text::new(self.labels.param_loading.clone())
                            .style(TextStyle::Callout)
                            .foreground(Semantic::InkMuted),
                    ))
                    .spacing(8.0)
                    .align(Align::Center),
                ),
            },
            ParamKind::Group(inner) => {
                let rows: Vec<AnyView> = inner
                    .iter()
                    .filter(|f| shown(f, &read(&self.draft.get(), path)))
                    .map(|f| self.field(f, [path, &[Step::Key(f.name.clone())]].concat()))
                    .collect();
                let mut parts: Vec<AnyView> =
                    vec![Box::new(Text::new(field.label.clone()).style(TextStyle::Headline))];
                if let Some(hint) = &field.hint {
                    parts.push(Box::new(caption(hint)));
                }
                parts.push(Box::new(VStack::new(rows).spacing(10.0).align(Align::Stretch)));
                Box::new(VStack::new(parts).spacing(8.0).align(Align::Stretch))
            }
            ParamKind::List(inner) => self.list(field, inner, value, path),
            ParamKind::Pairs { key_label, value: inner } => self.pairs(field, key_label, inner, value, path),
            ParamKind::Json => match &self.json_editor {
                Some(editor) => editor(json_of(value)),
                None => Box::new(TextArea::new(json_of(value))),
            },
        }
    }

    fn choice(&self, field: &ParamField, value: Binding<Value>, options: &[(String, String)]) -> AnyView {
        let values: Vec<String> = options.iter().map(|(v, _)| v.clone()).collect();
        let words: Vec<String> = std::iter::once(self.labels.param_none.clone())
            .chain(options.iter().map(|(_, w)| w.clone()))
            .collect();
        let (find, keep) = (values.clone(), values);
        let selected = value.map(
            move |v| v.as_str().and_then(|s| find.iter().position(|x| x == s)).map_or(0, |i| i + 1),
            move |v, i: usize| {
                *v = if i == 0 {
                    Value::Null
                } else {
                    keep.get(i - 1).cloned().map_or(Value::Null, Value::String)
                }
            },
        );
        // As wide as the form, as the text fields beside it are.
        Box::new(Select::new(selected, words).label(field.label.clone()).fill())
    }

    /// Several of `options`, as tags. Only values of the list are kept: one typed or pasted that is
    /// not there never reaches the values.
    fn choices(&self, field: &ParamField, value: Binding<Value>, options: &[(String, String)]) -> AnyView {
        let allowed: Vec<String> = options.iter().map(|(v, _)| v.clone()).collect();
        let selected = value.map(
            |v| v.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
            move |v, tags: Vec<String>| {
                *v = Value::Array(
                    tags.into_iter().filter(|t| allowed.contains(t)).map(Value::String).collect(),
                );
            },
        );
        let items = options.iter().map(|(v, w)| LookupItem::new(v.clone(), w.clone())).collect();
        // As wide as the form, as the text fields beside it are.
        Box::new(TagBox::new(selected, items).label(field.label.clone()).fill())
    }

    fn list(
        &self,
        field: &ParamField,
        inner: &[ParamField],
        value: Binding<Value>,
        path: &[Step],
    ) -> AnyView {
        let count = value.get().as_array().map_or(0, Vec::len);
        let mut rows: Vec<AnyView> = Vec::new();
        for i in 0..count {
            let row: Vec<Step> = [path, &[Step::Row(i)]].concat();
            let cells = inner
                .iter()
                .map(|f| self.field(f, [&row[..], &[Step::Key(f.name.clone())]].concat()))
                .collect();
            let gone = value.clone();
            rows.push(self.row(i, cells, move || {
                gone.update(|v| {
                    if let Some(list) = v.as_array_mut()
                        && i < list.len()
                    {
                        list.remove(i);
                    }
                });
            }));
        }
        let fresh = Value::Object(with_defaults(inner, Map::new()));
        self.stacked(field, field.hint.as_deref(), rows, move || {
            let row = fresh.clone();
            value.update(|v| match v.as_array_mut() {
                Some(list) => list.push(row),
                None => *v = Value::Array(vec![row]),
            });
        })
    }

    /// Rows of a name and of a value of `inner`. What is wrong in a row is said under it, and, to
    /// who does not see it, by the field that is wrong.
    fn pairs(
        &self,
        field: &ParamField,
        key_label: &str,
        inner: &ParamField,
        value: Binding<Value>,
        path: &[Step],
    ) -> AnyView {
        let now = value.get();
        let mut rows: Vec<AnyView> = Vec::new();
        for (i, problem) in name_problems(&now, key_label, &self.labels).into_iter().enumerate() {
            let problem = problem.filter(|_| self.tell_names);
            let name = value.map(
                move |v| names(v).into_iter().nth(i).unwrap_or_default(),
                move |v, name: String| {
                    if let Some(slot) = rows_mut(v).and_then(|rows| rows.get_mut(i)?.get_mut(0)) {
                        *slot = Value::String(name);
                    }
                },
            );
            let mut cell = FormField::new(
                key_label,
                Takes {
                    inner: Box::new(TextField::new(name)),
                    take: None,
                    refused: self.labels.param_no_field.clone(),
                },
            );
            if let Some(problem) = &problem {
                cell = cell.accessible_description(problem.clone());
            }
            let cells: Vec<AnyView> =
                vec![Box::new(cell), self.field(inner, [path, &[Step::Pair(i)]].concat())];
            let gone = value.clone();
            let row = self.row(i, cells, move || {
                gone.update(|v| {
                    if let Some(rows) = rows_mut(v)
                        && i < rows.len()
                    {
                        rows.remove(i);
                    }
                });
            });
            let typed = pair(&now, i).and_then(|v| text_problem(v, &self.labels));
            // The row stays the first of its stack, so its fields keep the focus as a line comes
            // and goes.
            let mut lines = vec![row];
            lines.extend(problem.into_iter().chain(typed).map(problem_line));
            rows.push(Box::new(VStack::new(lines).spacing(4.0).align(Align::Stretch)));
        }
        let fresh = with_defaults(std::slice::from_ref(inner), Map::new());
        let fresh = fresh.get(&inner.name).cloned().unwrap_or_else(|| match inner.kind {
            // What the field shows while nobody touches it.
            ParamKind::Text | ParamKind::LongText => Value::String(String::new()),
            ParamKind::Boolean => Value::Bool(false),
            _ => Value::Null,
        });
        self.stacked(field, field.hint.as_deref(), rows, move || {
            let row = serde_json::json!(["", fresh]);
            value.update(|v| {
                if let Some(rows) = rows_mut(v) {
                    rows.push(row);
                }
            });
        })
    }

    /// A row of a list or of pairs: its cells side by side, and the button that takes it away.
    fn row(&self, i: usize, cells: Vec<AnyView>, remove: impl Fn() + 'static) -> AnyView {
        let cells: Vec<AnyView> =
            cells.into_iter().map(|cell| -> AnyView { Box::new(VStack::new((cell,)).grow(1.0)) }).collect();
        Box::new(
            HStack::new((
                HStack::new(cells).spacing(8.0).align(Align::End).grow(1.0),
                IconButton::new(IconName::Trash2)
                    .label(self.labels.param_remove.replace("{0}", &(i + 1).to_string()))
                    .style(ButtonStyle::Ghost)
                    .size(ButtonSize::Small)
                    .on_click(remove),
            ))
            .spacing(8.0)
            .align(Align::End),
        )
    }

    /// A list or pairs: the title, a line to explain it, the rows and the button that adds one.
    fn stacked(
        &self,
        field: &ParamField,
        hint: Option<&str>,
        rows: Vec<AnyView>,
        add: impl Fn() + 'static,
    ) -> AnyView {
        let mut parts: Vec<AnyView> =
            vec![Box::new(Text::new(field.label.clone()).style(TextStyle::Headline))];
        if let Some(hint) = hint {
            parts.push(Box::new(caption(hint)));
        }
        parts.push(Box::new(VStack::new(rows).spacing(8.0).align(Align::Stretch)));
        parts.push(Box::new(
            Button::new(self.labels.param_add.clone())
                .icon(IconName::Plus)
                .style(ButtonStyle::Secondary)
                .size(ButtonSize::Small)
                .on_click(add),
        ));
        Box::new(VStack::new(parts).spacing(8.0).align(Align::Start))
    }
}

/// A line that explains the field above it.
fn caption(text: &str) -> Text {
    Text::new(text).style(TextStyle::Caption).foreground(Semantic::InkMuted)
}

/// A line that says what is wrong.
fn problem_line(text: String) -> AnyView {
    Box::new(Text::new(text).style(TextStyle::Callout).foreground(Semantic::Danger))
}

/// Whether what is at `path` is the value of a pair.
fn in_pair(path: &[Step]) -> bool {
    matches!(path.last(), Some(Step::Pair(_)))
}

/// A number as JSON: a whole one stays whole, for who reads it with `as_i64` or `as_u64`.
fn number(n: f64) -> Value {
    if n.fract() != 0.0 {
        Value::from(n)
    } else if (i64::MIN as f64..i64::MAX as f64).contains(&n) {
        Value::from(n as i64)
    } else if (0.0..u64::MAX as f64).contains(&n) {
        Value::from(n as u64)
    } else {
        Value::from(n)
    }
}

/// A value as text: what was typed for it, text as it is, nothing as empty and the rest written.
fn words(value: &Value) -> String {
    match value.get(WRITTEN).unwrap_or(value) {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// A value as JSON to edit: what was typed for it, nothing as empty and the rest over several lines.
fn json_words(value: &Value) -> String {
    match value.get(WRITTEN) {
        Some(typed) => typed.as_str().unwrap_or_default().to_owned(),
        None if value.is_null() => String::new(),
        None => format!("{value:#}"),
    }
}

/// The value `text` says, or the line and the column where it stops being JSON.
fn read_json(text: &str) -> Result<Value, (usize, usize)> {
    serde_json::from_str(text).map_err(|error| match json_error(text) {
        Some((from, _)) => line_and_column(text, from),
        // Well written, and still more than a value holds, as a number of a thousand digits.
        None => (error.line(), error.column()),
    })
}

/// The value at `path` as text. A pair takes any value, so there one that is not text is kept as
/// it is: it shows as JSON and what is typed over it is read as JSON again, or as text when it is
/// not one. A list or an object half typed is no text someone meant: it says where it is wrong.
fn text_of(value: Binding<Value>, path: &[Step]) -> Binding<String> {
    if !in_pair(path) {
        return value.map(words, |v, text: String| *v = Value::String(text));
    }
    value.map(words, |v, text: String| {
        if matches!(v, Value::Null | Value::String(_)) {
            *v = Value::String(text);
            return;
        }
        let last = meaning(v);
        let nested = matches!(last, Some(Value::Array(_) | Value::Object(_)));
        *v = match read_json(&text) {
            Ok(value) => written(text, Some(value), None),
            Err(place) if nested && !text.trim().is_empty() => written(text, last, Some(place)),
            Err(_) => written(text.clone(), Some(Value::String(text)), None),
        };
    })
}

/// A value as the JSON a person writes: the text stays as it was typed. While it is wrong it stands
/// for what it said the last time it was right, and with nothing written for no value.
fn json_of(value: Binding<Value>) -> Binding<String> {
    value.map(json_words, |v, text: String| {
        let last = if v.is_null() { None } else { meaning(v) };
        *v = match read_json(&text) {
            _ if text.trim().is_empty() => written(text, None, None),
            Ok(value) => written(text, Some(value), None),
            Err(place) => written(text, last, Some(place)),
        };
    })
}

/// The fields, in groups too, that load their options, with the path of the object they sit in.
fn loaded<'a>(fields: &'a [ParamField], out: &mut Vec<&'a ParamField>) {
    for field in fields {
        match &field.kind {
            ParamKind::Loaded => out.push(field),
            ParamKind::Group(inner) => loaded(inner, out),
            _ => {}
        }
    }
}

impl View for ParameterForm {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let labels = cx.labels();
        let committed = with_defaults(&self.fields, self.values.get().0);
        let draft = cx.use_state(|| Value::Object(committed.clone()));
        let seen = cx.use_state(|| committed.clone());
        let errors = cx.use_state(Vec::<String>::new);
        let asked = cx.use_state(BTreeMap::<String, Value>::new);
        // Aplicar refused something half written: each says what is wrong, until none is left.
        let refused = cx.use_state(|| false);
        // Values changed from outside, as another node chosen: the copy starts again from them.
        if seen.get() != committed {
            seen.set(committed.clone());
            draft.set(Value::Object(committed.clone()));
            errors.set(Vec::new());
            refused.set(false);
        }
        let now = draft.get();
        let mut with_options = Vec::new();
        loaded(&self.fields, &mut with_options);
        for field in with_options {
            // What its options depend on now: asked again when it changes.
            let key = Value::Array(
                field
                    .depends_on
                    .iter()
                    .map(|d| now.get(d.as_str()).and_then(meaning).unwrap_or(Value::Null))
                    .collect(),
            );
            if asked.get().get(&field.name) != Some(&key) {
                asked.update(|a| {
                    a.insert(field.name.clone(), key.clone());
                });
                if let Some(load) = &self.on_load {
                    load(&field.name, &ParamValues(values_of(&now)));
                }
            }
            // A choice the options no longer have is cleared.
            if let Some(ParamOptions::Ready(options)) = self.options.get(&field.name)
                && let Some(chosen) = now.get(field.name.as_str()).and_then(Value::as_str)
                && !options.iter().any(|(v, _)| v == chosen)
            {
                draft.update(|d| write(d, &[Step::Key(field.name.clone())], Value::Null));
            }
        }

        let now = draft.get();
        let given = values_of(&now);
        let changed = given != committed;
        let open = unfinished(&self.fields, &now, &labels);
        if open.is_empty() {
            refused.set_if_changed(false);
        }
        if self.live {
            errors.set_if_changed(missing(&self.fields, &now, &labels.param_required));
            if changed {
                let given = ParamValues(given);
                seen.set(given.0.clone());
                self.values.set(given.clone());
                if let Some(on_apply) = &self.on_apply {
                    on_apply(&given);
                }
            }
        }

        let parts = Parts {
            draft: draft.clone(),
            options: self.options.clone(),
            on_load: self.on_load.clone(),
            json_editor: self.json_editor.clone(),
            labels: labels.clone(),
            tell_names: self.live || refused.get(),
        };
        let rows: Vec<AnyView> = self
            .fields
            .iter()
            .filter(|f| shown(f, &now))
            .map(|f| parts.field(f, vec![Step::Key(f.name.clone())]))
            .collect();
        let rows = VStack::new(rows).spacing(12.0).align(Align::Stretch);
        // What is half written changes no value, and is still there to forget, or to apply and
        // hear what it lacks.
        let undecided = changed || !open.is_empty();
        let mut wrong = errors.get();
        if refused.get() {
            wrong.extend(open);
        }
        let wrong: Vec<AnyView> = wrong.into_iter().map(problem_line).collect();
        let wrong = VStack::new(wrong).spacing(4.0);
        if self.live {
            return cx.child(&VStack::new((rows, wrong)).spacing(14.0).align(Align::Stretch));
        }

        let (fields, values, on_apply) = (self.fields.clone(), self.values.clone(), self.on_apply.clone());
        let (apply_draft, apply_seen, apply_errors) = (draft.clone(), seen.clone(), errors.clone());
        let (apply_refused, apply_labels) = (refused.clone(), labels.clone());
        let apply = move || {
            let now = apply_draft.get();
            let lacking = missing(&fields, &now, &apply_labels.param_required);
            let open = !unfinished(&fields, &now, &apply_labels).is_empty();
            let refuse = open || !lacking.is_empty();
            apply_errors.set(lacking);
            apply_refused.set(open);
            if refuse {
                return;
            }
            let given = ParamValues(values_of(&now));
            values.set(given.clone());
            // Taken as given, the copy stays as it was written: the pairs in their order, the JSON
            // with its lines.
            if with_defaults(&fields, values.get().0) == given.0 {
                apply_seen.set(given.0.clone());
            }
            if let Some(on_apply) = &on_apply {
                on_apply(&given);
            }
        };
        let (back, back_errors, back_refused) = (draft, errors, refused);
        let (back_values, back_fields, on_discard) =
            (self.values.clone(), self.fields.clone(), self.on_discard.clone());
        let discard = move || {
            back.set(Value::Object(with_defaults(&back_fields, back_values.get().0)));
            back_errors.set(Vec::new());
            back_refused.set(false);
            if let Some(on_discard) = &on_discard {
                on_discard();
            }
        };
        cx.child(
            &VStack::new((
                rows,
                wrong,
                HStack::new((
                    Spacer::new(),
                    Button::new(labels.param_discard.clone())
                        .style(ButtonStyle::Ghost)
                        .disabled(!undecided)
                        .on_click(discard),
                    Button::new(labels.param_apply.clone())
                        .icon(IconName::Check)
                        .disabled(!undecided)
                        .on_click(apply),
                ))
                .spacing(8.0)
                .align(Align::Center),
            ))
            .spacing(14.0)
            .align(Align::Stretch),
        )
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_whole_number_stays_whole_as_far_as_json_keeps_one() {
        assert_eq!(number(2000.0), json!(2000));
        assert_eq!(number(2000.0).as_i64(), Some(2000));
        assert_eq!(number(-3.0).as_i64(), Some(-3));
        assert_eq!(number(-0.0), json!(0));
        assert_eq!(number(2.5), json!(2.5));
        assert_eq!(number(1e19).as_u64(), Some(10_000_000_000_000_000_000), "past what i64 holds");
        assert_eq!(number(1e20), json!(1e20), "past every whole number of JSON");
        assert_eq!(number(-1e19), json!(-1e19));
        assert_eq!(number(f64::NAN), Value::Null);
    }

    #[test]
    fn what_nobody_touched_is_what_it_was() {
        let stored = json!({
            "a": { "x": [1, 2.0, null, { "y": "z" }] },
            "big": 9_007_199_254_740_993_u64,
            "e": { "$expr": "[valor]" },
        });
        assert_eq!(meaning(&stored), Some(stored.clone()));
        assert_eq!(meaning(&stored).map(|v| v.to_string()), Some(stored.to_string()), "to the digit");
    }

    #[test]
    fn pairs_keep_their_rows_and_stand_for_the_object_the_right_ones_make() {
        let mut pairs = json!({ "a": 1, "b": 2 });
        write(&mut pairs, &[Step::Pair(1)], json!(3));
        assert_eq!(names(&pairs), ["a", "b"]);
        assert_eq!(read(&pairs, &[Step::Pair(1)]), json!(3));
        let rows = rows_mut(&mut pairs).expect("kept as rows");
        rows.insert(0, json!(["z", 0]));
        rows.push(json!(["a", 9]));
        rows.push(json!([" ", 9]));
        assert_eq!(names(&pairs), ["z", "a", "b", "a", " "], "in the order they were written");
        assert_eq!(meaning(&pairs), Some(json!({ "z": 0, "a": 1, "b": 3 })));
    }
}
