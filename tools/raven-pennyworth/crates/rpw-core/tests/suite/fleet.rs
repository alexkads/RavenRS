//! The machines that run builds (#1215): which of them a build goes to, why it waits, what each
//! one is doing, and the other servers this one reads.

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ravenrs_app_server::ApiRequest;
use ravenrs_flows::ManualClock;
use rpw_core::agents::Hello;
use rpw_core::config::ServerConfig;
use rpw_core::fleet::{Fleet, FleetMachine, MachineKind, RemoteServer};
use rpw_core::machines::{IdleRule, Machine};
use rpw_core::panel::PanelOptions;
use rpw_core::{Ci, MemorySecrets, api};
use rpw_plugin_api::{Activity, BuildStatus};
use serde_json::{Value, json};

use crate::agents::{PASSWORD, core, core_with, hello, job, join};
use crate::common::OnDisk;

/// A machine with ten CPUs at `load` for each, and half its memory free.
fn machine(load: f64) -> Machine {
    Machine {
        load1: Some(load * 10.0),
        cpus: Some(10),
        mem_free_bytes: Some(8 << 30),
        mem_total_bytes: Some(16 << 30),
        ..Machine::default()
    }
}

/// The hello of an agent of a machine at `load`, as the agent makes it by its rule.
fn at_load(load: f64) -> Hello {
    let machine = machine(load);
    let busy_reason = IdleRule::default().why_busy(&machine);
    Hello {
        free: u32::from(busy_reason.is_none()),
        machine: Some(machine),
        busy_reason,
        ..hello("s1", &["linux"])
    }
}

fn says(ci: &Ci, name: &str, hello: &Hello) {
    ci.agent_hello(name, hello).expect("a hello");
}

fn linux(steps: Value) -> Value {
    json!({ "agent": "linux", "steps": steps })
}

fn named<'m>(machines: &'m [FleetMachine], name: &str) -> &'m FleetMachine {
    machines.iter().find(|machine| machine.name == name).expect("the machine")
}

fn activity(words: &str) -> Activity {
    serde_json::from_value(json!({
        "processes": 3, "top": [], "cpu_pct": 120, "rss_bytes": 1, "last_line_s": 0,
        "files_60s": null, "busiest_dir": null, "brief": words, "words": words
    }))
    .expect("an activity")
}

#[test]
fn a_build_goes_to_the_idlest_machine_and_never_to_a_busy_one() {
    let disk = OnDisk::new("frota-ociosa");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    for name in ["mac", "casa", "win11"] {
        join(&ci, name, &["linux"]);
    }
    says(&ci, "mac", &at_load(4.6));
    says(&ci, "win11", &at_load(0.5));
    says(&ci, "casa", &at_load(0.1));
    let number = job(&ci, "apps/site", linux(json!([{}])));

    assert!(ci.agent_take("mac").expect("looked").is_none(), "over the load");
    assert_eq!(ci.agent_busy("mac").as_deref(), Some("mac carga 4,6/CPU"));
    assert!(ci.agent_take("win11").expect("looked").is_none(), "there is an idler one");
    assert_eq!(ci.agent_busy("win11"), None);
    let task = ci.agent_take("casa").expect("looked").expect("a build");
    assert_eq!((task.order.job.as_str(), task.order.number), ("apps/site", number));

    let on = ci.build("apps/site", number).expect("the build").machine.expect("where it runs");
    assert_eq!((on.name.as_str(), on.host.as_str(), on.cpus), ("casa", "casa", Some(10)));
    assert_eq!((on.load_start, on.load_now), (Some(0.1), Some(0.1)));

    // The highest load while it ran stays with it once it is over.
    let run = task.lease.id.clone();
    let running = |load| Hello { running: vec![run.clone()], free: 0, ..at_load(load) };
    says(&ci, "casa", &running(0.9));
    says(&ci, "casa", &running(0.3));
    let on = ci.build("apps/site", number).expect("the build").machine.expect("where it runs");
    assert_eq!((on.load_start, on.load_peak, on.load_now), (Some(0.1), Some(0.9), Some(0.3)));
}

#[test]
fn a_build_the_idlest_machine_does_not_take_is_offered_to_the_next() {
    let disk = OnDisk::new("frota-seguinte");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    for (name, load) in [("casa", 0.1), ("mac", 0.5)] {
        join(&ci, name, &["linux"]);
        says(&ci, name, &at_load(load));
    }
    job(&ci, "apps/site", linux(json!([{}])));
    assert!(ci.agent_take("mac").expect("looked").is_none(), "offered to the casa");
    clock.advance(9_000);
    assert!(ci.agent_take("mac").expect("looked").is_none(), "it still has a second");
    clock.advance(1_000);
    assert!(ci.agent_take("mac").expect("looked").is_some(), "its turn");
    assert!(ci.agent_take("casa").expect("looked").is_none(), "taken once");
}

#[test]
fn with_every_machine_busy_a_build_waits_says_why_and_leaves_when_one_is_free() {
    let disk = OnDisk::new("frota-ocupada");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    for (name, load) in [("casa", 0.9), ("mac", 4.6)] {
        join(&ci, name, &["linux"]);
        says(&ci, name, &at_load(load));
    }
    let number = job(&ci, "apps/site", linux(json!([{}])));
    ci.tick_agents();
    let why = || ci.waiting_for("apps/site", number).expect("why").why;
    assert_eq!(why(), "esperando máquina ociosa: casa carga 0,90/CPU, mac carga 4,6/CPU");
    let fleet = ci.fleet(1, "0.1.21").expect("the fleet");
    assert_eq!(fleet.queue[0].why, why());
    for name in ["casa", "mac"] {
        assert!(ci.agent_take(name).expect("looked").is_none());
        let seen = named(&fleet.machines, name);
        assert!(seen.online && !seen.idle && seen.free == 0, "{seen:?}");
    }

    clock.advance(5_000);
    says(&ci, "casa", &at_load(0.69));
    ci.tick_agents();
    assert_eq!(why(), "indo para casa");
    assert!(ci.agent_take("casa").expect("looked").is_some(), "free again, with no one asking");
}

#[test]
fn an_agent_with_no_room_is_told_apart_from_one_of_a_busy_machine() {
    let disk = OnDisk::new("frota-cheia");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    for (name, load) in [("casa", 0.1), ("mac", 4.6)] {
        join(&ci, name, &["linux"]);
        says(&ci, name, &at_load(load));
    }
    job(&ci, "apps/um", linux(json!([{}])));
    let first = ci.agent_take("casa").expect("looked").expect("a build");
    says(&ci, "casa", &Hello { running: vec![first.lease.id], free: 0, ..at_load(0.2) });
    let second = job(&ci, "apps/dois", linux(json!([{}])));
    assert_eq!(
        ci.waiting_for("apps/dois", second).expect("why").why,
        "esperando máquina ociosa: casa sem executor livre, mac carga 4,6/CPU"
    );
}

#[test]
fn an_agent_that_tells_nothing_of_its_machine_goes_on_taking_builds() {
    let disk = OnDisk::new("frota-antiga");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    join(&ci, "antigo", &["linux"]);
    job(&ci, "apps/site", linux(json!([{}])));
    assert!(ci.agent_take("antigo").expect("looked").is_some());
    let machines = ci.machines(0, "").expect("the machines");
    let old = named(&machines, "antigo");
    assert_eq!((old.kind, old.load_per_cpu, old.online), (MachineKind::Agent, None, true));
}

#[test]
fn a_machine_that_went_quiet_keeps_its_build_in_view_with_the_time_it_has_left() {
    let disk = OnDisk::new("frota-quieta");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    join(&ci, "casa", &["linux"]);
    says(&ci, "casa", &at_load(0.1));
    let number = job(&ci, "apps/site", linux(json!([{}])));
    let run = ci.agent_take("casa").expect("looked").expect("a build").lease.id;
    says(&ci, "casa", &Hello { running: vec![run], free: 0, ..at_load(0.4) });

    clock.advance(31_000);
    let machines = ci.machines(1, "0.1.21").expect("the machines");
    let casa = named(&machines, "casa");
    assert!(!casa.online && !casa.idle);
    assert_eq!(casa.why.as_deref(), Some("sem resposta há 31 s"));
    assert_eq!((casa.builds[0].job.as_str(), casa.builds[0].number), ("apps/site", number));
    let grace = rpw_core::agents::DEFAULT_GRACE_MS;
    assert_eq!(casa.grace_ms_left, Some(grace - 31_000));
    assert_eq!(ci.build("apps/site", number).expect("the build").status, BuildStatus::Running);
}

#[test]
fn the_last_hour_of_a_machine_comes_in_slices_of_five_minutes() {
    let disk = OnDisk::new("frota-hora");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    join(&ci, "casa", &["linux"]);
    says(&ci, "casa", &at_load(0.2));
    clock.advance(60_000);
    says(&ci, "casa", &at_load(0.6));
    clock.advance(240_000);
    says(&ci, "casa", &at_load(1.5));

    let detail = ci.machine("casa", 1, "0.1.21").expect("the machine");
    let slices: Vec<_> = detail
        .last_hour
        .iter()
        .map(|slice| (slice.from_ms, slice.load_per_cpu.as_ref().map(|load| (load.min, load.max))))
        .collect();
    assert_eq!(slices, [(900_000, Some((0.2, 0.6))), (1_200_000, Some((1.5, 1.5)))]);

    clock.advance(61 * 60_000);
    says(&ci, "casa", &at_load(0.3));
    assert_eq!(ci.machine("casa", 1, "").expect("the machine").last_hour.len(), 1, "only the last hour");
    let unknown = ci.machine("balcao", 1, "").expect_err("no such machine").to_string();
    assert!(unknown.contains("não há máquina balcao") && unknown.contains("casa"), "{unknown}");
}

#[test]
fn agents_of_one_machine_are_one_machine() {
    let disk = OnDisk::new("frota-junta");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    for name in ["frota-casa-a1", "frota-casa-b2"] {
        join(&ci, name, &["linux"]);
        says(&ci, name, &Hello { host: Some("casa".into()), ..at_load(0.1) });
    }
    let machines = ci.machines(1, "0.1.21").expect("the machines");
    let casa = named(&machines, "casa");
    assert_eq!(casa.agents, ["frota-casa-a1", "frota-casa-b2"]);
    assert_eq!((casa.executors, casa.free), (2, 2));
    assert_eq!(ci.machine("frota-casa-b2", 1, "").expect("by its agent").machine.name, "casa");
    assert_eq!(machines[0].kind, MachineKind::Server, "its own first");
    assert_eq!(machines[0].version.as_deref(), Some("0.1.21"));
}

#[test]
fn what_a_step_on_an_agent_does_comes_with_its_hello_and_goes_when_it_ends() {
    let disk = OnDisk::new("frota-atividade");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    join(&ci, "casa", &["linux"]);
    says(&ci, "casa", &at_load(0.1));
    let number = job(&ci, "apps/site", linux(json!([{}])));
    let run = ci.agent_take("casa").expect("looked").expect("a build").lease.id;
    let doing = [("s1".to_owned(), activity("3 processos · CPU 120%"))];
    let running = Hello { running: vec![run.clone()], free: 0, ..at_load(0.2) };
    says(&ci, "casa", &Hello { activity: [(run, doing.into())].into(), ..running.clone() });

    let step = || ci.stages("apps/site", number).expect("stages")[0].steps[0].activity.clone();
    assert_eq!(step().expect("an activity").words, "3 processos · CPU 120%");
    let machines = ci.machines(1, "").expect("the machines");
    let words = named(&machines, "casa").builds[0].activity.clone().expect("what it does");
    assert!(words.ends_with("3 processos · CPU 120%"), "{words}");

    says(&ci, "casa", &running);
    assert_eq!(step(), None, "the step ended");
}

/// A server that answers `status` and `body` to every request; what it was asked is kept.
struct FakeServer {
    url: String,
    asked: Arc<Mutex<Vec<String>>>,
}

impl FakeServer {
    fn new(status: u16, body: String) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let url = format!("http://{}", listener.local_addr().expect("an address"));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&asked);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut text = Vec::new();
                let mut part = [0_u8; 1024];
                while !text.windows(4).any(|end| end == b"\r\n\r\n") {
                    match stream.read(&mut part) {
                        Ok(read) if read > 0 => text.extend_from_slice(&part[..read]),
                        _ => break,
                    }
                }
                kept.lock().expect("lock").push(String::from_utf8_lossy(&text).into_owned());
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        Self { url, asked }
    }
}

fn remote(name: &str, url: &str) -> RemoteServer {
    RemoteServer { name: name.into(), url: url.into(), key: "leitor".into() }
}

/// The fleet once `ready` is so of it, asked again as the watch asks.
fn until(ci: &Ci, ready: impl Fn(&Fleet) -> bool) -> Fleet {
    let limit = Instant::now() + Duration::from_secs(20);
    loop {
        ci.ask_remote_servers().expect("asked");
        let fleet = ci.fleet(1, "0.1.21").expect("the fleet");
        if ready(&fleet) || Instant::now() > limit {
            return fleet;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn other_servers_are_read_and_one_that_is_down_holds_nothing_back() {
    let disk = OnDisk::new("frota-servidores");
    let clock = ManualClock::at(1_000_000);
    let secrets = MemorySecrets([("leitor".to_owned(), "rvk_leitor".to_owned())].into());
    let ci = core_with(&disk, Some(&clock), secrets);
    let there = json!({
        "machines": [{ "name": "oficina", "online": true, "idle": false, "load1": 5.0, "cpus": 10,
            "load_per_cpu": 0.5, "builds": [{ "job": "loja/testes", "number": 7, "objective": "conferir o caixa" }] }],
        "queue": [{ "job": "loja/pacote", "number": 8, "why": "espera um executor livre" }],
        "servers": [{ "name": "outro", "url": "http://outro", "online": true }]
    });
    let up = FakeServer::new(200, there.to_string());
    let refuses = FakeServer::new(403, "{}".into());
    let down = {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        format!("http://{}", listener.local_addr().expect("an address"))
    };
    // It takes the connection and never answers.
    let hangs = TcpListener::bind("127.0.0.1:0").expect("a port");
    let hanging = format!("http://{}", hangs.local_addr().expect("an address"));
    let servers = [
        remote("casa", &up.url),
        remote("recusa", &refuses.url),
        remote("fora", &down),
        remote("mudo", &hanging),
    ];
    ci.set_remote_servers(&servers).expect("kept");

    let began = Instant::now();
    let fleet = until(&ci, |fleet| {
        fleet
            .servers
            .iter()
            .filter(|server| server.name != "mudo")
            .all(|server| server.why.as_deref() != Some("ainda sem a primeira resposta"))
    });
    assert!(began.elapsed() < Duration::from_secs(4), "the one that hangs holds nothing back");
    let server = |name: &str| fleet.servers.iter().find(|server| server.name == name).expect("the server");

    let casa = server("casa");
    assert!(casa.online && casa.why.is_none(), "{casa:?}");
    assert_eq!(casa.machines[0].name, "oficina");
    assert_eq!(casa.machines[0].load.load1, Some(5.0));
    assert_eq!(casa.machines[0].builds[0].objective.as_deref(), Some("conferir o caixa"));
    assert_eq!(casa.queue[0].job, "loja/pacote");
    let refused = server("recusa");
    assert!(refused.online, "it answered");
    assert!(refused.why.as_deref().is_some_and(|why| why.contains("chave de leitor")), "{refused:?}");
    let gone = server("fora");
    assert!(!gone.online && gone.why.as_deref().is_some_and(|w| w.starts_with("sem resposta")), "{gone:?}");
    assert!(!server("mudo").online);
    assert_eq!(fleet.machines[0].kind, MachineKind::Server, "its own machines are there all the same");

    let asked = up.asked.lock().expect("lock").clone();
    assert!(!asked.is_empty());
    for request in asked {
        assert!(request.starts_with("GET /api/ci/fleet "), "only read: {request}");
        assert!(request.to_lowercase().contains("authorization: bearer rvk_leitor"), "{request}");
    }
}

#[test]
fn a_server_that_stops_answering_stays_in_view_with_what_it_last_said() {
    let disk = OnDisk::new("frota-parou");
    let clock = ManualClock::at(1_000_000);
    let secrets = MemorySecrets([("leitor".to_owned(), "rvk_leitor".to_owned())].into());
    let ci = core_with(&disk, Some(&clock), secrets);
    let up = FakeServer::new(200, json!({ "machines": [{ "name": "oficina" }], "queue": [] }).to_string());
    ci.set_remote_servers(&[remote("casa", &up.url)]).expect("kept");
    until(&ci, |fleet| fleet.servers[0].online);

    // The same server, now at an address no one answers.
    let gone = {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        format!("http://{}", listener.local_addr().expect("an address"))
    };
    ci.set_remote_servers(&[remote("casa", &gone)]).expect("kept");
    clock.advance(41_000);
    let fleet = until(&ci, |fleet| !fleet.servers[0].online);
    let why = fleet.servers[0].why.clone().expect("why");
    assert!(why.starts_with("sem resposta há 41 s: "), "{why}");
    assert_eq!(fleet.servers[0].machines[0].name, "oficina");

    ci.set_remote_servers(&[]).expect("kept");
    assert!(ci.fleet(1, "").expect("the fleet").servers.is_empty());
}

#[test]
fn a_reader_sees_the_fleet_and_changes_nothing() {
    let disk = OnDisk::new("frota-rotas");
    let ci = Arc::new(core(&disk, None));
    join(&ci, "casa", &["linux"]);
    says(&ci, "casa", &at_load(0.1));
    let number = job(&ci, "apps/site", linux(json!([{}])));
    let options = PanelOptions { executors: 1, version: "0.1.21".into(), ..PanelOptions::default() };
    let users = api::users_file(&disk.dir);
    let mut service = api::service_with(ci.clone(), &users, options).expect("the service");
    let signed = service.handle(
        ApiRequest::new("POST", "/api/auth/token").json(&json!({ "name": "bia", "password": PASSWORD })),
    );
    let bia = signed.body["token"].as_str().expect("a token").to_owned();

    for path in ["/api/ci/machines", "/api/ci/fleet"] {
        assert_eq!(service.handle(ApiRequest::new("GET", path)).status, 401, "{path}");
        assert_eq!(service.handle(ApiRequest::new("GET", path).bearer(&bia)).status, 200, "{path}");
    }
    let machine = ApiRequest::new("GET", "/api/ci/machine").query("name", "casa").bearer(&bia);
    let machine = service.handle(machine);
    assert_eq!(machine.status, 200, "{machine:?}");
    assert_eq!(machine.body["load_per_cpu"], json!(0.1));
    assert_eq!(machine.body["last_hour"].as_array().map(Vec::len), Some(1));
    let unknown = ApiRequest::new("GET", "/api/ci/machine").query("name", "nada").bearer(&bia);
    assert_eq!(service.handle(unknown).status, 404);

    // What another server reads this one with cannot change it, nor send this one to other machines.
    let cancel = json!({ "job": "apps/site", "number": number });
    for (path, body) in [
        ("/api/ci/machines/check", json!({})),
        ("/api/ci/cancel", cancel),
        ("/api/ci/agents/templates", json!({ "name": "frota", "launcher": "vivo", "labels": ["linux"] })),
    ] {
        let answer = service.handle(ApiRequest::new("POST", path).bearer(&bia).json(&body));
        assert_eq!(answer.status, 403, "{path}: {answer:?}");
    }
}

#[test]
fn the_answers_about_a_build_say_why_it_waits_and_only_while_it_does() {
    let disk = OnDisk::new("frota-espera");
    let ci = Arc::new(core(&disk, None));
    join(&ci, "mac", &["linux"]);
    says(&ci, "mac", &at_load(4.6));
    let number = job(&ci, "apps/site", linux(json!([{}])));
    ci.tick_agents();
    let mut service = api::service(ci.clone(), &api::users_file(&disk.dir)).expect("the service");
    let signed = service.handle(
        ApiRequest::new("POST", "/api/auth/token").json(&json!({ "name": "bia", "password": PASSWORD })),
    );
    let bia = signed.body["token"].as_str().expect("a token").to_owned();
    let mut get = |path: &str| {
        let request = ApiRequest::new("GET", path).query("job", "apps/site").bearer(&bia);
        let answer = service.handle(request.query("number", &number.to_string()));
        assert_eq!(answer.status, 200, "{path}: {answer:?}");
        answer.body
    };

    let why = "esperando máquina ociosa: mac carga 4,6/CPU";
    assert_eq!(get("/api/ci/build")["waiting"]["why"], why);
    assert_eq!(get("/api/ci/queue")[0]["waiting"]["why"], why);
    assert_eq!(get("/api/ci/build/summary")["waiting"], why);

    says(&ci, "mac", &at_load(0.1));
    ci.tick_agents();
    assert!(ci.agent_take("mac").expect("looked").is_some());
    let build = get("/api/ci/build");
    assert!(build["waiting"].is_null(), "{build}");
    assert_eq!(build["build"]["machine"]["name"], "mac");
    let summary = get("/api/ci/build/summary");
    assert!(summary.get("waiting").is_none_or(Value::is_null), "{summary}");
    assert_eq!(summary["machine"]["name"], "mac");
}

#[test]
fn the_other_servers_come_from_the_file_of_the_server() {
    let disk = OnDisk::new("frota-arquivo");
    let ci = core(&disk, None);
    let text = r#"
        [[remote_servers]]
        name = "casa"
        url = "http://casa:8090"
        key = "rpw-casa"
    "#;
    let config = ServerConfig::parse(text).expect("read");
    assert_eq!(config.remote_servers.len(), 1);
    let done = ci.apply_config(&config, false).expect("applied");
    assert!(format!("{done:?}").contains("casa"), "{done:?}");
    assert_eq!(ci.remote_servers().expect("kept"), config.remote_servers);
    // A file that says nothing of them leaves them, and one that removes takes them away.
    let empty = ServerConfig::parse("").expect("read");
    ci.apply_config(&empty, false).expect("applied");
    assert_eq!(ci.remote_servers().expect("kept").len(), 1);
    ci.apply_config(&empty, true).expect("applied");
    assert_eq!(ci.remote_servers().expect("kept").len(), 0);
    assert!(ServerConfig::parse("[[remote_servers]]\nname = \"x\"\nurl = \"x\"\nkey = \"k\"").is_err());
}

#[test]
fn the_templates_of_agents_come_from_the_file_of_the_server() {
    let disk = OnDisk::new("modelos-arquivo");
    let ci = core(&disk, None);
    let file = |names: &[&str], agents: u32| {
        let text: String = names
            .iter()
            .map(|name| {
                format!(
                    "[[agent_templates]]\nname = \"{name}\"\nlabels = [\"linux\"]\nlauncher = \"vivo\"\n\
                     max_agents = {agents}\nsettings = {{ host = \"casa\" }}\n"
                )
            })
            .collect();
        ServerConfig::parse(&text).expect("read")
    };
    let names = || -> Vec<String> {
        ci.agent_templates().expect("the templates").into_iter().map(|template| template.name).collect()
    };
    let done = ci.apply_config(&file(&["frota", "mac"], 1), false).expect("applied");
    assert_eq!(done, ["modelo de agente frota: criado", "modelo de agente mac: criado"]);
    assert_eq!(names(), ["frota", "mac"]);
    let kept = &ci.agent_templates().expect("the templates")[0];
    assert_eq!((kept.executors, kept.max_agents, kept.idle_ms), (1, 1, 600_000), "what it does not say");
    assert!(ci.apply_config(&file(&["frota", "mac"], 1), false).expect("applied").is_empty(), "as it is");

    let done = ci.apply_config(&file(&["frota"], 3), false).expect("applied");
    assert_eq!(done[0], "modelo de agente frota: mudado");
    assert!(done[1].starts_with("modelo de agente mac: fora do arquivo; fica"), "{done:?}");
    assert_eq!(names(), ["frota", "mac"]);

    // A file that says none leaves the ones made by command, even when it removes the rest.
    let empty = ServerConfig::parse("").expect("read");
    assert!(ci.apply_config(&empty, true).expect("applied").is_empty());
    assert_eq!(names(), ["frota", "mac"]);
    let done = ci.apply_config(&file(&["frota"], 3), true).expect("applied");
    assert_eq!(done, ["modelo de agente mac: removido"]);
    assert_eq!(names(), ["frota"]);

    // As everything else of the file, a field it does not know and a name said twice are refused.
    let wrong = "[[agent_templates]]\nname = \"a\"\nlabels = [\"x\"]\nlauncher = \"vivo\"\nmaquinas = 2\n";
    let why = ServerConfig::parse(wrong).expect_err("an unknown field").to_string();
    assert!(why.contains("maquinas"), "{why}");
    let one = "[[agent_templates]]\nname = \"a\"\nlabels = [\"x\"]\nlauncher = \"vivo\"\n";
    let why = ServerConfig::parse(&format!("{one}{one}")).expect_err("twice").to_string();
    assert!(why.contains("aparece duas vezes"), "{why}");
}
