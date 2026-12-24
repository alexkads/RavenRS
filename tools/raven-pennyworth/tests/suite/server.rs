//! `rpw servir` (#873), run as a service manager runs it: people made on the command line, the
//! server on a free port, `/health` open, everything else behind a token, a build asked through
//! its job and its log read over HTTP, and the server stopping when told.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const PASSWORD: &str = "senha-de-teste-do-servidor";

pub(crate) struct Running {
    pub(crate) child: Child,
    pub(crate) address: String,
    pub(crate) dir: PathBuf,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(crate) fn raven(dir: &PathBuf) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rpw"));
    // A test speaks to the servers it starts, never to one of the house found on the network.
    command.env("RPW_SEM_DESCOBERTA", "1").arg("--dados").arg(dir);
    command
}

pub(crate) fn create_user(dir: &PathBuf, name: &str, role: &str) -> String {
    let mut child = raven(dir)
        .args(["usuario", "criar", name, "--papel", role, "--senha-definitiva"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("runs");
    child.stdin.take().expect("stdin").write_all(format!("{PASSWORD}\n").as_bytes()).expect("written");
    let out = child.wait_with_output().expect("ends");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn start(name: &str) -> Running {
    start_with(name, |_| {})
}

/// The server on a free port, with `prepare` run on its folder of data before it starts (to keep
/// jobs there, as the configuration as code of O-02 will).
pub(crate) fn start_with(name: &str, prepare: impl FnOnce(&std::path::Path)) -> Running {
    start_args(name, &[], prepare)
}

/// [`start_with`], with more words after `servir`. It looks for no new version: a test asks nothing of the
/// network of the house.
pub(crate) fn start_args(name: &str, more: &[&str], prepare: impl FnOnce(&std::path::Path)) -> Running {
    let more: Vec<&str> = more.iter().copied().chain(["--sem-atualizacao"]).collect();
    start_env(name, &more, &[], prepare)
}

/// The server with `more` words after `servir` and the variables `env`.
fn start_env(
    name: &str,
    more: &[&str],
    env: &[(&str, String)],
    prepare: impl FnOnce(&std::path::Path),
) -> Running {
    let dir = std::env::temp_dir().join(format!("rpw-servir-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    prepare(&dir);
    assert!(create_user(&dir, "ana", "Leitores").contains("Administradores"), "the first is an admin");
    let mut child = raven(&dir)
        .args(["servir", "--endereco", "127.0.0.1:0"])
        .args(more)
        .envs(env.iter().map(|(name, value)| (*name, value.as_str())))
        .stdout(Stdio::piped())
        .spawn()
        .expect("the server starts");
    let mut line = String::new();
    BufReader::new(child.stdout.take().expect("stdout")).read_line(&mut line).expect("it says where");
    let address = line
        .split_whitespace()
        .find_map(|word| word.strip_prefix("http://"))
        .map(|at| at.trim_end_matches(',').to_owned())
        .unwrap_or_else(|| panic!("no address in {line:?}"));
    Running { child, address, dir }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).build().new_agent()
}

pub(crate) fn get(running: &Running, path: &str, token: Option<&str>) -> (u16, Value) {
    let mut request = agent().get(&format!("http://{}{path}", running.address));
    if let Some(token) = token {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    let mut answer = request.call().expect("answered");
    let status = answer.status().as_u16();
    let text = answer.body_mut().read_to_string().unwrap_or_default();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

pub(crate) fn token(running: &Running, name: &str) -> String {
    let mut answer = agent()
        .post(&format!("http://{}/api/auth/token", running.address))
        .header("Content-Type", "application/json")
        .send(json!({ "name": name, "password": PASSWORD }).to_string())
        .expect("answered");
    let body: Value = serde_json::from_str(&answer.body_mut().read_to_string().expect("body")).expect("json");
    body["token"].as_str().unwrap_or_else(|| panic!("no token: {body}")).to_owned()
}

#[test]
fn the_server_answers_health_to_anyone_and_the_rest_only_with_a_token() {
    let running = start("login");
    assert_eq!(get(&running, "/health", None).0, 200);
    assert_eq!(get(&running, "/api/ci/jobs", None).0, 401);
    let token = token(&running, "ana");
    let (status, jobs) = get(&running, "/api/ci/jobs", Some(&token));
    assert_eq!((status, jobs), (200, json!([])));
}

/// A server with nobody in it (#1173): the code is in the log, in `servico estado` and in a file only its owner
/// reads, and the panel needs it once.
#[test]
fn a_new_server_says_the_code_of_its_first_access_where_only_its_owner_looks() {
    let dir = std::env::temp_dir().join(format!("rpw-servir-novo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let panel = dir.join("web");
    std::fs::create_dir_all(&panel).expect("a folder");
    std::fs::write(panel.join("index.html"), "<!doctype html>").expect("a page");
    let mut child = raven(&dir)
        .args(["servir", "--endereco", "127.0.0.1:0", "--sem-atualizacao", "--manter-dias", "7", "--painel"])
        .arg(&panel)
        .stdout(Stdio::piped())
        .spawn()
        .expect("the server starts");
    let mut line = String::new();
    BufReader::new(child.stdout.take().expect("stdout")).read_line(&mut line).expect("it says where");
    let address = line.split_whitespace().find_map(|word| word.strip_prefix("http://")).expect("an address");
    let running = Running { child, address: address.trim_end_matches(',').to_owned(), dir: dir.clone() };

    let kept = std::fs::read_to_string(dir.join("primeiro-acesso")).expect("the code");
    let code = kept.lines().next().expect("a line").to_owned();
    let words = format!("Primeiro acesso: abra http://{}/painel/#codigo={code}", running.address);
    let state = raven(&dir).args(["servico", "estado", "--nome", "rpw-teste-novo"]).output().expect("runs");
    let state = String::from_utf8_lossy(&state.stdout).into_owned();
    assert!(state.contains(&words) || state.contains("não tem gerenciador"), "{state}");

    let (_, door) = get(&running, "/api/auth/setup", None);
    assert_eq!((&door["needed"], &door["remember_days"]), (&json!(true), &json!(7)));
    let none = raven(&dir).args(["usuario", "criar", "ana"]).stdin(Stdio::null()).output().expect("runs");
    assert_eq!(none.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&none.stdout).contains("primeiro acesso"));
    let body = json!({ "name": "ana", "password": PASSWORD, "code": code, "keep": true, "device": "teste" });
    let (status, entered) = post(&running, "/api/auth/setup", "", &body);
    assert_eq!((status, &entered["remember_days"]), (201, &json!(7)), "{entered}");
    assert!(!dir.join("primeiro-acesso").exists());
    assert_eq!(post(&running, "/api/auth/setup", "", &body).0, 409);

    // The device is hers, and an executor cannot look at it.
    let ana = entered["token"].as_str().expect("a token").to_owned();
    let (_, devices) = get(&running, "/api/auth/sessions?all=true", Some(&ana));
    assert!(devices.to_string().contains("\"teste\""), "{devices}");
    create_user(&dir, "bia", "Executores");
    let bia = token(&running, "bia");
    assert_eq!(get(&running, "/api/auth/sessions?all=true", Some(&bia)).0, 403);
}

#[test]
fn people_made_on_the_command_line_get_a_provisional_password_when_none_is_typed() {
    let running = start("provisoria");
    let said = |args: &[&str]| {
        let out = raven(&running.dir).args(args).stdin(Stdio::null()).output().expect("runs");
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let (code, made) = said(&["usuario", "criar", "dora", "--papel", "Leitores"]);
    assert_eq!(code, Some(0), "{made}");
    assert!(made.contains("senha provisória de dora: "), "{made}");
    let (code, again) = said(&["usuario", "senha", "dora"]);
    assert_eq!(code, Some(0), "{again}");
    let password = again.split(": ").nth(1).and_then(|rest| rest.lines().next()).expect("a password");
    let body = json!({ "name": "dora", "password": password });
    let (_, entered) = post(&running, "/api/auth/token", "", &body);
    assert_eq!(entered["must_change_password"], true, "{entered}");
    let dora = entered["token"].as_str().expect("a token").to_owned();
    let (status, why) = get(&running, "/api/ci/builds", Some(&dora));
    assert_eq!((status, &why["error"]), (403, &json!("password_change_required")), "{why}");
    assert_eq!(said(&["usuario", "senha", "ninguem"]).0, Some(2));
    assert_eq!(said(&["usuario", "criar", "eva", "--senha-definitiva"]).0, Some(2));
}

#[test]
fn a_second_person_gets_the_role_asked_and_a_wrong_role_is_refused() {
    let running = start("papeis");
    assert!(create_user(&running.dir, "bia", "Executores").contains("Executores"));
    let refused = raven(&running.dir)
        .args(["usuario", "criar", "caio", "--papel", "Chefes"])
        .stdin(Stdio::null())
        .output()
        .expect("runs");
    assert_eq!(refused.status.code(), Some(2));
    let token = token(&running, "bia");
    assert_eq!(get(&running, "/api/me", Some(&token)).1["roles"], json!(["Executores"]));
}

#[test]
#[cfg(unix)]
fn the_server_stops_when_a_service_manager_tells_it_to() {
    let mut running = start("parar");
    let pid = running.child.id().to_string();
    let killed = Command::new("kill").args(["-TERM", &pid]).status().expect("kill");
    assert!(killed.success());
    let began = Instant::now();
    loop {
        if let Some(status) = running.child.try_wait().expect("waits") {
            assert!(status.success(), "{status:?}");
            break;
        }
        assert!(began.elapsed() < Duration::from_secs(10), "it did not stop");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_credential_is_made_on_the_command_line_listed_only_to_administrators_and_never_with_its_value() {
    let running = start("credenciais");
    assert!(create_user(&running.dir, "bia", "Executores").contains("Executores"));
    let mut child = raven(&running.dir)
        .args(["credencial", "criar", "github", "--tipo", "token"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("runs");
    child.stdin.take().expect("stdin").write_all(br#"{"token": "ghp_do_teste_123456"}"#).expect("written");
    let made = child.wait_with_output().expect("ends");
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stdout));
    let listed = raven(&running.dir).args(["credencial", "listar"]).output().expect("runs");
    assert!(String::from_utf8_lossy(&listed.stdout).contains("github"));
    let ana = token(&running, "ana");
    let (status, list) = get(&running, "/api/ci/credentials", Some(&ana));
    assert_eq!(status, 200);
    assert_eq!(list[0]["name"], "github");
    assert!(!list.to_string().contains("ghp_do_teste"), "{list}");
    let bia = token(&running, "bia");
    assert_eq!(get(&running, "/api/ci/credentials", Some(&bia)).0, 403);
}

/// The server of `start_with` with a job `longo` that sleeps `seconds` and is asked by the API,
/// plus `rapido`, which echoes.
#[cfg(unix)]
fn with_slow_job(seconds: u32) -> impl FnOnce(&std::path::Path) {
    move |dir| {
        let ci = rpw_core::Ci::open(dir).expect("a core");
        let settings = json!({ "triggers": [{ "id": "api" }] });
        let longo = format!(
            "[[stages]]\nname = \"Dorme\"\nsteps = [\"echo comecou; sleep {seconds}; echo acabou\"]\n"
        );
        ci.save_job(rpw_core::JobSpec::new("longo", "toml", longo).settings(settings.clone()))
            .expect("longo");
        let rapido = "[[stages]]\nname = \"Fala\"\nsteps = [\"echo rapido\"]\n";
        ci.save_job(rpw_core::JobSpec::new("rapido", "toml", rapido).settings(settings)).expect("rapido");
    }
}

#[cfg(unix)]
fn post(running: &Running, path: &str, token: &str, body: &Value) -> (u16, Value) {
    let mut answer = agent()
        .post(&format!("http://{}{path}", running.address))
        .header("Content-Type", "application/json")
        .header("Authorization", &format!("Bearer {token}"))
        .send(body.to_string())
        .expect("answered");
    let status = answer.status().as_u16();
    let text = answer.body_mut().read_to_string().unwrap_or_default();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

#[cfg(unix)]
fn status_of(running: &Running, token: &str, job: &str, number: u64) -> String {
    let (_, body) = get(running, &format!("/api/ci/build?job={job}&number={number}"), Some(token));
    body["build"]["status"].as_str().unwrap_or_default().to_owned()
}

#[cfg(unix)]
fn wait_for(what: &str, limit: Duration, mut done: impl FnMut() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < limit, "{what}: not within {limit:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// How many `sleep 300` of this test still run.
#[cfg(unix)]
fn sleeps(marker: &str) -> usize {
    let out = Command::new("pgrep").args(["-f", marker]).output().expect("pgrep");
    String::from_utf8_lossy(&out.stdout).lines().count()
}

#[test]
#[cfg(unix)]
fn a_drain_lets_the_build_running_end_and_starts_none_until_it_is_cancelled() {
    let running = start_with("drenar", with_slow_job(3));
    let ana = token(&running, "ana");
    assert_eq!(post(&running, "/api/ci/run", &ana, &json!({ "job": "longo" })).0, 201);
    wait_for("longo runs", Duration::from_secs(20), || status_of(&running, &ana, "longo", 1) == "running");
    let (status, report) = post(&running, "/api/ci/drain", &ana, &json!({ "on": true }));
    assert_eq!(status, 200, "{report}");
    assert_eq!(report["draining"], true);
    assert_eq!(
        post(&running, "/api/ci/run", &ana, &json!({ "job": "rapido" })).0,
        201,
        "the queue takes requests"
    );
    // The command waits for the build running and ends well.
    let drained = raven(&running.dir)
        .args(["drenar", "--prazo", "60s", "--servidor", &format!("http://{}", running.address)])
        .env("RPW_TOKEN", &ana)
        .output()
        .expect("runs");
    let said = String::from_utf8_lossy(&drained.stdout);
    assert_eq!(drained.status.code(), Some(0), "{said}");
    assert!(said.contains("drenando: 1 build(s) rodando (longo #1"), "{said}");
    // One line while the same build runs, not one a second (#1205).
    assert_eq!(said.lines().filter(|line| line.starts_with("drenando:")).count(), 1, "{said}");
    assert_eq!(status_of(&running, &ana, "longo", 1), "succeeded");
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(status_of(&running, &ana, "rapido", 1), "queued", "nothing new starts while it drains");
    let summary = raven(&running.dir)
        .args(["resumo", "--servidor", &format!("http://{}", running.address)])
        .env("RPW_TOKEN", &ana)
        .output()
        .expect("runs");
    assert!(String::from_utf8_lossy(&summary.stdout).contains("drenando"), "the summary says it drains");
    let back = raven(&running.dir)
        .args(["drenar", "--cancelar", "--servidor", &format!("http://{}", running.address)])
        .env("RPW_TOKEN", &ana)
        .output()
        .expect("runs");
    assert_eq!(back.status.code(), Some(0));
    wait_for("rapido runs", Duration::from_secs(20), || {
        status_of(&running, &ana, "rapido", 1) == "succeeded"
    });
}

#[test]
#[cfg(unix)]
fn a_drain_past_its_time_limit_ends_with_an_error_and_only_administrators_drain() {
    let running = start_with("drenar-prazo", with_slow_job(30));
    assert!(create_user(&running.dir, "bia", "Executores").contains("Executores"));
    let ana = token(&running, "ana");
    let bia = token(&running, "bia");
    assert_eq!(post(&running, "/api/ci/drain", &bia, &json!({ "on": true })).0, 403);
    let denied = raven(&running.dir)
        .args(["drenar", "--servidor", &format!("http://{}", running.address)])
        .env("RPW_TOKEN", &bia)
        .output()
        .expect("runs");
    assert_eq!(denied.status.code(), Some(4), "{}", String::from_utf8_lossy(&denied.stdout));
    assert_eq!(post(&running, "/api/ci/run", &ana, &json!({ "job": "longo" })).0, 201);
    wait_for("longo runs", Duration::from_secs(20), || status_of(&running, &ana, "longo", 1) == "running");
    let late = raven(&running.dir)
        .args(["drenar", "--prazo", "2s", "--servidor", &format!("http://{}", running.address)])
        .env("RPW_TOKEN", &ana)
        .output()
        .expect("runs");
    let said = String::from_utf8_lossy(&late.stdout);
    assert_ne!(late.status.code(), Some(0), "{said}");
    assert!(said.contains("longo #1"), "it names the build still running: {said}");
    assert_eq!(status_of(&running, &ana, "longo", 1), "running", "the build goes on");
}

#[test]
#[cfg(unix)]
fn a_drain_on_the_machine_needs_no_token() {
    let running = start_with("drenar-local", with_slow_job(2));
    let ana = token(&running, "ana");
    assert_eq!(post(&running, "/api/ci/run", &ana, &json!({ "job": "longo" })).0, 201);
    wait_for("longo runs", Duration::from_secs(20), || status_of(&running, &ana, "longo", 1) == "running");
    let drained = raven(&running.dir)
        .args(["drenar", "--local", "--prazo", "60s"])
        .env_remove("RPW_TOKEN")
        .output()
        .expect("runs");
    assert_eq!(drained.status.code(), Some(0), "{}", String::from_utf8_lossy(&drained.stdout));
    assert_eq!(status_of(&running, &ana, "longo", 1), "succeeded");
}

#[test]
#[cfg(unix)]
fn a_sigterm_past_the_stop_time_limit_stops_the_step_before_the_server_goes() {
    let marker = format!("sleep 30{}", std::process::id() % 10);
    let marker2 = marker.clone();
    let mut running = start_args("parar-passo", &["--prazo-parada", "1s"], move |dir| {
        let ci = rpw_core::Ci::open(dir).expect("a core");
        let settings = json!({ "triggers": [{ "id": "api" }] });
        let longo = format!("[[stages]]\nname = \"Dorme\"\nsteps = [\"{marker2}\"]\n");
        ci.save_job(rpw_core::JobSpec::new("longo", "toml", longo).settings(settings)).expect("longo");
    });
    let ana = token(&running, "ana");
    assert_eq!(post(&running, "/api/ci/run", &ana, &json!({ "job": "longo" })).0, 201);
    wait_for("the sleep runs", Duration::from_secs(20), || sleeps(&marker) == 1);
    let pid = running.child.id().to_string();
    assert!(Command::new("kill").args(["-TERM", &pid]).status().expect("kill").success());
    let began = Instant::now();
    loop {
        if let Some(status) = running.child.try_wait().expect("waits") {
            assert!(status.success(), "{status:?}");
            break;
        }
        assert!(began.elapsed() < Duration::from_secs(15), "it did not stop");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(sleeps(&marker), 0, "the step died before the server went");
    let ci = rpw_core::Ci::open(&running.dir).expect("the core");
    assert_eq!(ci.build("longo", 1).expect("the build").status, rpw_plugin_api::BuildStatus::Interrupted);
}

#[test]
#[cfg(unix)]
fn a_server_killed_in_the_middle_of_a_step_leaves_it_to_the_next_one_to_stop() {
    let marker = format!("sleep 31{}", std::process::id() % 10);
    let marker2 = marker.clone();
    let prepare = move |dir: &std::path::Path| {
        let ci = rpw_core::Ci::open(dir).expect("a core");
        let settings = json!({ "triggers": [{ "id": "api" }] });
        let longo = format!("[[stages]]\nname = \"Dorme\"\nsteps = [\"{marker2}\"]\n");
        ci.save_job(rpw_core::JobSpec::new("longo", "toml", longo).settings(settings)).expect("longo");
    };
    let mut first = start_args("orfao", &[], prepare);
    let ana = token(&first, "ana");
    assert_eq!(post(&first, "/api/ci/run", &ana, &json!({ "job": "longo" })).0, 201);
    wait_for("the sleep runs", Duration::from_secs(20), || sleeps(&marker) == 1);
    // As launchd or the OOM killer: no chance to stop anything.
    let _ = first.child.kill();
    let _ = first.child.wait();
    assert_eq!(sleeps(&marker), 1, "the step outlives the server, in a group of its own");
    let dir = first.dir.clone();
    // The folder stays for the next server: the first one's Drop would remove it.
    std::mem::forget(first);
    let mut second = raven(&dir)
        .args(["servir", "--endereco", "127.0.0.1:0"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("the server starts again");
    wait_for(
        "the next server stops the old step and runs one (after the 60 s lease)",
        Duration::from_secs(90),
        || {
            sleeps(&marker) == 1
                && rpw_core::Ci::open(&dir).ok().and_then(|ci| ci.build_log("longo", 1, 0).ok()).is_some_and(
                    // Stopped as the build was taken up again or, on Linux, as the server started (#964).
                    |lines| {
                        lines.iter().any(|l| {
                            l.text.contains("do servidor anterior")
                                && (l.text.contains("encerrei o que sobrou do passo")
                                    || l.text.contains("não roda mais"))
                        })
                    },
                )
        },
    );
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(sleeps(&marker), 1, "only one copy of the step runs");
    let _ = second.kill();
    let _ = second.wait();
    let _ = Command::new("pkill").args(["-f", &marker]).status();
    let _ = std::fs::remove_dir_all(&dir);
}

/// #1208: while a step runs, the API shows what it does, to a Leitor too and to no one without a
/// token; once it ends, its activity goes and its CPU and memory stay, in the API, `rpw status`
/// and the summary.
#[test]
#[cfg(unix)]
fn a_running_step_shows_its_processes_to_a_reader_and_its_cpu_and_memory_stay_after() {
    let running = start_with("atividade", |dir| {
        let ci = rpw_core::Ci::open(dir).expect("a core");
        let settings = json!({ "triggers": [{ "id": "api" }] });
        let job = "[[stages]]\nname = \"Dorme\"\nsteps = [\"sh -c 'sleep 8 & sleep 8 & wait'\"]\n";
        ci.save_job(rpw_core::JobSpec::new("atividade", "toml", job).settings(settings)).expect("atividade");
    });
    create_user(&running.dir, "leo", "Leitores");
    let ana = token(&running, "ana");
    let leo = token(&running, "leo");
    assert_eq!(post(&running, "/api/ci/run", &ana, &json!({ "job": "atividade" })).0, 201);
    let path = "/api/ci/build?job=atividade&number=1";
    let activity_of = |body: &Value| -> Option<Value> {
        body["stages"]
            .as_array()?
            .iter()
            .flat_map(|stage| stage["steps"].as_array().into_iter().flatten())
            .find_map(|step| step.get("activity").cloned())
    };
    let mut seen = Value::Null;
    wait_for("the step shows its processes", Duration::from_secs(30), || {
        let (_, body) = get(&running, path, Some(&leo));
        match activity_of(&body) {
            Some(activity) if activity["processes"].as_u64() >= Some(3) => {
                seen = activity;
                true
            }
            _ => false,
        }
    });
    assert_eq!(seen["top"][0]["cmd"], "sleep", "sleep on top: {seen}");
    assert_eq!(seen["top"][0]["n"], 2, "{seen}");
    assert!(seen["words"].as_str().unwrap_or_default().contains("CPU"), "{seen}");
    assert_eq!(get(&running, path, None).0, 401, "no token, no activity");
    let address = format!("http://{}", running.address);
    let status = raven(&running.dir)
        .args(["status", "atividade", "1", "--servidor", &address])
        .env("RPW_TOKEN", &leo)
        .output()
        .expect("runs");
    let said = String::from_utf8_lossy(&status.stdout);
    assert!(said.contains("processos (sleep 2"), "{said}");
    wait_for("it ends", Duration::from_secs(40), || status_of(&running, &ana, "atividade", 1) == "succeeded");
    let (_, body) = get(&running, path, Some(&leo));
    assert_eq!(activity_of(&body), None, "the activity goes with the step: {body}");
    let usage = body["usage"].as_array().cloned().unwrap_or_default();
    assert_eq!(usage.len(), 1, "{body}");
    assert!(usage[0]["samples"].as_array().is_some_and(|samples| !samples.is_empty()), "{body}");
    assert!(usage[0]["rss_peak"].as_u64() > Some(0), "{body}");
    let summary = raven(&running.dir)
        .args(["resumo", "atividade", "1", "--servidor", &address, "--format", "json"])
        .env("RPW_TOKEN", &leo)
        .output()
        .expect("runs");
    let summary: Value = serde_json::from_slice(&summary.stdout).expect("json");
    assert!(summary["usage"][0]["cpu_peak"].is_u64(), "{summary}");
    let status = raven(&running.dir)
        .args(["status", "atividade", "1", "--servidor", &address])
        .env("RPW_TOKEN", &leo)
        .output()
        .expect("runs");
    assert!(
        String::from_utf8_lossy(&status.stdout).contains("CPU e memória"),
        "{}",
        String::from_utf8_lossy(&status.stdout)
    );
}

/// A mirror of the house: `news` at `/novidades.json` and `installer` at `/install.cmd`. Its address, and how
/// many times it was asked.
#[cfg(unix)]
fn mirror(news: Value, installer: String) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::Read;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let address = format!("http://{}", listener.local_addr().expect("an address"));
    let asked = std::sync::Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            count.fetch_add(1, Ordering::SeqCst);
            let mut head = [0; 2048];
            let read = stream.read(&mut head).unwrap_or(0);
            let wants_news = String::from_utf8_lossy(&head[..read]).contains("novidades.json");
            let body = if wants_news { news.to_string() } else { installer.clone() };
            let answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(answer.as_bytes());
        }
    });
    (address, asked)
}

/// The installer of a house where nothing is compiled: `script`, in the shape of the real one.
#[cfg(unix)]
fn installer(script: &str) -> String {
    format!(
        ":<<\"::FIM-DO-CMD\"\nexit /b 1\n::FIM-DO-CMD\n: <<'#==FIM-POWERSHELL=='\n#==POWERSHELL==\nthrow 1\n#==FIM-POWERSHELL==\n{{\nset -eu\nprintf '\\n> %s\\n' compilando\nsleep 1.5\n{script}\n# Fim do instalador falso.\n}}\n"
    )
}

#[cfg(unix)]
fn news(version: &str) -> Value {
    json!({
        "versao": version,
        "titulo": "Uma versão de teste.",
        "novidades": ["Uma coisa nova."],
        "por_que_atualizar": "Para testar.",
    })
}

#[test]
#[cfg(unix)]
fn the_server_says_a_new_version_is_out_and_one_that_does_not_install_leaves_it_up() {
    let (house, _) = mirror(news("999.0.0"), installer("echo 'erro: não compilou'\nexit 1"));
    let home = std::env::temp_dir().join(format!("rpw-atualiza-casa-{}", std::process::id()));
    std::fs::create_dir_all(&home).expect("a home");
    let env = [
        ("RPW_NEWS_URL", format!("{house}/novidades.json")),
        ("RPW_INSTALLER_URL", format!("{house}/install.cmd")),
        ("HOME", home.display().to_string()),
    ];
    let running = start_env("atualizar", &[], &env, |_| {});
    assert!(create_user(&running.dir, "bia", "Executores").contains("Executores"));
    let (ana, bia) = (token(&running, "ana"), token(&running, "bia"));
    let view = || get(&running, "/api/ci/update", Some(&ana)).1;
    wait_for("the version", Duration::from_secs(20), || view()["status"] == "available");
    assert_eq!(view()["latest"]["version"], "999.0.0");
    assert_eq!(view()["latest"]["news"], json!(["Uma coisa nova."]));
    let rpw = |key: &str, words: &[&str]| {
        let out = raven(&running.dir)
            .args(words)
            .args(["--servidor", &format!("http://{}", running.address)])
            .env("RPW_TOKEN", key)
            .output()
            .expect("runs");
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned())
    };
    assert_eq!(rpw(&bia, &["atualizar"]).0, Some(4), "only administrators");
    let (code, said) = rpw(&bia, &["atualizar", "--ver"]);
    assert_eq!(code, Some(0));
    assert!(said.contains("versão 999.0.0 disponível") && said.contains("- Uma coisa nova."), "{said}");
    let (code, said) = rpw(&ana, &["atualizar", "--esperar"]);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("compilando") && said.contains("erro: não compilou"), "{said}");
    assert_eq!(view()["status"], "failed");
    assert!(view()["log"].as_str().is_some_and(|log| log.contains("erro: não compilou")), "{}", view());
    assert_eq!(get(&running, "/health", None).0, 200, "it is up");
    assert_eq!(status_of(&running, &ana, "rpw/atualizar", 1), "failed");
    let _ = std::fs::remove_dir_all(home);
}

#[test]
#[cfg(unix)]
fn a_server_told_not_to_look_asks_nobody() {
    let (house, asked) = mirror(news("999.0.0"), String::new());
    let env = [("RPW_NEWS_URL", format!("{house}/novidades.json"))];
    let running = start_env("sem-atualizar", &["--sem-atualizacao"], &env, |_| {});
    let ana = token(&running, "ana");
    std::thread::sleep(Duration::from_secs(2));
    let (status, view) = get(&running, "/api/ci/update", Some(&ana));
    assert_eq!((status, &view["status"]), (200, &json!("off")), "{view}");
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn a_key_of_a_program_is_made_on_the_folder_of_the_server_and_reads_only_as_its_user() {
    // What a server that reads another keeps in remote_servers (#1370): no password, no session.
    let running = start("chave-de-programa");
    create_user(&running.dir, "leitor-mac", "Leitores");
    let made = raven(&running.dir)
        .args(["usuario", "chave", "leitor-mac", "--nome", "o Mac lê este"])
        .env("RPW_SERVIDOR", "http://nao-vai-ao-servidor:1")
        .output()
        .expect("runs");
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stdout));
    let key = String::from_utf8_lossy(&made.stdout).trim().to_owned();
    assert!(key.starts_with("rvk_"), "{key}");
    let (status, me) = get(&running, "/api/me", Some(&key));
    assert_eq!((status, &me["roles"]), (200, &json!(["Leitores"])), "{me}");
    let missing = raven(&running.dir).args(["usuario", "chave", "nao-ha"]).output().expect("runs");
    assert_eq!(missing.status.code(), Some(2));
}

/// A second port for the local network (#1380), served by the same core: the Mac keeps 127.0.0.1:8090 for
/// the `tailscale serve` that holds the 8090 of its address on the tailnet, and is found on the network at
/// another port. A sign-in on one counts on the other, and a port already taken is refused at once.
#[test]
fn a_second_port_for_the_network_is_the_same_server() {
    let dir = std::env::temp_dir().join(format!("rpw-servir-duas-portas-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    create_user(&dir, "ana", "Leitores");
    let mut child = raven(&dir)
        .args(["servir", "--endereco", "127.0.0.1:0", "--endereco-rede", "127.0.0.1:0", "--sem-atualizacao"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("the server starts");
    let mut reader = BufReader::new(child.stdout.take().expect("stdout"));
    let address_in = |line: &str| {
        line.split_whitespace()
            .find_map(|word| word.strip_prefix("http://"))
            .map(|at| at.trim_end_matches(',').to_owned())
            .unwrap_or_else(|| panic!("no address in {line:?}"))
    };
    let (mut first, mut second) = (String::new(), String::new());
    reader.read_line(&mut first).expect("it says where");
    reader.read_line(&mut second).expect("it says the network port");
    assert!(second.contains("rede local"), "{second}");
    let main = Running { child, address: address_in(&first), dir };
    let network = address_in(&second);
    assert_ne!(main.address, network);
    let on_the_network = |path: &str, token: Option<&str>| {
        let mut request = agent().get(&format!("http://{network}{path}"));
        if let Some(token) = token {
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        let mut answer = request.call().expect("answered");
        let status = answer.status().as_u16();
        (
            status,
            serde_json::from_str::<Value>(&answer.body_mut().read_to_string().unwrap_or_default())
                .unwrap_or(Value::Null),
        )
    };
    assert_eq!(on_the_network("/health", None).0, 200);
    let signed = token(&main, "ana");
    assert_eq!(
        on_the_network("/api/ci/jobs", Some(&signed)),
        (200, json!([])),
        "the token of one port counts on the other"
    );

    // The port for the network taken: refused, saying which.
    let taken = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let busy = taken.local_addr().expect("its address").to_string();
    let other = std::env::temp_dir().join(format!("rpw-servir-porta-ocupada-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&other);
    std::fs::create_dir_all(&other).expect("a folder");
    let refused = raven(&other)
        .args(["servir", "--endereco", "127.0.0.1:0", "--endereco-rede", &busy, "--sem-atualizacao"])
        .output()
        .expect("runs");
    assert!(!refused.status.success());
    let said =
        String::from_utf8_lossy(&refused.stderr).into_owned() + &String::from_utf8_lossy(&refused.stdout);
    assert!(said.contains("--endereco-rede") && said.contains(&busy), "{said}");
    let _ = std::fs::remove_dir_all(&other);
    drop(main);
}
