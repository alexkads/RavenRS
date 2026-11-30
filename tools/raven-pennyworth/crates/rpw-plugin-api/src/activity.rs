//! What a running step is doing now: its processes, CPU, memory, the time since its last line and
//! the files it writes (#1208). The step that runs programs takes a sample every few seconds and
//! keeps the last in its build's [`BuildScope`](crate::BuildScope); the API, the panel, the
//! command line and the MCP show it, and it goes when the step ends. Each sample's CPU and memory
//! also go to the build's history, as a series per step.

use serde::{Deserialize, Serialize};

/// After how long without a line, with the CPU at about nothing, a step is said to be stopped.
pub const STALLED_AFTER_S: u64 = 300;

/// Up to how much CPU, in percent of one core, a group is said to use about nothing.
pub const IDLE_CPU_PCT: u32 = 2;

/// One of the programs with the most processes in the step's group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopCommand {
    /// The name of the program, without the folder: `clang`.
    pub cmd: String,
    /// How many processes of it the group has.
    pub n: u32,
}

/// The last sample of a running step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    /// How many processes the step's group has.
    pub processes: u32,
    /// The three programs with the most processes, most first.
    pub top: Vec<TopCommand>,
    /// The CPU the group used in the last seconds, in percent of one core (780 is almost eight).
    pub cpu_pct: u32,
    /// The memory the group holds, in bytes.
    pub rss_bytes: u64,
    /// The seconds since the step wrote its last line, or since it began, when it wrote none.
    pub last_line_s: u64,
    /// How many files the step's folder had written in the last 60 s; `None` when it was not
    /// read, and [`files_note`](Self::files_note) says why.
    pub files_60s: Option<u64>,
    /// The folder, two levels under the one read, with the most of those files.
    pub busiest_dir: Option<String>,
    /// Why the files were not counted: the folder is out of the workspace and of the folders a
    /// job reads, or does not exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_note: Option<String>,
    /// "parado há 6 min, sem CPU" when it wrote no line for [`STALLED_AFTER_S`] and the CPU is at
    /// about nothing; `None` otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stalled: Option<String>,
    /// All of it in one line, as the panel and `rpw status` show it: "40 processos (clang 31,
    /// swift-frontend 6) · CPU 780% · 3,1 GB · última linha há 4 min · 32 arquivos/min em
    /// build/rpw-dd".
    pub words: String,
}

impl Activity {
    /// The activity of these numbers, with its [`words`](Self::words) and whether it is
    /// [`stalled`](Self::stalled).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        processes: u32,
        top: Vec<TopCommand>,
        cpu_pct: u32,
        rss_bytes: u64,
        last_line_s: u64,
        files_60s: Option<u64>,
        busiest_dir: Option<String>,
        files_note: Option<String>,
    ) -> Self {
        let stalled = (last_line_s >= STALLED_AFTER_S && cpu_pct <= IDLE_CPU_PCT)
            .then(|| format!("parado há {} min, sem CPU", last_line_s / 60));
        let mut activity = Self {
            processes,
            top,
            cpu_pct,
            rss_bytes,
            last_line_s,
            files_60s,
            busiest_dir,
            files_note,
            stalled,
            words: String::new(),
        };
        activity.words = activity.describe();
        activity
    }

    /// A short line for a node of the flow: "3 proc · CPU 12%", or the warning when stalled.
    pub fn brief(&self) -> String {
        match &self.stalled {
            Some(stalled) => stalled.clone(),
            None => format!("{} proc · CPU {}%", self.processes, self.cpu_pct),
        }
    }

    fn describe(&self) -> String {
        let mut parts = Vec::new();
        let noun = if self.processes == 1 { "processo" } else { "processos" };
        let top: Vec<String> = self.top.iter().map(|top| format!("{} {}", top.cmd, top.n)).collect();
        if top.is_empty() {
            parts.push(format!("{} {noun}", self.processes));
        } else {
            parts.push(format!("{} {noun} ({})", self.processes, top.join(", ")));
        }
        parts.push(format!("CPU {}%", self.cpu_pct));
        parts.push(memory_words(self.rss_bytes));
        parts.push(format!("última linha há {}", ago(self.last_line_s)));
        match (self.files_60s, &self.files_note) {
            (Some(0), _) => parts.push("nenhum arquivo escrito no último minuto".to_owned()),
            (Some(count), _) => {
                let noun = if count == 1 { "arquivo" } else { "arquivos" };
                match &self.busiest_dir {
                    Some(dir) => parts.push(format!("{count} {noun}/min em {dir}")),
                    None => parts.push(format!("{count} {noun}/min")),
                }
            }
            (None, Some(note)) => parts.push(format!("arquivos: {note}")),
            (None, None) => {}
        }
        parts.join(" · ")
    }
}

/// "12 s", "4 min", "1 h 5 min".
fn ago(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds} s")
    } else if seconds < 3600 {
        format!("{} min", seconds / 60)
    } else if (seconds % 3600) / 60 == 0 {
        format!("{} h", seconds / 3600)
    } else {
        format!("{} h {} min", seconds / 3600, (seconds % 3600) / 60)
    }
}

/// An amount of memory as the panel and the summary write it: "512 KB", "84 MB", "3,1 GB", with
/// the comma of pt-BR.
pub fn memory_words(value: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;
    if value >= GB {
        let tenths = (value * 10 + GB / 2) / GB;
        format!("{},{} GB", tenths / 10, tenths % 10)
    } else if value >= MB {
        format!("{} MB", (value + MB / 2) / MB)
    } else {
        format!("{} KB", value.div_ceil(KB))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn top(cmd: &str, n: u32) -> TopCommand {
        TopCommand { cmd: cmd.into(), n }
    }

    #[test]
    fn a_busy_build_reads_as_the_issue_shows_it() {
        let activity = Activity::new(
            40,
            vec![top("clang", 31), top("swift-frontend", 6)],
            780,
            3_328_599_654,
            240,
            Some(32),
            Some("build/rpw-dd".into()),
            None,
        );
        assert_eq!(
            activity.words,
            "40 processos (clang 31, swift-frontend 6) · CPU 780% · 3,1 GB · última linha há 4 min · \
             32 arquivos/min em build/rpw-dd"
        );
        assert_eq!(activity.stalled, None);
        assert_eq!(activity.brief(), "40 proc · CPU 780%");
    }

    #[test]
    fn quiet_with_cpu_is_not_stalled_and_quiet_without_it_is() {
        let working = Activity::new(3, vec![], 150, 1024 * 1024, 120, Some(0), None, None);
        assert!(working.words.contains("última linha há 2 min"), "{}", working.words);
        assert_eq!(working.stalled, None);
        let stopped = Activity::new(1, vec![top("sleep", 1)], 0, 600 * 1024, 300, None, None, None);
        assert_eq!(stopped.stalled.as_deref(), Some("parado há 5 min, sem CPU"));
        assert_eq!(stopped.brief(), "parado há 5 min, sem CPU");
        assert!(stopped.words.starts_with("1 processo (sleep 1)"), "{}", stopped.words);
    }

    #[test]
    fn a_refused_folder_says_why_and_the_json_has_the_names_of_the_issue() {
        let refused = Activity::new(
            1,
            vec![],
            0,
            0,
            5,
            None,
            None,
            Some("/etc fica fora do workspace e das pastas que o job pode ler".into()),
        );
        assert!(
            refused.words.ends_with("arquivos: /etc fica fora do workspace e das pastas que o job pode ler")
        );
        let json = serde_json::to_value(&refused).unwrap_or_default();
        for key in ["processes", "top", "cpu_pct", "rss_bytes", "last_line_s", "files_60s", "busiest_dir"] {
            assert!(json.get(key).is_some(), "{key} in {json}");
        }
        assert_eq!(json["files_60s"], serde_json::Value::Null);
    }
}
