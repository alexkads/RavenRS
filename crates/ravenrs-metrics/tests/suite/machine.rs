//! How busy the machine is, sampled and read from the text of another.

use ravenrs_metrics::parse_load_average;

#[test]
fn the_load_is_read_from_what_linux_gives() {
    assert_eq!(parse_load_average("0.52 0.58 0.59 1/389 12345\n"), Some((0.52, 0.58)));
    assert_eq!(parse_load_average("56.10 40.00 12.3 9/2000 1"), Some((56.1, 40.0)));
}

#[test]
fn the_load_is_read_from_what_macos_gives_in_any_language() {
    assert_eq!(parse_load_average("{ 4.60 3.10 2.00 }\n"), Some((4.6, 3.1)));
    assert_eq!(parse_load_average("{ 4,60 3,10 2,00 }\n"), Some((4.6, 3.1)));
}

#[test]
fn what_is_no_load_gives_none() {
    for text in ["", "sh: sysctl: not found", "{ }", "1.0", "-1 2 3", "nan 1 2"] {
        assert_eq!(parse_load_average(text), None, "{text:?}");
    }
}

/// The sampler says the CPUs and the memory of the machine it runs on, and the CPU from the second
/// sample on.
#[cfg(feature = "machine")]
#[test]
fn a_sample_tells_the_machine_it_runs_on() {
    let mut sampler = ravenrs_metrics::MachineSampler::new();
    let first = sampler.sample();
    assert!(first.cpus.is_some_and(|cpus| cpus >= 1), "{first:?}");
    assert_eq!(first.cpu_free_pct, None, "nothing to compare with yet");
    let (free, total) = (first.mem_free_bytes.unwrap(), first.mem_total_bytes.unwrap());
    assert!(free > 0 && free <= total, "{free} of {total}");
    assert_eq!(first.load1.is_some(), !cfg!(windows));
    std::thread::sleep(std::time::Duration::from_millis(300));
    let second = sampler.sample();
    assert!(second.cpu_free_pct.is_some_and(|free| (0.0..=100.0).contains(&free)), "{second:?}");
}

/// On Linux the memory is what `/proc/meminfo` says is available.
#[cfg(all(feature = "machine", target_os = "linux"))]
#[test]
fn the_memory_is_what_the_kernel_says() {
    let text = std::fs::read_to_string("/proc/meminfo").unwrap();
    let total: u64 = text
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))
        .and_then(|rest| rest.trim().trim_end_matches(" kB").parse().ok())
        .unwrap();
    let sample = ravenrs_metrics::MachineSampler::new().sample();
    assert_eq!(sample.mem_total_bytes, Some(total * 1024));
}
