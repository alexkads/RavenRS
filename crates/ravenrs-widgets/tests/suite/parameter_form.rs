//! `ParameterForm`: a form made from a schema, driven through what screen readers see: lists of
//! rows, options that depend on another field, a failed load, Descartar, expressions, pairs of a
//! name and a value, JSON written as text and whole numbers.
#![allow(clippy::expect_used, reason = "test helpers fail loudly")]

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs_core::{AccessAction, Event, Key, Modifiers, PointerButton, Role, Size};
use ravenrs_reactive::State;
use ravenrs_style::Theme;
use ravenrs_widgets::*;
use serde_json::{Value, json};

fn ui(root: impl View + 'static) -> Ui {
    let mut ui = Ui::new(root, Theme::raven_dark());
    ui.set_viewport(Size::new(900.0, 900.0), 1.0);
    settle(&mut ui);
    ui
}

fn settle(ui: &mut Ui) {
    for _ in 0..3 {
        ui.update();
    }
}

fn has(ui: &mut Ui, text: &str) -> bool {
    ui.access_tree()
        .nodes
        .iter()
        .any(|n| [&n.name, &n.value, &n.description].into_iter().flatten().any(|t| t.contains(text)))
}

fn act(ui: &mut Ui, name: &str, action: AccessAction) {
    let id = ui.access_tree().nodes.iter().find(|n| n.name.as_deref() == Some(name)).expect(name).id;
    ui.perform_action(id, action);
    settle(ui);
}

fn press(ui: &mut Ui, name: &str) {
    act(ui, name, AccessAction::Click);
}

/// Types `text` at the end of the field `name`.
fn type_into(ui: &mut Ui, name: &str, text: &str) {
    let at = ui
        .access_tree()
        .nodes
        .iter()
        .find(|n| n.name.as_deref() == Some(name) && n.role == Role::TextInput)
        .expect(name)
        .bounds
        .center();
    ui.handle_event(&Event::PointerMove { position: at });
    ui.handle_event(&Event::PointerDown { position: at, button: PointerButton::Primary });
    ui.handle_event(&Event::PointerUp { position: at, button: PointerButton::Primary });
    ui.update();
    ui.handle_event(&Event::KeyDown { key: Key::End, modifiers: Modifiers::default() });
    ui.update();
    for c in text.chars() {
        let key = if c == ' ' { Key::Space } else { Key::Character(c.to_string()) };
        ui.handle_event(&Event::KeyDown { key, modifiers: Modifiers::default() });
        ui.update();
    }
    settle(ui);
}

fn map(value: Value) -> ParamValues {
    ParamValues::from(value.as_object().cloned().unwrap_or_default())
}

/// The text fields called `name`, in order: the id, the text and what is said after the name.
fn held(ui: &mut Ui, name: &str) -> Vec<(u64, String, Option<String>)> {
    ui.access_tree()
        .nodes
        .iter()
        .filter(|n| n.role == Role::TextInput && n.name.as_deref() == Some(name))
        .map(|n| (n.id, n.value.clone().unwrap_or_default(), n.description.clone()))
        .collect()
}

fn texts(ui: &mut Ui, name: &str) -> Vec<String> {
    held(ui, name).into_iter().map(|(_, text, _)| text).collect()
}

fn said(ui: &mut Ui, name: &str, i: usize) -> Option<String> {
    held(ui, name)[i].2.clone()
}

/// Writes `text` over what the field `name` number `i` has.
fn put(ui: &mut Ui, name: &str, i: usize, text: &str) {
    let id = held(ui, name)[i].0;
    ui.set_access_value(id, text);
    settle(ui);
}

fn given(values: &State<ParamValues>, name: &str) -> Option<Value> {
    values.get().get(name).cloned()
}

fn headers() -> ParamField {
    let value = ParamField::new("value", "Value", ParamKind::Text);
    ParamField::new("headers", "Headers", ParamKind::pairs("Name", value))
}

fn body() -> ParamField {
    ParamField::new("body", "Body", ParamKind::Json)
}

#[test]
fn a_list_of_headers_grows_and_shrinks_and_apply_asks_for_what_is_required() {
    let fields = vec![
        ParamField::new("url", "URL", ParamKind::Text).required(),
        ParamField::new(
            "headers",
            "Headers",
            ParamKind::List(vec![
                ParamField::new("name", "Name", ParamKind::Text),
                ParamField::new("value", "Value", ParamKind::Text).default("1"),
            ]),
        ),
    ];
    let values = State::new(ParamValues::new());
    let mut ui = ui(ParameterForm::new(fields, values.binding()));
    press(&mut ui, "Add");
    press(&mut ui, "Add");
    assert!(has(&mut ui, "Remove row 2"), "two rows");
    press(&mut ui, "Apply");
    assert!(has(&mut ui, "URL is required"), "nothing is given back with a required field empty");
    assert!(values.get().0.is_empty());
    type_into(&mut ui, "URL", "https://x");
    press(&mut ui, "Apply");
    assert_eq!(values.get().get("url").cloned().unwrap_or(Value::Null), json!("https://x"));
    assert_eq!(
        values.get().get("headers").cloned().unwrap_or(Value::Null),
        json!([{ "value": "1" }, { "value": "1" }]),
        "rows with their defaults"
    );
    press(&mut ui, "Remove row 1");
    press(&mut ui, "Apply");
    assert_eq!(values.get().get("headers").cloned().unwrap_or(Value::Null).as_array().map(Vec::len), Some(1));
}

#[test]
fn options_that_depend_on_a_field_are_asked_again_and_a_choice_they_lost_is_cleared() {
    let calls: Rc<RefCell<Vec<(String, Value)>>> = Rc::default();
    let options = State::new(ParamOptions::Loading);
    let values = State::new(map(json!({ "file": "x", "sheet": "b" })));
    let fields = vec![
        ParamField::new("file", "File", ParamKind::Text),
        ParamField::new("sheet", "Sheet", ParamKind::Loaded).depends_on(["file"]),
    ];
    let (heard, shown, bound) = (calls.clone(), options.clone(), values.clone());
    let mut ui = ui(view_fn(move || {
        let heard = heard.clone();
        ParameterForm::new(fields.clone(), bound.binding()).options("sheet", shown.get()).on_load(
            move |field, now| {
                heard.borrow_mut().push((field.to_owned(), now.get("file").cloned().unwrap_or(Value::Null)))
            },
        )
    }));
    assert_eq!(*calls.borrow(), [("sheet".to_owned(), json!("x"))], "asked the first time it shows");
    assert!(has(&mut ui, "Loading the options"));

    options.set(ParamOptions::Ready(vec![("a".into(), "A".into()), ("b".into(), "B".into())]));
    settle(&mut ui);
    type_into(&mut ui, "File", "y");
    assert_eq!(
        calls.borrow().last(),
        Some(&("sheet".to_owned(), json!("xy"))),
        "asked again with the new file"
    );
    options.set(ParamOptions::Ready(vec![("c".into(), "C".into())]));
    settle(&mut ui);
    press(&mut ui, "Apply");
    assert_eq!(
        values.get().get("sheet").cloned().unwrap_or(Value::Null),
        Value::Null,
        "the sheet the new file lacks is cleared"
    );

    options.set(ParamOptions::Failed("offline".into()));
    settle(&mut ui);
    assert!(has(&mut ui, "The options could not be loaded"), "the failure says so");
    assert!(has(&mut ui, "File"), "and the rest of the form stays");
    let before = calls.borrow().len();
    press(&mut ui, "Try again");
    assert_eq!(calls.borrow().len(), before + 1, "Try again asks once more");
}

#[test]
fn an_expression_is_kept_as_one_and_discard_forgets_everything_edited() {
    let values = State::new(map(json!({ "condition": "paid", "mode": "fast" })));
    let fields = vec![
        ParamField::new("condition", "Condition", ParamKind::Text).expressions(),
        ParamField::new(
            "mode",
            "Mode",
            ParamKind::Choice(vec![("fast".into(), "Fast".into()), ("safe".into(), "Safe".into())]),
        ),
        ParamField::new("retries", "Retries", ParamKind::Number).default(3).shown_when("mode", "safe"),
    ];
    let discarded = State::new(false);
    let d = discarded.clone();
    let mut ui = ui(ParameterForm::new(fields, values.binding()).on_discard(move || d.set(true)));
    assert!(!has(&mut ui, "Retries"), "shown only in the safe mode");
    press(&mut ui, "Expression");
    type_into(&mut ui, "Condition", " = true");
    press(&mut ui, "Discard");
    assert!(discarded.get());
    assert_eq!(
        values.get().get("condition").cloned().unwrap_or(Value::Null),
        json!("paid"),
        "nothing edited reached the values"
    );
    assert!(!has(&mut ui, "paid = true"), "and the copy went back");

    press(&mut ui, "Expression");
    type_into(&mut ui, "Condition", " = true");
    press(&mut ui, "Apply");
    assert_eq!(
        values.get().get("condition").cloned().unwrap_or(Value::Null),
        json!({ EXPRESSION_KEY: "paid = true" }),
        "kept as an expression"
    );
    assert_eq!(
        values.get().get("retries").cloned().unwrap_or(Value::Null),
        json!(3),
        "a default fills what the values lacked"
    );
}

#[test]
fn a_whole_number_typed_is_given_back_whole_and_the_ones_nobody_edited_as_they_were() {
    let number = |name: &str, label: &str| ParamField::new(name, label, ParamKind::Number);
    let fields = vec![number("big", "Big"), number("half", "Half"), number("wait", "Wait")];
    let values = State::new(map(json!({ "big": 9_007_199_254_740_993_u64, "half": 2.0, "wait": null })));
    let mut ui = ui(ParameterForm::new(fields, values.binding()));
    // Going by a field with the pointer and the keyboard edits nothing.
    type_into(&mut ui, "Big", "");
    type_into(&mut ui, "Half", "");
    type_into(&mut ui, "Wait", "2000");
    press(&mut ui, "Apply");
    assert_eq!(given(&values, "wait").and_then(|v| v.as_i64()), Some(2000));
    assert_eq!(
        Value::Object(values.get().into_map()).to_string(),
        r#"{"big":9007199254740993,"half":2.0,"wait":2000}"#,
        "the big one is more than an f64 keeps to the digit"
    );
}

#[test]
fn a_number_is_read_in_the_language_of_the_form_and_a_cleared_one_is_null() {
    for (labels, rate, apply) in [(Labels::default(), "2.5", "Apply"), (Labels::pt_br(), "2,5", "Aplicar")] {
        let fields = vec![
            ParamField::new("rate", "Rate", ParamKind::Number),
            ParamField::new("shift", "Shift", ParamKind::Number),
        ];
        let values = State::new(ParamValues::new());
        let mut ui = ui(Localized::new(labels, ParameterForm::new(fields, values.binding())));
        type_into(&mut ui, "Rate", rate);
        type_into(&mut ui, "Shift", "-3");
        press(&mut ui, apply);
        assert_eq!(values.get(), map(json!({ "rate": 2.5, "shift": -3 })));
        put(&mut ui, "Shift", 0, "");
        press(&mut ui, apply);
        assert_eq!(values.get(), map(json!({ "rate": 2.5, "shift": null })));
    }

    let values = State::new(map(json!({ "wait": 5 })));
    let wait = ParamField::new("wait", "Wait", ParamKind::Number).required();
    let mut ui = ui(ParameterForm::new(vec![wait], values.binding()));
    put(&mut ui, "Wait", 0, "");
    press(&mut ui, "Apply");
    assert!(has(&mut ui, "Wait is required"));
    assert_eq!(values.get(), map(json!({ "wait": 5 })));
}

#[test]
fn pairs_are_given_back_as_an_object_and_a_row_removed_takes_its_key() {
    let values = State::new(ParamValues::new());
    let mut ui = ui(ParameterForm::new(vec![headers()], values.binding()));
    press(&mut ui, "Add");
    type_into(&mut ui, "Name", "Accept");
    type_into(&mut ui, "Value", "text/csv");
    press(&mut ui, "Add");
    put(&mut ui, "Name", 1, "X-Id");
    press(&mut ui, "Apply");
    assert_eq!(given(&values, "headers"), Some(json!({ "Accept": "text/csv", "X-Id": "" })));
    press(&mut ui, "Remove row 1");
    press(&mut ui, "Apply");
    assert_eq!(given(&values, "headers"), Some(json!({ "X-Id": "" })));
}

#[test]
fn a_pair_with_no_name_or_with_the_name_of_another_is_refused_in_its_row() {
    let values = State::new(map(json!({ "headers": { "Accept": "a" } })));
    let mut ui = ui(ParameterForm::new(vec![headers()], values.binding()));
    press(&mut ui, "Add");
    assert!(!has(&mut ui, "Name is required"), "a row just added is not wrong yet");
    press(&mut ui, "Apply");
    assert_eq!(said(&mut ui, "Name", 1).as_deref(), Some("Name is required"));
    assert!(has(&mut ui, "Headers: Name is required"), "and the end of the form says in which field");
    put(&mut ui, "Name", 1, "Accept");
    assert_eq!(said(&mut ui, "Name", 1).as_deref(), Some("Another row already uses the name Accept"));
    assert_eq!(said(&mut ui, "Name", 0), None, "the first to have it is right");
    press(&mut ui, "Apply");
    assert_eq!(given(&values, "headers"), Some(json!({ "Accept": "a" })), "nothing went out");

    put(&mut ui, "Name", 1, "X-Id");
    assert!(!has(&mut ui, "Another row already uses"), "it goes away once it is right");
    press(&mut ui, "Apply");
    assert_eq!(given(&values, "headers"), Some(json!({ "Accept": "a", "X-Id": "" })));
    press(&mut ui, "Add");
    assert!(!has(&mut ui, "Name is required"), "and the next one waits for Apply again");
}

#[test]
fn pairs_stay_in_the_order_they_were_written_after_apply() {
    let values = State::new(ParamValues::new());
    let mut ui = ui(ParameterForm::new(vec![headers()], values.binding()));
    for (i, name) in ["Zone", "Accept"].into_iter().enumerate() {
        press(&mut ui, "Add");
        put(&mut ui, "Name", i, name);
    }
    press(&mut ui, "Apply");
    assert_eq!(given(&values, "headers"), Some(json!({ "Accept": "", "Zone": "" })));
    assert_eq!(texts(&mut ui, "Name"), ["Zone", "Accept"]);
}

#[test]
fn a_pair_holds_an_expression_as_any_field_does() {
    let value = ParamField::new("value", "Value", ParamKind::Text).expressions();
    let fields = vec![ParamField::new("set", "Set", ParamKind::pairs("Field", value))];
    let values = State::new(map(json!({ "set": { "total": "price" } })));
    let mut ui = ui(ParameterForm::new(fields, values.binding()));
    press(&mut ui, "Expression");
    type_into(&mut ui, "Value", " * 2");
    press(&mut ui, "Apply");
    assert_eq!(given(&values, "set"), Some(json!({ "total": { EXPRESSION_KEY: "price * 2" } })));
}

#[test]
fn a_value_of_a_pair_that_is_not_text_keeps_its_type() {
    let stored = json!({ "count": 3, "lines": [1, 2], "none": null, "ok": true });
    let values = State::new(map(json!({ "headers": stored })));
    let mut ui = ui(ParameterForm::new(vec![headers()], values.binding()));
    assert_eq!(texts(&mut ui, "Value"), ["3", "[1,2]", "", "true"]);
    // A number emptied and written again is still one.
    put(&mut ui, "Value", 0, "");
    put(&mut ui, "Value", 0, "40");
    // A list half written is no text someone meant to give.
    put(&mut ui, "Value", 1, "[1, ");
    assert_eq!(said(&mut ui, "Value", 1).as_deref(), Some("Invalid JSON at line 1, column 4"));
    press(&mut ui, "Apply");
    assert!(has(&mut ui, "Value: Invalid JSON at line 1, column 4"));
    assert_eq!(given(&values, "headers"), Some(stored), "nothing went out");

    put(&mut ui, "Value", 1, "[1, 9]");
    press(&mut ui, "Apply");
    let kept = json!({ "count": 40, "lines": [1, 9], "none": null, "ok": true });
    assert_eq!(given(&values, "headers"), Some(kept));
    put(&mut ui, "Value", 0, "many");
    press(&mut ui, "Apply");
    let kept = json!({ "count": "many", "lines": [1, 9], "none": null, "ok": true });
    assert_eq!(given(&values, "headers"), Some(kept), "what is no longer a number is a text");
}

#[test]
fn json_half_typed_stays_in_its_field_and_says_the_line_and_the_column() {
    let values = State::new(map(json!({ "body": { "paid": true } })));
    let mut ui = ui(ParameterForm::new(vec![body()], values.binding()));
    assert_eq!(texts(&mut ui, "Body"), ["{\n  \"paid\": true\n}"]);
    put(&mut ui, "Body", 0, "{\n  \"paid\": tru\n}");
    assert_eq!(said(&mut ui, "Body", 0).as_deref(), Some("Invalid JSON at line 2, column 11"));
    press(&mut ui, "Apply");
    assert!(has(&mut ui, "Body: Invalid JSON at line 2, column 11"));
    assert_eq!(texts(&mut ui, "Body"), ["{\n  \"paid\": tru\n}"], "as it was typed");
    assert_eq!(given(&values, "body"), Some(json!({ "paid": true })), "only JSON goes out");

    put(&mut ui, "Body", 0, "{ \"paid\": false }");
    assert!(!has(&mut ui, "Invalid JSON"));
    press(&mut ui, "Apply");
    assert_eq!(given(&values, "body"), Some(json!({ "paid": false })));
    assert_eq!(texts(&mut ui, "Body"), ["{ \"paid\": false }"], "Apply leaves the text alone");
}

#[test]
fn json_with_nothing_written_takes_its_key_away_and_a_required_one_is_asked_for() {
    for required in [false, true] {
        let values = State::new(map(json!({ "body": [1] })));
        let field = if required { body().required() } else { body() };
        let mut ui = ui(ParameterForm::new(vec![field], values.binding()));
        put(&mut ui, "Body", 0, " \n");
        press(&mut ui, "Apply");
        assert_eq!(has(&mut ui, "Body is required"), required);
        assert_eq!(given(&values, "body"), required.then(|| json!([1])));
    }
}

#[test]
fn discard_forgets_json_half_typed_and_a_pair_with_no_name() {
    let values = State::new(map(json!({ "headers": { "Accept": "a" }, "body": [1] })));
    let mut ui = ui(ParameterForm::new(vec![headers(), body()], values.binding()));
    put(&mut ui, "Body", 0, "[1, ");
    press(&mut ui, "Discard");
    assert_eq!(texts(&mut ui, "Body"), ["[\n  1\n]"]);
    assert!(!has(&mut ui, "Invalid JSON"));
    press(&mut ui, "Add");
    assert_eq!(texts(&mut ui, "Name"), ["Accept", ""]);
    press(&mut ui, "Discard");
    assert_eq!(texts(&mut ui, "Name"), ["Accept"]);
}

#[test]
fn a_live_form_gives_back_only_what_is_right_and_keeps_the_rest_in_its_fields() {
    let values = State::new(ParamValues::new());
    let mut ui = ui(ParameterForm::new(vec![headers(), body()], values.binding()).live(true));
    press(&mut ui, "Add");
    assert_eq!(said(&mut ui, "Name", 0).as_deref(), Some("Name is required"), "there is no Apply to say it");
    // The line under the row goes away with the first letter, and the field keeps the keyboard.
    type_into(&mut ui, "Name", "Accept");
    assert_eq!(given(&values, "headers"), Some(json!({ "Accept": "" })));
    press(&mut ui, "Add");
    put(&mut ui, "Name", 1, "Accept");
    put(&mut ui, "Value", 1, "late");
    assert_eq!(given(&values, "headers"), Some(json!({ "Accept": "" })), "the first of a name counts");

    put(&mut ui, "Body", 0, "[1");
    assert_eq!(given(&values, "body"), None, "nothing right was written yet");
    put(&mut ui, "Body", 0, "[1]");
    put(&mut ui, "Body", 0, "[1, ");
    assert_eq!(given(&values, "body"), Some(json!([1])), "the last one that was right");
    assert_eq!(texts(&mut ui, "Body"), ["[1, "]);
}

#[test]
fn json_half_typed_in_a_field_that_no_longer_shows_does_not_stop_apply() {
    let values = State::new(map(json!({ "custom": true, "body": [1] })));
    let custom = ParamField::new("custom", "Custom", ParamKind::Boolean);
    let fields = vec![custom, body().shown_when("custom", true)];
    let mut ui = ui(ParameterForm::new(fields, values.binding()));
    put(&mut ui, "Body", 0, "[1, ");
    press(&mut ui, "Custom");
    assert!(texts(&mut ui, "Body").is_empty(), "it no longer shows");
    press(&mut ui, "Apply");
    assert_eq!(values.get(), map(json!({ "custom": false, "body": [1] })));
}

#[test]
fn pairs_and_json_work_inside_a_group_and_a_row_of_a_list() {
    let values = State::new(map(json!({
        "call": { "headers": { "A": "1" }, "body": [1] },
        "steps": [{ "headers": { "B": "2" }, "body": { "x": 1 } }],
    })));
    let fields = vec![
        ParamField::new("call", "Call", ParamKind::Group(vec![headers(), body()])),
        ParamField::new("steps", "Steps", ParamKind::List(vec![headers(), body()])),
    ];
    let mut ui = ui(ParameterForm::new(fields, values.binding()));
    put(&mut ui, "Name", 0, "");
    put(&mut ui, "Body", 1, "{");
    press(&mut ui, "Apply");
    assert!(has(&mut ui, "Headers: Name is required"), "the pair of the group");
    assert!(has(&mut ui, "Body: Invalid JSON at line 1, column 2"), "and the JSON of the row");
    put(&mut ui, "Name", 0, "C");
    put(&mut ui, "Body", 1, "{}");
    press(&mut ui, "Apply");
    assert_eq!(
        values.get(),
        map(json!({
            "call": { "headers": { "C": "1" }, "body": [1] },
            "steps": [{ "headers": { "B": "2" }, "body": {} }],
        }))
    );
}

#[cfg(feature = "code")]
#[test]
fn json_is_edited_in_the_editor_the_app_gives() {
    let values = State::new(ParamValues::new());
    let mut ui = ui(ParameterForm::new(vec![body()], values.binding())
        .json_editor(|text| Box::new(CodeEditor::new(text).language(CodeLanguage::Json))));
    assert_eq!(said(&mut ui, "Body", 0).as_deref(), Some("Escape and then Tab leaves the code"));
    type_into(&mut ui, "Body", "[1");
    assert_eq!(
        said(&mut ui, "Body", 0).as_deref(),
        Some("Invalid JSON at line 1, column 3. Escape and then Tab leaves the code"),
        "the problem once, and still the way out"
    );
    type_into(&mut ui, "Body", "]");
    press(&mut ui, "Apply");
    assert_eq!(given(&values, "body"), Some(json!([1])));
}

#[test]
fn a_number_out_of_focus_shows_the_decimals_it_has_and_a_whole_one_none() {
    for (labels, rate, eighth, apply) in
        [(Labels::default(), "2.5", "0.125", "Apply"), (Labels::pt_br(), "2,5", "0,125", "Aplicar")]
    {
        let number = |name: &str, label: &str| ParamField::new(name, label, ParamKind::Number);
        let fields = vec![number("rate", "Rate"), number("count", "Count"), number("part", "Part")];
        let values = State::new(map(json!({ "rate": 2.5, "count": 250 })));
        let mut ui = ui(Localized::new(labels, ParameterForm::new(fields, values.binding())));
        assert_eq!(texts(&mut ui, "Rate"), [rate], "not rounded to 3");
        assert_eq!(texts(&mut ui, "Count"), ["250"], "a whole number has no decimals");

        type_into(&mut ui, "Part", eighth);
        // The focus goes to another field, and what was typed is still what shows.
        type_into(&mut ui, "Count", "");
        assert_eq!(texts(&mut ui, "Part"), [eighth]);
        press(&mut ui, apply);
        assert_eq!(given(&values, "part"), Some(json!(0.125)));
        assert_eq!(given(&values, "rate"), Some(json!(2.5)));
    }
}

#[test]
fn a_group_and_a_list_show_their_hint() {
    let inside = || vec![ParamField::new("name", "Name", ParamKind::Text)];
    let fields = vec![
        ParamField::new("server", "Server", ParamKind::Group(inside())).hint("Where the mail goes out"),
        ParamField::new("people", "People", ParamKind::List(inside())).hint("One row for each person"),
    ];
    let values = State::new(ParamValues::new());
    let mut ui = ui(ParameterForm::new(fields, values.binding()));
    let tree = ui.access_tree();
    for hint in ["Where the mail goes out", "One row for each person"] {
        assert!(tree.nodes.iter().any(|n| n.name.as_deref() == Some(hint)), "screen readers read: {hint}");
    }
}

#[test]
fn a_required_list_with_no_row_is_asked_for_and_a_required_group_asks_only_for_what_is_inside() {
    let fields = vec![
        ParamField::new(
            "people",
            "People",
            ParamKind::List(vec![ParamField::new("name", "Name", ParamKind::Text)]),
        )
        .required(),
        ParamField::new(
            "server",
            "Server",
            ParamKind::Group(vec![ParamField::new("host", "Host", ParamKind::Text)]),
        )
        .required(),
        ParamField::new("note", "Note", ParamKind::Text),
    ];
    let values = State::new(ParamValues::new());
    let mut ui = ui(ParameterForm::new(fields, values.binding()));
    // Apply is there to press once something was edited.
    type_into(&mut ui, "Note", "x");
    press(&mut ui, "Apply");
    assert!(has(&mut ui, "People is required"), "a list with no row is missing");
    assert!(!has(&mut ui, "Server is required"), "the group asks for nothing of its own");
    assert!(values.get().0.is_empty(), "and nothing is given back");

    press(&mut ui, "Add");
    press(&mut ui, "Apply");
    assert!(!has(&mut ui, "People is required"));
    assert_eq!(
        given(&values, "people").and_then(|v| v.as_array().map(Vec::len)),
        Some(1),
        "one row is enough"
    );
}
