//! Which builds of the queue run together (#1162): by what they weigh, by how the machine is, and with
//! nobody waiting for good.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ravenrs_app_server::ApiRequest;
use ravenrs_flows::ManualClock;
use rpw_core::agents::Hello;
use rpw_core::capacity::{Capacity, MemoryGroup, Pressure, Reading, Rules};
use rpw_core::config::ServerConfig;
use rpw_core::machines::Machine;
use rpw_core::panel::PanelOptions;
use rpw_core::{Ci, Executors, JobSpec, api};
use rpw_plugin_api::testing::FakeLines;
use rpw_plugin_api::{
    BuildRequest, BuildStatus, CiPlugin, FormatError, Pipeline, PipelineFormat, ROLE_RUN, Resources,
};
use serde_json::{Value, json};

use crate::agents::{PASSWORD, core, hello, job, join};
use crate::common::{OnDisk, ready};

const GB: u64 = 1 << 30;

/// The pipelines of `fake-lines` with their weight first: `8;6;Espera: ~60000` takes 8 cores and 6 GB.
struct Weighed;

impl PipelineFormat for Weighed {
    fn id(&self) -> &str {
        "com-peso"
    }
    fn file_names(&self) -> Vec<String> {
        Vec::new()
    }
    fn read(&self, job: &str, text: &str) -> Result<Pipeline, Vec<FormatError>> {
        let mut parts = text.splitn(3, ';');
        let mut number = || parts.next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
        let (cpu, gb) = (number(), number());
        let mut pipeline = FakeLines.read(job, parts.next().unwrap_or_default())?;
        let memory_bytes = Some(u64::from(gb) * GB);
        pipeline.resources = vec![Resources { when: None, cpu: Some(cpu), memory_bytes }];
        Ok(pipeline)
    }
}

struct Weights;

impl ravenrs_app::Module for Weights {
    fn name(&self) -> &str {
        "pesos"
    }
    fn manifest(&self) -> ravenrs_app::ModuleManifest {
        ravenrs_app::ModuleManifest::new().version("1.0.0").unwrap_or_default()
    }
}

impl CiPlugin for Weights {
    fn pipeline_formats(&self) -> Vec<Arc<dyn PipelineFormat>> {
        vec![Arc::new(Weighed)]
    }
}

fn weighing() -> Arc<Ci> {
    let ci = ready();
    ci.add_plugin(Arc::new(Weights));
    ci.apply_plugins().expect("on");
    Arc::new(ci)
}

/// A job that takes `cpu` cores and stays until it is cancelled; its first build.
fn long(ci: &Ci, name: &str, cpu: u32) {
    ci.save_job(JobSpec::new(name, "com-peso", format!("{cpu};0;Espera: ~60000"))).expect("saved");
    ci.request_build(BuildRequest::new(name, "teste")).expect("asked");
}

fn until(what: &str, mut holds: impl FnMut() -> bool) {
    let began = Instant::now();
    while !holds() {
        assert!(began.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn status(ci: &Ci, job: &str) -> BuildStatus {
    ci.build(job, 1).expect("the build").status
}

fn eight_cores() -> Rules {
    Rules { capacity: Some(Capacity { cpu: 8, memory_bytes: 12 * GB }), ..Rules::default() }
}

#[test]
fn what_fits_runs_together_and_the_rest_waits_saying_it_does_not() {
    let ci = weighing();
    ci.set_rules(eight_cores());
    for (name, cpu) in [("seis", 6), ("dois", 2), ("outro", 2)] {
        long(&ci, name, cpu);
    }
    let executors = Executors::start(ci.clone(), 8, Duration::from_millis(10));
    until("six and two run", || {
        status(&ci, "seis") == BuildStatus::Running && status(&ci, "dois") == BuildStatus::Running
    });
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(status(&ci, "outro"), BuildStatus::Queued);
    let why = ci.waiting_for("outro", 1).expect("why").why;
    assert_eq!(why, "não cabe: pede 2 núcleos, não sobra nenhum");
    let view = ci.capacity_view().expect("the view");
    assert_eq!((&view["machines"][0]["cpu"], &view["machines"][0]["cpu_used"]), (&json!(8), &json!(8)));

    ci.cancel("dois", 1, "chega").expect("cancelled");
    until("the other goes in", || status(&ci, "outro") == BuildStatus::Running);
    assert_eq!(status(&ci, "seis"), BuildStatus::Running);
    for name in ["seis", "outro"] {
        ci.cancel(name, 1, "chega").expect("cancelled");
    }
    executors.stop();
}

#[test]
fn one_larger_than_the_whole_machine_runs_alone_once_it_is_empty() {
    let ci = weighing();
    ci.set_rules(eight_cores());
    long(&ci, "dois", 2);
    let executors = Executors::start(ci.clone(), 4, Duration::from_millis(10));
    until("two run", || status(&ci, "dois") == BuildStatus::Running);
    long(&ci, "enorme", 20);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(status(&ci, "enorme"), BuildStatus::Queued);
    ci.cancel("dois", 1, "chega").expect("cancelled");
    until("alone, it goes", || status(&ci, "enorme") == BuildStatus::Running);
    long(&ci, "um", 1);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(status(&ci, "um"), BuildStatus::Queued);
    for name in ["enorme", "um"] {
        ci.cancel(name, 1, "chega").expect("cancelled");
    }
    executors.stop();
}

#[test]
fn builds_that_keep_coming_do_not_hold_a_large_one_for_good() {
    let ci = weighing();
    // With time to spare the small ones pass the large one.
    ci.set_rules(eight_cores());
    long(&ci, "base", 2);
    let executors = Executors::start(ci.clone(), 8, Duration::from_millis(10));
    until("two run", || status(&ci, "base") == BuildStatus::Running);
    long(&ci, "grande", 8);
    long(&ci, "passa", 2);
    until("a small one passes", || status(&ci, "passa") == BuildStatus::Running);

    // Its time over, nothing goes in before it.
    ci.set_rules(Rules { patience_ms: 0, ..eight_cores() });
    long(&ci, "depois", 2);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(status(&ci, "depois"), BuildStatus::Queued);
    let why = ci.waiting_for("depois", 1).expect("why").why;
    assert_eq!(why, "espera grande #1, que pede 8 núcleos e está na frente há mais tempo");
    for name in ["base", "passa"] {
        ci.cancel(name, 1, "chega").expect("cancelled");
    }
    until("the large one goes", || status(&ci, "grande") == BuildStatus::Running);
    assert_eq!(status(&ci, "depois"), BuildStatus::Queued);
    for name in ["grande", "depois"] {
        ci.cancel(name, 1, "chega").expect("cancelled");
    }
    executors.stop();
}

#[test]
fn over_the_pressure_nothing_starts_and_every_answer_says_the_number() {
    let disk = OnDisk::new("capacidade-pressao");
    let clock = ManualClock::at(1_000_000);
    let ci = Arc::new(core(&disk, Some(&clock)));
    let free = Arc::new(Mutex::new(18 * GB / 10));
    let reads = free.clone();
    ci.set_machine_probe(move || Reading {
        machine: Machine {
            cpus: Some(8),
            mem_total_bytes: Some(10 * GB),
            mem_free_bytes: reads.lock().ok().map(|free| *free),
            ..Machine::default()
        },
        ..Reading::default()
    });
    let pressure = Pressure::parse("80%").expect("reads");
    ci.set_rules(Rules { pressure, ..Rules::default() });
    ci.set_own_executors(1);
    let number = job(&ci, "apps/site", json!({ "steps": [{}] }));
    assert_eq!(ci.work_once("e1").expect("looked"), None);
    let why = "máquina ocupada (memória 82%)";
    assert_eq!(ci.waiting_for("apps/site", number).expect("why").why, why);
    let build = ci.build("apps/site", number).expect("the build");
    assert_eq!(ci.why_waits(&build).expect("why").why, why);
    assert_eq!(ci.summary("apps/site", number).expect("the summary").waiting.as_deref(), Some(why));
    assert_eq!(ci.capacity_view().expect("the view")["pressed"], why);

    *free.lock().expect("lock") = 5 * GB;
    clock.advance(10_000);
    assert_eq!(ci.work_once("e1").expect("runs"), Some(("apps/site".to_owned(), number)));
}

#[test]
fn a_group_above_with_no_memory_left_holds_only_who_asks_for_it() {
    let disk = OnDisk::new("capacidade-grupo");
    let ci = core(&disk, None);
    ci.set_machine_probe(|| Reading {
        machine: Machine { cpus: Some(4), ..Machine::default() },
        group: Some(MemoryGroup {
            name: "user-1000.slice".into(),
            used_bytes: 92 * GB / 10,
            limit_bytes: 9 * GB,
            stall_pct: None,
        }),
        ..Reading::default()
    });
    ci.set_own_executors(1);
    let heavy = json!({ "steps": [{}], "resources": [{ "cpu": 2, "memory_bytes": 4 * GB }] });
    let number = job(&ci, "apps/pesado", heavy);
    assert_eq!(ci.work_once("e1").expect("looked"), None);
    assert_eq!(
        ci.waiting_for("apps/pesado", number).expect("why").why,
        "não cabe: pede 4,0 GB de memória, e user-1000.slice está em 9,2 GB de 9,0 GB"
    );
    let light = job(&ci, "apps/leve", json!({ "steps": [{}] }));
    assert_eq!(ci.work_once("e1").expect("runs"), Some(("apps/leve".to_owned(), light)));
}

#[test]
fn an_agent_gets_only_what_fits_in_the_capacity_it_said() {
    let disk = OnDisk::new("capacidade-agente");
    let ci = core(&disk, None);
    join(&ci, "casa", &["linux"]);
    let says = |running: &[String]| {
        let hello = Hello {
            executors: 8,
            free: 8 - u32::try_from(running.len()).unwrap_or(0),
            running: running.to_vec(),
            capacity: Some(Capacity { cpu: 8, memory_bytes: 12 * GB }),
            ..hello("s1", &["linux"])
        };
        ci.agent_hello("casa", &hello).expect("a hello");
    };
    says(&[]);
    let weighs = |cpu: u32| json!({ "agent": "linux", "steps": [{}], "resources": [{ "cpu": cpu }] });
    for (name, cpu) in [("apps/seis", 6), ("apps/quatro", 4), ("apps/dois", 2)] {
        job(&ci, name, weighs(cpu));
    }
    let first = ci.agent_take("casa").expect("looked").expect("a build");
    let second = ci.agent_take("casa").expect("looked").expect("a build");
    assert_eq!((first.order.job.as_str(), second.order.job.as_str()), ("apps/seis", "apps/dois"));
    assert!(ci.agent_take("casa").expect("looked").is_none());
    says(&[first.lease.id, second.lease.id]);
    let why = ci.waiting_for("apps/quatro", 1).expect("why").why;
    assert_eq!(why, "esperando máquina ociosa: casa não cabe: pede 4 núcleos, não sobra nenhum");
    let view = ci.capacity_view().expect("the view");
    assert_eq!((&view["machines"][0]["name"], &view["machines"][0]["cpu_used"]), (&json!("casa"), &json!(8)));
}

#[test]
fn only_administrators_change_the_capacity_and_the_change_is_kept() {
    let disk = OnDisk::new("capacidade-quem");
    let ci = Arc::new(core(&disk, None));
    let users = api::users_file(&disk.dir);
    api::create_user(&users, "rui", PASSWORD, ROLE_RUN).expect("rui");
    let mut service =
        api::service_with(ci.clone(), &users, PanelOptions { executors: 1, ..PanelOptions::default() })
            .expect("a service");
    let mut post = |who: &str, path: &str, body: Value| {
        let signed = service.handle(
            ApiRequest::new("POST", "/api/auth/token").json(&json!({ "name": who, "password": PASSWORD })),
        );
        let token = signed.body["token"].as_str().expect("a token").to_owned();
        service.handle(ApiRequest::new("POST", path).bearer(&token).json(&body))
    };
    let body = json!({ "size": "cpu=8,memory=12G", "max_pressure": "85%", "max_wait": "5m" });
    let file = json!({ "capacity": { "size": "cpu=4,memory=2G" } });
    for who in ["rui", "bia"] {
        assert_eq!(post(who, "/api/ci/capacity", body.clone()).status, 403, "{who}");
        assert_eq!(post(who, "/api/ci/config", file.clone()).status, 403, "{who}");
    }
    assert_eq!(ci.rules(), Rules::default());
    assert_eq!(post("ana", "/api/ci/capacity", json!({ "size": "cpu=muitos" })).status, 400);
    let said = post("ana", "/api/ci/capacity", body);
    assert_eq!(said.status, 200, "{said:?}");
    assert_eq!(said.body["words"], "8 núcleos e 12,0 GB, nada novo com memória acima de 85%");
    let rules = ci.rules();
    assert_eq!((rules.capacity.map(|c| c.cpu), rules.patience_ms), (Some(8), 300_000));
    assert_eq!(ci.kept_rules(), Some(rules));

    // The file of the server changes only what it says, and says nothing twice.
    let config: ServerConfig = serde_json::from_value(file).expect("reads");
    let changes = ci.apply_config(&config, false).expect("applied");
    assert_eq!(changes, ["capacidade: 4 núcleos e 2,0 GB, nada novo com memória acima de 85%"]);
    assert!(ci.apply_config(&config, false).expect("applied").is_empty());
}

#[test]
fn a_server_that_says_nothing_is_as_it_was() {
    let ci = weighing();
    assert_eq!(ci.capacity_view().expect("the view"), Value::Null);
    for name in ["a", "b", "c"] {
        long(&ci, name, 100);
    }
    let executors = Executors::start(ci.clone(), 2, Duration::from_millis(10));
    until("two run, whatever they weigh", || {
        status(&ci, "a") == BuildStatus::Running && status(&ci, "b") == BuildStatus::Running
    });
    assert_eq!(ci.waiting_for("c", 1).expect("why").why, "espera um executor livre");
    for name in ["a", "b", "c"] {
        ci.cancel(name, 1, "chega").expect("cancelled");
    }
    executors.stop();
}
