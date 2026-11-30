//! The processes of a group, and the files a folder had written lately.

use std::time::Duration;

#[test]
#[cfg(unix)]
fn a_group_with_a_shell_and_two_sleeps_shows_three_processes_with_sleep_on_top() {
    use std::os::unix::process::CommandExt as _;
    let mut child = std::process::Command::new("sh")
        .args(["-c", "sleep 5 & sleep 5 & wait"])
        .process_group(0)
        .spawn()
        .expect("a shell");
    let group = child.id();
    let mut sampler = ravenrs_metrics::GroupSampler::new(group);
    let mut seen = None;
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(100));
        let sample = sampler.sample().expect("Unix reads groups");
        if sample.processes == 3 {
            seen = Some(sample);
            break;
        }
    }
    let _ = child.kill();
    let _ = std::process::Command::new("kill").args(["-9", &format!("-{group}")]).status();
    let _ = child.wait();
    let sample = seen.expect("the shell and its two sleeps");
    assert_eq!(sample.top.first(), Some(&("sleep".to_owned(), 2)), "{sample:?}");
    assert!(sample.rss_bytes > 0, "{sample:?}");
    assert!(sample.cpu_percent < 50.0, "sleeping costs no CPU: {sample:?}");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(sampler.sample().map(|sample| sample.processes), Some(0), "the group ended");
}

#[test]
#[cfg(windows)]
fn windows_has_no_groups_to_read() {
    assert_eq!(ravenrs_metrics::group_processes(std::process::id()), None);
}

#[test]
fn the_files_written_lately_are_counted_where_most_are() {
    let root = std::env::temp_dir().join(format!("ravenrs-metrics-recentes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("build/rpw-dd/deep")).unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    for name in ["a.o", "b.o"] {
        std::fs::write(root.join("build/rpw-dd/deep").join(name), "x").unwrap();
    }
    std::fs::write(root.join("build/rpw-dd/c.o"), "x").unwrap();
    std::fs::write(root.join("notes.txt"), "x").unwrap();
    std::fs::write(root.join(".git/index"), "x").unwrap();
    let recent = ravenrs_metrics::recent_files(&root, Duration::from_secs(60), 10_000);
    assert_eq!(recent.count, 4, "{recent:?}");
    assert_eq!(recent.busiest.as_deref(), Some("build/rpw-dd"));
    assert!(recent.complete);
    let bounded = ravenrs_metrics::recent_files(&root, Duration::from_secs(60), 2);
    assert!(!bounded.complete);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
#[cfg(unix)]
fn a_child_that_moves_to_a_group_of_its_own_still_counts_and_its_open_log_is_seen() {
    use std::os::unix::process::CommandExt as _;
    let root = std::env::temp_dir().join(format!("ravenrs-metrics-saida-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let log = root.join("build.log");
    // With `set -m` the background job gets a group of its own, as xcodebuild's build service.
    let script =
        format!("set -m; (exec 3>'{}'; while :; do echo x >&3; sleep 0.2; done) & wait", log.display());
    let mut child = std::process::Command::new("sh").args(["-c", &script]).process_group(0).spawn().unwrap();
    let group = child.id();
    let mut sampler = ravenrs_metrics::GroupSampler::new(group);
    let mut writing = Vec::new();
    let mut processes = 0;
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(100));
        let sample = sampler.sample().expect("Unix reads groups");
        processes = sample.processes;
        writing = ravenrs_metrics::written_files(&sample.pids, Duration::from_secs(60)).unwrap_or_default();
        if !writing.is_empty() {
            break;
        }
    }
    let members = ravenrs_metrics::group_processes(group).unwrap_or_default();
    let _ = std::process::Command::new("pkill").args(["-9", "-P", &group.to_string()]).status();
    for member in &members {
        let _ = std::process::Command::new("kill").args(["-9", &member.pid.to_string()]).status();
    }
    let _ = child.wait();
    assert!(processes >= 2, "the shell and its job in another group: {processes}");
    let canonical = log.canonicalize().unwrap_or(log.clone());
    assert!(
        writing.iter().any(|path| path.canonicalize().unwrap_or(path.clone()) == canonical),
        "{writing:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}
