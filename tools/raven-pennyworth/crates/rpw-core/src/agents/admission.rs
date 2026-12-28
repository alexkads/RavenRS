//! Which build of the queue goes in now, by what it weighs and what each machine has left (#1162).
//! The sums are of [`capacity`](crate::capacity); here is who runs what.

use std::collections::{BTreeMap, HashMap};
use std::sync::PoisonError;
use std::sync::atomic::Ordering;

use ravenrs_flows_runtime::RunStatus;
use rpw_plugin_api::CiError;
use serde_json::{Value, json};

use super::{CONNECTED_MS, Reading, Room, Rules, machine_name};
use crate::Ci;
use crate::capacity::{Asking, Occupant, Pressed};
use crate::lifecycle::Extras;
use crate::model::{self, BuildRow};
use crate::yielding::Alone;

/// Where the rules somebody chose are kept.
const SETTING: &str = "capacity";

/// The build of `row`, of `priority`, as one that asks to go in (#1438).
pub(super) fn asking(row: &BuildRow, priority: i32) -> Asking {
    let extras = Extras::from_value(&row.extras);
    Asking {
        weight: extras.weight.unwrap_or_default(),
        priority,
        yields: extras.yield_cpu,
        stage_alone: extras.stage_alone,
    }
}

/// The same build as one that runs, with how one of its stages has the machine.
fn occupant(row: &BuildRow, priority: i32, alone: Option<Alone>) -> Occupant {
    let asking = asking(row, priority);
    Occupant {
        weight: asking.weight,
        priority,
        yields: asking.yields,
        alone,
        name: format!("{} #{}", row.job, row.number),
    }
}

impl Ci {
    /// The build of `row` as one that asks to go in, with the priority the queue has for it.
    pub(super) fn asking_of(&self, row: &BuildRow) -> Asking {
        let priority = self.runtime().get(&row.run_id).map_or(0, |record| record.priority);
        asking(row, priority)
    }

    /// What the server's own executors let in, besides their number.
    pub fn rules(&self) -> Rules {
        *self.agents.rules.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets in by `rules` from here on.
    pub fn set_rules(&self, rules: Rules) {
        *self.agents.rules.lock().unwrap_or_else(PoisonError::into_inner) = rules;
    }

    /// As [`set_rules`](Self::set_rules), kept for when the server starts again.
    pub fn keep_rules(&self, rules: Rules) -> Result<(), CiError> {
        let text = serde_json::to_string(&rules).map_err(|e| CiError::failed(e.to_string()))?;
        self.store.set_setting(SETTING, &text)?;
        self.set_rules(rules);
        Ok(())
    }

    /// The rules somebody chose while the server ran, if any.
    pub fn kept_rules(&self) -> Option<Rules> {
        serde_json::from_str(&self.store.setting(SETTING).ok()??).ok()
    }

    /// The rules of now with `capacity`, `pressure` and `patience` in the place of theirs, each as it
    /// is written in a command: see [`Rules::with`].
    pub fn rules_with(
        &self,
        capacity: Option<&str>,
        pressure: Option<&str>,
        patience: Option<&str>,
    ) -> Result<Rules, CiError> {
        let machine = self.agents.own(self.store.now_ms()).machine;
        self.rules().with(capacity, pressure, patience, &machine)
    }

    /// Says how the server's machine is with `probe`, in the place of asking the system: for tests.
    pub fn set_machine_probe(&self, probe: impl Fn() -> Reading + Send + 'static) {
        let mut own = self.agents.own.lock().unwrap_or_else(PoisonError::into_inner);
        own.probe = Some(Box::new(probe));
        own.at_ms = i64::MIN;
    }

    fn own_reading(&self) -> Reading {
        let own = self.agents.own(self.store.now_ms());
        Reading { machine: own.machine, group: own.group, stall_pct: own.stall_pct }
    }

    /// What the server's own executors have left.
    pub(super) fn own_room(&self) -> Result<Room, CiError> {
        let (rules, reading) = (self.rules(), self.own_reading());
        let mut room = Room {
            capacity: rules.capacity,
            pressed: rules.pressure.pressed(&reading),
            memory: reading.machine.mem_free_bytes.zip(reading.machine.mem_total_bytes),
            group: reading.group,
            running: Vec::new(),
            lowers: true,
        };
        // Always: one that does not share the machine holds it with or without a capacity (#1438).
        let (runtime, sharing) = (self.runtime(), self.sharing());
        for run in self.local_runs() {
            let Ok(record) = runtime.get(&run) else { continue };
            if record.status == RunStatus::Running
                && let Some(row) = model::build_by_run(&self.db(), &run)?
            {
                let alone = sharing.get(&run).and_then(|how| how.alone);
                room.running.push(occupant(&row, record.priority, alone));
            }
        }
        Ok(room)
    }

    /// How the builds of the agent `name` share its machine, by run, as its last hello said.
    pub(crate) fn agent_sharing(&self, name: &str) -> BTreeMap<String, crate::yielding::Sharing> {
        let state = self.agents.state();
        state.seen.get(name).map(|seen| seen.hello.sharing.clone()).unwrap_or_default()
    }

    /// What each agent has left: by what it says it has, by the group it is in, and by the builds
    /// it runs. One whose machine is busy says so in `pressed`.
    pub(super) fn agent_rooms(&self) -> Result<HashMap<String, Room>, CiError> {
        let told: Vec<_> = {
            let state = self.agents.state();
            let all = state.seen.iter();
            all.map(|(name, seen)| {
                let mut runs = seen.assigned.clone();
                runs.extend(seen.hello.running.iter().cloned());
                let machine = seen.hello.machine.unwrap_or_default();
                let pressed = seen
                    .hello
                    .busy_reason
                    .as_deref()
                    .map(|reason| Pressed { why: machine.busy_words(reason), cpu_only: seen.hello.busy_cpu });
                let memory = machine.mem_free_bytes.zip(machine.mem_total_bytes);
                (
                    name.clone(),
                    seen.hello.capacity,
                    seen.hello.group.clone(),
                    runs,
                    pressed,
                    seen.hello.yields,
                    memory,
                    seen.hello.sharing.clone(),
                )
            })
            .collect()
        };
        let runtime = self.runtime();
        let mut rooms = HashMap::new();
        for (name, capacity, group, runs, pressed, lowers, memory, sharing) in told {
            let mut running = Vec::new();
            for run in runs {
                let Ok(record) = runtime.get(&run) else { continue };
                if record.status == RunStatus::Running
                    && let Some(row) = model::build_by_run(&self.db(), &run)?
                {
                    let alone = sharing.get(&run).and_then(|how| how.alone);
                    running.push(occupant(&row, record.priority, alone));
                }
            }
            rooms.insert(name, Room { capacity, running, group, pressed, lowers, memory });
        }
        Ok(rooms)
    }

    /// Whether `row` waited long enough for nothing to go in before it.
    pub(super) fn out_of_patience(&self, row: &BuildRow, now: i64) -> bool {
        now.saturating_sub(row.created_ms) >= self.rules().patience_ms
    }

    /// Why the server's own executors leave `row` in the queue, when it is for what it weighs, for how
    /// the machine is, or for a larger one whose time has come.
    pub(super) fn why_not_here(&self, row: &BuildRow) -> Option<String> {
        let room = self.own_room().ok()?;
        if let Some(held) = room.why_not(&self.asking_of(row)) {
            return Some(held.words());
        }
        room.capacity?;
        let now = self.store.now_ms();
        let runtime = self.runtime();
        let ahead = self.waiting_rows(&runtime).ok()?;
        let larger = ahead.iter().take_while(|one| one.run_id != row.run_id).find(|one| {
            let full = matches!(room.why_not(&self.asking_of(one)), Some(super::NoRoom::Full(_)));
            full && !super::needs_agent(one) && self.out_of_patience(one, now)
        })?;
        Some(format!(
            "espera {} #{}, que pede {} e está na frente há mais tempo",
            larger.job,
            larger.number,
            crate::capacity::cores(self.asking_of(larger).weight.cpu)
        ))
    }

    /// How much of each machine its builds take, for the page of the queue and the MCP: the machines
    /// that say how much they have, the server's first, and over what it takes nothing new. `null` when
    /// nothing says any of it.
    pub fn capacity_view(&self) -> Result<Value, CiError> {
        let (rules, reading, now) = (self.rules(), self.own_reading(), self.store.now_ms());
        let own = self.own_room()?;
        let rooms: BTreeMap<String, Room> = self.agent_rooms()?.into_iter().collect();
        let state = self.agents.state();
        let one = |name: &str, room: &Room| {
            let used = room.used();
            room.capacity.map(|capacity| {
                let exclusive = room.running.iter().find(|one| {
                    one.yields == rpw_plugin_api::Yield::Exclusive || one.alone == Some(Alone::Has)
                });
                json!({
                    "exclusive": exclusive.map(|one| one.name.clone()),
                    "name": name,
                    "cpu": capacity.cpu,
                    "cpu_used": used.cpu,
                    "memory_bytes": (capacity.memory_bytes != u64::MAX).then_some(capacity.memory_bytes),
                    "memory_used_bytes": used.memory_bytes,
                    "running": room.running.len(),
                    "group": room.group,
                    "stopped": state.held(name, now).map(|pause| pause.words(now)),
                })
            })
        };
        let mut machines = Vec::new();
        if self.agents.executors.load(Ordering::SeqCst) > 0 {
            machines.extend(one(&self.own_machine().name, &own));
        }
        for (name, room) in &rooms {
            let Some(seen) = state.seen.get(name).filter(|seen| now - seen.at_ms <= CONNECTED_MS) else {
                continue;
            };
            machines.extend(one(machine_name(name, &seen.hello), room));
        }
        if machines.is_empty() && !rules.any() {
            return Ok(Value::Null);
        }
        Ok(json!({
            "machines": machines,
            "pressed": own.pressed.map(|pressed| pressed.why),
            "rules": rules.words(),
            "memory_pct": reading.machine_memory_pct().map(f64::round),
            "load_per_cpu": reading.machine.load_per_cpu(),
            "max_wait_ms": rules.patience_ms,
        }))
    }
}
