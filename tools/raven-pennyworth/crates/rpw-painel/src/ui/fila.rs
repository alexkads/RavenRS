//! The queue and the agents (P-03, #887; page T3, as #919 draws it): where each build ran in the
//! last two hours, on a read-only `Scheduler` in quarters of an hour with a row per executor of the
//! server, per agent connected and per template (an agent that went away hatched, saying when), the
//! builds waiting with why and what lets them go (Ligar o plugin, Subir na fila), and the agents in
//! a grid, with how busy the machine of each one is (#1215). "Adicionar agente" opens the dialog of the
//! machines on the way of the token.

use std::rc::Rc;

use ravenrs::prelude::*;
use serde_json::{Value as Json, json};

use super::paineis::Arranjo;
use super::{Pagina, S, nada};
use crate::texto;

/// The stretch of time shown: two hours, ending a quarter after now or the newest build.
const HOURS: u32 = 2;
/// How many minutes ahead a forecast is drawn.
const FORECAST: i64 = 60;

/// A row of the line of time: an executor of the server, an agent or a template.
struct Lane {
    name: String,
    worker: String,
    /// The machine its builds run on, which the forecasts name (#1216).
    machine: String,
    subtitle: String,
    away: Option<String>,
}

/// The rows of the line of time, in the order of the grid.
fn lanes(occupancy: &Json, now_ms: i64) -> Vec<Lane> {
    let mut lanes: Vec<Lane> = occupancy["executors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| Some((e["name"].as_str()?, e["machine"].as_str().unwrap_or_default())))
        .map(|(name, machine)| Lane {
            name: name.to_owned(),
            worker: name.to_owned(),
            machine: machine.to_owned(),
            subtitle: "servidor".to_owned(),
            away: None,
        })
        .collect();
    for agent in occupancy["agents"].as_array().into_iter().flatten() {
        let name = agent["name"].as_str().unwrap_or_default().to_owned();
        let how = if agent["launched_by"].is_string() { "efêmero" } else { "agente" };
        let away = (agent["connected"] != true).then(|| match agent["seen_ms_ago"].as_i64() {
            Some(ago) => format!("Desconectado há {}", texto::duration(ago)),
            None => "Desconectado".to_owned(),
        });
        let machine = agent["machine"].as_str().unwrap_or(&name).to_owned();
        lanes.push(Lane { worker: format!("agente/{name}"), name, machine, subtitle: how.to_owned(), away });
    }
    for template in occupancy["templates"].as_array().into_iter().flatten() {
        let name = template["name"].as_str().unwrap_or_default().to_owned();
        let up = template["max_agents"].as_u64().unwrap_or(1);
        let away = (template["launcher_on"] != true).then(|| {
            format!(
                "O plugin {} está desligado: este modelo não sobe agentes",
                template["launcher"].as_str().unwrap_or_default()
            )
        });
        lanes.push(Lane {
            worker: format!("modelo/{name}"),
            name,
            machine: String::new(),
            subtitle: format!("modelo, até {up}"),
            away,
        });
    }
    let _ = now_ms;
    lanes
}

/// The page of the queue and the agents.
pub(super) fn page(s: &Rc<S>) -> AnyView {
    let occupancy = s.occupancy.get();
    let now_ms = occupancy["now_ms"].as_i64().unwrap_or(0);
    // The line of time is on the clock of the server, as every hour of the panel (#1217).
    let minute = |ms: i64| (ms + texto::offset()).div_euclid(60_000);
    let now = minute(now_ms);
    let builds: Vec<Json> = occupancy["builds"].as_array().cloned().unwrap_or_default();
    let rows = lanes(&occupancy, now_ms);
    let index_of = |worker: &str| rows.iter().position(|lane| lane.worker == worker);

    let resources: Vec<Resource> = rows
        .iter()
        .enumerate()
        .map(|(i, lane)| {
            let resource = Resource::new(i as u64 + 1, lane.name.clone()).subtitle(lane.subtitle.clone());
            match &lane.away {
                Some(why) => resource.unavailable(why.clone()),
                None => resource,
            }
        })
        .collect();
    let mut opened = Vec::new();
    let events: Vec<SchedulerEvent> = builds
        .iter()
        .enumerate()
        .filter_map(|(i, b)| {
            let resource = index_of(b["worker"].as_str()?)? as u64 + 1;
            let start = minute(b["start_ms"].as_i64()?);
            let end = b["end_ms"].as_i64().map_or(now, minute).max(start + 1);
            let status = b["status"].as_str().unwrap_or_default();
            let title = format!(
                "{} #{}{}",
                b["job"].as_str().unwrap_or_default().replace('/', " · "),
                b["number"].as_u64().unwrap_or(0),
                match status {
                    "running" => " · rodando",
                    "failed" => " · falhou",
                    "unstable" => " · instável",
                    _ => "",
                }
            );
            opened.push((
                i as u64 + 1,
                b["job"].as_str().unwrap_or_default().to_owned(),
                b["number"].as_u64().unwrap_or(0),
            ));
            Some(
                SchedulerEvent::new(
                    i as u64 + 1,
                    resource,
                    TimePoint::from_minutes(start),
                    TimePoint::from_minutes(end),
                    title,
                )
                .tone(texto::status_tone(status))
                .done(status != "running")
                .locked(true),
            )
        })
        .collect();
    // What waits, where and when it is expected to run (#1216). It stands back: it changes with the
    // queue.
    let waiting: Vec<&Json> = builds.iter().filter(|b| b["status"] == "queued").collect();
    let mut events = events;
    for (i, b) in waiting.iter().enumerate() {
        let goes = &b["goes"];
        let (Some(machine), Some(end)) = (goes["machine"].as_str(), goes["end_ms"].as_i64()) else {
            continue;
        };
        let Some(lane) = rows.iter().position(|lane| lane.machine == machine && lane.away.is_none()) else {
            continue;
        };
        let (job, number) = (b["job"].as_str().unwrap_or_default(), b["number"].as_u64().unwrap_or(0));
        let start = minute(now_ms + goes["wait_ms"].as_i64().unwrap_or(0));
        let end = minute(now_ms + end).min(now + FORECAST).max(start + 1);
        if start >= now + FORECAST {
            continue;
        }
        let id = (builds.len() + i) as u64 + 1;
        opened.push((id, job.to_owned(), number));
        events.push(
            SchedulerEvent::new(
                id,
                lane as u64 + 1,
                TimePoint::from_minutes(start),
                TimePoint::from_minutes(end),
                format!("previsto: {} #{number}", job.replace('/', " · ")),
            )
            .tone(Tone::Neutral)
            .done(true)
            .locked(true),
        );
    }
    // A click on a build of the line of time opens it, as Enter does.
    if let Some(id) = s.selected_event.get() {
        s.selected_event.set(None);
        if let Some((_, job, number)) = opened.iter().find(|(e, _, _)| *e == id) {
            s.go(Pagina::Build(job.clone(), *number));
            return super::build::page(s, job, *number);
        }
    }
    // The window ends a quarter after the newest thing on it, now or the end of the newest build,
    // so the piece of a build that just ended never falls on the right edge (#944).
    let newest = events.iter().map(|e| e.end.minutes()).max().unwrap_or(now).max(now);
    // The two hours fill the card: the window, less the menu, the margins and the names.
    let menu = if s.narrow() { 72.0 } else { 248.0 };
    // Less what the panel at the right takes, when it shows (#1225).
    let beside = if s.phone() {
        0.0
    } else {
        let layout = s.arranjo(Arranjo::Fila).get();
        if layout.is_open(DockSide::Right) && layout.node(DockSide::Right).is_some() {
            layout.size(DockSide::Right) + 8.0
        } else {
            0.0
        }
    };
    let quarters = 4.0 * HOURS as f32;
    let tick_width = ((s.width.get() - menu - 64.0 - 200.0 - beside) / quarters).max(48.0);
    let axis = State::new(TimeAxis {
        tick_width,
        ..TimeAxis::quarter_hours(TimePoint::from_minutes(newest + 15 - 60 * i64::from(HOURS)), HOURS)
    });
    let open = {
        let s = s.clone();
        move |id: u64| {
            if let Some((_, job, number)) = opened.iter().find(|(e, _, _)| *e == id) {
                s.go(Pagina::Build(job.clone(), *number));
            }
        }
    };
    let timeline = Scheduler::new(axis.binding())
        .resources(resources)
        .events(events)
        .now(TimePoint::from_minutes(now))
        .read_only(true)
        .resource_width(200.0)
        .compact(true)
        .legend("A linha vertical é agora. O que está previsto muda quando a fila muda.")
        .resources_title("AGENTES")
        .selection(s.selected_event.binding())
        .on_open(open);

    let queue: AnyView = if waiting.is_empty() {
        Box::new(Text::new("Ninguém na fila.").foreground(Semantic::InkMuted))
    } else {
        let rows: Vec<AnyView> = waiting.iter().map(|b| queued_row(s, b, now_ms)).collect();
        // The panel at the side is narrow: the reason goes under the job, not beside it.
        Box::new(List::new(rows))
    };

    let grid_rows: Vec<Vec<ravenrs::prelude::Value>> = agent_rows(&occupancy);
    let count = grid_rows.len();
    let agents = count.clamp(1, 12);
    let grid = DataGrid::new(
        GridData::new(grid_rows),
        [
            GridColumn::text("Agente").width(150.0),
            GridColumn::text("Estado").width(200.0).template(|value| state_badge(&value.key_text())),
            GridColumn::text("Carga por CPU").fill().template(|value| load_cell(&value.key_text())),
            GridColumn::text("Memória livre").width(120.0).align(CellAlign::End),
            GridColumn::text("Executores").width(100.0),
            GridColumn::text("Versão").width(150.0).template(|value| version_cell(&value.key_text())),
        ],
    )
    .key_column(0)
    .toolbar(false)
    .filter_row(false);
    // As tall as its rows on a phone, as T3 draws it: the titles (38) and 36 a row; in a panel, as
    // tall as the panel.
    let grid = if s.phone() { grid.height(38.0 + 36.0 * agents as f32 + 1.0) } else { grid };

    let header = {
        let running = builds.iter().filter(|b| b["status"] == "running").count();
        let mut header =
            PageHeader::new("Fila e agentes").description(description(&waiting, running, now_ms));
        if s.admin() {
            header = header.action(redistribute_menu(s, &occupancy));
            let add = s.clone();
            header =
                header.action(Button::new("Adicionar agente").icon(IconName::Plus).on_click(move || {
                    super::maquinas::open(&add, super::maquinas::BY_TOKEN);
                }));
        }
        header
    };
    let update = super::atualizacao::card(s);
    let capacity = capacity_card(s, &occupancy["capacity"]);
    if s.phone() {
        return Box::new(
            VStack::new((
                header,
                update,
                capacity,
                Card::new(timeline).padding(0.0),
                Text::new(format!("Na fila · {}", waiting.len())).style(TextStyle::Headline),
                queue,
                grid,
            ))
            .spacing(24.0)
            .padding(super::PAGE_PADDING)
            .align(Align::Stretch),
        );
    }
    // Wider, the page is panels (#1225, D-02): the lanes of the agents in the center, what waits
    // at the right, the agents at the bottom.
    let panels = vec![
        DockPanel::new("agenda", "Agora nos agentes")
            .icon(IconName::Calendar)
            .kind(DockPanelKind::Document)
            .closable(false),
        DockPanel::new("esperando", format!("Na fila · {}", waiting.len())).icon(IconName::Clock),
        DockPanel::new("agentes", format!("Agentes · {count}")).icon(IconName::Server),
    ];
    let parts = std::cell::RefCell::new((Some(timeline), Some(queue), Some(grid)));
    let dock = s.doca(
        Arranjo::Fila,
        panels,
        move |id| -> AnyView {
            let mut parts = parts.borrow_mut();
            match id {
                "agenda" => parts.0.take().map_or_else(nada, |t| -> AnyView { Box::new(t) }),
                "esperando" => parts.1.take().map_or_else(nada, |queue| -> AnyView {
                    Box::new(
                        ScrollView::new((VStack::new((queue,)).padding(12.0).align(Align::Stretch),))
                            .grow(1.0),
                    )
                }),
                "agentes" => parts.2.take().map_or_else(nada, |g| -> AnyView { Box::new(g) }),
                _ => nada(),
            }
        },
        "Painéis da fila",
    );
    Box::new(
        VStack::new((header, update, capacity, dock))
            .spacing(24.0)
            .padding(super::PAGE_PADDING)
            .align(Align::Stretch)
            .grow(1.0),
    )
}

/// How much of each machine its builds take (#1162), with a bar a machine; nothing when no machine says
/// how much it has.
fn capacity_card(s: &Rc<S>, capacity: &Json) -> Option<AnyView> {
    let machines: Vec<texto::Used> =
        capacity["machines"].as_array().into_iter().flatten().filter_map(texto::Used::of).collect();
    let pressed = capacity["pressed"].as_str();
    if machines.is_empty() && pressed.is_none() {
        return None;
    }
    let columns = if s.phone() { 1 } else { u16::try_from(machines.len()).unwrap_or(4).clamp(1, 4) };
    let bars: Vec<AnyView> = machines
        .into_iter()
        .map(|machine| -> AnyView {
            let tone = machine.tone();
            Box::new(
                ProgressBar::new(machine.part)
                    .tone(tone)
                    .label(machine.name)
                    .detail(machine.words)
                    .detail_inline(true),
            )
        })
        .collect();
    // Over the pressure nothing new starts: it is said once here, and on each build that waits.
    let pressed = pressed.map(|why| {
        Badge::new(format!("{why}: nada novo começa")).tone(Tone::Warning).icon(IconName::TriangleAlert)
    });
    Some(Box::new(
        Card::new(
            VStack::new((
                HStack::new((
                    Text::new("CAPACIDADE EM USO").style(TextStyle::Caption).foreground(Semantic::InkMuted),
                    Spacer::new(),
                    pressed,
                ))
                .spacing(8.0)
                .align(Align::Center),
                Grid::new(columns, bars).spacing(24.0),
            ))
            .spacing(8.0)
            .align(Align::Stretch),
        )
        .padding(16.0),
    ))
}

/// How the queue is, in a sentence: how many wait, how many run and when it is expected to be empty.
fn description(waiting: &[&Json], running: usize, now_ms: i64) -> String {
    let queue = match waiting.len() {
        0 => "Ninguém na fila".to_owned(),
        1 => "1 build na fila".to_owned(),
        n => format!("{n} builds na fila"),
    };
    let last = waiting.iter().map(|b| b["goes"]["end_ms"].as_i64()).collect::<Option<Vec<_>>>();
    let empty = match last.and_then(|ends| ends.into_iter().max()) {
        Some(end) => format!(" A fila esvazia por volta das {}.", texto::clock(now_ms + end)),
        None => String::new(),
    };
    format!("{queue}, {running} rodando.{empty} Horário do servidor, agora {}.", texto::clock(now_ms))
}

/// What the server does with the machine where each build would end first (#1216), for who
/// administers: the same three words of `rpw servir --redistribute`, kept when it starts again.
fn redistribute_menu(s: &Rc<S>, occupancy: &Json) -> AnyView {
    let now = occupancy["redistribute"].as_str().unwrap_or("suggest").to_owned();
    let modes = [
        ("off", "desligado", "Desligado: vai para a menos carregada"),
        ("suggest", "sugerir", "Sugerir: diz onde terminaria antes"),
        ("act", "agir", "Agir sozinho: move, no máximo 2 vezes por build"),
    ];
    let word = modes.iter().find(|(mode, ..)| *mode == now).map_or("sugerir", |(_, word, _)| word);
    let mut menu = DropdownMenu::new(format!("Redistribuir: {word}"))
        .icon(IconName::Route)
        .style(ButtonStyle::Secondary);
    if let Some(error) = occupancy["forecast_error"].as_f64() {
        menu = menu.header(
            Text::new(format!("A previsão erra em média {:.0}%", error * 100.0))
                .style(TextStyle::Caption)
                .foreground(Semantic::InkMuted),
        );
    }
    for (mode, word, words) in modes {
        let s = s.clone();
        menu = menu.item(MenuItem::new(words).checked(mode == now).on_select(move || {
            s.send("/api/ci/redistribute", &json!({ "mode": mode }), move |s, status, body| {
                s.message.set(if status == 200 {
                    format!("Redistribuir: {word}.")
                } else {
                    super::said(&body)
                });
                s.load_occupancy();
            });
        }));
    }
    Box::new(menu)
}

/// The rows of the grid of agents: the executors of the server, the agents and the templates.
fn agent_rows(occupancy: &Json) -> Vec<Vec<ravenrs::prelude::Value>> {
    let mut rows = Vec::new();
    for e in occupancy["executors"].as_array().into_iter().flatten() {
        let busy = e["busy"].as_u64().unwrap_or(0);
        rows.push(vec![
            e["name"].as_str().unwrap_or_default().to_owned().into(),
            (if busy > 0 { format!("running {busy}") } else { "ready".to_owned() }).into(),
            texto::load_cell(texto::Load::of(&e["load"], None).as_ref()).into(),
            free_memory(&e["load"]).into(),
            format!("{busy} de 1").into(),
            String::new().into(),
        ]);
    }
    for a in occupancy["agents"].as_array().into_iter().flatten() {
        let busy = a["busy"].as_u64().unwrap_or(0);
        let on = a["connected"] == true;
        let state = match (on, busy, a["seen_ms_ago"].as_i64()) {
            (true, 0, _) => "connected".to_owned(),
            (true, busy, _) => format!("running {busy}"),
            (false, _, Some(ago)) => format!("away {}", texto::duration(ago)),
            (false, _, None) => "away".to_owned(),
        };
        // What an agent that went away last said is no longer so.
        let nothing = Json::Null;
        let load = if on { &a["load"] } else { &nothing };
        rows.push(vec![
            a["name"].as_str().unwrap_or_default().to_owned().into(),
            state.into(),
            texto::load_cell(texto::Load::of(load, a["busy_reason"].as_str()).as_ref()).into(),
            free_memory(load).into(),
            format!("{busy} de {}", a["executors"].as_u64().unwrap_or(1)).into(),
            match (a["version"].as_str().unwrap_or_default(), a["wanted_version"].is_string()) {
                (version, true) => format!("{version} antiga"),
                (version, false) => version.to_owned(),
            }
            .into(),
        ]);
    }
    for t in occupancy["templates"].as_array().into_iter().flatten() {
        rows.push(vec![
            format!("modelo {}", t["name"].as_str().unwrap_or_default()).into(),
            (if t["launcher_on"] == true { "ready" } else { "plugin-off" }).to_owned().into(),
            String::new().into(),
            "—".to_owned().into(),
            format!("0 de {}", t["max_agents"].as_u64().unwrap_or(1)).into(),
            String::new().into(),
        ]);
    }
    rows
}

/// How much memory a machine has free, as its agent last said.
fn free_memory(load: &Json) -> String {
    load["mem_free_bytes"].as_u64().map_or_else(|| "—".to_owned(), texto::bytes)
}

/// The load of a machine in the grid: a bar, the number and what it means (#1215).
fn load_cell(cell: &str) -> AnyView {
    let Some(load) = texto::Load::from_cell(cell) else {
        return Box::new(Text::new("—").foreground(Semantic::InkMuted));
    };
    Box::new(
        HStack::new((
            VStack::new((ProgressBar::new(load.value as f32).tone(load.tone()),))
                .align(Align::Stretch)
                .width(48.0),
            Text::new(load.number()),
            Text::new(load.words.clone()).foreground(Semantic::InkMuted).truncate(),
        ))
        .spacing(8.0)
        .align(Align::Center),
    )
}

/// The version of an agent, marked when it is older than the server: it works, and should be updated
/// (#1168).
fn version_cell(cell: &str) -> AnyView {
    match cell.strip_suffix(" antiga") {
        Some(version) => Box::new(Badge::new(format!("{version} · atualize")).tone(Tone::Warning)),
        None if cell.is_empty() => Box::new(Text::new("—").foreground(Semantic::InkMuted)),
        None => Box::new(Text::new(cell)),
    }
}

/// How an agent is, in a badge with its word.
fn state_badge(state: &str) -> AnyView {
    let (state, more) = state.split_once(' ').unwrap_or((state, ""));
    match state {
        "running" => Box::new(Badge::new(format!("Rodando {more}")).tone(Tone::Accent)),
        "connected" => Box::new(Badge::new("Conectado").tone(Tone::Success).icon(IconName::Check)),
        "ready" => Box::new(Badge::new("Pronto").tone(Tone::Success).icon(IconName::Check)),
        "plugin-off" => Box::new(Badge::new("Plugin desligado").tone(Tone::Warning)),
        _ if more.is_empty() => Box::new(Badge::new("Desconectado").outline()),
        _ => {
            Box::new(Badge::new(format!("Sem resposta há {more}")).tone(Tone::Danger).icon(IconName::WifiOff))
        }
    }
}

/// A build waiting: what it is, why it waits, and what lets it go: "Ligar o plugin" when a plugin
/// switched off holds it, "Subir na fila" otherwise, for those who may act.
fn queued_row(s: &Rc<S>, build: &Json, now_ms: i64) -> AnyView {
    let job = build["job"].as_str().unwrap_or_default().to_owned();
    let number = build["number"].as_u64().unwrap_or(0);
    let priority = build["priority"].as_i64().unwrap_or(0);
    let since = build["created_ms"].as_i64().map(|t| texto::ago(t, now_ms)).unwrap_or_default();
    let why = build["waiting"]["why"].as_str().unwrap_or("espera um executor livre").to_owned();
    let plugin = build["waiting"]["plugin"].as_str().map(str::to_owned);
    let objective = build["objective"].as_str().filter(|o| !o.trim().is_empty()).map(|o| format!("{o} · "));
    let action: Option<AnyView> = match (&plugin, s.admin(), s.runs()) {
        (Some(plugin), true, _) => {
            let (s, plugin) = (s.clone(), plugin.clone());
            Some(Box::new(
                Button::new("Ligar o plugin").style(ButtonStyle::Ghost).size(ButtonSize::Small).on_click(
                    move || {
                        let name = plugin.clone();
                        s.send("/api/ci/plugins/enable", &json!({ "name": name }), move |s, status, body| {
                            if status == 200 {
                                s.message.set(format!("Plugin {name} ligado."));
                                s.load_shell();
                                s.go(Pagina::Fila);
                            } else {
                                s.message.set(body["message"].as_str().unwrap_or("não ligou").to_owned());
                            }
                        });
                    },
                ),
            ))
        }
        (None, _, true) => {
            let (s, job) = (s.clone(), job.clone());
            Some(Box::new(
                Button::new("Subir na fila")
                    .icon(IconName::ArrowUp)
                    .style(ButtonStyle::Secondary)
                    .size(ButtonSize::Small)
                    .on_click(move || {
                        let body = json!({ "job": job, "number": number, "priority": priority + 1 });
                        s.send("/api/ci/priority", &body, |s, status, body| {
                            if status == 200 {
                                s.message.set("Prioridade subiu.".to_owned());
                                s.go(Pagina::Fila);
                            } else {
                                s.message.set(body["message"].as_str().unwrap_or("não subiu").to_owned());
                            }
                        });
                    }),
            ))
        }
        _ => None,
    };
    let goes = &build["goes"];
    let end = match (goes["end_ms"].as_i64(), goes["machine"].as_str()) {
        (Some(end), Some(machine)) => format!("termina ~{} · {machine}", texto::clock(now_ms + end)),
        (Some(end), None) => format!("termina ~{}", texto::clock(now_ms + end)),
        (None, _) => String::new(),
    };
    let mut row = ListItem::new(format!("{} #{number}", job.replace('/', " · ")))
        .icon(if plugin.is_some() { IconName::Plug } else { IconName::Clock })
        .tone(Tone::Warning)
        .subtitle(format!("{}{why} · pedido {since}", objective.unwrap_or_default()));
    if !end.is_empty() {
        row = row.trailing(end);
    }
    let Some(moved) = move_row(s, &job, number, goes) else {
        return Box::new(match action {
            Some(action) => row.action(action),
            None => row,
        });
    };
    // Under the build, where the side panel has room for both.
    Box::new(VStack::new((row, moved)).spacing(0.0).align(Align::Stretch))
}

/// The machine where a build that waits would end sooner, with what sends it there; or, sent there by
/// somebody, what takes it back (#1216).
fn move_row(s: &Rc<S>, job: &str, number: u64, goes: &Json) -> Option<AnyView> {
    let send = |label: String, icon: IconName, machine: Json| -> AnyView {
        if !s.runs() {
            return nada();
        }
        let (s, body) = (s.clone(), json!({ "job": job, "number": number, "machine": machine }));
        Box::new(
            Button::new(label).icon(icon).style(ButtonStyle::Secondary).size(ButtonSize::Small).on_click(
                move || {
                    s.send("/api/ci/placement", &body, |s, status, body| {
                        s.message.set(match (status, body["line"].as_str()) {
                            (200, Some(line)) => format!("Vai para {line}."),
                            (200, None) => "O servidor escolhe a máquina.".to_owned(),
                            _ => super::said(&body),
                        });
                        s.load_occupancy();
                    });
                },
            ),
        )
    };
    let (badge, button) = match (goes["suggestion"]["machine"].as_str(), goes["sent"].as_str()) {
        (Some(machine), _) => {
            let saves = goes["suggestion"]["saves_ms"].as_i64().unwrap_or(0);
            let saves = if saves < 120_000 {
                format!("{} s", saves / 1000)
            } else {
                format!("{} min", (saves + 30_000) / 60_000)
            };
            (
                Badge::new(format!("sugestão: {machine}, −{saves}"))
                    .tone(Tone::Accent)
                    .icon(IconName::Sparkles),
                send(format!("Mandar para {machine}"), IconName::ArrowRight, json!(machine)),
            )
        }
        (None, Some(who)) => (
            Badge::new(format!("mandado por {who}")).outline(),
            send("Deixar o servidor escolher".to_owned(), IconName::Undo2, Json::Null),
        ),
        (None, None) => return None,
    };
    Some(Box::new(
        HStack::new((badge, Spacer::new(), button)).spacing(8.0).align(Align::Center).padding(Insets {
            top: 0.0,
            right: 12.0,
            bottom: 10.0,
            left: 60.0,
        }),
    ))
}
