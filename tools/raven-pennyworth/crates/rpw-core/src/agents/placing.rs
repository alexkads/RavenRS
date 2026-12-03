//! Where each waiting build goes (#1216): the machines as [`placement`](crate::placement) sees them,
//! what each build needs of one, and what was decided for it, kept until it starts.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ravenrs_flows::{FlowDefinition, NodeDef};
use ravenrs_process::{End, Spec};
use rpw_plugin_api::{BY_MACHINE_KEY, BuildLog, BuildRequest, CiError, PLUGIN_KEY, Pipeline};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    CONNECTED_MS, Hello, MACHINE, State, db_error, machine_name, may_take, needs_agent, wanted_label,
};
use crate::Ci;
use crate::capabilities::Capabilities;
use crate::checkout::{self, Checkout};
use crate::lifecycle::{BuildLogger, Extras};
use crate::machines::Machine;
use crate::model::{self, BuildRow};
use crate::placement::{
    self, Ahead, Answer, Asked, Discarded, Estimate, History, LEAST_ESTIMATES, MOST_ERROR, Mode, PATH_TAG,
    PastRun, Place, Placement, PlacementView, Requirement, Step, Strategy, UNKNOWN_MS, Waits, Wants,
};

/// How often the queue is looked at again when nothing changed.
const LOOK_MS: i64 = 10_000;
/// How long the past of a job, a checkout and what a script answered are kept.
const KEEP_MS: i64 = 60_000;
/// Where the mode somebody chose is kept.
const MODE_SETTING: &str = "redistribute";
/// How long a build waits for the agents to say whether they have its path.
const PATHS_MS: i64 = 15_000;
/// How many past builds of a job are kept, and how many a forecast looks at.
const KEPT_RUNS: i64 = 200;
const LOOKED_RUNS: i64 = 50;
/// How long the `decide` script may take, and all of them in one look.
const HOOK: Duration = Duration::from_secs(2);
const HOOKS: Duration = Duration::from_secs(4);

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What was worked out for a build that waits.
#[derive(Clone, Default)]
pub(super) struct Placed {
    needs: Vec<Requirement>,
    /// The machines that may take it; `None` is any that has what it needs.
    only: Option<BTreeSet<String>>,
    /// The machine of its path, when it names one.
    home: Option<String>,
    at: Placement,
    /// When its `decide` script was asked, and what it said.
    answer: Option<(i64, Option<Answer>)>,
    /// It had started before, and was given back to the queue.
    resumed: bool,
    checkouts: Vec<Checkout>,
    /// Why no machine with its label takes it.
    nowhere: Option<String>,
    view: PlacementView,
}

/// A build that runs: since when, how long it was to take, and whether its machine was warm.
#[derive(Clone, Default)]
pub(super) struct Began {
    at_ms: i64,
    forecast_ms: Option<u64>,
    warm: bool,
}

/// What a look at the queue keeps for the next. Held for the whole look: there is one at a time.
#[derive(Default)]
pub(super) struct Cache {
    histories: HashMap<String, (i64, History)>,
    checkouts: HashMap<String, (i64, Result<Checkout, String>)>,
    errors: Option<(i64, BTreeMap<String, f64>)>,
    /// The machines whose forecasts are too far off for a build to be moved there by itself.
    limited: BTreeSet<String>,
}

/// What this server's own machine can do, read on a thread of its own.
#[derive(Default)]
pub(super) struct Able {
    at_ms: i64,
    reading: bool,
    turn: u32,
    pub(super) seen: Option<Capabilities>,
}

/// Where a build runs and what goes with it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Went {
    /// The machine.
    pub machine: Option<String>,
    /// Its processors when the build started.
    pub cpus: Option<u32>,
    /// Its free memory when the build started.
    pub mem_free_bytes: Option<u64>,
    /// The machine it was to run on before it was moved.
    pub moved_from: Option<String>,
    /// The checkouts it has to bring, when it runs away from them.
    pub checkouts: Vec<Checkout>,
}

/// One machine: what the server has of it, of its own executors and of all its agents.
struct Group {
    place: Place,
    labels: Vec<Vec<String>>,
    /// It says what it can do.
    known: bool,
    own: bool,
    paths: BTreeMap<String, bool>,
    /// Its agents answer which paths they have.
    answers: bool,
}

impl Group {
    fn has(&self, path: &str) -> bool {
        self.paths.get(path).copied().unwrap_or(false) || (self.own && has_path(path))
    }
}

/// What was only deduced of `needs`, a path aside: a machine that does not say what it can do (an
/// older agent) is taken to have it, as before this was asked.
fn deduced(needs: &[Requirement]) -> impl Iterator<Item = String> {
    needs.iter().filter(|need| need.deduced.is_some() && need.path().is_none()).map(|need| need.tag.clone())
}

/// What a machine has of `needs`. What the job itself says, and a path, it has to have.
fn tags_of(
    needs: &[Requirement],
    labels: &[String],
    able: Option<&Capabilities>,
    names: &[&str],
    has: impl Fn(&str) -> bool,
) -> BTreeSet<String> {
    let mut tags: BTreeSet<String> = labels.iter().cloned().collect();
    tags.extend(names.iter().map(|name| format!("host:{name}")));
    match able {
        Some(able) => tags.extend(able.tags()),
        None => tags.extend(deduced(needs)),
    }
    tags.extend(needs.iter().filter(|need| need.path().is_some_and(&has)).map(|need| need.tag.clone()));
    tags
}

fn has_all(needs: &[Requirement], machine: &str, tags: BTreeSet<String>) -> bool {
    placement::lacks(needs, &Place { name: machine.to_owned(), tags, ..Place::default() }).is_none()
}

/// Whether the agent `name` has what the build of `run` needs, as it was last worked out.
pub(super) fn meets(state: &State, run: &str, name: &str, hello: &Hello) -> bool {
    let Some(placed) = state.placed.get(run) else { return true };
    let machine = machine_name(name, hello);
    let has = |path: &str| hello.paths.get(path).copied().unwrap_or(false);
    let tags = tags_of(&placed.needs, &hello.labels, hello.capabilities.as_ref(), &[machine, name], has);
    has_all(&placed.needs, machine, tags)
}

/// Whether the agent `name` may take the build of `run`: it has what it needs, and the build goes there.
pub(super) fn allows(state: &State, run: &str, name: &str, hello: &Hello) -> bool {
    let goes = state.placed.get(run).and_then(|placed| placed.only.as_ref());
    goes.is_none_or(|only| only.contains(machine_name(name, hello))) && meets(state, run, name, hello)
}

/// `path` with the home of this user in the place of `~`.
pub fn home_path(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(path),
    }
}

/// Whether this machine has `path`.
pub fn has_path(path: &str) -> bool {
    home_path(path).exists()
}

impl Ci {
    /// What the server does with where builds should go ([`Mode::Suggest`] unless said).
    pub fn set_redistribute(&self, mode: Mode) {
        *lock(&self.agents.mode) = mode;
        self.agents.state().looked = (i64::MIN, 0);
    }

    /// As [`set_redistribute`](Self::set_redistribute), kept for when the server starts again.
    pub fn keep_redistribute(&self, mode: Mode) -> Result<(), CiError> {
        self.store.set_setting(MODE_SETTING, mode.word())?;
        self.set_redistribute(mode);
        Ok(())
    }

    /// The mode somebody chose while the server ran, if any.
    pub fn kept_redistribute(&self) -> Option<Mode> {
        Mode::parse(&self.store.setting(MODE_SETTING).ok()??).ok()
    }

    /// Sends the build `number` of `job`, which waits, to `machine`, for `who`: what "Mandar para"
    /// does with a suggestion. `None` gives it back to the server to place.
    pub fn send_to(
        &self,
        job: &str,
        number: u64,
        machine: Option<&str>,
        who: &str,
    ) -> Result<PlacementView, CiError> {
        let row = model::build(&self.db(), job, number)?;
        if !self.queue()?.iter().any(|build| build.job == job && build.number == number) {
            return Err(CiError::settings("number", format!("{job} #{number} não está mais na fila")));
        }
        let mut extras = Extras::from_value(&row.extras);
        extras.asked.on = None;
        extras.asked.by = None;
        if let Some(machine) = machine {
            self.check_on(machine, &row, &extras)?;
            extras.asked.on = Some(machine.to_owned());
            extras.asked.by = Some(who.to_owned());
        }
        self.db()
            .execute(
                "UPDATE ci_builds SET extras = ?3 WHERE job = ?1 AND number = ?2",
                params![job, i64::try_from(number).unwrap_or(i64::MAX), extras.to_value().to_string()],
            )
            .map_err(db_error)?;
        {
            let mut state = self.agents.state();
            state.looked = (i64::MIN, 0);
            // Given back, it is where it was before it was sent, and no move was made.
            if let Some(placed) = state.placed.get_mut(&row.run_id)
                && machine.is_none()
            {
                placed.at = Placement::default();
            }
        }
        self.place(&self.waiting_rows(&self.runtime())?, self.store.now_ms())?;
        self.placement(job, number)
    }

    /// See [`Ci::set_redistribute`].
    pub fn redistribute(&self) -> Mode {
        *lock(&self.agents.mode)
    }

    /// How many builds the server's own executors run at once: with none it is no candidate.
    pub(crate) fn set_own_executors(&self, count: usize) {
        self.agents.executors.store(u32::try_from(count).unwrap_or(u32::MAX), Ordering::SeqCst);
    }

    /// What this server's own machine can do, once it was read.
    pub fn own_capabilities(&self) -> Option<Capabilities> {
        lock(&self.agents.able).seen.clone()
    }

    /// Reads what this machine can do again when the last time was a minute ago, on a thread.
    pub(super) fn look_at_own(self: &Arc<Self>, now: i64) {
        if self.agents.executors.load(Ordering::SeqCst) == 0 {
            return;
        }
        let (turn, last) = {
            let mut able = lock(&self.agents.able);
            if able.reading || (able.seen.is_some() && now - able.at_ms < KEEP_MS) {
                return;
            }
            able.reading = true;
            (able.turn, able.seen.clone())
        };
        let ci = self.clone();
        let started = std::thread::Builder::new().name("rpw-capacidades".to_owned()).spawn(move || {
            let folder = ci.workspaces.clone();
            let plugins: Vec<String> = ci.registry.on().iter().map(|p| p.name().to_owned()).collect();
            let seen = Capabilities::look(turn, last, &folder, env!("CARGO_PKG_VERSION"), plugins, &[]);
            *lock(&ci.agents.able) = Able { at_ms: now, reading: false, turn: turn + 1, seen: Some(seen) };
        });
        if started.is_err() {
            lock(&self.agents.able).reading = false;
        }
    }

    /// Works out where each of `waiting`, in the order of the queue, goes. It does nothing when it
    /// was done less than [`LOOK_MS`] ago and neither the queue nor the machines changed.
    pub(super) fn place(&self, waiting: &[BuildRow], now: i64) -> Result<(), CiError> {
        let mode = self.redistribute();
        let mut cache = lock(&self.agents.place);
        let cache = &mut *cache;
        let mut groups = self.groups(cache, now)?;
        let mark = mark_of(&groups, waiting);
        {
            let mut state = self.agents.state();
            state.placed.retain(|run, _| waiting.iter().any(|row| row.run_id == *run));
            if state.looked.1 == mark && now.saturating_sub(state.looked.0) < LOOK_MS {
                return Ok(());
            }
            state.looked = (now, mark);
        }
        let hooks_until = Instant::now() + HOOKS;
        let mut used: BTreeSet<String> = BTreeSet::new();
        for row in waiting {
            let extras = Extras::from_value(&row.extras);
            // A launcher brings up the agent of this one build: there is nothing to choose.
            if extras.agent.as_ref().is_some_and(|wanted| wanted.id != "label" && wanted.id != MACHINE) {
                continue;
            }
            let wants = extras.agent.as_ref().and_then(|wanted| Wants::of(&wanted.settings).ok());
            let wants = wants.unwrap_or_default();
            let kept = self.agents.state().placed.get(&row.run_id).cloned();
            let mut placed = match kept {
                Some(placed) => placed,
                None => self.kept(&row.run_id)?,
            };
            let mut notes = Vec::new();
            let mut needs = self.needs_of(row, &wants, mode);
            let paths = match mode {
                Mode::Off => Vec::new(),
                _ => self.paths_of(row, &extras, &mut placed.checkouts, &mut notes, cache, now),
            };
            let unknown = self.path_needs(&paths, &groups, &mut placed, &mut needs, &mut notes, now);
            used.extend(paths.into_iter().map(|(path, _)| path));
            let (mine, mut discarded) = with_label(row, &groups, &needs);
            let (needs, dropped) = placement::known_needs(needs, &mine);
            notes.extend(
                dropped.iter().map(|need| format!("nenhuma máquina diz ter {}: não conta", need.words())),
            );
            let history = self.history_of(&row.job, cache, now)?;
            let mut candidates: Vec<Estimate> = Vec::new();
            for place in &mine {
                match placement::estimate(&history, &needs, place, &mine, &wants) {
                    Ok(estimate) => candidates.push(estimate),
                    Err(out) => discarded.push(out),
                }
            }
            let strategy = extras.asked.placement.unwrap_or(wants.strategy);
            let mut origin = placed.home.clone();
            if origin.is_none() && placed.resumed {
                origin = placed.at.machine.clone();
            }
            if origin.is_none() && matches!(strategy, Strategy::LocalFirst | Strategy::Stay) {
                let own = groups.iter().find(|group| group.own).map(|group| group.place.name.clone());
                origin = own.filter(|own| candidates.iter().any(|c| c.machine == *own));
            }
            if let Some(script) =
                wants.decide.as_deref().filter(|_| mode != Mode::Off && !candidates.is_empty())
                && placed.answer.as_ref().is_none_or(|(at, _)| now - at >= KEEP_MS)
                && Instant::now() < hooks_until
            {
                let answer = self.ask_script(script, row, origin.as_deref(), &candidates, &placed.checkouts);
                if let Err(why) = &answer {
                    self.log
                        .write(&format!("{} #{}: o gancho decide foi ignorado: {why}", row.job, row.number));
                    notes.push(format!("o gancho decide foi ignorado: {why}"));
                }
                placed.answer = Some((now, answer.ok()));
            }
            let waits = Waits {
                origin: origin.as_deref(),
                queued_ms: u64::try_from(now - row.created_ms).unwrap_or(0),
                now_ms: now,
                asked: extras.asked.clone(),
                answer: placed.answer.as_ref().and_then(|(_, answer)| answer.as_ref()),
                resumed: placed.resumed,
            };
            let before = placed.at.clone();
            let mut view = placed.at.settle(mode, &wants, &waits, candidates, discarded, &cache.limited);
            if unknown {
                // Until it is known who has its folder, it goes nowhere: leaving a place nobody chose
                // is no move.
                placed.at = before.clone();
                (view.machine, view.suggestion) = (None, None);
            }
            view.requires = needs.clone();
            view.notes.splice(0..0, notes);
            placed.nowhere = nowhere(&view, &mine);
            placed.only = if unknown {
                view.notes.push("procurando quem tem a pasta".to_owned());
                Some(BTreeSet::new())
            } else if extras.asked.on.is_some()
                || (mode == Mode::Act && !view.candidates.is_empty())
                || (mode == Mode::Suggest && origin.is_some())
            {
                view.machine.clone().map(|machine| BTreeSet::from([machine]))
            } else {
                None
            };
            // What comes after it in the queue waits for it there.
            let goes = view.chosen().or_else(|| view.candidates.first()).cloned();
            if let Some(goes) = goes
                && let Some(group) = groups.iter_mut().find(|group| group.place.name == goes.machine)
            {
                let left_ms = goes.prep_ms + goes.steps_ms;
                group.place.waiting.push(Ahead { build: format!("{} #{}", row.job, row.number), left_ms });
            }
            let moved = before.machine != placed.at.machine;
            if moved && let (Some(from), Some(to)) = (&placed.at.moved_from, &placed.at.machine) {
                self.log
                    .write(&format!("{} #{} muda de {from} para {to} ({})", row.job, row.number, view.by));
            }
            if moved || placed.view == PlacementView::default() {
                self.keep(&row.run_id, &placed.at, &view, None)?;
            }
            placed.needs = needs;
            placed.view = view;
            self.agents.state().placed.insert(row.run_id.clone(), placed);
        }
        let mut state = self.agents.state();
        state.paths.retain(|path, _| used.contains(path));
        for seen in state.seen.values_mut() {
            seen.hello.paths.retain(|path, _| used.contains(path));
        }
        Ok(())
    }

    /// Turns the `paths` a build names into what it needs: a published checkout is brought to any
    /// machine, anything else is only where it is. `true` while the agents were not asked yet
    /// whether they have them: their next hello says.
    fn path_needs(
        &self,
        paths: &[(String, String)],
        groups: &[Group],
        placed: &mut Placed,
        needs: &mut Vec<Requirement>,
        notes: &mut Vec<String>,
        now: i64,
    ) -> bool {
        let asked_since = {
            let mut state = self.agents.state();
            paths.iter().map(|(path, _)| *state.paths.entry(path.clone()).or_insert(now)).min()
        };
        placed.home = None;
        let mut unknown = false;
        for (path, from) in paths {
            let brought = placed.checkouts.iter().any(|checkout| checkout.folder == *path);
            let having: Vec<&Group> = groups.iter().filter(|group| group.has(path)).collect();
            if let Some(first) = having.iter().find(|group| group.own).or(having.first()) {
                placed.home.get_or_insert_with(|| first.place.name.clone());
            }
            if having.is_empty() {
                // One that is brought waits for the answers too: where it is now is what a move leaves.
                let silent = groups.iter().any(|g| !g.own && g.answers && !g.paths.contains_key(path));
                unknown |= silent;
                if !silent && !brought {
                    notes.push(format!("nenhuma máquina diz ter o caminho {path} ({from})"));
                }
            } else if !brought {
                needs.push(Requirement::deduced(format!("{PATH_TAG}{path}"), from.clone()));
            }
        }
        unknown && asked_since.is_some_and(|since| now - since < PATHS_MS)
    }

    /// What was worked out for the build of `run`, taken before it is claimed: the watch forgets it
    /// as soon as it no longer waits.
    pub(super) fn placed(&self, run: &str) -> Option<Placed> {
        self.agents.state().placed.get(run).cloned()
    }

    /// Whether the server's own executors may take `row`.
    pub(super) fn own_allows(&self, row: &BuildRow) -> bool {
        let own = self.own_machine().name;
        let able = self.own_capabilities();
        let state = self.agents.state();
        let Some(placed) = state.placed.get(&row.run_id) else { return true };
        // Without executors counted (`work_once` called by hand) it is no candidate, and nothing moves.
        if self.agents.executors.load(Ordering::SeqCst) == 0 && placed.view.candidates.is_empty() {
            return true;
        }
        placed.only.as_ref().is_none_or(|only| only.contains(&own))
            && has_all(&placed.needs, &own, tags_of(&placed.needs, &[], able.as_ref(), &[&own], has_path))
    }

    /// Why no machine takes the build of `run`: `nenhuma máquina cumpre: mac sem gpu`.
    pub(super) fn why_nowhere(&self, run: &str) -> Option<String> {
        self.agents.state().placed.get(run)?.nowhere.clone()
    }

    /// Whether some machine connected can take the build of `run`.
    pub(super) fn goes_somewhere(&self, run: &str) -> bool {
        self.agents.state().placed.get(run).is_some_and(|placed| !placed.view.candidates.is_empty())
    }

    /// The build of `row` starts on `machine`: what goes with it, kept with it, and the lines its log
    /// starts with.
    pub(super) fn went(
        &self,
        row: &BuildRow,
        machine: &str,
        load: Option<&Machine>,
        placed: Option<Placed>,
    ) -> Result<Went, CiError> {
        let mut went = Went {
            machine: Some(machine.to_owned()),
            cpus: load.and_then(|load| load.cpus),
            mem_free_bytes: load.and_then(|load| load.mem_free_bytes),
            ..Went::default()
        };
        let mut began = Began { at_ms: self.store.now_ms(), ..Began::default() };
        if let Some(mut placed) = placed {
            placed.view.machine = Some(machine.to_owned());
            placed.view.started = true;
            placed.at.machine = Some(machine.to_owned());
            // Ten minutes for a job nobody knows is no forecast to be held to.
            let told = placed.view.chosen().filter(|chosen| chosen.basis != placement::Basis::Unknown);
            began.forecast_ms = told.map(|chosen| chosen.prep_ms + chosen.steps_ms);
            began.warm = placed.view.chosen().is_some_and(|chosen| chosen.warm);
            went.moved_from = placed.at.moved_from.clone();
            if placed.home.as_deref() != Some(machine) {
                went.checkouts = placed.checkouts.clone();
            }
            self.keep(&row.run_id, &placed.at, &placed.view, Some(&went))?;
            let logger = BuildLogger::new(self.store.clone(), &row.job, row.number, self.log.clone())?;
            for line in placed.view.words() {
                BuildLog::line(&logger, "", &line);
            }
        }
        self.agents.state().began.insert(row.run_id.clone(), began);
        Ok(went)
    }

    /// What went with the build of `run` when it started.
    pub(crate) fn went_of(&self, run: &str) -> Option<Went> {
        let body = self.kept_body(run).ok()??;
        serde_json::from_value(body.get("went")?.clone()).ok()
    }

    /// What `request` says about where its build runs. A machine there is not, or that can never run
    /// it, is told to whoever asked, and no build waits for it for good.
    pub(crate) fn asked_of(
        &self,
        request: &BuildRequest,
        pipeline: &Pipeline,
        extras: &Extras,
    ) -> Result<Asked, CiError> {
        let placement = match request.placement.as_deref() {
            Some(word) => Some(Strategy::parse(word)?),
            None => None,
        };
        let Some(on) = request.on.clone().filter(|on| !on.is_empty()) else {
            return Ok(Asked { placement, ..Asked::default() });
        };
        let row = BuildRow {
            job: request.job.clone(),
            number: 0,
            run_id: String::new(),
            flow: pipeline.flow.to_json(),
            cause: String::new(),
            actor: None,
            parameters: request.parameters.clone(),
            origin: None,
            created_ms: 0,
            extras: extras.to_value(),
            objective: None,
        };
        self.check_on(&on, &row, extras)?;
        Ok(Asked { on: Some(on), placement, by: None })
    }

    /// Refuses the machine `on` for the build `row` when it is not there or can never run it.
    fn check_on(&self, on: &str, row: &BuildRow, extras: &Extras) -> Result<(), CiError> {
        if let Some(agent) = extras.agent.as_ref().filter(|a| a.id != "label" && a.id != MACHINE) {
            let why = format!("o job sobe o próprio agente ({}): não dá para escolher a máquina", agent.id);
            return Err(CiError::settings("on", why));
        }
        let groups = self.groups(&mut lock(&self.agents.place), self.store.now_ms())?;
        let names: Vec<&str> = groups.iter().map(|group| group.place.name.as_str()).collect();
        if !names.contains(&on) {
            let there = if names.is_empty() { "nenhuma no ar".to_owned() } else { names.join(", ") };
            return Err(CiError::settings("on", format!("não há máquina {on} agora: {there}")));
        }
        let wants = extras.agent.as_ref().and_then(|wanted| Wants::of(&wanted.settings).ok());
        // Asked by name, it is checked even where nothing is redistributed.
        let needs = self.needs_of(row, &wants.unwrap_or_default(), Mode::Suggest);
        let (mine, discarded) = with_label(row, &groups, &needs);
        let (needs, _) = placement::known_needs(needs, &mine);
        let why = match mine.iter().find(|place| place.name == on) {
            Some(place) => placement::lacks(&needs, place),
            None => discarded.into_iter().find(|out| out.machine == on).map(|out| out.why),
        };
        match why {
            Some(why) => Err(CiError::settings("on", format!("{on} não roda este job: {why}"))),
            None => Ok(()),
        }
    }

    /// The jobs that run on one machine only, by machine, as their last build asks: what waits when that
    /// machine stops.
    pub(crate) fn jobs_of_one_machine(&self) -> Result<BTreeMap<String, Vec<String>>, CiError> {
        let groups = self.groups(&mut lock(&self.agents.place), self.store.now_ms())?;
        let mut only: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for job in self.jobs()? {
            let Some(row) = model::builds_of(&self.db(), &job.name)?.into_iter().next() else { continue };
            let wants = Extras::from_value(&row.extras).agent;
            if wants.as_ref().is_some_and(|wanted| wanted.id != "label" && wanted.id != MACHINE) {
                continue;
            }
            let wants = wants.and_then(|wanted| Wants::of(&wanted.settings).ok()).unwrap_or_default();
            let needs = self.needs_of(&row, &wants, Mode::Suggest);
            let (mine, _) = with_label(&row, &groups, &needs);
            let (needs, _) = placement::known_needs(needs, &mine);
            let mut can = mine.iter().filter(|place| placement::lacks(&needs, place).is_none());
            if let (Some(one), None) = (can.next(), can.next()) {
                only.entry(one.name.clone()).or_default().push(job.name);
            }
        }
        Ok(only)
    }

    /// Where the build `number` of `job` goes, or went, and why.
    pub fn placement(&self, job: &str, number: u64) -> Result<PlacementView, CiError> {
        let row = model::build(&self.db(), job, number)?;
        match self.placed(&row.run_id) {
            Some(placed) => Ok(placed.view),
            None => self.kept(&row.run_id).map(|placed| placed.view),
        }
    }

    fn keep(
        &self,
        run: &str,
        at: &Placement,
        view: &PlacementView,
        went: Option<&Went>,
    ) -> Result<(), CiError> {
        let body = json!({ "at": at, "view": view, "went": went }).to_string();
        self.db()
            .execute(
                "INSERT INTO ci_placement (run_id, body) VALUES (?1, ?2)
                 ON CONFLICT (run_id) DO UPDATE SET body = excluded.body",
                params![run, body],
            )
            .map_err(db_error)?;
        Ok(())
    }

    fn kept_body(&self, run: &str) -> Result<Option<Value>, CiError> {
        let body: Option<String> = self
            .db()
            .query_row("SELECT body FROM ci_placement WHERE run_id = ?1", params![run], |r| r.get(0))
            .optional()
            .map_err(db_error)?;
        Ok(body.and_then(|body| serde_json::from_str(&body).ok()))
    }

    fn kept(&self, run: &str) -> Result<Placed, CiError> {
        let Some(body) = self.kept_body(run)? else { return Ok(Placed::default()) };
        let at: Placement = serde_json::from_value(body["at"].clone()).unwrap_or_default();
        let view: PlacementView = serde_json::from_value(body["view"].clone()).unwrap_or_default();
        Ok(Placed { resumed: view.started, at, view, ..Placed::default() })
    }

    /// What `row` needs of a machine: what its job says, else what its steps show.
    fn needs_of(&self, row: &BuildRow, wants: &Wants, mode: Mode) -> Vec<Requirement> {
        if wants.requires.is_none() && mode == Mode::Off {
            return Vec::new();
        }
        match FlowDefinition::from_json(&row.flow) {
            Ok(flow) => self.needs_of_flow(&flow, wants),
            Err(_) => Vec::new(),
        }
    }

    /// What a build of `pipeline` needs of a machine, as `rpw validar` says it: what it declares, else what
    /// its steps show.
    pub fn needs_of_pipeline(&self, pipeline: &Pipeline) -> Result<Vec<Requirement>, CiError> {
        let wants = pipeline.agent.as_ref().map(|wanted| Wants::of(&wanted.settings)).transpose()?;
        Ok(self.needs_of_flow(&pipeline.flow, &wants.unwrap_or_default()))
    }

    fn needs_of_flow(&self, flow: &FlowDefinition, wants: &Wants) -> Vec<Requirement> {
        if let Some(said) = &wants.requires {
            return said.iter().map(|tag| Requirement::said(tag)).collect();
        }
        let owners = self.registry.step_owners();
        placement::deduce(flow.nodes.iter().filter_map(|node| {
            if by_machine(node) {
                return None;
            }
            let owner = owners.get(&node.kind).map(String::as_str);
            let plugin = owner.or_else(|| node.parameters.get(PLUGIN_KEY).and_then(Value::as_str))?;
            Some(Step { plugin, parameters: &node.parameters })
        }))
    }

    /// The paths of a machine that `row` names, each with where it is said: its parameters and the
    /// files of its `lock`s. A `checkout` that another machine can bring goes to `checkouts`.
    fn paths_of(
        &self,
        row: &BuildRow,
        extras: &Extras,
        checkouts: &mut Vec<Checkout>,
        notes: &mut Vec<String>,
        cache: &mut Cache,
        now: i64,
    ) -> Vec<(String, String)> {
        checkouts.clear();
        let mut paths = Vec::new();
        for (name, value) in &row.parameters {
            let Some(path) = value.as_str().filter(|text| placement::is_local_path(text)) else { continue };
            paths.push((path.to_owned(), name.clone()));
            if !extras.checkouts.contains(name) {
                notes.push(format!(
                    "{name} é um caminho, e não do tipo checkout: o build fica na máquina dele"
                ));
                continue;
            }
            let key = home_path(path).display().to_string();
            let looked = match cache.checkouts.get(&key) {
                Some((at, looked)) if now - at < KEEP_MS => looked.clone(),
                _ => {
                    let looked = checkout::look(name, &key);
                    cache.checkouts.insert(key, (now, looked.clone()));
                    looked
                }
            };
            match looked {
                Ok(found) => {
                    checkouts.push(Checkout { folder: path.to_owned(), parameter: name.clone(), ..found });
                }
                Err(why) => notes.push(format!("{name}: {why}: o build fica na máquina da pasta")),
            }
        }
        let Ok(flow) = FlowDefinition::from_json(&row.flow) else { return paths };
        for node in &flow.nodes {
            if by_machine(node) || node.parameters.get(PLUGIN_KEY).and_then(Value::as_str) != Some("lock") {
                continue;
            }
            let path = node.parameters.get("path").and_then(Value::as_str);
            let Some(path) = path.filter(|path| placement::is_local_path(path)) else { continue };
            if let Some(folder) = Path::new(path).parent() {
                let path = if has_path(path) { path.to_owned() } else { folder.display().to_string() };
                paths.push((path, "um passo lock".to_owned()));
            }
        }
        paths
    }

    /// What the last builds of `job` took, and on which machine.
    fn history_of(&self, job: &str, cache: &mut Cache, now: i64) -> Result<History, CiError> {
        if let Some((at, history)) = cache.histories.get(job)
            && now - at < KEEP_MS
        {
            return Ok(history.clone());
        }
        let history = {
            let db = self.db();
            let mut query = db
                .prepare(
                    "SELECT machine, passed, steps_ms, prep_ms, warm, rss_peak, cpu_pct, disk_bytes
                     FROM ci_past_runs WHERE job = ?1 ORDER BY at_ms DESC LIMIT ?2",
                )
                .map_err(db_error)?;
            let size = |n: i64| u64::try_from(n).unwrap_or(0);
            let runs = query
                .query_map(params![job, LOOKED_RUNS], |r| {
                    Ok(PastRun {
                        machine: r.get(0)?,
                        passed: r.get(1)?,
                        steps_ms: size(r.get(2)?),
                        prep_ms: size(r.get(3)?),
                        warm: r.get(4)?,
                        rss_peak: r.get::<_, Option<i64>>(5)?.map(size),
                        cpu_pct: r.get(6)?,
                        disk_bytes: r.get::<_, Option<i64>>(7)?.map(size),
                    })
                })
                .map_err(db_error)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(db_error)?;
            let mean: Option<f64> = db
                .query_row(
                    "SELECT SUM(seconds) * 1000.0 / NULLIF(SUM(builds), 0) FROM ci_build_totals WHERE job = ?1",
                    params![job],
                    |r| r.get(0),
                )
                .map_err(db_error)?;
            // A build of hundreds of years is the most an `as` would give.
            History { runs, mean_ms: mean.filter(|ms| *ms > 0.0).map(|ms| ms as u64) }
        };
        cache.histories.insert(job.to_owned(), (now, history.clone()));
        Ok(history)
    }

    /// How far off the forecasts of the machines were, on average: 0.3 is 30%.
    pub fn mean_forecast_error(&self) -> Result<Option<f64>, CiError> {
        let errors = self.forecast_errors()?;
        Ok((!errors.is_empty()).then(|| errors.values().sum::<f64>() / errors.len() as f64))
    }

    /// How far off the forecasts of each machine were, in its last fifty builds.
    pub fn forecast_errors(&self) -> Result<BTreeMap<String, f64>, CiError> {
        let mut past: BTreeMap<String, Vec<(u64, u64)>> = BTreeMap::new();
        {
            let db = self.db();
            let mut query = db
                .prepare(
                    "SELECT machine, forecast_ms, prep_ms + steps_ms FROM ci_past_runs
                     WHERE forecast_ms IS NOT NULL AND passed ORDER BY at_ms DESC LIMIT 1000",
                )
                .map_err(db_error)?;
            let rows = query
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))
                .map_err(db_error)?;
            for row in rows {
                let (machine, forecast, real) = row.map_err(db_error)?;
                let of = past.entry(machine).or_default();
                if of.len() < 50 {
                    of.push((u64::try_from(forecast).unwrap_or(0), u64::try_from(real).unwrap_or(0)));
                }
            }
        }
        past.retain(|_, runs| runs.len() >= LEAST_ESTIMATES);
        Ok(past
            .into_iter()
            .filter_map(|(machine, runs)| Some((machine, placement::mean_error(&runs)?)))
            .collect())
    }

    /// The machines, the server's own first, with what runs on each.
    fn groups(&self, cache: &mut Cache, now: i64) -> Result<Vec<Group>, CiError> {
        if cache.errors.as_ref().is_none_or(|(at, _)| now - at >= KEEP_MS) {
            let errors = self.forecast_errors()?;
            let limited: BTreeSet<String> = errors
                .iter()
                .filter(|(_, error)| **error > MOST_ERROR)
                .map(|(machine, _)| machine.clone())
                .collect();
            for machine in limited.difference(&cache.limited) {
                let off = placement::error_words(errors[machine]);
                self.log.write(&format!(
                    "a previsão de {machine} tem errado {off}: a redistribuição para lá volta a só sugerir"
                ));
            }
            cache.limited = limited;
            cache.errors = Some((now, errors));
        }
        let errors = cache.errors.as_ref().map(|(_, errors)| errors.clone()).unwrap_or_default();
        let mut groups: Vec<Group> = Vec::new();
        let mut runs: Vec<(usize, String)> = Vec::new();
        let executors = self.agents.executors.load(Ordering::SeqCst);
        if executors > 0 {
            let own = self.own_machine();
            let able = self.own_capabilities();
            runs.extend(self.local_runs().into_iter().map(|run| (0, run)));
            let place = Place {
                tags: tags_of(&[], &[], able.as_ref(), &[&own.name], |_| false),
                name: own.name,
                executors,
                machine: Some(own.machine),
                speed: able.as_ref().and_then(|able| able.speed),
                disk_free: able.as_ref().and_then(|able| able.disk_free_bytes),
                warm: able.as_ref().is_some_and(|able| able.is_warm(now)),
                ..Place::default()
            };
            groups.push(Group {
                place,
                labels: Vec::new(),
                known: able.is_some(),
                own: true,
                paths: BTreeMap::new(),
                answers: false,
            });
        }
        {
            let state = self.agents.state();
            for (name, seen) in &state.seen {
                let hello = &seen.hello;
                // Gone, going, or the agent of one build.
                if now - seen.at_ms > CONNECTED_MS
                    || state.leaving.contains(name)
                    || hello.labels.iter().any(|label| label.starts_with("build:"))
                {
                    continue;
                }
                let machine = machine_name(name, hello);
                // The server's machine may have agents too: it is one machine.
                let at = match groups.iter().position(|group| group.place.name == machine) {
                    Some(at) => at,
                    None => {
                        groups.push(Group {
                            place: Place { name: machine.to_owned(), busy: true, ..Place::default() },
                            labels: Vec::new(),
                            known: false,
                            own: false,
                            paths: BTreeMap::new(),
                            answers: false,
                        });
                        groups.len() - 1
                    }
                };
                let group = &mut groups[at];
                let able = hello.capabilities.as_ref();
                group.place.executors += hello.executors;
                group.place.tags.extend(tags_of(&[], &hello.labels, able, &[machine, name], |_| false));
                group.place.busy &= hello.busy_reason.is_some();
                group.place.machine = hello.machine.or(group.place.machine);
                let disk_min = hello.limits["disco_minimo_bytes"].as_u64().unwrap_or(0);
                group.place.disk_min = group.place.disk_min.max(disk_min);
                if let Some(able) = able {
                    group.place.speed = able.speed.or(group.place.speed);
                    group.place.disk_free = able.disk_free_bytes.or(group.place.disk_free);
                    group.place.warm |= able.is_warm(now);
                    group.known = true;
                    group.answers = true;
                }
                group.labels.push(hello.labels.clone());
                group.paths.extend(hello.paths.clone());
                let held: BTreeSet<&String> = seen.assigned.iter().chain(&hello.running).collect();
                runs.extend(held.into_iter().map(|run| (at, run.clone())));
            }
        }
        for group in &mut groups {
            let state = self.agents.state();
            let held = state.held(&group.place.name, now);
            group.place.barred = held.map(|pause| format!("{STOPPED}{}", pause.words(now)));
            drop(state);
            group.place.off_by = errors.get(&group.place.name).copied().filter(|error| *error > MOST_ERROR);
        }
        for (at, run) in runs {
            if let Some(ahead) = self.ahead_of(&run, cache, now)? {
                groups[at].place.running.push(ahead);
            }
        }
        Ok(groups)
    }

    /// The build of `run`, which runs, and how long it still takes: never less than a tenth of it.
    fn ahead_of(&self, run: &str, cache: &mut Cache, now: i64) -> Result<Option<Ahead>, CiError> {
        let Some(row) = model::build_by_run(&self.db(), run)? else { return Ok(None) };
        let began = self.agents.state().began.get(run).cloned();
        let whole = match began.as_ref().and_then(|began| began.forecast_ms) {
            Some(ms) => ms,
            None => self.history_of(&row.job, cache, now)?.mean_ms.unwrap_or(UNKNOWN_MS),
        };
        let gone = u64::try_from(now - began.map_or(row.created_ms, |began| began.at_ms)).unwrap_or(0);
        Ok(Some(Ahead {
            build: format!("{} #{}", row.job, row.number),
            left_ms: whole.saturating_sub(gone).max(whole / 10),
        }))
    }

    /// The build of `run` ended: what it took goes to the past of its job.
    pub(crate) fn note_past(&self, run: &str, passed: bool, disk_bytes: Option<u64>) -> Result<(), CiError> {
        let Some(began) = self.agents.state().began.remove(run) else { return Ok(()) };
        let now = self.store.now_ms();
        let steps = self.runtime().step_times(run).map_err(crate::runtime_error)?;
        let steps_at = steps.iter().map(|(_, from, _)| *from).min().unwrap_or(began.at_ms).max(began.at_ms);
        let job = {
            let db = self.db();
            let Some(row) = model::build_by_run(&db, run)? else { return Ok(()) };
            let machine: Option<String> = db
                .query_row("SELECT host FROM ci_build_machines WHERE run_id = ?1", params![run], |r| r.get(0))
                .optional()
                .map_err(db_error)?;
            let Some(machine) = machine else { return Ok(()) };
            let number = i64::try_from(row.number).unwrap_or(i64::MAX);
            let (rss, cpu): (Option<i64>, Option<f64>) = db
                .query_row(
                    "SELECT MAX(rss_bytes), AVG(cpu_pct) FROM ci_usage WHERE job = ?1 AND number = ?2",
                    params![row.job, number],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(db_error)?;
            let size = |n: Option<u64>| n.and_then(|n| i64::try_from(n).ok());
            db.execute(
                "INSERT OR REPLACE INTO ci_past_runs (run_id, job, machine, passed, wait_ms, prep_ms, steps_ms,
                     warm, rss_peak, cpu_pct, disk_bytes, forecast_ms, at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    run,
                    row.job,
                    machine,
                    passed,
                    (began.at_ms - row.created_ms).max(0),
                    steps_at - began.at_ms,
                    (now - steps_at).max(0),
                    began.warm,
                    rss,
                    cpu,
                    size(disk_bytes),
                    size(began.forecast_ms),
                    now,
                ],
            )
            .map_err(db_error)?;
            db.execute(
                "DELETE FROM ci_past_runs WHERE job = ?1 AND run_id NOT IN
                     (SELECT run_id FROM ci_past_runs WHERE job = ?1 ORDER BY at_ms DESC LIMIT ?2)",
                params![row.job, KEPT_RUNS],
            )
            .map_err(db_error)?;
            row.job
        };
        lock(&self.agents.place).histories.remove(&job);
        Ok(())
    }

    /// Asks the job's `decide` script, with no network and a clean environment.
    fn ask_script(
        &self,
        script: &str,
        row: &BuildRow,
        home: Option<&str>,
        candidates: &[Estimate],
        checkouts: &[Checkout],
    ) -> Result<Answer, String> {
        if self.agents.executors.load(Ordering::SeqCst) == 0 {
            return Err("este servidor não roda builds".to_owned());
        }
        let spec = if cfg!(target_os = "macos") {
            Spec::new("sandbox-exec").args([
                "-p",
                "(version 1)(allow default)(deny network*)",
                "sh",
                "-c",
                script,
            ])
        } else if cfg!(target_os = "linux") {
            Spec::new("unshare").args(["-rn", "sh", "-c", script])
        } else {
            return Err("a rede não pode ser cortada neste sistema".to_owned());
        };
        let here = checkouts.first().map(|checkout| home_path(&checkout.folder)).filter(|at| at.is_dir());
        let folder = here.unwrap_or_else(|| {
            let empty = self.workspaces.join(".decide");
            let _ = std::fs::create_dir_all(&empty);
            empty
        });
        let running =
            spec.dir(folder).stdin().timeout(HOOK).stop_leftovers().spawn().map_err(|e| e.to_string())?;
        let control = running.control();
        let asked =
            json!({ "job": row.job, "number": row.number, "machine": home, "candidates": candidates });
        control.send(&asked.to_string());
        control.close();
        let output = running.wait();
        match output.end {
            End::TimedOut => return Err("passou de 2 s".to_owned()),
            end if !end.success() => {
                return Err(output.stderr.last().cloned().unwrap_or_else(|| format!("{end:?}")));
            }
            _ => {}
        }
        serde_json::from_str(&output.stdout.join("\n")).map_err(|e| format!("a resposta não serve: {e}"))
    }
}

/// The machines that may take `row` by its label, with what each has of `needs`, and the others.
fn with_label(row: &BuildRow, groups: &[Group], needs: &[Requirement]) -> (Vec<Place>, Vec<Discarded>) {
    let (mut mine, mut out) = (Vec::new(), Vec::new());
    for group in groups {
        if !((group.own && !needs_agent(row)) || group.labels.iter().any(|labels| may_take(row, labels))) {
            let why = format!("sem o rótulo {}", wanted_label(row).unwrap_or_default());
            out.push(Discarded { machine: group.place.name.clone(), why, never: true });
            continue;
        }
        let mut place = group.place.clone();
        if !group.known {
            place.tags.extend(deduced(needs));
        }
        let has = needs.iter().filter(|need| need.path().is_some_and(|path| group.has(path)));
        place.tags.extend(has.map(|need| need.tag.clone()));
        mine.push(place);
    }
    (mine, out)
}

/// Why none of the machines that may take it can: all of them for good, or only now.
fn nowhere(view: &PlacementView, mine: &[Place]) -> Option<String> {
    if !view.candidates.is_empty() || mine.is_empty() {
        return None;
    }
    let out: Vec<&Discarded> =
        view.discarded.iter().filter(|out| mine.iter().any(|place| place.name == out.machine)).collect();
    if out.iter().all(|out| out.why.starts_with(STOPPED)) {
        return Some(stopped(out.iter().map(|out| (&out.machine, &out.why))));
    }
    let whys: Vec<String> = out.iter().map(|out| format!("{} {}", out.machine, out.why)).collect();
    let verb = if out.iter().all(|out| out.never) { "cumpre" } else { "serve agora" };
    Some(format!("nenhuma máquina {verb}: {}", whys.join(", ")))
}

/// How what is said of a machine somebody stopped starts: `está pausada até 15:30 (alex)`.
const STOPPED: &str = "está ";

/// `a máquina casa está pausada até 15:30 (alex), a máquina mesa está desligada (ana)`.
pub(super) fn stopped<'s>(machines: impl Iterator<Item = (&'s String, &'s String)>) -> String {
    let each: Vec<String> = machines.map(|(machine, why)| format!("a máquina {machine} {why}")).collect();
    each.join(", ")
}

/// What a look at the queue depends on, so one is not made again for nothing.
fn mark_of(groups: &[Group], waiting: &[BuildRow]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for group in groups {
        let place = &group.place;
        (&place.name, &place.tags, place.executors, place.running.len()).hash(&mut hasher);
        (place.busy, &place.barred, group.known, &group.paths, &group.labels).hash(&mut hasher);
    }
    for row in waiting {
        row.run_id.hash(&mut hasher);
    }
    hasher.finish()
}

/// Whether `node` runs or not by what its machine is: then it asks nothing of the machine, which goes
/// past it.
fn by_machine(node: &NodeDef) -> bool {
    node.parameters.get(BY_MACHINE_KEY).and_then(Value::as_bool).unwrap_or_default()
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// What `script` answers for a build asked on `mesa` that `casa` can run too.
    fn asked(script: &str) -> Result<Answer, String> {
        let ci = Ci::in_memory().unwrap();
        ci.set_own_executors(1);
        let row = BuildRow {
            job: "apps/site".to_owned(),
            number: 7,
            run_id: "r".to_owned(),
            flow: String::new(),
            cause: String::new(),
            actor: None,
            parameters: serde_json::Map::new(),
            origin: None,
            created_ms: 0,
            extras: Value::Null,
            objective: None,
        };
        let estimate = |name: &str| Estimate {
            machine: name.to_owned(),
            end_ms: 60_000,
            low_ms: 60_000,
            high_ms: 60_000,
            wait_ms: 0,
            prep_ms: 0,
            steps_ms: 60_000,
            waits_for: None,
            basis: placement::Basis::Unknown,
            load: String::new(),
            load_per_cpu: None,
            mem_free_bytes: None,
            warm: false,
            preferred: false,
            avoided: false,
        };
        ci.ask_script(script, &row, Some("mesa"), &[estimate("casa"), estimate("mesa")], &[])
    }

    #[test]
    fn the_script_of_a_job_reads_the_machines_and_answers_one() {
        let answer =
            asked(r#"grep -q '"machine":"casa"' && printf '{"machine": "casa"}' || printf '{"stay": true}'"#);
        assert_eq!(answer, Ok(Answer::Machine { machine: "casa".to_owned() }));
        assert_eq!(
            asked(r#"printf '{"veto": ["mesa"]}'"#),
            Ok(Answer::Veto { veto: vec!["mesa".to_owned()] })
        );
    }

    #[test]
    fn a_script_that_is_late_breaks_or_says_nonsense_is_told_apart() {
        assert_eq!(asked("sleep 20"), Err("passou de 2 s".to_owned()));
        assert_eq!(asked("echo quebrou >&2; exit 3"), Err("quebrou".to_owned()));
        assert!(asked("echo casa").unwrap_err().starts_with("a resposta não serve"));
    }

    #[test]
    fn the_script_has_no_network() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let script = format!(
            "if curl -s -m 1 telnet://127.0.0.1:{port} </dev/null; [ $? -eq 7 ]; then printf '{{\"stay\": true}}'; else exit 1; fi"
        );
        if ravenrs_process::resolve("curl").is_some() {
            assert_eq!(asked(&script), Ok(Answer::Stay { stay: true }));
        }
    }
}
