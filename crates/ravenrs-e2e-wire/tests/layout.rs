//! The checks of the whole screen, `check layout` and `check still`: how a `.raventest` file writes
//! them, in English or in Portuguese, how they cross the channel and what they say of a screen.
#![allow(clippy::expect_used, clippy::unwrap_used, reason = "tests fail loudly")]

use ravenrs_core::Insets;
use ravenrs_e2e::{E2e, ErrorCode};
use ravenrs_e2e_wire::{Block, Command, Scenario, scenario_schema};
use ravenrs_style::Theme;
use ravenrs_widgets::{BuildCx, Button, Motion, NodeId, Text, VStack, View, ViewExt};

const FILE: &str = "\
cenário: A página abre inteira
abrir Tela | Abrir
conferir layout | Nada sobra nem falta
conferir parado | Nada se mexe sozinho
";

/// A page with two buttons and, when `hollow`, a stack left with nothing in it between them.
fn page(hollow: bool) -> E2e {
    let between = hollow.then(|| VStack::new((None::<Text>,)));
    let page = VStack::new((Button::new("Salvar"), between, Button::new("Cancelar")));
    E2e::new(page, Theme::raven_light())
}

/// A button that glides to its place, as far from the edge as this says for each time of the clock.
struct Late(fn(f64) -> f32);

impl View for Late {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let now = cx.now();
        cx.wake_at(now);
        cx.child(&Gliding.padding(Insets { left: (self.0)(now), ..Insets::ZERO }))
    }
}

/// The button of [`Late`].
struct Gliding;

impl View for Gliding {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let button = cx.child(&Button::new("Ligar"));
        let motion = Motion::new().layout(cx.theme().motion.base);
        cx.motion(button, motion);
        button
    }
}

#[test]
fn both_checks_read_in_both_languages_with_no_text() {
    let portuguese = Scenario::parse(FILE).unwrap();
    let english = Scenario::parse("scenario: x\nopen A\ncheck layout\ncheck still\n").unwrap();
    for read in [&portuguese, &english] {
        let commands: Vec<Option<Command>> = read.blocks.iter().map(Block::command).collect();
        assert_eq!(commands, [None, Some(Command::Layout), Some(Command::Still)]);
        assert_eq!(Scenario::parse(&read.write()).unwrap(), *read);
        assert_eq!(Scenario::from_json(&read.to_json()).unwrap(), *read);
    }
    let written = portuguese.write();
    for line in ["check layout | Nada sobra nem falta\n", "check parado | Nada se mexe sozinho\n"] {
        assert!(written.contains(line), "{written}");
    }
}

#[test]
fn with_a_text_the_two_words_are_targets_like_any_other() {
    let read = Scenario::parse("scenario: x\nopen A\ncheck layout = Grade\ncheck still = Pronto\n").unwrap();
    for (block, (target, text)) in read.blocks[1..].iter().zip([("layout", "Grade"), ("still", "Pronto")]) {
        let check = Command::Check { target: target.into(), text: text.into() };
        assert_eq!(block.command(), Some(check));
    }
}

#[test]
fn any_other_check_still_needs_its_text() {
    for line in ["check #nome", "check Layout", "mention layout", "expect still"] {
        let wrong = Scenario::parse(&format!("scenario: x\nopen A\n{line}\n")).unwrap_err();
        assert_eq!(wrong.line, 3, "{line}");
        assert!(wrong.message.contains("precisa do texto"), "{line}: {wrong}");
    }
    let json = serde_json::json!({"scenario": "x", "blocks": [
        {"kind": "open", "target": "A"}, {"kind": "check", "target": "#nome"}]});
    let wrong = Scenario::from_json(&json).unwrap_err();
    assert!(wrong.message.contains("precisa de \"text\""), "{wrong}");
}

#[test]
fn the_schema_asks_no_text_of_what_reads_without_it() {
    let schema = scenario_schema();
    let whole = &schema["properties"]["blocks"]["items"]["if"]["not"]["properties"];
    assert_eq!(whole["kind"]["const"], "check");
    let targets = whole["target"]["enum"].as_array().unwrap();
    assert_eq!(targets.len(), 3);
    for target in targets {
        let json = serde_json::json!({"scenario": "x", "blocks": [
            {"kind": "open", "target": "A"}, {"kind": "check", "target": target}]});
        let read = Scenario::from_json(&json).unwrap();
        assert!(matches!(read.blocks[1].command(), Some(Command::Layout | Command::Still)), "{target}");
    }
}

#[test]
fn each_check_goes_over_the_channel_as_one_line() {
    for (command, line) in [(Command::Layout, r#"{"op":"layout"}"#), (Command::Still, r#"{"op":"still"}"#)] {
        assert_eq!(serde_json::to_string(&command).unwrap(), line);
        assert_eq!(serde_json::from_str::<Command>(line).unwrap(), command);
    }
}

#[test]
fn a_page_with_nothing_wrong_passes_both() {
    Scenario::parse(FILE).unwrap().play(&mut page(false)).unwrap();
}

#[test]
fn a_part_with_no_size_fails_with_where_it_is_and_what_it_costs() {
    const FOUND: &str = "Window: a part with no size after Button \"Salvar\" costs 16 px of spacing";
    let mut e2e = page(true);
    let failed = e2e.expect_layout().unwrap_err();
    assert_eq!((failed.code(), failed.message()), (ErrorCode::Expectation, FOUND));
    assert!(failed.fix().unwrap().contains("None"), "it says how to fix it: {failed}");
    assert!(failed.screen_text().contains("Cancelar"), "it shows the screen: {failed}");
    let failed = Scenario::parse(FILE).unwrap().play(&mut e2e).unwrap_err();
    assert!(failed.contains("passo 2 (Nada sobra nem falta)") && failed.contains(FOUND), "{failed}");
}

#[test]
fn a_part_sliding_to_its_place_is_found_until_it_gets_there() {
    let mut e2e = E2e::new(Late(|now| if now < 0.2 { 0.0 } else { 120.0 }), Theme::raven_light());
    e2e.expect_layout().unwrap();
    e2e.advance(0.3);
    let failed = e2e.expect_layout().unwrap_err();
    assert_eq!(failed.message(), "Window > Button \"Ligar\" is still sliding into place");
    e2e.expect_still().unwrap();
    e2e.expect_layout().unwrap();
}

#[test]
fn a_part_that_never_gets_to_its_place_fails_the_check_of_a_still_screen() {
    let mut e2e = E2e::new(Late(|now| now as f32 * 100.0), Theme::raven_light());
    let failed = Command::Still.apply(&mut e2e).unwrap_err();
    assert_eq!(failed.code, "E2E_EXPECTATION");
    assert_eq!(
        failed.message,
        "the screen still moves after 2 s with nothing done to it\n\
         Window > Button \"Ligar\" is still sliding into place"
    );
}
