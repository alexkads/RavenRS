//! The page of a build (P-02, #886; page T2 and interactions I2, I3 and I5, as #919 draws them;
//! panels of D-02, #1225): its stages on a read-only `FlowCanvas` whose cards say how each went
//! and how long it took (a click shows only that stage's log), the log as it comes in a `LogView`
//! with a section per stage that says its kind and time, the tones of `PASS`, `SLOW` and `FAIL`,
//! "Seguir o fim" and "Baixar log", the tests, artifacts, parameters and the plugins of the build,
//! the details and the explanation of a failure, each in a panel of a `DockArea` a person arranges,
//! Repetir and Cancelar, and the stages as a list with the log in tabs on a phone (T7).

use std::rc::Rc;

use ravenrs::prelude::*;
use serde_json::{Value as Json, json};

use super::paineis::Arranjo;
use super::{Pagina, S, escaped, jobs, nada, plugin};
use crate::texto;

/// The width and height of a stage's card, and the room between two.
const CARD: (f32, f32) = (200.0, 76.0);
const GAP: f32 = 56.0;

impl S {
    /// Opens the build `number` of `job`: a log of its own, then what the server says of it.
    pub(super) fn open_build(self: &Rc<Self>, job: &str, number: u64) {
        let key = (job.to_owned(), number);
        if self.log_of.borrow().as_ref() != Some(&key) {
            self.log.clear();
            self.log_seq.set(0);
            self.log_section.borrow_mut().clear();
            self.log_sections.borrow_mut().clear();
            self.stage_only.set(None);
            self.stage_pick.set(FlowSelection::default());
            self.stage_picked.borrow_mut().clear();
            self.build.set(Json::Null);
            self.placement.set(Json::Null);
            self.placement_open.set(false);
            self.build_tab.set(0);
            *self.log_of.borrow_mut() = Some(key);
        }
        self.reload_build(job, number);
    }

    /// Reads the build again, then the lines of its log after the last one shown.
    pub(super) fn reload_build(self: &Rc<Self>, job: &str, number: u64) {
        let path = format!("/api/ci/build?job={}&number={number}", escaped(job));
        let goes = format!("/api/ci/placement?job={}&number={number}", escaped(job));
        let (job, wanted) = (job.to_owned(), (job.to_owned(), number));
        let of = wanted.clone();
        // An older server does not know: the page goes without the line.
        self.read_else(
            &goes,
            move |s, body| {
                if s.log_of.borrow().as_ref() == Some(&of) {
                    s.placement.set(body["placement"].clone());
                }
            },
            |_, _| {},
        );
        let asked = wanted.clone();
        let missing = move |s: &Rc<S>, body: Json| {
            if s.log_of.borrow().as_ref() != Some(&asked) {
                return;
            }
            // The retention took it, or it never was: the page of jobs says which (#969).
            *s.log_of.borrow_mut() = None;
            s.go(Pagina::Jobs);
            let said = body["message"].as_str().map_or_else(
                || format!("O build #{} de {} não está no servidor.", asked.1, asked.0),
                str::to_owned,
            );
            s.gone.set(Some(said));
        };
        self.read_else(
            &path,
            move |s, body| {
                if s.log_of.borrow().as_ref() != Some(&wanted) {
                    return;
                }
                let mut steps = std::collections::BTreeMap::new();
                for stage in body["stages"].as_array().into_iter().flatten() {
                    let name = stage["name"].as_str().unwrap_or_default();
                    for step in stage["steps"].as_array().into_iter().flatten() {
                        steps.insert(step["node"].as_str().unwrap_or_default().to_owned(), name.to_owned());
                    }
                }
                *s.stage_of_step.borrow_mut() = steps;
                s.draw_stages(&body);
                s.describe_sections(&body);
                s.build.set(body);
                let after = s.log_seq.get();
                let path = format!("/api/ci/log?job={}&number={number}&after={after}", escaped(&job));
                s.read(&path, move |s, lines| {
                    if s.log_of.borrow().as_ref() != Some(&wanted) {
                        return;
                    }
                    for line in lines.as_array().into_iter().flatten() {
                        s.push_line(line);
                    }
                    let body = s.build.get();
                    s.describe_sections(&body);
                });
            },
            missing,
        );
    }

    /// A line the live channel heard, when it is of the build open and new.
    pub(super) fn heard_line(&self, data: &Json) {
        let job = data["job"].as_str().unwrap_or_default();
        let number = data["number"].as_u64().unwrap_or(0);
        if self.log_of.borrow().as_ref().is_some_and(|(j, n)| j == job && *n == number) {
            self.push_line(data);
        }
    }

    /// Puts a line of the log on screen, opening the section of its stage when it changes.
    fn push_line(&self, line: &Json) {
        let seq = line["seq"].as_u64().unwrap_or(0);
        if seq <= self.log_seq.get() {
            return;
        }
        self.log_seq.set(seq);
        let step = line["step"].as_str().unwrap_or_default();
        let stage = self.stage_of_step.borrow().get(step).cloned().unwrap_or_default();
        if !stage.is_empty() && *self.log_section.borrow() != stage {
            let at = self.log.section(&stage);
            self.log_sections.borrow_mut().insert(stage.clone(), at);
            *self.log_section.borrow_mut() = stage;
        }
        self.log.push(line["text"].as_str().unwrap_or_default());
    }

    /// Says on the title of each stage's section of the log how it ran: its kinds and its time.
    fn describe_sections(&self, body: &Json) {
        let sections = self.log_sections.borrow();
        for stage in body["stages"].as_array().into_iter().flatten() {
            let name = stage["name"].as_str().unwrap_or_default();
            let Some(at) = sections.get(name) else { continue };
            let mut parts = vec![kinds_of(stage)];
            if let Some(took) = stage_time(body, name) {
                parts.push(texto::duration(took));
            }
            self.log.section_detail(*at, &parts.join(" · "));
        }
    }

    /// The stages as cards joined left to right, drawn again only when they or their times are
    /// others: each card says its kind above its name, and its time or its state under it.
    fn draw_stages(&self, body: &Json) {
        let stages = body["stages"].as_array().cloned().unwrap_or_default();
        let lines: Vec<String> = stages
            .iter()
            .map(|st| {
                format!(
                    "{}|{}|{:?}|{}",
                    st["name"],
                    st["status"],
                    stage_time(body, st["name"].as_str().unwrap_or("")),
                    stage_activity(st).unwrap_or_default()
                )
            })
            .collect();
        let signature = lines.join("\u{1f}");
        if *self.graph_of.borrow() == signature {
            return;
        }
        let mut graph = FlowGraph::new();
        for (i, stage) in stages.iter().enumerate() {
            let id = format!("estagio-{i}");
            let name = stage["name"].as_str().unwrap_or_default();
            let detail = match (stage["status"].as_str(), stage_time(body, name)) {
                // What its running step does now, or that it stopped (#1208).
                (Some("running"), _) if stage_activity(stage).is_some() => {
                    stage_activity(stage).unwrap_or_default()
                }
                (Some("running"), Some(took)) => format!("{} · rodando", texto::duration(took)),
                (Some("running"), None) => "rodando".to_owned(),
                (Some("skipped"), _) => "pulado".to_owned(),
                (_, Some(took)) => texto::duration(took),
                _ => String::new(),
            };
            let mut node = FlowNode::new(&id, &id, name, i as f32 * (CARD.0 + GAP), 0.0)
                .size(CARD.0, CARD.1)
                .port(FlowPort::input("entra"))
                .port(FlowPort::output("sai"));
            if !detail.is_empty() {
                node = node.subtitle(detail);
            }
            graph = graph.node(node);
            if i > 0 {
                graph = graph.edge(FlowEdge::new(
                    format!("liga-{i}"),
                    FlowEndpoint::new(format!("estagio-{}", i - 1), "sai"),
                    FlowEndpoint::new(&id, "entra"),
                ));
            }
        }
        self.graph.set(graph);
        *self.graph_of.borrow_mut() = signature;
    }

    /// A click on a stage of the diagram shows only its log; a click on the empty canvas, or
    /// "Mostrar tudo" in the log, shows every line again.
    fn follow_pick(&self, stages: &[Json]) {
        let picked = self.stage_pick.get().nodes;
        if *self.stage_picked.borrow() == picked {
            return;
        }
        *self.stage_picked.borrow_mut() = picked.clone();
        let name = picked
            .first()
            .and_then(|id| id.strip_prefix("estagio-"))
            .and_then(|i| i.parse::<usize>().ok())
            .and_then(|i| stages.get(i))
            .and_then(|st| st["name"].as_str().map(str::to_owned));
        self.stage_only.set(name);
    }
}

/// The activity of the first running step of `stage` in a few words: "40 proc · CPU 780%",
/// "sem saída há 6 min" or "parado há 6 min, sem CPU" (#1208).
fn stage_activity(stage: &Json) -> Option<String> {
    let activity = stage["steps"].as_array()?.iter().find_map(|step| step.get("activity"))?;
    let brief = activity["brief"].as_str().filter(|brief| !brief.is_empty());
    Some(match activity["stalled"].as_str().or(brief) {
        Some(words) => words.to_owned(),
        None => format!(
            "{} proc · CPU {}%",
            activity["processes"].as_u64().unwrap_or(0),
            activity["cpu_pct"].as_u64().unwrap_or(0)
        ),
    })
}

/// What each running step does now: a line "Atividade · <passo>" with its words, and the warning
/// in its place when it stopped (#1208).
fn activity_rows(body: &Json) -> Vec<AnyView> {
    let mut rows: Vec<AnyView> = Vec::new();
    for stage in body["stages"].as_array().into_iter().flatten() {
        for step in stage["steps"].as_array().into_iter().flatten() {
            let Some(activity) = step.get("activity") else { continue };
            let title = step["title"].as_str().unwrap_or_default();
            match activity["stalled"].as_str() {
                Some(stalled) => rows.push(Box::new(
                    Alert::new(format!("{title} {stalled}"), activity["words"].as_str().unwrap_or_default())
                        .tone(Tone::Warning)
                        .compact(),
                )),
                None => rows.push(Box::new(
                    VStack::new((
                        Text::new(format!("Atividade · {title}"))
                            .style(TextStyle::Callout)
                            .foreground(Semantic::InkMuted),
                        Text::new(activity["words"].as_str().unwrap_or_default()).style(TextStyle::Callout),
                    ))
                    .spacing(2.0)
                    .align(Align::Stretch),
                )),
            }
        }
    }
    rows
}

/// The CPU and the memory of the steps that ran programs, one sample each 5 s, kept with the
/// build: two lines while it runs and after, and the peak and the average of each step (#1208).
fn usage_view(body: &Json) -> AnyView {
    let steps: Vec<&Json> = body["usage"].as_array().into_iter().flatten().collect();
    if steps.is_empty() {
        return nada();
    }
    let title_of = |node: &str| -> String {
        body["stages"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|stage| stage["steps"].as_array().into_iter().flatten())
            .find(|step| step["node"].as_str() == Some(node))
            .and_then(|step| step["title"].as_str())
            .unwrap_or(node)
            .to_owned()
    };
    let mut points: Vec<(i64, f64, f64)> = steps
        .iter()
        .flat_map(|step| step["samples"].as_array().into_iter().flatten())
        .map(|p| {
            (
                p["at_ms"].as_i64().unwrap_or(0),
                p["cpu_pct"].as_f64().unwrap_or(0.0),
                p["rss_bytes"].as_f64().unwrap_or(0.0) / (1024.0 * 1024.0 * 1024.0),
            )
        })
        .collect();
    points.sort_by_key(|p| p.0);
    let first = points.first().map_or(0, |p| p.0);
    let minutes: Vec<String> = points
        .iter()
        .map(|p| {
            let s = (p.0 - first).max(0) / 1000;
            format!("{}:{:02}", s / 60, s % 60)
        })
        .collect();
    let cpu = Chart::new(ChartKind::Line)
        .alt("CPU dos passos, em % de um núcleo")
        .categories(minutes.clone())
        .series("CPU %", points.iter().map(|p| p.1))
        .format(|v| format!("{v:.0}%"))
        .hide_legend()
        .height(90.0);
    let memory = Chart::new(ChartKind::Line)
        .alt("Memória dos passos, em GB")
        .categories(minutes)
        .series("Memória GB", points.iter().map(|p| p.2))
        .format(|v| format!("{v:.1} GB"))
        .hide_legend()
        .height(90.0);
    let rows: Vec<PropertyRow> = steps
        .iter()
        .map(|step| {
            PropertyRow::new(
                title_of(step["step"].as_str().unwrap_or_default()),
                format!(
                    "CPU {}% · média {}% · {}",
                    step["cpu_peak"].as_u64().unwrap_or(0),
                    step["cpu_avg"].as_u64().unwrap_or(0),
                    crate::texto::bytes(step["rss_peak"].as_u64().unwrap_or(0))
                ),
            )
        })
        .collect();
    Box::new(
        VStack::new((
            Divider::horizontal(),
            Text::new("CPU E MEMÓRIA").style(TextStyle::Caption).foreground(Semantic::InkMuted),
            Text::new("CPU").style(TextStyle::Callout).foreground(Semantic::InkMuted),
            cpu,
            Text::new("Memória").style(TextStyle::Callout).foreground(Semantic::InkMuted),
            memory,
            VStack::new(rows).spacing(8.0).align(Align::Stretch),
            Text::new("Uma amostra a cada 5 s, guardada com o build.")
                .style(TextStyle::Callout)
                .foreground(Semantic::InkMuted),
        ))
        .spacing(8.0)
        .align(Align::Stretch),
    )
}

/// How long the stage `name` ran, by the lines its steps wrote.
fn stage_time(body: &Json, name: &str) -> Option<i64> {
    body["stage_times"]
        .as_array()?
        .iter()
        .find(|t| t["stage"] == name)
        .and_then(|t| Some(t["end_ms"].as_i64()? - t["start_ms"].as_i64()?))
}

/// What a stage runs, as its card and its log say it: its kinds, each once (`sh`, `cargo`).
fn kinds_of(stage: &Json) -> String {
    let mut kinds: Vec<String> = Vec::new();
    for step in stage["steps"].as_array().into_iter().flatten() {
        let kind = step["kind"].as_str().unwrap_or_default();
        let kind = kind.rsplit('/').next().unwrap_or(kind).to_owned();
        if !kind.is_empty() && !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    kinds.join(" · ")
}

/// The icon of a stage's card by what it runs.
fn kind_icon(kinds: &str) -> IconName {
    if kinds.contains("docker") || kinds.contains("container") {
        IconName::Package
    } else if kinds.contains("git") || kinds.contains("checkout") {
        IconName::GitBranch
    } else if kinds.contains("kubectl") {
        IconName::Layers
    } else {
        IconName::Terminal
    }
}

/// How each stage went, on its card. While the build runs and no stage does yet (its code is being
/// fetched, or a step just ended), the first one still waiting is the one shown as running.
fn run_view(stages: &[Json], reason: Option<&str>, running: bool) -> FlowRunView {
    let current = running
        .then(|| {
            let first = |status: &str| stages.iter().position(|st| st["status"] == status);
            first("running").or_else(|| first("pending"))
        })
        .flatten();
    stages.iter().enumerate().fold(FlowRunView::new(), |view, (i, stage)| {
        let said = if Some(i) == current { "running" } else { stage["status"].as_str().unwrap_or_default() };
        let status = match said {
            "done" => FlowNodeStatus::Success,
            "failed" => FlowNodeStatus::Error(reason.unwrap_or("falhou").to_owned()),
            "running" => FlowNodeStatus::Running,
            "skipped" => FlowNodeStatus::Skipped,
            "cancelled" => FlowNodeStatus::Cancelled,
            "interrupted" => FlowNodeStatus::Warning("interrompido: o agente sumiu".to_owned()),
            _ => FlowNodeStatus::Waiting("esperando".to_owned()),
        };
        view.node(format!("estagio-{i}"), FlowNodeRun::new(status))
    })
}

/// The page of the build `number` of `job`.
pub(super) fn page(s: &Rc<S>, job: &str, number: u64) -> AnyView {
    let body = s.build.get();
    if body.is_null() {
        return Box::new(
            VStack::new((PageHeader::new(format!("Build #{number}")).description(format!("{job}: lendo…")),))
                .padding(32.0)
                .align(Align::Stretch),
        );
    }
    let build = &body["build"];
    let status = build["status"].as_str().unwrap_or_default().to_owned();
    let stages = body["stages"].as_array().cloned().unwrap_or_default();
    s.follow_pick(&stages);
    let now = s.server.get()["now_ms"].as_i64().unwrap_or(0).max(build["created_ms"].as_i64().unwrap_or(0));
    let running = matches!(status.as_str(), "running" | "queued");

    let mut trail: Vec<String> = vec!["Jobs".to_owned()];
    trail.extend(job.split('/').map(str::to_owned));
    trail.push(format!("#{number}"));
    let back = {
        let s = s.clone();
        move |at: usize| {
            if at == 0 {
                s.go(Pagina::Jobs);
            }
        }
    };
    // On a phone the place of the build is a muted line, as the board T7 draws it.
    let breadcrumb: AnyView = if s.phone() {
        Box::new(Text::new(job.replace('/', " · ")).style(TextStyle::Callout).foreground(Semantic::InkMuted))
    } else {
        Box::new(Breadcrumb::new(trail).on_navigate(back))
    };

    // What the build is for comes first, then why it ran (#1214).
    let mut said: Vec<String> =
        build["objective"].as_str().filter(|o| !o.trim().is_empty()).map(str::to_owned).into_iter().collect();
    said.push(build["cause"].as_str().unwrap_or_default().to_owned());
    if let Some(commit) = build["commit"].as_str() {
        said.push(format!("commit {}", commit.chars().take(7).collect::<String>()));
    }
    if let Some(worker) = build["worker"].as_str() {
        said.push(format!("agente {}", jobs::agent_words(worker)));
    }
    if let Some(actor) = build["actor"].as_str() {
        said.push(format!("por {actor}"));
    }
    let began = body["started_ms"].as_i64().or_else(|| build["created_ms"].as_i64());
    if let Some(t) = began {
        said.push(if running {
            format!("começou {}", texto::ago(t, now))
        } else {
            format!("pedido {}", texto::ago(t, now))
        });
    }
    // On a phone the title and its state on one line, as T7 draws them, and the buttons go to the
    // foot of the page.
    let header: AnyView = if s.phone() {
        Box::new(PageHeader::new(format!("Build #{number}")).badge(jobs::status_badge(&status)).compact())
    } else {
        Box::new(
            PageHeader::new(format!("Build #{number}"))
                .badge(jobs::status_badge(&status))
                .description(said.join(" · "))
                .action(actions(s, job, number, running, false)),
        )
    };

    let machine = machine_line(s, &body, &status, now);

    let done = stages.iter().filter(|st| st["status"] == "done").count();
    let current = stages
        .iter()
        .position(|st| st["status"] == "running" || st["status"] == "failed")
        .or_else(|| stages.iter().position(|st| st["status"] == "pending"))
        .unwrap_or(stages.len().saturating_sub(1));
    let label = match stages.get(current) {
        Some(stage) => format!(
            "Estágio {} de {} · {}",
            current + 1,
            stages.len(),
            stage["name"].as_str().unwrap_or_default()
        ),
        None => "Sem estágios".to_owned(),
    };
    let share = if stages.is_empty() { 0.0 } else { done as f32 / stages.len() as f32 };
    let mut progress = ProgressBar::new(share).label(label).percent().tone(match status.as_str() {
        "failed" | "timed_out" => Tone::Danger,
        "succeeded" => Tone::Success,
        "unstable" => Tone::Warning,
        "interrupted" | "cancelled" => Tone::Neutral,
        _ => Tone::Accent,
    });
    if let Some(tests) = tests_said(&body) {
        progress = progress.detail(tests).detail_inline(true);
    }

    if s.phone() {
        // On a phone the stages are a list and the log is the page; the details stay for a wider
        // window (T7), and the buttons go to its foot.
        let main = VStack::new((tabs(s, &body, job, number),)).align(Align::Stretch).grow(1.0);
        return Box::new(
            VStack::new((
                breadcrumb,
                header,
                machine,
                progress,
                stage_list(s, &body, &stages),
                explanation(s, job, number),
                main,
                actions(s, job, number, running, true),
            ))
            .spacing(20.0)
            .padding(Insets::uniform(16.0))
            .align(Align::Stretch),
        );
    }
    // Wider, the rest of the page is panels (#1225, D-02): the stages on top, the log in the
    // center, the details and the explanation at the right, what the build left at the bottom. A
    // person moves, hides and floats them, and the arrangement is kept for the next build.
    Box::new(
        VStack::new((
            breadcrumb,
            VStack::new((header, machine)).spacing(4.0).align(Align::Stretch),
            progress,
            docked(s, &body, job, number),
        ))
        .spacing(20.0)
        .padding(super::PAGE_PADDING)
        .align(Align::Stretch)
        .grow(1.0),
    )
}

/// The line "MÁQUINA" (#1216): where the build runs, when it is expected to end, and "Por que aqui?" with
/// the comparison made when it left the queue.
fn machine_line(s: &Rc<S>, body: &Json, status: &str, now: i64) -> AnyView {
    let goes = s.placement.get();
    let candidates = goes["candidates"].as_array().cloned().unwrap_or_default();
    // One that waits for no machine in particular goes to the first that is free.
    let (machine, chosen) = match goes["machine"].as_str() {
        Some(machine) => (machine.to_owned(), candidates.iter().find(|c| c["machine"] == machine)),
        None if status == "queued" && !candidates.is_empty() => {
            ("a primeira que ficar livre".to_owned(), None)
        }
        None => return nada(),
    };
    let build = &body["build"];
    let open = s.placement_open.clone();
    let why = Popover::new(
        s.placement_open.binding(),
        Button::new("Por que aqui?")
            .icon(if open.get() { IconName::ChevronUp } else { IconName::ChevronDown })
            .style(ButtonStyle::Secondary)
            .size(ButtonSize::Small)
            .on_click(move || open.set(!open.get())),
        comparison(s, &goes, &machine, &candidates),
    )
    .min_width(if s.phone() { 320.0 } else { 520.0 });
    Box::new(
        HStack::new((
            Text::new("MÁQUINA").style(TextStyle::Caption).foreground(Semantic::InkMuted),
            Icon::new(IconName::Server).size(14.0),
            Text::new(machine.clone()).font_weight(Weight::SEMIBOLD),
            Text::new(match goes["suggestion"]["machine"].as_str() {
                Some(sooner) if chosen.is_none() => format!("terminaria antes em {sooner}"),
                _ => end_words(chosen, status, body["started_ms"].as_i64(), build["ended_ms"].as_i64(), now),
            }),
            why,
        ))
        .spacing(8.0)
        .align(Align::Center),
    )
}

/// When a build is expected to end where it is, or how far off that was once it ended.
fn end_words(
    chosen: Option<&Json>,
    status: &str,
    started: Option<i64>,
    ended: Option<i64>,
    now: i64,
) -> String {
    let known = chosen.filter(|c| c["basis"] != "unknown");
    let Some(chosen) = known else {
        return if texto::ended(status) { String::new() } else { "sem previsão ainda".to_owned() };
    };
    let of = |key: &str| chosen[key].as_i64().unwrap_or(0);
    let work = of("prep_ms") + of("steps_ms");
    match (status, started, ended) {
        ("queued", ..) => format!("termina em {}", about(of("end_ms"))),
        (_, Some(started), Some(ended)) if texto::ended(status) => {
            format!("terminou em {}, previsto {}", about(ended - started), about(work))
        }
        (_, Some(started), None) => match work - (now - started) {
            left if left > 0 => format!("termina em ~{}", about(left)),
            over => format!("passou {} do previsto", about(-over)),
        },
        _ => String::new(),
    }
}

/// "40 s", "26 min", "1 h 05 min": a time nobody needs to the second.
fn about(ms: i64) -> String {
    if ms < 120_000 {
        return texto::duration(ms);
    }
    match (ms + 30_000) / 60_000 {
        minutes if minutes < 120 => format!("{minutes} min"),
        minutes => format!("{} h {:02} min", minutes / 60, minutes % 60),
    }
}

/// Every machine a build could go to with when it would end there, and those that cannot take it with
/// why: what "Por que aqui?" opens.
fn comparison(s: &Rc<S>, goes: &Json, machine: &str, candidates: &[Json]) -> AnyView {
    let mut rows: Vec<AnyView> = Vec::new();
    for c in candidates {
        let name = c["machine"].as_str().unwrap_or_default();
        let mut why = Vec::new();
        let wait = c["wait_ms"].as_i64().unwrap_or(0);
        if wait > 0 {
            let of = c["waits_for"].as_str().map(|build| format!(" o {build}")).unwrap_or_default();
            why.push(format!("espera{of}, ~{}", about(wait)));
        }
        why.extend(c["load"].as_str().map(str::to_owned));
        if c["warm"] == true {
            why.push("cache quente".to_owned());
        }
        why.push(
            match c["basis"].as_str() {
                Some("here") => "pelos últimos builds aqui",
                Some("elsewhere") => "pelos últimos builds em outra máquina",
                Some("average") => "pela média do job",
                _ => "sem histórico: 10 min supostos",
            }
            .to_owned(),
        );
        let tone = if name == machine { Tone::Success } else { Tone::Neutral };
        let end = format!("~{}", about(c["end_ms"].as_i64().unwrap_or(0)));
        rows.push(candidate(name, Badge::new(end).tone(tone), &why.join(" · "), name == machine));
    }
    for d in goes["discarded"].as_array().into_iter().flatten() {
        rows.push(candidate(
            d["machine"].as_str().unwrap_or_default(),
            Badge::new("descartada").outline(),
            d["why"].as_str().unwrap_or_default(),
            false,
        ));
    }
    let verb = if goes["started"] == true { "Foi para" } else { "Vai para" };
    let when = if goes["started"] == true { "quando ele saiu da fila" } else { "agora" };
    let by = goes["by"].as_str().filter(|by| !by.is_empty()).unwrap_or("padrão");
    let mut notes: Vec<String> = goes["moved_from"]
        .as_str()
        .map(|from| {
            let moves = goes["moves"].as_u64().unwrap_or(1).max(1);
            format!("Movido {moves} {}: saiu de {from}.", if moves == 1 { "vez" } else { "vezes" })
        })
        .into_iter()
        .collect();
    notes
        .extend(goes["notes"].as_array().into_iter().flatten().filter_map(|n| n.as_str().map(str::to_owned)));
    let foot: AnyView = if notes.is_empty() {
        nada()
    } else {
        Box::new(Text::new(notes.join(" ")).style(TextStyle::Callout).foreground(Semantic::InkMuted))
    };
    let see = {
        let s = s.clone();
        move || {
            s.placement_open.set(false);
            // With the plugin `fleet` off there is no page of the machines: the queue lists them.
            let screens = s.screens.get();
            let there = screens.as_array().into_iter().flatten().any(|sc| sc["name"] == "machines");
            s.go(if there { Pagina::Plugin("machines".to_owned()) } else { Pagina::Fila });
        }
    };
    Box::new(
        VStack::new((
            Text::new(format!("{verb} {machine}")).style(TextStyle::Headline),
            Text::new(format!("Comparado {when}. Quem decidiu: {by}."))
                .style(TextStyle::Callout)
                .foreground(Semantic::InkMuted),
            VStack::new(rows).spacing(4.0).align(Align::Stretch),
            foot,
            HStack::new((
                Spacer::new(),
                Button::new("Ver a máquina")
                    .icon(IconName::Server)
                    .style(ButtonStyle::Secondary)
                    .size(ButtonSize::Small)
                    .on_click(see),
            )),
        ))
        .spacing(10.0)
        .align(Align::Stretch),
    )
}

/// A machine of the comparison.
fn candidate(name: &str, end: Badge, why: &str, chosen: bool) -> AnyView {
    let row = HStack::new((
        VStack::new((Text::new(name).font_weight(Weight::SEMIBOLD).truncate(),)).width(96.0),
        VStack::new((end,)).width(96.0),
        VStack::new((Text::new(why).style(TextStyle::Callout).foreground(Semantic::InkMuted),)).grow(1.0),
    ))
    .spacing(12.0)
    .align(Align::Start)
    .padding(Insets::symmetric(8.0, 12.0));
    if chosen { Box::new(row.background(Semantic::Control).corner_radius(10.0)) } else { Box::new(row) }
}

/// The panels of the page of a build, in its `DockArea`.
fn docked(s: &Rc<S>, body: &Json, job: &str, number: u64) -> AnyView {
    let build = &body["build"];
    let attachments = body["attachments"].as_array().cloned().unwrap_or_default();
    let tests = attachments.iter().filter(|a| a["kind"] == "junit").count();
    let artifacts = attachments.iter().filter(|a| a["kind"] != "junit").count();
    let plugins = body["plugins"].as_array().map_or(0, Vec::len);
    let asked = s.explanation.get();
    let explained = asked["job"] == job && asked["number"] == number;
    let mut panels = vec![
        DockPanel::new("estagios", "Estágios").icon(IconName::Workflow),
        DockPanel::new("log", "Log").icon(IconName::Terminal).kind(DockPanelKind::Document).closable(false),
        DockPanel::new("detalhes", "Detalhes").icon(IconName::Info),
    ];
    // The explanation is there for a failure the plugin explain can read, or once it was asked.
    if explained || (build["status"] == "failed" && explains(s)) {
        panels.push(DockPanel::new("explicar", "Por que falhou").icon(IconName::Sparkles));
    }
    panels.extend([
        DockPanel::new("testes", format!("Testes · {tests}")).icon(IconName::CircleCheck),
        DockPanel::new("artefatos", format!("Artefatos · {artifacts}")).icon(IconName::Package),
        DockPanel::new("parametros", "Parâmetros").icon(IconName::SlidersHorizontal),
        DockPanel::new("plugins", format!("Plugins · {plugins}")).icon(IconName::Plug),
    ]);
    let content = {
        let (s, body, job) = (s.clone(), body.clone(), job.to_owned());
        move |id: &str| -> AnyView {
            match id {
                "estagios" => stages_canvas(&s, &body),
                "log" => Box::new(
                    VStack::new((log_view(&s, &job, number).fill(),))
                        .padding(12.0)
                        .align(Align::Stretch)
                        .grow(1.0),
                ),
                "detalhes" => panel(details(&body)),
                "explicar" => panel(explanation_or_hint(&s, &job, number)),
                "testes" => panel(tests_grid(&s, &body)),
                "artefatos" => panel(artifacts_grid(&s, &body, &job, number)),
                "parametros" => panel(parameters(&body["build"]["parameters"])),
                "plugins" => panel(plugins_view(&s, &body, &job, number)),
                _ => nada(),
            }
        }
    };
    Box::new(s.doca(Arranjo::Build, panels, content, "Painéis do build"))
}

/// What a panel shows, with room around it, scrolling when it is taller than the panel.
fn panel(content: AnyView) -> AnyView {
    Box::new(ScrollView::new((VStack::new((content,)).padding(16.0).align(Align::Stretch),)).grow(1.0))
}

/// The stages on a read-only `FlowCanvas` whose cards say how each went: a click shows only that
/// stage's log.
fn stages_canvas(s: &Rc<S>, body: &Json) -> AnyView {
    let stages = body["stages"].as_array().cloned().unwrap_or_default();
    let status = body["build"]["status"].as_str().unwrap_or_default();
    let mut canvas = FlowCanvas::new(s.graph.binding())
        .execution(run_view(&stages, body["build"]["reason"].as_str(), status == "running"))
        .status_icons(true)
        .selection(s.stage_pick.binding())
        .read_only(true)
        .controls(true)
        .minimap(false)
        .label("Estágios do pipeline");
    for (i, stage) in stages.iter().enumerate() {
        let kinds = kinds_of(stage);
        canvas = canvas.kind(format!("estagio-{i}"), FlowKind::new(kind_icon(&kinds), kinds));
    }
    Box::new(canvas.hint("Clique num estágio para ver só o log dele"))
}

/// What the tests of the build say, for the bar: `812 de 1.360 testes` while they run, the
/// counts when they ended.
fn tests_said(body: &Json) -> Option<String> {
    let junit = body["attachments"].as_array()?.iter().find(|a| a["kind"] == "junit")?;
    let tests = junit["summary"]["tests"].as_u64()?;
    let failures = junit["summary"]["failures"].as_u64().unwrap_or(0);
    Some(if failures > 0 {
        format!("{tests} testes · {failures} falharam")
    } else {
        format!("{tests} testes")
    })
}

/// The stages as a list, on a phone (T7): each with how it went and its time; a tap shows only
/// its log.
fn stage_list(s: &Rc<S>, body: &Json, stages: &[Json]) -> AnyView {
    let rows: Vec<AnyView> = stages
        .iter()
        .enumerate()
        .map(|(i, stage)| -> AnyView {
            let name = stage["name"].as_str().unwrap_or_default().to_owned();
            // The icon says how it went, and the line says it in words to a screen reader.
            let icon = match stage["status"].as_str() {
                Some("done") => IconName::CircleCheck,
                Some("running") => IconName::LoaderCircle,
                Some("failed") => IconName::CircleAlert,
                _ => kind_icon(&kinds_of(stage)),
            };
            let state = texto::stage_words(stage["status"].as_str().unwrap_or_default());
            let took = stage_time(body, &name).map(texto::duration).unwrap_or_default();
            let pick = {
                let (s, id) = (s.clone(), format!("estagio-{i}"));
                move || s.stage_pick.set(FlowSelection { nodes: vec![id.clone()], edges: Vec::new() })
            };
            let tone = match stage["status"].as_str() {
                Some("done") => Tone::Success,
                Some("running") => Tone::Accent,
                Some("failed") => Tone::Danger,
                _ => Tone::Neutral,
            };
            // One line, as the board draws it: the time when it has one, else the state in words.
            let end = if took.is_empty() { state.to_owned() } else { took };
            Box::new(ListItem::new(name).icon(icon).tone(tone).trailing(end).on_click(pick))
        })
        .collect();
    Box::new(List::new(rows).compact())
}

/// Whether the plugin `explain` is on in the server: the button that explains a failure needs it.
fn explains(s: &Rc<S>) -> bool {
    s.server.get()["plugins_on"].as_array().is_some_and(|on| on.iter().any(|p| p == "explain"))
}

/// Asks the server to explain the failure of `job #number` with the local AI (#942): the plugin
/// `explain` runs the model outside the server and keeps the answer with the build, so a second
/// ask gives the one kept at once.
fn explain(s: &Rc<S>, job: &str, number: u64) {
    s.explanation.set(json!({ "job": job, "number": number, "state": "gerando" }));
    // The panel of the explanation comes forward, where it is (#1225).
    s.arranjo(Arranjo::Build).update(|layout| {
        layout.activate("explicar");
    });
    let path = format!("/api/ci/build/explain?job={}&number={number}", encode(job));
    let (job, kept) = (job.to_owned(), s.explanation.clone());
    s.send(&path, &json!({}), move |_, status, body| {
        let state = if status == 200 { "pronta" } else { "erro" };
        kept.set(json!({
            "job": job, "number": number, "state": state,
            "texto": body["texto"], "modelo": body["modelo"], "ms": body["ms"], "message": body["message"],
        }));
    });
}

/// `text` as the value of a query.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// The explanation of this build, above the tabs (T2 of D-01): a card with the text, the model and
/// how long it took; while the model writes it, a line that says so; nothing for another build.
fn explanation(s: &Rc<S>, job: &str, number: u64) -> AnyView {
    let asked = s.explanation.get();
    if asked["job"] != job || asked["number"] != number {
        return nada();
    }
    let body: AnyView = match asked["state"].as_str() {
        Some("gerando") => Box::new(
            HStack::new((
                Spinner::new(),
                Text::new("A IA local está lendo o resumo do build. Isso pode levar alguns minutos.")
                    .style(TextStyle::Callout)
                    .foreground(Semantic::InkMuted),
            ))
            .spacing(8.0)
            .align(Align::Center),
        ),
        Some("pronta") => {
            let model = asked["modelo"].as_str().unwrap_or("modelo local");
            let seconds =
                asked["ms"].as_u64().map_or_else(String::new, |ms| format!(" · {} s", ms.div_ceil(1000)));
            Box::new(
                VStack::new((
                    Text::new(asked["texto"].as_str().unwrap_or_default().trim().to_owned()),
                    Text::new(format!("{model}{seconds} · gerada na máquina, sem enviar nada para fora"))
                        .style(TextStyle::Caption)
                        .foreground(Semantic::InkMuted),
                ))
                .spacing(8.0)
                .align(Align::Stretch),
            )
        }
        _ => Box::new(
            Alert::new(
                "Não deu para explicar",
                asked["message"].as_str().unwrap_or("o servidor não respondeu"),
            )
            .tone(Tone::Danger)
            .compact(),
        ),
    };
    Box::new(Card::new(
        VStack::new((
            HStack::new((
                Icon::new(IconName::Sparkles).size(16.0).color(Semantic::Accent),
                Text::new("Por que falhou").style(TextStyle::Headline),
            ))
            .spacing(8.0)
            .align(Align::Center),
            body,
        ))
        .spacing(10.0)
        .align(Align::Stretch),
    ))
}

/// The panel of the explanation: the explanation once asked, else what the button does.
fn explanation_or_hint(s: &Rc<S>, job: &str, number: u64) -> AnyView {
    let asked = s.explanation.get();
    if asked["job"] == job && asked["number"] == number {
        return explanation(s, job, number);
    }
    Box::new(
        Text::new("Explicar a falha, no alto da página, pede à IA local o porquê deste build ter falhado.")
            .style(TextStyle::Callout)
            .foreground(Semantic::InkMuted),
    )
}

/// Repetir (R) and, while it runs, Cancelar (⌘ .), for those who may act on builds. On a phone
/// they go under the page, as wide as it and 48 pt tall (T7). A build that failed has also
/// Explicar a falha, when the plugin `explain` is on (#942).
fn actions(s: &Rc<S>, job: &str, number: u64, running: bool, phone: bool) -> AnyView {
    if !s.runs() {
        return nada();
    }
    let again = {
        let (s, job) = (s.clone(), job.to_owned());
        move || {
            let job = job.clone();
            s.send("/api/ci/rebuild", &json!({ "job": job, "number": number }), move |s, status, body| {
                match body["number"].as_u64().filter(|_| status == 200) {
                    Some(new) => {
                        s.message.set(format!("Build #{new} pedido, repetindo o #{number}."));
                        s.go(Pagina::Build(job.clone(), new));
                    }
                    None => s.message.set(body["message"].as_str().unwrap_or("não repetiu").to_owned()),
                }
            });
        }
    };
    let cancel = {
        let (s, job) = (s.clone(), job.to_owned());
        move || {
            let (asked, job) = (s.clone(), job.clone());
            s.confirm.ask(
                format!("Cancelar o build #{number}?"),
                "O processo e todos os filhos param agora. A pasta do build é apagada, mesmo que ele já tenha falhado.",
                "Cancelar build",
                move || {
                    let job = job.clone();
                    asked.send("/api/ci/cancel", &json!({ "job": job, "number": number }), move |s, status, body| {
                        if status == 200 {
                            s.message.set(format!("Build #{number} cancelado."));
                            s.reload_build(&job, number);
                        } else {
                            s.message.set(body["message"].as_str().unwrap_or("não cancelou").to_owned());
                        }
                    });
                },
            );
        }
    };
    if phone {
        let mut buttons: Vec<AnyView> = Vec::new();
        if running {
            buttons.push(Box::new(
                Button::new("Cancelar build")
                    .icon(IconName::Square)
                    .style(ButtonStyle::Danger)
                    .size(ButtonSize::Large)
                    .full_width()
                    .on_click(cancel),
            ));
        }
        buttons.push(Box::new(
            Button::new("Repetir")
                .icon(IconName::RotateCcw)
                .style(ButtonStyle::Secondary)
                .size(ButtonSize::Large)
                .full_width()
                .on_click(again),
        ));
        return Box::new(VStack::new(buttons).spacing(12.0).align(Align::Stretch));
    }
    let repeat =
        Button::new("Repetir").icon(IconName::RotateCcw).style(ButtonStyle::Secondary).on_click(again);
    let failed = s.build.get()["build"]["status"] == "failed";
    if failed && explains(s) {
        let (s, job) = (s.clone(), job.to_owned());
        let generating = s.explanation.get()["state"] == "gerando";
        let ask = Button::new("Explicar a falha")
            .icon(IconName::Sparkles)
            .style(ButtonStyle::Secondary)
            .disabled(generating)
            .on_click(move || explain(&s, &job, number));
        return Box::new(HStack::new((ask, repeat)).spacing(8.0));
    }
    if running {
        Box::new(
            HStack::new((
                repeat,
                Button::new("Cancelar").icon(IconName::Square).style(ButtonStyle::Danger).on_click(cancel),
            ))
            .spacing(8.0),
        )
    } else {
        Box::new(repeat)
    }
}

/// The log of the build as it comes, with the tones of `PASS`, `SLOW`, `FAIL` and `RUN`.
fn log_view(s: &Rc<S>, job: &str, number: u64) -> LogView {
    LogView::new(s.log.clone())
        .follow_end(true)
        .searchable(true)
        .keyword("PASS", Tone::Success)
        .keyword("SLOW", Tone::Warning)
        .keyword("FAIL", Tone::Danger)
        .keyword("RUN", Tone::Accent)
        .only_section(s.stage_only.binding())
        .download(format!("{}-{number}.log", job.replace('/', "-")))
        .label("Log do build")
        // On a phone only the lines, as T7 draws them.
        .controls(!s.phone())
        .line_numbers(!s.phone())
}

/// The results of the tests the build left.
fn tests_grid(s: &Rc<S>, body: &Json) -> AnyView {
    let attachments = body["attachments"].as_array().cloned().unwrap_or_default();
    let tests: Vec<&Json> = attachments.iter().filter(|a| a["kind"] == "junit").collect();
    attachment_grid(s, &tests, "Nenhum resultado de teste. O plugin junit põe os seus aqui.")
}

/// What the build left, the summary for sessions of AI (#941) first.
fn artifacts_grid(s: &Rc<S>, body: &Json, job: &str, number: u64) -> AnyView {
    let attachments = body["attachments"].as_array().cloned().unwrap_or_default();
    let summary_row = json!({
        "name": "resumo.md (para IA)",
        "mime": "text/markdown",
        "summary": "o que falhou, as últimas linhas, os testes e os diagnósticos; rpw resumo JOB NUMERO",
        "url": s.client.url_of(&format!("/api/ci/build/summary?job={}&number={number}&format=md", escaped(job))),
    });
    let mut artifacts: Vec<&Json> = vec![&summary_row];
    artifacts.extend(attachments.iter().filter(|a| a["kind"] != "junit"));
    attachment_grid(s, &artifacts, "Nenhum artefato. O plugin artifacts põe os seus aqui.")
}

/// The plugins of the build, with what each puts on the page.
fn plugins_view(s: &Rc<S>, body: &Json, job: &str, number: u64) -> AnyView {
    let plugins: Vec<String> = body["plugins"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_str().map(str::to_owned))
        .collect();
    let mut parts: Vec<AnyView> = vec![Box::new(
        HStack::new(plugins.iter().map(|p| Badge::new(p.clone())).collect::<Vec<_>>()).spacing(8.0).wrap(),
    )];
    for screen in s.screens.get().as_array().into_iter().flatten().filter(|sc| sc["kind"] == "build_tab") {
        let caption = screen["caption"].as_str().unwrap_or_default().to_owned();
        parts.push(Box::new(Text::new(caption).style(TextStyle::Headline)));
        parts.push(plugin::screen_view(s, screen, Some((job, number))));
    }
    Box::new(VStack::new(parts).spacing(12.0).align(Align::Stretch))
}

/// The tabs of a phone (T7): the log, the tests, the artifacts and the parameters.
fn tabs(s: &Rc<S>, body: &Json, job: &str, number: u64) -> AnyView {
    Box::new(
        Tabs::new(s.build_tab.binding())
            .tab("Log", log_view(s, job, number).height(326.0))
            .tab("Testes", tests_grid(s, body))
            .tab("Artefatos", artifacts_grid(s, body, job, number))
            .tab("Parâmetros", parameters(&body["build"]["parameters"])),
    )
}

/// What a build left, in a grid, with the address that downloads each.
fn attachment_grid(s: &S, attachments: &[&Json], empty: &str) -> AnyView {
    if attachments.is_empty() {
        let (title, why) = empty.split_once(". ").unwrap_or((empty, ""));
        return Box::new(EmptyState::new(title.to_owned()).icon(IconName::Inbox).description(why.to_owned()));
    }
    let rows: Vec<Vec<ravenrs::prelude::Value>> = attachments
        .iter()
        .map(|a| {
            let id = a["id"].as_i64().unwrap_or(0);
            vec![
                a["name"].as_str().unwrap_or_default().to_owned().into(),
                a["mime"].as_str().unwrap_or_default().to_owned().into(),
                a["size"].as_u64().map(texto::bytes).unwrap_or_default().into(),
                summary(&a["summary"]).into(),
                a["url"]
                    .as_str()
                    .map_or_else(|| s.client.url_of(&format!("/api/ci/attachment?id={id}")), str::to_owned)
                    .into(),
            ]
        })
        .collect();
    let grid = DataGrid::new(
        GridData::new(rows),
        [
            GridColumn::text("Nome").fill(),
            GridColumn::text("Tipo").width(150.0),
            GridColumn::text("Tamanho").width(100.0),
            GridColumn::text("Resumo").width(220.0),
            GridColumn::text("Endereço").width(260.0),
        ],
    )
    .empty_text(empty);
    // In a panel of the DockArea the grid takes the panel; on a phone it has a height of its own.
    Box::new(if s.phone() { grid.height(260.0) } else { grid })
}

/// A summary of an attachment in one line: `tests: 812 · failures: 0`.
fn summary(value: &Json) -> String {
    match value {
        Json::Object(fields) => {
            fields.iter().map(|(k, v)| format!("{k}: {}", plain(v))).collect::<Vec<_>>().join(" · ")
        }
        Json::Null => String::new(),
        other => plain(other),
    }
}

fn plain(value: &Json) -> String {
    match value {
        Json::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The values the build was asked with.
fn parameters(values: &Json) -> AnyView {
    let rows: Vec<PropertyRow> = values
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, value)| PropertyRow::new(name.clone(), plain(value)))
        .collect();
    if rows.is_empty() {
        return Box::new(Text::new("Este build não tem parâmetros.").foreground(Semantic::InkMuted));
    }
    Box::new(VStack::new(rows).spacing(4.0).align(Align::Stretch))
}

/// What the build left running at its end and what was done with it (#964); nothing when it left none.
fn leftovers_view(body: &Json) -> AnyView {
    let left = body["attachments"].as_array().into_iter().flatten().find(|one| one["kind"] == "processos");
    let Some(left) = left.map(|one| &one["summary"]) else { return nada() };
    let mut lines = vec![left["words"].as_str().unwrap_or_default().to_owned()];
    let names = left["processes"].as_array();
    lines.extend(names.into_iter().flatten().filter_map(|one| one.as_str().map(str::to_owned)));
    Box::new(Alert::new("O build deixou processos rodando", lines.join("\n")).tone(Tone::Warning).compact())
}

/// The details of the build, in their panel: the agent, the lock, the folder, the status on the pull request,
/// how it went and why it did not pass, and the plugins of the build.
fn details(body: &Json) -> AnyView {
    let build = &body["build"];
    let plugins: Vec<String> = body["plugins"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_str().map(str::to_owned))
        .collect();
    // The rows T2 draws: the agent, the lock, the folder and the status on the pull request; the
    // state, the trigger and the time are in the header.
    let mut rows = vec![PropertyRow::new(
        "Agente",
        build["worker"].as_str().map(jobs::agent_words).unwrap_or_else(|| "—".to_owned()),
    )];
    if plugins.iter().any(|p| p == "lock") {
        rows.push(PropertyRow::new("Trava", "pelo plugin lock"));
    }
    rows.push(PropertyRow::new("Workspace", "apagado no fim"));
    if plugins.iter().any(|p| p == "github" || p == "azure-devops") {
        rows.push(PropertyRow::new(
            "Status no PR",
            texto::status_words(build["status"].as_str().unwrap_or_default()),
        ));
    }
    if let Some(origin) = build["origin"].as_u64() {
        rows.push(PropertyRow::new("Repete", format!("o build #{origin}")));
    }
    if build["joined"].as_u64().unwrap_or(0) > 0 {
        rows.push(PropertyRow::new("Pedidos juntados", build["joined"].as_u64().unwrap_or(0).to_string()));
    }
    let reason: AnyView = match build["reason"].as_str() {
        Some(why) => Box::new(Alert::new("Por que não passou", why).tone(Tone::Danger).compact()),
        None => nada(),
    };
    Box::new(
        VStack::new((
            VStack::new(rows).spacing(12.0).align(Align::Stretch),
            VStack::new(activity_rows(body)).spacing(12.0).align(Align::Stretch),
            reason,
            leftovers_view(body),
            usage_view(body),
        ))
        .spacing(12.0)
        .align(Align::Stretch),
    )
}
