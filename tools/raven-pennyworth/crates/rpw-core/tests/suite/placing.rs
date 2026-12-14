//! Where the builds that wait go (#1216): the machine where each ends first, what a machine has to
//! have, the folders that go with a build, and what is said of all of it.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use ravenrs_app_server::ApiRequest;
use ravenrs_flows::{CancelToken, Catalog, ManualClock};
use rpw_core::agents::{End, Hello};
use rpw_core::capabilities::Capabilities;
use rpw_core::machines::Machine;
use rpw_core::panel::PanelOptions;
use rpw_core::placement::{Mode, PlacementView};
use rpw_core::{Ci, DATABASE_FILE, JobSpec, api};
use rpw_plugin_api::{BuildRequest, BuildStatus, ROLE_RUN};
use serde_json::{Value, json};

use crate::agents::{Conta, PASSWORD, core, hello, join};
use crate::common::OnDisk;

const MIN: i64 = 60_000;

/// The hello of an idle machine of `os` with `tools`.
fn machine(os: &str, tools: &[&str]) -> Hello {
    Hello {
        machine: Some(Machine {
            load1: Some(0.0),
            load5: Some(0.0),
            cpus: Some(10),
            mem_free_bytes: Some(12 << 30),
            mem_total_bytes: Some(16 << 30),
            ..Machine::default()
        }),
        capabilities: Some(Capabilities {
            os: os.to_owned(),
            arch: "x86_64".to_owned(),
            cpus: 10,
            speed: Some(1.0),
            tools: tools.iter().map(|tool| ((*tool).to_owned(), "1".to_owned())).collect(),
            plugins: ["agentes".to_owned()].into(),
            ..Capabilities::default()
        }),
        ..hello("s1", &[])
    }
}

/// Two machines: `mesa`, a macOS, and `casa`, a Linux.
fn two(disk: &OnDisk, clock: &ManualClock, mode: Mode) -> Ci {
    let ci = core(disk, Some(clock));
    ci.set_redistribute(mode);
    for (name, os) in [("mesa", "macos"), ("casa", "linux")] {
        join(&ci, name, &[]);
        ci.agent_hello(name, &machine(os, &["cargo"])).expect("a hello");
    }
    ci
}

/// The last builds of `job` took `minutes` on each machine.
fn past(disk: &OnDisk, job: &str, took: &[(&str, i64)]) {
    let db = rusqlite::Connection::open(disk.dir.join(DATABASE_FILE)).expect("the file");
    for (machine, minutes) in took {
        for n in 0..3 {
            db.execute(
                "INSERT INTO ci_past_runs (run_id, job, machine, passed, wait_ms, prep_ms, steps_ms, warm,
                     rss_peak, cpu_pct, disk_bytes, forecast_ms, at_ms)
                 VALUES (?1, ?2, ?3, 1, 0, 0, ?4, 0, NULL, NULL, NULL, NULL, ?5)",
                rusqlite::params![format!("{job}-{machine}-{n}"), job, machine, minutes * MIN, n],
            )
            .expect("kept");
        }
    }
}

fn save(ci: &Ci, name: &str, pipeline: Value) {
    ci.save_job(JobSpec::new(name, "agentes", pipeline.to_string())).expect("the job");
}

fn ask(ci: &Ci, job: &str, folder: &Path) -> u64 {
    let request = BuildRequest::new(job, "teste").parameter("PASTA", json!(folder.display().to_string()));
    ci.request_build(request).expect("asked").number
}

/// Looks at the queue, lets `mesa` say it has `folder` and `casa` that it does not, and looks again.
fn who_has(ci: &Ci, folder: &Path) {
    ci.tick_agents();
    let path = folder.display().to_string();
    let asked = ci.agent_hello("casa", &machine("linux", &["cargo"])).expect("a hello").paths;
    assert!(asked.contains(&path), "{asked:?}");
    for (name, os, has) in [("mesa", "macos", true), ("casa", "linux", false)] {
        let hello = Hello { paths: [(path.clone(), has)].into(), ..machine(os, &["cargo"]) };
        ci.agent_hello(name, &hello).expect("a hello");
    }
    ci.tick_agents();
}

fn view(ci: &Ci, job: &str, number: u64) -> PlacementView {
    ci.placement(job, number).expect("where it goes")
}

fn takes(ci: &Ci, name: &str) -> Option<rpw_core::agents::Task> {
    ci.agent_take(name).expect("looked")
}

fn git(folder: &Path, args: &[&str]) {
    let done = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.test"])
        .args(args)
        .output()
        .expect("git");
    assert!(done.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&done.stderr));
}

/// A checkout whose commit `origin` is said to have, in the folder of the test.
fn checkout(disk: &OnDisk) -> std::path::PathBuf {
    let folder = disk.dir.join("app");
    std::fs::create_dir_all(&folder).expect("a folder");
    std::fs::write(folder.join("a.txt"), "um").expect("a file");
    git(&folder, &["init", "-q", "-b", "main"]);
    git(&folder, &["add", "."]);
    git(&folder, &["commit", "-q", "-m", "um"]);
    git(&folder, &["remote", "add", "origin", "https://example.test/app.git"]);
    git(&folder, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    folder
}

#[test]
fn act_sends_a_published_checkout_to_the_machine_where_the_build_ends_first() {
    let disk = OnDisk::new("colocacao-vai");
    let clock = ManualClock::at(1_000_000);
    let ci = two(&disk, &clock, Mode::Act);
    let folder = checkout(&disk);
    past(&disk, "ravenrs/pr", &[("mesa", 14), ("casa", 6)]);
    save(&ci, "ravenrs/pr", json!({ "checkout": "PASTA", "steps": [{}] }));
    let number = ask(&ci, "ravenrs/pr", &folder);
    who_has(&ci, &folder);

    let goes = view(&ci, "ravenrs/pr", number);
    assert_eq!(goes.machine.as_deref(), Some("casa"), "{goes:#?}");
    assert_eq!((goes.moved_from.as_deref(), goes.moves, goes.by.as_str()), (Some("mesa"), 1, "padrão"));
    let line = goes.line().expect("a line");
    assert!(line.starts_with("casa, termina em ~6 min"), "{line}");
    let words = goes.words();
    assert!(words.iter().any(|w| w.starts_with("mesa: ") && w.contains("14 min")), "{words:#?}");

    assert!(takes(&ci, "mesa").is_none(), "it goes to the casa");
    let task = takes(&ci, "casa").expect("a build");
    let brought = &task.order.went.checkouts;
    assert_eq!(brought.len(), 1, "{:?}", task.order.went);
    assert_eq!(
        (brought[0].parameter.as_str(), brought[0].repo.as_str()),
        ("PASTA", "https://example.test/app.git")
    );
    assert_eq!(brought[0].commit.len(), 40);

    // Once it started it stays, and what was known then is what is told.
    clock.advance(MIN);
    ci.tick_agents();
    let went = view(&ci, "ravenrs/pr", number);
    assert!(went.started && went.machine.as_deref() == Some("casa"), "{went:#?}");
    let log: Vec<String> =
        ci.build_log("ravenrs/pr", number, 0).expect("log").into_iter().map(|line| line.text).collect();
    assert!(log.iter().any(|line| line.starts_with("foi para casa: termina em")), "{log:#?}");
}

#[test]
fn suggest_leaves_the_build_where_it_was_asked_and_says_where_it_ends_sooner() {
    let disk = OnDisk::new("colocacao-sugere");
    let clock = ManualClock::at(1_000_000);
    let ci = two(&disk, &clock, Mode::Suggest);
    let folder = checkout(&disk);
    past(&disk, "ravenrs/pr", &[("mesa", 14), ("casa", 6)]);
    save(&ci, "ravenrs/pr", json!({ "checkout": "PASTA", "steps": [{}] }));
    let number = ask(&ci, "ravenrs/pr", &folder);
    who_has(&ci, &folder);

    let goes = view(&ci, "ravenrs/pr", number);
    assert_eq!(goes.machine.as_deref(), Some("mesa"), "{goes:#?}");
    let suggestion = goes.suggestion.as_ref().expect("a suggestion");
    assert_eq!(
        (suggestion.machine.as_str(), suggestion.words().as_str()),
        ("casa", "sugestão: casa, termina ~8 min antes")
    );
    assert!(takes(&ci, "casa").is_none());
    assert!(takes(&ci, "mesa").is_some());
}

#[test]
fn a_folder_no_other_machine_can_have_holds_the_build_and_says_why() {
    let disk = OnDisk::new("colocacao-fica");
    let clock = ManualClock::at(1_000_000);
    let ci = two(&disk, &clock, Mode::Act);
    let folder = checkout(&disk);
    for job in ["a/texto", "a/sujo"] {
        past(&disk, job, &[("mesa", 14), ("casa", 6)]);
    }
    save(&ci, "a/texto", json!({ "text": "PASTA", "steps": [{}] }));
    save(&ci, "a/sujo", json!({ "checkout": "PASTA", "steps": [{}] }));
    std::fs::write(folder.join("a.txt"), "dois").expect("changed");
    let text = ask(&ci, "a/texto", &folder);
    let dirty = ask(&ci, "a/sujo", &folder);
    who_has(&ci, &folder);
    for (job, number, why) in
        [("a/texto", text, "não do tipo checkout"), ("a/sujo", dirty, "mudanças fora de um commit")]
    {
        let goes = view(&ci, job, number);
        assert_eq!(goes.machine.as_deref(), Some("mesa"), "{goes:#?}");
        assert!(goes.notes.iter().any(|note| note.contains(why)), "{job}: {:#?}", goes.notes);
        assert!(
            goes.discarded.iter().any(|out| out.machine == "casa" && out.why.contains("não tem")),
            "{goes:#?}"
        );
    }
    assert!(takes(&ci, "casa").is_none());
}

#[test]
fn a_script_of_macos_never_goes_to_linux_and_the_wait_says_so() {
    let disk = OnDisk::new("colocacao-mac");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    ci.set_redistribute(Mode::Act);
    join(&ci, "casa", &[]);
    ci.agent_hello("casa", &machine("linux", &["cargo"])).expect("a hello");
    save(&ci, "apps/ios", json!({ "steps": [{ "script": "xcodebuild test -scheme App" }] }));
    let number = ci.request_build(BuildRequest::new("apps/ios", "teste")).expect("asked").number;
    ci.tick_agents();
    assert!(takes(&ci, "casa").is_none());
    let why = ci.waiting_for("apps/ios", number).expect("why").why;
    assert!(why.contains("casa sem os:macos (deduzido)"), "{why}");

    join(&ci, "mesa", &[]);
    ci.agent_hello("mesa", &machine("macos", &["xcodebuild"])).expect("a hello");
    ci.tick_agents();
    assert!(takes(&ci, "casa").is_none());
    assert!(takes(&ci, "mesa").is_some());
}

#[test]
fn a_step_that_chooses_its_machine_asks_nothing_of_the_others() {
    let disk = OnDisk::new("colocacao-when");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    join(&ci, "casa", &[]);
    ci.agent_hello("casa", &machine("linux", &["cargo"])).expect("a hello");
    let step = json!({ "script": "xcodebuild test", "$by_machine": true });
    save(&ci, "apps/ios", json!({ "steps": [step, {}] }));
    ci.request_build(BuildRequest::new("apps/ios", "teste")).expect("asked");
    ci.tick_agents();
    assert!(takes(&ci, "casa").is_some());
}

#[test]
fn one_machine_asked_by_name_is_the_only_one_and_is_refused_when_it_does_not_serve() {
    let disk = OnDisk::new("colocacao-on");
    let clock = ManualClock::at(1_000_000);
    let ci = two(&disk, &clock, Mode::Off);
    join(&ci, "janela", &[]);
    ci.agent_hello("janela", &machine("windows", &["node"])).expect("a hello");
    save(&ci, "apps/site", json!({ "agent": { "requires": ["tool:cargo"] }, "steps": [{}] }));
    let on = |machine: &str| ci.request_build(BuildRequest::new("apps/site", "teste").on(machine));
    let refused = on("janela").expect_err("no cargo there").to_string();
    assert!(refused.contains("janela não roda este job: sem tool:cargo"), "{refused}");
    let unknown = on("nenhuma").expect_err("no such machine").to_string();
    assert!(unknown.contains("não há máquina nenhuma agora") && unknown.contains("casa"), "{unknown}");

    let number = on("mesa").expect("asked").number;
    ci.tick_agents();
    assert!(takes(&ci, "casa").is_none());
    assert_eq!(view(&ci, "apps/site", number).by, "pedido: --on mesa");
    assert!(takes(&ci, "mesa").is_some());
}

#[test]
fn local_first_waits_where_it_was_asked_and_goes_when_it_waited_enough() {
    let disk = OnDisk::new("colocacao-local");
    let clock = ManualClock::at(1_000_000);
    let ci = two(&disk, &clock, Mode::Act);
    let folder = checkout(&disk);
    past(&disk, "ravenrs/pr", &[("mesa", 14), ("casa", 20)]);
    let agent = json!({ "placement": { "strategy": "local-first", "max_wait_ms": 5 * MIN } });
    save(&ci, "ravenrs/pr", json!({ "agent": agent, "checkout": "PASTA", "steps": [{}] }));
    let first = ask(&ci, "ravenrs/pr", &folder);
    who_has(&ci, &folder);
    assert_eq!(view(&ci, "ravenrs/pr", first).by, "job: local-first");
    let held = takes(&ci, "mesa").expect("the first");
    let second = ask(&ci, "ravenrs/pr", &folder);
    ci.tick_agents();
    assert_eq!(view(&ci, "ravenrs/pr", second).machine.as_deref(), Some("mesa"));

    let path = folder.display().to_string();
    for _ in 0..31 {
        clock.advance(10_000);
        let busy = Hello {
            running: vec![held.lease.id.clone()],
            free: 0,
            paths: [(path.clone(), true)].into(),
            ..machine("macos", &["cargo"])
        };
        ci.agent_hello("mesa", &busy).expect("a hello");
        let idle = Hello { paths: [(path.clone(), false)].into(), ..machine("linux", &["cargo"]) };
        ci.agent_hello("casa", &idle).expect("a hello");
        ci.tick_agents();
    }
    let goes = view(&ci, "ravenrs/pr", second);
    assert_eq!(goes.machine.as_deref(), Some("casa"), "{goes:#?}");
    assert!(takes(&ci, "casa").is_some());
}

#[test]
fn what_a_build_took_is_kept_and_the_next_is_worked_out_from_it() {
    let disk = OnDisk::new("colocacao-passado");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    join(&ci, "casa", &[]);
    ci.agent_hello("casa", &machine("linux", &[])).expect("a hello");
    save(&ci, "apps/site", json!({ "steps": [{}] }));
    for n in 0..7 {
        let number = ci.request_build(BuildRequest::new("apps/site", "teste")).expect("asked").number;
        ci.tick_agents();
        if n > 0 {
            let line = view(&ci, "apps/site", number).words().join("\n");
            assert!(line.contains("~2 min"), "{line}");
        }
        let task = takes(&ci, "casa").expect("a build");
        let run = task.lease.id.clone();
        let mut records = Vec::new();
        let catalog = Catalog::builtin().with(Conta);
        let done = task
            .lease
            .run(&catalog, Arc::new(clock.clone()), CancelToken::new(), |step| records.push(step))
            .expect("compiles");
        assert!(ci.agent_steps("casa", &run, &records).expect("written").held);
        for _ in 0..12 {
            clock.advance(10_000);
            let busy = Hello { running: vec![run.clone()], free: 0, ..machine("linux", &[]) };
            ci.agent_hello("casa", &busy).expect("a hello");
            ci.tick_agents();
        }
        assert_eq!(ci.agent_outcome("casa", &run, &done.outcome).expect("ended"), BuildStatus::Succeeded);
        ci.agent_end("casa", &End { run, status: BuildStatus::Succeeded, commit: None }).expect("end");
        ci.agent_hello("casa", &machine("linux", &[])).expect("a hello");
    }
    let errors = ci.forecast_errors().expect("errors");
    assert!(errors["casa"] < 0.05, "{errors:?}");
}

#[test]
fn a_reader_asks_where_a_build_goes_and_only_who_runs_builds_chooses() {
    let disk = OnDisk::new("colocacao-rotas");
    let clock = ManualClock::at(1_000_000);
    let ci = Arc::new(two(&disk, &clock, Mode::Act));
    past(&disk, "apps/site", &[("mesa", 14), ("casa", 6)]);
    save(&ci, "apps/site", json!({ "steps": [{}] }));
    let number = ci.request_build(BuildRequest::new("apps/site", "teste")).expect("asked").number;
    ci.tick_agents();
    let users = api::users_file(&disk.dir);
    let mut service = api::service_with(ci, &users, PanelOptions::default()).expect("the service");
    let signed = service.handle(
        ApiRequest::new("POST", "/api/auth/token").json(&json!({ "name": "bia", "password": PASSWORD })),
    );
    let bia = signed.body["token"].as_str().expect("a token").to_owned();
    let asked = |token: Option<&str>| {
        let request = ApiRequest::new("GET", "/api/ci/placement")
            .query("job", "apps/site")
            .query("number", &number.to_string());
        token.map_or(request.clone(), |token| request.bearer(token))
    };
    assert_eq!(service.handle(asked(None)).status, 401);
    let goes = service.handle(asked(Some(&bia)));
    assert_eq!(goes.status, 200, "{goes:?}");
    assert_eq!(goes.body["placement"]["machine"], "casa", "{:?}", goes.body);
    assert_eq!(goes.body["placement"]["candidates"].as_array().map(Vec::len), Some(2));
    let to = json!({ "job": "apps/site", "number": number, "machine": "mesa" });
    let refused = service.handle(ApiRequest::new("POST", "/api/ci/placement").bearer(&bia).json(&to));
    assert_eq!(refused.status, 403, "{refused:?}");
}

#[test]
fn whoever_runs_builds_sends_one_where_it_is_suggested_and_takes_it_back() {
    let disk = OnDisk::new("colocacao-mandar");
    let clock = ManualClock::at(1_000_000);
    let ci = Arc::new(two(&disk, &clock, Mode::Suggest));
    past(&disk, "apps/site", &[("mesa", 14), ("casa", 6)]);
    save(&ci, "apps/site", json!({ "steps": [{}] }));
    let number = ci.request_build(BuildRequest::new("apps/site", "teste")).expect("asked").number;
    ci.tick_agents();
    let users = api::users_file(&disk.dir);
    api::create_user(&users, "rui", PASSWORD, ROLE_RUN).expect("rui");
    let mut service = api::service_with(ci.clone(), &users, PanelOptions::default()).expect("the service");
    let mut token = |name: &str| {
        let body = json!({ "name": name, "password": PASSWORD });
        let signed = service.handle(ApiRequest::new("POST", "/api/auth/token").json(&body));
        signed.body["token"].as_str().expect("a token").to_owned()
    };
    let (ana, rui, bia) = (token("ana"), token("rui"), token("bia"));
    let mut post = |who: &str, path: &str, body: Value| {
        service.handle(ApiRequest::new("POST", path).bearer(who).json(&body))
    };
    let to = |machine: Value| json!({ "job": "apps/site", "number": number, "machine": machine });
    assert_eq!(post(&bia, "/api/ci/placement", to(json!("mesa"))).status, 403);
    let refused = post(&rui, "/api/ci/placement", to(json!("lua")));
    assert_eq!(refused.status, 400, "{refused:?}");
    let sent = post(&rui, "/api/ci/placement", to(json!("mesa")));
    assert_eq!(sent.status, 200, "{sent:?}");
    assert_eq!(sent.body["placement"]["machine"], "mesa");
    assert_eq!(sent.body["placement"]["by"], "pedido: rui");
    ci.tick_agents();
    assert!(takes(&ci, "casa").is_none(), "only where it was sent");
    let back = post(&rui, "/api/ci/placement", to(Value::Null));
    assert_eq!(back.status, 200, "{back:?}");
    assert_ne!(back.body["placement"]["by"], "pedido: rui");

    // Only who administers changes what the server does, and it is kept.
    assert_eq!(post(&rui, "/api/ci/redistribute", json!({ "mode": "act" })).status, 403);
    assert_eq!(post(&ana, "/api/ci/redistribute", json!({ "mode": "sempre" })).status, 400);
    assert_eq!(post(&ana, "/api/ci/redistribute", json!({ "mode": "act" })).status, 200);
    assert_eq!((ci.redistribute(), ci.kept_redistribute()), (Mode::Act, Some(Mode::Act)));
    assert!(takes(&ci, "casa").is_some(), "with act it goes where it ends first");
    // One that already started is nobody's to send.
    let late = post(&rui, "/api/ci/placement", to(json!("mesa")));
    assert_eq!(late.status, 400, "{late:?}");
}
