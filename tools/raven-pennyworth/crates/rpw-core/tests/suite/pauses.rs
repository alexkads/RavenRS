//! Machines somebody stopped (#1217): they take nothing new, what runs there goes on, a pause ends by
//! itself, and only an administrator does it.

use std::sync::Arc;

use ravenrs_app_server::{ApiRequest, ApiResponse};
use ravenrs_flows::ManualClock;
use rpw_core::agents::{Hello, MachineState, PauseOrder};
use rpw_core::panel::PanelOptions;
use rpw_core::{Ci, CiOptions, MemorySecrets, api};
use rpw_plugin_api::BuildStatus;
use serde_json::{Value, json};

use crate::agents::{PASSWORD, core, hello, job, join};
use crate::common::OnDisk;

const MIN: i64 = 60_000;

fn says(ci: &Ci, name: &str, running: &[String]) {
    let free = u32::from(running.is_empty());
    let hello = Hello { running: running.to_vec(), free, ..hello("s1", &["linux"]) };
    ci.agent_hello(name, &hello).expect("a hello");
}

fn with(disk: &OnDisk, clock: &ManualClock, agents: &[&str]) -> Ci {
    let ci = core(disk, Some(clock));
    for name in agents {
        join(&ci, name, &["linux"]);
        says(&ci, name, &[]);
    }
    ci
}

fn pause(minutes: u64) -> PauseOrder {
    PauseOrder {
        state: MachineState::Paused,
        minutes: Some(minutes),
        reason: Some("atualizando".to_owned()),
        ..PauseOrder::default()
    }
}

fn one(ci: &Ci, name: &str) -> u64 {
    job(ci, name, json!({ "agent": "linux", "steps": [{}] }))
}

fn why(ci: &Ci, job: &str, number: u64) -> String {
    ci.waiting_for(job, number).expect("why").why
}

#[test]
fn a_paused_machine_takes_nothing_until_its_time_and_then_does_by_itself() {
    let disk = OnDisk::new("pausa-prazo");
    let clock = ManualClock::at(1_000_000);
    let ci = with(&disk, &clock, &["casa"]);
    let held = ci.hold_machine("casa", &pause(15), "alex").expect("paused");
    assert_eq!((held.machine.as_str(), held.state), ("casa", MachineState::Paused));
    let number = one(&ci, "apps/site");
    ci.tick_agents();
    assert!(ci.agent_take("casa").expect("looked").is_none());
    let said = why(&ci, "apps/site", number);
    assert!(
        said.starts_with("a máquina casa está pausada até ") && said.ends_with("(atualizando, alex)"),
        "{said}"
    );
    let machines = ci.machines(0, "0").expect("machines");
    let casa = machines.iter().find(|m| m.name == "casa").expect("casa");
    assert!(casa.online && !casa.idle && casa.free == 0, "{casa:?}");
    assert_eq!(casa.state, MachineState::Paused);
    assert_eq!(casa.pause.as_ref().and_then(|p| p.until_ms), Some(1_000_000 + 15 * MIN));

    for _ in 0..90 {
        clock.advance(10_000);
        says(&ci, "casa", &[]);
        ci.tick_agents();
    }
    assert_eq!(ci.machine_pause("casa"), None);
    assert!(ci.agent_take("casa").expect("looked").is_some());
}

#[test]
fn what_runs_on_a_machine_goes_on_when_it_is_stopped() {
    let disk = OnDisk::new("pausa-segue");
    let clock = ManualClock::at(1_000_000);
    let ci = with(&disk, &clock, &["casa"]);
    let first = one(&ci, "apps/site");
    let task = ci.agent_take("casa").expect("looked").expect("a build");
    let run = task.lease.id.clone();
    for state in [MachineState::Off, MachineState::Maintenance] {
        let order = PauseOrder { state, ..PauseOrder::default() };
        assert!(ci.hold_machine("casa", &order, "alex").expect("stopped").again.is_empty());
    }
    let second = one(&ci, "apps/site");
    clock.advance(10_000);
    says(&ci, "casa", std::slice::from_ref(&run));
    ci.tick_agents();
    assert_eq!(ci.build("apps/site", first).expect("the build").status, BuildStatus::Running);
    assert!(ci.agent_steps("casa", &run, &[]).expect("asked").held);
    assert_eq!(why(&ci, "apps/site", second), "a máquina casa está em manutenção (alex)");
    assert_eq!(ci.resume_machine("casa", "ana").expect("on").state, MachineState::Active);
    ci.resume_machine("casa", "ana").expect("it already was");
    says(&ci, "casa", &[]);
    assert!(ci.agent_take("casa").expect("looked").is_some());
}

#[test]
fn what_is_cancelled_with_a_pause_goes_to_another_machine() {
    let disk = OnDisk::new("pausa-cancela");
    let clock = ManualClock::at(1_000_000);
    let ci = with(&disk, &clock, &["casa"]);
    let first = one(&ci, "apps/site");
    let run = ci.agent_take("casa").expect("looked").expect("a build").lease.id;
    says(&ci, "casa", std::slice::from_ref(&run));
    let order = PauseOrder { cancel_running: true, ..pause(30) };
    let held = ci.hold_machine("casa", &order, "alex").expect("paused");
    assert_eq!(held.again.len(), 1, "{held:?}");
    let again = held.again[0].again;
    assert_eq!((held.again[0].number, again), (first, first + 1));
    let answer = ci
        .agent_hello("casa", &Hello { running: vec![run.clone()], free: 0, ..hello("s1", &["linux"]) })
        .expect("a hello");
    assert!(
        answer.cancel.iter().any(|c| c.run == run && c.reason.contains("volta como #2"))
            || answer.forget.contains(&run),
        "{answer:?}"
    );
    let back = ci.build("apps/site", again).expect("the new one");
    assert_eq!(back.status, BuildStatus::Queued);
    assert!(back.cause.contains("volta o #1"), "{}", back.cause);

    join(&ci, "mesa", &["linux"]);
    says(&ci, "mesa", &[]);
    ci.tick_agents();
    assert!(ci.agent_take("casa").expect("looked").is_none());
    let task = ci.agent_take("mesa").expect("looked").expect("a build");
    assert_eq!((task.order.job.as_str(), task.order.number), ("apps/site", again));
}

#[test]
fn every_agent_of_a_machine_stops_with_it_and_the_pause_outlives_the_server() {
    let disk = OnDisk::new("pausa-guardada");
    let clock = ManualClock::at(1_000_000);
    {
        let ci = core(&disk, Some(&clock));
        for name in ["um", "dois"] {
            join(&ci, name, &["linux"]);
            let on = Hello { host: Some("casa".to_owned()), ..hello("s1", &["linux"]) };
            ci.agent_hello(name, &on).expect("a hello");
        }
        one(&ci, "apps/site");
        let held = ci.hold_machine("um", &pause(60), "alex").expect("by the name of an agent");
        assert_eq!(held.machine, "casa");
        for name in ["um", "dois"] {
            assert!(ci.agent_take(name).expect("looked").is_none());
            assert!(ci.agent_busy(name).is_some_and(|why| why.contains("a máquina casa está pausada")));
        }
        let unknown =
            ci.hold_machine("nenhuma", &pause(60), "alex").expect_err("no such machine").to_string();
        assert!(unknown.contains("não há máquina nenhuma") && unknown.contains("casa"), "{unknown}");
    }
    let options = CiOptions {
        data_dir: Some(disk.dir.clone()),
        clock: Arc::new(clock.clone()),
        secrets: Arc::new(MemorySecrets::default()),
    };
    let ci = Ci::new(options).expect("the server again");
    assert_eq!(
        ci.machine_pause("casa").map(|p| (p.by, p.state)),
        Some(("alex".to_owned(), MachineState::Paused))
    );
}

#[test]
fn the_servers_own_executors_stop_with_its_machine() {
    let disk = OnDisk::new("pausa-servidor");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    let own = ci.machines(1, "0").expect("machines")[0].name.clone();
    let number = job(&ci, "apps/livre", json!({ "steps": [{}] }));
    ci.hold_machine(&own, &pause(10), "alex").expect("paused");
    assert_eq!(ci.work_once("executor-1").expect("looked"), None);
    ci.resume_machine(&own, "alex").expect("on");
    assert_eq!(ci.work_once("executor-1").expect("ran"), Some(("apps/livre".to_owned(), number)));
}

#[test]
fn only_an_administrator_stops_a_machine_and_the_audit_says_it() {
    let disk = OnDisk::new("pausa-rotas");
    let clock = ManualClock::at(1_000_000);
    let ci = Arc::new(with(&disk, &clock, &["casa"]));
    let users = api::users_file(&disk.dir);
    let mut service = api::service_with(ci.clone(), &users, PanelOptions::default()).expect("the service");
    let mut key = |name: &str| -> String {
        let signed = service.handle(
            ApiRequest::new("POST", "/api/auth/token").json(&json!({ "name": name, "password": PASSWORD })),
        );
        signed.body["token"].as_str().expect("a token").to_owned()
    };
    let (ana, bia) = (key("ana"), key("bia"));
    let mut post = |who: &str, what: &str, body: Value| -> ApiResponse {
        let path = format!("/api/ci/agents/casa/{what}");
        service.handle(ApiRequest::new("POST", &path).bearer(who).json(&body))
    };
    for what in ["pause", "off", "maintenance", "resume"] {
        assert_eq!(post(&bia, what, json!({ "minutes": 5 })).status, 403, "{what}");
    }
    let no_end = post(&ana, "pause", json!({ "reason": "x" }));
    assert!(no_end.status == 400 && no_end.body.to_string().contains("use Desligar"), "{no_end:?}");
    let too_long = post(&ana, "pause", json!({ "minutes": 7 * 24 * 60 + 1 }));
    assert!(too_long.status == 400 && too_long.body.to_string().contains("use Desligar"), "{too_long:?}");
    let done = post(&ana, "pause", json!({ "minutes": 30, "reason": "atualizando" }));
    assert_eq!((done.status, &done.body["state"]), (200, &json!("paused")), "{done:?}");
    assert_eq!(done.body["pause"]["by"], "ana");
    assert_eq!(post(&ana, "resume", json!({})).body["state"], "active");
    assert_eq!(post(&ana, "pause", json!({ "minutes": 1 })).status, 200);
    clock.advance(MIN);
    ci.tick_agents();

    let audit = service.handle(ApiRequest::new("GET", "/api/ci/audit").bearer(&ana));
    let lines: Vec<(String, String)> = audit
        .body
        .as_array()
        .expect("lines")
        .iter()
        .map(|line| {
            let text = |field: &str| line[field].as_str().unwrap_or_default().to_owned();
            (text("who"), text("what"))
        })
        .collect();
    let has = |who: &str, what: &str| lines.iter().any(|(w, said)| w == who && said.contains(what));
    assert!(has("ana", "deixou a máquina casa pausada até"), "{lines:?}");
    assert!(has("ana", "retomou a máquina casa"), "{lines:?}");
    assert!(has("rpw", "acabou a pausa de ana: retomou a máquina casa"), "{lines:?}");
}

#[test]
fn the_cards_say_what_each_machine_does_and_only_an_administrator_acts() {
    let disk = OnDisk::new("cartoes");
    let clock = ManualClock::at(1_800_000_000_000);
    let ci = Arc::new(with(&disk, &clock, &["casa", "mesa"]));
    let number = one(&ci, "apps/site");
    ci.tick_agents();
    let order = PauseOrder { until: Some("ontem".to_owned()), ..pause(30) };
    let order = PauseOrder { minutes: None, ..order };
    assert!(ci.hold_machine("mesa", &order, "alex").is_err(), "an hour that is none");
    ci.hold_machine("mesa", &pause(30), "alex").expect("paused");
    let task = ci.agent_take("casa").expect("looked").expect("the build");
    says(&ci, "casa", std::slice::from_ref(&task.lease.id));

    let deck = ci.machine_cards(0, "0", true).expect("the cards");
    assert_eq!(deck.summary.as_deref(), Some("2 máquinas, 1 ocupada, 1 parada por alguém."));
    let [casa, mesa] = deck.cards.as_slice() else { panic!("{deck:#?}") };
    assert_eq!((casa.name.as_str(), casa.group.as_str()), ("casa", "busy"));
    assert_eq!(casa.mark.text, "Ocupada · 1 de 1");
    assert_eq!(casa.lines[0].build, Some(("apps/site".to_owned(), number)));
    assert_eq!((mesa.group.as_str(), mesa.mark.text.as_str()), ("paused", "Pausada"));
    let (title, text, action) = mesa.notice.clone().expect("why it is stopped");
    assert!(title.starts_with("Volta às ") && title.ends_with("em 30 min"), "{title}");
    assert!(text.starts_with("atualizando · alex, às "), "{text}");
    assert_eq!(action.map(|action| action.label).as_deref(), Some("Retomar agora"));

    // One that says nothing for long is away, in red, with the build it held.
    clock.advance(40_000);
    let deck = ci.machine_cards(0, "0", false).expect("the cards");
    assert_eq!(deck.summary.as_deref(), Some("2 máquinas, 1 parada por alguém. Uma está fora do ar."));
    assert_eq!(deck.cards[0].group, "away");
    assert_eq!(deck.cards[0].lines[0].text, "Sem sinal há 40 s");
    assert!(deck.cards[0].lines[1].text.contains("rodava quando ela caiu"), "{deck:#?}");
    assert!(deck.cards.iter().all(|card| card.actions.is_empty()), "who does not administer acts on none");
    assert!(deck.cards[1].notice.as_ref().is_some_and(|(.., action)| action.is_none()));

    let users = api::users_file(&disk.dir);
    let mut service = api::service_with(ci, &users, PanelOptions::default()).expect("the service");
    let signed = service.handle(
        ApiRequest::new("POST", "/api/auth/token").json(&json!({ "name": "bia", "password": PASSWORD })),
    );
    let bia = signed.body["token"].as_str().expect("a token").to_owned();
    let mut get = |path: &str| service.handle(ApiRequest::new("GET", path).bearer(&bia)).status;
    assert_eq!((get("/api/ci/fleet/cards"), get("/api/ci/machines/new")), (200, 403));
}
