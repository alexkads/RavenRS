//! Raven Flows through its screens and its folder, with no window: the flows kept as files, the
//! form of each kind of node and what a new one starts with, a run drawn on the diagram, an
//! approval that lets a run go on, a run repeated and the news.
#![allow(clippy::expect_used, reason = "tests fail loudly")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use raven_flows::{Casa, Worker, casa, marcas, nos};
use ravenrs::core::{AccessAction, Event, Key, Modifiers, Role};
use ravenrs::prelude::*;
use ravenrs_flows::{
    Catalog, Clock, ErrorPolicy, Executor, FixedClock, FlowDefinition, GRAPH_KEY, Item, ManualClock, NodeDef,
    Plan, RunOutcome,
};
use ravenrs_flows_runtime::RunStatus;
use serde_json::{Map, Value as Json, json};

/// A folder of its own for each test, empty when it starts.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("raven-flows-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn opened(dir: &PathBuf) -> Ui {
    let app = raven_flows::app_in(dir, Worker::Inline).expect("the app opens");
    let mut ui = Ui::new(app, Theme::raven_dark());
    ui.set_viewport(Size::new(1440.0, 900.0), 1.0);
    ui.update();
    ui.update();
    ui
}

fn has(ui: &mut Ui, name: &str) -> bool {
    ui.access_tree().nodes.iter().any(|n| n.name.as_deref() == Some(name))
}

fn press(ui: &mut Ui, name: &str) {
    let id = ui.access_tree().nodes.iter().find(|n| n.name.as_deref() == Some(name)).expect(name).id;
    ui.perform_action(id, AccessAction::Click);
    ui.update();
    ui.update();
}

#[test]
fn the_first_opening_lists_the_sample_flow_kept_as_a_file() {
    let dir = folder("first");
    let mut ui = opened(&dir);
    assert!(has(&mut ui, "Conferir pedidos"), "the sample is in the list");
    assert!(dir.join("fluxos").join("conferir-pedidos.json").exists(), "kept as a file");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn running_the_sample_marks_each_node_and_counts_the_items_on_each_connection() {
    let dir = folder("marks");
    let casa = Casa::open(&dir, Worker::Inline).expect("opens");
    let flow = casa.flow("conferir-pedidos").expect("the sample");
    let run = casa.run(&flow).expect("asked for");
    assert_eq!(casa.run_record(&run).map(|r| r.status), Some(RunStatus::Waiting), "it stops at the approval");

    let view = marcas::run_view(&casa.parts(&run));
    let status = |id: &str| view.nodes.get(id).map(|n| n.status.clone());
    assert_eq!(status("inicio"), Some(FlowNodeStatus::Success));
    assert_eq!(status("grandes"), Some(FlowNodeStatus::Success));
    assert_eq!(status("aprovar"), Some(FlowNodeStatus::Waiting("Aguardando".into())));
    assert_eq!(status("aprovado"), None, "not reached yet");
    let items = |node: &str, port: &str| view.items(&FlowEndpoint::new(node, port));
    assert_eq!(items("inicio", "main"), Some(4));
    assert_eq!(items("pago", "true"), Some(3));
    assert_eq!(items("pago", "false"), Some(1));
    assert_eq!(items("grandes", "main"), Some(2), "Bia and Davi; Ana is small");
    assert_eq!(items("aprovar", "main"), None, "nothing went on yet");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_branch_no_item_takes_is_drawn_as_not_run() {
    let dir = folder("branch");
    let casa = Casa::open(&dir, Worker::Inline).expect("opens");
    let mut flow = FlowDefinition::new("todos-pagos", "Todos pagos")
        .node(NodeDef::new("inicio", "manual").parameter("items", json!([{ "pago": true }])))
        .node(NodeDef::new("pago", "if").parameter("condition", json!("[pago] = true")))
        .node(NodeDef::new("cobrar", "set").parameter("fields", json!({ "x": "1" })))
        .connect("inicio", "main", "pago", "main")
        .connect("pago", "false", "cobrar", "main");
    casa.save(&mut flow).expect("saved");
    let run = casa.run(&flow).expect("ran");
    let view = marcas::run_view(&casa.parts(&run));
    assert_eq!(view.nodes.get("cobrar").map(|n| n.status.clone()), Some(FlowNodeStatus::Skipped));
    assert_eq!(view.items(&FlowEndpoint::new("pago", "false")), Some(0), "the empty side says so");
    assert_eq!(view.items(&FlowEndpoint::new("cobrar", "main")), None, "and what did not run says nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn validating_lets_on_only_the_items_that_fit_and_says_what_is_wrong_with_the_others() {
    let dir = folder("validate");
    let casa = Casa::open(&dir, Worker::Inline).expect("opens");
    let items = json!([{ "valor": 10 }, { "valor": "dez" }]);
    let schema = json!({ "required": ["valor"], "properties": { "valor": { "type": "number" } } });
    let mut flow = FlowDefinition::new("validar", "Validar pedidos")
        .node(NodeDef::new("inicio", "manual").parameter("items", items))
        .node(NodeDef::new("validar", "validate").parameter("schema", schema).on_error(ErrorPolicy::Continue))
        .connect("inicio", "main", "validar", "main");
    casa.save(&mut flow).expect("saved");
    let run = casa.run(&flow).expect("ran");
    let parts = casa.parts(&run);
    let outputs = &parts["validar"].outputs;
    assert_eq!(outputs["main"].len(), 1);
    assert_eq!(outputs["main"][0].json, json!({ "valor": 10 }));
    let why = outputs["error"][0].json["error"].as_str().expect("what is wrong");
    assert!(why.starts_with("/valor: "), "{why}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn approving_a_run_that_waits_lets_it_finish_and_repeating_makes_another() {
    let dir = folder("approve");
    let casa = Casa::open(&dir, Worker::Inline).expect("opens");
    let flow = casa.flow("conferir-pedidos").expect("the sample");
    let run = casa.run(&flow).expect("asked for");
    assert_eq!(casa.waiting_for(&run).as_deref(), Some("aprovacao"));
    casa.approve(&run).expect("approved");
    assert_eq!(casa.run_record(&run).map(|r| r.status), Some(RunStatus::Finished));
    let parts = casa.parts(&run);
    let approved = &parts["aprovado"].outputs["main"];
    assert_eq!(approved.len(), 2, "both big orders are approved");
    assert_eq!(approved[0].json["situacao"], json!("aprovado"));
    assert_eq!(approved[0].json["aprovacao"]["aprovado_por"], json!("Raven Flows"), "with who approved");
    assert!(casa.approve(&run).is_err(), "nothing waits any more");

    let again = casa.repeat(&run).expect("repeated");
    assert_ne!(again, run);
    assert_eq!(casa.runs().len(), 2);
    assert_eq!(casa.run_record(&again).and_then(|r| r.origin).as_deref(), Some(run.as_str()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parameters_that_are_not_a_json_object_are_refused_and_good_ones_are_kept() {
    let flow = casa::sample();
    let mut graph = flow.to_graph(&Catalog::builtin());
    let before = graph.clone();
    let refused = raven_flows::apply_parameters(&mut graph, "pago", "{ condition: ").expect_err("not JSON");
    assert!(refused.starts_with("JSON inválido"), "{refused}");
    assert!(raven_flows::apply_parameters(&mut graph, "pago", "[1]").is_err(), "not an object");
    assert_eq!(graph, before, "a refusal changes nothing");

    raven_flows::apply_parameters(&mut graph, "pago", r#"{ "condition": "[valor] > 50" }"#).expect("kept");
    let read = FlowDefinition::from_graph(&graph, &Catalog::builtin());
    let pago = read.nodes.iter().find(|n| n.id == "pago").expect("the node");
    assert_eq!(pago.parameters["condition"], json!("[valor] > 50"));
}

#[test]
fn flows_and_runs_are_there_when_the_app_opens_again() {
    let dir = folder("again");
    {
        let casa = Casa::open(&dir, Worker::Inline).expect("opens");
        let mut flow = casa.create("Relatório do mês").expect("made");
        assert_eq!(flow.id, "relatorio-do-mes");
        casa.save(&mut flow).expect("saved again");
        casa.run(&flow).expect("ran");
    }
    let casa = Casa::open(&dir, Worker::Inline).expect("opens again");
    let names: Vec<String> = casa.flows().into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["Conferir pedidos", "Relatório do mês"]);
    assert_eq!(casa.flow("relatorio-do-mes").map(|f| f.revision), Some(2));
    assert_eq!(casa.runs().len(), 1);
    assert_eq!(casa.create("Relatório do mês").map(|f| f.id).as_deref(), Ok("relatorio-do-mes-2"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_editor_runs_the_flow_and_runs_approve_it_from_the_screens() {
    let dir = folder("screens");
    let mut ui = opened(&dir);
    press(&mut ui, "Conferir pedidos");
    press(&mut ui, "Abrir");
    assert!(has(&mut ui, "Área do fluxo"), "the editor is open");
    assert!(has(&mut ui, "Nós"), "with the toolbox");
    press(&mut ui, "Executar fluxo");
    assert!(has(&mut ui, "Última execução: Aguardando"), "the run stopped at the approval");

    press(&mut ui, "Execuções");
    assert!(has(&mut ui, "Aguardando"), "the run is in the list");
    press(&mut ui, "Aguardando");
    press(&mut ui, "Aprovar e continuar");
    assert!(has(&mut ui, "Concluída"), "it went on to the end");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_news_of_every_version_say_who_made_it_and_which_issues_it_closes() {
    let notes = ravenrs_app_update::ui::release_notes(
        &raven_flows::versao::idle(),
        &ravenrs::prelude::Links::default(),
    );
    assert!(!notes.is_empty(), "this version's news at least");
    assert_eq!(raven_flows::versao::APP.version, raven_flows::VERSION);
}

/// Types `text` at the end of the text field `name`, as a person would after clicking it.
fn type_into(ui: &mut Ui, name: &str, text: &str) {
    let at = ui
        .access_tree()
        .nodes
        .iter()
        .find(|n| n.name.as_deref() == Some(name) && n.role == ravenrs::core::Role::TextInput)
        .expect(name)
        .bounds
        .center();
    ui.handle_event(&ravenrs::core::Event::PointerMove { position: at });
    let button = ravenrs::core::PointerButton::Primary;
    ui.handle_event(&ravenrs::core::Event::PointerDown { position: at, button });
    ui.handle_event(&ravenrs::core::Event::PointerUp { position: at, button });
    ui.update();
    let modifiers = ravenrs::core::Modifiers::default();
    ui.handle_event(&ravenrs::core::Event::KeyDown { key: ravenrs::core::Key::End, modifiers });
    ui.update();
    for c in text.chars() {
        let key =
            if c == ' ' { ravenrs::core::Key::Space } else { ravenrs::core::Key::Character(c.to_string()) };
        ui.handle_event(&ravenrs::core::Event::KeyDown { key, modifiers });
        ui.update();
    }
    ui.update();
}

#[test]
fn a_node_with_a_schema_is_set_up_in_its_form_and_the_change_is_saved() {
    let dir = folder("form");
    let mut ui = opened(&dir);
    press(&mut ui, "Conferir pedidos");
    press(&mut ui, "Abrir");
    // A click on the card picks it, as a person would.
    let at = ui
        .access_tree()
        .nodes
        .iter()
        .find(|n| n.name.as_deref() == Some("Pago?"))
        .expect("the if")
        .bounds
        .center();
    ui.handle_event(&ravenrs::core::Event::PointerMove { position: at });
    let button = ravenrs::core::PointerButton::Primary;
    ui.handle_event(&ravenrs::core::Event::PointerDown { position: at, button });
    ui.handle_event(&ravenrs::core::Event::PointerUp { position: at, button });
    ui.update();
    ui.update();
    assert!(has(&mut ui, "Condição"), "the form of the if");
    type_into(&mut ui, "Condição", " and [valor] > 0");
    press(&mut ui, "Aplicar");
    press(&mut ui, "Salvar");
    let casa = Casa::open(&dir, Worker::Inline).expect("opens");
    let flow = casa.flow("conferir-pedidos").expect("saved");
    let pago = flow.nodes.iter().find(|n| n.id == "pago").expect("the if");
    assert_eq!(pago.parameters["condition"], json!("[pago] = true and [valor] > 0"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The app over `dir`, with `flow` saved there and open in the editor.
fn opened_on(dir: &PathBuf, flow: &mut FlowDefinition) -> Ui {
    Casa::open(dir, Worker::Inline).expect("opens").save(flow).expect("saved");
    let mut ui = opened(dir);
    press(&mut ui, &flow.name);
    press(&mut ui, "Abrir");
    ui
}

/// The flow `id` as it is saved in `dir`.
fn saved(dir: &Path, id: &str) -> FlowDefinition {
    Casa::open(dir, Worker::Inline).expect("opens").flow(id).expect("saved")
}

/// Gives the keyboard to the part of the canvas with this test id and presses `key` there.
fn key_on(ui: &mut Ui, part: &str, key: Key, modifiers: Modifiers) {
    let id = ui.access_tree().by_test_id(part).expect(part).id;
    key_at(ui, id, key, modifiers);
}

/// Gives the keyboard to the node `id` of the access tree and presses `key` there.
fn key_at(ui: &mut Ui, id: u64, key: Key, modifiers: Modifiers) {
    ui.perform_action(id, AccessAction::Focus);
    ui.update();
    ui.handle_event(&Event::KeyDown { key, modifiers });
    ui.update();
    ui.update();
}

/// Picks the card of the node `id`, which opens its form beside the canvas.
fn pick(ui: &mut Ui, id: &str) {
    key_on(ui, &format!("node:{id}"), Key::Enter, Modifiers::default());
}

/// The text fields called `name`, from the top: the id of each and what it holds.
fn held(ui: &mut Ui, name: &str) -> Vec<(u64, String)> {
    ui.access_tree()
        .nodes
        .iter()
        .filter(|n| n.role == Role::TextInput && n.name.as_deref() == Some(name))
        .map(|n| (n.id, n.value.clone().unwrap_or_default()))
        .collect()
}

fn texts(ui: &mut Ui, name: &str) -> Vec<String> {
    held(ui, name).into_iter().map(|(_, text)| text).collect()
}

/// Writes `text` over what the text field `name` number `i` holds.
fn put(ui: &mut Ui, name: &str, i: usize, text: &str) {
    let id = held(ui, name)[i].0;
    ui.set_access_value(id, text);
    ui.update();
    ui.update();
}

#[test]
fn the_fields_of_a_set_are_written_in_rows_saved_run_and_read_again() {
    let dir = folder("rows");
    let mut flow = FlowDefinition::new("avisar", "Avisar clientes")
        .node(NodeDef::new("inicio", "manual").parameter("items", json!([{ "cliente": "Ana", "valor": 10 }])))
        .node(NodeDef::new("campos", "set").parameter("fields", json!({ "total": "[valor]" })))
        .connect("inicio", "main", "campos", "main");
    let mut ui = opened_on(&dir, &mut flow);
    pick(&mut ui, "campos");
    assert_eq!(texts(&mut ui, "Campo"), ["total"]);
    put(&mut ui, "Valor", 0, "[valor] * 2");
    press(&mut ui, "Adicionar");
    put(&mut ui, "Campo", 1, "aviso");
    put(&mut ui, "Valor", 1, "Olá {{ cliente }}");
    press(&mut ui, "Aplicar");
    press(&mut ui, "Salvar");

    let casa = Casa::open(&dir, Worker::Inline).expect("opens");
    let flow = casa.flow("avisar").expect("saved");
    let fields = flow.find("campos").map(|n| n.parameters["fields"].clone());
    assert_eq!(fields, Some(json!({ "total": "[valor] * 2", "aviso": "Olá {{ cliente }}" })));
    let run = casa.run(&flow).expect("ran");
    let parts = casa.parts(&run);
    let made = &parts["campos"].outputs["main"][0].json;
    assert_eq!((made["total"].as_f64(), made["aviso"].as_str()), (Some(20.0), Some("Olá Ana")));

    let mut ui = opened(&dir);
    press(&mut ui, "Avisar clientes");
    press(&mut ui, "Abrir");
    pick(&mut ui, "campos");
    assert_eq!(texts(&mut ui, "Campo"), ["aviso", "total"]);
    assert_eq!(texts(&mut ui, "Valor"), ["Olá {{ cliente }}", "[valor] * 2"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_kind_of_the_catalog_has_a_form_of_its_own_that_asks_for_what_the_node_needs() {
    let form = |kind: &str| -> Vec<String> { nos::schema(kind).into_iter().map(|f| f.name).collect() };
    let whole = form("de_outro_lugar");
    assert_eq!(whole, ["parameters"], "one the app does not know has them all in one field");
    for spec in nos::catalog().specs() {
        let names = form(&spec.kind);
        assert!(!names.is_empty() && names != whole, "{} has a form of its own", spec.kind);
        for name in &spec.required {
            assert!(names.contains(name), "{} asks for {name}", spec.kind);
        }
    }
}

#[test]
fn the_parameters_of_a_node_go_to_its_form_and_come_back_as_the_node_reads_them() {
    let same = |parameters: serde_json::Value| (parameters.clone(), parameters);
    for (kind, (kept, read)) in [
        ("switch", same(json!({ "value": "[uf]", "cases": ["SP", 7] }))),
        ("sort", same(json!({ "by": [{ "field": "valor", "descending": true }] }))),
        ("group", same(json!({ "by": ["uf"], "aggregates": [{ "op": "sum", "field": "n", "as": "t" }] }))),
        ("set", same(json!({ "fields": { "dobro": "[valor] * 2" }, "keep_only": true }))),
        ("de_outro_lugar", same(json!({ "a": [1, { "b": null }] }))),
        // A sort by names alone, and a value the node takes only as text.
        ("sort", (json!({ "by": ["valor"] }), json!({ "by": [{ "field": "valor" }] }))),
        ("set", (json!({ "fields": { "n": 2 } }), json!({ "fields": { "n": "2" } }))),
        // What is blank in the form is not there for the node.
        ("group", (json!({ "aggregates": [{ "as": " " }] }), json!({ "aggregates": [{ "op": "count" }] }))),
        ("merge", (json!({ "key": "[cpf]", "key_a": "", "key_b": " " }), json!({ "key": "[cpf]" }))),
        ("join", (json!({ "as": "", "field": "" }), json!({}))),
    ] {
        let kept = kept.as_object().cloned().expect("an object");
        assert_eq!(nos::from_form(kind, nos::to_form(kind, kept)), read, "{kind}");
    }
}

#[test]
fn what_is_typed_for_a_node_and_not_applied_does_not_show_in_another_just_like_it() {
    let dir = folder("twins");
    let set = |id: &str| NodeDef::new(id, "set").parameter("fields", json!({ "x": "1" }));
    let mut flow = FlowDefinition::new("iguais", "Dois iguais").node(set("a")).node(set("b"));
    let mut ui = opened_on(&dir, &mut flow);
    pick(&mut ui, "a");
    put(&mut ui, "Valor", 0, "2");
    press(&mut ui, "Adicionar");
    assert_eq!(texts(&mut ui, "Valor"), ["2", ""]);
    pick(&mut ui, "b");
    assert_eq!(texts(&mut ui, "Valor"), ["1"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_kind_the_app_does_not_know_is_set_up_as_json_and_takes_only_an_object() {
    let dir = folder("unknown");
    let mut flow = FlowDefinition::new("outro", "De outro lugar")
        .node(NodeDef::new("no", "de_outro_lugar").parameter("a", json!(1)));
    let mut ui = opened_on(&dir, &mut flow);
    pick(&mut ui, "no");
    assert_eq!(texts(&mut ui, "Parâmetros"), ["{\n  \"a\": 1\n}"]);
    put(&mut ui, "Parâmetros", 0, "[1]");
    press(&mut ui, "Aplicar");
    assert!(has(&mut ui, "Os parâmetros são um objeto JSON, entre { e }."));
    assert_eq!(texts(&mut ui, "Parâmetros"), ["[1]"], "what was typed stays, to be mended");
    put(&mut ui, "Parâmetros", 0, r#"{ "a": [1, 2] }"#);
    press(&mut ui, "Aplicar");
    press(&mut ui, "Salvar");
    let read = saved(&dir, "outro");
    assert_eq!(read.find("no").map(|n| n.parameters["a"].clone()), Some(json!([1, 2])));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Each order to its state: a node after each case and after the rest, and one more, `mg`, that
/// no way out leads to yet.
fn by_state() -> FlowDefinition {
    let state = NodeDef::new("estado", "switch")
        .parameter("value", json!("[uf]"))
        .parameter("cases", json!(["SP", "RJ"]));
    let set = |id: &str| NodeDef::new(id, "set").parameter("fields", json!({ "destino": format!("'{id}'") }));
    FlowDefinition::new("estados", "Por estado")
        .node(NodeDef::new("inicio", "manual"))
        .node(state)
        .node(set("sp"))
        .node(set("rj"))
        .node(set("resto"))
        .node(set("mg"))
        .connect("inicio", "main", "estado", "main")
        .connect("estado", "SP", "sp", "main")
        .connect("estado", "RJ", "rj", "main")
        .connect("estado", "otherwise", "resto", "main")
}

/// The ways out of the node `estado` of [`by_state`], from the top of its card.
fn ways_out(ui: &mut Ui) -> Vec<String> {
    let mut ports: Vec<(f32, String)> = ui
        .access_tree()
        .nodes
        .iter()
        .filter_map(|n| Some((n.bounds.y(), n.test_id.as_deref()?.strip_prefix("port:estado:")?.to_owned())))
        .filter(|(_, port)| port != "main")
        .collect();
    ports.sort_by(|a, b| a.0.total_cmp(&b.0));
    ports.into_iter().map(|(_, port)| port).collect()
}

#[test]
fn a_case_added_in_the_panel_is_a_new_way_out_and_the_others_keep_their_connections() {
    let dir = folder("case-added");
    let mut flow = by_state();
    let mut ui = opened_on(&dir, &mut flow);
    assert_eq!(ways_out(&mut ui), ["SP", "RJ", "otherwise"]);
    pick(&mut ui, "estado");
    assert_eq!(texts(&mut ui, "Caso"), ["SP", "RJ"]);
    press(&mut ui, "Adicionar");
    put(&mut ui, "Caso", 2, "MG");
    press(&mut ui, "Aplicar");
    assert_eq!(ways_out(&mut ui), ["SP", "RJ", "MG", "otherwise"]);

    // From the new way out to the node that waits for it, with the keyboard.
    key_on(&mut ui, "port:estado:MG", Key::Enter, Modifiers::default());
    key_on(&mut ui, "port:mg:in:main", Key::Enter, Modifiers::default());
    press(&mut ui, "Salvar");
    let read = saved(&dir, "estados");
    let cases = read.find("estado").map(|n| n.parameters["cases"].clone());
    assert_eq!(cases, Some(json!(["SP", "RJ", "MG"])));
    assert_eq!(read.connections, flow.connect("estado", "MG", "mg", "main").connections);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_case_taken_out_takes_its_way_out_and_its_connection_and_undo_brings_both_back() {
    let dir = folder("case-removed");
    let mut flow = by_state();
    let mut ui = opened_on(&dir, &mut flow);
    pick(&mut ui, "estado");
    press(&mut ui, "Remover a linha 2");
    press(&mut ui, "Aplicar");
    assert_eq!(ways_out(&mut ui), ["SP", "otherwise"]);
    press(&mut ui, "Salvar");
    let left: Vec<_> = flow.connections.iter().filter(|c| c.from.port != "RJ").cloned().collect();
    assert_eq!(saved(&dir, "estados").connections, left);

    let undo = Modifiers { ctrl: true, ..Modifiers::default() };
    key_on(&mut ui, "node:estado", Key::Character("z".to_owned()), undo);
    assert_eq!(ways_out(&mut ui), ["SP", "RJ", "otherwise"], "one undo is enough");
    assert_eq!(texts(&mut ui, "Caso"), ["SP", "RJ"], "and the form follows it");
    press(&mut ui, "Salvar");
    assert_eq!(saved(&dir, "estados").connections, flow.connections);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_case_renamed_in_the_panel_keeps_its_connection_and_undo_brings_the_name_back() {
    let dir = folder("case-renamed");
    let mut flow = by_state();
    let mut ui = opened_on(&dir, &mut flow);
    pick(&mut ui, "estado");
    put(&mut ui, "Caso", 0, "MG");
    press(&mut ui, "Aplicar");
    assert_eq!(ways_out(&mut ui), ["MG", "RJ", "otherwise"]);
    press(&mut ui, "Salvar");
    let mut renamed = flow.connections.clone();
    for connection in renamed.iter_mut().filter(|c| c.from.port == "SP") {
        connection.from.port = "MG".to_owned();
    }
    assert_eq!(saved(&dir, "estados").connections, renamed);

    let undo = Modifiers { ctrl: true, ..Modifiers::default() };
    key_on(&mut ui, "node:estado", Key::Character("z".to_owned()), undo);
    assert_eq!(ways_out(&mut ui), ["SP", "RJ", "otherwise"], "one undo is enough");
    press(&mut ui, "Salvar");
    let read = saved(&dir, "estados");
    assert_eq!(read.connections, flow.connections);
    assert_eq!(read.find("estado").map(|n| n.parameters["cases"].clone()), Some(json!(["SP", "RJ"])));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Puts a new node of this kind on the canvas from the toolbox, with the keyboard: it comes out
/// picked, with its form where the toolbox was.
fn place(ui: &mut Ui, kind: &str) {
    let (name, _, group) = nos::look(kind);
    // A node on the canvas may have the same name: only a tile says how to use it.
    let hint = Some(Labels::pt_br().flow_toolbox_hint);
    let tile = |ui: &mut Ui| {
        let nodes = ui.access_tree().nodes;
        let found = nodes.iter().find(|n| n.name.as_deref() == Some(name) && n.description == hint);
        found.map(|n| n.id)
    };
    if tile(ui).is_none() {
        press(ui, group);
    }
    let id = tile(ui).expect(name);
    key_at(ui, id, Key::Enter, Modifiers::default());
}

/// What the form of the node picked, of this kind, shows filled in, as the node would keep it:
/// nothing for a field that is blank, off or out of sight.
fn filled(ui: &mut Ui, kind: &str) -> Json {
    assert!(!has(ui, "Remover a linha 1"), "{kind}: this does not read rows");
    let tree = ui.access_tree();
    let value = |field: &ParamField| {
        let mut roles = [Role::TextInput, Role::Switch, Role::ComboBox].into_iter();
        let control = roles.find_map(|role| tree.find(role, &field.label))?;
        let words = control.value.as_deref().unwrap_or_default();
        match &field.kind {
            ParamKind::Boolean => (control.toggled == Some(Toggled::True)).then_some(json!(true)),
            ParamKind::Choice(options) => {
                options.iter().find(|(_, said)| said == words).map(|(value, _)| json!(value))
            }
            // A number shows its thousands apart.
            ParamKind::Number => words.replace('.', "").parse::<u64>().ok().map(|n| json!(n)),
            _ => (!words.is_empty()).then(|| json!(words)),
        }
    };
    let fields = nos::schema(kind).into_iter();
    Json::Object(fields.filter_map(|field| Some((field.name.clone(), value(&field)?))).collect())
}

#[test]
fn a_new_node_of_every_kind_is_born_with_what_its_form_shows() {
    let dir = folder("born");
    let mut ui = opened_on(&dir, &mut FlowDefinition::new("um-de-cada", "Um de cada"));
    let catalog = nos::catalog();
    let mut shown = BTreeMap::new();
    for spec in catalog.specs() {
        place(&mut ui, &spec.kind);
        let tree = ui.access_tree();
        let apply = tree.find(Role::Button, "Aplicar").expect("its form");
        assert!(apply.disabled, "{}: there is nothing to apply", spec.kind);
        let form = filled(&mut ui, &spec.kind);
        // With nothing picked, the toolbox is back.
        key_on(&mut ui, &format!("node:{}", spec.kind), Key::Escape, Modifiers::default());
        shown.insert(spec.kind, form);
    }
    press(&mut ui, "Salvar");

    let flow = saved(&dir, "um-de-cada");
    let again = flow.to_graph(&catalog);
    for (name, card) in nos::models(&catalog) {
        let dragged = flow.find(&card.kind).expect("saved");
        let searched: NodeDef = serde_json::from_value(card.data[GRAPH_KEY].clone()).expect("a node");
        for (way, node) in [("the toolbox", dragged), ("the search of a connection", &searched)] {
            assert_eq!(Json::Object(node.parameters.clone()), shown[&card.kind], "{name}, from {way}");
        }
        let ports = again.find_node(&card.kind).map(|n| &n.ports);
        assert_eq!(ports, Some(&card.ports), "{name} keeps its ports when the flow opens again");
    }

    shown.retain(|_, form| *form != json!({}));
    let agent = json!({ "read_only": true, "timeout_ms": 600_000 });
    let starts = json!({
        "batches": { "size": 1 },
        "claude": agent,
        "codex": agent,
        "delay": { "ms": 1000 },
        "join": { "as": "items" },
        "merge": { "mode": "append" },
        "wait": { "ms": 1000 },
        "wait_event": { "keep": true, "as": "evento" },
    });
    assert_eq!(json!(shown), starts, "and the others start blank");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_new_wait_runs_with_nobody_touching_its_form() {
    let dir = folder("new-wait");
    let start = NodeDef::new("inicio", "manual").parameter("items", json!([{ "n": 1 }]));
    let mut ui = opened_on(&dir, &mut FlowDefinition::new("espera", "Espera nova").node(start));
    place(&mut ui, "wait");
    key_on(&mut ui, "port:inicio:main", Key::Enter, Modifiers::default());
    key_on(&mut ui, "port:wait:in:main", Key::Enter, Modifiers::default());
    press(&mut ui, "Salvar");

    let (flow, catalog, clock) = (saved(&dir, "espera"), nos::catalog(), ManualClock::default());
    let plan = Plan::compile(&flow, &catalog).expect("nothing is missing");
    let run = Executor::new(&plan, &catalog).clock(clock.clone()).run();
    assert_eq!(run.outcome, RunOutcome::Finished);
    assert_eq!(clock.now_ms(), 1000, "it waits the second its form shows");
    assert_eq!(run.output("wait", "main")[0].json, json!({ "n": 1 }), "and goes on");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_new_approval_lets_on_the_items_that_waited_with_the_answer() {
    let dir = folder("new-approval");
    let start = NodeDef::new("inicio", "manual").parameter("items", json!([{ "n": 1 }]));
    let mut ui = opened_on(&dir, &mut FlowDefinition::new("nova", "Aprovação nova").node(start));
    // Enter twice on a way out searches the kinds, as a connection let go in the open does.
    key_on(&mut ui, "port:inicio:main", Key::Enter, Modifiers::default());
    key_on(&mut ui, "port:inicio:main", Key::Enter, Modifiers::default());
    press(&mut ui, "Esperar aprovação");
    // The name of the event is all it asks for.
    put(&mut ui, "Evento", 0, "ok");
    press(&mut ui, "Aplicar");
    press(&mut ui, "Salvar");

    let casa = Casa::open(&dir, Worker::Inline).expect("opens");
    let run = casa.run(&casa.flow("nova").expect("saved")).expect("asked for");
    casa.approve(&run).expect("approved");
    let parts = casa.parts(&run);
    let went_on = &parts["wait_event"].outputs["main"][0].json;
    assert_eq!(went_on["n"], json!(1));
    assert_eq!(went_on["evento"]["aprovado_por"], json!("Raven Flows"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_approval_saved_without_the_keys_shows_what_it_does_without_them() {
    let dir = folder("old-approval");
    let node = NodeDef::new("aprovar", "wait_event").parameter("event", json!("ok"));
    let mut ui = opened_on(&dir, &mut FlowDefinition::new("antiga", "Aprovação antiga").node(node));
    pick(&mut ui, "aprovar");
    assert_eq!(filled(&mut ui, "wait_event"), json!({ "event": "ok" }), "off, as the node takes it");
    press(&mut ui, "Deixar passar os itens que esperavam");
    let on = json!({ "event": "ok", "keep": true, "as": "event" });
    assert_eq!(filled(&mut ui, "wait_event"), on, "with the field the node uses when none is said");
    press(&mut ui, "Aplicar");
    press(&mut ui, "Salvar");
    let kept = saved(&dir, "antiga").find("aprovar").map(|n| Json::Object(n.parameters.clone()));
    assert_eq!(kept, Some(on));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn two_new_nodes_of_one_kind_are_set_up_apart() {
    let dir = folder("two-waits");
    let mut ui = opened_on(&dir, &mut FlowDefinition::new("esperas", "Duas esperas"));
    place(&mut ui, "wait");
    key_on(&mut ui, "node:wait", Key::Escape, Modifiers::default());
    place(&mut ui, "wait");
    put(&mut ui, "Espera (ms)", 0, "50");
    press(&mut ui, "Aplicar");
    press(&mut ui, "Salvar");
    let flow = saved(&dir, "esperas");
    let ms = |id: &str| flow.find(id).map(|n| n.parameters["ms"].clone());
    assert_eq!((ms("wait"), ms("wait-2")), (Some(json!(1000)), Some(json!(50))));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_default_a_form_shows_is_what_the_node_does_without_the_key() {
    let defaults = |kind: &str| -> Map<String, Json> {
        nos::schema(kind).into_iter().filter_map(|field| Some((field.name, field.default?))).collect()
    };
    let catalog = nos::catalog();
    let mut kinds: Vec<String> = catalog.specs().into_iter().map(|spec| spec.kind).collect();
    kinds.retain(|kind| !defaults(kind).is_empty());
    assert_eq!(kinds, ["batches", "claude", "codex", "join", "merge", "wait_event"], "each is tried below");

    // What the node `no` gives.
    let given = |node: NodeDef| {
        let start = |id: &str| NodeDef::new(id, "manual").parameter("items", json!([{ id: 1 }, { id: 2 }]));
        let flow = FlowDefinition::new("um", "Um nó").node(start("a")).node(start("b"));
        let flow = match node.kind.as_str() {
            "merge" => flow.connect("a", "main", "no", "a").connect("b", "main", "no", "b"),
            // Each batch comes back as one list, which shows its size.
            "batches" => flow
                .node(NodeDef::new("lote", "join"))
                .connect("a", "main", "no", "main")
                .connect("no", "batch", "lote", "main")
                .connect("lote", "main", "no", "back"),
            _ => flow.connect("a", "main", "no", "main"),
        };
        let plan = Plan::compile(&flow.node(node), &catalog).expect("nothing is missing");
        let events = BTreeMap::from([("ok".to_owned(), vec![Item::new(json!({ "por": "Ana" }))])]);
        let run = Executor::new(&plan, &catalog).clock(FixedClock(0)).events(events).run();
        assert_eq!(run.outcome, RunOutcome::Finished);
        run.nodes["no"].outputs.clone()
    };
    let approval =
        NodeDef::new("no", "wait_event").parameter("event", json!("ok")).parameter("keep", json!(true));
    let plain = ["batches", "join", "merge"].map(|kind| NodeDef::new("no", kind));
    for node in plain.into_iter().chain([approval]) {
        let mut said = node.clone();
        said.parameters.extend(defaults(&node.kind));
        assert_eq!(given(said), given(node.clone()), "{}", node.kind);
    }

    // The agents are not run here: this is the policy they start from.
    let policy = ravenrs_agent_cli::Policy::default();
    let agent = json!({ "read_only": policy.read_only, "timeout_ms": policy.timeout.as_millis() as u64 });
    for kind in ["claude", "codex"] {
        assert_eq!(Json::Object(defaults(kind)), agent, "{kind}");
    }
}
