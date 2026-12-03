//! The server updating itself (#1168), with someone who knows how to install that installs nothing: who may
//! ask, what the build does, when the server restarts and when it does not.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ravenrs_app_server::ApiRequest;
use ravenrs_flows::RunOutcome;
use rpw_core::agents::{End, Hello};
use rpw_core::panel::{LiveWatch, PanelOptions};
use rpw_core::update::{
    DRAIN_REASON, FORMAT, InstalledBy, JOB, PartState, Release, UpdateStatus, UpgradeFailure, Upgrader,
    is_older,
};
use rpw_core::{Ci, JobSpec, api};
use rpw_plugin_api::{BuildRequest, BuildStatus, ROLE_RUN};
use serde_json::{Value, json};

use crate::agents::{PASSWORD, core, hello, job, join};
use crate::common::OnDisk;

const HOUR: Duration = Duration::from_secs(3600);

/// What the tests say the world is like.
struct Casa {
    by: InstalledBy,
    newest: Mutex<Result<Option<Release>, String>>,
    fails: AtomicBool,
    /// The installer waits until told to stop.
    hangs: AtomicBool,
    alone: bool,
    installed: AtomicUsize,
    restarted: AtomicUsize,
}

fn release(version: &str) -> Release {
    Release { version: version.to_owned(), news: vec!["Uma coisa nova".to_owned()], ..Release::default() }
}

impl Casa {
    fn new(by: InstalledBy) -> Self {
        Self {
            by,
            newest: Mutex::new(Ok(Some(release("0.2.0")))),
            fails: AtomicBool::new(false),
            hangs: AtomicBool::new(false),
            alone: false,
            installed: AtomicUsize::new(0),
            restarted: AtomicUsize::new(0),
        }
    }

    fn restarted(&self) -> usize {
        self.restarted.load(Ordering::SeqCst)
    }
}

impl Upgrader for Casa {
    fn version(&self) -> String {
        "0.1.9".to_owned()
    }
    fn installed_by(&self) -> InstalledBy {
        self.by.clone()
    }
    fn look(&self) -> Result<Option<Release>, String> {
        self.newest.lock().expect("a lock").clone()
    }
    fn install(
        &self,
        release: &Release,
        on_stage: &dyn Fn(String),
        go_on: &dyn Fn() -> bool,
    ) -> Result<(), UpgradeFailure> {
        on_stage(format!("compilando a {}", release.version));
        while self.hangs.load(Ordering::SeqCst) {
            if !go_on() {
                return Err(UpgradeFailure { why: "parada no meio".to_owned(), log: None });
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if self.fails.load(Ordering::SeqCst) {
            let log = Some("error[E0308]: tipos trocados\nerro: não compilou".to_owned());
            return Err(UpgradeFailure { why: "a compilação falhou".to_owned(), log });
        }
        self.installed.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn restarts(&self) -> bool {
        !self.alone
    }
    fn restart(&self) {
        self.restarted.fetch_add(1, Ordering::SeqCst);
    }
}

fn server(name: &str, casa: Casa) -> (OnDisk, Arc<Ci>, Arc<Casa>) {
    let disk = OnDisk::new(name);
    let ci = Arc::new(core(&disk, None));
    let casa = Arc::new(casa);
    ci.start_updates(casa.clone());
    (disk, ci, casa)
}

fn log_of(ci: &Ci, number: u64) -> String {
    let lines = ci.build_log(JOB, number, 0).expect("the log");
    lines.into_iter().map(|line| line.text + "\n").collect()
}

#[test]
fn a_version_is_older_number_by_number() {
    assert!(is_older("0.1.9", "0.1.10"));
    assert!(is_older("0.1.10", "0.2.0"));
    assert!(!is_older("0.1.10", "0.1.10"));
    assert!(!is_older("0.1.11", "0.1.10"));
    assert!(!is_older("teste", "0.1.10") && !is_older("0.1.10", ""));
}

#[test]
fn the_update_is_a_build_and_the_server_restarts_when_nothing_else_runs() {
    let (_disk, ci, casa) = server("atualiza-fila", Casa::new(InstalledBy::Installer));
    assert_eq!(ci.update_view().status, UpdateStatus::Unknown);
    ci.look_for_update();
    let view = ci.update_view();
    assert_eq!((view.status, view.can_update), (UpdateStatus::Available, true));
    assert_eq!(view.message, "versão 0.2.0 disponível");

    // An agent has a build in the middle.
    join(&ci, "mesa", &["linux"]);
    ci.agent_hello("mesa", &hello("s1", &["linux"])).expect("a hello");
    let other = job(&ci, "apps/site", json!({ "agent": "linux", "steps": [{}] }));
    let run = ci.agent_take("mesa").expect("looked").expect("a build").lease.id;

    let ticket = ci.request_update("ana").expect("asked");
    assert_eq!(ci.update_view().status, UpdateStatus::Queued);
    let build = ci.build(JOB, ticket.number).expect("the build");
    assert!(build.priority < 0, "behind the others");
    assert_eq!(build.objective.as_deref(), Some("leva o servidor da versão 0.1.9 para a 0.2.0"));
    let again = ci.request_update("bia").expect("asked again");
    assert_eq!((again.number, again.joined), (ticket.number, true));
    // No agent takes it, nor is one brought up for it.
    ci.agent_hello("mesa", &Hello { running: vec![run.clone()], ..hello("s1", &["linux"]) })
        .expect("a hello");
    ci.tick_agents();
    assert!(ci.agent_take("mesa").expect("looked").is_none());

    assert_eq!(ci.work_once("executor-1").expect("runs"), Some((JOB.to_owned(), ticket.number)));
    assert_eq!(ci.build(JOB, ticket.number).expect("the build").status, BuildStatus::Succeeded);
    let log = log_of(&ci, ticket.number);
    assert!(log.contains("compilando a 0.2.0") && log.contains("a versão 0.2.0 está pronta"), "{log}");
    assert_eq!(ci.update_view().status, UpdateStatus::Ready);

    // The build of the agent still runs: nothing new starts, and the server stays.
    ci.tend_update(HOUR).expect("tended");
    assert!(ci.draining());
    assert_eq!(ci.drain_report().expect("a report").reason.as_deref(), Some(DRAIN_REASON));
    let waits = job(&ci, "apps/outro", json!({ "steps": [{}] }));
    assert_eq!(ci.waiting_for("apps/outro", waits).expect("why").why, "drenando: atualizando o servidor");
    assert_eq!(ci.work_once("executor-1").expect("looked"), None);
    ci.tend_update(HOUR).expect("tended");
    assert_eq!(casa.restarted(), 0);

    ci.cancel("apps/site", other, "acabou").expect("ended");
    let ended = RunOutcome::Cancelled { reason: "acabou".to_owned() };
    ci.agent_outcome("mesa", &run, &ended).expect("told");
    ci.agent_end("mesa", &End { run, status: BuildStatus::Cancelled, commit: None }).expect("ended");
    ci.agent_hello("mesa", &hello("s1", &["linux"])).expect("a hello");
    ci.tick_agents();
    ci.tend_update(HOUR).expect("tended");
    assert_eq!(casa.restarted(), 1);
    assert_eq!(ci.update_view().status, UpdateStatus::Restarting);
    ci.tend_update(HOUR).expect("tended");
    assert_eq!(casa.restarted(), 1, "once");
}

#[test]
fn past_its_time_the_queue_goes_on_and_no_build_is_killed() {
    let (_disk, ci, casa) = server("atualiza-prazo", Casa::new(InstalledBy::Installer));
    join(&ci, "mesa", &["linux"]);
    ci.agent_hello("mesa", &hello("s1", &["linux"])).expect("a hello");
    let other = job(&ci, "apps/site", json!({ "agent": "linux", "steps": [{}] }));
    assert!(ci.agent_take("mesa").expect("looked").is_some());
    ci.request_update("ana").expect("asked");
    ci.work_once("executor-1").expect("runs");
    ci.tend_update(Duration::ZERO).expect("tended");
    assert!(ci.draining());
    ci.tend_update(Duration::ZERO).expect("tended");
    assert!(!ci.draining(), "the queue goes on");
    assert_eq!(ci.build("apps/site", other).expect("the build").status, BuildStatus::Running);
    assert_eq!(casa.restarted(), 0);
    assert!(ci.update_view().message.ends_with("reinicia quando nada estiver rodando"));
}

/// The state and the words of each part, as the card shows them.
fn parts(ci: &Ci) -> Vec<(PartState, String)> {
    let parts = ci.update_view().parts;
    parts.into_iter().map(|part| (part.state, format!("{}: {}", part.title, part.detail))).collect()
}

#[test]
fn the_restart_may_be_put_off_or_made_now() {
    let (_disk, ci, casa) = server("atualiza-adia", Casa::new(InstalledBy::Installer));
    assert!(ci.restart_updated("ana").is_err(), "there is nothing to restart for");
    assert!(ci.postpone_restart(None, "ana").is_err());
    join(&ci, "mesa", &["linux"]);
    ci.agent_hello("mesa", &hello("s1", &["linux"])).expect("a hello");
    job(&ci, "apps/site", json!({ "agent": "linux", "steps": [{}] }));
    assert!(ci.agent_take("mesa").expect("looked").is_some());
    assert!(parts(&ci).is_empty());
    ci.request_update("ana").expect("asked");
    assert_eq!(parts(&ci)[0], (PartState::Now, "Baixar o código: espera a vez na fila".to_owned()));
    assert_eq!(ci.update_view().asked_by.as_deref(), Some("ana"));
    ci.work_once("executor-1").expect("runs");
    ci.tend_update(HOUR).expect("tended");
    ci.tend_update(HOUR).expect("tended");
    assert!(ci.draining() && ci.update_view().can_restart);
    let waits = (PartState::Now, "Esperar os builds: falta 1 build terminar".to_owned());
    assert_eq!(parts(&ci)[2], waits);

    // To a time of its own: the queue goes on until then, and waits again for the builds.
    let week = Duration::from_secs(8 * 24 * 3600);
    assert!(ci.postpone_restart(Some(week), "ana").is_err(), "no more than a week");
    ci.postpone_restart(Some(HOUR), "ana").expect("put off");
    ci.tend_update(HOUR).expect("tended");
    assert!(!ci.draining());
    let view = ci.update_view();
    assert!(view.restart_ms.is_some() && view.message.contains("reinicia a partir das"), "{view:?}");
    ci.postpone_restart(Some(Duration::ZERO), "ana").expect("now then");
    ci.tend_update(HOUR).expect("tended");
    assert!(ci.draining(), "the time came");

    // With no time, when nothing runs; or now, with the build of the agent in the middle.
    ci.postpone_restart(None, "ana").expect("put off");
    ci.tend_update(HOUR).expect("tended");
    assert!(!ci.draining() && ci.update_view().restart_ms.is_none());
    assert_eq!(casa.restarted(), 0);
    ci.restart_updated("ana").expect("now");
    assert_eq!((casa.restarted(), ci.update_view().status), (1, UpdateStatus::Restarting));
    assert_eq!(parts(&ci)[3].0, PartState::Now);
}

#[test]
fn somebody_who_sends_the_queue_on_again_is_heard() {
    let (_disk, ci, casa) = server("atualiza-cancela", Casa::new(InstalledBy::Installer));
    ci.request_update("ana").expect("asked");
    ci.work_once("executor-1").expect("runs");
    ci.tend_update(HOUR).expect("tended");
    ci.set_draining(false).expect("on again");
    ci.tend_update(HOUR).expect("tended");
    assert!(!ci.draining());
    assert_eq!(casa.restarted(), 0);
}

#[test]
fn an_installer_that_fails_leaves_the_server_up_and_says_why() {
    let casa = Casa::new(InstalledBy::Installer);
    casa.fails.store(true, Ordering::SeqCst);
    let (_disk, ci, casa) = server("atualiza-falha", casa);
    let number = ci.request_update("ana").expect("asked").number;
    ci.work_once("executor-1").expect("runs");
    assert_eq!(ci.build(JOB, number).expect("the build").status, BuildStatus::Failed);
    let view = ci.update_view();
    assert_eq!((view.status, view.can_update), (UpdateStatus::Failed, true));
    assert_eq!(view.error.as_deref(), Some("a compilação falhou"));
    assert!(view.log.is_some_and(|log| log.ends_with("erro: não compilou")));
    assert!(log_of(&ci, number).contains("error[E0308]: tipos trocados"));
    let states: Vec<PartState> = parts(&ci).into_iter().map(|(state, _)| state).collect();
    assert_eq!(states, [PartState::Done, PartState::Failed, PartState::Later, PartState::Later]);
    ci.tend_update(HOUR).expect("tended");
    assert!(!ci.draining());
    assert_eq!(casa.restarted(), 0);
    ci.look_for_update();
    assert_eq!(
        ci.update_view().status,
        UpdateStatus::Failed,
        "the same version is still the one that failed"
    );
    casa.fails.store(false, Ordering::SeqCst);
    assert_eq!(ci.request_update("ana").expect("again").number, number + 1);
}

#[test]
fn a_cancelled_update_stops_the_installer_and_may_be_asked_for_again() {
    let casa = Casa::new(InstalledBy::Installer);
    casa.hangs.store(true, Ordering::SeqCst);
    let (_disk, ci, casa) = server("atualiza-para", casa);
    let number = ci.request_update("ana").expect("asked").number;
    let working = ci.clone();
    let executor = std::thread::spawn(move || working.work_once("executor-1"));
    while ci.update_view().stage.is_none() {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(ci.update_view().message, "instalando a versão 0.2.0: compilando a 0.2.0");
    ci.cancel(JOB, number, "mudou de ideia").expect("cancelled");
    executor.join().expect("ends").expect("runs");
    assert_eq!(ci.build(JOB, number).expect("the build").status, BuildStatus::Cancelled);
    let view = ci.update_view();
    assert_eq!((view.status, view.can_update), (UpdateStatus::Available, true));
    assert_eq!(casa.installed.load(Ordering::SeqCst), 0);

    // One cancelled while it still waited is let go too.
    let number = ci.request_update("ana").expect("asked").number;
    ci.cancel(JOB, number, "mudou de ideia").expect("cancelled");
    ci.tend_update(HOUR).expect("tended");
    assert_eq!(ci.update_view().status, UpdateStatus::Available);
}

#[test]
fn a_server_nobody_starts_again_only_says_the_version_waits() {
    let (_disk, ci, casa) =
        server("atualiza-sozinho", Casa { alone: true, ..Casa::new(InstalledBy::Installer) });
    ci.request_update("ana").expect("asked");
    // With no executors, the server takes the update and nothing else.
    let other = job(&ci, "apps/site", json!({ "steps": [{}] }));
    assert!(ci.work_update("atualizador").expect("runs").is_some_and(|(job, _)| job == JOB));
    assert_eq!(ci.work_update("atualizador").expect("looked"), None);
    assert_eq!(ci.build("apps/site", other).expect("the build").status, BuildStatus::Queued);
    ci.tend_update(HOUR).expect("tended");
    assert!(!ci.draining());
    assert_eq!(casa.restarted(), 0);
    assert!(ci.update_view().message.ends_with("reinicie o servidor para usá-la"));
}

#[test]
fn what_cannot_be_updated_here_says_how_it_is() {
    let dnf = InstalledBy::Package("sudo dnf upgrade rpw".to_owned());
    let (_disk, ci, _) = server("atualiza-rpm", Casa::new(dnf));
    ci.look_for_update();
    let view = ci.update_view();
    assert_eq!((view.status, view.can_update), (UpdateStatus::Available, false));
    assert_eq!(view.message, "versão 0.2.0 disponível: atualize pelo dnf: sudo dnf upgrade rpw");
    let refused = ci.request_update("ana").expect_err("not by itself").to_string();
    assert!(refused.contains("atualize pelo dnf"), "{refused}");
    assert!(ci.job(JOB).is_err(), "nothing was asked");

    let (_disk, ci, casa) = server("atualiza-nova", Casa::new(InstalledBy::Installer));
    *casa.newest.lock().expect("a lock") = Ok(None);
    let refused = ci.request_update("ana").expect_err("the newest").to_string();
    assert!(refused.contains("já roda a versão mais nova, a 0.1.9"), "{refused}");
    *casa.newest.lock().expect("a lock") = Err("sem rede".to_owned());
    assert!(ci.request_update("ana").expect_err("no answer").to_string().contains("sem rede"));
    assert_eq!(ci.update_view().status, UpdateStatus::NoAnswer);

    let disk = OnDisk::new("atualiza-desligada");
    let ci = core(&disk, None);
    ci.look_for_update();
    assert_eq!(ci.update_view().status, UpdateStatus::Off);
    assert!(ci.request_update("ana").expect_err("off").to_string().contains("--sem-atualizacao"));
}

#[test]
fn only_an_administrator_asks_and_the_job_made_by_hand_is_kept() {
    let (disk, ci, _) = server("atualiza-papeis", Casa::new(InstalledBy::Installer));
    let by_hand = JobSpec::new(JOB, "steps", "{}").settings(json!({ "triggers": [{ "id": "cron" }] }));
    ci.save_job(by_hand).expect("saved");
    let users = api::users_file(&disk.dir);
    api::create_user(&users, "rui", PASSWORD, ROLE_RUN).expect("somebody who runs builds");
    let options = PanelOptions { executors: 1, version: "0.1.9".into(), ..PanelOptions::default() };
    let mut service = api::service_with(ci.clone(), &users, options).expect("the service");
    let mut ask = |who: &str, method: &str| -> (u16, Value) {
        let login = json!({ "name": who, "password": PASSWORD });
        let signed = service.handle(ApiRequest::new("POST", "/api/auth/token").json(&login));
        let token = signed.body["token"].as_str().expect("a token").to_owned();
        let answer =
            service.handle(ApiRequest::new(method, "/api/ci/update").bearer(&token).json(&json!({})));
        let body = match &answer.raw {
            Some((_, bytes)) => serde_json::from_slice(bytes).unwrap_or(Value::Null),
            None => answer.body.clone(),
        };
        (answer.status, body)
    };
    ci.look_for_update();
    assert_eq!(ask("rui", "POST").0, 403);
    let (status, seen) = ask("rui", "GET");
    assert_eq!((status, &seen["status"], &seen["can_update"]), (200, &json!("available"), &json!(false)));
    assert_eq!(seen["latest"]["news"], json!(["Uma coisa nova"]));
    assert_eq!(ask("ana", "GET").1["can_update"], json!(true));
    let (status, asked) = ask("ana", "POST");
    assert_eq!((status, &asked["job"], &asked["joined"]), (200, &json!(JOB), &json!(false)), "{asked}");

    assert_eq!(ci.job(JOB).expect("the job").format, FORMAT);
    let before = ci.job("rpw/atualizar-de-antes").expect("what was there");
    assert_eq!((before.format.as_str(), &before.settings), ("steps", &json!({})));
    // Whoever may run builds does not get to restart the server by the job.
    let refused = ci.request_build(BuildRequest::new(JOB, "por fora")).expect_err("not by here").to_string();
    assert!(refused.contains("rpw atualizar"), "{refused}");
    assert!(ci.rebuild(JOB, 1, Some("rui")).is_err());
}

#[test]
fn the_live_channel_hears_of_a_new_version_and_an_older_agent_is_marked() {
    let (_disk, ci, _) = server("atualiza-vivo", Casa::new(InstalledBy::Installer));
    let heard = Arc::new(Mutex::new(Vec::new()));
    let hearing = heard.clone();
    let _watch = LiveWatch::start(ci.clone(), Duration::from_millis(20), move |kind, data| {
        if kind == "update" {
            hearing.lock().expect("a lock").push(data);
        }
    });
    std::thread::sleep(Duration::from_millis(300));
    ci.look_for_update();
    let began = std::time::Instant::now();
    while heard.lock().expect("a lock").is_empty() && began.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let heard = heard.lock().expect("a lock").clone();
    assert_eq!(heard, [json!({ "status": "available", "message": "versão 0.2.0 disponível" })]);

    join(&ci, "mesa", &["linux"]);
    ci.agent_hello("mesa", &Hello { version: "0.1.8".to_owned(), ..hello("s1", &["linux"]) })
        .expect("a hello");
    join(&ci, "casa", &["linux"]);
    ci.agent_hello("casa", &Hello { version: "0.1.9".to_owned(), ..hello("s2", &["linux"]) })
        .expect("a hello");
    let machines = ci.machines(1, "0.1.9").expect("the machines");
    let wanted = |name: &str| {
        machines.iter().find(|machine| machine.name == name).expect("there").wanted_version.clone()
    };
    assert_eq!(wanted("mesa").as_deref(), Some("0.1.9"));
    assert_eq!(wanted("casa"), None);
}
