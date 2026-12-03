//! Machines that take no build for a while (#1217): paused until a time, switched off until somebody
//! switches them on, or in maintenance.
//!
//! # Its role
//!
//! Whoever is about to update a machine, or needs it for something else, tells the server to send it
//! nothing. It is here and not in a plugin because this is where builds are given out: with the rule in
//! a plugin, switching the plugin off would send builds to a paused machine and no one would see it.
//! [Draining](crate::Ci::draining) is another thing: that is the whole server, with no end, for an upgrade.
//!
//! # How it works
//!
//! - It is of a **machine**, not of an agent: every agent on it, and the server's own executors when it
//!   is the server's machine, take nothing new.
//! - **What runs goes on.** With `cancel_running`, each build there is cancelled and asked again from its
//!   start, under a new number, so it goes to another machine.
//! - **A pause always ends by itself**, at most [`MOST_MS`] later: whoever forgets one leaves no machine
//!   idle for good. [`MachineState::Maintenance`] may have an end too, and [`MachineState::Off`] ends when
//!   somebody says so.
//! - It is kept in the file of the server, so it outlives a restart, and each change goes to the audit
//!   and to the live channel as the event `machine`.

use std::collections::BTreeMap;

use jiff::civil::{DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, Zoned};
use rpw_plugin_api::CiError;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{AGENTS_TOPIC, State, db_error, machine_name};
use crate::panel::{LIVE_TOPIC, record};
use crate::{Ci, model};

/// The longest pause: past it, switching the machine off is what is meant.
pub const MOST_MS: i64 = 7 * 24 * 60 * 60_000;

/// How long a reason may be.
const REASON: usize = 200;

/// Whether a machine takes builds, and if not, how it stopped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MachineState {
    /// It takes builds.
    #[default]
    Active,
    /// It takes none until a time, and then does again by itself.
    Paused,
    /// It takes none until somebody says it does.
    Off,
    /// The same, for somebody to work on it; it may have an end.
    Maintenance,
}

/// Why and since when a machine takes no build.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pause {
    /// How it stopped.
    pub state: MachineState,
    /// When it takes builds again by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_ms: Option<i64>,
    /// What for, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Who said so.
    pub by: String,
    /// Since when.
    pub at_ms: i64,
}

impl Pause {
    /// `pausada até 15:30 (atualizando o Fedora, alex)`, at `now_ms`.
    pub fn words(&self, now_ms: i64) -> String {
        let state = match (self.state, self.until_ms) {
            (MachineState::Active, _) => "ativa".to_owned(),
            (MachineState::Paused, Some(until)) => format!("pausada até {}", clock(until, now_ms)),
            (MachineState::Paused, None) => "pausada".to_owned(),
            (MachineState::Off, _) => "desligada".to_owned(),
            (MachineState::Maintenance, Some(until)) => format!("em manutenção até {}", clock(until, now_ms)),
            (MachineState::Maintenance, None) => "em manutenção".to_owned(),
        };
        match &self.reason {
            Some(reason) => format!("{state} ({reason}, {})", self.by),
            None => format!("{state} ({})", self.by),
        }
    }

    /// Whether it still holds the machine at `now_ms`.
    fn holds(&self, now_ms: i64) -> bool {
        self.state != MachineState::Active && self.until_ms.is_none_or(|until| until > now_ms)
    }
}

/// What to do with a machine.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PauseOrder {
    /// How it stops.
    pub state: MachineState,
    /// When a pause ends.
    pub until_ms: Option<i64>,
    /// In how long it ends, in place of `until_ms`.
    pub minutes: Option<u64>,
    /// The time it ends on the clock of the server, in place of `until_ms`: `15:30`, the next one.
    pub until: Option<String>,
    /// What for.
    pub reason: Option<String>,
    /// Cancels what runs there and asks for it again.
    pub cancel_running: bool,
}

/// A build cancelled on a machine that stopped, and the one asked in its place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Again {
    /// The job.
    pub job: String,
    /// The build that was cancelled.
    pub number: u64,
    /// The one that waits in its place.
    pub again: u64,
}

/// What was done with a machine.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineHeld {
    /// The machine.
    pub machine: String,
    /// How it is now.
    pub state: MachineState,
    /// In words: `pausada até 15:30 (atualizando o Fedora, alex)`.
    pub words: String,
    /// Why it takes no build; none when it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause: Option<Pause>,
    /// The builds that go to another machine.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub again: Vec<Again>,
}

/// `at_ms` for people near the server: `15:30`, and with the day when it is not today.
pub fn clock(at_ms: i64, now_ms: i64) -> String {
    let (Some(at), Some(now)) = (local(at_ms), local(now_ms)) else { return "?".to_owned() };
    let format = if at.date() == now.date() { "%H:%M" } else { "%H:%M de %d/%m" };
    at.strftime(format).to_string()
}

fn local(ms: i64) -> Option<Zoned> {
    Some(Timestamp::from_millisecond(ms).ok()?.to_zoned(TimeZone::system()))
}

/// When the day of `now_ms` began, on the clock of this machine.
pub fn start_of_day(now_ms: i64) -> i64 {
    let began = local(now_ms).and_then(|now| now.start_of_day().ok());
    began.map_or(now_ms, |began| began.timestamp().as_millisecond())
}

/// How far the clock of this machine is from UTC at `at_ms`.
pub fn utc_offset_ms(at_ms: i64) -> i64 {
    local(at_ms).map_or(0, |at| i64::from(at.offset().seconds()) * 1000)
}

/// The time `text` says, in the zone of this machine: `15:30` is the next one, today or tomorrow, and
/// `2026-12-04 08:00` is that one.
///
/// ```
/// let now = 1_800_000_000_000;
/// let at = rpw_core::agents::time_of("15:30", now).unwrap();
/// assert!(at > now && at <= now + 25 * 60 * 60_000);
/// assert_eq!(rpw_core::agents::time_of("logo", now), None);
/// ```
pub fn time_of(text: &str, now_ms: i64) -> Option<i64> {
    let now = local(now_ms)?;
    let text = text.trim();
    let at = match Time::strptime("%H:%M", text) {
        Ok(time) => {
            let today = now.date().to_datetime(time).to_zoned(TimeZone::system()).ok()?;
            if today > now { today } else { today.checked_add(1.day()).ok()? }
        }
        Err(_) => DateTime::strptime("%Y-%m-%d %H:%M", text).ok()?.to_zoned(TimeZone::system()).ok()?,
    };
    Some(at.timestamp().as_millisecond())
}

/// The pauses the server kept.
pub(super) fn load(conn: &Connection) -> Result<BTreeMap<String, Pause>, CiError> {
    let mut query = conn.prepare("SELECT machine, body FROM ci_machine_states").map_err(db_error)?;
    let rows = query
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
        .map_err(db_error)?;
    let mut pauses = BTreeMap::new();
    for row in rows {
        let (machine, body) = row.map_err(db_error)?;
        if let Ok(pause) = serde_json::from_str(&body) {
            pauses.insert(machine, pause);
        }
    }
    Ok(pauses)
}

impl State {
    /// Why `machine` takes no build now, when somebody stopped it.
    pub(super) fn held(&self, machine: &str, now_ms: i64) -> Option<&Pause> {
        self.pauses.get(machine).filter(|pause| pause.holds(now_ms))
    }

    /// The same of the machine the agent `name` is on.
    pub(super) fn agent_held(&self, name: &str, now_ms: i64) -> Option<&Pause> {
        let machine = self.seen.get(name).map_or(name, |seen| machine_name(name, &seen.hello));
        self.held(machine, now_ms)
    }
}

impl Ci {
    /// Why `machine` takes no build, when somebody stopped it.
    pub fn machine_pause(&self, machine: &str) -> Option<Pause> {
        self.agents.state().held(machine, self.store.now_ms()).cloned()
    }

    /// Stops the machine `name`, or the one the agent `name` is on, as `order` says, for `by`. What runs
    /// there goes on, unless `order` cancels it.
    pub fn hold_machine(&self, name: &str, order: &PauseOrder, by: &str) -> Result<MachineHeld, CiError> {
        let machine = self.machine_called(name)?;
        let now = self.store.now_ms();
        let until_ms = until(order, now)?;
        let reason = order.reason.as_deref().map(str::trim).filter(|reason| !reason.is_empty());
        if reason.is_some_and(|reason| reason.chars().count() > REASON) {
            return Err(CiError::settings("reason", format!("o motivo tem no máximo {REASON} caracteres")));
        }
        let pause = Pause {
            state: order.state,
            until_ms,
            reason: reason.map(str::to_owned),
            by: by.to_owned(),
            at_ms: now,
        };
        let body = serde_json::to_string(&pause).map_err(|e| CiError::failed(e.to_string()))?;
        self.db()
            .execute(
                "INSERT INTO ci_machine_states (machine, body) VALUES (?1, ?2)
                 ON CONFLICT (machine) DO UPDATE SET body = excluded.body",
                params![machine, body],
            )
            .map_err(db_error)?;
        {
            let mut state = self.agents.state();
            state.pauses.insert(machine.clone(), pause.clone());
            state.looked = (i64::MIN, 0);
        }
        let words = pause.words(now);
        record(self, by, &format!("deixou a máquina {machine} {words}"));
        self.log.write(&format!("máquina {machine} {words}"));
        self.tell_machine(&machine, Some(&pause), &words);
        let again = if order.cancel_running { self.move_away(&machine, &words, by)? } else { Vec::new() };
        Ok(MachineHeld { machine, state: pause.state, words, pause: Some(pause), again })
    }

    /// Puts a machine in maintenance until `until_ms`, for the plugin `by`; `false` when somebody had
    /// stopped it, and it is left as it was.
    pub(crate) fn hold_free_machine(
        &self,
        name: &str,
        until_ms: i64,
        reason: &str,
        by: &str,
    ) -> Result<bool, CiError> {
        let machine = self.machine_called(name)?;
        if self.machine_pause(&machine).is_some() {
            return Ok(false);
        }
        let order = PauseOrder {
            state: MachineState::Maintenance,
            until_ms: Some(until_ms),
            reason: Some(reason.to_owned()),
            ..PauseOrder::default()
        };
        self.hold_machine(&machine, &order, by).map(|_| true)
    }

    /// The machine `name`, or the one the agent `name` is on, takes builds again, for `by`. One that
    /// already does is left as it is.
    pub fn resume_machine(&self, name: &str, by: &str) -> Result<MachineHeld, CiError> {
        let machine = self.machine_called(name)?;
        if self.agents.state().pauses.contains_key(&machine) {
            self.release(&machine, by, "retomou")?;
        }
        Ok(MachineHeld { machine, words: "ativa".to_owned(), ..MachineHeld::default() })
    }

    /// The pauses whose time is over end. Called by the watch of the agents.
    pub(super) fn end_pauses(&self, now: i64) -> Result<(), CiError> {
        let over: Vec<(String, Pause)> = {
            let state = self.agents.state();
            let over = state.pauses.iter().filter(|(_, pause)| !pause.holds(now));
            over.map(|(machine, pause)| (machine.clone(), pause.clone())).collect()
        };
        for (machine, pause) in over {
            self.release(&machine, "rpw", &format!("acabou a pausa de {}: retomou", pause.by))?;
        }
        Ok(())
    }

    fn release(&self, machine: &str, by: &str, did: &str) -> Result<(), CiError> {
        self.db()
            .execute("DELETE FROM ci_machine_states WHERE machine = ?1", params![machine])
            .map_err(db_error)?;
        {
            let mut state = self.agents.state();
            state.pauses.remove(machine);
            state.looked = (i64::MIN, 0);
        }
        record(self, by, &format!("{did} a máquina {machine}"));
        self.log.write(&format!("máquina {machine} ativa ({did}, {by})"));
        self.tell_machine(machine, None, "ativa");
        Ok(())
    }

    fn tell_machine(&self, machine: &str, pause: Option<&Pause>, words: &str) {
        let live = self.agents.live.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(live) = live else { return };
        let state = pause.map_or(MachineState::Active, |pause| pause.state);
        for topic in [AGENTS_TOPIC, LIVE_TOPIC] {
            live.open(topic);
            live.publish(
                topic,
                "machine",
                json!({ "name": machine, "state": state, "words": words, "pause": pause }),
            );
        }
    }

    /// Cancels what runs on `machine` and asks for each build again: it goes to another, for this one
    /// takes none.
    fn move_away(&self, machine: &str, words: &str, by: &str) -> Result<Vec<Again>, CiError> {
        let agents: Vec<String> = {
            let state = self.agents.state();
            let on = state.seen.iter().filter(|(name, seen)| machine_name(name, &seen.hello) == machine);
            on.map(|(name, _)| name.clone()).collect()
        };
        let mut runs = if self.own_machine().name == machine { self.local_runs() } else { Vec::new() };
        for agent in agents {
            runs.extend(self.runs_of(&agent)?);
        }
        let mut moved = Vec::new();
        for run in runs {
            let found = model::build_by_run(&self.db(), &run)?;
            let Some(row) = found else { continue };
            let cause = format!("{machine} ficou {words}: volta o #{}", row.number);
            let again = self.ask_again(&row.job, row.number, Some(by), cause, row.objective.clone())?;
            self.cancel(
                &row.job,
                row.number,
                &format!("a máquina {machine} ficou {words}: volta como #{again}"),
            )?;
            moved.push(Again { job: row.job, number: row.number, again });
        }
        Ok(moved)
    }

    /// The machine called `name`, or the one the agent `name` is on.
    fn machine_called(&self, name: &str) -> Result<String, CiError> {
        let mut machines: BTreeMap<String, String> = BTreeMap::new();
        for agent in self.agents()? {
            machines.insert(agent.name.clone(), agent.machine_name().to_owned());
        }
        let mut known: Vec<String> = machines.values().cloned().collect();
        known.push(self.own_machine().name);
        known.extend(self.template_hosts()?.into_iter().map(|(_, host)| host.name));
        known.extend(self.agents.state().pauses.keys().cloned());
        known.sort();
        known.dedup();
        if known.iter().any(|machine| machine == name) {
            return Ok(name.to_owned());
        }
        machines.remove(name).ok_or_else(|| {
            CiError::unavailable(format!("não há máquina {name}: este servidor conhece {}", known.join(", ")))
        })
    }
}

/// When `order` ends: a pause has to, a machine in maintenance may, and one off does not.
fn until(order: &PauseOrder, now: i64) -> Result<Option<i64>, CiError> {
    if order.state == MachineState::Active {
        return Err(CiError::settings("state", "use paused, off ou maintenance"));
    }
    let clock = order.until.as_deref().filter(|text| !text.trim().is_empty());
    let clock = match clock.map(|text| (text, time_of(text, now))) {
        Some((text, None)) => {
            return Err(CiError::settings("until", format!("{text:?} não é uma hora: escreva 15:30")));
        }
        said => said.and_then(|(_, at)| at),
    };
    let said = order.until_ms.or(clock).or_else(|| {
        let minutes = i64::try_from(order.minutes?).unwrap_or(i64::MAX);
        Some(now.saturating_add(minutes.saturating_mul(60_000)))
    });
    match said {
        None if order.state != MachineState::Paused => Ok(None),
        Some(_) if order.state == MachineState::Off => {
            Err(CiError::settings("until_ms", "desligada não tem prazo: use a pausa"))
        }
        None => Err(CiError::settings(
            "minutes",
            "a pausa precisa de um prazo; para parar sem prazo, use Desligar",
        )),
        Some(at) if at <= now => Err(CiError::settings("until_ms", "o prazo da pausa já passou")),
        Some(at) if at - now > MOST_MS => {
            Err(CiError::settings("until_ms", "a pausa vai até 7 dias; para mais, use Desligar"))
        }
        Some(at) => Ok(Some(at)),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    fn order(state: MachineState, minutes: Option<u64>) -> PauseOrder {
        PauseOrder { state, minutes, ..PauseOrder::default() }
    }

    #[test]
    fn a_pause_has_an_end_of_seven_days_at_most_and_the_others_have_none() {
        let refused = |order: &PauseOrder| until(order, NOW).unwrap_err().to_string();
        assert_eq!(until(&order(MachineState::Paused, Some(30)), NOW).unwrap(), Some(NOW + 30 * 60_000));
        assert!(refused(&order(MachineState::Paused, None)).contains("use Desligar"));
        assert!(refused(&order(MachineState::Paused, Some(7 * 24 * 60 + 1))).contains("use Desligar"));
        assert!(refused(&order(MachineState::Paused, Some(u64::MAX))).contains("use Desligar"));
        assert!(refused(&order(MachineState::Paused, Some(0))).contains("já passou"));
        assert_eq!(until(&order(MachineState::Off, None), NOW).unwrap(), None);
        assert!(refused(&order(MachineState::Off, Some(5))).contains("use a pausa"));
        assert_eq!(until(&order(MachineState::Maintenance, Some(5)), NOW).unwrap(), Some(NOW + 5 * 60_000));
        assert_eq!(until(&order(MachineState::Maintenance, None), NOW).unwrap(), None);
        assert!(refused(&order(MachineState::Active, None)).contains("paused, off ou maintenance"));
    }

    #[test]
    fn a_pause_is_said_with_its_end_why_and_who() {
        let mut pause = Pause {
            state: MachineState::Paused,
            until_ms: Some(NOW + 60_000),
            reason: Some("atualizando".to_owned()),
            by: "ana".to_owned(),
            at_ms: NOW,
        };
        let words = pause.words(NOW);
        assert!(words.starts_with("pausada até ") && words.ends_with("(atualizando, ana)"), "{words}");
        assert!(pause.holds(NOW) && !pause.holds(NOW + 60_000));
        pause.until_ms = Some(NOW + 2 * 24 * 60 * 60_000);
        assert!(pause.words(NOW).contains(" de "), "another day is said");
        let off = Pause { state: MachineState::Off, until_ms: None, reason: None, ..pause };
        assert_eq!(off.words(NOW), "desligada (ana)");
        assert!(off.holds(i64::MAX));
    }

    #[test]
    fn a_time_is_the_next_one_and_a_date_is_that_one() {
        let at = time_of("15:30", NOW).unwrap();
        assert_eq!(clock(at, at), "15:30");
        assert!(at > NOW && at - NOW <= 25 * 60 * 60_000);
        let after = time_of("15:30", at).unwrap();
        assert!(after > at);
        assert_eq!(clock(time_of("2027-03-02 08:05", NOW).unwrap(), NOW), "08:05 de 02/03");
        assert_eq!(time_of("25:00", NOW), None);
    }
}
