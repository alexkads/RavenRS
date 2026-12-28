//! Build agents on the server's side (#893, #895): getting in with a token used once, who may use
//! the routes, which build goes to which agent, the log sent twice, attachments in parts, the
//! lease of a long step, and the build of an agent that went quiet.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use ravenrs_app::{FieldInfo, FieldKind, Module, ModuleManifest};
use ravenrs_app_server::ApiRequest;
use ravenrs_flows::{
    CancelToken, Catalog, FlowDefinition, ManualClock, NodeContext, NodeDef, NodeError, NodeKind, NodeSpec,
    Ports, RunOutcome, SystemClock,
};
use rpw_core::agents::{AgentLine, End, Hello, Join, LogBatch, ROLE_AGENT};
use rpw_core::{Ci, CiOptions, Executors, JobSpec, MemorySecrets, api};
use rpw_plugin_api::{
    AgentLauncher, Attachment, BuildRequest, BuildStatus, Checkout, CheckoutRequest, CiPlugin, FormatError,
    LaunchRequest, LaunchedAgent, PLUGIN_KEY, Pipeline, PipelineFormat, ROLE_ADMIN, ROLE_READ, STAGE_KEY,
    Scm, Use,
};
use serde_json::{Value, json};

use crate::common::OnDisk;

pub const PASSWORD: &str = "uma-senha-de-teste";

/// How many times `conta` ran, by its parameter `marca`.
fn counted() -> &'static Mutex<HashMap<String, u32>> {
    static COUNTED: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();
    COUNTED.get_or_init(Mutex::default)
}

/// The step `conta`: counts its runs by its `marca` and waits `sleep_ms`.
pub struct Conta;

impl NodeKind for Conta {
    fn spec(&self) -> NodeSpec {
        NodeSpec::new("conta", 1).input("main").output("main")
    }

    fn execute(&self, cx: &NodeContext<'_>) -> Result<Ports, NodeError> {
        let mark = cx.parameter("marca").and_then(Value::as_str).unwrap_or_default().to_owned();
        *counted().lock().expect("lock").entry(mark).or_default() += 1;
        if let Some(ms) = cx.parameter("sleep_ms").and_then(Value::as_u64) {
            std::thread::sleep(Duration::from_millis(ms));
        }
        Ok(Ports::from([("main".to_owned(), cx.input("main").to_vec())]))
    }
}

/// `{"agent": "linux", "steps": [{"sleep_ms": 10}]}`: one `conta` per step. An `agent` that is a table
/// is what `.rpw.toml` gives in it; `checkout` and `text` are the names of parameters of those types.
struct Format;

impl PipelineFormat for Format {
    fn id(&self) -> &str {
        "agentes"
    }

    fn file_names(&self) -> Vec<String> {
        Vec::new()
    }

    fn read(&self, job: &str, text: &str) -> Result<Pipeline, Vec<FormatError>> {
        let value: Value = serde_json::from_str(text).map_err(|e| vec![FormatError::whole(e.to_string())])?;
        let mut flow = FlowDefinition::new(job, job).node(NodeDef::new("start", "manual"));
        let mut previous = "start".to_owned();
        for (n, step) in value["steps"].as_array().into_iter().flatten().enumerate() {
            let id = format!("s{}", n + 1);
            let mut node = NodeDef::new(&id, "conta")
                .parameter(STAGE_KEY, json!("Build"))
                .parameter(PLUGIN_KEY, json!("agentes"));
            for (key, value) in step.as_object().into_iter().flatten() {
                node = node.parameter(key, value.clone());
            }
            flow = flow.node(node).connect(&previous, "main", &id, "main");
            previous = id;
        }
        let mut pipeline = Pipeline::new(flow, "start");
        if let Some(label) = value["agent"].as_str() {
            pipeline.agent =
                Some(Use { id: "label".into(), plugin: None, settings: json!({ "label": label }) });
        }
        if value["agent"].is_object() {
            pipeline.agent =
                Some(Use { id: "machine".into(), plugin: None, settings: value["agent"].clone() });
        }
        for kind in ["checkout", "text"] {
            if let Some(name) = value[kind].as_str() {
                let mut field = FieldInfo::new(name, FieldKind::Text);
                field.editor = (kind == "checkout").then(|| kind.to_owned());
                pipeline.parameters.push(field);
            }
        }
        for said in value["resources"].as_array().into_iter().flatten() {
            pipeline.resources.push(serde_json::from_value(said.clone()).unwrap_or_default());
        }
        if let Some(mode) = value["yield"].as_str().and_then(rpw_plugin_api::Yield::parse) {
            pipeline.yield_cpu = mode;
        }
        if let Some(launcher) = value["launcher"].as_str() {
            pipeline.agent = Some(Use { id: launcher.into(), plugin: None, settings: value["with"].clone() });
        }
        Ok(pipeline)
    }
}

/// What a test does in the middle of a take, once the build is claimed and before it is given.
type MidTake = Box<dyn FnOnce()>;

thread_local! {
    static MID_TAKE: std::cell::RefCell<Option<MidTake>> = const { std::cell::RefCell::new(None) };
}

/// The code `devagar`: counts its fetches by its url, and each takes 2.5 s.
struct Slow;

impl Scm for Slow {
    fn id(&self) -> &str {
        "devagar"
    }

    fn checkout(
        &self,
        request: &CheckoutRequest,
        _: &dyn Fn(&str),
    ) -> Result<Checkout, rpw_plugin_api::CiError> {
        *counted().lock().expect("lock").entry(request.url.clone()).or_default() += 1;
        std::thread::sleep(Duration::from_millis(2500));
        Ok(Checkout { commit: "abc".into(), branch: None, merged_onto: None })
    }
}

struct Plugin;

impl Module for Plugin {
    fn name(&self) -> &str {
        "agentes"
    }

    fn manifest(&self) -> ModuleManifest {
        ModuleManifest::new().version("1.0.0").unwrap_or_default()
    }
}

impl CiPlugin for Plugin {
    fn steps(&self, catalog: &mut Catalog) {
        catalog.add(Conta);
    }

    fn scms(&self) -> Vec<Arc<dyn Scm>> {
        vec![Arc::new(Slow)]
    }

    fn pipeline_formats(&self) -> Vec<Arc<dyn PipelineFormat>> {
        vec![Arc::new(Format)]
    }

    fn agent_launchers(&self) -> Vec<Arc<dyn AgentLauncher>> {
        vec![Arc::new(Dying), Arc::new(Living)]
    }

    // The core asks for the hooks of a build while it puts together what the agent will get.
    fn build_hooks(&self) -> Vec<Arc<dyn rpw_plugin_api::BuildHook>> {
        if let Some(act) = MID_TAKE.with(|act| act.borrow_mut().take()) {
            act();
        }
        Vec::new()
    }
}

/// The launcher `morre`: its agent is never alive, and says why, as an image where the agent
/// does not run (#934).
struct Dying;

struct Dead(String);

impl LaunchedAgent for Dead {
    fn name(&self) -> String {
        self.0.clone()
    }
    fn alive(&self) -> bool {
        false
    }
    fn stop(&self) {}
    fn last_words(&self) -> Option<String> {
        Some("o contêiner saiu com o código 1: version 'GLIBC_2.44' not found".to_owned())
    }
}

impl AgentLauncher for Dying {
    fn id(&self) -> &str {
        "morre"
    }
    fn launch(&self, request: &LaunchRequest) -> Result<Box<dyn LaunchedAgent>, rpw_plugin_api::CiError> {
        let name = request.settings["name"].as_str().unwrap_or("morto").to_owned();
        Ok(Box::new(Dead(name)))
    }
}

/// The launcher `vivo`: its agents live until the test says they died (#962).
struct Living;

/// Each agent `vivo` brought up: its name, its token and whether it lives.
type BroughtUp = Mutex<Vec<(String, String, Arc<std::sync::atomic::AtomicBool>)>>;

fn living() -> &'static BroughtUp {
    static LIVING: OnceLock<BroughtUp> = OnceLock::new();
    LIVING.get_or_init(|| Mutex::new(Vec::new()))
}

struct Alive(String, Arc<std::sync::atomic::AtomicBool>);

impl LaunchedAgent for Alive {
    fn name(&self) -> String {
        self.0.clone()
    }
    fn alive(&self) -> bool {
        self.1.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn stop(&self) {
        self.1.store(false, std::sync::atomic::Ordering::SeqCst);
    }
    fn last_words(&self) -> Option<String> {
        None
    }
}

impl AgentLauncher for Living {
    fn id(&self) -> &str {
        "vivo"
    }
    fn launch(&self, request: &LaunchRequest) -> Result<Box<dyn LaunchedAgent>, rpw_plugin_api::CiError> {
        let name = request.settings["name"].as_str().unwrap_or("vivo").to_owned();
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(true));
        living().lock().expect("the list").push((name.clone(), request.token.clone(), flag.clone()));
        Ok(Box::new(Alive(name, flag)))
    }
}

/// The core on `disk` again, as after a restart: its file, a state of its own.
fn reopen(disk: &OnDisk, clock: &ManualClock) -> Ci {
    let options = CiOptions {
        data_dir: Some(disk.dir.clone()),
        clock: Arc::new(clock.clone()),
        ..CiOptions::default()
    };
    let ci = Ci::new(options).expect("a core");
    ci.add_plugin(Arc::new(Plugin));
    ci.apply_plugins().expect("on");
    ci
}

/// A core on disk with the plugin of this test, an administrator and a reader.
pub fn core(disk: &OnDisk, clock: Option<&ManualClock>) -> Ci {
    core_with(disk, clock, MemorySecrets::default())
}

/// [`core`] with these credentials in its vault.
pub fn core_with(disk: &OnDisk, clock: Option<&ManualClock>, secrets: MemorySecrets) -> Ci {
    let mut options =
        CiOptions { data_dir: Some(disk.dir.clone()), secrets: Arc::new(secrets), ..CiOptions::default() };
    if let Some(clock) = clock {
        options.clock = Arc::new(clock.clone());
    }
    let ci = Ci::new(options).expect("a core");
    ci.add_plugin(Arc::new(Plugin));
    ci.apply_plugins().expect("on");
    let users = api::users_file(&disk.dir);
    api::create_user(&users, "ana", PASSWORD, ROLE_ADMIN).expect("ana");
    api::create_user(&users, "bia", PASSWORD, ROLE_READ).expect("bia");
    ci
}

pub fn hello(session: &str, labels: &[&str]) -> Hello {
    Hello {
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        executors: 1,
        free: 1,
        session: session.to_owned(),
        ..Hello::default()
    }
}

/// Lets the agent `name` in; its key.
pub fn join(ci: &Ci, name: &str, labels: &[&str]) -> String {
    let labels_owned: Vec<String> = labels.iter().map(|l| (*l).to_owned()).collect();
    let token = ci.agent_token(name, &labels_owned, 1).expect("a token");
    ci.agent_join(&Join { name: name.into(), token, hello: hello("s1", labels) }).expect("in").key
}

pub fn job(ci: &Ci, name: &str, pipeline: Value) -> u64 {
    ci.save_job(JobSpec::new(name, "agentes", pipeline.to_string())).expect("the job");
    ci.request_build(BuildRequest::new(name, "teste")).expect("asked").number
}

#[test]
fn a_token_works_once_for_its_name_and_while_it_lasts() {
    let disk = OnDisk::new("agentes-token");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    let token = ci.agent_token("linux-1", &["linux".into()], 1).expect("a token");
    let other = Join { name: "linux-2".into(), token: token.clone(), hello: hello("s", &[]) };
    assert!(ci.agent_join(&other).is_err(), "a token of another name");
    let again = Join { name: "linux-1".into(), token, hello: hello("s", &[]) };
    assert!(ci.agent_join(&again).is_err(), "the token went with the first try, even a wrong one");

    let token = ci.agent_token("linux-1", &["linux".into()], 1).expect("a token");
    clock.advance(rpw_core::agents::TOKEN_MS + 1);
    assert!(
        ci.agent_join(&Join { name: "linux-1".into(), token, hello: hello("s", &[]) }).is_err(),
        "run out"
    );

    let key = join(&ci, "linux-1", &["linux"]);
    assert!(key.starts_with("rvk_"));
    let agents = ci.agents().expect("agents");
    assert_eq!(agents.len(), 1);
    assert!(agents[0].connected);
    assert_eq!(agents[0].labels, ["linux"]);
}

#[test]
fn the_routes_of_agents_are_only_for_agents_and_an_agent_reaches_nothing_else() {
    let disk = OnDisk::new("agentes-rotas");
    let ci = Arc::new(core(&disk, None));
    let mut service = api::service(ci.clone(), &api::users_file(&disk.dir)).expect("the service");
    let key = join(&ci, "linux-1", &["linux"]);

    let oi = |bearer: &str| {
        ApiRequest::new("POST", "/api/ci/agentes/oi").bearer(bearer).json(&json!(hello("s1", &["linux"])))
    };
    assert_eq!(service.handle(oi(&key)).status, 200);
    assert_eq!(service.handle(ApiRequest::new("POST", "/api/ci/agentes/oi").json(&json!({}))).status, 401);
    let signed = service.handle(
        ApiRequest::new("POST", "/api/auth/token").json(&json!({ "name": "bia", "password": PASSWORD })),
    );
    let bia = signed.body["token"].as_str().expect("a token").to_owned();
    assert_eq!(service.handle(oi(&bia)).status, 403, "a person is not an agent");
    assert_eq!(service.handle(ApiRequest::new("GET", "/api/ci/agents").bearer(&bia)).status, 200);
    let credentials = service.handle(ApiRequest::new("GET", "/api/ci/credentials").bearer(&key));
    assert_eq!(credentials.status, 403, "an agent is no administrator");
    let bad = service.handle(
        ApiRequest::new("POST", "/api/ci/agentes/entrar")
            .json(&json!({ "name": "linux-1", "token": "rva_nada", "hello": hello("s", &[]) })),
    );
    assert_eq!(bad.status, 401);

    ci.remove_agent("linux-1").expect("removed");
    let mut service = api::service(ci.clone(), &api::users_file(&disk.dir)).expect("the service");
    assert_eq!(service.handle(oi(&key)).status, 401, "a removed agent's key opens nothing");
    assert_eq!(ROLE_AGENT, "Agentes");
}

#[test]
fn a_build_goes_only_to_an_agent_with_its_label_and_never_to_the_servers_executors() {
    let disk = OnDisk::new("agentes-rotulos");
    let ci = core(&disk, None);
    join(&ci, "mac-1", &["mac"]);
    join(&ci, "linux-1", &["linux"]);
    let number = job(&ci, "apps/site", json!({ "agent": "linux", "steps": [{}] }));
    assert_eq!(ci.work_once("executor-1").expect("looked"), None, "the server's executor leaves it");
    assert!(ci.agent_take("mac-1").expect("looked").is_none(), "the wrong label");
    let task = ci.agent_take("linux-1").expect("looked").expect("a build");
    assert_eq!((task.order.job.as_str(), task.order.number), ("apps/site", number));
    assert_eq!(task.plugins.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["agentes"]);
    assert!(ci.agent_take("linux-1").expect("looked").is_none(), "taken once");
    assert_eq!(ci.build("apps/site", number).expect("build").status, BuildStatus::Running);

    // A build with no agent goes to either.
    let free = job(&ci, "apps/livre", json!({ "steps": [{}] }));
    assert_eq!(ci.work_once("executor-1").expect("ran"), Some(("apps/livre".to_owned(), free)));
}

/// Two executors of one agent ask at the same moment: the second found the build held and not yet
/// given, took it for one the agent had lost, and ran it too (#964).
#[test]
fn two_executors_that_ask_together_never_get_the_same_build() {
    let disk = OnDisk::new("agentes-juntos");
    let ci = core(&disk, None);
    join(&ci, "linux-1", &["linux"]);
    for round in 0..150 {
        job(&ci, &format!("apps/site-{round}"), json!({ "agent": "linux", "steps": [{}] }));
        let together = std::sync::Barrier::new(4);
        let given: usize = std::thread::scope(|scope| {
            let ask = || {
                together.wait();
                // Over and over, so that some ask while another is being given it.
                (0..20).filter(|_| ci.agent_take("linux-1").expect("looked").is_some()).count()
            };
            let asking: Vec<_> = (0..4).map(|_| scope.spawn(ask)).collect();
            asking.into_iter().map(|one| one.join().expect("asked")).sum()
        });
        assert_eq!(given, 1, "round {round}");
    }
}

#[test]
fn a_build_run_on_an_agent_ends_on_the_server_with_its_log_once_and_its_attachment_whole() {
    let disk = OnDisk::new("agentes-fim");
    let ci = core(&disk, None);
    join(&ci, "linux-1", &["linux"]);
    let number = job(&ci, "apps/site", json!({ "agent": "linux", "steps": [{}, {}] }));
    let task = ci.agent_take("linux-1").expect("looked").expect("a build");
    let run = task.lease.id.clone();

    let catalog = Catalog::builtin().with(Conta);
    let mut records = Vec::new();
    let done = task
        .lease
        .run(&catalog, Arc::new(SystemClock), CancelToken::new(), |step| records.push(step))
        .expect("compiles");
    assert!(ci.agent_steps("linux-1", &run, &records).expect("written").held);

    let lines =
        |texts: &[&str]| texts.iter().map(|t| AgentLine { step: "s1".into(), text: (*t).into() }).collect();
    let batch =
        |from, texts: &[&str]| LogBatch { run: run.clone(), session: "s1".into(), from, lines: lines(texts) };
    assert_eq!(ci.agent_log("linux-1", &batch(0, &["um", "dois"])).expect("kept"), 2);
    // Sent again after the network fell, with one more line.
    assert_eq!(ci.agent_log("linux-1", &batch(0, &["um", "dois", "três"])).expect("kept"), 3);
    let texts: Vec<String> =
        ci.build_log("apps/site", number, 0).expect("log").into_iter().map(|l| l.text).collect();
    assert!(texts[0].starts_with("foi para linux-1"), "where it runs, and why, comes first: {texts:?}");
    assert_eq!(texts[1..], ["um", "dois", "três"]);
    assert!(ci.agent_log("mac-1", &batch(3, &["x"])).is_err(), "only the agent that holds it writes");

    let part = |bytes: &[u8]| Attachment {
        kind: "artifact".into(),
        name: "saida.bin".into(),
        mime: "application/octet-stream".into(),
        bytes: bytes.to_vec(),
        summary: Value::Null,
    };
    assert_eq!(ci.agent_attach("linux-1", &run, &part(b"abc"), false).expect("a part"), None);
    let id = ci.agent_attach("linux-1", &run, &part(b"def"), true).expect("the last").expect("kept");
    assert_eq!(ci.attachment_bytes(id).expect("bytes"), b"abcdef");

    assert_eq!(ci.agent_outcome("linux-1", &run, &done.outcome).expect("ended"), BuildStatus::Succeeded);
    ci.agent_end("linux-1", &End { run: run.clone(), status: BuildStatus::Succeeded, commit: None })
        .expect("end");
    let stages = ci.stages("apps/site", number).expect("stages");
    assert_eq!(stages[0].steps.len(), 2);
    assert!(!ci.agent_steps("linux-1", &run, &[]).expect("asked").held, "the run is over");
}

#[test]
fn a_step_longer_than_the_lease_runs_once_with_two_executors() {
    let disk = OnDisk::new("agentes-lease");
    let ci = Arc::new(core(&disk, None));
    // Renewed every half a second: a full machine may hold the renewal back for a while.
    ci.set_lease(Duration::from_secs(2));
    let number = job(&ci, "apps/longo", json!({ "steps": [{ "sleep_ms": 5000, "marca": "longo" }] }));
    let executors = Executors::start(ci.clone(), 2, Duration::from_millis(20));
    let until = std::time::Instant::now() + Duration::from_secs(20);
    while !ci.build("apps/longo", number).expect("build").status.ended() && std::time::Instant::now() < until
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    executors.stop();
    assert_eq!(ci.build("apps/longo", number).expect("build").status, BuildStatus::Succeeded);
    assert_eq!(counted().lock().expect("lock")["longo"], 1, "the second executor never took it");
}

/// Fetching the code writes nothing either: the second executor took the build and deleted the
/// folder the first was still fetching into.
#[test]
fn code_that_takes_longer_than_the_lease_to_fetch_is_fetched_once_with_two_executors() {
    let disk = OnDisk::new("agentes-lease-codigo");
    let ci = Arc::new(core(&disk, None));
    ci.set_lease(Duration::from_secs(1));
    let spec =
        JobSpec::new("apps/codigo", "agentes", json!({ "steps": [{ "marca": "codigo-passo" }] }).to_string())
            .settings(json!({ "scm": { "id": "devagar", "url": "codigo-busca" } }));
    ci.save_job(spec).expect("saved");
    let number = ci.request_build(BuildRequest::new("apps/codigo", "teste")).expect("asked").number;
    let executors = Executors::start(ci.clone(), 2, Duration::from_millis(20));
    let until = std::time::Instant::now() + Duration::from_secs(20);
    while !ci.build("apps/codigo", number).expect("build").status.ended() && std::time::Instant::now() < until
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    executors.stop();
    let build = ci.build("apps/codigo", number).expect("build");
    assert_eq!(build.status, BuildStatus::Succeeded, "{build:?}");
    assert_eq!(counted().lock().expect("lock")["codigo-busca"], 1, "the second executor never took it");
}

#[test]
fn an_agent_that_falls_gets_its_build_again_and_one_that_does_not_come_back_leaves_it_interrupted() {
    let disk = OnDisk::new("agentes-cai");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    ci.set_agent_grace(Duration::from_secs(60));
    join(&ci, "linux-1", &["linux"]);
    let number = job(&ci, "apps/site", json!({ "agent": "linux", "steps": [{}] }));
    let task = ci.agent_take("linux-1").expect("looked").expect("a build");
    let run = task.lease.id.clone();

    // The process died and came back: a new session gets the same build, from the queue.
    ci.agent_hello("linux-1", &hello("s2", &["linux"])).expect("hello");
    let again = ci.agent_take("linux-1").expect("looked").expect("its build again");
    assert_eq!(again.lease.id, run);

    // Quiet within the grace: the lease is renewed and no one takes the build.
    clock.advance(59_000);
    ci.tick_agents();
    assert_eq!(ci.build("apps/site", number).expect("build").status, BuildStatus::Running);
    join(&ci, "linux-2", &["linux"]);
    assert!(ci.agent_take("linux-2").expect("looked").is_none(), "another agent waits for it");

    // Past the grace: interrupted, and the agent that comes back later forgets it.
    clock.advance(62_000);
    ci.tick_agents();
    let build = ci.build("apps/site", number).expect("build");
    assert_eq!(build.status, BuildStatus::Interrupted, "{build:?}");
    assert!(build.reason.as_deref().is_some_and(|r| r.starts_with("interrompido:")), "{build:?}");
    let texts: Vec<String> =
        ci.build_log("apps/site", number, 0).expect("log").into_iter().map(|l| l.text).collect();
    assert!(texts.iter().any(|t| t.contains("o agente linux-1 sumiu")), "{texts:?}");
    let mut back = hello("s3", &["linux"]);
    back.running = vec![run.clone()];
    let answer = ci.agent_hello("linux-1", &back).expect("hello");
    assert_eq!(answer.forget, vec![run.clone()]);
    assert!(ci.agent_outcome("linux-1", &run, &RunOutcome::Finished).is_err(), "too late to end it");
}

#[test]
fn a_build_in_the_queue_says_what_it_waits_for() {
    let disk = OnDisk::new("agentes-espera");
    let ci = core(&disk, None);
    let free = job(&ci, "apps/livre", json!({ "steps": [{}] }));
    assert_eq!(ci.waiting_for("apps/livre", free).expect("why").why, "espera um executor livre");

    let number = job(&ci, "apps/imagens", json!({ "agent": "docker", "steps": [{}] }));
    let why = ci.waiting_for("apps/imagens", number).expect("why");
    assert_eq!(why.why, "pede o rótulo docker, e nenhum agente conectado o tem");
    assert_eq!(why.plugin, None);

    // A template brings it up, while its launcher's plugin is on.
    let template = rpw_core::agents::AgentTemplate {
        name: "docker".into(),
        labels: vec!["docker".into()],
        launcher: "agentes".into(),
        settings: json!({}),
        executors: 1,
        max_agents: 1,
        idle_ms: 60_000,
    };
    ci.save_agent_template(&template).expect("saved");
    assert_eq!(
        ci.waiting_for("apps/imagens", number).expect("why").why,
        "pede o rótulo docker · o modelo docker sobe um agente"
    );
    ci.disable_plugin("agentes").expect("off");
    let why = ci.waiting_for("apps/imagens", number).expect("why");
    assert_eq!(why.why, "pede o rótulo docker · o plugin agentes está desligado");
    assert_eq!(why.plugin.as_deref(), Some("agentes"), "the panel offers to switch it on");

    // An agent with the label, connected, takes it when free.
    ci.enable_plugin("agentes").expect("on");
    join(&ci, "docker-1", &["docker"]);
    assert_eq!(ci.waiting_for("apps/imagens", number).expect("why").why, "indo para docker-1");
    // Busy with another build, it says so by the name of its machine.
    let mut busy = hello("s1", &["docker"]);
    busy.free = 0;
    ci.agent_hello("docker-1", &busy).expect("hello");
    assert_eq!(
        ci.waiting_for("apps/imagens", number).expect("why").why,
        "esperando máquina ociosa: docker-1 sem executor livre"
    );
}

/// An agent brought up for a build that dies before coming in says why in the build's log, and
/// after three of them the build fails with the reason instead of waiting forever; none of them
/// stays in the list of agents (#934).
#[test]
fn a_build_whose_agents_die_before_coming_in_fails_after_three_tries_saying_why() {
    let disk = OnDisk::new("agentes-morrem");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    let number = job(&ci, "apps/imagem", json!({ "launcher": "morre", "steps": [{}] }));
    for _ in 0..6 {
        ci.tick_agents();
        clock.advance(31_000);
    }
    let build = ci.build("apps/imagem", number).expect("the build");
    let log: Vec<String> =
        ci.build_log("apps/imagem", number, 0).expect("log").into_iter().map(|l| l.text).collect();
    assert_eq!(build.status, BuildStatus::Failed, "{log:#?}");
    assert!(log.iter().any(|l| l.contains("(tentativa 1 de 3)") && l.contains("GLIBC_2.44")), "{log:#?}");
    assert!(log.iter().any(|l| l.contains("nenhum agente subiu em 3 tentativas")), "{log:#?}");
    assert!(!log.iter().any(|l| l.contains("tentativa 4")), "{log:#?}");
    assert!(ci.agents().expect("agents").is_empty(), "the agents of the build left the list");

    // The launcher's settings may give more tries.
    let more =
        job(&ci, "apps/paciente", json!({ "launcher": "morre", "with": { "tentativas": 5 }, "steps": [{}] }));
    for _ in 0..4 {
        ci.tick_agents();
        clock.advance(31_000);
    }
    assert_eq!(ci.build("apps/paciente", more).expect("the build").status, BuildStatus::Queued);
}

fn leftover_template(name: &str) -> rpw_core::agents::AgentTemplate {
    rpw_core::agents::AgentTemplate {
        name: name.into(),
        labels: vec![name.into()],
        launcher: "vivo".into(),
        settings: json!({}),
        executors: 1,
        max_agents: 1,
        idle_ms: 600_000,
    }
}

/// A build asks for the label of `template`; its agent comes up and comes in. Its name.
fn bring_up(ci: &Ci, template: &str, n: &mut u32) -> String {
    *n += 1;
    job(ci, &format!("apps/{template}-{n}"), json!({ "agent": template, "steps": [{}] }));
    ci.tick_agents();
    let (name, token, _) = living()
        .lock()
        .expect("the list")
        .iter()
        .rev()
        .find(|(name, ..)| name.starts_with(&format!("{template}-")))
        .cloned()
        .expect("brought up");
    ci.agent_join(&Join { name: name.clone(), token, hello: hello("s1", &[template]) }).expect("in");
    name
}

fn told(ci: &Ci, name: &str, template: &str, removed: &[&str]) -> Vec<String> {
    let hello =
        Hello { removed: removed.iter().map(|r| (*r).to_owned()).collect(), ..hello("s1", &[template]) };
    ci.agent_hello(name, &hello).expect("hello").leftovers
}

/// The folder of an agent a template took down is told to the next agent of the template even
/// after a restart, again and again until that agent says it is gone; an agent the restart took
/// down joins them; another template never hears of them; after 30 days they are forgotten (#962).
#[test]
fn the_leftovers_of_agents_taken_down_outlive_a_restart_until_an_agent_says_they_are_gone() {
    let disk = OnDisk::new("agentes-sobras");
    let clock = ManualClock::at(1_000_000);
    let mut n = 0;
    let first = {
        let ci = core(&disk, Some(&clock));
        ci.save_agent_template(&leftover_template("sobra")).expect("saved");
        ci.save_agent_template(&leftover_template("outro")).expect("saved");
        let first = bring_up(&ci, "sobra", &mut n);
        let dead = living().lock().expect("the list").iter().find(|(name, ..)| *name == first).cloned();
        dead.expect("it").2.store(false, std::sync::atomic::Ordering::SeqCst);
        ci.tick_agents();
        first
    };

    // A restart: the next agent of the template is told, and told again until it says.
    let ci = reopen(&disk, &clock);
    let second = bring_up(&ci, "sobra", &mut n);
    assert_eq!(told(&ci, &second, "sobra", &[]), vec![first.clone()]);
    assert_eq!(told(&ci, &second, "sobra", &[]), vec![first.clone()], "in use: told again");
    let other = bring_up(&ci, "outro", &mut n);
    assert!(told(&ci, &other, "outro", &[]).is_empty(), "another template never hears of it");
    assert!(told(&ci, &second, "sobra", &[&first]).is_empty(), "gone: forgotten");
    assert!(told(&ci, &second, "sobra", &[]).is_empty());
    drop(ci);

    // A restart takes `second` down with the server: its folder joins the leftovers.
    let ci = reopen(&disk, &clock);
    let third = bring_up(&ci, "sobra", &mut n);
    assert_eq!(told(&ci, &third, "sobra", &[]), vec![second.clone()]);
    // `second` came back after all, on another machine: alive, it leaves the list.
    assert!(told(&ci, &second, "sobra", &[]).is_empty());
    assert!(told(&ci, &third, "sobra", &[]).is_empty(), "an agent that says hello is no leftover");

    // Thirty days with no agent of the template removing it: forgotten.
    let dead = living().lock().expect("the list").iter().find(|(name, ..)| *name == third).cloned();
    dead.expect("it").2.store(false, std::sync::atomic::Ordering::SeqCst);
    ci.tick_agents();
    clock.advance(rpw_core::agents::LEFTOVER_MS + 1);
    ci.tick_agents();
    let fifth = bring_up(&ci, "sobra", &mut n);
    let left = told(&ci, &fifth, "sobra", &[]);
    assert!(!left.contains(&third), "past 30 days: forgotten {left:?}");
}

/// An idle agent whose time is up while it takes a build stays: taken down then, it would go with
/// the build, which no agent would run and no watch would look at. With nothing to do, it goes.
#[test]
fn an_agent_taking_a_build_is_not_taken_down_as_idle() {
    let disk = OnDisk::new("agentes-ocioso-pegando");
    let clock = ManualClock::at(1_000_000);
    let ci = Arc::new(core(&disk, Some(&clock)));
    let template = rpw_core::agents::AgentTemplate { idle_ms: 1_000, ..leftover_template("pega") };
    ci.save_agent_template(&template).expect("saved");
    let name = bring_up(&ci, "pega", &mut 0);
    ci.tick_agents();
    clock.advance(1_500);

    let (watch, looked) = (ci.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let saw = looked.clone();
    MID_TAKE.with(|act| {
        *act.borrow_mut() = Some(Box::new(move || {
            watch.tick_agents();
            saw.store(true, std::sync::atomic::Ordering::SeqCst);
        }));
    });
    let task = ci.agent_take(&name).expect("looked").expect("the build");
    assert!(looked.load(std::sync::atomic::Ordering::SeqCst), "the watch looked in the middle of the take");
    assert_eq!(task.order.job, "apps/pega-1");
    assert!(ci.agents().expect("agents").iter().any(|a| a.name == name), "{:#?}", ci.log().lines());

    // It holds the build: still not idle. Once it ends, the time counts from then.
    ci.tick_agents();
    assert_eq!(ci.agents().expect("agents").len(), 1);
    let run = task.lease.id.clone();
    ci.agent_outcome(&name, &run, &RunOutcome::Cancelled { reason: "fim do teste".into() }).expect("ended");
    ci.agent_end(&name, &End { run, status: BuildStatus::Cancelled, commit: None }).expect("given back");
    ci.tick_agents();
    assert_eq!(ci.agents().expect("agents").len(), 1, "idle only from now");
    clock.advance(1_500);
    ci.tick_agents();
    assert!(ci.agents().expect("agents").is_empty(), "{:#?}", ci.log().lines());
}

/// An agent that comes back after it died sends again, under its old session and from its old
/// place, the lines it is not sure arrived; the server, even restarted since, writes none twice
/// (#966).
#[test]
fn lines_sent_again_after_the_server_restarted_are_not_written_twice() {
    let disk = OnDisk::new("agentes-diario");
    let clock = ManualClock::at(1_000_000);
    let (number, run) = {
        let ci = core(&disk, Some(&clock));
        join(&ci, "linux-1", &["linux"]);
        let number = job(&ci, "apps/site", json!({ "agent": "linux", "steps": [{}] }));
        let task = ci.agent_take("linux-1").expect("looked").expect("a build");
        let run = task.lease.id.clone();
        let lines =
            ["um", "dois"].iter().map(|t| AgentLine { step: "s1".into(), text: (*t).into() }).collect();
        let batch = LogBatch { run: run.clone(), session: "antiga".into(), from: 0, lines };
        assert_eq!(ci.agent_log("linux-1", &batch).expect("kept"), 2);
        (number, run)
    };
    // The server restarts; the agent comes back with what its journal kept.
    let ci = reopen(&disk, &clock);
    let lines =
        ["um", "dois", "três"].iter().map(|t| AgentLine { step: "s1".into(), text: (*t).into() }).collect();
    let again = LogBatch { run, session: "antiga".into(), from: 0, lines };
    assert_eq!(ci.agent_log("linux-1", &again).expect("kept"), 3);
    let texts: Vec<String> =
        ci.build_log("apps/site", number, 0).expect("log").into_iter().map(|l| l.text).collect();
    assert_eq!(texts[1..], ["um", "dois", "três"], "each line once");
}

/// The lines of the log of build `number` of `job`.
fn log_texts(ci: &Ci, job: &str, number: u64) -> Vec<String> {
    ci.build_log(job, number, 0).expect("log").into_iter().map(|l| l.text).collect()
}

/// The server gave a build to an agent, and the answer was lost on the way (the server did not
/// answer in time): the agent keeps saying hello without it and asking for work. Past the time to
/// confirm and two hellos without it, the build goes back to the queue and runs (#1374).
#[test]
fn a_build_whose_answer_was_lost_goes_back_to_the_queue_and_runs() {
    let disk = OnDisk::new("agentes-sem-confirmar");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    join(&ci, "linux-1", &["linux"]);
    let number = job(&ci, "apps/site", json!({ "agent": "linux", "steps": [{}] }));
    let lost = ci.agent_take("linux-1").expect("looked").expect("a build").lease.id;

    // Within the time to confirm: still its own, and no one else gets it.
    clock.advance(10_000);
    ci.agent_hello("linux-1", &hello("s1", &["linux"])).expect("hello");
    ci.tick_agents();
    assert_eq!(ci.build("apps/site", number).expect("build").status, BuildStatus::Running);
    // One hello past it may have been written before the build arrived.
    clock.advance(25_000);
    ci.agent_hello("linux-1", &hello("s1", &["linux"])).expect("hello");
    assert_eq!(ci.build("apps/site", number).expect("build").status, BuildStatus::Running);
    clock.advance(5_000);
    ci.agent_hello("linux-1", &hello("s1", &["linux"])).expect("hello");
    let build = ci.build("apps/site", number).expect("build");
    assert_eq!(build.status, BuildStatus::Queued, "{build:?}");
    let texts = log_texts(&ci, "apps/site", number);
    assert!(texts.iter().any(|t| t.contains("o agente linux-1 não disse que recebeu o build")), "{texts:?}");

    // It runs: the same agent takes it at its next ask.
    let again = ci.agent_take("linux-1").expect("looked").expect("the build again");
    assert_eq!(again.lease.id, lost);
    let mut running = hello("s1", &["linux"]);
    running.running = vec![lost.clone()];
    ci.agent_hello("linux-1", &running).expect("hello");
    clock.advance(60_000);
    ci.agent_hello("linux-1", &running).expect("hello");
    assert_eq!(ci.build("apps/site", number).expect("build").status, BuildStatus::Running);
    ci.agent_outcome("linux-1", &lost, &RunOutcome::Finished).expect("ends");
    assert_eq!(ci.build("apps/site", number).expect("build").status, BuildStatus::Succeeded);
}

/// A build the agent says it runs is never taken from it, however long it runs (#1374).
#[test]
fn a_build_the_agent_says_it_runs_stays_with_it() {
    let disk = OnDisk::new("agentes-confirmado");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    join(&ci, "linux-1", &["linux"]);
    let number = job(&ci, "apps/site", json!({ "agent": "linux", "steps": [{}] }));
    let run = ci.agent_take("linux-1").expect("looked").expect("a build").lease.id;
    let mut running = hello("s1", &["linux"]);
    running.running = vec![run];
    for _ in 0..20 {
        clock.advance(5_000);
        ci.agent_hello("linux-1", &running).expect("hello");
        ci.tick_agents();
    }
    assert_eq!(ci.build("apps/site", number).expect("build").status, BuildStatus::Running);
}

/// Cancelling a build an agent holds and does not run ends it at once and frees the executor; one
/// given just now waits for the agent to stop it (#1374).
#[test]
fn cancelling_a_build_no_agent_runs_ends_it_at_once() {
    let disk = OnDisk::new("agentes-cancelar-fantasma");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    join(&ci, "linux-1", &["linux"]);
    let first = job(&ci, "apps/site", json!({ "agent": "linux", "steps": [{}] }));
    ci.agent_take("linux-1").expect("looked").expect("a build");

    // Given just now: the agent may not have said it yet; it stops it at its next hello.
    clock.advance(3_000);
    ci.agent_hello("linux-1", &hello("s1", &["linux"])).expect("hello");
    assert_eq!(ci.cancel("apps/site", first, "pedido").expect("asked"), BuildStatus::Running);

    // Past the time to confirm, the agent connected and saying it does not run it: ended here.
    clock.advance(31_000);
    ci.agent_hello("linux-1", &hello("s1", &["linux"])).expect("hello");
    assert_eq!(ci.cancel("apps/site", first, "pedido").expect("cancelled"), BuildStatus::Cancelled);
    let texts = log_texts(&ci, "apps/site", first);
    assert!(texts.iter().any(|t| t.contains("não roda este build")), "{texts:?}");

    // The executor is free: the next build goes to it.
    let second = job(&ci, "apps/site", json!({ "agent": "linux", "steps": [{}] }));
    let task = ci.agent_take("linux-1").expect("looked").expect("the next build");
    assert_eq!(task.order.number, second);
}

/// An agent restarted while idle: what the queue said it ran and it does not take back goes back
/// to the queue, and nothing stays "running" on it (#1374).
#[test]
fn an_agent_restarted_idle_leaves_nothing_running_on_it() {
    let disk = OnDisk::new("agentes-reiniciado");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    join(&ci, "linux-1", &["linux"]);
    let number = job(&ci, "apps/site", json!({ "agent": "linux", "steps": [{}] }));
    ci.agent_take("linux-1").expect("looked").expect("a build");

    // A new process, whose executor stays busy elsewhere: it never asks for work.
    let mut busy = hello("s2", &["linux"]);
    busy.free = 0;
    ci.agent_hello("linux-1", &busy).expect("hello");
    for _ in 0..8 {
        clock.advance(5_000);
        ci.agent_hello("linux-1", &busy).expect("hello");
    }
    let build = ci.build("apps/site", number).expect("build");
    assert_eq!(build.status, BuildStatus::Queued, "{build:?}");
    join(&ci, "linux-2", &["linux"]);
    let task = ci.agent_take("linux-2").expect("looked").expect("another agent takes it");
    assert_eq!(task.order.number, number);
}

/// A step on an agent is running from when the agent says it started, and cancelled when the agent
/// goes away for good with it in the middle (#1164).
#[test]
fn a_step_on_an_agent_is_running_until_it_settles_or_the_agent_is_gone() {
    let disk = OnDisk::new("agentes-passo-rodando");
    let clock = ManualClock::at(1_000_000);
    let ci = core(&disk, Some(&clock));
    ci.set_agent_grace(Duration::from_secs(60));
    join(&ci, "linux-1", &["linux"]);
    let number = job(&ci, "apps/site", json!({ "agent": "linux", "steps": [{}, {}] }));
    let run = ci.agent_take("linux-1").expect("looked").expect("a build").lease.id;
    let seen = || {
        let stages = ci.stages("apps/site", number).expect("stages");
        let steps: Vec<String> = stages[0].steps.iter().map(|step| step.status.clone()).collect();
        (stages[0].status.clone(), steps)
    };
    assert_eq!(seen(), ("pending".into(), vec!["pending".into(), "pending".into()]));

    let first = ci.stages("apps/site", number).expect("stages")[0].steps[0].node.clone();
    let started = ravenrs_flows_runtime::StepRecord::Started { node: first };
    assert!(ci.agent_steps("linux-1", &run, &[started]).expect("written").held);
    assert_eq!(seen(), ("running".into(), vec!["running".into(), "pending".into()]));

    clock.advance(121_000);
    ci.tick_agents();
    assert_eq!(ci.build("apps/site", number).expect("build").status, BuildStatus::Interrupted);
    assert_eq!(seen(), ("failed".into(), vec!["cancelled".into(), "pending".into()]));
}
