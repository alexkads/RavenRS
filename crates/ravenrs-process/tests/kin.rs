//! Finding and stopping what left its process group: by the mark, by the descendants, by the cgroup,
//! and never anyone else.
#![cfg(unix)]
#![allow(clippy::expect_used, reason = "tests fail loudly")]

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use ravenrs_process::{Cgroup, End, Event, KEPT_NOTE, Kin, Spec};

const FAKE: &str = env!("CARGO_BIN_EXE_ravenrs-process-fake");
const MARK: &str = "RAVENRS_TEST_MARK";

/// The words that run what comes after them in a session of its own, with its parent gone: what a
/// daemon does.
fn detached() -> Vec<String> {
    if cfg!(target_os = "macos") {
        ["perl", "-e", "use POSIX; fork and exit; POSIX::setsid(); exec @ARGV"].map(str::to_owned).to_vec()
    } else {
        ["setsid", "-f"].map(str::to_owned).to_vec()
    }
}

/// Runs `script` with sh after the words of [`detached`] as its arguments, to its end.
fn run(spec: Spec) {
    assert_eq!(spec.output().expect("runs").end, End::Code(0));
}

fn alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// A value no other test has.
fn own(name: &str) -> String {
    format!("{name}-{}", std::process::id())
}

/// `sh -c` of a command that leaves a daemon sleeping behind and ends.
fn leaves_daemon(ms: u32) -> Spec {
    Spec::new("sh").args(["-c", "\"$@\" >/dev/null 2>&1 </dev/null & wait", "sh"]).args(detached()).args([
        FAKE,
        "sleep",
        &ms.to_string(),
    ])
}

fn until(what: impl Fn() -> bool) -> bool {
    (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        what()
    })
}

#[test]
fn a_daemon_that_left_the_group_is_found_by_its_mark_and_stopped() {
    let mark = own("marca");
    // Of the same user, with a mark that only begins the same: it stays.
    let other =
        Spec::new(FAKE).args(["sleep", "60000"]).env(MARK, format!("{mark}-outra")).spawn().expect("runs");
    run(leaves_daemon(60_000).env(MARK, &mark).stop_leftovers());
    let kin = Kin::marked(MARK, &mark);
    assert!(until(|| kin.find().len() == 1), "{:?}", kin.find());
    let stopped = kin.stop(Duration::from_secs(5));
    assert_eq!(stopped.len(), 1, "{stopped:?}");
    assert!(stopped[0].name.starts_with("ravenrs-process"), "{stopped:?}");
    assert!(stopped[0].rss_bytes > 0 && !stopped[0].forced, "{stopped:?}");
    assert!(!alive(stopped[0].pid));
    assert!(kin.find().is_empty());
    assert!(alive(other.control().pid()), "another mark is another work");
    assert_eq!(other.stop_and_wait(Duration::from_secs(5)), Some(End::Stopped));
}

#[test]
fn a_process_that_ignores_the_polite_stop_gets_the_forced_one() {
    let mark = own("teimoso");
    // Perl stays itself on every system: `trap` of a shell of Apple hides its environment.
    let script = format!("$SIG{{TERM}}='IGNORE'; $ENV{{{MARK}}}; print \"pronto\\n\"; $|=1; sleep 60");
    let notes = std::env::temp_dir().join(own("kin-teimoso"));
    let running = Spec::new("perl")
        .args(["-e", &format!("$|=1; {script}")])
        .env(MARK, &mark)
        .note_group(notes.join("passo"))
        .spawn()
        .expect("runs");
    assert!(running.events().any(|event| event == Event::Out("pronto".to_owned())));
    let kin = Kin::marked(MARK, &mark).noted_in(&notes);
    let stopped = kin.stop(Duration::from_millis(500));
    assert_eq!(stopped.len(), 1, "{stopped:?}");
    assert!(stopped[0].forced, "{stopped:?}");
    assert_eq!(running.wait().end, End::Signal(9));
    let _ = std::fs::remove_dir_all(notes);
}

#[test]
fn a_descendant_seen_before_it_detached_is_known_without_the_mark() {
    let notes: PathBuf = std::env::temp_dir().join(own("kin-notas"));
    let kept = notes.join(format!("guardado{KEPT_NOTE}"));
    let start = |note: PathBuf| {
        // The mark is cleaned, and the parent lives long enough for a look.
        Spec::new("sh")
            .args([
                "-c",
                "\"$@\" >/dev/null 2>&1 </dev/null & sleep 1.5",
                "sh",
                "env",
                "-i",
                FAKE,
                "grandchild",
                "60000",
            ])
            .note_group(note)
            .spawn()
            .expect("runs")
    };
    let (step, keeper) = (start(notes.join("passo")), start(kept));
    let kin = Kin::marked(MARK, own("nenhuma")).noted_in(&notes);
    assert!(
        until(|| {
            kin.look();
            kin.find().iter().filter(|one| one.name.starts_with("ravenrs-process")).count() == 2
        }),
        "{:?}",
        kin.find()
    );
    assert_eq!(kin.groups().len(), 1, "the kept note is not read");
    let kept_group = keeper.control().pid();
    assert_eq!((step.wait().end, keeper.wait().end), (End::Code(0), End::Code(0)));
    let stopped = kin.stop(Duration::from_secs(5));
    assert_eq!(stopped.len(), 2, "the one that slept and the one it started: {stopped:?}");
    assert_eq!(ravenrs_process::stop_group(kept_group).len(), 2, "the kept one was left alone");
    let _ = std::fs::remove_dir_all(notes);
}

#[test]
fn a_cgroup_holds_even_who_cleaned_its_environment() {
    let cgroup = match Cgroup::make(&own("ravenrs-teste")) {
        Ok(cgroup) => cgroup,
        Err(why) => {
            eprintln!("pulado: {why}");
            return;
        }
    };
    run(Spec::new("sh")
        .args(["-c", "\"$@\" >/dev/null 2>&1 </dev/null & wait", "sh"])
        .args(detached())
        .args(["env", "-i", FAKE, "sleep", "60000"])
        .cgroup(cgroup.path()));
    let kin = Kin::marked(MARK, own("sem-marca")).in_cgroup(cgroup.path());
    assert!(until(|| kin.find().len() == 1), "{:?}", kin.find());
    assert!(!cgroup.remove(), "someone is in it");
    assert_eq!(kin.stop(Duration::from_secs(5)).len(), 1);
    assert!(cgroup.remove(), "empty, it goes");
    assert!(Cgroup::left(&own("ravenrs-teste")).is_empty());
}

#[test]
fn a_cgroup_that_cannot_be_entered_does_not_stop_the_program() {
    let output = Spec::new(FAKE).args(["out", "1"]).cgroup("/nao/existe").output().expect("runs");
    assert_eq!((output.end, output.stdout), (End::Code(0), vec!["out 0".to_owned()]));
}

/// How the system schedules `pid`: its priority and its nice value, as `ps` says them.
fn share_of(pid: u32) -> String {
    let out = Command::new("ps").args(["-o", "pri=,nice=", "-p", &pid.to_string()]).output().expect("ps");
    String::from_utf8_lossy(&out.stdout).split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn the_processes_of_a_work_get_less_of_the_cpu_and_get_it_back() {
    let mark = own("cede");
    let child = Spec::new(FAKE).args(["sleep", "60000"]).env(MARK, &mark).spawn().expect("runs");
    let kin = Kin::marked(MARK, &mark);
    assert!(until(|| kin.find().len() == 1), "{:?}", kin.find());
    let pid = kin.find()[0].pid;
    let before = share_of(pid);
    match kin.lower() {
        Ok(mut lowered) => {
            assert!(until(|| share_of(pid) != before), "lowered: {before} → {}", share_of(pid));
            assert!(alive(pid), "nobody is stopped");
            kin.lower_again(&mut lowered);
            kin.raise(lowered);
            assert!(until(|| share_of(pid) == before), "back: {before} → {}", share_of(pid));
        }
        // A user that may not bring a nice value back: nothing is taken that cannot be given back.
        Err(why) => {
            assert_ne!(std::env::consts::OS, "macos", "{why}");
            assert_eq!(share_of(pid), before, "{why}");
        }
    }
    child.control().stop();
    kin.stop(Duration::from_secs(5));
}
