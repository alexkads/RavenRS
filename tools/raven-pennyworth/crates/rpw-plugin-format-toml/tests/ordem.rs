//! The order of the stages (`needs`, `when.result`) and what a step says of itself (`env`, `dir`,
//! `shell`, `expand`, the variables it gives to the next ones) (#1250), run for real in the core.
//! Scripts are said for `sh` and for `cmd`, so the tests run on Linux, macOS and Windows.
#![allow(clippy::expect_used, reason = "tests fail loudly")]

use std::sync::Arc;

use rpw_core::{Ci, JobSpec};
use rpw_plugin_api::{BuildRequest, BuildStatus, PipelineFormat};
use rpw_plugin_format_toml::{SHELLS, TomlFormat, TomlFormatPlugin};
use rpw_plugin_shell::ShellPlugin;
use serde_json::json;

fn ci() -> Ci {
    let ci = Ci::in_memory().expect("a core");
    ci.add_plugin(Arc::new(TomlFormatPlugin));
    ci.add_plugin(Arc::new(ShellPlugin::new()));
    ci.apply_plugins().expect("on");
    ci
}

/// Runs a build of `pipeline` as the job `job`; its status and log.
fn run(job: &str, pipeline: &str) -> (BuildStatus, Vec<String>) {
    let ci = ci();
    ci.save_job(JobSpec::new(job, "toml", pipeline).every_request()).expect("saved");
    let number = ci.request_build(BuildRequest::new(job, "teste")).expect("asked").number;
    ci.work_until_idle("e1").expect("runs");
    let log = ci.build_log(job, number, 0).expect("log");
    let log = log.into_iter().map(|l| l.text.trim().to_owned()).collect();
    (ci.build(job, number).expect("build").status, log)
}

/// The lines of `log` that are one of `words`, in order.
fn said<'a>(log: &'a [String], words: &[&str]) -> Vec<&'a str> {
    log.iter().map(String::as_str).filter(|line| words.contains(line)).collect()
}

fn errors(pipeline: &str) -> Vec<String> {
    TomlFormat.read("site", pipeline).expect_err("wrong").iter().map(ToString::to_string).collect()
}

/// Writes a line of command, as `sh` and as `cmd` read it.
fn command(line: &str) -> String {
    if cfg!(windows) { format!("echo {line}") } else { format!("echo \"{line}\"") }
}

/// Writes the variable `name` after `before`.
fn show(before: &str, name: &str) -> String {
    if cfg!(windows) { format!("echo {before}%{name}%") } else { format!("echo {before}${name}") }
}

#[test]
fn the_shells_the_reader_takes_are_the_ones_the_step_knows() {
    assert_eq!(SHELLS, rpw_plugin_shell::SHELLS);
}

#[test]
fn a_stage_runs_after_the_ones_it_needs_wherever_the_file_has_it() {
    let (status, log) = run(
        "site",
        r#"
[[stages]]
name = "Pacote"
needs = ["Testes", "Documentos"]
steps = ["echo pacote"]

[[stages]]
name = "Build"
needs = []
steps = ["echo build"]

[[stages]]
name = "Documentos"
needs = "Build"
steps = ["echo documentos"]

[[stages]]
name = "Testes"
needs = ["Build"]
steps = ["echo testes"]
"#,
    );
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    let order = said(&log, &["build", "documentos", "testes", "pacote"]);
    assert_eq!(order, ["build", "documentos", "testes", "pacote"], "{log:#?}");
}

#[test]
fn what_does_not_need_the_stage_that_failed_goes_on_and_the_build_ends_failed() {
    let (status, log) = run(
        "site",
        r#"
[[stages]]
name = "Build"
steps = ["echo build"]

[[stages]]
name = "Testes"
needs = ["Build"]
steps = ["exit 3", "echo depois-do-erro"]

[[stages]]
name = "Documentos"
needs = ["Build"]
steps = ["echo documentos"]

[[stages]]
name = "Pacote"
needs = ["Testes", "Documentos"]
steps = ["echo pacote"]

[[stages]]
name = "Aviso"
when = { result = "failure" }
steps = ["echo aviso"]

[[stages]]
name = "Publica"
needs = ["Aviso"]
steps = ["echo publica"]

[[stages]]
name = "Limpa"
when = { result = "always" }
steps = ["echo limpa"]
"#,
    );
    assert_eq!(status, BuildStatus::Failed, "{log:#?}");
    let words = ["build", "depois-do-erro", "documentos", "pacote", "aviso", "publica", "limpa"];
    assert_eq!(said(&log, &words), ["build", "documentos", "aviso", "limpa"], "{log:#?}");
    for stage in ["Pacote", "Publica"] {
        let why = format!("o estágio {stage} não roda: algo antes dele falhou");
        assert!(log.contains(&why), "{stage}: {log:#?}");
    }
}

#[test]
fn a_stage_for_failures_does_not_run_when_nothing_failed_and_the_next_one_does() {
    let (status, log) = run(
        "site",
        r#"
[[stages]]
name = "Build"
steps = ["echo build"]

[[stages]]
name = "Aviso"
when = { result = "failure" }
steps = ["echo aviso"]

[[stages]]
name = "Publica"
steps = ["echo publica"]
"#,
    );
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    assert_eq!(said(&log, &["build", "aviso", "publica"]), ["build", "publica"], "{log:#?}");
    assert!(log.contains(&"o estágio Aviso não roda: nada antes dele falhou".to_owned()), "{log:#?}");
}

#[test]
fn a_stage_left_out_by_its_branch_or_by_a_parameter_is_no_failure() {
    let (status, log) = run(
        "site/PR-3",
        r#"
[[parameters]]
name = "E2E"
type = "bool"
default = false

[[stages]]
name = "Build"
steps = ["echo build"]

[[stages]]
name = "Da main"
needs = ["Build"]
when = { branch = "main" }
steps = ["echo da-main"]

[[stages]]
name = "Ponta a ponta"
needs = ["Build"]
when = { parameter = "E2E" }
steps = ["echo e2e"]

[[stages]]
name = "Fim"
needs = ["Da main", "Ponta a ponta"]
steps = ["echo fim"]
"#,
    );
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    assert_eq!(said(&log, &["build", "da-main", "e2e", "fim"]), ["build", "fim"], "{log:#?}");
}

#[test]
fn the_steps_after_a_failure_run_by_what_their_when_says() {
    let pipeline = |first: &str| {
        format!(
            r#"
[[stages]]
name = "Testes"
steps = [
  "{first}",
  "echo segundo",
  {{ sh = "echo sempre", when = {{ result = "always" }} }},
  {{ sh = "echo so-se-falhou", when = {{ result = "failure" }} }},
  "echo ultimo",
]
"#
        )
    };
    let words = ["segundo", "sempre", "so-se-falhou", "ultimo"];
    let (status, log) = run("site", &pipeline("exit 3"));
    assert_eq!(status, BuildStatus::Failed, "{log:#?}");
    assert_eq!(said(&log, &words), ["sempre", "so-se-falhou"], "{log:#?}");
    let (status, log) = run("site", &pipeline("echo primeiro"));
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    assert_eq!(said(&log, &words), ["segundo", "sempre", "ultimo"], "{log:#?}");
}

#[test]
fn a_step_that_always_runs_and_fails_fails_the_build_and_what_comes_after_it() {
    let (status, log) = run(
        "site",
        r#"
[[stages]]
name = "Testes"
steps = [
  "echo primeiro",
  { sh = "exit 4", when = { result = "always" } },
  "echo depois",
  { sh = "echo falhou", when = { result = "failure" } },
]
"#,
    );
    assert_eq!(status, BuildStatus::Failed, "{log:#?}");
    assert_eq!(said(&log, &["primeiro", "depois", "falhou"]), ["primeiro", "falhou"], "{log:#?}");
}

#[test]
fn a_branch_of_a_stage_that_fails_lets_the_other_end() {
    let (status, log) = run(
        "site",
        r#"
[[stages]]
name = "Testes"
parallel = [
  { name = "linux", steps = ["exit 3", "echo linux"] },
  { name = "web", steps = ["echo web"] },
]

[[stages]]
name = "Aviso"
when = { result = "failure" }
steps = ["echo aviso"]
"#,
    );
    assert_eq!(status, BuildStatus::Failed, "{log:#?}");
    assert_eq!(said(&log, &["linux", "web", "aviso"]), ["web", "aviso"], "{log:#?}");
}

#[test]
fn post_sees_a_build_that_went_on_after_a_failure_as_failed() {
    let (status, log) = run(
        "site",
        r#"
[[stages]]
name = "Testes"
steps = ["exit 3"]

[[stages]]
name = "Limpa"
when = { result = "always" }
steps = ["echo limpa"]

[post]
success = ["echo deu-certo"]
failure = ["echo deu-errado"]
"#,
    );
    assert_eq!(status, BuildStatus::Failed, "{log:#?}");
    assert_eq!(said(&log, &["limpa", "deu-certo", "deu-errado"]), ["limpa", "deu-errado"], "{log:#?}");
}

#[test]
fn a_file_that_says_no_order_makes_the_flow_it_always_did() {
    let text = r#"
[[stages]]
name = "Build"
env = { A = "1" }
steps = ["echo a", { sh = "echo b", when = { branch = "main" }, dir = "site" }]

[[stages]]
name = "Testes"
when = { parameter = "E2E" }
parallel = [{ name = "x", steps = ["echo x"] }, { name = "y", steps = ["echo y"] }]
"#;
    let flow = TomlFormat.read("site", text).expect("reads").flow;
    let ids: Vec<&str> = flow.nodes.iter().map(|node| node.id.as_str()).collect();
    assert!(!ids.iter().any(|id| id.starts_with("porta-") || id.starts_with("separa-")), "{ids:?}");
    assert!(ids.contains(&"quando-2") && ids.iter().any(|id| id.starts_with("junta-")), "{ids:?}");
    assert!(!flow.connections.iter().any(|c| c.from.port == "error"), "{:?}", flow.connections);
}

/// `only_needs`: what failed before the stages it needs does not count, and one of them has to have
/// run; the stages after it still know that something failed.
#[test]
fn a_stage_that_looks_only_at_what_it_needs_runs_by_what_they_did_themselves() {
    let text = |first: &str, install: &str| {
        format!(
            r#"
[[stages]]
name = "Build"
steps = ["{first}"]

[[stages]]
name = "Instala"
when = {{ result = "always" }}
steps = ["{install}"]

[[stages]]
name = "Confere"
needs = ["Instala"]
when = {{ only_needs = true }}
steps = ["echo confere"]

[[stages]]
name = "Testa"
needs = ["Build"]
steps = ["echo testa"]

[[stages]]
name = "Junta"
needs = ["Testa"]
when = {{ result = "always", only_needs = true }}
steps = ["echo junta"]

[[stages]]
name = "Reclama"
needs = ["Instala"]
when = {{ result = "failure", only_needs = true }}
steps = ["echo reclama"]

[[stages]]
name = "Publica"
needs = ["Confere"]
steps = ["echo publica"]
"#
        )
    };
    let words = ["confere", "testa", "junta", "reclama", "publica"];
    let (status, log) = run("site", &text("echo build", "echo instala"));
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    assert_eq!(said(&log, &words), ["confere", "testa", "junta", "publica"], "{log:#?}");

    let (status, log) = run("site", &text("exit 1", "echo instala"));
    assert_eq!(status, BuildStatus::Failed, "{log:#?}");
    assert_eq!(said(&log, &words), ["confere"], "{log:#?}");
    for why in [
        "o estágio Junta não roda: nada do que ele espera rodou",
        "o estágio Reclama não roda: nada antes dele falhou",
        "o estágio Publica não roda: algo antes dele falhou",
    ] {
        assert!(log.iter().any(|line| line == why), "{why}: {log:#?}");
    }

    let (status, log) = run("site", &text("echo build", "exit 1"));
    assert_eq!(status, BuildStatus::Failed, "{log:#?}");
    assert_eq!(said(&log, &words), ["testa", "junta", "reclama"], "{log:#?}");
}

#[test]
fn a_stage_left_out_by_its_branch_did_not_run_for_the_one_that_looks_only_at_it() {
    let text = r#"
[[stages]]
name = "Build"
steps = ["echo build"]

[[stages]]
name = "Da main"
when = { branch = "main" }
steps = ["echo da-main"]

[[stages]]
name = "Limpa"
when = { result = "always", only_needs = true }
steps = ["echo limpa"]
"#;
    let (status, log) = run("site/main", text);
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    assert_eq!(said(&log, &["da-main", "limpa"]), ["da-main", "limpa"], "{log:#?}");
    let (status, log) = run("site/PR-3", text);
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    assert_eq!(said(&log, &["da-main", "limpa"]), [""; 0], "{log:#?}");
}

#[test]
fn what_is_wrong_in_the_order_is_said_with_its_line() {
    let unknown = errors(
        "[[stages]]\nname = \"Build\"\nsteps = [\"x\"]\n\n[[stages]]\nname = \"T\"\nneeds = [\"Buidl\"]\nsteps = [\"x\"]\n",
    );
    assert_eq!(unknown, ["linha 7: needs: não há o estágio Buidl; os estágios são: Build, T"]);

    let circle = errors(
        "[[stages]]\nname = \"A\"\nneeds = [\"C\"]\nsteps = [\"x\"]\n\n[[stages]]\nname = \"B\"\nneeds = [\"A\"]\nsteps = [\"x\"]\n\n[[stages]]\nname = \"C\"\nneeds = [\"B\"]\nsteps = [\"x\"]\n",
    );
    assert_eq!(circle, ["linha 3: needs dá uma volta: A → C → B → A"]);

    let itself = errors("[[stages]]\nname = \"A\"\nneeds = [\"A\"]\nsteps = [\"x\"]\n");
    assert_eq!(itself, ["linha 3: needs: o estágio A precisa de si mesmo"]);

    let first = errors("[[stages]]\nname = \"A\"\nwhen = { result = \"always\" }\nsteps = [\"x\"]\n");
    assert!(first.len() == 1 && first[0].starts_with("linha 3: when.result só vale"), "{first:#?}");

    let alone = errors("[[stages]]\nname = \"A\"\nwhen = { only_needs = true }\nsteps = [\"x\"]\n");
    assert!(alone.len() == 1 && alone[0].starts_with("linha 3: when.only_needs só vale"), "{alone:#?}");

    let other = errors(
        "[[stages]]\nname = \"A\"\nsteps = [\"x\"]\n\n[[stages]]\nname = \"B\"\nwhen = { result = \"talvez\" }\nsteps = [\"x\"]\n",
    );
    assert!(
        other.len() == 1 && other[0].contains("linha 7") && other[0].contains("success, failure ou always"),
        "{other:#?}"
    );

    let post = errors(
        "[[stages]]\nname = \"A\"\nsteps = [\"x\"]\n\n[post]\nalways = [{ sh = \"y\", when = { result = \"failure\" } }]\n",
    );
    assert!(post.len() == 1 && post[0].contains("linha 6") && post[0].contains("post.failure"), "{post:#?}");

    let never =
        errors("[[stages]]\nname = \"A\"\nsteps = [{ sh = \"y\", when = { result = \"failure\" } }]\n");
    assert!(
        never.len() == 1 && never[0].contains("linha 3") && never[0].contains("nunca roda"),
        "{never:#?}"
    );
}

#[test]
fn what_a_step_cannot_take_is_said_with_its_line() {
    let wrong = errors(
        r#"[[stages]]
name = "A"
steps = [
  { cargo = "test", dir = "site" },
  { cargo = "test", expand = true },
  { cargo = "test", shell = "bash" },
  { sh = "x", shell = "fish" },
  { sh = "x", env = { "A-B" = "1" } },
  { sh = "x", when = { parameter = "E2E" } },
]

[[stages]]
name = "B"
container = { image = "alpine" }
steps = [{ sh = "x", shell = "pwsh" }]
"#,
    );
    let expected = [
        ("linha 4:", "dir só vale"),
        ("linha 5:", "expand só vale"),
        ("linha 6:", "shell só vale num passo sh"),
        ("linha 7:", "o shell fish não existe; use sh, bash, pwsh, powershell, cmd"),
        ("linha 8:", "não é nome de variável"),
        ("linha 9:", "parameter"),
        ("linha 15:", "shell é sh ou bash"),
    ];
    assert_eq!(wrong.len(), expected.len(), "{wrong:#?}");
    for ((line, what), error) in expected.iter().zip(&wrong) {
        assert!(error.starts_with(line) && error.contains(what), "{what}: {error}");
    }
}

#[test]
fn a_command_gives_a_variable_to_the_next_steps_of_its_stage_and_to_no_other() {
    let text = format!(
        r#"
[environment]
APP_VERSAO = "antiga"

[[stages]]
name = "Versão"
steps = [
  '{}',
  '{}',
  {{ sh = 'echo trocado=$(app.versao)', expand = true }},
]

[[stages]]
name = "Outro"
steps = ['{}']
"#,
        command("##vso[task.setvariable variable=app.versao]1.2.3"),
        show("lido=", "APP_VERSAO"),
        show("outro=", "APP_VERSAO"),
    );
    let (status, log) = run("site", &text);
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    let words = ["lido=1.2.3", "trocado=1.2.3", "outro=antiga"];
    assert_eq!(said(&log, &words), words, "{log:#?}");
    assert!(log.iter().any(|l| l.contains("variável app.versao = 1.2.3 guardada")), "{log:#?}");
}

#[test]
fn a_secret_variable_works_and_never_is_in_the_log() {
    let text = format!(
        "[[stages]]\nname = \"A\"\nsteps = ['{}', '{}', {{ sh = 'echo trocada=$(senha)', expand = true }}]\n",
        command("##vso[task.setvariable variable=senha;issecret=true]abre-te"),
        show("lida=", "SENHA"),
    );
    let (status, log) = run("site", &text);
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    assert_eq!(said(&log, &["lida=****", "trocada=****"]), ["lida=****", "trocada=****"], "{log:#?}");
    assert!(!log.iter().any(|line| line.contains("abre-te")), "{log:#?}");
}

#[test]
fn the_variables_of_a_step_win_over_the_ones_of_its_stage_and_of_the_build() {
    let text = format!(
        r#"
[environment]
A = "build"
B = "build"
C = "build"

[[stages]]
name = "Um"
env = {{ B = "estagio", C = "estagio" }}
steps = [
  {{ sh = '{0}', env = {{ C = "passo" }} }},
  '{1}',
]

[[stages]]
name = "Dois"
steps = ['{2}']
"#,
        if cfg!(windows) { "echo um %A% %B% %C%" } else { "echo um $A $B $C" },
        if cfg!(windows) { "echo dois %A% %B% %C%" } else { "echo dois $A $B $C" },
        if cfg!(windows) { "echo tres %A% %B% %C%" } else { "echo tres $A $B $C" },
    );
    let (status, log) = run("site", &text);
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    let words = ["um build estagio passo", "dois build estagio estagio", "tres build build build"];
    assert_eq!(said(&log, &words), words, "{log:#?}");
}

#[test]
fn a_step_runs_in_its_folder_which_has_to_be_in_the_build_s() {
    let make = if cfg!(windows) {
        "mkdir site & echo oi> site\\marca"
    } else {
        "mkdir site && echo oi > site/marca"
    };
    let see = if cfg!(windows) { "type marca" } else { "cat marca" };
    let text = format!("[[stages]]\nname = \"A\"\nsteps = ['{make}', {{ sh = '{see}', dir = \"site\" }}]\n");
    let (status, log) = run("site", &text);
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    assert!(log.contains(&"oi".to_owned()), "{log:#?}");
    for folder in ["../..", "nao-existe"] {
        let text =
            format!("[[stages]]\nname = \"A\"\nsteps = [{{ sh = 'echo rodou', dir = \"{folder}\" }}]\n");
        let (status, log) = run("site", &text);
        assert_eq!(status, BuildStatus::Failed, "{folder}: {log:#?}");
        assert!(!log.contains(&"rodou".to_owned()), "{folder}: {log:#?}");
    }
}

#[test]
fn unstable_with_any_code_lets_the_next_step_run() {
    let text = "[[stages]]\nname = \"A\"\nsteps = [{ sh = \"exit 7\", unstable = true }, \"echo segue\"]\n";
    let (status, log) = run("site", text);
    assert_eq!(status, BuildStatus::Unstable, "{log:#?}");
    assert!(log.contains(&"segue".to_owned()), "{log:#?}");
    let pipeline = TomlFormat
        .read(
            "site",
            "[[stages]]\nname = \"A\"\nunstable = true\nsteps = [{ sh = \"x\", unstable = false }, \"y\"]\n",
        )
        .expect("reads");
    let unstable: Vec<_> =
        pipeline.flow.nodes.iter().filter(|n| n.kind == "sh").map(|n| n.parameters.get("unstable")).collect();
    assert_eq!(unstable, [None, Some(&json!(true))]);
}

/// `bash` is on Linux and macOS; what it reads that `sh` may not, an array.
#[cfg(unix)]
#[test]
fn a_step_is_read_by_the_shell_it_asks_for() {
    let text = "[[stages]]\nname = \"A\"\nsteps = [{ sh = 'lista=(a b c); echo \"tem ${#lista[@]}\"', shell = \"bash\" }, { sh = \"echo x; false; echo nunca\", shell = \"bash\" }]\n";
    let (status, log) = run("site", text);
    assert_eq!(status, BuildStatus::Failed, "{log:#?}");
    assert!(log.contains(&"tem 3".to_owned()) && !log.contains(&"nunca".to_owned()), "{log:#?}");
}

#[cfg(unix)]
#[test]
fn what_is_no_variable_stays_for_the_shell() {
    let text = "[environment]\nNOME = \"site\"\n[[stages]]\nname = \"A\"\nsteps = [{ sh = 'echo $(nome)-$(printf feito)-$(echo $(NOME))', expand = true }]\n";
    let (status, log) = run("site", text);
    assert_eq!(status, BuildStatus::Succeeded, "{log:#?}");
    assert!(log.contains(&"site-feito-site".to_owned()), "{log:#?}");
}
