//! How the panel says statuses, durations and times, the same on every screen.

use ravenrs::prelude::{IconName, Tone};

/// A build's status, as people read it: `succeeded` is "Passou".
pub fn status_words(status: &str) -> &'static str {
    match status {
        "queued" => "Na fila",
        "running" => "Rodando",
        "succeeded" => "Passou",
        "failed" => "Falhou",
        "unstable" => "Instável",
        "cancelled" => "Cancelado",
        "timed_out" => "Passou do prazo",
        "interrupted" => "Interrompido",
        _ => "Sem build",
    }
}

/// The color of its own of a build whose agent went away (`interrupted`): neither a failure's nor
/// a cancellation's, as the coordination of the agents (Fase 3) asked.
pub const INTERRUPTED: ravenrs::prelude::Color = ravenrs::prelude::Color::rgb(0.62, 0.45, 0.92);

/// Whether a build with this status ended.
pub fn ended(status: &str) -> bool {
    !matches!(status, "queued" | "running" | "")
}

/// The tone of a build's badge.
pub fn status_tone(status: &str) -> Tone {
    match status {
        "running" => Tone::Accent,
        "succeeded" => Tone::Success,
        "failed" | "timed_out" => Tone::Danger,
        "queued" | "unstable" => Tone::Warning,
        _ => Tone::Neutral,
    }
}

/// The icon of a build's badge.
pub fn status_icon(status: &str) -> IconName {
    match status {
        "running" => IconName::LoaderCircle,
        "succeeded" => IconName::Check,
        "failed" | "timed_out" => IconName::X,
        "queued" => IconName::Clock,
        "unstable" => IconName::TriangleAlert,
        "interrupted" => IconName::Zap,
        _ => IconName::Minus,
    }
}

/// A stage's status (`done`, `failed`, `running`, `pending`), as people read it.
pub fn stage_words(status: &str) -> &'static str {
    match status {
        "done" => "passou",
        "failed" => "falhou",
        "running" => "rodando",
        "skipped" => "pulado",
        "cancelled" => "cancelado",
        _ => "esperando",
    }
}

/// A duration: "340 ms", "48 s", "3 min 40 s", "1 h 05 min". Never "0 s": what took less than
/// a second says its milliseconds, and less than one says "< 1 ms".
pub fn duration(ms: i64) -> String {
    let ms = ms.max(0);
    if ms < 1 {
        return "< 1 ms".to_owned();
    }
    if ms < 1000 {
        return format!("{ms} ms");
    }
    let seconds = (ms + 500) / 1000;
    if seconds < 60 {
        return format!("{seconds} s");
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{minutes} min {:02} s", seconds % 60);
    }
    format!("{} h {:02} min", minutes / 60, minutes % 60)
}

/// How long ago `then_ms` was at `now_ms`: "agora", "há 12 min", "há 3 h", "ontem", "há 4 dias".
pub fn ago(then_ms: i64, now_ms: i64) -> String {
    let seconds = (now_ms - then_ms).max(0) / 1000;
    match seconds {
        0..=59 => "agora".to_owned(),
        60..=3599 => format!("há {} min", seconds / 60),
        3600..=86_399 => format!("há {} h", seconds / 3600),
        86_400..=172_799 => "ontem".to_owned(),
        _ => format!("há {} dias", seconds / 86_400),
    }
}

/// Bytes as people read them: "38,4 MB", "9,8 GB".
pub fn bytes(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        return format!("{:.1} GB", mb / 1024.0).replace('.', ",");
    }
    if mb >= 1.0 { format!("{mb:.1} MB").replace('.', ",") } else { format!("{} KB", bytes / 1024) }
}

thread_local! {
    /// How far the clock of the server is from UTC, as it said.
    static OFFSET: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}

/// From now on the hours are those of a server whose clock is `ms` from UTC: the same it says in its own
/// sentences ("pausada até 15:30"), wherever the panel is open.
pub fn set_offset(ms: i64) {
    OFFSET.set(ms);
}

/// How far the clock of the server is from UTC.
pub fn offset() -> i64 {
    OFFSET.get()
}

/// The hour and minute of `ms`, on the clock of the server.
pub fn clock(ms: i64) -> String {
    let minutes = (ms + offset()).div_euclid(60_000);
    format!("{:02}:{:02}", minutes.div_euclid(60).rem_euclid(24), minutes.rem_euclid(60))
}

/// A plugin's origin as the list says it.
pub fn origin_words(origin: &serde_json::Value) -> String {
    match origin {
        serde_json::Value::String(s) if s == "embedded" => "Embutido".to_owned(),
        serde_json::Value::Object(o) if o.contains_key("external") => "Externo".to_owned(),
        _ => "—".to_owned(),
    }
}

/// What a plugin's memory says: shared, stopped, its bytes or unknown.
pub fn memory_words(memory: &serde_json::Value) -> String {
    match memory["kind"].as_str() {
        Some("shared") => "no servidor".to_owned(),
        Some("not_running") => "0 · parado".to_owned(),
        Some("bytes") => memory["bytes"].as_u64().map_or_else(|| "—".to_owned(), bytes),
        _ => "—".to_owned(),
    }
}

/// A plugin's state: "ligado", "desligado", "recusado: …".
pub fn plugin_state(state: &serde_json::Value) -> (String, Tone) {
    match state["state"].as_str() {
        Some("on") => ("Ligado".to_owned(), Tone::Success),
        Some("off") => ("Desligado".to_owned(), Tone::Neutral),
        Some("refused") => ("Recusado".to_owned(), Tone::Danger),
        _ => ("—".to_owned(), Tone::Neutral),
    }
}

/// The load of a machine for each CPU, as the panel shows it (#1215).
#[derive(Clone, Debug, PartialEq)]
pub struct Load {
    /// 1 is every CPU taken.
    pub value: f64,
    /// What it means for a build: "ociosa", "sobrecarregada", "memória livre 8%".
    pub words: String,
}

impl Load {
    /// From what an agent says of its machine, with why it takes no build when it says so. One that
    /// tells no load (an older agent) has none.
    pub fn of(machine: &serde_json::Value, busy_reason: Option<&str>) -> Option<Self> {
        let number = |key: &str| machine[key].as_f64();
        let value = match (number("load1"), number("cpus")) {
            (Some(load), Some(cpus)) if cpus > 0.0 => Some(load / cpus),
            _ => number("cpu_free_pct").map(|free| (100.0 - free) / 100.0),
        };
        value.map(|value| {
            let memory = busy_reason.filter(|reason| reason.starts_with("memory "));
            let words = match memory.and_then(|reason| reason.split_whitespace().nth(1)) {
                Some(free) => format!("memória livre {free}"),
                None if value < 0.7 => "ociosa".to_owned(),
                None if value <= 1.0 => "ocupada".to_owned(),
                None => "sobrecarregada".to_owned(),
            };
            Self { value, words }
        })
    }

    /// The load a cell of the grid holds.
    pub fn from_cell(cell: &str) -> Option<Self> {
        let (value, words) = cell.split_once(' ')?;
        Some(Self { value: value.parse().ok()?, words: words.to_owned() })
    }

    /// Green under 0,7, where a machine is idle; yellow up to 1; red over it.
    pub fn tone(&self) -> Tone {
        match self.value {
            v if v < 0.7 => Tone::Success,
            v if v <= 1.0 => Tone::Warning,
            _ => Tone::Danger,
        }
    }

    /// "0,31", "4,6".
    pub fn number(&self) -> String {
        let text = if self.value < 1.0 { format!("{:.2}", self.value) } else { format!("{:.1}", self.value) };
        text.replace('.', ",")
    }
}

/// What a cell of the grid holds of a load: the number first, which is what it sorts by.
pub fn load_cell(load: Option<&Load>) -> String {
    load.map_or_else(String::new, |load| format!("{:07.3} {}", load.value, load.words))
}

/// How much of a machine its builds take, for the card of the queue (#1162).
#[derive(Clone, Debug, PartialEq)]
pub struct Used {
    /// The machine.
    pub name: String,
    /// `6 de 8 núcleos · 9,0 GB de 12,0 GB`, or why it takes none.
    pub words: String,
    /// The part taken, from 0 to 1: of the cores or of the memory, the larger.
    pub part: f32,
}

impl Used {
    /// What `machine`, of the answer of the occupancy, says.
    pub fn of(machine: &serde_json::Value) -> Option<Self> {
        let name = machine["name"].as_str()?.to_owned();
        if let Some(stopped) = machine["stopped"].as_str() {
            return Some(Self { name, words: stopped.to_owned(), part: 0.0 });
        }
        let (cores, used) = (machine["cpu"].as_u64()?, machine["cpu_used"].as_u64().unwrap_or(0));
        let mut words = format!("{used} de {cores} {}", if cores == 1 { "núcleo" } else { "núcleos" });
        let mut part = used as f32 / cores.max(1) as f32;
        if let Some(most) = machine["memory_bytes"].as_u64().filter(|most| *most > 0) {
            let held = machine["memory_used_bytes"].as_u64().unwrap_or(0);
            words.push_str(&format!(" · {} de {}", bytes(held), bytes(most)));
            part = part.max(held as f32 / most as f32);
        }
        // A build larger than the whole capacity runs alone, and takes it all.
        Some(Self { name, words, part: part.min(1.0) })
    }

    /// Full is not a problem, only worth seeing.
    pub fn tone(&self) -> Tone {
        if self.part >= 1.0 { Tone::Warning } else { Tone::Accent }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_and_times_are_said_as_people_read_them() {
        assert_eq!(duration(48_000), "48 s");
        assert_eq!(duration(340), "340 ms");
        assert_eq!(duration(0), "< 1 ms");
        assert_eq!(duration(999), "999 ms");
        assert_eq!(duration(1_000), "1 s");
        assert_eq!(duration(220_000), "3 min 40 s");
        assert_eq!(duration(3_900_000), "1 h 05 min");
        assert_eq!(ago(0, 30_000), "agora");
        assert_eq!(ago(0, 12 * 60_000), "há 12 min");
        assert_eq!(ago(0, 30 * 3_600_000), "ontem");
        assert_eq!(bytes(40_265_318), "38,4 MB");
        assert_eq!(bytes(10_522_669_875), "9,8 GB");
        assert_eq!(clock(15 * 3_600_000 + 7 * 60_000), "15:07");
        assert_eq!(status_words("succeeded"), "Passou");
        assert_eq!(stage_words("pending"), "esperando");
        assert_eq!(status_words("interrupted"), "Interrompido");
        assert!(ended("interrupted") && !ended("running"));
    }

    #[test]
    fn the_hours_are_those_of_the_server() {
        set_offset(-3 * 3_600_000);
        assert_eq!(clock(18 * 3_600_000 + 30 * 60_000), "15:30");
        assert_eq!(clock(60_000), "21:01");
        set_offset(0);
    }

    #[test]
    fn the_load_of_a_machine_is_said_with_what_it_means() {
        let load = |machine: serde_json::Value, reason| Load::of(&machine, reason).expect("a load");
        let said = |load: &Load| (load.number(), load.tone(), load.words.clone());
        let machine = |load1: f64| serde_json::json!({ "load1": load1, "cpus": 10 });
        assert_eq!(said(&load(machine(3.1), None)), ("0,31".into(), Tone::Success, "ociosa".into()));
        assert_eq!(said(&load(machine(9.2), None)), ("0,92".into(), Tone::Warning, "ocupada".into()));
        let over = load(machine(46.0), Some("load 46 on 10 CPUs"));
        assert_eq!(said(&over), ("4,6".into(), Tone::Danger, "sobrecarregada".into()));
        let memory = load(machine(3.1), Some("memory 8% free"));
        assert_eq!(said(&memory).2, "memória livre 8%");
        // Windows has no load average.
        assert_eq!(said(&load(serde_json::json!({ "cpu_free_pct": 7.0 }), None)).0, "0,93");
        assert_eq!(Load::of(&serde_json::Value::Null, None), None);
        // A cell sorts by its number and gives it back.
        let cell = load_cell(Some(&over));
        assert!(cell > load_cell(Some(&memory)));
        assert_eq!(Load::from_cell(&cell).expect("a load").number(), "4,6");
        assert_eq!(Load::from_cell(""), None);
    }
}
