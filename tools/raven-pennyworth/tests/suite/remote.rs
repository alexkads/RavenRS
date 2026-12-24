//! The commands that speak to a server (#882), run on the binary against `rpw servir` on a free
//! port: a build asked with a parameter and followed to its end, one that fails, its status, the
//! summary, its log followed, the evidence downloaded, and what each says when the token is missing
//! or the server is not there.

use std::path::Path;
use std::process::Output;

use rpw_core::{Ci, JobSpec};
use serde_json::{Value, json};

use crate::server::{Running, create_user, get, raven, start_with, token};

/// `demo` passes and leaves `relatorio.txt`; `quebra` fails. Both take requests by the API.
fn jobs(dir: &Path) {
    let ci = Ci::open(dir).expect("a core");
    let settings = json!({ "triggers": [{ "id": "api" }] });
    let demo = "artifacts = [\"*.txt\"]\n\n[[parameters]]\nname = \"ALVO\"\ntype = \"text\"\ndefault = \"\"\n\n[[stages]]\nname = \"Gera\"\nsteps = [\"echo relatorio> relatorio.txt\", \"echo feito\"]\n";
    ci.save_job(JobSpec::new("apps/demo", "toml", demo).settings(settings.clone())).expect("demo");
    let quebra = "[[stages]]\nname = \"Quebra\"\nsteps = [\"exit 1\"]\n";
    ci.save_job(JobSpec::new("quebra", "toml", quebra).settings(settings.clone())).expect("quebra");
    let amarelo = "[[stages]]\nname = \"Avisa\"\nsteps = [{ sh = \"exit 3\", unstable = [3] }]\n";
    ci.save_job(JobSpec::new("amarelo", "toml", amarelo).settings(settings)).expect("amarelo");
}

pub(crate) fn remote(running: &Running, token: Option<&str>, args: &[&str]) -> Output {
    let mut command = raven(&running.dir);
    command.args(args).args(["--servidor", &format!("http://{}", running.address)]);
    command.env_remove("RPW_SERVIDOR").stdin(std::process::Stdio::null());
    match token {
        Some(token) => command.env("RPW_TOKEN", token),
        None => command.env_remove("RPW_TOKEN"),
    };
    command.output().expect("runs")
}

pub(crate) fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_build_is_asked_followed_read_summed_up_and_its_evidence_taken() {
    let running = start_with("remoto", jobs);
    let key = token(&running, "ana");

    let ran = remote(&running, Some(&key), &["rodar", "apps/demo", "--param", "ALVO=x", "--esperar"]);
    let text = said(&ran);
    assert_eq!(ran.status.code(), Some(0), "{text}");
    assert!(text.contains("feito") && text.contains("apps/demo #1: passou"), "{text}");

    let broke = remote(&running, Some(&key), &["rodar", "quebra", "--esperar"]);
    assert_eq!(broke.status.code(), Some(1), "a build that fails ends with 1: {}", said(&broke));

    let status = remote(&running, Some(&key), &["status", "apps/demo", "--format", "json"]);
    let build: Value = serde_json::from_slice(&status.stdout).expect("json");
    assert_eq!(build["build"]["status"], "succeeded");
    assert_eq!(build["build"]["parameters"]["ALVO"], "x");
    assert!(said(&remote(&running, Some(&key), &["status", "quebra", "1"])).contains("quebra #1: falhou"));

    let summary = said(&remote(&running, Some(&key), &["resumo"]));
    assert!(summary.contains("apps/demo") && summary.contains("passou"), "{summary}");
    assert!(summary.contains("quebra") && summary.contains("falhou"), "{summary}");
    assert!(summary.contains("na fila: 0"), "{summary}");

    let followed = remote(&running, Some(&key), &["log", "apps/demo", "1", "--seguir", "--format", "json"]);
    let lines: Vec<Value> =
        said(&followed).lines().map(|line| serde_json::from_str(line).expect("a line of json")).collect();
    assert!(lines.iter().any(|line| line["text"] == "feito"), "{lines:?}");

    let folder = running.dir.join("evidencia");
    let taken = remote(&running, Some(&key), &["evidencia", "apps/demo", "1", &folder.display().to_string()]);
    assert_eq!(taken.status.code(), Some(0), "{}", said(&taken));
    let report = std::fs::read_to_string(folder.join("relatorio.txt")).expect("the artifact");
    assert_eq!(report.trim(), "relatorio");
    assert!(std::fs::read_to_string(folder.join("log.txt")).expect("the log").contains("feito"));
}

#[test]
fn the_machines_and_where_a_build_ran_are_said_in_the_terminal_and_in_json() {
    let running = start_with("remoto-maquinas", jobs);
    let key = token(&running, "ana");
    let ran = said(&remote(&running, Some(&key), &["rodar", "apps/demo", "--esperar"]));
    assert!(ran.contains("máquina: "), "{ran}");
    let status = said(&remote(&running, Some(&key), &["status", "apps/demo", "1"]));
    assert!(status.contains("máquina:     "), "{status}");
    let log = said(&remote(&running, Some(&key), &["log", "apps/demo", "1"]));
    assert!(log.starts_with("máquina: "), "{log}");

    let listed = remote(&running, Some(&key), &["machines"]);
    let text = said(&listed);
    assert_eq!(listed.status.code(), Some(0), "{text}");
    assert!(text.starts_with("MÁQUINA") && text.contains("(este servidor)"), "{text}");
    assert!(text.contains("EXECUTORES") && text.contains(" livres"), "{text}");

    // The same answer by the option, by the format and by the route, but for what is measured anew.
    let names = |machines: &Value| -> Vec<(Value, Value, Value)> {
        let machines = machines.as_array().expect("a list").iter();
        machines.map(|m| (m["name"].clone(), m["kind"].clone(), m["executors"].clone())).collect()
    };
    let (_, route) = get(&running, "/api/ci/machines", Some(&key));
    for asked in [&["machines", "--json"][..], &["machines", "--format", "json"]] {
        let answer: Value =
            serde_json::from_slice(&remote(&running, Some(&key), asked).stdout).expect("json");
        assert_eq!(names(&answer), names(&route));
    }

    let none = remote(&running, Some(&key), &["machines", "check"]);
    assert_eq!(none.status.code(), Some(0), "{}", said(&none));
    assert!(said(&none).contains("nenhum modelo de agente"), "{}", said(&none));
    assert_eq!(remote(&running, Some(&key), &["machines", "conferir"]).status.code(), Some(2));
    create_user(&running.dir, "caio", "Leitores");
    let reader = token(&running, "caio");
    assert_eq!(remote(&running, Some(&reader), &["machines"]).status.code(), Some(0));
    assert_eq!(remote(&running, Some(&reader), &["machines", "check"]).status.code(), Some(4));
}

/// A machine stopped from the terminal (#1217): the words of the pause in the list and in what waits,
/// a pause with no end refused, and only for administrators.
#[test]
fn a_machine_is_paused_and_resumed_from_the_terminal() {
    let running = start_with("remoto-pausa", jobs);
    let key = token(&running, "ana");
    let (_, machines) = get(&running, "/api/ci/machines", Some(&key));
    let own = machines[0]["name"].as_str().expect("a name").to_owned();
    let on = |words: &[&str]| remote(&running, Some(&key), &[&["machines"], words].concat());

    let no_end = on(&["pause", &own, "--reason", "atualizando"]);
    assert_ne!(no_end.status.code(), Some(0));
    assert!(said(&no_end).contains("use Desligar"), "{}", said(&no_end));
    assert_eq!(on(&["pause", &own, "--for", "logo"]).status.code(), Some(2));
    let paused = on(&["pause", &own, "--for", "30m", "--reason", "atualizando"]);
    assert_eq!(paused.status.code(), Some(0), "{}", said(&paused));
    assert!(said(&paused).contains("pausada até ") && said(&paused).contains("(atualizando, ana)"));
    assert!(said(&on(&[])).contains("pausada até "), "{}", said(&on(&[])));

    let asked = remote(&running, Some(&key), &["rodar", "apps/demo"]);
    assert_eq!(asked.status.code(), Some(0), "{}", said(&asked));
    let status = said(&remote(&running, Some(&key), &["status", "apps/demo", "1"]));
    assert!(status.contains(&format!("a máquina {own} está pausada até ")), "{status}");

    create_user(&running.dir, "caio", "Executores");
    let caio = token(&running, "caio");
    let refused = remote(&running, Some(&caio), &["machines", "resume", &own]);
    assert_eq!(refused.status.code(), Some(4), "{}", said(&refused));
    assert!(said(&on(&["resume", &own])).contains(&format!("{own}: ativa")));
}

#[test]
fn no_token_and_no_server_say_what_to_do() {
    let running = start_with("remoto-sem", jobs);
    let refused = remote(&running, None, &["resumo"]);
    assert_eq!(refused.status.code(), Some(4), "no key: no permission");
    assert!(said(&refused).contains("RPW_TOKEN"), "{}", said(&refused));
    let nowhere = raven(&running.dir)
        .args(["status", "apps/demo", "--servidor", "http://127.0.0.1:9"])
        .output()
        .expect("runs");
    assert_eq!(nowhere.status.code(), Some(3), "no server");
    assert!(said(&nowhere).contains("http://127.0.0.1:9"), "{}", said(&nowhere));
    // With --format json the refusal is JSON, with its code, for a program or a session of AI.
    let as_json = raven(&running.dir)
        .args(["status", "apps/demo", "--format", "json", "--servidor", "http://127.0.0.1:9"])
        .output()
        .expect("runs");
    let error: Value = serde_json::from_slice(&as_json.stdout).expect("json");
    assert_eq!(error["codigo"], "sem_servidor");
    assert_eq!(error["saida"], 3);
    let key = token(&running, "ana");
    let missing = remote(&running, Some(&key), &["status", "nao/existe", "--format", "json"]);
    assert_eq!(missing.status.code(), Some(5), "{}", said(&missing));
    let error: Value = serde_json::from_slice(&missing.stdout).expect("json");
    assert_eq!(error["codigo"], "recusado");
    let wrong = raven(&running.dir).args(["rodar"]).output().expect("runs");
    assert_eq!(wrong.status.code(), Some(2), "a command with its words missing shows the usage");
}

/// `credencial` with `--servidor` keeps the vault of the server, not of this machine (#922): the
/// fields go on the standard input, the list comes back with no value, and a key of someone who is
/// not an administrator is refused.
#[test]
fn a_credential_is_made_listed_and_revoked_on_the_server() {
    use std::io::Write as _;
    let running = start_with("remoto-credencial", jobs);
    let key = token(&running, "ana");
    let make = |fields: &str| {
        let mut command = raven(&running.dir);
        command
            .args(["credencial", "criar", "npm-feed", "--tipo", "token", "--descricao", "feed privado"])
            .args(["--servidor", &format!("http://{}", running.address)])
            .env("RPW_TOKEN", &key)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped());
        let mut child = command.spawn().expect("runs");
        child.stdin.take().expect("stdin").write_all(fields.as_bytes()).expect("written");
        child.wait_with_output().expect("ends")
    };
    let made = make(r#"{"token": "npm_remoto_123456"}"#);
    assert_eq!(made.status.code(), Some(0), "{}", said(&made));
    assert!(said(&made).contains("npm-feed: guardada no cofre de http://"), "{}", said(&made));
    let rotated = make(r#"{"token": "npm_outro_654321"}"#);
    assert!(said(&rotated).contains("npm-feed: girada"), "{}", said(&rotated));

    let listed = said(&remote(&running, Some(&key), &["credencial", "listar"]));
    assert!(listed.contains("npm-feed") && listed.contains("feed privado"), "{listed}");
    assert!(!listed.contains("npm_outro_654321"), "{listed}");

    let revoked = remote(&running, Some(&key), &["credencial", "apagar", "npm-feed"]);
    assert_eq!(revoked.status.code(), Some(0), "{}", said(&revoked));
    assert!(said(&remote(&running, Some(&key), &["credencial", "listar"])).contains("nenhuma credencial"));
}

/// `plugins ligar NOME --servidor URL` switches a plugin of the server that is running, at once
/// (#946): without the server, the command wrote the folder of data, and the 0.1.7 told a person to
/// switch `explain` on that way with nothing happening. A key of a reader is refused.
#[test]
fn a_plugin_is_switched_on_the_server_that_is_running() {
    let running = start_with("remoto-plugins", jobs);
    let key = token(&running, "ana");
    let listed = said(&remote(&running, Some(&key), &["plugins", "listar"]));
    assert!(listed.lines().any(|l| l.starts_with("explain") && l.contains("desligado")), "{listed}");

    let on = remote(&running, Some(&key), &["plugins", "ligar", "explain"]);
    assert_eq!(on.status.code(), Some(0), "{}", said(&on));
    assert!(said(&on).contains("explain ligado"), "{}", said(&on));
    let listed: Value = serde_json::from_str(&said(&remote(
        &running,
        Some(&key),
        &["plugins", "listar", "--format", "json"],
    )))
    .expect("json");
    let explain = listed.as_array().into_iter().flatten().find(|p| p["name"] == "explain").expect("listed");
    assert_eq!(explain["enabled"], true, "{explain}");

    create_user(&running.dir, "caio", "Leitores");
    let reader = token(&running, "caio");
    let refused = remote(&running, Some(&reader), &["plugins", "desligar", "explain", "--format", "json"]);
    assert_eq!(refused.status.code(), Some(4), "{}", said(&refused));
}

/// What is administered goes to the server that runs (#929): agents, their templates and people,
/// with the roles the API asks; and a build of a job that is not there says so.
#[test]
fn agents_templates_and_people_are_administered_on_the_server_that_is_running() {
    let running = start_with("remoto-agentes", jobs);
    let key = token(&running, "ana");

    let listed = remote(&running, Some(&key), &["agentes", "listar"]);
    assert_eq!(listed.status.code(), Some(0), "{}", said(&listed));
    assert!(said(&listed).contains("nenhum agente"), "{}", said(&listed));

    let made = remote(
        &running,
        Some(&key),
        &["agentes", "token", "linux-1", "--rotulos", "linux", "--format", "json"],
    );
    assert_eq!(made.status.code(), Some(0), "{}", said(&made));
    let made: Value = serde_json::from_str(&said(&made)).expect("json");
    assert!(made["token"].as_str().is_some_and(|t| !t.is_empty()), "{made}");

    let saved = remote(
        &running,
        Some(&key),
        &["agentes", "modelo", "nuvem", "--lancador", "agent-local", "--rotulos", "linux", "--maximo", "2"],
    );
    assert_eq!(saved.status.code(), Some(0), "{}", said(&saved));
    let templates: Value = serde_json::from_str(&said(&remote(
        &running,
        Some(&key),
        &["agentes", "modelos", "--format", "json"],
    )))
    .expect("json");
    let nuvem = templates.as_array().into_iter().flatten().find(|t| t["name"] == "nuvem").expect("saved");
    assert_eq!(nuvem["max_agents"], 2, "{nuvem}");

    create_user(&running.dir, "caio", "Leitores");
    let reader = token(&running, "caio");
    let refused =
        remote(&running, Some(&reader), &["agentes", "modelo", "outro", "--lancador", "agent-local"]);
    assert_eq!(refused.status.code(), Some(4), "{}", said(&refused));
    let read = remote(&running, Some(&reader), &["agentes", "listar"]);
    assert_eq!(read.status.code(), Some(0), "a reader lists the agents: {}", said(&read));

    let gone = remote(&running, Some(&key), &["agentes", "modelo-apagar", "nuvem"]);
    assert_eq!(gone.status.code(), Some(0), "{}", said(&gone));

    // A person, the password from the input.
    let mut command = raven(&running.dir);
    command
        .args([
            "usuario",
            "criar",
            "bia",
            "--papel",
            "Leitores",
            "--servidor",
            &format!("http://{}", running.address),
        ])
        .env_remove("RPW_SERVIDOR")
        .env("RPW_TOKEN", &key)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped());
    let mut child = command.spawn().expect("runs");
    std::io::Write::write_all(child.stdin.as_mut().expect("stdin"), b"senha-da-bia\n").expect("written");
    let person = child.wait_with_output().expect("ends");
    assert_eq!(person.status.code(), Some(0), "{}", said(&person));
    assert!(said(&person).contains("bia: criado, com o papel Leitores"), "{}", said(&person));

    // With nothing in the input, the server makes one that is said once (#1173); and another for who forgot.
    let made = remote(&running, Some(&key), &["usuario", "criar", "dora", "--format", "json"]);
    let made: Value = serde_json::from_slice(&made.stdout).expect("json");
    assert_eq!(
        (&made["must_change_password"], made["password"].as_str().map(str::len)),
        (&json!(true), Some(14))
    );
    let again = remote(&running, Some(&key), &["usuario", "senha", "dora"]);
    assert_eq!(again.status.code(), Some(0), "{}", said(&again));
    assert!(said(&again).starts_with("senha provisória de dora: "), "{}", said(&again));
    for words in [&["usuario", "criar", "eva"][..], &["usuario", "senha", "dora"]] {
        assert_eq!(remote(&running, Some(&reader), words).status.code(), Some(4), "only administrators");
    }
    let no_password = remote(&running, Some(&key), &["usuario", "criar", "eva", "--senha-definitiva"]);
    assert_eq!(no_password.status.code(), Some(2), "{}", said(&no_password));

    let missing = remote(&running, Some(&key), &["rodar", "nao-existe"]);
    assert_eq!(missing.status.code(), Some(5), "{}", said(&missing));
    assert!(said(&missing).contains("o job nao-existe não existe"), "{}", said(&missing));
}

/// A build asked for a machine that cannot run it is refused, saying why, and none is made (#1216).
#[test]
fn a_build_asked_for_a_machine_that_is_not_there_is_refused_with_the_reason() {
    let running = start_with("remoto-on", jobs);
    let key = token(&running, "ana");
    let asked = remote(&running, Some(&key), &["rodar", "apps/demo", "--on", "nao-existe"]);
    assert_eq!(asked.status.code(), Some(5), "{}", said(&asked));
    assert!(said(&asked).contains("nao-existe"), "{}", said(&asked));
    assert_ne!(remote(&running, Some(&key), &["status", "apps/demo", "1"]).status.code(), Some(0));
}

/// A build that ends unstable makes `rodar --esperar` end with 7, and says so (#947).
#[test]
fn a_build_that_ends_unstable_ends_the_command_with_seven() {
    let running = start_with("remoto-instavel", jobs);
    let key = token(&running, "ana");
    let waited = remote(&running, Some(&key), &["rodar", "amarelo", "--esperar"]);
    assert_eq!(waited.status.code(), Some(7), "{}", said(&waited));
    assert!(said(&waited).contains("instável"), "{}", said(&waited));
}

/// The summary of a build for programs and sessions of AI (#941): a build that fails with a test
/// report says the stage, the step, its last lines and the test that broke with its message, in a
/// few kilobytes, in JSON and in Markdown, and the command ends with 1.
#[test]
fn the_summary_of_a_failed_build_says_what_failed_in_few_bytes() {
    let running = start_with("remoto-resumo", |dir| {
        jobs(dir);
        let ci = Ci::open(dir).expect("a core");
        let report = r#"<testsuite name=\"pedidos\"><testcase classname=\"pedidos\" name=\"cria\"/><testcase classname=\"pedidos\" name=\"paga\"><failure message=\"esperava 2, veio 3\">detalhe</failure></testcase></testsuite>"#;
        let mut noise = String::new();
        for n in 0..400 {
            noise.push_str(&format!("echo compilando-parte-{n}; "));
        }
        let pipeline = format!(
            "junit = [\"relatorio.xml\"]\n\n[[stages]]\nname = \"Testes\"\nsteps = [\n  '{noise}',\n  'printf \"%s\" \"{report}\" > relatorio.xml; echo teste pedidos::paga falhou >&2; exit 3',\n]\n"
        );
        ci.save_job(
            JobSpec::new("loja", "toml", pipeline).settings(json!({ "triggers": [{ "id": "api" }] })),
        )
        .expect("loja");
    });
    let key = token(&running, "ana");
    let ran = remote(&running, Some(&key), &["rodar", "loja", "--esperar"]);
    assert_eq!(ran.status.code(), Some(1), "{}", said(&ran));
    let whole_log = said(&ran).len();

    let summary = remote(&running, Some(&key), &["resumo", "loja", "--format", "json"]);
    assert_eq!(summary.status.code(), Some(1), "a failed build: {}", said(&summary));
    assert!(summary.stdout.len() < 8 * 1024, "{} bytes", summary.stdout.len());
    assert!(
        summary.stdout.len() * 4 < whole_log,
        "the summary ({}) is far smaller than the log ({whole_log})",
        summary.stdout.len()
    );
    let value: Value = serde_json::from_slice(&summary.stdout).expect("json");
    assert_eq!(value["status"], "failed");
    assert_eq!(value["failed"]["stage"], "Testes");
    let tail = value["failed"]["tail"].to_string();
    assert!(tail.contains("pedidos::paga falhou"), "{tail}");
    assert!(!tail.contains("compilando-parte-1;"), "only the step that failed: {tail}");
    assert_eq!(value["tests"]["failures"], 1);
    assert_eq!(value["tests"]["failed"][0]["name"], "pedidos::paga");
    assert_eq!(value["tests"]["failed"][0]["message"], "esperava 2, veio 3");

    let markdown = remote(&running, Some(&key), &["resumo", "loja", "1"]);
    let text = said(&markdown);
    assert!(text.starts_with("# loja #1: falhou"), "{text}");
    assert!(
        text.contains("## O que falhou: Testes") && text.contains("`pedidos::paga`: esperava 2, veio 3"),
        "{text}"
    );
    // --format after the command, as the usage says (#1237): md is the same Markdown, json the
    // same JSON as before the command, and another value is refused with what it takes.
    let asked_md = remote(&running, Some(&key), &["resumo", "loja", "1", "--format", "md"]);
    assert_eq!(asked_md.status.code(), Some(1), "{}", said(&asked_md));
    assert_eq!(said(&asked_md), text);
    let mut before = raven(&running.dir);
    before.args([
        "--format",
        "json",
        "resumo",
        "loja",
        "1",
        "--servidor",
        &format!("http://{}", running.address),
    ]);
    let before = before.env_remove("RPW_SERVIDOR").env("RPW_TOKEN", &key).output().expect("runs");
    let after = remote(&running, Some(&key), &["resumo", "loja", "1", "--format", "json"]);
    assert_eq!(before.stdout, after.stdout, "the same JSON before or after the command");
    let xml = remote(&running, Some(&key), &["resumo", "loja", "1", "--format", "xml"]);
    assert_eq!(xml.status.code(), Some(2));
    let why = String::from_utf8_lossy(&xml.stderr).into_owned() + &said(&xml);
    assert!(why.contains("json, text ou md"), "{why}");
    let no_key = remote(&running, None, &["resumo", "loja", "1", "--format", "md"]);
    assert_eq!(no_key.status.code(), Some(4), "{}", said(&no_key));

    let passed = remote(&running, Some(&key), &["rodar", "apps/demo", "--esperar"]);
    assert_eq!(passed.status.code(), Some(0), "{}", said(&passed));
    assert_eq!(remote(&running, Some(&key), &["resumo", "apps/demo"]).status.code(), Some(0));
}

/// What a build is for (#1214): `rodar --objetivo` is kept, `status` says it after the cause, the
/// summary in JSON gives it, and so does the API the panel reads, to a reader too, who may not run.
#[test]
fn the_objective_of_a_build_is_said_by_status_the_summary_and_the_api() {
    let running = start_with("remoto-objetivo", jobs);
    let key = token(&running, "ana");
    let ran = remote(
        &running,
        Some(&key),
        &["rodar", "apps/demo", "--objetivo", "confere o relatório do e2e", "--esperar"],
    );
    assert_eq!(ran.status.code(), Some(0), "{}", said(&ran));

    let status = said(&remote(&running, Some(&key), &["status", "apps/demo"]));
    let lines: Vec<&str> = status.lines().collect();
    let cause = lines.iter().position(|line| line.starts_with("causa:")).expect("the cause");
    assert_eq!(lines.get(cause + 1).copied(), Some("objetivo:    confere o relatório do e2e"), "{status}");

    let summary = remote(&running, Some(&key), &["resumo", "apps/demo", "--format", "json"]);
    let value: Value = serde_json::from_slice(&summary.stdout).expect("json");
    assert_eq!(value["objective"], "confere o relatório do e2e", "{value}");
    let overview = remote(&running, Some(&key), &["resumo", "--format", "json"]);
    let value: Value = serde_json::from_slice(&overview.stdout).expect("json");
    let demo = value["jobs"].as_array().expect("jobs").iter().find(|j| j["job"] == "apps/demo").cloned();
    let demo = demo.expect("apps/demo");
    assert_eq!(demo["objective"], "confere o relatório do e2e", "{value}");
    assert_eq!(demo["description"], "sem objetivo escrito", "{value}");

    create_user(&running.dir, "caio", "Leitores");
    let caio = token(&running, "caio");
    let (code, build) = get(&running, "/api/ci/build?job=apps/demo&number=1", Some(&caio));
    assert_eq!(code, 200, "{build}");
    assert_eq!(build["build"]["objective"], "confere o relatório do e2e", "{build}");
    let refused = remote(&running, Some(&caio), &["rodar", "apps/demo", "--objetivo", "outro"]);
    assert_ne!(refused.status.code(), Some(0), "a reader may not run: {}", said(&refused));

    let long = "x".repeat(201);
    let refused = remote(&running, Some(&key), &["rodar", "apps/demo", "--objetivo", &long]);
    assert_ne!(refused.status.code(), Some(0), "{}", said(&refused));
    let (_, builds) = get(&running, "/api/ci/builds?job=apps/demo", Some(&key));
    assert_eq!(builds.as_array().map(Vec::len), Some(1), "no build for what was refused: {builds}");
}

/// `rpw esperar` (#1160): it waits for builds without following their log and ends with their
/// result, the worst of several, 8 when the time runs out; `log --seguir` and `status --esperar` too.
#[test]
fn waiting_for_builds_ends_with_their_result_and_eight_when_the_time_runs_out() {
    let running = start_with("remoto-esperar", |dir| {
        jobs(dir);
        let ci = Ci::open(dir).expect("a core");
        let slow = "[[stages]]\nname = \"Demora\"\nsteps = [\"sleep 20\"]\n";
        ci.save_job(JobSpec::new("lento", "toml", slow).settings(json!({ "triggers": [{ "id": "api" }] })))
            .expect("lento");
    });
    let key = token(&running, "ana");
    for job in ["apps/demo", "quebra", "amarelo"] {
        assert!(remote(&running, Some(&key), &["rodar", job]).status.success(), "{job}");
    }
    let passed = remote(&running, Some(&key), &["esperar", "apps/demo", "1"]);
    assert_eq!(passed.status.code(), Some(0), "{}", said(&passed));
    assert!(
        said(&passed).lines().last().is_some_and(|line| line.starts_with("apps/demo #1: passou")),
        "{}",
        said(&passed)
    );
    assert_eq!(remote(&running, Some(&key), &["esperar", "quebra", "--ultimo"]).status.code(), Some(1));
    assert_eq!(remote(&running, Some(&key), &["esperar", "amarelo", "1"]).status.code(), Some(7));
    assert_eq!(remote(&running, Some(&key), &["status", "quebra", "1", "--esperar"]).status.code(), Some(1));
    // Several: the worst of them.
    assert!(remote(&running, Some(&key), &["rodar", "amarelo"]).status.success());
    let both = remote(&running, Some(&key), &["esperar", "amarelo", "1", "2", "--format", "json"]);
    assert_eq!(both.status.code(), Some(7), "{}", said(&both));
    let value: Value = serde_json::from_slice(&both.stdout).expect("json");
    assert_eq!(value.as_array().map(Vec::len), Some(2), "{value}");
    assert_eq!(remote(&running, Some(&key), &["log", "quebra", "1", "--seguir"]).status.code(), Some(1));
    // The time runs out with the build still running.
    assert!(remote(&running, Some(&key), &["rodar", "lento"]).status.success());
    let late = remote(&running, Some(&key), &["esperar", "lento", "1", "--prazo", "2s"]);
    assert_eq!(late.status.code(), Some(8), "{}", said(&late));
    let why = String::from_utf8_lossy(&late.stderr).into_owned() + &said(&late);
    assert!(why.contains("o prazo passou"), "{why}");
    // Its stage and its step are running, for a while now (#1164).
    let status = said(&remote(&running, Some(&key), &["status", "lento", "1"]));
    let line = status.lines().find(|line| line.trim_start().starts_with("Demora")).unwrap_or_default();
    assert!(line.contains("running  ") && line.ends_with('s'), "{status}");
    let status = remote(&running, Some(&key), &["status", "lento", "1", "--format", "json"]);
    let build: Value = serde_json::from_slice(&status.stdout).expect("json");
    assert_eq!(build["stages"][0]["status"], "running", "{build}");
    assert_eq!(build["stages"][0]["steps"][0]["status"], "running", "{build}");
    assert_eq!(
        remote(&running, Some(&key), &["esperar", "lento"]).status.code(),
        Some(2),
        "no number and no --ultimo"
    );
}
