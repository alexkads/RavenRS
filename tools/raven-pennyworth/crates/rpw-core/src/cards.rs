//! The machines as cards, for people (#1217): what each one does now, how much more it takes, when a
//! stopped one comes back, and what can be done with it.
//!
//! # Its role
//!
//! [`Ci::machines`] says the machines to programs. This says them as the page "Máquinas" of the plugin
//! `fleet` shows them: a [`Deck`], whose sentences are made here, where the clock and the queue are, so
//! every screen says the same. The page is the plugin's and goes away with it; this route only reads.
//!
//! # How it works
//!
//! [`Ci::machine_cards`] takes the machines as they are, and for each adds the last line of the log of
//! what runs there, the build that ended there last, who waits for it, its next pause (told by the plugin
//! `fleet`, whose route it asks) and how its day went ([`Day`]). The actions are there only for an
//! administrator, and their routes check that again.

use std::collections::BTreeMap;

use rpw_plugin_api::screen::{
    Action, Card, Deck, Field, FieldKind, Filter, Line, Mark, Meter, Question, Tone, Trend,
};
use rpw_plugin_api::{CiError, HttpRequest};
use rusqlite::{OptionalExtension, params};

use crate::Ci;
use crate::agents::{MachineState, clock, start_of_day};
use crate::capabilities::Capabilities;
use crate::fleet::{FleetMachine, MachineKind, WaitingBuild, span};

/// Where the plugin `fleet` says the pauses that come.
const SCHEDULE: &str = "/api/ci/fleet/schedule";
/// How long a line of a log goes on a card.
const LOG: usize = 120;

/// What ran on a machine since its day began.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Day {
    passed: u32,
    failed: u32,
    busy_ms: i64,
}

/// A build that ended.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Ended {
    job: String,
    number: Option<u64>,
    passed: bool,
    took_ms: i64,
    at_ms: i64,
}

/// The next pause of a machine, as the plugin `fleet` says it.
#[derive(Clone, Debug, serde::Deserialize)]
struct Next {
    machine: String,
    from_ms: i64,
    until_ms: i64,
    reason: String,
}

fn db_error(e: rusqlite::Error) -> CiError {
    CiError::failed(e.to_string())
}

/// `0,92`, `4,6`.
fn number(value: f64) -> String {
    let text = if value < 1.0 { format!("{value:.2}") } else { format!("{value:.1}") };
    text.replace('.', ",")
}

fn gigas(bytes: u64) -> String {
    let gigas = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if gigas < 100.0 { format!("{gigas:.1}").replace('.', ",") } else { format!("{gigas:.0}") }
}

/// `5 h 10`, `37 min`.
fn hours(ms: i64) -> String {
    let minutes = ms.max(0) / 60_000;
    if minutes < 60 { format!("{minutes} min") } else { format!("{} h {:02}", minutes / 60, minutes % 60) }
}

fn ms(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

fn part_tone(part: f64) -> Tone {
    if part >= 0.85 { Tone::Warning } else { Tone::Neutral }
}

/// Which filter a machine is in, and its mark.
fn mark_of(machine: &FleetMachine) -> (&'static str, Mark) {
    let mark = |text: String, tone, icon: Option<&str>| Mark { text, tone, icon: icon.map(str::to_owned) };
    let running = machine.builds.len();
    match machine.state {
        MachineState::Paused => ("paused", mark("Pausada".into(), Tone::Warning, Some("pause"))),
        MachineState::Off => ("paused", mark("Desligada".into(), Tone::Neutral, Some("power"))),
        MachineState::Maintenance => ("paused", mark("Em manutenção".into(), Tone::Warning, Some("pause"))),
        MachineState::Active if !machine.online => {
            ("away", mark("Fora do ar".into(), Tone::Danger, Some("wifi-off")))
        }
        MachineState::Active if running > 0 => {
            ("busy", mark(format!("Ocupada · {running} de {}", machine.executors), Tone::Accent, None))
        }
        MachineState::Active if machine.idle => {
            let free = if machine.free == 1 { "1 livre".into() } else { format!("{} livres", machine.free) };
            ("idle", mark(format!("À toa · {free}"), Tone::Success, None))
        }
        MachineState::Active => ("busy", mark("Sem folga".into(), Tone::Warning, None)),
    }
}

/// How many machines of each filter, in a sentence.
fn summary(cards: &[Card]) -> String {
    let count = |group: &str| cards.iter().filter(|card| card.group == group).count();
    let some = |n: usize, one: &str, many: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {many}")),
    };
    let mut parts = vec![some(cards.len(), "máquina", "máquinas").unwrap_or_default()];
    parts.extend(some(count("busy"), "ocupada", "ocupadas"));
    parts.extend(some(count("paused"), "parada por alguém", "paradas por alguém"));
    let mut text = format!("{}.", parts.join(", "));
    match count("away") {
        0 => {}
        1 => text.push_str(" Uma está fora do ar."),
        n => text.push_str(&format!(" {n} estão fora do ar.")),
    }
    text
}

/// The actions of a machine, as `machine` is, for an administrator. `only` are the jobs no other machine
/// takes.
fn actions(machine: &FleetMachine, only: &[String]) -> Vec<Action> {
    let name = machine.name.as_str();
    let route = |what: &str| format!("/api/ci/agents/{name}/{what}");
    let until = || {
        Field::new("until", "Por quanto tempo", FieldKind::Until { minutes: vec![15, 30, 60, 120] })
            .hint("O limite é de 7 dias; para mais do que isso, use Desligar.")
    };
    let reason = || {
        Field::new("reason", "Motivo", FieldKind::Text)
            .hint("Aparece na fila de quem espera por ela e na auditoria.")
    };
    let running = machine.builds.iter().map(|build| format!("{} #{}", build.job, build.number));
    let running: Vec<String> = running.collect();
    let cancel = |verb: &str| {
        let button = match running.len() {
            1 => format!("{verb} e cancelar 1 build"),
            n => format!("{verb} e cancelar {n} builds"),
        };
        Field::new(
            "cancel_running",
            "Cancelar também o que está rodando",
            FieldKind::Flag { button: Some(button) },
        )
        .hint(format!(
            "{}. Sem marcar, termina antes; marcado, volta para a fila e vai para outra máquina.",
            running.join(", ")
        ))
    };
    let with_cancel = |action: Action, verb: &str| {
        if running.is_empty() { action } else { action.field(cancel(verb)) }
    };
    let resume = || Action::new("Retomar", route("resume")).icon("play").done(format!("{name} retomada."));
    let pause = with_cancel(
        Action::new("Pausar…", route("pause"))
            .icon("timer")
            .ask(Question {
                title: format!("Pausar a máquina {name}"),
                text: "Ela para de pegar builds novos e volta sozinha na hora marcada.".to_owned(),
                button: "Pausar até {until}".to_owned(),
                ..Question::default()
            })
            .field(until())
            .field(reason())
            .undo(resume()),
        "Pausar",
    );
    if machine.state != MachineState::Active {
        let back = if machine.state == MachineState::Off { "Ligar de novo" } else { "Retomar agora" };
        let mut all = vec![Action { label: back.to_owned(), ..resume() }];
        if machine.state != MachineState::Off {
            all.push(Action { label: "Mudar o prazo…".to_owned(), ..pause });
        }
        return all;
    }
    let warning = (!only.is_empty()).then(|| {
        let jobs = if only.len() == 1 { "1 job pede".into() } else { format!("{} jobs pedem", only.len()) };
        format!("Nenhuma outra máquina roda o que {jobs}: {}. Vai esperar.", only.join(", "))
    });
    vec![
        Action::new("Pausar 30 min", route("pause"))
            .icon("pause")
            .with("minutes", 30)
            .done(format!("{name} pausada por 30 min."))
            .undo(resume()),
        pause,
        with_cancel(
            Action::new("Entrar em manutenção…", route("maintenance"))
                .icon("sliders-horizontal")
                .ask(Question {
                    title: format!("Pôr a máquina {name} em manutenção"),
                    text:
                        "Ela para de pegar builds novos e continua conectada. Pode reiniciar: a queda dela \
                           não vira falha de um build novo."
                            .to_owned(),
                    button: "Manutenção até {until}".to_owned(),
                    ..Question::default()
                })
                .field(until())
                .field(reason())
                .undo(resume()),
            "Parar",
        ),
        with_cancel(
            Action::new("Desligar…", route("off"))
                .icon("power")
                .ask(Question {
                    title: format!("Desligar a máquina {name} do servidor?"),
                    text:
                        "Ela deixa de receber builds até alguém ligar de novo. O computador continua ligado."
                            .to_owned(),
                    button: "Desligar".to_owned(),
                    danger: true,
                    warning,
                })
                .field(reason()),
            "Desligar",
        ),
    ]
}

/// The numbers of a machine: its CPU, memory, disk and load.
fn meters(machine: &FleetMachine, able: Option<&Capabilities>) -> Vec<Meter> {
    let mut meters = Vec::new();
    if let Some(free) = machine.load.cpu_free_pct {
        let part = ((100.0 - free) / 100.0).clamp(0.0, 1.0);
        let value = format!("{:.0}%", part * 100.0);
        meters.push(Meter { label: "CPU".into(), value, part: Some(part), tone: part_tone(part) });
    }
    if let (Some(free), Some(total)) = (machine.load.mem_free_bytes, machine.load.mem_total_bytes)
        && total > 0
    {
        let used = total.saturating_sub(free);
        let part = used as f64 / total as f64;
        let value = format!("{} de {} GB", gigas(used), gigas(total));
        meters.push(Meter { label: "Memória".into(), value, part: Some(part), tone: part_tone(part) });
    }
    if let Some(free) = able.and_then(|able| able.disk_free_bytes) {
        let tone = if free < 10 * 1024 * 1024 * 1024 { Tone::Warning } else { Tone::Neutral };
        meters.push(Meter {
            label: "Disco".into(),
            value: format!("{} GB livres", gigas(free)),
            part: None,
            tone,
        });
    }
    if let Some(load) = machine.load_per_cpu {
        let tone = if load > 1.0 { Tone::Danger } else { part_tone(load) };
        meters.push(Meter {
            label: "Carga por CPU".into(),
            value: number(load),
            part: Some(load.min(1.0)),
            tone,
        });
    }
    meters
}

impl Ci {
    /// The machines as the page "Máquinas" shows them, with what can be done when `admin`.
    pub fn machine_cards(&self, executors: usize, version: &str, admin: bool) -> Result<Deck, CiError> {
        let fleet = self.fleet(executors, version)?;
        let now = self.store.now_ms();
        let next = self.next_pauses();
        let mut able: BTreeMap<String, Capabilities> = BTreeMap::new();
        for agent in self.agents()? {
            if let Some(known) = agent.hello.as_ref().and_then(|hello| hello.capabilities.clone()) {
                able.insert(agent.machine_name().to_owned(), known);
            }
        }
        let only = if admin { self.jobs_of_one_machine()? } else { BTreeMap::new() };
        let mut cards = Vec::new();
        for machine in &fleet.machines {
            // The server's own machine is one of the fleet only when builds run on it.
            if machine.kind == MachineKind::Server && executors == 0 && machine.agents.is_empty() {
                continue;
            }
            let own = if machine.kind == MachineKind::Server { self.own_capabilities() } else { None };
            let able = own.as_ref().or_else(|| able.get(&machine.name));
            let only = only.get(&machine.name).map(Vec::as_slice).unwrap_or_default();
            cards.push(self.card_of(machine, able, &fleet.queue, &next, admin.then_some(only), now)?);
        }
        cards.sort_by(|a, b| a.name.cmp(&b.name));
        let filter = |key: &str, label: &str| Filter { key: key.into(), label: label.into() };
        Ok(Deck {
            summary: Some(summary(&cards)),
            filters: vec![
                filter("busy", "Ocupadas"),
                filter("idle", "À toa"),
                filter("paused", "Paradas"),
                filter("away", "Fora do ar"),
            ],
            empty: cards.is_empty().then(|| {
                (
                    "Nenhuma máquina roda builds".to_owned(),
                    "Este servidor não tem executor. Adicione uma máquina para os builds terem onde rodar."
                        .to_owned(),
                )
            }),
            cards,
        })
    }

    fn card_of(
        &self,
        machine: &FleetMachine,
        able: Option<&Capabilities>,
        queue: &[WaitingBuild],
        next: &[Next],
        only: Option<&[String]>,
        now: i64,
    ) -> Result<Card, CiError> {
        let (group, mark) = mark_of(machine);
        let mut subtitle = Vec::new();
        if let Some(able) = able {
            subtitle.push(match able.os.as_str() {
                "macos" => "macOS".to_owned(),
                "linux" => "Linux".to_owned(),
                "windows" => "Windows".to_owned(),
                other => other.to_owned(),
            });
            subtitle.push(able.arch.clone());
        }
        subtitle.extend(machine.load.cpus.map(|cpus| format!("{cpus} núcleos")));
        subtitle.extend(machine.load.mem_total_bytes.map(|total| format!("{} GB", gigas(total))));
        if machine.kind == MachineKind::Server {
            subtitle.push("este servidor".to_owned());
        }
        let actions = only.map(|only| actions(machine, only)).unwrap_or_default();
        let since = start_of_day(now);
        let (last, mut day) = self.day_of(&machine.name, since)?;
        let mut lines = Vec::new();
        let mut notice = None;
        if let Some(pause) = &machine.pause {
            let title = match pause.until_ms {
                Some(until) => {
                    format!("Volta às {}, em {}", clock(until, now), span(ms(until - now).max(60_000)))
                }
                None => "Só volta quando alguém ligar".to_owned(),
            };
            let why = pause.reason.as_ref().map(|reason| format!("{reason} · ")).unwrap_or_default();
            let text = format!("{why}{}, às {}", pause.by, clock(pause.at_ms, now));
            notice = Some((title, text, actions.first().cloned()));
        }
        let quiet = machine
            .seen_ms_ago
            .map_or_else(|| "desde que o servidor subiu".to_owned(), |ago| format!("há {}", span(ago)));
        if !machine.online {
            lines.push(Line::new(format!("Sem sinal {quiet}")).icon("wifi-off").strong());
        }
        for build in &machine.builds {
            day.busy_ms += (now - build.created_ms.max(since)).max(0);
            let what = match (&build.stage, machine.online) {
                (_, false) => "rodava quando ela caiu".to_owned(),
                (Some(stage), true) => format!("{stage} · pedido há {}", span(ms(now - build.created_ms))),
                (None, true) => format!("pedido há {}", span(ms(now - build.created_ms))),
            };
            lines.push(Line::new(what).build(&build.job, build.number).strong());
            if let Some(said) = self.last_said(&build.job, build.number)? {
                lines.push(Line::new(said).mono());
            }
            if let Some(sharing) = build.sharing.as_ref().filter(|_| machine.online) {
                lines.push(Line::new(sharing.clone()).icon("cpu"));
            }
            if let Some(activity) = build.stalled.as_ref().or(build.activity.as_ref()) {
                lines.push(Line::new(activity.clone()).icon("activity"));
            }
        }
        if let Some(left) = machine.grace_ms_left {
            lines
                .push(Line::new(format!("O build volta para a fila se ela não aparecer em {}.", span(left))));
        }
        if machine.builds.is_empty() {
            match &last {
                Some(ended) if machine.online => {
                    lines.push(
                        Line::new(format!("Nada rodando há {}.", span(ms(now - ended.at_ms)))).strong(),
                    );
                }
                None if machine.online => lines.push(Line::new("Nada rodando.").strong()),
                _ => {}
            }
            if let Some(ended) = &last {
                let how = if ended.passed { "passou" } else { "falhou" };
                let text = format!(
                    "último build: {how} às {} em {}",
                    clock(ended.at_ms, now),
                    span(ms(ended.took_ms))
                );
                lines.push(match ended.number {
                    Some(number) => Line::new(text).build(&ended.job, number),
                    None => Line::new(format!("{}: {text}", ended.job)),
                });
            }
        }
        if !machine.online {
            lines.push(Line::new("Se a máquina está ligada, veja o serviço nela: rpw-agent servico ver"));
        }
        let stopped = machine.state != MachineState::Active;
        let waits = queue.iter().find(|waiting| {
            waiting.machine.as_ref() == Some(&machine.name)
                || (stopped && waiting.why.contains(&machine.name))
        });
        if let Some(waits) = waits {
            let end = waits.end_ms.map(|end| format!(" (termina em ~{})", span(end))).unwrap_or_default();
            lines.push(
                Line::new(format!("espera por ela{end}")).build(&waits.job, waits.number).icon("clock"),
            );
        }
        if let Some(next) = next.iter().find(|next| next.machine == machine.name && next.from_ms > now) {
            lines.push(
                Line::new(format!(
                    "Próxima pausa: {}, até {} ({})",
                    clock(next.from_ms, now),
                    clock(next.until_ms, now),
                    next.reason
                ))
                .icon("moon"),
            );
        }
        let slices = self.machine_slices(&machine.name);
        let points: Vec<f64> =
            slices.iter().filter_map(|slice| Some(slice.load_per_cpu.as_ref()?.avg.min(1.0))).collect();
        let elapsed = (now - since).max(1);
        let busy = day.busy_ms.min(elapsed);
        let some = |n: u32, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        Ok(Card {
            name: machine.name.clone(),
            subtitle: subtitle.join(" · "),
            icon: Some(
                if able.is_some_and(|able| able.os == "linux") { "server" } else { "monitor" }.to_owned(),
            ),
            mark,
            group: group.to_owned(),
            tags: machine.labels.iter().chain(&machine.agents).cloned().collect(),
            notice,
            lines,
            // What one that went away last said is no longer so.
            meters: if machine.online { meters(machine, able) } else { Vec::new() },
            trend: (machine.online && points.len() > 1)
                .then(|| Trend { label: "Carga por CPU, última hora".to_owned(), points }),
            foot: vec![
                format!("Hoje: {}", some(day.passed, "passou", "passaram")),
                some(day.failed, "falhou", "falharam"),
                format!("ocupada {} · à toa {}", hours(busy), hours(elapsed - busy)),
            ],
            actions,
        })
    }

    /// The build that ended last on `machine`, and what ended there since `since`.
    fn day_of(&self, machine: &str, since: i64) -> Result<(Option<Ended>, Day), CiError> {
        let db = self.db();
        let mut query = db
            .prepare(
                "SELECT p.job, b.number, p.passed, p.prep_ms + p.steps_ms, p.at_ms
                 FROM ci_past_runs p LEFT JOIN ci_builds b ON b.run_id = p.run_id
                 WHERE p.machine = ?1 ORDER BY p.at_ms DESC LIMIT 500",
            )
            .map_err(db_error)?;
        let ended = query
            .query_map(params![machine], |row| {
                Ok(Ended {
                    job: row.get(0)?,
                    number: row.get::<_, Option<i64>>(1)?.and_then(|n| u64::try_from(n).ok()),
                    passed: row.get(2)?,
                    took_ms: row.get(3)?,
                    at_ms: row.get(4)?,
                })
            })
            .map_err(db_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_error)?;
        let mut day = Day::default();
        for run in ended.iter().take_while(|run| run.at_ms >= since) {
            *(if run.passed { &mut day.passed } else { &mut day.failed }) += 1;
            day.busy_ms += run.took_ms.min(run.at_ms - since);
        }
        Ok((ended.into_iter().next(), day))
    }

    /// The last line a step of the build said.
    fn last_said(&self, job: &str, number: u64) -> Result<Option<String>, CiError> {
        let number = i64::try_from(number).unwrap_or(i64::MAX);
        let said: Option<String> = self
            .db()
            .query_row(
                "SELECT text FROM ci_log WHERE job = ?1 AND number = ?2 AND step <> '' AND trim(text) <> ''
                 ORDER BY seq DESC LIMIT 1",
                params![job, number],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_error)?;
        Ok(said.map(|text| text.trim().chars().take(LOG).collect()))
    }

    /// The pauses that come, when the plugin `fleet` is on and has some.
    fn next_pauses(&self) -> Vec<Next> {
        let routes = self.registry().on().into_iter().flat_map(|plugin| plugin.routes());
        let Some(route) = routes.into_iter().find(|route| route.matches("GET", SCHEDULE)) else {
            return Vec::new();
        };
        let asked =
            HttpRequest { method: "GET".to_owned(), path: SCHEDULE.to_owned(), ..HttpRequest::default() };
        let said: Option<serde_json::Value> = serde_json::from_slice(&(route.handler)(&asked).body).ok();
        said.and_then(|said| serde_json::from_value(said["next"].clone()).ok()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_said_as_people_read_them() {
        assert_eq!((number(0.916), number(4.61)), ("0,92".to_owned(), "4,6".to_owned()));
        assert_eq!((hours(37 * 60_000), hours(310 * 60_000)), ("37 min".to_owned(), "5 h 10".to_owned()));
        assert_eq!(gigas(16 * 1024 * 1024 * 1024), "16,0");
        assert_eq!(gigas(312 * 1024 * 1024 * 1024), "312");
    }

    #[test]
    fn a_machine_is_in_one_filter_and_the_stopped_one_is_never_away() {
        let machine =
            FleetMachine { online: true, idle: true, free: 2, executors: 2, ..FleetMachine::default() };
        assert_eq!(mark_of(&machine).0, "idle");
        assert_eq!(mark_of(&FleetMachine { online: false, ..machine.clone() }).0, "away");
        let off = FleetMachine { online: false, state: MachineState::Off, ..machine.clone() };
        assert_eq!((mark_of(&off).0, mark_of(&off).1.text.as_str()), ("paused", "Desligada"));
        let full = FleetMachine { idle: false, ..machine };
        assert_eq!(mark_of(&full).1.text, "Sem folga");
    }

    #[test]
    fn what_can_be_done_follows_how_the_machine_is() {
        let labels = |machine: &FleetMachine| {
            actions(machine, &[]).into_iter().map(|action| action.label).collect::<Vec<_>>()
        };
        let mut machine = FleetMachine { name: "casa".to_owned(), ..FleetMachine::default() };
        assert_eq!(labels(&machine), ["Pausar 30 min", "Pausar…", "Entrar em manutenção…", "Desligar…"]);
        machine.state = MachineState::Paused;
        assert_eq!(labels(&machine), ["Retomar agora", "Mudar o prazo…"]);
        machine.state = MachineState::Off;
        assert_eq!(labels(&machine), ["Ligar de novo"]);
        machine.state = MachineState::Active;
        let off = actions(&machine, &["imagens".to_owned()]).pop().and_then(|action| action.ask);
        let said = off.and_then(|ask| ask.warning).unwrap_or_default();
        assert_eq!(said, "Nenhuma outra máquina roda o que 1 job pede: imagens. Vai esperar.");
    }
}
