//! Priority that holds while builds run (#1438): the short one goes in beside the long one, which
//! gives it the CPU and gets it back; one that never yields keeps its share; one that is exclusive
//! keeps the machine; memory is never given.

use std::sync::Arc;
use std::time::{Duration, Instant};

use rpw_core::agents::Hello;
use rpw_core::capacity::{Capacity, Reading, Rules};
use rpw_core::machines::Machine;
use rpw_core::yielding::{KIND, Yielded};
use rpw_core::{Ci, Executors, JobSpec};
use rpw_plugin_api::testing::FakeLines;
use rpw_plugin_api::{
    ALONE, BuildRequest, BuildStatus, CiPlugin, FormatError, Pipeline, PipelineFormat, Resources, SHARED,
    Yield,
};
use serde_json::json;

use crate::agents::{core, hello, join};
use crate::common::{OnDisk, ready};

const GB: u64 = 1 << 30;

/// The pipelines of `fake-lines` with what they take and whether they yield first:
/// `8;6;no;Espera: ~60000` takes 8 cores and 6 GB and never gives the CPU.
struct Yielding;

impl PipelineFormat for Yielding {
    fn id(&self) -> &str {
        "cede"
    }
    fn file_names(&self) -> Vec<String> {
        Vec::new()
    }
    fn read(&self, job: &str, text: &str) -> Result<Pipeline, Vec<FormatError>> {
        let mut parts = text.splitn(4, ';');
        let mut number = || parts.next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
        let (cpu, gb) = (number(), number());
        let mode = parts.next().and_then(Yield::parse).unwrap_or_default();
        let mut pipeline = FakeLines.read(job, parts.next().unwrap_or_default())?;
        for node in &mut pipeline.flow.nodes {
            // `Mede: @exclusive` and `Mede: @share`, around the steps of a stage that is exclusive.
            match node.title.as_deref() {
                Some("@exclusive") => node.kind = ALONE.to_owned(),
                Some("@share") => node.kind = SHARED.to_owned(),
                _ => {}
            }
        }
        let memory_bytes = Some(u64::from(gb) * GB);
        pipeline.resources = vec![Resources { when: None, cpu: Some(cpu), memory_bytes }];
        pipeline.yield_cpu = mode;
        Ok(pipeline)
    }
}

struct Plugin;

impl ravenrs_app::Module for Plugin {
    fn name(&self) -> &str {
        "cede"
    }
    fn manifest(&self) -> ravenrs_app::ModuleManifest {
        ravenrs_app::ModuleManifest::new().version("1.0.0").unwrap_or_default()
    }
}

impl CiPlugin for Plugin {
    fn pipeline_formats(&self) -> Vec<Arc<dyn PipelineFormat>> {
        vec![Arc::new(Yielding)]
    }
}

/// The server's machine has `free_gb` of its 16 GB free, measured, from now on.
fn measured(ci: &Ci, free_gb: u64) {
    ci.set_machine_probe(move || Reading {
        machine: Machine {
            cpus: Some(8),
            mem_total_bytes: Some(16 * GB),
            mem_free_bytes: Some(free_gb * GB),
            ..Machine::default()
        },
        ..Reading::default()
    });
}

fn yielding(cpu: u32, gb: u64) -> Arc<Ci> {
    let ci = ready();
    measured(&ci, 8);
    ci.add_plugin(Arc::new(Plugin));
    ci.apply_plugins().expect("on");
    ci.set_rules(Rules { capacity: Some(Capacity { cpu, memory_bytes: gb * GB }), ..Rules::default() });
    Arc::new(ci)
}

/// The first build of a job that is `pipeline`, asked with `priority`.
fn ask(ci: &Ci, name: &str, pipeline: &str, priority: i32) {
    ci.save_job(JobSpec::new(name, "cede", pipeline)).expect("saved");
    ci.request_build(BuildRequest::new(name, "teste").priority(priority)).expect("asked");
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

fn log(ci: &Ci, job: &str) -> Vec<String> {
    ci.build_log(job, 1, 0).expect("log").into_iter().map(|line| line.text).collect()
}

fn why(ci: &Ci, job: &str) -> String {
    ci.waiting_for(job, 1).expect("why").why
}

/// What the build of `job` kept of the time it gave the CPU.
fn gave(ci: &Ci, job: &str) -> Option<Yielded> {
    let kept = ci.attachments(job, 1).expect("attachments").into_iter().find(|one| one.kind == KIND)?;
    serde_json::from_slice(&ci.attachment_bytes(kept.id).expect("bytes")).ok()
}

#[test]
fn a_short_urgent_build_runs_beside_the_long_one_which_gives_the_cpu_and_gets_it_back() {
    // One place of capacity, and the long one has it.
    let ci = yielding(1, 12);
    ask(&ci, "longo", "1;0;yes;Bateria: ~2500", 0);
    let executors = Executors::start(ci.clone(), 3, Duration::from_millis(10));
    until("the long one runs", || status(&ci, "longo") == BuildStatus::Running);

    // Of the same priority, nobody gives way: it waits as it always did.
    ask(&ci, "igual", "1;0;yes;Passo: ~50", 0);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(status(&ci, "igual"), BuildStatus::Queued);
    assert_eq!(why(&ci, "igual"), "não cabe: pede 1 núcleo, não sobra nenhum");

    // Of higher priority, it goes in at once, and the long one goes on.
    let asked = Instant::now();
    ask(&ci, "curto", "1;0;yes;Publica: ~400", 5);
    until("the short one runs beside it", || status(&ci, "curto") == BuildStatus::Running);
    assert!(asked.elapsed() < Duration::from_secs(10), "{:?}", asked.elapsed());
    assert_eq!(status(&ci, "longo"), BuildStatus::Running, "nobody stopped it");
    let said = |start: &str| log(&ci, "longo").iter().any(|line| line.starts_with(start));
    until("the long one hears of it", || {
        said("cedendo a CPU a curto #1") || said("curto #1, de prioridade maior")
    });
    let lowered = said("cedendo a CPU a curto #1");
    if lowered {
        assert_eq!(ci.yielding_now(), [("longo".to_owned(), 1, "curto #1".to_owned())]);
    } else {
        // A system where this user cannot give the share back: side by side, and the log says so.
        assert_ne!(std::env::consts::OS, "macos", "{:#?}", log(&ci, "longo"));
    }

    until("the short one ends", || status(&ci, "curto") == BuildStatus::Succeeded);
    until("the share is back", || ci.yielding_now().is_empty());
    assert_eq!(status(&ci, "longo"), BuildStatus::Running);
    until("the long one ends", || status(&ci, "longo") == BuildStatus::Succeeded);
    until("the one that waited ran", || status(&ci, "igual") == BuildStatus::Succeeded);

    // What it gave is kept with it, and only with it.
    let summary = ci.summary("longo", 1).expect("the summary");
    if lowered {
        let gave = gave(&ci, "longo").expect("kept");
        assert_eq!(
            (gave.periods.len(), gave.periods[0].job.as_str(), gave.periods[0].number),
            (1, "curto", 1)
        );
        assert!((300..5000).contains(&gave.total_ms), "{gave:?}");
        assert!(gave.words().starts_with("cedeu a CPU por ") && gave.words().ends_with(" a curto #1"));
        assert_eq!(summary.yielded.as_ref(), Some(&gave));
        assert!(log(&ci, "longo").iter().any(|line| line.starts_with("CPU de volta: cedeu por ")));
        let text = rpw_core::summary::to_markdown(&summary);
        assert!(text.contains(&gave.words()), "{text}");
    } else {
        assert_eq!((gave(&ci, "longo"), summary.yielded), (None, None));
    }
    assert_eq!(gave(&ci, "curto"), None, "one that never gave has no line");
    assert_eq!(ci.summary("curto", 1).expect("the summary").yielded, None);
    executors.stop();
}

#[test]
fn one_that_never_yields_keeps_its_share_and_the_urgent_one_runs_beside_it_only_if_it_fits() {
    let ci = yielding(2, 12);
    ask(&ci, "firme", "1;0;no;Mede: ~60000", 0);
    let executors = Executors::start(ci.clone(), 3, Duration::from_millis(10));
    until("it runs", || status(&ci, "firme") == BuildStatus::Running);
    ask(&ci, "cabe", "1;0;yes;Passo: ~60000", 5);
    until("the one that fits runs beside it", || status(&ci, "cabe") == BuildStatus::Running);
    assert!(ci.yielding_now().is_empty(), "its share did not change");
    std::thread::sleep(Duration::from_millis(200));
    assert!(ci.yielding_now().is_empty(), "its share did not change");
    assert!(
        !log(&ci, "firme").iter().any(|line| line.contains("prioridade maior")),
        "{:#?}",
        log(&ci, "firme")
    );
    ci.cancel("cabe", 1, "chega").expect("cancelled");
    until("gone", || status(&ci, "cabe") != BuildStatus::Running);

    ask(&ci, "grande", "2;0;yes;Passo: ~50", 5);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(status(&ci, "grande"), BuildStatus::Queued);
    assert_eq!(why(&ci, "grande"), "não cabe: pede 2 núcleos, sobra 1, e firme #1 não cede a CPU");
    ci.cancel("firme", 1, "chega").expect("cancelled");
    until("with the machine free it goes", || status(&ci, "grande") == BuildStatus::Succeeded);
    executors.stop();
}

#[test]
fn an_exclusive_build_keeps_the_machine_and_starts_only_when_it_is_empty() {
    // With no capacity said: it holds by the builds that run, whatever they weigh.
    let ci = ready();
    ci.add_plugin(Arc::new(Plugin));
    ci.apply_plugins().expect("on");
    let ci = Arc::new(ci);
    ask(&ci, "medida", "1;0;exclusive;Mede: ~60000", 0);
    let executors = Executors::start(ci.clone(), 3, Duration::from_millis(10));
    until("it runs", || status(&ci, "medida") == BuildStatus::Running);
    ask(&ci, "urgente", "1;0;yes;Passo: ~60000", i32::MAX);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(status(&ci, "urgente"), BuildStatus::Queued, "not even the highest priority");
    assert_eq!(why(&ci, "urgente"), "espera medida #1, que não divide a máquina");
    let view = ci.summary("urgente", 1).expect("the summary");
    assert_eq!(view.waiting.as_deref(), Some("espera medida #1, que não divide a máquina"));

    ci.cancel("medida", 1, "chega").expect("cancelled");
    until("the machine is free: it goes", || status(&ci, "urgente") == BuildStatus::Running);

    // And one that is exclusive in the queue waits for the machine to be empty.
    ask(&ci, "outra-medida", "1;0;exclusive;Mede: ~50", i32::MAX);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(status(&ci, "outra-medida"), BuildStatus::Queued);
    assert_eq!(why(&ci, "outra-medida"), "não divide a máquina: espera urgente #1 terminar");
    ci.cancel("urgente", 1, "chega").expect("cancelled");
    until("alone, it goes", || status(&ci, "outra-medida") == BuildStatus::Succeeded);
    executors.stop();
}

#[test]
fn a_stage_that_is_exclusive_has_the_machine_alone_only_while_it_runs() {
    let ci = yielding(8, 12);
    ask(&ci, "bateria", "1;0;yes;Testa: ~600\nMede: @exclusive\nMede: ~900\nMede: @share\nFecha: ~1500", 0);
    let executors = Executors::start(ci.clone(), 4, Duration::from_millis(10));
    until("it runs", || status(&ci, "bateria") == BuildStatus::Running);
    // Before that stage it shares the machine as any other.
    ask(&ci, "vizinho", "1;0;yes;Passo: ~1500", 0);
    until("beside it", || status(&ci, "vizinho") == BuildStatus::Running);

    // At the stage it waits for the neighbour, and meanwhile nothing of its priority comes.
    let said = |part: &str| log(&ci, "bateria").iter().any(|line| line.contains(part));
    until("it waits", || said("esperando a máquina só para este estágio, com vizinho #1"));
    ask(&ci, "comum", "1;0;yes;Passo: ~50", 0);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(status(&ci, "comum"), BuildStatus::Queued);
    assert_eq!(why(&ci, "comum"), "espera bateria #1, que espera a máquina só para ele");
    assert!(!said("a máquina é só deste estágio"), "not with the neighbour running");

    // It has it once the neighbour ended, and not even the highest priority comes.
    until("alone", || said("a máquina é só deste estágio"));
    assert_eq!(status(&ci, "vizinho"), BuildStatus::Succeeded);
    ask(&ci, "urgente", "1;0;yes;Passo: ~50", i32::MAX);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(status(&ci, "urgente"), BuildStatus::Queued);
    assert_eq!(why(&ci, "urgente"), "espera bateria #1, que não divide a máquina");
    let machines = ci.machines(4, "0").expect("the machines");
    assert_eq!(machines[0].builds[0].sharing.as_deref(), Some("não divide a máquina neste estágio"));

    // The stage ends and the build goes on: who waited runs beside the rest of it.
    until("the others run", || {
        status(&ci, "urgente") == BuildStatus::Succeeded && status(&ci, "comum") == BuildStatus::Succeeded
    });
    assert_eq!(status(&ci, "bateria"), BuildStatus::Running, "the last stage shares the machine");
    until("it ends", || status(&ci, "bateria") == BuildStatus::Succeeded);
    executors.stop();
}

#[test]
fn two_stages_that_want_the_machine_alone_have_it_one_after_the_other_and_a_cancelled_one_lets_it_go() {
    let ci = yielding(8, 12);
    let measures = "1;0;yes;Testa: ~300\nMede: @exclusive\nMede: ~400\nMede: @share\nFecha: ~10";
    ask(&ci, "um", measures, 0);
    ask(&ci, "dois", measures, 0);
    let executors = Executors::start(ci.clone(), 4, Duration::from_millis(10));
    until("both end, and neither waits for the other for ever", || {
        status(&ci, "um") == BuildStatus::Succeeded && status(&ci, "dois") == BuildStatus::Succeeded
    });

    // One cancelled while it has the machine lets it go, as one that fails does.
    ask(&ci, "longa", "1;0;yes;Mede: @exclusive\nMede: ~60000\nMede: @share", 0);
    let alone = |job: &str| log(&ci, job).iter().any(|line| line.starts_with("a máquina é só deste"));
    until("it has the machine", || alone("longa"));
    ask(&ci, "depois", "1;0;yes;Passo: ~10", 0);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(status(&ci, "depois"), BuildStatus::Queued);
    ci.cancel("longa", 1, "chega").expect("cancelled");
    until("the next one runs", || status(&ci, "depois") == BuildStatus::Succeeded);
    assert!(ci.sharing().is_empty());
    executors.stop();
}

#[test]
fn memory_is_never_given_whatever_the_priority() {
    let ci = yielding(8, 4);
    ask(&ci, "longo", "8;3;yes;Bateria: ~60000", 0);
    let executors = Executors::start(ci.clone(), 3, Duration::from_millis(10));
    until("it runs", || status(&ci, "longo") == BuildStatus::Running);
    ask(&ci, "pesado", "2;2;yes;Passo: ~50", 9);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(status(&ci, "pesado"), BuildStatus::Queued);
    assert_eq!(why(&ci, "pesado"), "não cabe: pede 2,0 GB de memória, sobram 1,0 GB");
    ask(&ci, "leve", "2;1;yes;Passo: ~50", 9);
    until("one that fits in the memory goes in over the cores", || {
        status(&ci, "leve") == BuildStatus::Succeeded
    });
    ci.cancel("longo", 1, "chega").expect("cancelled");
    until("and the heavy one when there is memory", || status(&ci, "pesado") == BuildStatus::Succeeded);
    executors.stop();
}

#[test]
fn the_urgent_build_comes_only_with_memory_really_free_and_no_third_comes_when_it_falls() {
    let ci = yielding(1, 12);
    ask(&ci, "longo", "1;0;yes;Bateria: ~60000", 0);
    let executors = Executors::start(ci.clone(), 4, Duration::from_millis(10));
    until("the long one runs", || status(&ci, "longo") == BuildStatus::Running);

    // The capacity has the memory the urgent build says it takes, and the machine does not: it
    // waits, and the long one keeps its share.
    measured(&ci, 1);
    ask(&ci, "curto", "1;1;yes;Publica: ~60000", 5);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(status(&ci, "curto"), BuildStatus::Queued);
    assert_eq!(
        why(&ci, "curto"),
        "pouca memória livre para rodar ao lado de quem cede a CPU: há 1,0 GB, e são precisos 1,0 GB dele e 1,6 GB de folga"
    );
    assert!(ci.yielding_now().is_empty());
    measured(&ci, 8);
    until("with the memory free it goes in", || status(&ci, "curto") == BuildStatus::Running);

    // With the two running the memory falls: no third comes, of any priority, and each says why.
    measured(&ci, 1);
    // An executor that had read the machine just before the fall ends its look first.
    std::thread::sleep(Duration::from_millis(100));
    ask(&ci, "terceiro", "0;0;yes;Passo: ~50", 9);
    ask(&ci, "comum", "0;0;yes;Passo: ~50", 0);
    std::thread::sleep(Duration::from_millis(200));
    let short = "pouca memória livre para rodar ao lado de quem cede a CPU: há 1,0 GB, e são precisos 1,6 GB de folga";
    for job in ["terceiro", "comum"] {
        assert_eq!(status(&ci, job), BuildStatus::Queued, "{job}");
        assert_eq!(why(&ci, job), short, "{job}");
    }
    assert_eq!((status(&ci, "longo"), status(&ci, "curto")), (BuildStatus::Running, BuildStatus::Running));
    measured(&ci, 8);
    // With it free: the one both give the CPU to goes in, and the common one waits for a core.
    until("with it free the urgent one goes", || status(&ci, "terceiro") == BuildStatus::Succeeded);
    assert_eq!(why(&ci, "comum"), "não cabe: pede 1 núcleo, não sobra nenhum");
    ci.cancel("curto", 1, "chega").expect("cancelled");
    ci.cancel("longo", 1, "chega").expect("cancelled");
    until("and the common one after them", || status(&ci, "comum") == BuildStatus::Succeeded);
    executors.stop();
}

#[test]
fn a_build_gives_the_cpu_for_so_long_at_most_and_has_it_back_beside_the_urgent_one() {
    let ci = yielding(1, 12);
    ci.set_max_yielding(Duration::from_millis(300));
    ask(&ci, "longo", "1;0;yes;Bateria: ~60000", 0);
    let executors = Executors::start(ci.clone(), 3, Duration::from_millis(10));
    until("the long one runs", || status(&ci, "longo") == BuildStatus::Running);
    ask(&ci, "curto", "1;0;yes;Publica: ~60000", 5);
    until("the short one runs beside it", || status(&ci, "curto") == BuildStatus::Running);
    let said = |part: &str| log(&ci, "longo").iter().any(|line| line.contains(part));
    until("the long one hears of it", || {
        said("cedendo a CPU a curto #1") || said("de prioridade maior, roda ao lado")
    });
    if said("cedendo a CPU a curto #1") {
        // Past the most it gives, its whole share is back with the urgent one still running.
        until("its share is back", || ci.yielding_now().is_empty());
        assert_eq!(
            (status(&ci, "longo"), status(&ci, "curto")),
            (BuildStatus::Running, BuildStatus::Running)
        );
        assert!(said("CPU de volta: cedeu por ") && said("é o máximo cedendo"), "{:#?}", log(&ci, "longo"));
    } else {
        assert_ne!(std::env::consts::OS, "macos", "{:#?}", log(&ci, "longo"));
    }
    ci.cancel("curto", 1, "chega").expect("cancelled");
    ci.cancel("longo", 1, "chega").expect("cancelled");
    executors.stop();
}

/// What the agent `casa` says: 8 cores and `free_gb` of 16 GB free, running `running`, busy by `busy`
/// and lowering or not.
fn says(ci: &Ci, running: &[String], busy: Option<(&str, bool)>, yields: bool, free_gb: u64) {
    let hello = Hello {
        executors: 4,
        free: if busy.is_some() { 0 } else { 4 - u32::try_from(running.len()).unwrap_or(0) },
        running: running.to_vec(),
        capacity: Some(Capacity { cpu: 8, memory_bytes: 12 * GB }),
        machine: Some(Machine {
            cpus: Some(8),
            load1: Some(9.6),
            mem_total_bytes: Some(16 * GB),
            mem_free_bytes: Some(free_gb * GB),
            ..Machine::default()
        }),
        busy_reason: busy.map(|(reason, _)| reason.to_owned()),
        busy_cpu: busy.is_some_and(|(_, cpu)| cpu),
        yields,
        ..hello("s1", &["linux"])
    };
    ci.agent_hello("casa", &hello).expect("a hello");
}

#[test]
fn an_agent_gets_the_urgent_build_over_its_cores_and_its_load_only_if_it_lowers_the_others() {
    let disk = OnDisk::new("cede-agente");
    let ci = core(&disk, None);
    join(&ci, "casa", &["linux"]);
    says(&ci, &[], None, true, 8);
    let asks = |name: &str, cpu: u32, priority: i32| {
        let pipeline = json!({ "agent": "linux", "steps": [{}], "resources": [{ "cpu": cpu }] });
        ci.save_job(JobSpec::new(name, "agentes", pipeline.to_string())).expect("the job");
        ci.request_build(BuildRequest::new(name, "teste").priority(priority)).expect("asked");
    };
    asks("apps/longo", 8, 0);
    let long = ci.agent_take("casa").expect("looked").expect("the long one");
    assert_eq!(long.order.priority, 0);
    let running = [long.lease.id.clone()];

    // An agent from before: nothing over what it has left, as it always was.
    says(&ci, &running, None, false, 8);
    asks("apps/curto", 1, 5);
    assert!(ci.agent_take("casa").expect("looked").is_none());
    assert_eq!(
        why(&ci, "apps/curto"),
        "esperando máquina ociosa: casa não cabe: pede 1 núcleo, não sobra nenhum"
    );

    // Its memory short, the priority changes nothing.
    says(&ci, &running, Some(("memory 8% free", false)), true, 1);
    assert!(ci.agent_take("casa").expect("looked").is_none());

    // Busy by its load alone, with a build that gives the CPU: the urgent one comes, with its
    // priority, and one of the same priority as the long one does not.
    // Busy by its load alone, and with little memory really free: it does not come yet.
    says(&ci, &running, Some(("load 9.6 on 8 CPUs", true)), true, 1);
    assert!(ci.agent_take("casa").expect("looked").is_none());
    assert_eq!(
        why(&ci, "apps/curto"),
        "esperando máquina ociosa: casa pouca memória livre para rodar ao lado de quem cede a CPU: há 1,0 GB, e são precisos 1,6 GB de folga"
    );

    says(&ci, &running, Some(("load 9.6 on 8 CPUs", true)), true, 8);
    asks("apps/comum", 1, 0);
    let short = ci.agent_take("casa").expect("looked").expect("the short one");
    assert_eq!((short.order.job.as_str(), short.order.priority), ("apps/curto", 5));
    assert!(ci.agent_take("casa").expect("looked").is_none(), "the common one waits");
    assert_eq!(why(&ci, "apps/comum"), "esperando máquina ociosa: casa carga 1,2/CPU");
}
