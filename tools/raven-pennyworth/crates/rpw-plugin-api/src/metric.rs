//! What a build measured (#1157): the numbers a step says, kept with the build by the publisher `metricas`.
//!
//! # How a step says one
//!
//! - **On its output**, a line of its own: `::metrica build_s=203 s`. Whoever runs the program for the step
//!   (`rpw_plugin_shell::watch`) takes the line, keeps the metric and writes `métrica build_s = 203 s` to the
//!   log in its place. One it cannot take is refused in the log, with the reason, and nothing is kept.
//! - **In the file `$RPW_METRICAS`** ([`METRICS_VARIABLE`]), one for each step: the object
//!   `{ "build_s": 203, "temp_max_c": 100 }`, read when the build ends.
//!
//! Both wait in the folder of the build until the publisher takes them.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What starts a line that says a metric.
const MARK: &str = "::metrica";
/// The variable with the path of the file a step may write its metrics to.
pub const METRICS_VARIABLE: &str = "RPW_METRICAS";
/// The metrics said on the output, one JSON for each line, in the folder of the build.
const LINES: &str = ".rpw/metricas.jsonl";
/// The files of the steps, in the folder of the build.
const FOLDER: &str = ".rpw/metricas";
/// The kind of the attachment with the metrics of a build.
pub const METRICS_KIND: &str = "metricas";
/// The longest name, text or unit.
const MOST_TEXT: usize = 120;
/// The most metrics a build keeps.
const MOST_METRICS: usize = 500;
/// The largest file of a step that is read.
const MOST_BYTES: u64 = 256 * 1024;

/// One thing a build measured.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuildMetric {
    /// Its name, in `[a-z0-9_]`: `build_s`.
    pub name: String,
    /// A number, or a short text.
    pub value: Value,
    /// Its unit, when it has one: `s`, `°C`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// The step that said it.
    pub step: String,
}

impl BuildMetric {
    /// The metric `name` of `step`, or why it is not one.
    pub fn new(step: &str, name: &str, value: Value, unit: Option<&str>) -> Result<Self, String> {
        let good = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
        if name.is_empty() || name.len() > MOST_TEXT || !name.chars().all(good) {
            return Err(format!("o nome “{name}” não serve: use só a-z, 0-9 e _"));
        }
        let fits = match &value {
            Value::Number(_) => true,
            Value::String(text) => !text.is_empty() && text.chars().count() <= MOST_TEXT,
            _ => false,
        };
        if !fits {
            return Err(format!("{name}: o valor é um número ou um texto de até {MOST_TEXT} letras"));
        }
        let unit = unit.map(str::trim).filter(|unit| !unit.is_empty());
        if unit.is_some_and(|unit| unit.chars().count() > MOST_TEXT) {
            return Err(format!("{name}: a unidade é longa demais"));
        }
        Ok(Self { name: name.to_owned(), value, unit: unit.map(str::to_owned), step: step.to_owned() })
    }

    /// The metric `line` says, for a line that says one: `::metrica nome=valor [unidade]`. `None` for any other.
    pub fn of_line(step: &str, line: &str) -> Option<Result<Self, String>> {
        let said = line.trim().strip_prefix(MARK)?;
        if !said.starts_with(char::is_whitespace) {
            return None;
        }
        let Some((name, rest)) = said.trim().split_once('=') else {
            return Some(Err("escreva ::metrica nome=valor, com a unidade depois se houver".to_owned()));
        };
        let (value, unit) = match rest.split_once(char::is_whitespace) {
            Some((value, unit)) => (value, Some(unit)),
            None => (rest, None),
        };
        let number = value.parse::<f64>().ok().filter(|number| number.is_finite());
        let value = match number {
            // As it was written, so 203 stays 203.
            Some(number) => serde_json::from_str(value).unwrap_or_else(|_| Value::from(number)),
            None => Value::String(value.to_owned()),
        };
        Some(Self::new(step, name.trim(), value, unit))
    }

    /// `build_s = 203 s`.
    pub fn words(&self) -> String {
        let value = match &self.value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        match &self.unit {
            Some(unit) => format!("{} = {value} {unit}", self.name),
            None => format!("{} = {value}", self.name),
        }
    }
}

/// The file of the step `step` in the folder of the build, which [`METRICS_VARIABLE`] names.
pub fn metrics_file(workspace: &Path, step: &str) -> PathBuf {
    let name: String =
        step.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    workspace.join(FOLDER).join(format!("{name}.json"))
}

/// Makes the folder the steps write their metrics to. One that cannot be made is a step with no file.
pub fn prepare_metrics(workspace: &Path) {
    if workspace.is_dir() {
        let _ = std::fs::create_dir_all(workspace.join(FOLDER));
    }
}

/// Takes `line` when it says a metric, keeping it in `workspace`: what the log says in its place. `None` for any
/// other line, which goes to the log as it is.
pub fn take_metric(workspace: &Path, step: &str, line: &str) -> Option<String> {
    let metric = match BuildMetric::of_line(step, line)? {
        Ok(metric) => metric,
        Err(why) => return Some(format!("métrica recusada: {why}")),
    };
    let kept = serde_json::to_string(&metric).map_err(|e| e.to_string()).and_then(|text| {
        prepare_metrics(workspace);
        let file = std::fs::OpenOptions::new().append(true).create(true).open(workspace.join(LINES));
        file.and_then(|mut file| writeln!(file, "{text}")).map_err(|e| e.to_string())
    });
    Some(match kept {
        Ok(()) => format!("métrica {}", metric.words()),
        Err(why) => format!("métrica {} não guardada: {why}", metric.words()),
    })
}

/// What the steps of a build said in `workspace`: the metrics in the order of their names, the last one said of
/// each, and what was refused.
pub fn read_metrics(workspace: &Path) -> (Vec<BuildMetric>, Vec<String>) {
    let (mut found, mut refused) = (BTreeMap::new(), Vec::new());
    let mut files: Vec<PathBuf> = std::fs::read_dir(workspace.join(FOLDER))
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    files.sort();
    for file in files {
        let step = file.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        if std::fs::metadata(&file).is_ok_and(|file| file.len() > MOST_BYTES) {
            refused.push(format!("{step}: o arquivo de métricas passa de {MOST_BYTES} bytes"));
            continue;
        }
        let read = std::fs::read(&file).map_err(|e| e.to_string()).and_then(|bytes| {
            serde_json::from_slice::<serde_json::Map<String, Value>>(&bytes).map_err(|e| e.to_string())
        });
        match read {
            Err(why) => refused.push(format!("{step}: o arquivo de métricas não é um objeto JSON: {why}")),
            Ok(values) => {
                for (name, value) in values {
                    match BuildMetric::new(&step, &name, value, None) {
                        Ok(metric) => {
                            found.insert(name, metric);
                        }
                        Err(why) => refused.push(format!("{step}: {why}")),
                    }
                }
            }
        }
    }
    let lines = std::fs::read_to_string(workspace.join(LINES)).unwrap_or_default();
    for metric in lines.lines().filter_map(|line| serde_json::from_str::<BuildMetric>(line).ok()) {
        found.insert(metric.name.clone(), metric);
    }
    if found.len() > MOST_METRICS {
        refused.push(format!("só as primeiras {MOST_METRICS} métricas foram guardadas"));
    }
    (found.into_values().take(MOST_METRICS).collect(), refused)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_line_says_a_metric_and_one_that_will_not_do_says_why() {
        let read = |line: &str| BuildMetric::of_line("medir", line);
        let metric = read("::metrica build_s=203 s").expect("a metric").expect("a good one");
        assert_eq!(
            (metric.name.as_str(), &metric.value, metric.unit.as_deref()),
            ("build_s", &json!(203), Some("s"))
        );
        assert_eq!(metric.words(), "build_s = 203 s");
        assert_eq!(read("  ::metrica modo=rapido").unwrap().unwrap().words(), "modo = rapido");
        assert_eq!(read("::metrica t=1.50 °C").unwrap().unwrap().words(), "t = 1.5 °C");
        for other in ["build_s=203", "::metricas x=1", "echo ::metrica x=1"] {
            assert!(read(other).is_none(), "{other}");
        }
        let refused = read("::metrica Build-S=1").expect("it says one").expect_err("a bad name");
        assert!(refused.contains("Build-S") && refused.contains("a-z"), "{refused}");
        assert!(read("::metrica x").unwrap().is_err());
        assert!(read("::metrica x=").unwrap().is_err());
    }

    #[test]
    fn the_file_of_a_step_and_its_lines_go_together_and_what_will_not_do_stays_out() {
        let dir = std::env::temp_dir().join(format!("rpw-metricas-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        prepare_metrics(&dir);
        std::fs::write(metrics_file(&dir, "medir"), r#"{ "build_s": 203, "Temp": 1, "lista": [1] }"#)
            .unwrap();
        std::fs::write(metrics_file(&dir, "a/b"), "isto não é JSON").unwrap();
        assert_eq!(take_metric(&dir, "medir", "Compiling x"), None);
        assert_eq!(
            take_metric(&dir, "outro", "::metrica temp_max_c=99.5 °C").unwrap(),
            "métrica temp_max_c = 99.5 °C"
        );
        assert!(take_metric(&dir, "outro", "::metrica X=1").unwrap().starts_with("métrica recusada"));
        let (metrics, refused) = read_metrics(&dir);
        let words: Vec<String> = metrics.iter().map(BuildMetric::words).collect();
        assert_eq!(words, ["build_s = 203", "temp_max_c = 99.5 °C"]);
        assert_eq!(refused.len(), 3, "{refused:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
