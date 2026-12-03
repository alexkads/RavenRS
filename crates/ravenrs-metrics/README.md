# ravenrs-metrics

Metrics for RavenRS services in the Prometheus text format (0.0.4): what a `/metrics` route serves for Prometheus to read and Grafana to show. It has no dependencies, unless one of the features `disk`, `process` and `machine` is on.

## What it does

| Piece | What it does |
|---|---|
| `Registry` | Holds the metrics of a service; clones share them. `render()` writes them all, in the order they were registered. |
| `Registry::counter` | What only goes up, as builds run. `with(&["passed"])` gives a series with `inc` and `add`; a negative amount is ignored. |
| `Registry::gauge` | What goes up and down, as builds waiting or memory held: `set`, `add`, `sub`. |
| `Registry::histogram` | Counts observations into growing ranges, with `+Inf`, `_sum` and `_count`. `DEFAULT_BUCKETS` suits durations in seconds. |
| `CONTENT_TYPE` | `text/plain; version=0.0.4; charset=utf-8`, for the route. |
| `process_rss_bytes` | The memory the process holds, on Linux, from `/proc/self/status`. `None` on other systems, which have no such file. |
| `rss_bytes_of` | The memory another process holds, such as a child the service started: from `/proc/<pid>/status` on Linux and from `ps` on macOS. `None` elsewhere and when the process is gone. |
| `group_processes` | The processes of a process group (the group a step's leader started): id, program, CPU time and memory, from `/proc` on Linux and `ps` on macOS. `None` on Windows. |
| `GroupSampler` | Samples of one group: how many processes, the three programs with the most, the CPU used since the sample before (in % of a core) and the memory summed. A CI shows them for a step that runs long without a line. |
| `recent_files` | How many files a folder had written lately and the folder (two levels) with the most, without following links nor going into `.git`, reading at most the entries given. |
| `written_files` | The files some processes hold open for writing and wrote lately, the last written first: where a step that sends its output to a file is writing. |
| `free_disk_bytes` | With the feature `disk`: the free space of the disk that holds a folder, the one mounted deepest above it, through `sysinfo` on every system. A CI checks it before a build and `ravenrs-ai` before a download. |
| `MachineSampler` | With the feature `machine`: how busy the whole machine is, as a `MachineSample` (load of 1 and 5 minutes, CPUs, CPU free since the sample before, memory free and in all), starting no program. Windows has no load average, so the load is `None` there. A build agent takes one every few seconds. |
| `group_memory`, `memory_pressure_pct` | With the feature `machine`, on Linux: the memory of the control group a process is in, against the closest limit above it and whether the kernel slows it down, and how long the programs of the machine waited for memory (PSI). `None` elsewhere. |
| `parse_load_average` | The load of 1 and 5 minutes in the text of `/proc/loadavg` (Linux) or of `sysctl -n vm.loadavg` (macOS), for a machine asked over SSH. |

Names follow `[a-zA-Z_:][a-zA-Z0-9_:]*` and labels `[a-zA-Z_][a-zA-Z0-9_]*`. A bad name, a name taken, the wrong number of label values or ranges that do not grow are errors, never panics. Label values and help are escaped as the format asks (`\"`, `\\`, `\n`). Everything is safe from any thread.

## Example

```rust
use ravenrs_metrics::{DEFAULT_BUCKETS, Registry, process_rss_bytes};

let registry = Registry::new();
let builds = registry.counter("builds_total", "Builds that ended.", &["result"])?;
let took = registry.histogram("build_seconds", "How long builds take.", &[], DEFAULT_BUCKETS)?;
let memory = registry.gauge("process_resident_memory_bytes", "Memory the server holds.", &[])?;

builds.with(&["passed"])?.inc();
took.with(&[])?.observe(42.0);
if let Some(bytes) = process_rss_bytes() {
    memory.with(&[])?.set(bytes as f64);
}
let body = registry.render();
assert!(body.contains("builds_total{result=\"passed\"} 1"));
# Ok::<(), ravenrs_metrics::MetricError>(())
```
