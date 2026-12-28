//! Priority that holds while builds run, on an agent with real programs (#1438): the urgent build
//! comes over the cores and the load of the machine, the programs of the long one get a smaller share
//! of the CPU meanwhile, nobody is stopped, and the share comes back.
#![cfg(unix)]

use std::process::Command;
use std::time::{Duration, Instant};

use rpw_plugin_api::{BuildRequest, BuildStatus};

use crate::common::{Agent, Folder, Server};

const LONG: Duration = Duration::from_secs(60);

fn until(what: impl Fn() -> bool) -> bool {
    (0..600).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        what()
    })
}

/// How the system schedules `pid`: its priority and its nice value, as `ps` says them, and on Linux
/// the `cpu.weight` of its cgroup, which `ps` does not see; empty when it is gone.
fn share_of(pid: &str) -> String {
    let out = Command::new("ps").args(["-o", "pri=,nice=", "-p", pid]).output().expect("ps");
    let mut said = String::from_utf8_lossy(&out.stdout).split_whitespace().collect::<Vec<_>>().join(" ");
    let group = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap_or_default();
    if let Some(at) = group.lines().find_map(|line| line.strip_prefix("0::"))
        && let Ok(weight) = std::fs::read_to_string(format!("/sys/fs/cgroup{at}/cpu.weight"))
    {
        said.push_str(&format!(" cpu.weight {}", weight.trim()));
    }
    said
}

#[test]
fn the_long_build_gives_the_cpu_to_the_urgent_one_and_gets_it_back_with_the_machine_loaded() {
    let server = Server::start("cede", 0, LONG);
    let dir = Folder::new("cede-agente");
    let notes = Folder::new("cede-notas");
    std::fs::create_dir_all(&notes.0).expect("a folder");
    let (pid_file, stop_file, load_file) = (notes.0.join("pid"), notes.0.join("pare"), notes.0.join("carga"));
    // The second line is the memory free and all of it: 8 GB of 16 GB.
    const ROOMY: &str = "\n8589934592 17179869184\n";
    const TIGHT: &str = "\n1073741824 17179869184\n";
    let loaded = |memory: &str| {
        std::fs::write(&load_file, format!("9999.00 9000.00 8000.00 1/100 1{memory}")).expect("the load");
    };
    std::fs::write(&load_file, format!("0.00 0.00 0.00 1/100 1{ROOMY}")).expect("the load");
    let token = server.ci.agent_token("cede-1", &["teste".to_owned()], 2).expect("a token");
    // One place of capacity, as a machine a long build fills.
    let extra = [
        "--executores",
        "2",
        "--capacidade",
        "cpu=1,memoria=4G",
        "--load-from",
        load_file.to_str().expect("text"),
        "--max-load",
        "0.7",
        "--min-free-memory",
        "off",
    ];
    let _agent = Agent::start(&server, "cede-1", &dir.0, "teste", Some(&token), &extra);
    assert!(until(|| server.connected("cede-1")), "the agent connected");

    let waits = format!(
        "echo $$ > '{}'; while [ ! -f '{}' ]; do sleep 0.2; done",
        pid_file.display(),
        stop_file.display()
    );
    server.job(
        "longo",
        &format!("[pipeline]\nyield = \"yes\"\n\n[[stages]]\nname = \"Bateria\"\nsteps = ['''{waits}''']\n"),
    );
    // Longer than the 5 s between two hellos, for the server to hear who gives the CPU.
    server.job("curto", "[[stages]]\nname = \"Publica\"\nsteps = [\"sleep 8\"]\n");
    server.job("comum", "[[stages]]\nname = \"Passo\"\nsteps = [\"true\"]\n");
    let long = server.request("longo");
    assert!(until(|| pid_file.exists()), "{:#?}", server.log("longo", long));
    let pid = std::fs::read_to_string(&pid_file).expect("the pid").trim().to_owned();
    let before = share_of(&pid);
    assert!(!before.is_empty());

    // The machine gets loaded, as it is with a long build on it: the agent says it is busy.
    // And with little memory really free: the urgent build does not come, and the long one, alone,
    // runs as it did before.
    loaded(TIGHT);
    assert!(until(|| server.ci.agent_busy("cede-1").is_some()), "the agent said it is busy");
    let common = server.request("comum");
    let short =
        server.ci.request_build(BuildRequest::new("curto", "teste").priority(5)).expect("asked").number;
    let running =
        |job: &str, number| server.ci.build(job, number).expect("the build").status == BuildStatus::Running;
    let waits = || server.ci.waiting_for("curto", short).map(|waiting| waiting.why).unwrap_or_default();
    assert!(until(|| waits().contains("pouca memória livre")), "{}", waits());
    std::thread::sleep(Duration::from_secs(6));
    assert!(!running("curto", short), "it waits for the memory");
    assert_eq!(share_of(&pid), before, "a build alone keeps its share");
    assert!(!server.log("longo", long).iter().any(|line| line.contains("prioridade maior")));

    // The memory is free again: within two hellos it runs beside the long one.
    loaded(ROOMY);
    let asked = Instant::now();
    assert!(until(|| running("curto", short)), "{:#?}", server.ci.waiting_for("curto", short));
    assert!(asked.elapsed() < Duration::from_secs(15), "it waited {:?}", asked.elapsed());
    assert!(running("longo", long), "nobody stopped the long one");
    let waiting = server.ci.waiting_for("comum", common).expect("why").why;
    assert!(waiting.contains("carga"), "one of the same priority waits for the machine: {waiting}");

    let said = |start: &str| server.log("longo", long).iter().any(|line| line.starts_with(start));
    assert!(until(|| said("cedendo a CPU a curto #") || said("curto #")), "{:#?}", server.log("longo", long));
    let lowered = said("cedendo a CPU a curto #");
    if lowered {
        assert!(until(|| share_of(&pid) != before), "lowered: {before} → {}", share_of(&pid));
        // The page of the machines says it too, as the agent's hello does.
        let shown = || {
            let machines = server.ci.machines(0, "0").expect("the machines");
            machines.into_iter().flat_map(|machine| machine.builds).find_map(|build| build.sharing)
        };
        let gives = format!("cedendo a CPU a curto #{short}");
        assert!(until(|| shown().as_deref() == Some(gives.as_str())), "{:?}", shown());
    } else {
        assert_ne!(std::env::consts::OS, "macos", "{:#?}", server.log("longo", long));
        assert_eq!(share_of(&pid), before);
    }
    assert_eq!(server.wait_end("curto", short, LONG), BuildStatus::Succeeded);
    assert!(until(|| share_of(&pid) == before), "back: {before} → {}", share_of(&pid));
    assert!(running("longo", long));
    if lowered {
        assert!(until(|| said("CPU de volta: cedeu por ")), "{:#?}", server.log("longo", long));
    }

    std::fs::write(&load_file, format!("0.00 0.00 0.00 1/100 1{ROOMY}")).expect("the load");
    std::fs::write(&stop_file, "").expect("the stop");
    assert_eq!(
        server.wait_end("longo", long, LONG),
        BuildStatus::Succeeded,
        "{:#?}",
        server.log("longo", long)
    );
    assert!(until(|| server.log("longo", long).iter().any(|line| line.starts_with("terminou"))));
    let summary = server.ci.summary("longo", long).expect("a summary");
    assert_eq!(summary.yielded.is_some(), lowered, "{summary:?}");
    if let Some(gave) = &summary.yielded {
        assert!(gave.total_ms >= 2000, "{gave:?}");
        assert_eq!(summary.yielded_words.as_deref(), Some(gave.words().as_str()));
        assert!(gave.words().ends_with(&format!(" a curto #{short}")), "{}", gave.words());
    }
    assert_eq!(server.ci.summary("curto", short).expect("a summary").yielded, None);
    assert_eq!(server.wait_end("comum", common, LONG), BuildStatus::Succeeded);
}

/// How many rounds a second the loop that writes its count in `file` goes, over `window`.
fn rate(file: &std::path::Path, window: Duration) -> f64 {
    let rounds =
        || std::fs::read_to_string(file).ok().and_then(|text| text.trim().parse::<f64>().ok()).unwrap_or(0.0);
    let (from, began) = (rounds(), Instant::now());
    std::thread::sleep(window);
    (rounds() - from) / began.elapsed().as_secs_f64()
}

/// A loop of the shell that counts its rounds in `count` until `stop` is there.
fn counting(count: &std::path::Path, stop: &std::path::Path) -> String {
    format!(
        "i=0; while [ ! -f '{}' ]; do i=$((i+1)); if [ $((i % 5000)) -eq 0 ]; then echo $i > '{}'; fi; done",
        stop.display(),
        count.display()
    )
}

/// Numbers for who decides (#1438): how much of the CPU a build gets alone, how much while it gives
/// it to an urgent build that takes every core, and how much after. It asserts little and prints.
#[test]
#[ignore = "it measures: cargo test -p rpw-agent --test suite measures -- --ignored --nocapture"]
fn measures_what_a_build_gets_of_the_cpu_alone_while_it_gives_it_and_after() {
    let window = Duration::from_secs(6);
    let notes = Folder::new("cede-mede-notas");
    std::fs::create_dir_all(&notes.0).expect("a folder");
    let file = |name: &str| notes.0.join(name);

    // The same loop with no Raven Pennyworth around it.
    let mut direct = Command::new("sh")
        .args(["-c", &counting(&file("direto"), &file("pare-direto"))])
        .spawn()
        .expect("sh");

    let server = Server::start("cede-mede", 0, LONG);
    let dir = Folder::new("cede-mede-agente");
    std::fs::write(file("carga"), "0.00 0.00 0.00 1/100 1\n8589934592 17179869184\n").expect("the load");
    let token = server.ci.agent_token("mede-1", &["teste".to_owned()], 2).expect("a token");
    let load = file("carga");
    let extra = [
        "--executores",
        "2",
        "--capacidade",
        "cpu=1,memoria=4G",
        "--load-from",
        load.to_str().expect("text"),
    ];
    let _agent = Agent::start(&server, "mede-1", &dir.0, "teste", Some(&token), &extra);
    assert!(until(|| server.connected("mede-1")), "the agent connected");

    let cores = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
    let long_step = counting(&file("longo"), &file("pare-longo"));
    server.job("longo", &format!("[[stages]]\nname = \"Bateria\"\nsteps = [\'\'\'{long_step}\'\'\']\n"));
    // The urgent build takes every core for a while.
    let busy = format!(
        "n=0; while [ $n -lt {cores} ]; do (while [ ! -f '{stop}' ]; do :; done) & n=$((n+1)); done; sleep 14; touch '{stop}'; wait",
        stop = file("pare-curto").display()
    );
    server.job("curto", &format!("[[stages]]\nname = \"Publica\"\nsteps = [\'\'\'{busy}\'\'\']\n"));

    let long = server.request("longo");
    assert!(until(|| file("longo").exists()), "{:#?}", server.log("longo", long));
    std::thread::sleep(Duration::from_secs(1));
    // The two at the same time, so that what else the machine does weighs the same on both.
    let (outside_file, long_file) = (file("direto"), file("longo"));
    let beside = std::thread::spawn(move || rate(&outside_file, window));
    let alone = rate(&long_file, window);
    let outside = beside.join().expect("measured");
    std::fs::write(file("pare-direto"), "").expect("the stop");
    let _ = direct.wait();

    let asked = Instant::now();
    let short =
        server.ci.request_build(BuildRequest::new("curto", "teste").priority(5)).expect("asked").number;
    let running =
        |job: &str, number| server.ci.build(job, number).expect("the build").status == BuildStatus::Running;
    assert!(until(|| running("curto", short)));
    let came_in = asked.elapsed();
    let said = |start: &str| server.log("longo", long).iter().any(|line| line.starts_with(start));
    assert!(until(|| said("cedendo a CPU a curto #") || said("curto #")), "{:#?}", server.log("longo", long));
    let lowered = said("cedendo a CPU a curto #");
    std::thread::sleep(Duration::from_secs(2));
    let giving = rate(&file("longo"), window);
    assert_eq!(server.wait_end("curto", short, LONG), BuildStatus::Succeeded);
    if lowered {
        assert!(until(|| said("CPU de volta: cedeu por ")));
    }
    std::thread::sleep(Duration::from_secs(1));
    let after = rate(&file("longo"), window);
    std::fs::write(file("pare-longo"), "").expect("the stop");
    assert_eq!(server.wait_end("longo", long, LONG), BuildStatus::Succeeded);

    let part = |rate: f64, of: f64| rate / of * 100.0;
    println!("MEDIDO núcleos={cores} baixou={lowered}");
    println!("MEDIDO fora do RPW          {outside:>10.0} voltas/s");
    println!(
        "MEDIDO build sozinho        {alone:>10.0} voltas/s ({:.0}% do que faz fora)",
        part(alone, outside)
    );
    println!(
        "MEDIDO cedendo, {cores} núcleos tomados {giving:>10.0} voltas/s ({:.0}% do sozinho)",
        part(giving, alone)
    );
    println!("MEDIDO depois de devolvido  {after:>10.0} voltas/s ({:.0}% do sozinho)", part(after, alone));
    println!("MEDIDO o urgente entrou em  {:.1} s", came_in.as_secs_f64());
    assert!(giving > 0.0, "the long one is never left without the CPU");
    assert!(after > alone * 0.7, "its share came back: {after} of {alone}");
}
