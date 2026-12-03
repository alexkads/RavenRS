//! The plugin `fleet` of Raven Pennyworth: the times a machine takes no build (#1217).
//!
//! # Its role
//!
//! Some machines have another life: the nightly battery of tests on one, a person on another during the
//! day. Pausing by hand every time is forgotten. Here it is said once, and the machine goes into
//! maintenance and comes back by itself.
//!
//! What stops a machine is the core's ([`Host::hold_machine`]), and so is what it stopped until: switching
//! this plugin off starts no build on a machine that is stopped, and only takes the next times away.
//!
//! # How it works
//!
//! - **`schedule`** in the settings has one time a line: the machine, from when to when, the days if not
//!   all, and what for:
//!
//!   ```text
//!   oficina 23:00-07:00 bateria noturna
//!   notebook 08:00-18:00 seg-sex em uso
//!   ```
//!
//!   A time that ends before it starts goes on to the next day, and its day is the one it starts on. A line
//!   that starts with `#` is left alone.
//! - **Every [`TICK`]**, each time that is on and was not begun yet puts its machine in maintenance until it
//!   ends. A machine somebody stopped is left as it is, and so is one somebody put back in the middle of a
//!   time: each time begins once, which is kept in the folder of the plugin, so a restart begins none again.
//! - **`GET /api/ci/fleet/schedule`** says, for whoever is signed in, the next time of each line, and every
//!   line as it is written.
//! - **The page "Máquinas"** of the panel is this plugin's ([`Module::extend_model`]): a card for each
//!   machine, from `GET /api/ci/fleet/cards` of the core, with its actions. Switched off, the page goes and
//!   the pauses somebody asked for stay.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use ravenrs_app::{EntityInfo, FieldInfo, FieldKind, ModelNode, Module, ModuleManifest};
use rpw_plugin_api::screen::{self, Action, Screen};
use rpw_plugin_api::{CiError, CiPlugin, Host, HttpRequest, HttpResponse, Permission, Route};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The path of what comes next.
pub const PATH: &str = "/api/ci/fleet/schedule";
/// How often the times are looked at.
pub const TICK: Duration = Duration::from_secs(20);
/// How long after the plugin starts the first look is.
const FIRST: Duration = Duration::from_secs(1);
/// Where the times that began are kept, in the folder of the plugin.
const BEGUN: &str = "begun.json";

/// The days as they are written, from Monday.
const DAYS: [&str; 7] = ["seg", "ter", "qua", "qui", "sex", "sáb", "dom"];

/// A time a machine takes no build, as a line of `schedule` says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    /// The machine.
    pub machine: String,
    /// From when.
    pub from: Time,
    /// Until when; the next day when it is not after `from`.
    pub to: Time,
    /// The days it starts on, from Monday.
    pub days: [bool; 7],
    /// What for.
    pub reason: String,
}

/// A time with its dates.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Next {
    /// The machine.
    pub machine: String,
    /// When it starts.
    pub from_ms: i64,
    /// When it ends.
    pub until_ms: i64,
    /// What for.
    pub reason: String,
}

impl Slot {
    /// The time on `line`: `oficina 23:00-07:00 seg-sex bateria noturna`.
    ///
    /// ```
    /// let slot = rpw_plugin_fleet::Slot::parse("oficina 23:00-07:00 seg-sex bateria noturna").unwrap();
    /// assert_eq!((slot.machine.as_str(), slot.reason.as_str()), ("oficina", "bateria noturna"));
    /// assert_eq!(slot.days, [true, true, true, true, true, false, false]);
    /// assert!(rpw_plugin_fleet::Slot::parse("oficina à noite").is_err());
    /// ```
    pub fn parse(line: &str) -> Result<Self, String> {
        let mut words = line.split_whitespace().peekable();
        let shape = || format!("{line:?}: escreva MÁQUINA 23:00-07:00 [seg-sex] MOTIVO");
        let machine = words.next().ok_or_else(shape)?.to_owned();
        let (from, to) = words.next().and_then(|hours| hours.split_once('-')).ok_or_else(shape)?;
        let time = |text: &str| Time::strptime("%H:%M", text).map_err(|_| shape());
        let (from, to) = (time(from)?, time(to)?);
        if from == to {
            return Err(format!(
                "{line:?}: começa e termina na mesma hora; para parar sem prazo, desligue a máquina"
            ));
        }
        let mut days = [true; 7];
        if let Some(said) = words.peek().and_then(|word| days_of(word)) {
            days = said;
            words.next();
        }
        let reason = words.collect::<Vec<_>>().join(" ");
        if reason.is_empty() {
            return Err(format!("{line:?}: falta o motivo, que aparece para quem espera um build"));
        }
        Ok(Self { machine, from, to, days, reason })
    }

    /// The times of `text`, one a line.
    pub fn all(text: &str) -> Result<Vec<Self>, String> {
        let lines = text.lines().map(str::trim);
        lines.filter(|line| !line.is_empty() && !line.starts_with('#')).map(Self::parse).collect()
    }

    /// When it is, in words: `todo dia, das 23:00 às 07:00`, `seg a sex, das 08:00 às 18:00`.
    ///
    /// ```
    /// let words = |line: &str| rpw_plugin_fleet::Slot::parse(line).unwrap().words();
    /// assert_eq!(words("oficina 23:00-07:00 bateria"), "todo dia, das 23:00 às 07:00");
    /// assert_eq!(words("mesa 08:00-18:00 seg-sex em uso"), "seg a sex, das 08:00 às 18:00");
    /// assert_eq!(words("mesa 09:00-12:00 sáb,dom em uso"), "sáb, dom, das 09:00 às 12:00");
    /// ```
    pub fn words(&self) -> String {
        let on: Vec<usize> = (0..7).filter(|day| self.days[*day]).collect();
        let days = match on.as_slice() {
            all if all.len() == 7 => "todo dia".to_owned(),
            [first, .., last] if on.len() > 2 && last - first + 1 == on.len() => {
                format!("{} a {}", DAYS[*first], DAYS[*last])
            }
            some => some.iter().map(|day| DAYS[*day]).collect::<Vec<_>>().join(", "),
        };
        format!("{days}, das {} às {}", self.from.strftime("%H:%M"), self.to.strftime("%H:%M"))
    }

    /// The time that is on at `now`, or else the next one.
    pub fn next(&self, now: Timestamp, zone: &TimeZone) -> Option<Next> {
        let today = now.to_zoned(zone.clone()).date();
        // From yesterday, for one that goes past midnight.
        (-1..=7).find_map(|days| {
            let next = self.on(today.checked_add(days.days()).ok()?, zone)?;
            (next.until_ms > now.as_millisecond()).then_some(next)
        })
    }

    /// The time that starts on `date`, when one does.
    fn on(&self, date: Date, zone: &TimeZone) -> Option<Next> {
        let at = usize::try_from(date.weekday().to_monday_zero_offset()).ok()?;
        if !self.days.get(at).copied().unwrap_or_default() {
            return None;
        }
        let last = if self.to > self.from { date } else { date.tomorrow().ok()? };
        let ms = |date: Date, time: Time| {
            Some(date.to_datetime(time).to_zoned(zone.clone()).ok()?.timestamp().as_millisecond())
        };
        Some(Next {
            machine: self.machine.clone(),
            from_ms: ms(date, self.from)?,
            until_ms: ms(last, self.to)?,
            reason: self.reason.clone(),
        })
    }
}

/// `seg-sex`, `sáb,dom` or `sex-seg`, from Monday.
fn days_of(word: &str) -> Option<[bool; 7]> {
    let day = |text: &str| {
        let text = text.to_lowercase().replace('á', "a");
        DAYS.iter().position(|day| day.replace('á', "a") == text)
    };
    let mut days = [false; 7];
    for part in word.split(',') {
        let (from, to) = part.split_once('-').unwrap_or((part, part));
        let (mut at, to) = (day(from)?, day(to)?);
        loop {
            days[at] = true;
            if at == to {
                break;
            }
            at = (at + 1) % 7;
        }
    }
    Some(days)
}

/// What the thread keeps from one look to the next.
#[derive(Default)]
struct Kept {
    /// When each line last began.
    begun: BTreeMap<String, i64>,
    /// Why each line could not begin, as the log was last told.
    wrong: BTreeMap<String, String>,
}

/// Begins what is on at `now` and was not begun; whether something did.
fn pass(host: &dyn Host, slots: &[Slot], kept: &mut Kept, now: Timestamp, zone: &TimeZone) -> bool {
    let mut changed = false;
    for slot in slots {
        let Some(next) = slot.next(now, zone) else { continue };
        let key = format!("{} {}-{}", slot.machine, slot.from, slot.to);
        if next.from_ms > now.as_millisecond() || kept.begun.get(&key) == Some(&next.from_ms) {
            continue;
        }
        match host.hold_machine(&slot.machine, next.until_ms, &slot.reason) {
            Ok(true) => host.log(&format!("{} entrou em manutenção: {}", slot.machine, slot.reason)),
            Ok(false) => host.log(&format!("{} já estava parada por alguém: fica como está", slot.machine)),
            // Not begun: the machine may come up later in the same time.
            Err(e) => {
                let why = e.to_string();
                if kept.wrong.get(&key) != Some(&why) {
                    host.log(&format!("{}: {why}", slot.machine));
                    kept.wrong.insert(key, why);
                }
                continue;
            }
        }
        kept.wrong.remove(&key);
        kept.begun.insert(key, next.from_ms);
        changed = true;
    }
    changed
}

fn read(file: &Path) -> BTreeMap<String, i64> {
    std::fs::read_to_string(file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn slots_of(settings: &Value) -> Result<Vec<Slot>, CiError> {
    let text = settings.get("schedule").and_then(Value::as_str).unwrap_or_default();
    Slot::all(text).map_err(|why| CiError::settings("schedule", why))
}

type Slots = Arc<Mutex<Vec<Slot>>>;

/// Each line of `text`, for who changes them: as it is written, whether it is on, and what it says when it
/// is a time. One that starts with `#` is off.
fn lines_of(text: &str, now: Timestamp, zone: &TimeZone) -> Vec<Value> {
    let line = |text: &str| {
        let on = !text.starts_with('#');
        let slot = Slot::parse(text.trim_start_matches('#').trim()).ok();
        json!({
            "text": text,
            "on": on,
            "machine": slot.as_ref().map(|slot| &slot.machine),
            "when": slot.as_ref().map(Slot::words),
            "reason": slot.as_ref().map(|slot| &slot.reason),
            "next_ms": slot.as_ref().filter(|_| on).and_then(|slot| Some(slot.next(now, zone)?.from_ms)),
        })
    };
    text.lines().map(str::trim).filter(|text| !text.is_empty()).map(line).collect()
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The plugin `fleet`. See the [module](self).
#[derive(Default)]
pub struct FleetPlugin {
    slots: Slots,
    /// The lines as they are written.
    text: Arc<Mutex<String>>,
    ticker: Mutex<Option<(Arc<AtomicBool>, JoinHandle<()>)>>,
}

impl std::fmt::Debug for FleetPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FleetPlugin").finish_non_exhaustive()
    }
}

impl FleetPlugin {
    /// The plugin, switched off until the core starts it.
    pub fn new() -> Self {
        Self::default()
    }
}

impl Module for FleetPlugin {
    fn name(&self) -> &str {
        "fleet"
    }

    fn manifest(&self) -> ModuleManifest {
        ModuleManifest::new()
            .version(env!("CARGO_PKG_VERSION"))
            .unwrap_or_default()
            .capability(Permission::Machines.capability())
            .capability(Permission::Disk.capability())
    }

    fn extend_model(&self, root: &mut ModelNode) {
        Screen::new("machines", "Máquinas")
            .group(screen::BUILDS_GROUP)
            .icon("monitor")
            .live("machine")
            .live("build")
            .action(Action::opening("Pausas marcadas", screen::SCHEDULE).icon("calendar"))
            .action(Action::opening("Adicionar máquina", screen::ADD_MACHINE).icon("plus"))
            .cards("/api/ci/fleet/cards")
            .put(root);
    }
}

impl CiPlugin for FleetPlugin {
    fn summary(&self) -> String {
        "As pausas marcadas das máquinas: toda noite, em dias da semana, com o motivo.".to_owned()
    }

    fn config(&self) -> Option<EntityInfo> {
        Some(EntityInfo::new("FleetSettings").field(FieldInfo::new("schedule", FieldKind::LongText)))
    }

    fn start(&self, host: Arc<dyn Host>) -> Result<(), CiError> {
        let settings = host.settings();
        let slots = slots_of(&settings)?;
        *lock(&self.text) = settings.get("schedule").and_then(Value::as_str).unwrap_or_default().to_owned();
        lock(&self.slots).clone_from(&slots);
        if slots.is_empty() {
            return Ok(());
        }
        host.require(Permission::Machines, "parar as máquinas das pausas marcadas")?;
        let file = host.data_dir()?.join(BEGUN);
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let thread = std::thread::Builder::new()
            .name("rpw-fleet".to_owned())
            .spawn(move || {
                let zone = TimeZone::system();
                let mut kept = Kept { begun: read(&file), ..Kept::default() };
                // The plugins start before the server takes anything.
                std::thread::park_timeout(FIRST);
                while !stopping.load(Ordering::SeqCst) {
                    if pass(host.as_ref(), &slots, &mut kept, Timestamp::now(), &zone)
                        && let Err(e) = std::fs::write(&file, json!(kept.begun).to_string())
                    {
                        host.log(&format!("{}: {e}", file.display()));
                    }
                    std::thread::park_timeout(TICK);
                }
            })
            .map_err(|e| CiError::failed(format!("a thread das pausas marcadas: {e}")))?;
        *lock(&self.ticker) = Some((stop, thread));
        Ok(())
    }

    fn stop(&self) {
        lock(&self.slots).clear();
        lock(&self.text).clear();
        if let Some((stop, thread)) = lock(&self.ticker).take() {
            stop.store(true, Ordering::SeqCst);
            thread.thread().unpark();
            let _ = thread.join();
        }
    }

    fn routes(&self) -> Vec<Route> {
        let (slots, text) = (self.slots.clone(), self.text.clone());
        vec![Route::new("GET", PATH, move |_: &HttpRequest| {
            let (now, zone) = (Timestamp::now(), TimeZone::system());
            let mut next: Vec<Next> = lock(&slots).iter().filter_map(|slot| slot.next(now, &zone)).collect();
            next.sort_by_key(|next| next.from_ms);
            HttpResponse::json(200, &json!({ "next": next, "lines": lines_of(&lock(&text), now, &zone) }))
        })]
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use jiff::civil::Weekday;

    use super::*;

    fn at(text: &str) -> Timestamp {
        format!("{text}:00Z").replace(' ', "T").parse().unwrap()
    }

    fn slot(line: &str) -> Slot {
        Slot::parse(line).unwrap()
    }

    #[test]
    fn the_days_go_from_one_to_another_or_one_by_one() {
        assert_eq!(days_of("seg-qua"), Some([true, true, true, false, false, false, false]));
        assert_eq!(days_of("sáb,dom"), Some([false, false, false, false, false, true, true]));
        assert_eq!(days_of("sab-seg"), Some([true, false, false, false, false, true, true]));
        assert_eq!(days_of("bateria"), None);
        assert_eq!(slot("a 08:00-09:00 sex manhã").days.iter().filter(|on| **on).count(), 1);
    }

    #[test]
    fn a_line_that_does_not_say_it_all_is_refused_with_how_to_write_it() {
        for wrong in ["oficina", "oficina 23h-7h x", "oficina 23:00 x", "oficina 25:00-07:00 x"] {
            assert!(Slot::parse(wrong).unwrap_err().contains("23:00-07:00"), "{wrong}");
        }
        assert!(Slot::parse("oficina 23:00-07:00").unwrap_err().contains("falta o motivo"));
        assert!(Slot::parse("oficina 07:00-07:00 x").unwrap_err().contains("mesma hora"));
        assert_eq!(Slot::all("# de noite\n\n a 23:00-07:00 x\n").unwrap().len(), 1);
    }

    #[test]
    fn every_line_is_told_as_it_is_written_and_one_off_has_no_next() {
        let text = "oficina 23:00-07:00 bateria\n# mesa 08:00-18:00 seg-sex em uso\n# só uma nota\n";
        let lines = lines_of(text, at("2026-12-04 12:00"), &TimeZone::UTC);
        assert_eq!(lines.len(), 3);
        assert_eq!((&lines[0]["on"], &lines[0]["machine"]), (&json!(true), &json!("oficina")));
        assert_eq!(lines[0]["next_ms"], at("2026-12-04 23:00").as_millisecond());
        assert_eq!(
            (&lines[1]["on"], &lines[1]["when"]),
            (&json!(false), &json!("seg a sex, das 08:00 às 18:00"))
        );
        assert!(lines[1]["next_ms"].is_null() && lines[2]["machine"].is_null());
        assert_eq!(lines[2]["text"], "# só uma nota");
    }

    #[test]
    fn a_time_past_midnight_belongs_to_the_day_it_starts() {
        let zone = TimeZone::UTC;
        // 2026-12-04 is a Friday.
        let night = slot("oficina 23:00-07:00 sex bateria");
        assert_eq!(Weekday::Friday, at("2026-12-04 12:00").to_zoned(zone.clone()).date().weekday());
        let next = |now: &str| {
            let next = night.next(at(now), &zone).unwrap();
            (next.from_ms, next.until_ms)
        };
        let this = (at("2026-12-04 23:00").as_millisecond(), at("2026-12-05 07:00").as_millisecond());
        assert_eq!(next("2026-12-03 10:00"), this);
        assert_eq!(next("2026-12-05 06:59"), this);
        assert_eq!(next("2026-12-05 07:00").0, at("2026-12-11 23:00").as_millisecond());
    }
}
