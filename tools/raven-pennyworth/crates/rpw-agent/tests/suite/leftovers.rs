//! What a build starts and detaches does not outlive it (#964): passed, failed, out of time or
//! cancelled; unless the pipeline keeps it; and never what is of another build or of nobody.
#![cfg(unix)]

use std::process::Command;
use std::time::Duration;

use ravenrs_process::Spec;
use rpw_plugin_api::BuildStatus;

use crate::common::{Agent, Folder, Server};

const LONG: Duration = Duration::from_secs(60);

/// A text only this test has, for `pgrep -f`.
fn marker(name: &str) -> String {
    format!("rpw-sobra-{name}-{}", std::process::id())
}

fn alive(marker: &str) -> bool {
    Command::new("pgrep").args(["-f", marker]).output().is_ok_and(|out| !out.stdout.is_empty())
}

fn until(what: impl Fn() -> bool) -> bool {
    (0..400).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        what()
    })
}

/// A command that leaves behind a daemon in a session of its own, as Gradle does. It sleeps in
/// short turns, so nothing long is left by whoever stops it by its marker. The second that follows
/// is what macOS needs: it hides the environment of `sh`, and the daemon is known by its parents.
fn daemon(marker: &str, before: &str) -> String {
    let body = format!("{before}while sleep 1; do :; done; : {marker}");
    let detach = if cfg!(target_os = "macos") {
        "perl -e \"use POSIX; POSIX::setsid(); exec @ARGV\""
    } else {
        "setsid"
    };
    format!("{detach} sh -c \"{body}\" >/dev/null 2>&1 </dev/null & sleep 1.5")
}

fn pipeline(head: &str, steps: &[String], tail: &str) -> String {
    let steps: Vec<String> = steps.iter().map(|step| format!("'''{step}'''")).collect();
    format!("{head}[[stages]]\nname = \"Passo\"\nsteps = [{}]\n{tail}", steps.join(", "))
}

/// A server with no executor of its own and an agent with two.
fn start(name: &str) -> (Server, Agent, Folder) {
    let server = Server::start(name, 0, LONG);
    let dir = Folder::new(&format!("{name}-agente"));
    let agent_name = format!("{name}-1");
    let token = server.ci.agent_token(&agent_name, &["teste".to_owned()], 2).expect("a token");
    let agent = Agent::start(&server, &agent_name, &dir.0, "teste", Some(&token), &["--executores", "2"]);
    assert!(until(|| server.connected(&agent_name)), "the agent connected");
    (server, agent, dir)
}

/// How the build ended, once its post steps and the sweep are done too: the status comes first.
fn end(server: &Server, job: &str, number: u64, within: Duration) -> BuildStatus {
    let status = server.wait_end(job, number, within);
    assert!(
        until(|| server.log(job, number).iter().any(|line| line.starts_with("terminou"))),
        "{:#?}",
        server.log(job, number)
    );
    eprintln!("{job}: {status:?} ({:?})", server.ci.build(job, number).map(|build| build.reason));
    status
}

#[test]
fn a_daemon_is_stopped_and_named_after_the_post_steps() {
    let (server, _agent, _dir) = start("sobra-passa");
    let mark = marker("passa");
    // The brackets keep the command from finding itself.
    let post =
        format!("[post]\nalways = ['''pgrep -f '[r]{}' >/dev/null && echo ainda-vivo''']\n", &mark[1..]);
    server.job("passa", &pipeline("", &[daemon(&mark, "")], &post));
    let n = server.request("passa");
    assert_eq!(end(&server, "passa", n, LONG), BuildStatus::Succeeded, "{:#?}", server.log("passa", n));
    let log = server.log("passa", n);
    assert!(log.iter().any(|line| line == "ainda-vivo"), "the post step still finds it: {log:#?}");
    let named = log.iter().find(|line| line.starts_with("o build deixou sh (pid ")).expect("named");
    assert!(named.contains("vivo há") && named.ends_with("encerrado"), "{named}");
    assert!(log.iter().any(|line| line.contains("processo(s) vivo(s)")), "{log:#?}");
    assert!(!alive(&mark), "it outlived the build");
    let summary = server.ci.summary("passa", n).expect("a summary");
    let left = summary.leftovers.as_ref().expect("in the summary");
    assert!(left.processes.iter().any(|one| one.name == "sh"), "{left:?}");
    let text = rpw_core::summary::to_markdown(&summary);
    assert!(text.contains("## O que ficou rodando") && text.contains("encerrados"), "{text}");
    let total = &server.ci.snapshot().expect("a snapshot").leftovers[0];
    assert_eq!((total.job.as_str(), total.action.as_str()), ("passa", "stopped"));
    assert_eq!(total.processes, left.count);
}

#[test]
fn it_is_stopped_when_the_build_fails_runs_out_of_time_or_is_cancelled() {
    let (server, _agent, _dir) = start("sobra-fim");
    let (failed, late, cancelled) = (marker("falha"), marker("prazo"), marker("cancela"));
    server.job("falha", &pipeline("", &[daemon(&failed, ""), "exit 1".to_owned()], ""));
    server.job(
        "prazo",
        &pipeline("[pipeline]\ntimeout = \"4s\"\n", &[daemon(&late, ""), "sleep 60".to_owned()], ""),
    );
    server.job("cancela", &pipeline("", &[daemon(&cancelled, ""), "sleep 60".to_owned()], ""));
    let n = server.request("falha");
    assert_eq!(end(&server, "falha", n, LONG), BuildStatus::Failed);
    assert!(!alive(&failed), "{:#?}", server.log("falha", n));
    assert!(server.log("falha", n).iter().any(|line| line.ends_with("encerrado")));
    let n = server.request("prazo");
    assert_ne!(end(&server, "prazo", n, LONG), BuildStatus::Succeeded);
    assert!(until(|| !alive(&late)), "{:#?}", server.log("prazo", n));
    let n = server.request("cancela");
    assert!(until(|| alive(&cancelled)));
    std::thread::sleep(Duration::from_secs(2));
    server.ci.cancel("cancela", n, "teste").expect("cancelled");
    assert!(until(|| !alive(&cancelled)), "{:#?}", server.log("cancela", n));
}

#[test]
fn one_that_ignores_the_polite_stop_is_stopped_by_force_and_the_log_says_so() {
    let (server, _agent, _dir) = start("sobra-teimosa");
    let mark = marker("teimosa");
    server.job("teimosa", &pipeline("", &[daemon(&mark, "trap : TERM; while :; do sleep 1; done; ")], ""));
    let n = server.request("teimosa");
    assert_eq!(end(&server, "teimosa", n, LONG), BuildStatus::Succeeded, "{:#?}", server.log("teimosa", n));
    let log = server.log("teimosa", n);
    assert!(log.iter().any(|line| line.ends_with("encerrado à força (KILL)")), "{log:#?}");
    assert!(!alive(&mark));
}

#[test]
fn the_pipeline_may_keep_them_and_the_log_says_which() {
    let (server, _agent, _dir) = start("sobra-fica");
    let mark = marker("fica");
    server.job("fica", &pipeline("[pipeline]\nkeep_daemons = true\n", &[daemon(&mark, "")], ""));
    let n = server.request("fica");
    assert_eq!(end(&server, "fica", n, LONG), BuildStatus::Succeeded, "{:#?}", server.log("fica", n));
    let log = server.log("fica", n);
    let lives = alive(&mark);
    let _ = Command::new("pkill").args(["-f", &mark]).status();
    assert!(lives, "{log:#?}");
    assert!(log.iter().any(|line| line.starts_with("keep_daemons: o build deixou")), "{log:#?}");
    assert!(log.iter().any(|line| line.ends_with("fica vivo")), "{log:#?}");
}

#[test]
fn another_build_and_a_process_of_nobody_stay() {
    let (server, agent, _dir) = start("sobra-dois");
    let (short, long, nobody) = (marker("curto"), marker("longo"), marker("ninguem"));
    let outside = Spec::new("sh")
        .args(["-c", &format!("while sleep 1; do :; done; : {nobody}")])
        .spawn()
        .expect("a process of nobody");
    server.job("longo", &pipeline("", &[daemon(&long, ""), "sleep 12".to_owned()], ""));
    server.job("curto", &pipeline("", &[daemon(&short, "")], ""));
    let slow = server.request("longo");
    assert!(until(|| alive(&long)));
    let quick = server.request("curto");
    assert_eq!(end(&server, "curto", quick, LONG), BuildStatus::Succeeded);
    assert!(!alive(&short));
    assert!(!server.ci.build("longo", slow).expect("the build").status.ended(), "the two ran together");
    assert!(alive(&long), "the daemon of the other build stays");
    assert_eq!(end(&server, "longo", slow, LONG), BuildStatus::Succeeded);
    assert!(!alive(&long));
    assert!(alive(&nobody), "what is of no build stays");
    assert!(Command::new("kill").args(["-0", &agent.pid().to_string()]).status().is_ok_and(|s| s.success()));
    let _ = outside.stop_and_wait(Duration::from_secs(5));
}

/// The limit the documentation tells: macOS has no cgroup, so one that cleaned its environment and
/// detached at once, between two looks, is not reached.
#[cfg(target_os = "macos")]
#[test]
fn on_macos_one_that_cleans_its_environment_and_detaches_at_once_stays() {
    let (server, _agent, _dir) = start("sobra-limite");
    let mark = marker("limite");
    let step = format!(
        "env -i /usr/bin/perl -e \"use POSIX; fork and exit; POSIX::setsid(); exec @ARGV\" /bin/sh -c \"while /bin/sleep 1; do :; done; : {mark}\" >/dev/null 2>&1 </dev/null"
    );
    server.job("limite", &pipeline("", &[step], ""));
    let n = server.request("limite");
    assert_eq!(end(&server, "limite", n, LONG), BuildStatus::Succeeded);
    let lives = alive(&mark);
    let _ = Command::new("pkill").args(["-f", &mark]).status();
    assert!(lives, "reached after all: the limit in docs/agents.md can go. {:#?}", server.log("limite", n));
}

/// With the right to make one, the build runs in a cgroup of its own, which goes with it; with none,
/// the log says why and the mark finds the daemon. Either way nothing stays and the build passes.
#[test]
#[cfg(target_os = "linux")]
fn on_linux_the_cgroup_of_the_build_goes_with_it_or_the_log_says_why_there_is_none() {
    let (server, _agent, _dir) = start("sobra-cgroup");
    let mark = marker("cgroup");
    server.job("cgroup", &pipeline("", &["cat /proc/self/cgroup".to_owned(), daemon(&mark, "")], ""));
    let n = server.request("cgroup");
    assert_eq!(end(&server, "cgroup", n, LONG), BuildStatus::Succeeded, "{:#?}", server.log("cgroup", n));
    let log = server.log("cgroup", n);
    assert!(!alive(&mark) && log.iter().any(|line| line.contains("processo(s) vivo(s)")), "{log:#?}");
    let own = log.iter().find_map(|line| line.strip_prefix("0::")).expect("a cgroup of version 2");
    if own.contains("/rpw-build-") {
        let folder = std::path::Path::new("/sys/fs/cgroup").join(own.trim_start_matches('/'));
        assert!(!folder.exists(), "{} stayed", folder.display());
    } else {
        eprintln!("no right to make a cgroup here: the mark was used");
        assert!(log.iter().any(|line| line.starts_with("sem cgroup do build (")), "{log:#?}");
    }
}
