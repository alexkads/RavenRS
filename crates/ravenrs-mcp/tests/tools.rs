//! Drives the real binary over stdio, as an MCP client does, and exercises every tool.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test helpers fail loudly")]

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

struct Client {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Client {
    fn start() -> Self {
        Self::start_with("2025-11-25").0
    }

    fn start_with(protocol: &str) -> (Self, Value) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ravenrs-mcp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("the server starts");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut client = Self { child, stdin, stdout, next_id: 0 };
        let init = client.request(
            "initialize",
            json!({
                "protocolVersion": protocol,
                "capabilities": {},
                "clientInfo": { "name": "tests", "version": "0" },
            }),
        );
        client.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        (client, init)
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.stdin, "{message}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let mut line = String::new();
            assert!(self.stdout.read_line(&mut line).unwrap() > 0, "the server closed stdout");
            let message: Value = serde_json::from_str(&line).expect("stdout carries only JSON-RPC");
            if message["id"] == id {
                assert!(message["error"].is_null(), "protocol error: {message}");
                return message["result"].clone();
            }
        }
    }

    /// Calls a tool that must succeed.
    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let result = self.request("tools/call", json!({ "name": tool, "arguments": arguments }));
        assert_eq!(result["isError"], json!(false), "{tool} failed: {result}");
        assert_eq!(
            serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap(),
            result["structuredContent"],
            "text and structured content carry the same answer"
        );
        result["structuredContent"].clone()
    }

    /// Calls a tool that must report a failure to the model.
    fn call_err(&mut self, tool: &str, arguments: Value) -> Value {
        let result = self.request("tools/call", json!({ "name": tool, "arguments": arguments }));
        assert_eq!(result["isError"], json!(true), "{tool} should fail: {result}");
        result["structuredContent"].clone()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn names(list: &Value) -> Vec<&str> {
    list.as_array().unwrap().iter().map(|entry| entry["name"].as_str().unwrap()).collect()
}

#[test]
fn announces_every_tool_as_read_only() {
    let (mut client, init) = Client::start_with("2025-11-25");
    assert_eq!(init["serverInfo"]["name"], "ravenrs-mcp");
    assert_eq!(init["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(init["instructions"].as_str().unwrap().contains("component_api"));

    let tools = client.request("tools/list", json!({}));
    let mut listed = names(&tools["tools"]);
    listed.sort_unstable();
    assert_eq!(
        listed,
        [
            "app_contracts",
            "check_report_layout",
            "component_api",
            "component_examples",
            "create_report_layout",
            "design_tokens",
            "expression_functions",
            "feature_center",
            "guides",
            "lint_rules",
            "lint_source",
            "list_components",
            "parity_status",
            "ravenrs_tools",
            "report_layout_format",
            "report_layout_templates",
            "search_api",
            "skills",
            "validate_expression",
        ]
    );
    for tool in tools["tools"].as_array().unwrap() {
        assert_eq!(tool["annotations"]["readOnlyHint"], true, "{tool}");
        assert!(tool["description"].as_str().is_some_and(|text| !text.is_empty()), "{tool}");
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
    }
}

#[test]
fn the_plugin_matches_the_server() {
    let skill = include_str!("../../../plugins/ravenrs/skills/ravenrs/SKILL.md");
    let mut client = Client::start();
    let tools = client.request("tools/list", json!({}));
    for tool in names(&tools["tools"]) {
        assert!(skill.contains(&format!("`{tool}`")), "the skill does not mention {tool}");
    }

    let config: Value = serde_json::from_str(include_str!("../../../plugins/ravenrs/.mcp.json")).unwrap();
    assert_eq!(config["mcpServers"]["ravenrs"]["command"], "cargo");
    assert_eq!(config["mcpServers"]["ravenrs"]["args"], json!(["ravenrs", "mcp"]));
}

#[test]
fn negotiates_an_older_protocol() {
    let (_client, init) = Client::start_with("2025-06-18");
    assert_eq!(init["protocolVersion"], "2025-06-18");
}

#[test]
fn list_components_filters_by_group_and_text() {
    let mut client = Client::start();
    let all = client.call("list_components", json!({}));
    assert_eq!(all["ravenrs_version"], env!("CARGO_PKG_VERSION"));
    assert!(all["total"].as_u64().unwrap() >= 60, "{}", all["total"]);
    let listed = names(&all["components"]);
    for expected in ["Button", "DataGrid", "Ribbon", "VStack", "Dialog"] {
        assert!(listed.contains(&expected), "missing {expected}");
    }
    assert!(!listed.contains(&"Styled"), "view plumbing is not a component");
    assert!(!listed.contains(&"BuildCx"), "support types are not components");
    assert!(all["groups"].as_array().unwrap().contains(&json!("Navigation")));

    let inputs = client.call("list_components", json!({ "group": "text and choices" }));
    let inputs = names(&inputs["components"]);
    assert!(inputs.contains(&"Slider"));
    assert!(!inputs.contains(&"Ribbon"));

    let grids = client.call("list_components", json!({ "query": "datagrid" }));
    assert!(names(&grids["components"]).contains(&"DataGrid"));

    // A component put on the screen by its own build, not a view.
    assert!(listed.contains(&"CablePlug"));
    let components = all["components"].as_array().unwrap();
    let group = |name: &str| {
        components.iter().find(|c| c["name"] == name).map(|c| c["group"].clone()).unwrap_or_default()
    };
    for name in ["PatchPanel", "DataInspector", "ParameterForm", "KeyBar", "ScanField", "FlowToolbox"] {
        assert_ne!(group(name), "Other", "{name} is missing from the README's components table");
    }
    assert_eq!(group("SidebarItem"), group("Sidebar"), "a part goes in its owner's group");
    let cables = components.iter().find(|c| c["name"] == "CablePlug").unwrap();
    assert_eq!(cables["feature_center"], "Cabos");
}

#[test]
fn feature_center_shows_pages_and_what_waits() {
    let mut client = Client::start();
    let cables = client.call("feature_center", json!({ "name": "cableplug" }));
    let cables = &cables["components"][0];
    assert_eq!(cables["status"], "shown");
    assert_eq!(cables["page"], "Cabos");
    assert_eq!(cables["id"], "CablePlugDemo");
    assert_eq!(
        cables["run"],
        "cargo run --manifest-path tools/raven-feature-center/Cargo.toml -- --modo componentes --pagina CablePlugDemo"
    );
    assert!(cables["source"].as_str().unwrap().ends_with("graficos/cabos.rs"));
    assert!(cables["features"].as_array().unwrap().contains(&json!("physics")));

    let button = client.call("feature_center", json!({ "name": "Button" }));
    let button = &button["components"][0];
    assert_eq!(button["status"], "shown");
    assert_eq!(button["page"], "Botões");

    // Every component has its page since #1320, so none waits.
    let waiting = client.call("feature_center", json!({ "status": "waiting", "limit": 1 }));
    assert_eq!((&waiting["total"], &waiting["components"]), (&json!(0), &json!([])), "{waiting}");

    let all = client.call("feature_center", json!({ "status": "shown", "limit": 300 }));
    assert_eq!(all["waiting"], 0);
    assert!(all["shown"].as_u64().unwrap() >= 8, "{all}");
    assert_eq!(all["total"], all["components"].as_array().unwrap().len());

    let api = client.call("component_api", json!({ "name": "PatchPanel", "filter": "new" }));
    assert_eq!(api["matches"][0]["feature_center"]["page"], "Painel de tomadas");

    let missing = client.call_err("feature_center", json!({ "name": "NoSuchWidget" }));
    assert!(missing["error"].as_str().unwrap().contains("recursos.json"));
    let wrong = client.call_err("feature_center", json!({ "status": "done" }));
    assert!(wrong["error"].as_str().unwrap().contains("'shown' or 'waiting'"));
}

#[test]
fn component_api_shows_signatures_docs_and_quality() {
    let mut client = Client::start();
    let answer = client.call("component_api", json!({ "name": "button" }));
    let button = &answer["matches"][0];
    assert_eq!(button["crate"], "ravenrs-widgets");
    assert_eq!(button["kind"], "struct");
    assert!(button["source"].as_str().unwrap().starts_with("crates/ravenrs-widgets-base/src/button.rs:"));
    assert!(button["traits"].as_array().unwrap().contains(&json!("View")));
    assert!(button["quality"]["Keyboard"].as_str().unwrap().contains("Enter"));
    let methods = &button["methods"]["items"];
    let signatures: Vec<&str> =
        methods.as_array().unwrap().iter().map(|m| m["signature"].as_str().unwrap()).collect();
    assert!(signatures.iter().any(|s| s.starts_with("pub fn new(")), "{signatures:?}");
    assert!(signatures.iter().any(|s| s.starts_with("pub fn on_click")), "{signatures:?}");

    // Traits, enums and other crates work too.
    let view_ext = client.call("component_api", json!({ "name": "ViewExt" }));
    assert_eq!(view_ext["matches"][0]["kind"], "trait");
    let semantic = client.call("component_api", json!({ "name": "Semantic" }));
    assert_eq!(semantic["matches"][0]["crate"], "ravenrs-style");
    assert_eq!(semantic["matches"][0]["non_exhaustive"], true);
    assert_eq!(semantic["matches"][0]["variants"]["items"][0]["signature"], "Canvas");
    // Defined by a macro in the source.
    let stack = client.call("component_api", json!({ "name": "VStack" }));
    assert!(stack["matches"][0]["docs"].as_str().unwrap().len() > 10, "{stack}");
    assert_eq!(stack["matches"][0]["signature"], "pub struct VStack<C>");
    assert!(stack["matches"][0]["traits"].as_array().unwrap().contains(&json!("View")));
    let state = client.call("component_api", json!({ "name": "State" }));
    assert_eq!(state["matches"][0]["crate"], "ravenrs-reactive");
}

#[test]
fn component_api_narrows_long_lists_and_suggests_names() {
    let mut client = Client::start();
    let icons = client.call("component_api", json!({ "name": "IconName" }));
    let variants = &icons["matches"][0]["variants"];
    assert!(variants["total"].as_u64().unwrap() >= 200);
    assert_eq!(variants["items"].as_array().unwrap().len(), 60);
    assert!(variants["hint"].is_string());

    let search = client.call("component_api", json!({ "name": "IconName", "filter": "search" }));
    assert_eq!(search["matches"][0]["variants"]["items"][0]["signature"], "Search");

    let typo = client.call_err("component_api", json!({ "name": "Buton" }));
    assert!(typo["did_you_mean"].as_array().unwrap().contains(&json!("Button")));
}

#[test]
fn component_examples_come_from_real_code() {
    let mut client = Client::start();
    let answer = client.call("component_examples", json!({ "name": "Button" }));
    assert_eq!(answer["name"], "Button");
    assert!(answer["usages_in_examples"].as_u64().unwrap() > 3);
    let examples = answer["examples"].as_array().unwrap();
    assert_eq!(examples.len(), 3);
    for example in examples {
        assert_eq!(example["kind"], "example");
        let source = example["source"].as_str().unwrap();
        assert!(source.starts_with("examples/") || source.starts_with("tools/"), "{source}");
        assert!(example["code"].as_str().unwrap().contains("Button::"), "{example}");
    }

    let one = client.call("component_examples", json!({ "name": "Slider", "limit": 1 }));
    assert_eq!(one["examples"].as_array().unwrap().len(), 1);

    // A type with no chain in the examples falls back to its rustdoc.
    let chip = client.call("component_examples", json!({ "name": "ViewExt", "limit": 10 }));
    assert!(chip["examples"].as_array().unwrap().iter().any(|e| e["kind"] == "rustdoc"), "{chip}");

    let missing = client.call_err("component_examples", json!({ "name": "NoSuchThing" }));
    assert!(missing["error"].as_str().unwrap().contains("NoSuchThing"));
}

#[test]
fn design_tokens_map_to_rust_names() {
    let mut client = Client::start();
    let colors = client.call("design_tokens", json!({ "category": "color", "query": "ink-muted" }));
    let token = &colors["tokens"][0];
    assert_eq!(token["name"], "ink-muted");
    assert_eq!(token["rust"], "Semantic::InkMuted");
    assert!(token["value"]["dark"].as_str().unwrap().starts_with('#'));
    assert!(colors["themes"].as_array().unwrap().len() >= 3);

    let styles = client.call("design_tokens", json!({ "category": "type", "query": "title" }));
    let styles = styles["tokens"].as_array().unwrap();
    let title = styles.iter().find(|token| token["name"] == "title").expect("the title style");
    assert_eq!(title["rust"], "TextStyle::Title");

    let all = client.call("design_tokens", json!({}));
    for category in ["color", "typography", "spacing", "radius", "shadow", "duration", "spring"] {
        assert!(
            all["tokens"].as_array().unwrap().iter().any(|t| t["category"] == category),
            "nothing in {category}"
        );
    }

    let bad = client.call_err("design_tokens", json!({ "category": "sound" }));
    assert!(bad["error"].as_str().unwrap().contains("spacing"));
}

#[test]
fn parity_status_searches_every_document() {
    let mut client = Client::start();
    let tabs = client.call("parity_status", json!({ "document": "components", "query": "tabstrip" }));
    assert_eq!(tabs["rows"][0]["status"], "done");
    assert_eq!(tabs["rows"][0]["document"], "components");
    assert_eq!(tabs["rows"][0]["section"], "Navigation");

    let barcode = client.call("parity_status", json!({ "document": "reporting", "query": "barcode" }));
    assert_eq!(barcode["rows"][0]["document"], "reporting");
    assert_eq!(barcode["rows"][0]["status"], "partial");
    assert!(barcode["rows"][0]["reference"]["Reference"].is_string());

    let planned = client.call("parity_status", json!({ "status": "planned", "limit": 2 }));
    assert_eq!(planned["shown"], 2);
    assert!(planned["total"].as_u64().unwrap() > 2);
    assert_eq!(planned["done"], 0);

    let singleton =
        client.call("parity_status", json!({ "document": "application", "query": "one of a kind" }));
    assert_eq!(singleton["rows"][0]["document"], "application");
    assert_eq!(singleton["rows"][0]["status"], "done");
    assert!(singleton["rows"][0]["ravenrs"].as_str().unwrap().contains("singleton"), "{singleton}");

    assert!(client.call_err("parity_status", json!({ "status": "maybe" }))["error"].is_string());
    assert!(
        client.call_err("parity_status", json!({ "document": "other" }))["error"]
            .as_str()
            .unwrap()
            .contains("application")
    );
}

#[test]
fn parity_status_reads_the_application_tracker_with_its_issue() {
    let mut client = Client::start();
    let manifest = client.call("parity_status", json!({ "document": "application", "query": "manifest" }));
    assert_eq!(manifest["rows"][0]["document"], "application");
    assert_eq!(manifest["rows"][0]["status"], "partial");
    assert!(manifest["rows"][0]["ravenrs"].as_str().unwrap().contains("ModuleManifest"));
    assert_eq!(manifest["rows"][0]["reference"]["Step"], "#271");

    let both = client.call("parity_status", json!({ "query": "manifest" }));
    assert!(both["rows"].as_array().unwrap().iter().all(|row| row["document"] != "application"));
}

#[test]
fn app_contracts_lists_scenarios_and_groups_with_their_owners() {
    let mut client = Client::start();
    let all = client.call("app_contracts", json!({}));
    assert_eq!(all["scenarios"].as_array().unwrap().len(), 19);
    assert_eq!(all["groups"].as_array().unwrap().len(), 19);
    assert!(
        all["groups"].as_array().unwrap().iter().all(|group| !group["owner"].as_str().unwrap().is_empty())
    );

    let events = client.call("app_contracts", json!({ "query": "C07" }));
    assert_eq!(events["scenarios"].as_array().unwrap().len(), 1);
    assert!(events["scenarios"][0]["owner"].as_str().unwrap().contains("#254"));
}

#[test]
fn validate_expression_reports_syntax_and_schema_problems() {
    let mut client = Client::start();
    let good = client.call("validate_expression", json!({ "expression": "[Price]*2 > ?Min" }));
    assert_eq!(good["valid"], true);
    assert_eq!(good["fields"], json!(["Price"]));
    assert_eq!(good["parameters"], json!(["Min"]));
    assert!(good["normalized"].is_string());

    let broken = client.call("validate_expression", json!({ "expression": "[Price] >" }));
    assert_eq!(broken["valid"], false);
    assert!(broken["error"]["offset"].is_u64());

    let schema = json!({
        "fields": { "Price": "number" },
        "parameters": { "Min": "number" },
        "collections": { "Items": { "fields": { "Qty": "number" } } },
    });
    let known = client.call(
        "validate_expression",
        json!({ "expression": "[Price] > ?Min And [Items][].Sum([Qty]) > 0", "schema": schema }),
    );
    assert_eq!(known["valid"], true, "{known}");

    let unknown = client.call(
        "validate_expression",
        json!({ "expression": "[Prize] > ?Min", "schema": { "fields": { "Price": "number" }, "parameters": { "Min": "any" } } }),
    );
    assert_eq!(unknown["valid"], false);
    assert!(unknown["problems"][0].as_str().unwrap().contains("Prize"), "{unknown}");

    // Hostile nesting is an answer, not a crash.
    let deep = format!("{}1{}", "(".repeat(100_000), ")".repeat(100_000));
    assert_eq!(client.call("validate_expression", json!({ "expression": deep }))["valid"], false);

    let bad_type = client.call_err(
        "validate_expression",
        json!({ "expression": "1", "schema": { "fields": { "A": "colour" } } }),
    );
    assert!(bad_type["error"].as_str().unwrap().contains("colour"));
}

#[test]
fn expression_functions_search_the_catalog() {
    let mut client = Client::start();
    let all = client.call("expression_functions", json!({}));
    assert!(all["total"].as_u64().unwrap() > 100);

    let rounding = client.call("expression_functions", json!({ "query": "round" }));
    assert!(names(&rounding["functions"]).contains(&"Round"));

    let aggregates = client.call("expression_functions", json!({ "category": "aggregate" }));
    assert!(names(&aggregates["functions"]).contains(&"Sum"));
    assert!(aggregates["functions"].as_array().unwrap().iter().all(|f| f["category"] == "Aggregate"));
}

fn found_in(answer: &Value, name: &str) -> Value {
    let items = answer["items"].as_array().unwrap();
    items.iter().find(|item| item["name"] == name).cloned().unwrap_or_else(|| panic!("no {name} in {answer}"))
}

#[test]
fn the_api_of_the_counter_the_notes_and_the_printers_can_be_found() {
    let mut client = Client::start();
    let cases = [
        ("ScanField", "ravenrs-widgets"),
        ("KeyBar", "ravenrs-widgets"),
        ("SefazSandbox", "ravenrs-nfe"),
        ("SefinSandbox", "ravenrs-nfse"),
        ("Cadeia", "ravenrs-dfe"),
        ("LabelJob", "ravenrs-report-label"),
        ("Carrinho", "ravenrs-pos"),
        ("NfeModule", "ravenrs-app-nfe"),
        ("Pos", "ravenrs-app-pos"),
        ("Symbology", "ravenrs-barcode"),
        ("PrinterCommand", "ravenrs-report"),
    ];
    for (name, krate) in cases {
        let by_name = client.call("component_api", json!({ "name": name }));
        let matches = by_name["matches"].as_array().unwrap();
        assert!(matches.iter().any(|item| item["crate"] == krate), "{name} in {krate}: {by_name}");
        let search = client.call("search_api", json!({ "query": name, "limit": 100 }));
        assert_eq!(found_in(&search, name)["crate"], krate, "{search}");
    }

    let listed = client.call("list_components", json!({ "query": "ScanField" }));
    assert_eq!(listed["components"][0]["name"], "ScanField");
    let audited = client.call("component_api", json!({ "name": "ScanField" }));
    assert!(audited["matches"][0]["quality"].is_object(), "{audited}");
}

#[test]
fn search_api_finds_what_has_no_known_name() {
    let mut client = Client::start();
    let sefaz = client.call("search_api", json!({ "query": "sefaz sandbox" }));
    assert!(sefaz["total"].as_u64().unwrap() > 0, "{sefaz}");
    let only = client.call("search_api", json!({ "query": "language", "krate": "ravenrs-report-label" }));
    for item in only["items"].as_array().unwrap() {
        assert_eq!(item["crate"], "ravenrs-report-label");
    }
    assert!(only["total"].as_u64().unwrap() > 0, "{only}");
    let none = client.call("search_api", json!({ "query": "no such thing anywhere" }));
    assert_eq!(none["total"], 0);
}

#[test]
fn an_example_can_come_from_the_guide_of_a_crate() {
    let mut client = Client::start();
    let answer = client.call("component_examples", json!({ "name": "SefazSandbox", "limit": 10 }));
    let examples = answer["examples"].as_array().unwrap();
    assert!(!examples.is_empty(), "{answer}");
    assert!(examples.iter().all(|example| example["code"].as_str().unwrap().contains("SefazSandbox")));
}

#[test]
fn ravenrs_tools_tells_everything_the_test_studio_offers() {
    let mut client = Client::start();
    let all = client.call("ravenrs_tools", json!({}));
    let packages: Vec<&str> =
        all["tools"].as_array().unwrap().iter().map(|tool| tool["package"].as_str().unwrap()).collect();
    assert!(packages.contains(&"raven-test-studio"), "{all}");

    let studio = client.call("ravenrs_tools", json!({ "name": "raven-test-studio" }));
    assert_eq!(studio["name"], "Raven Test Studio");
    assert_eq!(names(&studio["scenarios"]), ["autoteste", "financas"]);
    let codes: Vec<&str> =
        studio["error_codes"].as_array().unwrap().iter().map(|c| c["code"].as_str().unwrap()).collect();
    assert!(codes.contains(&"E2E_NOT_FOUND") && codes.contains(&"E2E_COVERED"), "{codes:?}");
    assert!(studio["commands"].to_string().contains("--format json"), "{studio}");
    assert_eq!(studio["ai"]["tools"][0]["name"], "run_scenario");
    assert_eq!(studio["readme"]["document"], "tools/raven-test-studio/README.md");
    assert!(studio["readme"]["text"].as_str().unwrap().contains("tests itself"));

    // People call it RTS: the list says so, and the short name finds it.
    let listed =
        all["tools"].as_array().unwrap().iter().find(|t| t["package"] == "raven-test-studio").unwrap();
    assert_eq!(listed["also_called"], json!(["RTS"]), "{listed}");
    assert_eq!(client.call("ravenrs_tools", json!({ "name": "rts" }))["package"], "raven-test-studio");

    // By its name too, and a wrong one names the tools there are.
    assert_eq!(
        client.call("ravenrs_tools", json!({ "name": "Raven Test Studio" }))["package"],
        "raven-test-studio"
    );
    let missing = client.call_err("ravenrs_tools", json!({ "name": "nothing-like-this" }));
    assert!(missing["error"].as_str().unwrap().contains("raven-test-studio"), "{missing}");

    // The tool's README and the folder's are guides as well, and the Studio's code is an example.
    let guides = client.call("guides", json!({ "document": "tools/" }));
    assert!(guides.to_string().contains("tools/raven-test-studio/README.md"), "{guides}");
    let examples = client.call("component_examples", json!({ "name": "E2e", "limit": 10 }));
    assert!(examples.to_string().contains("tools/raven-test-studio/"), "{examples}");
}

#[test]
fn skills_list_search_and_show_every_skill() {
    let mut client = Client::start();
    let all = client.call("skills", json!({}));
    let listed = names(&all["skills"]);
    for wanted in ["ravenrs", "ravenrs-arquitetura", "ravenrs-check", "ravenrs-github", "raven-test-studio"] {
        assert!(listed.contains(&wanted), "{wanted} is not among {listed:?}");
    }
    let origin = |name: &str| {
        all["skills"].as_array().unwrap().iter().find(|s| s["name"] == name).unwrap()["origin"].clone()
    };
    assert_eq!(origin("ravenrs"), "plugin");
    assert_eq!(origin("ravenrs-check"), "project");
    assert_eq!(origin("raven-test-studio"), "tool");
    assert!(all["skills"].as_array().unwrap().iter().all(|s| !s["description"].as_str().unwrap().is_empty()));

    let found = client.call("skills", json!({ "query": "E2E_ scenario" }));
    assert_eq!(names(&found["skills"]), ["raven-test-studio"], "{found}");

    let studio = client.call("skills", json!({ "name": "raven-test-studio" }));
    assert_eq!(studio["path"], "tools/raven-test-studio/claude-pane/skills/raven-test-studio/SKILL.md");
    let text = studio["text"].as_str().unwrap();
    assert!(text.starts_with("# Raven Test Studio") && text.contains("run_scenario"), "{text}");

    assert!(client.call_err("skills", json!({ "name": "nothing-like-this" }))["error"].is_string());
}

#[test]
fn guides_list_show_and_search_the_documents() {
    let mut client = Client::start();
    let all = client.call("guides", json!({}));
    let paths: Vec<&str> =
        all["documents"].as_array().unwrap().iter().map(|d| d["document"].as_str().unwrap()).collect();
    for wanted in [
        "README.md",
        "ARCHITECTURE.md",
        "docs/APP-FRAMEWORK.md",
        "docs/AUTOMACAO-COMERCIAL.md",
        "docs/NFSE.md",
        "docs/REPORTING.md",
        "crates/ravenrs-nfe/README.md",
        "crates/ravenrs-nfe/REGRAS.md",
        "crates/ravenrs-dfe/README.md",
        "crates/ravenrs-nfse/README.md",
        "crates/ravenrs-report-label/README.md",
        "crates/ravenrs-report-label/FONTES.md",
        "crates/ravenrs-pos/README.md",
        "crates/ravenrs-app-nfe/README.md",
        "examples/mini-pdv/README.md",
    ] {
        assert!(paths.contains(&wanted), "{wanted} is not among {paths:?}");
    }
    assert!(!paths.contains(&"CHANGELOG.md"));

    let parts = client.call("guides", json!({ "document": "ravenrs-nfe/README" }));
    let headings = parts["documents"][0]["sections"].as_array().unwrap();
    assert!(headings.iter().any(|h| h.as_str().unwrap().contains("Sandbox")), "{parts}");

    let part = client.call("guides", json!({ "document": "ravenrs-nfe/README", "section": "Sandbox" }));
    assert!(part["sections"][0]["text"].as_str().unwrap().contains("SefazSandbox"), "{part}");
    assert_eq!(part["sections"][0]["whole"], true);

    let sandbox = client.call("guides", json!({ "query": "SefazSandbox on_unhandled" }));
    assert_eq!(sandbox["matches"][0]["document"], "crates/ravenrs-nfe/README.md", "{sandbox}");
    let printers = client.call("guides", json!({ "query": "ESC/POS", "document": "report-label" }));
    assert!(printers["total"].as_u64().unwrap() > 0, "{printers}");
    let editor = client.call("guides", json!({ "query": "Impressora direta" }));
    assert!(editor["total"].as_u64().unwrap() > 0, "{editor}");
    let shop = client.call("guides", json!({ "query": "homologação A1", "document": "AUTOMACAO" }));
    assert!(shop["total"].as_u64().unwrap() > 0, "{shop}");

    assert!(client.call_err("guides", json!({ "document": "nothing-like-this" }))["error"].is_string());
    assert!(
        client.call_err("guides", json!({ "document": "NFSE", "section": "nothing-like-this" }))["error"]
            .is_string()
    );
}

#[test]
fn report_layout_format_shows_every_control_and_a_full_example() {
    let mut client = Client::start();
    let format = client.call("report_layout_format", json!({}));
    for control in ["label", "field", "table", "barcode", "chart", "checkBox"] {
        assert!(format["controls"][control].is_object(), "{control}: {format}");
    }
    assert_eq!(format["controls"]["chart"]["type"], "chart");
    let example = &format["example"];
    assert_eq!(example["name"], "Orders");
    let check = client.call("check_report_layout", json!({ "layout": example }));
    assert_eq!(check["valid"], true, "the example is a working layout: {check}");
}

#[test]
fn create_report_layout_builds_a_grouped_table_that_renders() {
    let mut client = Client::start();
    let rows: Vec<Value> = (0..40)
        .map(|i| json!({ "Region": if i % 2 == 0 { "North" } else { "South" }, "Customer": format!("C{i}"), "Amount": i * 10, "Paid": i % 3 == 0 }))
        .collect();
    let made = client.call(
        "create_report_layout",
        json!({
            "title": "Vendas por região",
            "culture": "pt-BR",
            "data": rows,
            "columns": [{ "field": "Customer", "caption": "Cliente" }, { "field": "Amount", "format": "C2" }],
            "group_by": "Region",
            "totals": ["Amount"],
        }),
    );
    assert_eq!(made["file_name"], "vendas-por-região.rvreport.json");
    assert_eq!(made["layout"]["name"], "Vendas por região");
    assert_eq!(made["layout"]["culture"], "pt-BR");
    assert_eq!(made["check"]["valid"], true, "{}", made["check"]);
    assert!(made["check"]["render"]["pages"].as_u64().unwrap() >= 1);
    assert!(made["check"]["expressions_checked"].as_u64().unwrap() > 3);
    let text = made["layout"].to_string().to_lowercase();
    assert!(text.contains("cliente"), "the caption given: {text}");
    assert!(text.contains("sum([amount])"), "the totals: {text}");

    let wrong = client
        .call_err("create_report_layout", json!({ "title": "X", "data": [{ "A": 1 }], "group_by": "B" }));
    assert!(wrong["error"].as_str().unwrap().contains("the fields are: A"), "{wrong}");
    let not_number = client
        .call_err("create_report_layout", json!({ "title": "X", "data": [{ "A": "a" }], "totals": ["A"] }));
    assert!(not_number["error"].as_str().unwrap().contains("not a number"), "{not_number}");
}

#[test]
fn create_report_layout_takes_fields_and_a_url_for_the_server() {
    let mut client = Client::start();
    let made = client.call(
        "create_report_layout",
        json!({
            "title": "Pedidos",
            "fields": [{ "name": "Numero", "kind": "number" }, { "name": "Cliente" }, { "name": "Data", "kind": "date" }],
            "data_url": "https://erp.example.com/pedidos?ano={?Ano}",
            "landscape": true,
        }),
    );
    let source = &made["layout"]["dataSources"][0];
    assert_eq!(source["type"], "url");
    assert_eq!(source["url"], "https://erp.example.com/pedidos?ano={?Ano}");
    assert!(
        made["layout"]["page"]["width"].as_f64() > made["layout"]["page"]["height"].as_f64(),
        "landscape"
    );
    assert!(made["check"]["render"]["skipped"].is_string(), "{}", made["check"]);
}

#[test]
fn create_report_layout_without_a_kind_is_the_table() {
    let mut client = Client::start();
    let input =
        json!({ "title": "Sales", "data": [{ "Region": "North", "Amount": 10 }], "totals": ["Amount"] });
    let implied = client.call("create_report_layout", input.clone());
    let mut named = input;
    named["kind"] = json!("table");
    assert_eq!(client.call("create_report_layout", named), implied);
    assert!(implied["layout"]["pageHeader"].is_object() && implied["layout"]["columns"].is_null());
    assert_eq!(implied["layout"]["detailReports"], json!([]));

    let wrong = client
        .call_err("create_report_layout", json!({ "title": "X", "data": [{ "A": 1 }], "kind": "pivot" }));
    let wrong = wrong["error"].as_str().unwrap();
    for kind in ["pivot", "table", "labels", "master_detail", "chart"] {
        assert!(wrong.contains(kind), "{kind}: {wrong}");
    }
    for (kind, parameter, value) in [
        (None, "label_width", json!(60)),
        (Some("labels"), "group_by", json!("A")),
        (Some("chart"), "columns", json!([{ "field": "A" }])),
        (Some("master_detail"), "argument", json!("A")),
    ] {
        let mut input = json!({ "title": "X", "data": [{ "A": 1 }] });
        input[parameter] = value;
        if let Some(kind) = kind {
            input["kind"] = json!(kind);
        }
        let refused = client.call_err("create_report_layout", input);
        assert!(refused["error"].as_str().unwrap().starts_with(parameter), "{refused}");
    }
}

#[test]
fn create_report_layout_keeps_the_decimals_of_rows_inside_the_data() {
    let mut client = Client::start();
    let data = json!({ "orders": [{ "number": 1, "total": 10.5, "items": [{ "price": 2.25 }] }] });
    let mut input = json!({ "title": "Orders", "data": data, "data_member": "orders" });
    for kind in ["table", "master_detail"] {
        input["kind"] = json!(kind);
        if kind == "master_detail" {
            input["detail_member"] = json!("items");
        }
        let made = client.call("create_report_layout", input.clone());
        let layout = &made["layout"];
        assert_eq!(layout["dataMember"], "orders", "{kind}");
        assert_eq!(layout["dataSources"][0]["data"], data, "{kind}: the data is embedded as given");
        let row = layout["detail"].to_string();
        assert!(row.contains("\"N2\"") && row.contains("\"N0\""), "{kind}: total and number: {row}");
        assert_eq!(made["check"]["valid"], true, "{kind}: {}", made["check"]);
    }
}

#[test]
fn create_report_layout_lays_labels_out_on_sheets() {
    let mut client = Client::start();
    let rows: Vec<Value> = (0..30)
        .map(|i| json!({ "Name": format!("Product {i}"), "Price": 1.5 + f64::from(i), "Tags": ["new"] }))
        .collect();
    let input = json!({
        "kind": "labels",
        "title": "Shelf",
        "data": rows,
        "label_width": 60,
        "label_height": 30,
        "label_columns": 3,
        "columns": [{ "field": "Name" }, { "field": "Price", "caption": "Price", "format": "C2" }],
    });
    let made = client.call("create_report_layout", input.clone());
    let layout = &made["layout"];
    assert_eq!(layout["columns"]["count"], 3, "{layout}");
    // Millimeters are kept as points: 60 mm and 30 mm.
    let page = |side: &str| layout["page"][side].as_f64().unwrap();
    let across = (page("width") - page("marginLeft") - page("marginRight")) / 3.0;
    assert!((across - 60.0 * 72.0 / 25.4).abs() < 0.01, "{across}");
    let height = layout["detail"]["height"].as_f64().unwrap();
    assert!((height - 30.0 * 72.0 / 25.4).abs() < 0.01, "{height}");
    let printed = layout["detail"]["controls"].as_array().unwrap();
    assert_eq!(printed.len(), 2);
    assert_eq!(printed[0]["expression"], "[Name]");

    // Nine lines of 30 mm fit the 297 mm of a sheet, so 27 labels do: the other three take a second one.
    let check = client.call("check_report_layout", json!({ "layout": layout }));
    assert_eq!(check["valid"], true, "{check}");
    assert_eq!(check["warnings"], json!([]), "{check}");
    assert_eq!(check["render"]["pages"], 2, "{check}");

    let mut spaced = input.clone();
    spaced["label_margin_left"] = json!(5);
    spaced["label_margin_top"] = json!(20);
    spaced["label_gap_across"] = json!(2);
    spaced["label_gap_down"] = json!(5);
    // With 20 mm above and below and 5 mm between lines, seven lines fit: 21 labels a sheet.
    let spaced = client.call("create_report_layout", spaced);
    assert_eq!(spaced["check"]["render"]["pages"], 2, "{}", spaced["check"]);
    let across = spaced["layout"]["columns"]["spacing"].as_f64().unwrap();
    assert!((across - 2.0 * 72.0 / 25.4).abs() < 0.01, "{across}");

    let mut single = input.clone();
    single["label_columns"] = json!(1);
    single["label_gap_down"] = json!(5);
    // One column of 30 mm every 35 mm: eight to a sheet, so thirty take four.
    let single = client.call("create_report_layout", single);
    assert_eq!(single["check"]["render"]["pages"], 4, "{}", single["check"]);
    let height = single["layout"]["detail"]["height"].as_f64().unwrap();
    assert!((height - 30.0 * 72.0 / 25.4).abs() < 0.01, "the gap is not part of the label: {height}");
    let gap = single["layout"]["columns"]["rowSpacing"].as_f64().unwrap();
    assert!((gap - 5.0 * 72.0 / 25.4).abs() < 0.01, "{gap}");

    for (parameter, value, said) in [
        ("label_columns", json!(4), "from 1 to 3"),
        ("label_width", json!(300), "does not fit"),
        ("label_height", json!(0), "at least"),
        ("label_gap_down", json!(-1), "zero or more"),
        ("columns", json!([{ "field": "Nme" }]), "the fields are: "),
        ("columns", json!([{ "field": "Tags" }]), "is a list"),
    ] {
        let mut wrong = input.clone();
        wrong[parameter] = value;
        let wrong = client.call_err("create_report_layout", wrong);
        assert!(wrong["error"].as_str().unwrap().contains(said), "{parameter}: {wrong}");
    }
    let sizeless = client
        .call_err("create_report_layout", json!({ "kind": "labels", "title": "X", "data": [{ "A": 1 }] }));
    assert!(sizeless["error"].as_str().unwrap().contains("label_width and label_height"), "{sizeless}");
}

#[test]
fn create_report_layout_nests_the_detail_of_each_master() {
    let mut client = Client::start();
    let data = json!([
        { "number": 1, "customer": "Ana", "items": [] },
        { "number": 2, "customer": "Bruno", "items": [
            { "sku": "A", "quantity": 2, "total": 10.5 },
            { "sku": "B", "quantity": 1, "total": 4.25 },
        ] },
    ]);
    let input = json!({
        "kind": "master_detail",
        "title": "Orders",
        "data": data,
        "detail_member": "items",
        "detail_columns": [{ "field": "sku", "caption": "Code" }, { "field": "total", "format": "C2" }],
        "detail_totals": ["total"],
    });
    let made = client.call("create_report_layout", input.clone());
    let nested = &made["layout"]["detailReports"];
    assert_eq!(nested.as_array().unwrap().len(), 1, "{nested}");
    assert_eq!(nested[0]["dataMember"], "items");
    assert!(nested[0]["header"].to_string().contains("CODE"), "{nested}");
    assert!(nested[0]["detail"].to_string().contains("[total]"), "{nested}");
    assert!(nested[0]["footer"].to_string().contains("Sum([total])"), "{nested}");
    assert!(made["layout"]["detail"].to_string().contains("[customer]"), "{}", made["layout"]);
    assert_eq!(made["layout"]["dataSources"][0]["data"], data, "the rows are embedded as given");
    let check = client.call("check_report_layout", json!({ "layout": made["layout"] }));
    assert_eq!(check["valid"], true, "{check}");
    assert_eq!(check["warnings"], json!([]), "{check}");
    assert_eq!(check["render"]["errors"], json!([]), "{check}");
    assert_eq!(check["render"]["pages"], 1, "{check}");

    for (parameter, value, said) in [
        ("detail_member", json!("customer"), "is not a list"),
        ("detail_member", json!("lines"), "the lists in the data are: items"),
        ("detail_columns", json!([{ "field": "customer" }]), "unknown field 'customer'"),
        ("detail_totals", json!(["sku"]), "not a number"),
        ("detail_totals", json!(["quantity"]), "not in detail_columns"),
    ] {
        let mut wrong = input.clone();
        wrong[parameter] = value;
        let wrong = client.call_err("create_report_layout", wrong);
        assert!(wrong["error"].as_str().unwrap().contains(said), "{parameter}: {wrong}");
        assert!(wrong["layout"].is_null(), "nothing is made: {wrong}");
    }

    let remote = client.call(
        "create_report_layout",
        json!({
            "kind": "master_detail",
            "title": "Orders",
            "fields": [{ "name": "number", "kind": "number" }],
            "data_url": "https://erp.example.com/orders",
            "detail_member": "items",
            "detail_fields": [{ "name": "sku" }, { "name": "total", "kind": "number" }],
        }),
    );
    assert_eq!(remote["layout"]["dataSources"][0]["type"], "url");
    assert!(remote["layout"]["detailReports"][0]["detail"].to_string().contains("[sku]"), "{remote}");
}

#[test]
fn create_report_layout_charts_one_field_by_another() {
    let mut client = Client::start();
    let data = json!([
        { "region": "North", "total": 10 },
        { "region": "South", "total": 5 },
        { "region": "North", "total": 2 },
    ]);
    let input =
        json!({ "kind": "chart", "title": "Sales", "data": data, "argument": "region", "value": "total" });
    for (asked, kind) in [
        (None, "bar"),
        (Some("bar"), "bar"),
        (Some("line"), "line"),
        (Some("area"), "area"),
        (Some("pie"), "pie"),
        (Some("doughnut"), "doughnut"),
    ] {
        let mut input = input.clone();
        if let Some(asked) = asked {
            input["chart_kind"] = json!(asked);
        }
        let made = client.call("create_report_layout", input);
        let header = made["layout"]["reportHeader"]["controls"].as_array().unwrap();
        let charts: Vec<&Value> = header.iter().filter(|control| control["type"] == "chart").collect();
        assert_eq!(charts.len(), 1, "{header:?}");
        assert_eq!(charts[0]["kind"], kind);
        assert_eq!(charts[0]["argument"], "[region]");
        assert_eq!(charts[0]["series"][0]["value"], "[total]");
        let check = client.call("check_report_layout", json!({ "layout": made["layout"] }));
        assert_eq!(check["valid"], true, "{kind}: {check}");
        assert_eq!(check["render"]["pages"], 1, "{kind}: {check}");
    }

    for (parameter, value, said) in [
        ("argument", json!("city"), "unknown field 'city'; the fields are: "),
        ("value", json!("amount"), "unknown field 'amount'"),
        ("value", json!("region"), "not a number"),
        ("chart_kind", json!("radar"), "bar, line, area, pie, doughnut"),
    ] {
        let mut wrong = input.clone();
        wrong[parameter] = value;
        let wrong = client.call_err("create_report_layout", wrong);
        assert!(wrong["error"].as_str().unwrap().contains(said), "{parameter}: {wrong}");
    }
}

#[test]
fn check_report_layout_finds_json_and_expression_errors() {
    let mut client = Client::start();
    let broken = client.call("check_report_layout", json!({ "layout": "{\n  \"name\": \"X\",\n  oops\n}" }));
    assert_eq!(broken["valid"], false);
    assert_eq!(broken["json_error"]["line"], 3, "{broken}");

    let mut layout =
        client.call("report_layout_templates", json!({ "name": "sales_by_region" }))["layout"].clone();
    assert_eq!(client.call("check_report_layout", json!({ "layout": layout.clone() }))["valid"], true);
    layout["filter"] = json!("[Totl] >= ?MinTotal");
    let checked = client.call("check_report_layout", json!({ "layout": layout.clone() }));
    let warning = &checked["warnings"][0];
    assert_eq!(warning["at"], "filter", "{checked}");
    assert!(warning["unknown"][0].as_str().unwrap().contains("Totl"), "{checked}");
    layout["filter"] = json!("[Total] >= (");
    let syntax = client.call("check_report_layout", json!({ "layout": layout }));
    assert_eq!(syntax["valid"], false);
    assert_eq!(syntax["problems"][0]["at"], "filter", "{syntax}");
    assert!(syntax["problems"][0]["error"].is_string(), "{syntax}");
}

#[test]
fn report_layout_templates_list_and_every_one_checks() {
    let mut client = Client::start();
    let list = client.call("report_layout_templates", json!({}));
    let all = names(&list["templates"]).iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    assert_eq!(all, ["invoice", "sales_by_region", "sales_dashboard", "customer_list"]);
    for name in all {
        let one = client.call("report_layout_templates", json!({ "name": name }));
        let check = client.call("check_report_layout", json!({ "layout": one["layout"] }));
        assert_eq!(check["valid"], true, "{name}: {check}");
    }
    let missing = client.call_err("report_layout_templates", json!({ "name": "nope" }));
    assert!(missing["error"].as_str().unwrap().contains("invoice"));
}

#[test]
fn lint_rules_and_lint_source_follow_ravenrs_lint() {
    let mut client = Client::start();
    let rules = client.call("lint_rules", json!({}));
    let names: Vec<&str> =
        rules["rules"].as_array().unwrap().iter().map(|rule| rule["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), 12, "{names:?}");
    assert!(names.contains(&"raw_color") && names.contains(&"module_cycle"));
    let raw = rules["rules"].as_array().unwrap().iter().find(|rule| rule["name"] == "raw_color").unwrap();
    assert!(raw["catches"].as_str().unwrap().contains("Color::rgb"), "{raw}");

    let screen = r#"
use ravenrs::prelude::*;

fn body() -> impl View {
    VStack::new()
        .child(Button::new("Salvar").padding(5.0))
        .background(Color::rgb(0.1, 0.2, 0.3))
}
"#;
    let found = client.call("lint_source", json!({ "source": screen, "language": "pt-BR" }));
    let rules: Vec<(&str, u64)> = found["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["rule"].as_str().unwrap(), f["line"].as_u64().unwrap()))
        .collect();
    assert!(rules.contains(&("off_grid_spacing", 6)), "{found}");
    assert!(rules.contains(&("raw_color", 7)), "{found}");
    assert_eq!(found["clean"], false);

    let clean = "fn body() -> impl View {\n    Button::new(\"Salvar\").padding(8.0)\n}\n";
    let clean = client.call("lint_source", json!({ "source": clean, "language": "pt-BR" }));
    assert_eq!(clean["clean"], true, "{clean}");

    let broken = client.call_err("lint_source", json!({ "source": "fn body( {", "file": "src/ui.rs" }));
    assert!(broken["error"].as_str().unwrap().starts_with("src/ui.rs:1:"), "{broken}");
    let wrong = client.call_err("lint_source", json!({ "source": "", "language": "fr" }));
    assert!(wrong["error"].as_str().unwrap().contains("'en' or 'pt-BR'"));
}
