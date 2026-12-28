//! The format `.rpw.toml` (#862): what it reads, every error with its line, and pipelines
//! run for real in the core with the step `sh`. Scripts are said for `sh` and for `cmd`, so the
//! tests run on Linux, macOS and Windows.
#![allow(clippy::expect_used, reason = "tests fail loudly")]

use std::sync::Arc;

use ravenrs_app::FieldKind;
use rpw_core::{Ci, JobSpec};
use rpw_plugin_api::{BuildRequest, BuildStatus, PLUGIN_KEY, PipelineFormat, STAGE_KEY, Weight};
use rpw_plugin_format_toml::{TomlFormat, TomlFormatPlugin};
use rpw_plugin_shell::ShellPlugin;
use serde_json::{Value, json};

/// `unix` on Linux and macOS, `windows` on Windows.
fn os(unix: &str, windows: &str) -> String {
    if cfg!(windows) { windows.to_owned() } else { unix.to_owned() }
}

fn ci() -> Ci {
    let ci = Ci::in_memory().expect("a core");
    ci.add_plugin(Arc::new(TomlFormatPlugin));
    ci.add_plugin(Arc::new(ShellPlugin::new()));
    ci.apply_plugins().expect("on");
    ci
}

fn texts(ci: &Ci, job: &str, number: u64) -> Vec<String> {
    ci.build_log(job, number, 0).expect("log").into_iter().map(|l| l.text.trim().to_owned()).collect()
}

/// Runs a build of `pipeline` as the job `job`, with `parameters`; its status and log.
fn run(ci: &Ci, job: &str, pipeline: &str, parameters: Value) -> (BuildStatus, Vec<String>) {
    ci.save_job(JobSpec::new(job, "toml", pipeline).every_request()).expect("saved");
    let mut request = BuildRequest::new(job, "teste");
    for (name, value) in parameters.as_object().into_iter().flatten() {
        request = request.parameter(name, value.clone());
    }
    let number = ci.request_build(request).expect("asked").number;
    ci.work_until_idle("e1").expect("runs");
    (ci.build(job, number).expect("build").status, texts(ci, job, number))
}

#[test]
fn two_stages_become_their_steps_in_order_each_with_its_stage_and_plugin() {
    let text = r#"
[[stages]]
name = "Build"
steps = ["cargo build", { sh = "cargo doc", name = "Documentação" }]

[[stages]]
name = "Teste"
steps = ["cargo test"]
"#;
    let pipeline = TomlFormat.read("site", text).expect("reads");
    let steps: Vec<(&str, &str, &str)> = pipeline
        .flow
        .nodes
        .iter()
        .filter(|n| n.kind == "sh")
        .map(|n| {
            (
                n.parameters["script"].as_str().unwrap_or_default(),
                n.parameters[STAGE_KEY].as_str().unwrap_or_default(),
                n.parameters[PLUGIN_KEY].as_str().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        steps,
        [
            ("cargo build", "Build", "shell"),
            ("cargo doc", "Build", "shell"),
            ("cargo test", "Teste", "shell")
        ]
    );
    let doc = pipeline.flow.nodes.iter().find(|n| n.id == "e1-2").expect("the second step");
    assert_eq!(doc.title.as_deref(), Some("Documentação"));
    assert_eq!(pipeline.start, "start");
}

#[test]
fn a_file_with_three_errors_says_the_three_each_on_its_line() {
    let text = r#"[[stages]]
name = "Build"
steps = ["true"]
cor = "azul"
timeout = "dez minutos"

[[stages]]
name = "Vazio"
"#;
    let errors = TomlFormat.read("site", text).expect_err("wrong");
    let said: Vec<String> = errors.iter().map(ToString::to_string).collect();
    assert_eq!(errors.len(), 3, "{said:#?}");
    assert!(said.iter().any(|e| e.starts_with("linha 4:") && e.contains("cor")), "{said:#?}");
    assert!(said.iter().any(|e| e.starts_with("linha 5:") && e.contains("dez minutos")), "{said:#?}");
    assert!(said.iter().any(|e| e.contains("Vazio") && e.contains("não tem steps")), "{said:#?}");
}

#[test]
fn a_file_that_is_not_toml_says_where_it_broke() {
    let errors = TomlFormat.read("site", "[[stages]]\nname = \"a\nsteps = []\n").expect_err("wrong");
    assert!(errors[0].line.is_some(), "{errors:?}");
    assert!(errors[0].message.contains("o TOML não fecha"), "{errors:?}");
}

#[test]
fn an_invalid_file_is_refused_when_the_build_is_asked_for_and_nothing_goes_to_the_queue() {
    let ci = ci();
    ci.save_job(JobSpec::new("site", "toml", "[[stages]]\nnome = \"x\"\n")).expect("saved");
    let refused = ci.request_build(BuildRequest::new("site", "teste")).expect_err("refused");
    assert!(refused.to_string().contains("linha 2"), "{refused}");
    assert!(ci.queue().expect("queue").is_empty());
}

#[test]
fn when_branch_switches_the_stage_off_in_a_pull_request_and_keeps_it_on_main() {
    let text = r#"
[[stages]]
name = "Publicar"
when = { branch = "main" }
steps = ["./publica.sh"]

[[stages]]
name = "Só no PR"
when = { pull_request = true }
steps = ["./comenta.sh"]
"#;
    let disabled = |job: &str| -> Vec<(String, bool)> {
        let pipeline = TomlFormat.read(job, text).expect("reads");
        pipeline.flow.nodes.iter().filter(|n| n.kind == "sh").map(|n| (n.id.clone(), n.disabled)).collect()
    };
    assert_eq!(disabled("repo/main"), [("e1-1".to_owned(), false), ("e2-1".to_owned(), true)]);
    assert_eq!(disabled("repo/PR-3"), [("e1-1".to_owned(), true), ("e2-1".to_owned(), false)]);
}

#[test]
fn junit_with_its_plugin_switched_off_is_refused_naming_the_plugin() {
    let ci = ci();
    let text = "junit = [\"**/junit.xml\"]\n[[stages]]\nname = \"T\"\nsteps = [\"true\"]\n";
    ci.save_job(JobSpec::new("site", "toml", text)).expect("saved");
    let refused = ci.request_build(BuildRequest::new("site", "teste")).expect_err("refused");
    assert!(refused.to_string().contains("falta o plugin junit"), "{refused}");
}

#[test]
fn a_step_of_a_plugin_switched_off_is_refused_naming_the_plugin() {
    let ci = ci();
    let text = r#"
[[stages]]
name = "Deploy"
container = { image = "rust:1" }
steps = ["cargo --version", { uses = "kubernetes/kubectl", with = { args = "apply -f k8s" } }]
"#;
    ci.save_job(JobSpec::new("site", "toml", text)).expect("saved");
    let refused = ci.request_build(BuildRequest::new("site", "teste")).expect_err("refused");
    assert!(refused.to_string().contains("falta o plugin docker"), "{refused}");
    let pipeline = TomlFormat.read("site", text).expect("reads");
    let kubectl = pipeline.flow.nodes.iter().find(|n| n.kind == "kubectl").expect("kubectl");
    assert_eq!(kubectl.parameters["args"], "apply -f k8s");
    assert_eq!(kubectl.parameters[PLUGIN_KEY], "kubernetes");
}

#[test]
fn parameters_become_the_fields_of_the_build_and_a_value_out_of_the_choices_is_refused() {
    let text = r#"
[[parameters]]
name = "E2E"
type = "bool"
default = false

[[parameters]]
name = "alvo"
type = "choice"
choices = ["linux", "web"]

[[stages]]
name = "T"
steps = ["true"]
"#;
    let pipeline = TomlFormat.read("site", text).expect("reads");
    assert_eq!(pipeline.parameters.len(), 2);
    assert_eq!(pipeline.parameters[0].kind, FieldKind::Boolean);
    assert!(matches!(&pipeline.parameters[1].kind, FieldKind::Enum(options) if options.len() == 2));
    let ci = ci();
    ci.save_job(JobSpec::new("site", "toml", text)).expect("saved");
    let refused = ci
        .request_build(BuildRequest::new("site", "teste").parameter("alvo", json!("windows")))
        .expect_err("refused");
    assert!(refused.to_string().contains("alvo"), "{refused}");
    ci.request_build(BuildRequest::new("site", "teste").parameter("alvo", json!("web"))).expect("taken");
}

#[test]
fn the_options_of_the_pipeline_come_out_as_its_limit_its_keep_its_environment_and_its_publishers() {
    let text = r#"
artifacts = ["target/*.tar.gz"]

[pipeline]
description = "Publica o site"
timeout = "30m"
keep = 10
agent = { docker = { image = "rust:1" } }

[environment]
CARGO_TERM_COLOR = "always"

[[stages]]
name = "T"
steps = ["true"]

[post]
always = ["./limpa.sh"]
"#;
    let pipeline = TomlFormat.read("site", text).expect("reads");
    assert_eq!(pipeline.timeout_ms, Some(30 * 60 * 1000));
    assert_eq!(pipeline.keep_builds, Some(10));
    assert_eq!(pipeline.description.as_deref(), Some("Publica o site"));
    assert_eq!(pipeline.environment["CARGO_TERM_COLOR"], "always");
    assert_eq!(pipeline.publishers[0].id, "artifacts");
    assert_eq!(pipeline.publishers[0].settings, json!({ "paths": ["target/*.tar.gz"] }));
    assert_eq!(pipeline.agent.as_ref().map(|a| a.id.as_str()), Some("docker"));
    assert_eq!(pipeline.post.len(), 1);
    let needs: Vec<String> = pipeline.needs().into_iter().map(|(plugin, _)| plugin).collect();
    assert!(needs.contains(&"artifacts".to_owned()) && needs.contains(&"docker".to_owned()), "{needs:?}");
}

#[test]
fn a_pipeline_runs_for_real_with_its_stages_post_and_variables() {
    let ci = ci();
    let text = format!(
        r#"
[environment]
SAUDA = "olá"

[[stages]]
name = "Build"
steps = ["{one}"]

[[stages]]
name = "Quebra"
steps = ["{fails}"]

[post]
always = ["echo sempre"]
failure = ["echo falhou"]
success = ["echo passou"]
"#,
        one = os("echo $SAUDA build $BUILD_NUMBER", "echo %SAUDA% build %BUILD_NUMBER%"),
        fails = os("exit 4", "exit /b 4"),
    );
    let (status, log) = run(&ci, "site", &text, json!({}));
    assert_eq!(status, BuildStatus::Failed, "{log:#?}");
    assert!(log.contains(&"olá build 1".to_owned()), "{log:#?}");
    assert!(log.contains(&"sempre".to_owned()) && log.contains(&"falhou".to_owned()), "{log:#?}");
    assert!(!log.contains(&"passou".to_owned()), "{log:#?}");
    let stages = ci.stages("site", 1).expect("stages");
    let names: Vec<(&str, &str)> = stages.iter().map(|s| (s.name.as_str(), s.status.as_str())).collect();
    assert_eq!(names, [("Build", "done"), ("Quebra", "failed")]);
}

#[test]
fn when_parameter_runs_the_stage_only_when_the_build_asks() {
    let ci = ci();
    let text = r#"
[[parameters]]
name = "E2E"
type = "bool"
default = false

[[stages]]
name = "Ponta a ponta"
when = { parameter = "E2E" }
steps = ["echo e2e"]

[[stages]]
name = "Fim"
steps = ["echo fim"]
"#;
    let (yes, with) = run(&ci, "com", text, json!({ "E2E": true }));
    let (no, without) = run(&ci, "sem", text, json!({ "E2E": false }));
    assert_eq!((yes, no), (BuildStatus::Succeeded, BuildStatus::Succeeded), "{with:#?} {without:#?}");
    assert!(with.contains(&"e2e".to_owned()) && with.contains(&"fim".to_owned()), "{with:#?}");
    assert!(!without.contains(&"e2e".to_owned()) && without.contains(&"fim".to_owned()), "{without:#?}");
}

#[test]
fn a_parameter_not_given_runs_with_its_default_and_text_reads_as_its_kind() {
    // The job faxina of the oficina simulated only when SIMULAR said so; a build asked with no
    // value ran with the variable empty, and the script took that for "apague" (V-03 of #803).
    let ci = ci();
    let text = format!(
        r#"
[[parameters]]
name = "SIMULAR"
type = "bool"
default = true

[[parameters]]
name = "DIAS"
default = "3"

[[stages]]
name = "T"
steps = ["{say}"]
"#,
        say = os("echo simular=$SIMULAR dias=$DIAS", "echo simular=%SIMULAR% dias=%DIAS%"),
    );
    let (status, log) = run(&ci, "padrao", &text, json!({}));
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    assert!(log.contains(&"simular=true dias=3".to_owned()), "{log:#?}");
    let (status, log) = run(&ci, "texto", &text, json!({ "SIMULAR": "false" }));
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    assert!(log.contains(&"simular=false dias=3".to_owned()), "{log:#?}");
    assert_eq!(ci.build("texto", 1).expect("the build").parameters["SIMULAR"], json!(false));
}

#[test]
fn a_step_that_ends_with_a_code_said_unstable_goes_on_and_leaves_the_build_unstable() {
    // The job faxina of the oficina calls unstable() when its script ends with 3: Jenkins goes
    // yellow, and Raven Pennyworth went red (#947).
    let ci = ci();
    let pipeline = |code: u8| {
        format!(
            r#"
[[stages]]
name = "Faxina"
steps = [{{ sh = "exit {code}", unstable = [3] }}, "echo depois"]
"#
        )
    };
    let (status, log) = run(&ci, "amarelo", &pipeline(3), json!({}));
    assert_eq!(status, BuildStatus::Unstable, "{log:#?}");
    assert!(log.iter().any(|l| l == "depois"), "the next step runs: {log:#?}");
    assert!(log.iter().any(|l| l.contains("o build fica instável")), "{log:#?}");
    let reason = ci.build("amarelo", 1).expect("the build").reason.unwrap_or_default();
    assert!(reason.contains("o comando terminou com o código 3"), "{reason}");

    let (status, log) = run(&ci, "vermelho", &pipeline(4), json!({}));
    assert_eq!(status, BuildStatus::Failed, "another code fails: {log:#?}");
    assert!(!log.iter().any(|l| l == "depois"), "{log:#?}");

    // On the stage, for every sh of it.
    let text = r#"
[[stages]]
name = "Faxina"
unstable = [3]
steps = ["exit 3"]
"#;
    let (status, log) = run(&ci, "estagio", text, json!({}));
    assert_eq!(status, BuildStatus::Unstable, "{log:#?}");

    // A code that is not one is refused with its line.
    let wrong = "[[stages]]\nname = \"F\"\nsteps = [{ sh = \"x\", unstable = [0] }]\n";
    let errors = TomlFormat.read("errado", wrong).expect_err("refused");
    assert!(format!("{errors:?}").contains("não é um código de saída"), "{errors:?}");
}

#[test]
fn a_parameter_of_several_choices_reaches_the_steps_as_a_list_and_refuses_one_not_listed() {
    // The suites of a run: several of a list, from the panel or `--param SUITES=a,b` (#932).
    let ci = ci();
    let text = format!(
        r#"
[[parameters]]
name = "SUITES"
type = "choices"
choices = ["pedidos", "pagamentos", "entrega"]
default = ["pedidos"]

[[stages]]
name = "T"
steps = ["{say}"]
"#,
        say = os("echo suites=$SUITES", "echo suites=%SUITES%"),
    );
    let (status, log) = run(&ci, "padrao", &text, json!({}));
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    assert!(log.contains(&"suites=pedidos".to_owned()), "the default: {log:#?}");
    let (status, log) = run(&ci, "duas", &text, json!({ "SUITES": "pedidos, entrega" }));
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    assert!(log.contains(&"suites=pedidos,entrega".to_owned()), "{log:#?}");
    assert_eq!(ci.build("duas", 1).expect("the build").parameters["SUITES"], json!(["pedidos", "entrega"]));

    ci.save_job(JobSpec::new("errada", "toml", &text).every_request()).expect("saved");
    let refused =
        ci.request_build(BuildRequest::new("errada", "teste").parameter("SUITES", json!("pedidos,frete")));
    assert!(refused.is_err(), "a value not listed is refused before the build: {refused:?}");

    let field = &TomlFormat.read("p", &text).expect("reads").parameters[0];
    assert!(matches!(field.kind, FieldKind::Tags(ref options) if options.len() == 3), "{:?}", field.kind);
}

#[test]
fn parallel_branches_all_run_and_meet_before_the_next_stage() {
    let ci = ci();
    let text = r#"
[[stages]]
name = "Plataformas"
parallel = [
  { name = "linux", steps = ["echo linux"] },
  { name = "web", steps = ["echo web"] },
  { name = "mac", steps = ["echo mac"] },
]

[[stages]]
name = "Depois"
steps = ["echo depois"]
"#;
    let (status, log) = run(&ci, "site", text, json!({}));
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    for word in ["linux", "web", "mac"] {
        assert!(log.contains(&word.to_owned()), "{word} in {log:#?}");
    }
    let after = log.iter().position(|l| l == "depois").expect("after");
    assert!(log.iter().position(|l| l == "mac").expect("mac") < after, "{log:#?}");
    assert_eq!(log.iter().filter(|l| *l == "depois").count(), 1, "the next stage runs once: {log:#?}");
}

/// A step that says it is here and waits for the other to be: it only ends when both run at once.
fn meets(own: &str, other: &str) -> String {
    os(
        &format!(
            "touch {own}; n=0; until [ -f {other} ]; do n=$((n+1)); [ $n -lt 200 ] || exit 1; sleep 0.1; done"
        ),
        &format!(
            "echo x> {own} & for /l %i in (1,1,60) do @(if exist {other} (exit /b 0) else (ping -n 2 127.0.0.1 >nul)) & exit /b 1"
        ),
    )
}

#[test]
fn parallel_branches_run_at_the_same_time_each_with_its_own_log() {
    let ci = ci();
    let text = format!(
        "[[stages]]\nname = \"P\"\nparallel = [\n  {{ name = \"a\", steps = ['{}', \"echo da-a\"] }},\n  {{ name = \"b\", steps = ['{}', \"echo da-b\"] }},\n]\n",
        meets("a.txt", "b.txt"),
        meets("b.txt", "a.txt")
    );
    let (status, log) = run(&ci, "site", &text, json!({}));
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    let lines = ci.build_log("site", 1, 0).expect("log");
    let step_of =
        |text: &str| lines.iter().find(|l| l.text.trim() == text).map(|l| l.step.clone()).unwrap_or_default();
    assert!(!step_of("da-a").is_empty());
    assert_ne!(step_of("da-a"), step_of("da-b"), "{lines:#?}");

    // And two of a second take about one: the best of three, as the machine may be busy.
    let sleep = os("sleep 1", "ping -n 2 127.0.0.1 >nul");
    let text = format!(
        "[[stages]]\nname = \"P\"\nparallel = [\n  {{ name = \"a\", steps = ['{sleep}'] }},\n  {{ name = \"b\", steps = ['{sleep}'] }},\n]\n"
    );
    let best = (0..3)
        .map(|_| {
            let began = std::time::Instant::now();
            assert_eq!(run(&ci, "um-segundo", &text, json!({})).0, BuildStatus::Succeeded);
            began.elapsed()
        })
        .min()
        .expect("three");
    assert!(best < std::time::Duration::from_millis(1500), "{best:?}");
}

#[test]
fn a_branch_that_fails_stops_the_others_unless_fail_fast_is_false() {
    let ci = ci();
    let text = |fail_fast: &str, wait: &str| {
        let wait = os(&format!("sleep {wait}"), &format!("ping -n {wait} 127.0.0.1 >nul"));
        format!(
            "[[stages]]\nname = \"P\"\n{fail_fast}parallel = [\n  {{ name = \"quebra\", steps = [\"exit 3\"] }},\n  {{ name = \"outro\", steps = ['{wait}', \"echo chegou\"] }},\n]\n"
        )
    };
    let began = std::time::Instant::now();
    let (status, log) = run(&ci, "para", &text("", "60"), json!({}));
    assert_eq!(status, BuildStatus::Failed, "{log:#?}");
    assert!(began.elapsed() < std::time::Duration::from_secs(40), "the other was stopped");
    assert!(log.iter().any(|l| l.contains("outro ramo falhou")), "{log:#?}");
    assert!(!log.contains(&"chegou".to_owned()));

    let (status, log) = run(&ci, "deixa", &text("fail_fast = false\n", "2"), json!({}));
    assert_eq!(status, BuildStatus::Failed, "{log:#?}");
    assert!(log.contains(&"chegou".to_owned()), "{log:#?}");

    let wrong = "[[stages]]\nname = \"P\"\nfail_fast = false\nsteps = [\"echo x\"]\n";
    let errors = TomlFormat.read("p", wrong).expect_err("only with parallel");
    assert_eq!((errors[0].line, errors.len()), (Some(3), 1), "{errors:?}");
}

#[test]
fn the_weight_of_a_build_goes_by_its_parameters_and_a_wrong_one_is_refused_on_its_line() {
    let text = r#"
[pipeline]
resources = [
  { when = "params.MODO == 'lint'", cpu = 2 },
  { when = { parameter = "TUDO" }, cpu = 12, memory = "10G" },
  { cpu = 8, memory = "6G" },
]

[[parameters]]
name = "MODO"
type = "choice"
choices = ["lint", "pr"]
default = "pr"

[[parameters]]
name = "TUDO"
type = "bool"

[[stages]]
name = "T"
steps = ["true"]
"#;
    let pipeline = TomlFormat.read("p", text).expect("reads");
    let of = |parameters: Value| Weight::of(&pipeline.resources, &parameters);
    assert_eq!(of(json!({ "MODO": "lint" })), Some(Weight { cpu: 2, memory_bytes: 0 }));
    assert_eq!(of(json!({ "MODO": "pr", "TUDO": true })), Some(Weight { cpu: 12, memory_bytes: 10 << 30 }));
    assert_eq!(of(json!({ "MODO": "pr", "TUDO": false })), Some(Weight { cpu: 8, memory_bytes: 6 << 30 }));

    let stage = "[[stages]]\nname = \"T\"\nsteps = [\"true\"]\n";
    let read = |line: &str| TomlFormat.read("p", &format!("[pipeline]\n{line}\n{stage}"));
    let light = read("weight = 4").expect("only the cores").resources;
    assert_eq!(Weight::of(&light, &json!({})), Some(Weight { cpu: 4, memory_bytes: 0 }));
    for (line, says) in [
        ("resources = { cpu = \"muitos\" }", "pipeline.resources.cpu é um número de núcleos"),
        ("resources = { cpu = 0 }", "de 1 a 1024"),
        ("resources = { memory = \"muita\" }", "é um tamanho"),
        ("resources = { disco = 3 }", "não tem o campo disco"),
        ("resources = { cpu = 2, when = \"cpus > 4\" }", "antes de ele ter uma máquina"),
        ("resources = []", "lista vazia"),
        ("weight = \"8\"", "pipeline.weight é um número de núcleos"),
        ("weight = 2\nresources = { cpu = 2 }", "diga um só"),
    ] {
        let errors = read(line).expect_err(line);
        assert!(errors[0].message.contains(says), "{line}: {errors:?}");
        assert_eq!(errors[0].line, Some(2), "{line}: {errors:?}");
    }
}

#[test]
fn every_step_gets_the_cores_of_its_build_and_what_the_pipeline_sets_wins() {
    let ci = ci();
    let show = os(
        "echo $RPW_NUCLEOS/$CARGO_BUILD_JOBS/$NEXTEST_TEST_THREADS",
        "echo %RPW_NUCLEOS%/%CARGO_BUILD_JOBS%/%NEXTEST_TEST_THREADS%",
    );
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let (weight, half) = (cores.min(2), (cores.min(2) / 2).max(1));
    let stage = format!("[[stages]]\nname = \"T\"\nsteps = ['{show}']\n");
    let (_, log) = run(&ci, "peso", &format!("[pipeline]\nweight = 2\n{stage}"), json!({}));
    assert!(log.contains(&format!("{weight}/{weight}/{weight}")), "{log:#?}");

    let own = format!("[pipeline]\nweight = 2\n[environment]\nCARGO_BUILD_JOBS = \"7\"\n{stage}");
    let (_, log) = run(&ci, "proprio", &own, json!({}));
    assert!(log.contains(&format!("{weight}/7/{weight}")), "{log:#?}");

    // Two branches at once share what the build has; a variable the pipeline set is as it said.
    let both = format!(
        "[pipeline]\nweight = 2\n[environment]\nCARGO_BUILD_JOBS = \"7\"\n[[stages]]\nname = \"P\"\nparallel = [{{ name = \"a\", steps = ['{show}'] }}, {{ name = \"b\", steps = ['{show}'] }}]\n"
    );
    let (_, log) = run(&ci, "ramos", &both, json!({}));
    assert_eq!(log.iter().filter(|l| **l == format!("{half}/7/{half}")).count(), 2, "{log:#?}");

    // One that says nothing is as it was.
    let (_, log) = run(&ci, "nada", &stage, json!({}));
    let said = ["RPW_NUCLEOS", "CARGO_BUILD_JOBS", "NEXTEST_TEST_THREADS"].map(std::env::var);
    if said.iter().all(Result::is_err) {
        let nothing = os("//", "%RPW_NUCLEOS%/%CARGO_BUILD_JOBS%/%NEXTEST_TEST_THREADS%");
        assert!(log.contains(&nothing), "{log:#?}");
    }
}

#[test]
fn retry_tries_a_step_again_until_it_passes() {
    let ci = ci();
    // Fails the first time it runs in the folder, passes the second.
    let script = os(
        "if [ -f marca ]; then echo segunda; else touch marca; echo primeira; exit 1; fi",
        "if exist marca (echo segunda) else (echo x> marca & echo primeira & exit /b 1)",
    );
    let text = format!("[[stages]]\nname = \"T\"\nretry = 2\nsteps = ['{script}']\n");
    let (status, log) = run(&ci, "site", &text, json!({}));
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    assert!(log.contains(&"primeira".to_owned()) && log.contains(&"segunda".to_owned()), "{log:#?}");
}

/// The `keep` of the pipeline keeps that many builds of the job, unless the job says its own
/// (#803, test of the real world: a job with `keep = 3` had kept every build).
#[test]
fn the_keep_of_the_pipeline_keeps_that_many_builds_and_the_job_s_own_number_wins() {
    let ci = ci();
    let pipeline = "[pipeline]\nkeep = 2\n\n[[stages]]\nname = \"a\"\nsteps = [\"echo oi\"]\n";
    for _ in 0..3 {
        assert_eq!(run(&ci, "guarda", pipeline, json!({})).0, BuildStatus::Succeeded);
    }
    let kept: Vec<u64> = ci.builds("guarda").expect("builds").iter().map(|b| b.number).collect();
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert!(!kept.contains(&1), "the oldest goes: {kept:?}");
    ci.save_job(JobSpec::new("seu", "toml", pipeline).every_request().keep_builds(3)).expect("saved");
    for _ in 0..4 {
        let number = ci.request_build(BuildRequest::new("seu", "teste")).expect("asked").number;
        ci.work_until_idle("e1").expect("runs");
        assert_eq!(ci.build("seu", number).expect("build").status, BuildStatus::Succeeded);
    }
    assert_eq!(ci.builds("seu").expect("builds").len(), 3, "the job's own number wins");
}

/// The `description` of the pipeline is what the job is for, and the objective of a build that
/// says none; the job's own description wins over it, and the objective asked wins over both
/// (#1214).
#[test]
fn the_description_of_the_pipeline_is_the_objective_of_a_build_unless_the_job_or_the_request_says() {
    let ci = ci();
    let pipeline =
        "[pipeline]\ndescription = \"Publica o site\"\n\n[[stages]]\nname = \"a\"\nsteps = [\"echo oi\"]\n";
    let spec = JobSpec::new("site", "toml", pipeline).every_request();
    ci.save_job(spec.clone()).expect("saved");
    assert_eq!(ci.job_objective(&spec).as_deref(), Some("Publica o site"));
    let number = ci.request_build(BuildRequest::new("site", "teste")).expect("asked").number;
    assert_eq!(ci.build("site", number).expect("build").objective.as_deref(), Some("Publica o site"));
    let own = spec.description("Publica o site de teste");
    ci.save_job(own.clone()).expect("saved");
    assert_eq!(ci.job_objective(&own).as_deref(), Some("Publica o site de teste"));
    let number = ci.request_build(BuildRequest::new("site", "teste")).expect("asked").number;
    assert_eq!(
        ci.build("site", number).expect("build").objective.as_deref(),
        Some("Publica o site de teste")
    );
    let asked = BuildRequest {
        objective: Some("confere o rodapé".to_owned()),
        ..BuildRequest::new("site", "teste")
    };
    let number = ci.request_build(asked).expect("asked").number;
    assert_eq!(ci.build("site", number).expect("build").objective.as_deref(), Some("confere o rodapé"));
    let long = BuildRequest { objective: Some("x".repeat(201)), ..BuildRequest::new("site", "teste") };
    let refused = ci.request_build(long).expect_err("refused").to_string();
    assert!(refused.contains("201") && refused.contains("200"), "{refused}");
    assert_eq!(ci.builds("site").expect("builds").len(), 3, "no build for the refused one");
    let none = JobSpec::new("sem", "toml", "[[stages]]\nname = \"a\"\nsteps = [\"echo oi\"]\n");
    ci.save_job(none.clone()).expect("saved");
    assert_eq!(ci.job_objective(&none), None);
    ci.work_until_idle("e1").expect("runs");
}

/// What a command leaves in the background goes with the step, and the log names it; a step that
/// says keep_daemons keeps it (#931).
#[cfg(unix)]
#[test]
fn what_a_command_leaves_running_goes_with_its_step_unless_it_keeps_it() {
    let marker = format!("rpw-daemon-{}", std::process::id());
    // In a loop of short sleeps: whoever kills the shell by its marker leaves no long one behind.
    let alive = || {
        std::process::Command::new("pgrep")
            .args(["-f", &marker])
            .output()
            .is_ok_and(|out| !out.stdout.is_empty())
    };
    let ci = Ci::in_memory().expect("a core");
    ci.add_plugin(Arc::new(TomlFormatPlugin));
    ci.add_plugin(Arc::new(ShellPlugin::new()));
    ci.apply_plugins().expect("on");
    let pipeline = format!(
        "[[stages]]\nname = \"Daemon\"\nsteps = ['sh -c \"while sleep 1; do :; done; : {marker}\" & echo deixei']\n"
    );
    ci.save_job(JobSpec::new("daemon", "toml", pipeline)).expect("saved");
    let started = std::time::Instant::now();
    let n = ci.request_build(BuildRequest::new("daemon", "teste")).expect("asked").number;
    ci.work_until_idle("e1").expect("runs");
    let log: Vec<String> = ci.build_log("daemon", n, 0).expect("log").into_iter().map(|l| l.text).collect();
    assert_eq!(ci.build("daemon", n).expect("build").status, BuildStatus::Succeeded, "{log:#?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(30), "the step waited for the daemon");
    assert!(log.iter().any(|l| l.contains("o comando deixou") && l.contains("parados")), "{log:#?}");
    assert!(!alive(), "the daemon outlived the build");

    // Kept: it stays, and the log says so; the test stops it.
    let kept = format!(
        "[[stages]]\nname = \"Fica\"\nsteps = [{{ sh = 'sh -c \"while sleep 1; do :; done; : {marker}\" >/dev/null 2>&1 & echo deixei', keep_daemons = true }}]\n"
    );
    ci.save_job(JobSpec::new("fica", "toml", kept)).expect("saved");
    let n = ci.request_build(BuildRequest::new("fica", "teste")).expect("asked").number;
    ci.work_until_idle("e1").expect("runs");
    let log: Vec<String> = ci.build_log("fica", n, 0).expect("log").into_iter().map(|l| l.text).collect();
    assert!(log.iter().any(|l| l.contains("keep_daemons")), "{log:#?}");
    assert!(alive(), "keep_daemons keeps it");
    let _ = std::process::Command::new("pkill").args(["-f", &marker]).status();
}

/// `keep_daemons` of the pipeline is off unless it says, and is true or false (#964).
#[test]
fn the_pipeline_says_whether_its_daemons_stay() {
    let read = |line: &str| {
        let text = format!("[pipeline]\n{line}\n\n[[stages]]\nname = \"a\"\nsteps = [\"true\"]\n");
        TomlFormat.read("site", &text).map(|pipeline| pipeline.keep_daemons)
    };
    assert_eq!(read("").ok(), Some(false));
    assert_eq!(read("keep_daemons = true").ok(), Some(true));
    assert!(read("keep_daemons = \"sim\"").is_err());
}

/// The settings of the agent of `text`, with its id.
fn agent(text: &str) -> (String, Value) {
    let pipeline =
        TomlFormat.read("site", &format!("{text}\n[[stages]]\nname = \"A\"\nsteps = [\"true\"]\n"));
    let agent = pipeline.expect("reads").agent.expect("an agent");
    (agent.id, agent.settings)
}

/// The errors of `text` with one stage after it.
fn wrong(text: &str) -> Vec<String> {
    TomlFormat
        .read("site", &format!("{text}\n[[stages]]\nname = \"A\"\nsteps = [\"true\"]\n"))
        .expect_err("wrong")
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn the_agent_says_what_the_machine_has_to_have() {
    assert_eq!(
        agent("[pipeline]\nagent = { label = \"linux\" }"),
        ("label".to_owned(), json!({ "label": "linux" }))
    );
    let text = r#"
[pipeline]
agent = { requires = ["os:linux", "tool:cargo"], prefers = ["host:oficina"], pin = true, redistribute = false }
"#;
    let (id, settings) = agent(text);
    assert_eq!(id, "machine");
    assert_eq!(
        settings,
        json!({
            "requires": ["os:linux", "tool:cargo"],
            "prefers": ["host:oficina"],
            "pin": true,
            "redistribute": false,
        })
    );
}

#[test]
fn the_placement_goes_with_the_agent_or_makes_one_that_is_any_machine() {
    let placement = r#"
[placement]
strategy = "local-first"
min_gain = "35%"
min_gain_secs = 90
max_moves = 1
max_wait = "5m"
avoid = ["notebook"]
weights = { memory = 2, warm = 0.5 }
decide = "./scripts/escolhe"
"#;
    let expected = json!({
        "strategy": "local-first",
        "min_gain": 0.35,
        "min_gain_ms": 90_000,
        "max_moves": 1,
        "max_wait_ms": 300_000,
        "avoid": ["notebook"],
        "weights": { "memory": 2.0, "warm": 0.5 },
        "decide": "./scripts/escolhe",
    });
    assert_eq!(agent(placement), ("machine".to_owned(), json!({ "placement": expected })));
    let (id, settings) = agent(&format!("[pipeline]\nagent = {{ label = \"linux\" }}\n{placement}"));
    assert_eq!((id.as_str(), &settings["label"]), ("label", &json!("linux")));
    assert_eq!(settings["placement"], expected);
}

#[test]
fn what_is_wrong_in_where_a_build_runs_is_said_on_its_line() {
    let cases = [
        ("[pipeline]\nagent = {}", "linha 2", "label, docker ou kubernetes"),
        ("[pipeline]\nagent = { label = \"a\", docker = { image = \"b\" } }", "linha 2", "no máximo um"),
        ("[pipeline]\nagent = { docker = { image = \"b\" }, pin = true }", "linha 2", "agent.pin"),
        ("[pipeline]\nagent = { requires = [\"\"] }", "linha 2", "item vazio"),
        ("[placement]\nstrategy = \"mais-rápida\"", "linha 2", "local-first"),
        ("[placement]\n\nmin_gain = \"100%\"", "linha 3", "\"99%\""),
        ("[placement]\nmax_moves = -1", "linha 2", "max_moves"),
        ("[placement]\nmax_wait = \"logo\"", "linha 2", "logo"),
        ("[placement]\nweights = { cpu = 11 }", "linha 2", "de 0 a 10"),
        ("[placement]\npressa = true", "linha 2", "pressa"),
        (
            "[pipeline]\nagent = { docker = { image = \"b\" } }\n[placement]\nmax_moves = 1",
            "linha 3",
            "docker",
        ),
    ];
    for (text, line, what) in cases {
        let said = wrong(text);
        assert!(said.iter().any(|e| e.starts_with(line) && e.contains(what)), "{text}\n{said:#?}");
    }
}

#[test]
fn a_parameter_can_be_the_folder_of_a_checkout() {
    let text = "[[parameters]]\nname = \"PASTA\"\ntype = \"checkout\"\n[[stages]]\nname = \"A\"\nsteps = [\"true\"]\n";
    let pipeline = TomlFormat.read("site", text).expect("reads");
    let folder = pipeline.parameters.iter().find(|p| p.name == "PASTA").expect("PASTA");
    assert!(matches!(folder.kind, FieldKind::Text));
    assert_eq!(folder.editor.as_deref(), Some("checkout"));
}

/// The pipeline `rpw validar` refused and `rpw aplicar` kept (#1267).
#[test]
fn a_parameter_of_a_type_that_does_not_exist_is_refused_on_the_line_of_the_type() {
    assert_eq!(
        wrong("[[parameters]]\nname = \"VERSAO\"\ntype = \"string\""),
        ["linha 3: o tipo string não existe; use bool, text, choice, choices ou checkout"]
    );
}

#[test]
fn a_step_runs_or_not_by_what_its_machine_is() {
    let here = std::env::consts::OS;
    let text = format!(
        r#"
[[parameters]]
name = "E2E"
type = "bool"
default = false

[[stages]]
name = "Passos"
steps = [
  {{ sh = "echo aqui", when = "os == '{here}' && cpus >= 1" }},
  {{ sh = "echo longe", when = "os == 'plan9'" }},
  "echo sempre",
]

[[stages]]
name = "Outra"
when = "machine == 'nenhuma-assim'"
steps = ["echo outra"]

[[stages]]
name = "Pedida"
when = "params.E2E"
steps = ["echo pedida"]

[[stages]]
name = "Fim"
steps = ["echo fim"]
"#
    );
    let ci = ci();
    let (status, log) = run(&ci, "site", &text, json!({}));
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    let said = |log: &[String], what: &str| log.iter().any(|line| line == what);
    assert!(said(&log, "aqui") && said(&log, "sempre") && said(&log, "fim"), "{log:#?}");
    assert!(!said(&log, "longe") && !said(&log, "outra") && !said(&log, "pedida"), "{log:#?}");

    let (status, log) = run(&ci, "site", &text, json!({ "E2E": true }));
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    assert!(said(&log, "pedida") && !said(&log, "outra"), "{log:#?}");
}

#[test]
fn only_a_step_by_its_machine_is_marked_as_one() {
    let text = r#"
[[stages]]
name = "Tudo"
steps = [{ sh = "xcodebuild", when = "os == 'macos'" }, { sh = "npm test", when = "params.E2E" }, "cargo test"]
"#;
    let pipeline = TomlFormat.read("site", text).expect("reads");
    let marked: Vec<&str> = pipeline
        .flow
        .nodes
        .iter()
        .filter(|n| n.parameters.contains_key(rpw_plugin_api::BY_MACHINE_KEY))
        .filter_map(|n| n.parameters["script"].as_str())
        .collect();
    assert_eq!(marked, ["xcodebuild"]);
    let errors = TomlFormat.read("site", &text.replace("os ==", "sistema ==")).expect_err("wrong");
    assert!(errors[0].line.is_some() && errors[0].message.starts_with("when:"), "{errors:?}");
}

/// `waits_device` (#1438): said by a `sh` that waits for a phone or an emulator, and only by one.
#[test]
fn waits_device_goes_to_the_step_and_is_refused_out_of_a_sh() {
    let read = |step: &str| {
        TomlFormat
            .read("site", &format!("[[stages]]\nname = \"a\"\nsteps = [{{ {step}, waits_device = true }}]\n"))
    };
    let pipeline = read("sh = \"./monkey.sh\"").expect("reads");
    assert!(pipeline.flow.nodes.iter().any(|node| node.parameters.get("waits_device") == Some(&json!(true))));
    let errors = read("cargo = \"test\"").expect_err("refused");
    assert_eq!(errors[0].to_string(), "linha 3: waits_device só vale num passo sh");
}

/// `yield` (#1438): the pipeline says it for every step, a stage for its steps, a step for itself;
/// the build is as strict as its strictest step, but for what is exclusive in a stage, which is for
/// that stage alone; and a value that does not exist is refused on its
/// line, with the ones that do.
#[test]
fn yield_is_read_in_the_pipeline_the_stage_and_the_step_and_a_wrong_one_is_refused_on_its_line() {
    use rpw_plugin_api::{ALONE, SHARED, YIELD_KEY, Yield};
    let read = |text: &str| TomlFormat.read("site", text);
    let plain = read("[[stages]]\nname = \"a\"\nsteps = [\"true\"]\n").expect("reads");
    assert_eq!((plain.yield_cpu, plain.yields()), (Yield::Yes, Yield::Yes), "yes when nobody says");
    let firm =
        read("[pipeline]\nyield = \"no\"\n\n[[stages]]\nname = \"a\"\nsteps = [\"true\"]\n").expect("reads");
    assert_eq!((firm.yield_cpu, firm.yields()), (Yield::No, Yield::No));

    let text = r#"[pipeline]
yield = "no"

[[stages]]
name = "Mede"
yield = "exclusive"
steps = ["./mede.sh", { sh = "./resume.sh", yield = "yes" }, { cargo = "test" }]

[[stages]]
name = "Resto"
steps = ["true"]
"#;
    let pipeline = read(text).expect("reads");
    let said: Vec<Option<&str>> = pipeline
        .flow
        .nodes
        .iter()
        .filter(|node| node.parameters.contains_key(STAGE_KEY) && ![ALONE, SHARED].contains(&&*node.kind))
        .map(|node| node.parameters.get(YIELD_KEY).and_then(Value::as_str))
        .collect();
    assert_eq!(said, [Some("exclusive"), Some("yes"), Some("exclusive"), None]);
    assert_eq!(pipeline.yields(), Yield::No, "the rest of the build does what the pipeline says");
    // The stage waits for the machine before its lock and its steps, and shares it again after.
    let kinds = |text: &str| -> Vec<String> {
        read(text).expect("reads").flow.nodes.iter().skip(1).map(|node| node.kind.clone()).collect()
    };
    assert!(pipeline.has_stage_alone() && !firm.has_stage_alone());
    assert_eq!(kinds(text), [ALONE, "sh", "sh", "cargo", SHARED, "sh"]);
    let step = "[[stages]]\nname = \"a\"\nlock = \"x\"\nsteps = [\"true\", { sh = \"true\", yield = \"exclusive\" }]\n";
    assert_eq!(kinds(step), [ALONE, "lock", "sh", "sh", "unlock", SHARED], "one step is enough");
    let branch = "[[stages]]\nname = \"a\"\nparallel = [{ name = \"b\", steps = [{ sh = \"true\", yield = \"exclusive\" }] }, { name = \"c\", steps = [\"true\"] }]\n";
    assert!(read(branch).expect("reads").has_stage_alone());
    // The whole pipeline: from its first step to its last, with nothing to wait for on the way.
    let whole = read(&format!("[pipeline]\nyield = \"exclusive\"\n\n{step}")).expect("reads");
    assert_eq!((whole.yields(), whole.has_stage_alone()), (Yield::Exclusive, false));

    let wrong = r#"[pipeline]
yield = "talvez"

[[stages]]
name = "a"
yield = true
steps = [{ sh = "true", yield = "sim" }]
"#;
    let errors = read(wrong).expect_err("wrong");
    let said: Vec<String> = errors.iter().map(ToString::to_string).collect();
    assert_eq!(
        said,
        [
            "linha 2: yield = \"talvez\" não existe; use \"yes\", \"no\", \"exclusive\"",
            "linha 6: yield tem que ser um texto: \"yes\", \"no\", \"exclusive\"",
            "linha 7: yield = \"sim\" não existe; use \"yes\", \"no\", \"exclusive\"",
        ]
    );
    let schema = rpw_plugin_format_toml::schema();
    for place in ["/properties/pipeline", "/properties/stages/items"] {
        let values = schema.pointer(&format!("{place}/properties/yield/enum"));
        assert_eq!(values, Some(&json!(["yes", "no", "exclusive"])), "{place}");
    }
}
