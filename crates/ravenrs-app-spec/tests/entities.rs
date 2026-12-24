//! Source read while the program runs gives the entities the derive gives.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use ravenrs_app::{BusinessEnum, BusinessObject, FieldKind, Tint, entities_from_source};
use ravenrs_criteria::DateTime;

/// The records of `examples/quick-app`, plus rules, appearance and choices.
const SOURCE: &str = r#"
use ravenrs_app::{BusinessEnum, BusinessObject};

#[derive(BusinessEnum)]
enum AccountKind {
    #[option(caption = "Corrente")]
    Checking,
    #[option(caption = "Poupança")]
    Savings,
}

#[derive(BusinessObject)]
#[object(caption = "Bancos", navigation = "Cadastros", icon = "folder")]
struct Bank {
    #[field(typed_key, caption = "Código")]
    code: String,
    #[field(caption = "Nome", default_property)]
    name: String,
}

#[derive(BusinessObject)]
#[object(caption = "Contas", navigation = "Cadastros", icon = "wallet", form_columns = 2, focus_order = "name, kind")]
#[rule(criteria = "[opening] >= 0", message = "Sem saldo negativo", warning)]
#[appearance(names = "name", criteria = "[kind] = 'Savings'", font = "success", bold, context = "list")]
#[variant(id = "savings", caption = "Poupanças", filter = "[kind] = 'Savings'", columns = "name, opening")]
#[list_filter(id = "big", caption = "Grandes", filter = "[opening] > 1000")]
#[action(caption = "Zerar", set = "opening = 0; notes = 'zerada'", enabled = "[opening] > 0", selection = "one", confirm = "Zerar a conta?", confirm_detail = "O saldo volta a zero.")]
struct Account {
    #[field(key)]
    id: i64,
    #[field(caption = "Nome", default_property, required, unique)]
    name: String,
    #[field(caption = "Tipo", default = AccountKind::Savings)]
    kind: AccountKind,
    #[field(caption = "Banco", reference = "Bank")]
    bank: Option<String>,
    #[field(caption = "Saldo inicial", money, min = 0, max = 1_000_000, default = 100)]
    opening: i64,
    #[field(caption = "Observações", long, hint = "Opcional")]
    notes: Option<String>,
}
"#;

#[derive(BusinessEnum)]
enum AccountKind {
    #[option(caption = "Corrente")]
    Checking,
    #[option(caption = "Poupança")]
    Savings,
}

#[derive(BusinessObject)]
#[object(caption = "Bancos", navigation = "Cadastros", icon = "folder")]
#[allow(dead_code)]
struct Bank {
    #[field(typed_key, caption = "Código")]
    code: String,
    #[field(caption = "Nome", default_property)]
    name: String,
}

#[derive(BusinessObject)]
#[object(
    caption = "Contas",
    navigation = "Cadastros",
    icon = "wallet",
    form_columns = 2,
    focus_order = "name, kind"
)]
#[rule(criteria = "[opening] >= 0", message = "Sem saldo negativo", warning)]
#[appearance(names = "name", criteria = "[kind] = 'Savings'", font = "success", bold, context = "list")]
#[variant(id = "savings", caption = "Poupanças", filter = "[kind] = 'Savings'", columns = "name, opening")]
#[list_filter(id = "big", caption = "Grandes", filter = "[opening] > 1000")]
#[action(
    caption = "Zerar",
    set = "opening = 0; notes = 'zerada'",
    enabled = "[opening] > 0",
    selection = "one",
    confirm = "Zerar a conta?",
    confirm_detail = "O saldo volta a zero."
)]
#[allow(dead_code)]
struct Account {
    #[field(key)]
    id: i64,
    #[field(caption = "Nome", default_property, required, unique)]
    name: String,
    #[field(caption = "Tipo", default = "Savings")]
    kind: AccountKind,
    #[field(caption = "Banco", reference = "Bank")]
    bank: Option<String>,
    #[field(caption = "Saldo inicial", money, min = 0, max = 1_000_000, default = 100)]
    opening: i64,
    #[field(caption = "Observações", long, hint = "Opcional")]
    notes: Option<String>,
}

#[test]
fn source_gives_what_the_derive_gives() {
    let read = entities_from_source(SOURCE).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(read.len(), 2);
    assert_eq!(read[0], Bank::entity_info());
    assert_eq!(read[1], Account::entity_info());
    assert!(matches!(read[1].field_named("kind").map(|f| &f.kind), Some(FieldKind::Enum(o)) if o.len() == 2));
    assert_eq!(read[1].actions.len(), 1, "the action comes from both");
    assert_eq!(read[1].actions[0].set, "opening = 0; notes = 'zerada'");
    assert_eq!(read[1].actions[0].confirm_detail.as_deref(), Some("O saldo volta a zero."));
}

/// Declares these records, and keeps their text in `DECLARED` for a test to read.
macro_rules! declare {
    ($($tokens:tt)*) => {
        $($tokens)*
        const DECLARED: &str = stringify!($($tokens)*);
    };
}

declare! {
    #[derive(BusinessEnum)]
    enum Stage {
        #[option(code = "open", caption = "Open", tint = "accent")]
        Open,
        #[option(code = "done", caption = "Done")]
        Done,
    }

    #[derive(BusinessObject)]
    #[state_machine(
        field = "stage",
        start = "open",
        transition("open", "done", "Finish", when = "[cost] > 0"),
        locked = "done",
        unlocked_with = "cost, notes"
    )]
    #[state_machine(field = "size", state("s", "Small"), state("l", "Large"), transition("s", "l", "Grow"))]
    #[reminder(field = "due", message = "title", criteria = "[cost] > 10")]
    #[variant(id = "chart", caption = "By stage", editor = "Chart")]
    #[editor_setting(ChartSettings(Argument = "size", Series = "cost:Sum"), CalendarSettings(Tone = "stage"))]
    #[editor_setting(ChartSettings(Kind = "Line"))]
    struct Job {
        #[field(key)]
        id: i64,
        title: String,
        cost: i64,
        notes: String,
        due: DateTime,
        size: String,
        stage: Stage,
    }

    #[derive(BusinessObject)]
    #[object(singleton)]
    struct Shop {
        #[field(key)]
        id: i64,
        name: String,
    }
}

#[test]
fn source_gives_the_states_the_reminder_and_the_editors_the_derive_gives() {
    let read = entities_from_source(DECLARED).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(read, [Job::entity_info(), Shop::entity_info()]);
    read[0].check().expect("valid");
    assert!(read[1].singleton);
    let stage = read[0].field_named("stage").map(|f| &f.kind);
    assert!(matches!(stage, Some(FieldKind::Enum(o)) if o[0].tint == Some(Tint::Accent)), "{stage:?}");
}

#[test]
fn the_derive_s_words_come_with_their_place() {
    let errors = entities_from_source(
        "#[derive(BusinessObject)]\nstruct A {\n    #[field(colour)]\n    id: i64,\n}\n",
    )
    .unwrap_err();
    assert_eq!((errors[0].line, errors[0].column), (3, 13), "{errors:?}");
    assert!(errors[0].message.starts_with("unknown setting `colour`: use key"), "{}", errors[0].message);

    let errors =
        entities_from_source("#[derive(BusinessObject)]\nstruct A {\n    id: i64,\n}\n").unwrap_err();
    assert!(errors[0].message.contains("needs a key"), "{}", errors[0].message);

    let errors = entities_from_source(
        "#[derive(BusinessObject)]\n#[rule(criteria = \"[nope] > 1\")]\nstruct A {\n    #[field(key)]\n    id: i64,\n}\n",
    )
    .unwrap_err();
    assert_eq!(errors[0].message, "this struct has no field `nope`");
    assert_eq!(errors[0].line, 2);

    let errors = entities_from_source(
        "#[derive(BusinessObject)]\n#[action(caption = \"Go\", set = \"id = [nope]\")]\nstruct A {\n    #[field(key)]\n    id: i64,\n}\n",
    )
    .unwrap_err();
    assert_eq!(errors[0].message, "this struct has no field `nope`");
    assert_eq!(errors[0].line, 2);
}

#[test]
fn what_is_wrong_with_states_reminders_and_editors_comes_with_its_place() {
    let shape =
        "an editor setting goes inside the settings of its editor, as ChartSettings(Argument = \"owner\")";
    // The attribute, where in it the error starts, and what it says.
    let cases = [
        (
            r#"#[variant(id = "a", caption = "A", editr = "Chart")]"#,
            "editr",
            "unknown setting `editr`: use id, caption, filter or, on a variant, columns or editor",
        ),
        (
            r#"#[list_filter(id = "a", caption = "A", editor = "Chart")]"#,
            "editor",
            "unknown setting `editor`: use id, caption, filter or, on a variant, columns or editor",
        ),
        (r#"#[editor_setting(Argument = "title")]"#, "Argument", shape),
        (r#"#[editor_setting("ChartSettings", "Argument", "title")]"#, r#""ChartSettings""#, shape),
        ("#[editor_setting()]", "#", shape),
        (
            r#"#[state_machine(field = "state", begin = "open")]"#,
            "begin",
            "unknown setting `begin`: use field, state, start, transition, locked or unlocked_with",
        ),
        (r#"#[state_machine(start = "open")]"#, "#", r#"a state machine needs field = "...""#),
        (r#"#[state_machine(field = "stat")]"#, r#""stat""#, "this struct has no field `stat`"),
        (
            r#"#[state_machine(field = "title")]"#,
            r#""title""#,
            r#"say the states of `title`, as state("draft", "Draft"): only an enum brings its own"#,
        ),
        (
            r#"#[state_machine(field = "title", state("open"))]"#,
            r#"state("open")"#,
            r#"a state says its code and its caption, as state("draft", "Draft")"#,
        ),
        (
            r#"#[state_machine(field = "state", transition("open", "done"))]"#,
            "transition",
            r#"a transition says from, to and its caption, as transition("open", "done", "Finish")"#,
        ),
        (
            r#"#[state_machine(field = "state", transition("open", "done", "Go", if_so = "x"))]"#,
            "if_so",
            "unknown setting `if_so`: use when",
        ),
        (
            r#"#[state_machine(field = "state", transition("open", "done", "Go", when = "[nope] > 1"))]"#,
            r#""[nope]"#,
            "this struct has no field `nope`",
        ),
        (
            r#"#[state_machine(field = "title", state("open", "Open"), start = "shut")]"#,
            r#""shut""#,
            "`shut` is not one of its states",
        ),
        (
            r#"#[state_machine(field = "title", state("open", "Open"), transition("open", "done", "Go"))]"#,
            r#""done""#,
            "`done` is not one of its states",
        ),
        (
            r#"#[state_machine(field = "title", state("open", "Open"), locked = "open, shut")]"#,
            r#""open, shut""#,
            "`shut` is not one of its states",
        ),
        (
            r#"#[state_machine(field = "state", unlocked_with = "title, cost")]"#,
            r#""title, cost""#,
            "this struct has no field `cost`",
        ),
        (
            r#"#[reminder(field = "due", about = "title")]"#,
            "about",
            "unknown setting `about`: use field, message or criteria",
        ),
        (r#"#[reminder(message = "title")]"#, "#", r#"a reminder needs field = "...""#),
        (r#"#[reminder(field = "title")]"#, r#""title""#, "a reminder needs a date, and `title` is not one"),
        (
            r#"#[reminder(field = "due", message = "words")]"#,
            r#""words""#,
            "this struct has no field `words`",
        ),
        (
            r#"#[reminder(field = "due", criteria = "[nope]")]"#,
            r#""[nope]""#,
            "this struct has no field `nope`",
        ),
        (
            r#"#[reminder(field = "due")] #[reminder(field = "title")]"#,
            r#"#[reminder(field = "title")]"#,
            "an entity has one reminder, and another one is already there",
        ),
    ];
    for (attribute, place, message) in cases {
        let source = format!(
            "#[derive(BusinessObject)]\n{attribute}\nstruct A {{\n    #[field(key)]\n    id: i64,\n    \
             title: String,\n    due: DateTime,\n    state: Stage,\n}}\n"
        );
        let errors = entities_from_source(&source).unwrap_err();
        assert_eq!(errors[0].message, message, "{attribute}");
        let column = attribute.find(place).expect("in the attribute") + 1;
        assert_eq!((errors[0].line, errors[0].column), (2, column), "{attribute}");
    }
}

#[test]
fn what_only_a_compiler_knows_is_refused_with_its_place() {
    let errors = entities_from_source(
        "#[derive(BusinessObject)]\nstruct A {\n    #[field(key)]\n    id: i64,\n    when: Vec<u8>,\n    #[field(default = now())]\n    n: i64,\n}\n",
    )
    .unwrap_err();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert_eq!(errors[0].line, 5, "an unknown type");
    assert_eq!(errors[1].line, 6, "a default that calls a function");
}

#[test]
fn broken_rust_says_where() {
    let errors = entities_from_source("struct A {\n    id: i64,\n").unwrap_err();
    assert_eq!(errors.len(), 1);
    assert!(errors[0].line >= 1 && !errors[0].message.is_empty(), "{errors:?}");
}
