//! The fleet (#1215), whole: agents as programs, one on a machine as loaded as the test says, and the
//! machines of a template reached by a fake `ssh`, listed by a fake `tailscale`.
//!
//! Every "machine" here is this one: what differs is the load each file says it has, and the folder of
//! each agent.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rpw_core::agents::AgentTemplate;
use rpw_plugin_agent_remote::AgentRemotePlugin;
use rpw_plugin_api::BuildStatus;
use serde_json::{Value, json};

use crate::common::{Agent, Folder, Server, program};

/// A load no machine takes a build under, and one every machine does, as `/proc/loadavg` has them.
const LOADED: &str = "5600.00 4000.00 3000.00 9/900 1234\n";
const IDLE: &str = "0.01 0.01 0.01 1/900 1234\n";

const LABELED: &str = r#"
[pipeline]
agent = { label = "frota" }

[[stages]]
name = "Build"
steps = ["echo feito-na-frota"]
"#;

/// An agent of the label `frota` whose load is what `file` says.
fn loaded_agent(server: &Server, name: &str, dir: &Path, file: &Path) -> Agent {
    let token = server.ci.agent_token(name, &["frota".to_owned()], 1).expect("the token");
    let file = file.display().to_string();
    let extra = ["--load-from", file.as_str(), "--max-load", "0.7", "--min-free-memory", "off"];
    let agent = Agent::start(server, name, &dir.join(name), "frota", Some(&token), &extra);
    assert!(server.wait(Duration::from_secs(30), |_| server.connected(name)), "{name} connected");
    agent
}

fn load_file(dir: &Path, name: &str, load: &str) -> PathBuf {
    let file = dir.join(format!("{name}.loadavg"));
    std::fs::write(&file, load).expect("the load");
    file
}

#[test]
fn the_build_goes_to_the_idle_machine_and_waits_saying_why_when_none_is() {
    let server = Server::start("frota", 0, Duration::from_secs(60));
    let there = Folder::new("frota-maquinas");
    let heavy_load = load_file(&there.0, "pesada", LOADED);
    let light_load = load_file(&there.0, "leve", IDLE);
    let _heavy = loaded_agent(&server, "pesada", &there.0, &heavy_load);
    let _light = loaded_agent(&server, "leve", &there.0, &light_load);
    server.job("apps/site", LABELED);

    let first = server.request("apps/site");
    let status = server.wait_end("apps/site", first, Duration::from_secs(60));
    assert_eq!(status, BuildStatus::Succeeded, "{:#?}", server.log("apps/site", first));
    let machine = server.ci.build("apps/site", first).expect("the build").machine.expect("its machine");
    assert_eq!(machine.host, "leve", "{machine:?}");

    // Both loaded: it waits, and says for what.
    std::fs::write(&light_load, LOADED).expect("the load");
    let busy = |ci: &rpw_core::Ci| {
        let agents = ci.agents().expect("agents");
        agents.iter().all(|agent| agent.hello.as_ref().is_some_and(|hello| hello.busy_reason.is_some()))
    };
    assert!(server.wait(Duration::from_secs(20), busy), "{:#?}", server.ci.agents());
    let second = server.request("apps/site");
    std::thread::sleep(Duration::from_secs(2));
    let build = server.ci.build("apps/site", second).expect("the build");
    assert_eq!(build.status, BuildStatus::Queued, "{build:?}");
    let why = server.ci.waiting_for("apps/site", second).expect("why").why;
    assert!(why.starts_with("esperando máquina ociosa: leve carga "), "{why}");
    assert!(why.contains(", pesada carga "), "{why}");

    // One goes idle: the build leaves by itself, with nobody asking again.
    std::fs::write(&light_load, IDLE).expect("the load");
    let since = Instant::now();
    let left = server.wait(Duration::from_secs(20), |ci| {
        ci.build("apps/site", second).expect("the build").status != BuildStatus::Queued
    });
    assert!(left, "{:?}", server.ci.waiting_for("apps/site", second));
    assert!(since.elapsed() < Duration::from_secs(10), "it took {:?}", since.elapsed());
    assert_eq!(server.wait_end("apps/site", second, Duration::from_secs(60)), BuildStatus::Succeeded);
}

/// What a step does now on an agent (#1209): a few processes while it runs, and nothing once it ended.
#[cfg(unix)]
#[test]
fn the_server_sees_what_a_step_does_on_an_agent() {
    let server = Server::start("atividade", 0, Duration::from_secs(60));
    let there = Folder::new("atividade-la");
    let file = load_file(&there.0, "leve", IDLE);
    let _agent = loaded_agent(&server, "leve", &there.0, &file);
    let pipeline = "[pipeline]\nagent = { label = \"frota\" }\n\n[[stages]]\nname = \"Build\"\nsteps = [\"sleep 14 & sleep 14 & wait\"]\n";
    server.job("apps/site", pipeline);
    let number = server.request("apps/site");
    let processes = |ci: &rpw_core::Ci| {
        let stages = ci.stages("apps/site", number).expect("the stages");
        let step = stages.iter().flat_map(|stage| &stage.steps).find(|step| step.title.contains("sleep"));
        step.and_then(|step| step.activity.as_ref()).map(|activity| activity.processes)
    };
    let seen = server.wait(Duration::from_secs(30), |ci| processes(ci).is_some_and(|n| n >= 3));
    assert!(seen, "{:#?}\n{:#?}", server.ci.stages("apps/site", number), server.log("apps/site", number));
    assert_eq!(server.wait_end("apps/site", number, Duration::from_secs(60)), BuildStatus::Succeeded);
    assert_eq!(processes(&server.ci), None, "nothing runs any more");
}

/// The fake `ssh` (and `tailscale`) of a test, with the files that say what each machine answers.
struct Network {
    folder: Folder,
    program: PathBuf,
}

impl Network {
    fn new(name: &str) -> Self {
        let folder = Folder::new(name);
        let program = folder.0.join(format!("ssh-falso{}", std::env::consts::EXE_SUFFIX));
        std::fs::copy(env!("CARGO_BIN_EXE_rpw-ssh-falso"), &program).expect("the fake");
        std::fs::create_dir_all(folder.0.join("cargas")).expect("the folder of the loads");
        Self { folder, program }
    }

    /// What `host` answers: its load average and its CPUs.
    fn answers(&self, host: &str, load1: f64, cpus: u32) {
        let text = format!("{load1} 0.50 0.40 1/900 1234\n{cpus}\n");
        std::fs::write(self.folder.0.join("cargas").join(host), text).expect("the load");
    }

    fn program(&self) -> String {
        self.program.display().to_string()
    }

    /// The folder of the agent on `host`.
    fn folder(&self, host: &str) -> String {
        self.folder.0.join(format!("agente-{host}")).display().to_string()
    }

    fn template(&self, name: &str, hosts: Value, per_host: Value) -> AgentTemplate {
        AgentTemplate {
            name: name.into(),
            labels: vec!["frota".into()],
            launcher: "agent-remote".into(),
            settings: json!({
                "hosts": hosts, "per_host": per_host,
                "ssh": self.program(), "programa": program(),
                "max_load": "off", "min_free_memory": "off",
            }),
            executors: 1,
            max_agents: 3,
            idle_ms: 60_000,
        }
    }
}

fn fleet_server(name: &str) -> Server {
    Server::with(name, 0, Duration::from_secs(60), vec![Arc::new(AgentRemotePlugin::new())])
}

#[test]
fn a_template_with_hosts_brings_the_agent_up_on_the_least_loaded_one() {
    let server = fleet_server("hosts");
    let network = Network::new("hosts-rede");
    // `sumida` answers nothing, as a machine switched off.
    network.answers("carregada", 4.0, 8);
    network.answers("folgada", 0.8, 8);
    let template = network.template(
        "frota",
        json!(["carregada", "folgada", "sumida"]),
        json!({
            "carregada": { "folder": network.folder("carregada") },
            "folgada": { "folder": network.folder("folgada") },
            "sumida": { "folder": network.folder("sumida") },
        }),
    );
    server.ci.save_agent_template(&template).expect("the template");
    server.job("apps/site", LABELED);
    let number = server.request("apps/site");
    let status = server.wait_end("apps/site", number, Duration::from_secs(60));
    let lines = server.ci.log().lines();
    assert_eq!(status, BuildStatus::Succeeded, "{:#?}\n{lines:#?}", server.log("apps/site", number));
    let build = server.ci.build("apps/site", number).expect("the build");
    let machine = build.machine.expect("its machine");
    assert_eq!(machine.host, "folgada", "{machine:?}");
    assert!(machine.name.starts_with("frota-folgada-"), "{machine:?}");
    assert!(Path::new(&network.folder("folgada")).join(rpw_agent::KEY_FILE).is_file());
    assert!(!Path::new(&network.folder("carregada")).exists(), "nothing started on the loaded one");

    let skipped = |ci: &rpw_core::Ci| {
        ci.log().lines().iter().any(|line| line.contains("a máquina sumida foi pulada: sem resposta"))
    };
    assert!(server.wait(Duration::from_secs(10), skipped), "{:#?}", server.ci.log().lines());
}

#[test]
fn a_machine_that_hangs_is_skipped_after_five_seconds_and_the_build_goes_on() {
    let server = fleet_server("pendurada");
    let network = Network::new("pendurada-rede");
    network.answers("boa", 0.8, 8);
    std::fs::write(network.folder.0.join("cargas").join("travada"), "pendurado").expect("the load");
    let template = network.template(
        "frota",
        json!(["travada", "boa"]),
        json!({
            "boa": { "folder": network.folder("boa") },
            "travada": { "folder": network.folder("travada") },
        }),
    );
    server.ci.save_agent_template(&template).expect("the template");
    server.job("apps/site", LABELED);
    let number = server.request("apps/site");
    let status = server.wait_end("apps/site", number, Duration::from_secs(60));
    assert_eq!(status, BuildStatus::Succeeded, "{:#?}", server.ci.log().lines());
    let machine = server.ci.build("apps/site", number).expect("the build").machine.expect("its machine");
    assert_eq!(machine.host, "boa");
    let skipped = |ci: &rpw_core::Ci| {
        ci.log()
            .lines()
            .iter()
            .any(|line| line.contains("a máquina travada foi pulada: não respondeu em 5 s"))
    };
    assert!(server.wait(Duration::from_secs(10), skipped), "{:#?}", server.ci.log().lines());
}

#[test]
fn a_machine_of_the_tailnet_without_the_tag_never_gets_an_agent() {
    let server = fleet_server("tailnet");
    let network = Network::new("tailnet-rede");
    let peer = |name: &str, online: bool, tags: &[&str]| json!({ "DNSName": format!("{name}.rede.ts.net."), "OS": "linux", "Online": online, "Tags": tags });
    let status = json!({
        "BackendState": "Running",
        "Peer": {
            "a": peer("oficina", true, &["tag:rpw"]),
            "b": peer("loja", true, &["tag:producao"]),
            "c": peer("notebook", false, &["tag:rpw"]),
            "d": { "DNSName": "celular.rede.ts.net.", "OS": "iOS", "Online": true },
        }
    });
    std::fs::write(network.folder.0.join("tailscale.json"), status.to_string()).expect("the tailnet");
    // The one without the tag is by far the idlest, and still never chosen.
    network.answers("oficina.rede.ts.net", 3.0, 8);
    network.answers("loja.rede.ts.net", 0.0, 64);
    network.answers("notebook.rede.ts.net", 0.0, 64);
    let template = network.template(
        "frota",
        json!({ "tailscale": { "tag": "tag:rpw", "program": network.program() } }),
        json!({ "oficina": { "folder": network.folder("oficina") } }),
    );
    server.ci.save_agent_template(&template).expect("the template");
    server.job("apps/site", LABELED);
    let number = server.request("apps/site");
    let status = server.wait_end("apps/site", number, Duration::from_secs(60));
    assert_eq!(status, BuildStatus::Succeeded, "{:#?}", server.ci.log().lines());
    let machine = server.ci.build("apps/site", number).expect("the build").machine.expect("its machine");
    assert_eq!(machine.host, "oficina");

    let names: Vec<String> =
        server.ci.machines(0, "teste").expect("the machines").into_iter().map(|m| m.name).collect();
    assert!(names.contains(&"oficina".to_owned()), "{names:?}");
    assert!(!names.iter().any(|name| name == "loja" || name == "celular"), "{names:?}");
}

/// A machine with the tag becomes one of the server with a click (#1217), and one without it is not there.
#[cfg(unix)]
#[test]
fn a_marked_machine_of_the_tailnet_gets_an_agent_to_stay() {
    use std::os::unix::fs::PermissionsExt;

    use rpw_core::agents::InstallState;

    let server = fleet_server("adicionar");
    let network = Network::new("adicionar-rede");
    let peer = |name: &str, online: bool, tags: &[&str]| json!({ "DNSName": format!("{name}.rede.ts.net."), "OS": "linux", "Online": online, "Tags": tags });
    let status = json!({ "BackendState": "Running", "Peer": {
        "a": peer("oficina", true, &["tag:rpw"]),
        "b": peer("loja", true, &["tag:producao"]),
        "c": peer("notebook", false, &["tag:rpw"]),
    } });
    std::fs::write(network.folder.0.join("tailscale.json"), status.to_string()).expect("the tailnet");
    // In place of the agent of the machine, one that runs it without a service: the test leaves none here.
    let (there, pid) = (network.folder.0.join("rpw-agent-de-la"), network.folder.0.join("pid"));
    let script = format!(
        "#!/bin/sh\n[ \"$1 $2\" = 'servico instalar' ] || exit 9\nshift 2\nread -r token\n\
         echo \"$token\" | '{}' \"$@\" --pasta '{}' > /dev/null 2>&1 &\necho $! > '{}'\necho instalado\n",
        program(),
        network.folder("oficina"),
        pid.display(),
    );
    std::fs::write(&there, script).expect("the script");
    std::fs::set_permissions(&there, std::fs::Permissions::from_mode(0o755)).expect("runs");
    let settings = json!({
        "ssh": network.program(), "tailscale": network.program(), "program": there.display().to_string(),
    });
    server.ci.configure_plugin("agent-remote", settings).expect("the settings");

    let names = |ci: &rpw_core::Ci| -> Vec<(String, bool)> {
        let new = ci.new_machines().expect("the machines");
        assert!(new.why.is_none(), "{new:?}");
        new.machines.into_iter().map(|machine| (machine.host.name, machine.host.online)).collect()
    };
    assert_eq!(names(&server.ci), [("notebook".to_owned(), false), ("oficina".to_owned(), true)]);
    let refused = server.ci.install_machine("loja", "ana").expect_err("it has no tag").to_string();
    assert!(refused.contains("marcada"), "{refused}");

    server.ci.install_machine("oficina", "ana").expect("asked");
    let came = server.wait(Duration::from_secs(60), |_| server.connected("oficina"));
    assert!(came, "{:#?}\n{:#?}", server.ci.new_machines(), server.ci.log().lines());
    // It is one of the fleet, and no longer one to add.
    assert_eq!(names(&server.ci), [("notebook".to_owned(), false)]);
    assert!(server.ci.install_machine("oficina", "ana").is_err(), "it is in already");
    let machines = server.ci.machines(0, "teste").expect("the machines");
    assert!(machines.iter().any(|machine| machine.name == "oficina" && machine.online), "{machines:#?}");

    // One that cannot be reached says why, and may be tried again.
    server.ci.configure_plugin(
        "agent-remote",
        json!({ "ssh": network.program(), "tailscale": network.program(), "program": "/nao/ha/rpw-agent" }),
    ).expect("the settings");
    server.ci.install_machine("notebook", "ana").expect("asked");
    let failed = |ci: &rpw_core::Ci| {
        let new = ci.new_machines().expect("the machines");
        let install = new.machines.into_iter().find_map(|machine| machine.install);
        install.is_some_and(|install| install.state == InstallState::Failed && install.lines.len() > 1)
    };
    assert!(server.wait(Duration::from_secs(30), failed), "{:#?}", server.ci.new_machines());
    server.ci.install_machine("notebook", "ana").expect("again");

    let pid = std::fs::read_to_string(&pid).expect("the agent's process");
    let _ = std::process::Command::new("kill").arg(pid.trim()).status();
}

#[test]
fn each_machine_of_a_template_is_tried_and_the_answer_says_what_is_wrong() {
    let server = fleet_server("conferir");
    let network = Network::new("conferir-rede");
    network.answers("boa", 0.8, 8);
    network.answers("sem-agente", 0.8, 8);
    let template = network.template(
        "frota",
        json!(["boa", "sem-agente", "sumida"]),
        json!({ "sem-agente": { "program": network.folder.0.join("nao-existe").display().to_string() } }),
    );
    server.ci.save_agent_template(&template).expect("the template");

    let found = server.ci.check_machines(rpw_agent::VERSION).expect("the check");
    let names: Vec<&str> = found.iter().map(|check| check.host.name.as_str()).collect();
    assert_eq!(names, ["boa", "sem-agente", "sumida"]);
    assert!(found.iter().all(|check| check.template == "frota"), "{found:#?}");
    let good = &found[0];
    assert!(good.ready && good.host.why.is_none() && good.wanted_version.is_none(), "{good:#?}");
    assert_eq!(good.host.version.as_deref(), Some(rpw_agent::VERSION));
    let without = &found[1];
    assert!(!without.ready && without.host.reached && without.host.version.is_none(), "{without:#?}");
    assert!(without.host.why.as_deref().is_some_and(|why| why.contains("não roda lá")), "{without:#?}");
    let gone = &found[2];
    assert!(!gone.ready && !gone.host.reached && gone.host.why.is_some(), "{gone:#?}");

    // Another version is said, and the machine still serves.
    let found = server.ci.check_machines("9.9.9").expect("the check");
    assert!(found[0].ready, "{found:#?}");
    assert_eq!(found[0].wanted_version.as_deref(), Some("9.9.9"));
    assert!(found[2].wanted_version.is_none(), "no version came from it");
}

#[test]
fn the_agent_says_whether_the_server_is_reached_from_its_machine() {
    let server = fleet_server("volta");
    let ask = |url: &str| {
        std::process::Command::new(program()).args(["--check-server", url]).output().expect("the agent")
    };
    let reached = ask(&server.url);
    assert!(reached.status.success(), "{reached:?}");
    let refused = ask("http://127.0.0.1:1");
    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("http://127.0.0.1:1/health"), "{refused:?}");
}

/// The limit may be in a group of the system above the agent (#1162): a build that says how much memory it takes
/// waits for that group to have it, even with memory left on the machine.
#[test]
fn a_build_that_says_its_memory_waits_for_the_group_of_the_agent_to_have_it() {
    let server = Server::start("grupo", 0, Duration::from_secs(60));
    let there = Folder::new("grupo-la");
    let slice = there.0.join("user-1000.slice");
    std::fs::create_dir_all(slice.join("agent.service")).expect("the groups");
    let used = |megabytes: u64| {
        std::fs::write(slice.join("memory.current"), format!("{}\n", megabytes << 20)).expect("the use");
    };
    std::fs::write(slice.join("memory.high"), format!("{}\n", 1024_u64 << 20)).expect("the limit");
    std::fs::write(slice.join("memory.max"), "max\n").expect("no other limit");
    used(900);
    let token = server.ci.agent_token("mesa", &["frota".to_owned()], 1).expect("the token");
    let (load, groups) = (load_file(&there.0, "mesa", IDLE), slice.display().to_string());
    let load = load.display().to_string();
    let extra = [
        "--load-from",
        load.as_str(),
        "--min-free-memory",
        "off",
        "--groups-from",
        groups.as_str(),
        "--capacidade",
        "cpu=4,memoria=64G",
    ];
    let _agent = Agent::start(&server, "mesa", &there.0.join("mesa"), "frota", Some(&token), &extra);
    assert!(server.wait(Duration::from_secs(30), |_| server.connected("mesa")), "connected");

    let pipeline =
        LABELED.replace("[pipeline]\n", "[pipeline]\nresources = { cpu = 2, memory = \"512M\" }\n");
    server.job("apps/site", &pipeline);
    let number = server.request("apps/site");
    let why = |ci: &rpw_core::Ci| ci.waiting_for("apps/site", number).map(|waiting| waiting.why);
    let said =
        server.wait(Duration::from_secs(20), |ci| why(ci).is_ok_and(|why| why.contains("user-1000.slice")));
    assert!(said, "{:?}", why(&server.ci));
    assert_eq!(server.ci.build("apps/site", number).expect("the build").status, BuildStatus::Queued);

    used(100);
    let status = server.wait_end("apps/site", number, Duration::from_secs(60));
    assert_eq!(status, BuildStatus::Succeeded, "{:#?}", server.log("apps/site", number));
}
