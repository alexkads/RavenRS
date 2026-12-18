//! The update of the server on the panel (#1168), as the board A-01 draws it: the line on the status bar
//! when there is a newer version, its news, the card of "Fila e agentes" with each part of the update, and
//! what stays on the screen while the server restarts.
//!
//! The server says everything here (`rpw_core::update`): the panel reads `GET /api/ci/update` and draws
//! it. Only who administers sees the line and the buttons; the notice of the restart is for everybody.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ravenrs::prelude::*;
use ravenrs_app_remote::LiveState;
use serde_json::{Value as Json, json};

use super::{Pagina, S, nada};
use crate::texto;

/// Where the version somebody said "Agora não" to is kept.
const SEEN: &str = "atualizacao-vista.txt";
/// How often the server is asked whether it is back, while it restarts.
const BACK_EVERY: f64 = 2.0;
/// How often the update going on is read again with no live channel.
const WITHOUT_LIVE: f64 = 5.0;
/// How long a restart may take before the screen says what to look at.
const LONG: f64 = 120.0;
/// Where the issues of a version are.
const ISSUES: &str = "https://github.com/alexkads/RavenRS/issues";

/// What the screens of the update keep.
pub(super) struct Estado {
    view: State<Json>,
    notes_open: State<bool>,
    note: State<usize>,
    error: State<String>,
    /// The version somebody said "Agora não" to; `None` until it is read from the storage.
    seen: State<Option<String>>,
    /// The version that was running when the restart began.
    before: RefCell<Option<String>>,
    began: Cell<f64>,
    asked: Cell<f64>,
    links: RefCell<Option<Links>>,
}

impl Default for Estado {
    fn default() -> Self {
        Self {
            view: State::new(Json::Null),
            notes_open: State::new(false),
            note: State::new(0),
            error: State::new(String::new()),
            seen: State::new(None),
            before: RefCell::new(None),
            began: Cell::new(0.0),
            asked: Cell::new(0.0),
            links: RefCell::new(None),
        }
    }
}

fn text<'a>(value: &'a Json, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

impl S {
    /// Takes what the live channel says of the update. The restart may come before the answer of the
    /// server, so its word is enough.
    pub(super) fn heard_update(self: &Rc<Self>, event: &Json) {
        if event["status"] == "restarting" {
            let version = text(&self.atualizacao.view.get(), "version").to_owned();
            if !version.is_empty() {
                self.atualizacao.before.borrow_mut().get_or_insert(version);
            }
        }
        self.load_update();
    }

    /// Reads where the update is. A server that does not answer is said by the live channel, not here.
    pub(super) fn load_update(self: &Rc<Self>) {
        let s = self.clone();
        self.client.get_json("/api/ci/update", move |answer| {
            if let Ok((200, view)) = answer {
                s.take_update(view);
            }
            s.wake();
        });
    }

    fn take_update(self: &Rc<Self>, view: Json) {
        let version = text(&view, "version").to_owned();
        if view["status"] == "restarting" {
            self.atualizacao.before.borrow_mut().get_or_insert(version);
        } else if let Some(before) = self.atualizacao.before.take() {
            self.back_from_restart(&before, &version);
        }
        self.atualizacao.view.set(view);
    }

    /// The server is back: it says with which version, and the screens are read again.
    fn back_from_restart(self: &Rc<Self>, before: &str, version: &str) {
        if before == version {
            self.toasts.show("O servidor voltou", format!("Ele segue na {version}."), Tone::Warning);
        } else {
            let s = self.clone();
            let extras = ToastExtras::new().action("Novidades", move || s.open_news());
            self.toasts.show_with(format!("Atualizado para {version}"), "", Tone::Success, 12.0, extras);
        }
        self.read_shell(false);
        self.go(self.page.get());
    }

    /// Opens the news of the newest version, and how to get it.
    pub(super) fn open_news(&self) {
        self.atualizacao.note.set(0);
        self.atualizacao.error.set(String::new());
        self.atualizacao.notes_open.set(true);
    }

    /// The version somebody already said "Agora não" to.
    fn seen_version(&self) -> String {
        if let Some(seen) = self.atualizacao.seen.get() {
            return seen;
        }
        let kept = self.storage.borrow().read(SEEN).ok().flatten();
        let seen = kept.and_then(|bytes| String::from_utf8(bytes).ok()).unwrap_or_default();
        self.atualizacao.seen.set(Some(seen.clone()));
        seen
    }

    fn not_now(&self, version: &str) {
        let _ = self.storage.borrow().write(SEEN, version.as_bytes());
        self.atualizacao.seen.set(Some(version.to_owned()));
        self.atualizacao.notes_open.set(false);
    }

    /// The newer version there is, for who administers, until somebody says "Agora não".
    pub(super) fn version_to_get(&self) -> Option<String> {
        let view = self.atualizacao.view.get();
        let version = view["latest"]["version"].as_str().filter(|_| self.admin())?;
        (view["status"] == "available" && self.seen_version() != version).then(|| version.to_owned())
    }

    fn ask_update(self: &Rc<Self>, path: &str, body: &Json, done: impl FnOnce(&Rc<S>) + 'static) {
        self.send(path, body, move |s, status, body| {
            if status == 200 {
                done(s);
            } else {
                let why = super::said(&body);
                if s.atualizacao.notes_open.get() {
                    s.atualizacao.error.set(why);
                } else {
                    s.toasts.show("Não deu certo", why, Tone::Danger);
                }
            }
            s.load_update();
            s.load_occupancy();
        });
    }

    /// Asks for the update, and goes where it is followed.
    fn start_update(self: &Rc<Self>) {
        self.ask_update("/api/ci/update", &json!({}), |s| {
            s.atualizacao.notes_open.set(false);
            s.go(Pagina::Fila);
        });
    }

    /// While the server restarts, asks whether it is back, with or without the live channel. With no live
    /// channel, the update going on is asked for too.
    pub(super) fn follow_restart(self: &Rc<Self>, cx: &mut BuildCx<'_>) {
        if self.atualizacao.links.borrow().is_none() {
            *self.atualizacao.links.borrow_mut() = Some(cx.links());
        }
        let now = cx.now();
        let every = if self.atualizacao.before.borrow().is_some() {
            BACK_EVERY
        } else {
            self.atualizacao.began.set(now);
            let status = self.atualizacao.view.get()["status"].as_str().unwrap_or_default().to_owned();
            let under_way = matches!(status.as_str(), "queued" | "installing" | "ready");
            if !under_way || matches!(self.live_state(), Some(LiveState::Connected)) {
                return;
            }
            WITHOUT_LIVE
        };
        if now - self.atualizacao.asked.get() >= every {
            self.atualizacao.asked.set(now);
            self.load_update();
            if self.page.get() == Pagina::Fila {
                self.load_occupancy();
            }
        }
        cx.wake_at(self.atualizacao.asked.get() + every);
    }
}

/// The notice over every page while the server restarts; nothing otherwise.
pub(super) fn restarting_notice(s: &Rc<S>, now: f64) -> Option<AnyView> {
    s.atualizacao.before.borrow().as_ref()?;
    let notice = if now - s.atualizacao.began.get() > LONG {
        Alert::new(
            "O servidor não voltou",
            "Já passou de 2 minutos. Na máquina dele, veja o serviço com rpw servico estado.",
        )
        .tone(Tone::Danger)
    } else {
        Alert::new(
            "O servidor está reiniciando",
            "Esta tela volta sozinha em alguns segundos. Os builds nos agentes continuam rodando.",
        )
        .tone(Tone::Accent)
    };
    Some(Box::new(VStack::new((notice,)).align(Align::Stretch).padding(Insets {
        top: 24.0,
        right: 32.0,
        bottom: 0.0,
        left: 32.0,
    })))
}

/// What the middle of the status bar says of the update, with what to do about it, for who administers.
pub(super) fn on_the_bar(s: &Rc<S>) -> Option<(Vec<AnyView>, Tone)> {
    let view = s.atualizacao.view.get();
    let latest = text(&view["latest"], "version").to_owned();
    if s.atualizacao.before.borrow().is_some() {
        let line = StatusBar::text(format!("Reiniciando na versão {latest}")).truncate().grow(1.0);
        return Some((vec![Box::new(Dot::new().tone(Tone::Warning)), Box::new(line)], Tone::Warning));
    }
    if !s.admin() {
        return None;
    }
    let see = |label: &str| -> AnyView {
        let s = s.clone();
        Box::new(StatusBar::action(label).on_click(move || s.go(Pagina::Fila)))
    };
    let news = |label: &str| -> AnyView {
        let s = s.clone();
        Box::new(StatusBar::action(label).on_click(move || s.open_news()))
    };
    let (words, actions, tone) = match text(&view, "status") {
        "available" => {
            s.version_to_get()?;
            let actions = match (view["can_update"] == true, view["command"].is_string()) {
                (true, _) => vec![news("Novidades"), news("Atualizar")],
                (false, true) => vec![news("Como atualizar")],
                (false, false) => vec![news("Novidades")],
            };
            (format!("Versão {latest} disponível"), actions, Tone::Accent)
        }
        "queued" | "installing" => (format!("Atualizando para {latest}"), vec![see("Ver")], Tone::Accent),
        "ready" => (format!("A versão {latest} está pronta"), vec![see("Ver")], Tone::Accent),
        "failed" if s.seen_version() != latest => {
            ("A atualização falhou".to_owned(), vec![see("Ver")], Tone::Danger)
        }
        _ => return None,
    };
    let mut line: Vec<AnyView> =
        vec![Box::new(Dot::new().tone(tone)), Box::new(StatusBar::text(words).truncate())];
    line.extend(actions);
    Some((line, tone))
}

/// One version, as the dialog of the news shows it.
fn note_of(s: &Rc<S>, release: &Json, running: &str, newest: bool) -> ReleaseNote {
    let version = text(release, "version").to_owned();
    let news: Vec<String> = release["news"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .map(str::to_owned)
        .collect();
    let mut note = ReleaseNote::new(format!("Versão {version}"), text(release, "title")).changes(news);
    if let Some((year, rest)) = release["date"].as_str().and_then(|date| date.split_once('-')) {
        let date = match rest.split_once('-') {
            Some((month, day)) => format!("{day}/{month}/{year}"),
            None => format!("{rest}/{year}"),
        };
        note = note.date(date);
    }
    if !text(release, "why").is_empty() {
        note = note.section("Por que atualizar", text(release, "why"));
    }
    let issues = release["issues"].as_array().into_iter().flatten().filter_map(Json::as_u64);
    note = note.links(
        "Issues resolvidas",
        issues
            .map(|issue| {
                let s = s.clone();
                (format!("#{issue}"), move || {
                    if let Some(links) = s.atualizacao.links.borrow().as_ref() {
                        links.open(&format!("{ISSUES}/{issue}"));
                    }
                })
            })
            .collect::<Vec<_>>(),
    );
    if version == running {
        note = note.badge("A sua", Tone::Neutral);
    } else if newest {
        note = note.badge("Nova", Tone::Accent);
    }
    note
}

/// The dialog of the news: what each version brought, what updating does with what runs now, and the
/// button, or the command of the system's package.
pub(super) fn dialog(s: &Rc<S>) -> AnyView {
    let estado = &s.atualizacao;
    if !estado.notes_open.get() {
        return nada();
    }
    let view = estado.view.get();
    let running = text(&view, "version").to_owned();
    let latest = text(&view["latest"], "version").to_owned();
    let mut releases: Vec<&Json> = view["history"].as_array().into_iter().flatten().collect();
    if releases.is_empty() && view["latest"].is_object() {
        releases.push(&view["latest"]);
    }
    let title = if latest.is_empty() {
        format!("Novidades da versão {running}")
    } else {
        format!("Novidades da versão {latest}")
    };
    let mut content: Vec<AnyView> = Vec::new();
    if releases.is_empty() {
        content.push(Box::new(
            Text::new("O servidor ainda não leu as novidades.").foreground(Semantic::InkMuted),
        ));
    } else {
        let notes = releases
            .iter()
            .enumerate()
            .map(|(i, release)| note_of(s, release, &running, i == 0 && !latest.is_empty()))
            .collect();
        content.push(Box::new(ReleaseNotes::new(notes, estado.note.binding()).height(340.0)));
    }
    let can = view["can_update"] == true && s.admin();
    if can {
        let busy = s.occupancy.get()["builds"]
            .as_array()
            .map_or(0, |builds| builds.iter().filter(|b| b["status"] == "running").count());
        let wait = match busy {
            0 => "nada roda agora".to_owned(),
            1 => "espera o build que roda".to_owned(),
            n => format!("espera os {n} que rodam"),
        };
        content.push(Box::new(Alert::new(
            "O que acontece ao atualizar",
            format!(
                "A versão é compilada neste servidor, com prioridade baixa. Depois ele para de pegar \
                 builds, {wait} e reinicia em segundos. A fila fica guardada."
            ),
        )));
    } else if let Some(command) = view["command"].as_str() {
        content.push(Box::new(
            VStack::new((
                Text::new("Este servidor foi instalado pelo pacote do sistema").style(TextStyle::Headline),
                CodeBlock::new(command),
                Text::new("Rode na máquina do servidor. Ele volta sozinho e a fila continua.")
                    .style(TextStyle::Caption)
                    .foreground(Semantic::InkMuted),
            ))
            .spacing(8.0)
            .align(Align::Stretch),
        ));
    }
    let error = estado.error.get();
    if !error.is_empty() {
        content.push(Box::new(Alert::message(error).tone(Tone::Danger)));
    }
    let mut dialog = Dialog::new(estado.notes_open.binding(), title)
        .width(760.0)
        .content(VStack::new(content).spacing(16.0).align(Align::Stretch));
    if !latest.is_empty() {
        dialog = dialog.description(format!("Você usa a {running}."));
    }
    if view["status"] == "available" && s.admin() {
        let (later, version) = (s.clone(), latest.clone());
        dialog = dialog.action(
            Button::new("Agora não").style(ButtonStyle::Ghost).on_click(move || later.not_now(&version)),
        );
    }
    if can {
        let s = s.clone();
        dialog = dialog.action(
            Button::new(format!("Atualizar para {latest}"))
                .icon(IconName::Rocket)
                .on_click(move || s.start_update()),
        );
    } else {
        let s = s.clone();
        dialog = dialog.action(
            Button::new("Fechar")
                .style(ButtonStyle::Secondary)
                .on_click(move || s.atualizacao.notes_open.set(false)),
        );
    }
    Box::new(dialog)
}

/// A part of the update, with how it is.
fn part_row(part: &Json) -> AnyView {
    let (icon, tone): (AnyView, Semantic) = match text(part, "state") {
        "done" => (Box::new(Icon::new(IconName::Check).color(Semantic::Success)), Semantic::Ink),
        "now" => (Box::new(Spinner::new()), Semantic::Ink),
        "failed" => (Box::new(Icon::new(IconName::CircleX).color(Semantic::Danger)), Semantic::Ink),
        _ => (Box::new(Icon::new(IconName::Clock).color(Semantic::InkMuted)), Semantic::InkMuted),
    };
    Box::new(
        HStack::new((
            icon,
            VStack::new((
                Text::new(text(part, "title")).foreground(tone),
                Text::new(text(part, "detail")).style(TextStyle::Caption).foreground(Semantic::InkMuted),
            ))
            .spacing(2.0)
            .grow(1.0),
        ))
        .spacing(10.0)
        .align(Align::Start),
    )
}

/// The card of "Fila e agentes" with the update going on, or the one that failed, for who administers.
pub(super) fn card(s: &Rc<S>) -> Option<AnyView> {
    let view = s.atualizacao.view.get();
    let parts: Vec<AnyView> = view["parts"].as_array().into_iter().flatten().map(part_row).collect();
    let latest = text(&view["latest"], "version").to_owned();
    let (status, running) = (text(&view, "status"), text(&view, "version"));
    if parts.is_empty() || !s.admin() || (status == "failed" && s.seen_version() == latest) {
        return None;
    }
    let by = view["asked_by"].as_str().map(|by| format!("Pedido por {by}. ")).unwrap_or_default();
    let (title, words) = match status {
        "failed" => (
            format!("A atualização para {latest} falhou"),
            format!("O servidor continua na {running} e a fila seguiu andando. Nada foi trocado."),
        ),
        "ready" => {
            let words = match view["restart_ms"].as_i64() {
                Some(at) => format!(
                    "{by}A fila segue andando. A partir das {} ele espera os builds e reinicia.",
                    texto::clock(at)
                ),
                None if view["can_restart"] != true => {
                    "Reinicie o servidor para usá-la: nada o traz de volta sozinho.".to_owned()
                }
                None if view["holds_queue"] != true => {
                    format!("{by}A fila segue andando. Ele reinicia quando nada estiver rodando.")
                }
                None => format!(
                    "{by}Reinicia sozinho quando os builds terminarem. Nenhum build novo começa até lá."
                ),
            };
            (format!("A versão {latest} está pronta"), words)
        }
        "restarting" => (format!("Reiniciando na versão {latest}"), "Volta em alguns segundos.".to_owned()),
        _ => (
            format!("Atualizando para {latest}"),
            format!("{by}Os builds continuam normalmente enquanto compila."),
        ),
    };
    let mut actions: Vec<AnyView> = Vec::new();
    let job = "rpw/atualizar";
    if let Some(number) = view["number"].as_u64() {
        let log = s.clone();
        actions.push(Box::new(
            Button::new("Ver o log")
                .icon(IconName::FileText)
                .style(ButtonStyle::Secondary)
                .on_click(move || log.go(Pagina::Build(job.to_owned(), number))),
        ));
        if matches!(status, "queued" | "installing") {
            let s = s.clone();
            actions.push(Box::new(Button::new("Cancelar").style(ButtonStyle::Ghost).on_click(move || {
                s.ask_update("/api/ci/cancel", &json!({ "job": job, "number": number }), |s| {
                    s.message.set("A atualização foi cancelada: nada mudou no servidor.".to_owned());
                });
            })));
        }
    }
    if view["can_restart"] == true {
        actions.push(later_menu(s));
        let s = s.clone();
        actions.push(Box::new(
            Button::new("Reiniciar agora…")
                .icon(IconName::Power)
                .style(ButtonStyle::Secondary)
                .on_click(move || ask_restart(&s)),
        ));
    }
    if status == "failed" {
        let (close, version) = (s.clone(), latest.clone());
        actions.push(Box::new(
            Button::new("Fechar").style(ButtonStyle::Ghost).on_click(move || close.not_now(&version)),
        ));
        let s = s.clone();
        actions.push(Box::new(
            Button::new("Tentar de novo").icon(IconName::RefreshCw).on_click(move || s.start_update()),
        ));
    }
    // Only the last lines: the whole log is the build's.
    let log: AnyView = match view["log"].as_str().filter(|_| status == "failed") {
        Some(log) => {
            let lines: Vec<&str> = log.lines().collect();
            let last = lines[lines.len().saturating_sub(6)..].join("\n");
            Box::new(Text::new(last).style(TextStyle::Caption).mono())
        }
        None => nada(),
    };
    let columns = if s.narrow() { 1 } else { 4 };
    Some(Box::new(
        Card::new(
            VStack::new((
                HStack::new((
                    VStack::new((
                        Text::new(title).style(TextStyle::Headline),
                        Text::new(words).foreground(Semantic::InkMuted),
                    ))
                    .spacing(4.0)
                    .grow(1.0),
                    HStack::new(actions).spacing(8.0).align(Align::Center),
                ))
                .spacing(16.0)
                .align(Align::Center)
                .wrap(),
                Grid::new(columns, parts).spacing(16.0),
                log,
            ))
            .spacing(16.0)
            .align(Align::Stretch),
        )
        .padding(20.0),
    ))
}

/// When to restart instead: the queue goes on until then.
fn later_menu(s: &Rc<S>) -> AnyView {
    // Until 11 at night on the clock of the server.
    let now = s.occupancy.get()["now_ms"].as_i64().unwrap_or(0) + texto::offset();
    let night = (23 * 60 - now.div_euclid(60_000).rem_euclid(24 * 60)).rem_euclid(24 * 60);
    let mut menu = DropdownMenu::new("Adiar").icon(IconName::Clock).style(ButtonStyle::Ghost);
    for (words, minutes) in
        [("Quando nada estiver rodando", None), ("Daqui a 2 horas", Some(120)), ("Às 23:00", Some(night))]
    {
        let s = s.clone();
        menu = menu.item(MenuItem::new(words).on_select(move || {
            let body = minutes.map_or_else(|| json!({}), |minutes| json!({ "minutes": minutes }));
            s.ask_update("/api/ci/update/postpone", &body, |s| {
                s.message.set("Reinício adiado: a fila volta a andar.".to_owned());
            });
        }));
    }
    Box::new(menu)
}

/// Asks before a restart with builds in the middle, saying which and what happens to each.
fn ask_restart(s: &Rc<S>) {
    let occupancy = s.occupancy.get();
    let own: Vec<&str> = occupancy["executors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|executor| executor["name"].as_str())
        .collect();
    let running = occupancy["builds"].as_array().into_iter().flatten().filter(|b| b["status"] == "running");
    let (here, there): (Vec<&Json>, Vec<&Json>) =
        running.partition(|build| own.contains(&text(build, "worker")));
    let names = |builds: &[&Json]| {
        let names: Vec<String> = builds
            .iter()
            .map(|b| format!("{} #{}", text(b, "job"), b["number"].as_u64().unwrap_or(0)))
            .collect();
        names.join(", ")
    };
    let mut words = Vec::new();
    if !there.is_empty() {
        words.push(format!("Seguem rodando nos agentes: {}.", names(&there)));
    }
    if !here.is_empty() {
        words.push(format!("São interrompidos, por rodarem neste servidor: {}.", names(&here)));
    }
    if words.is_empty() {
        words.push("Nada roda agora.".to_owned());
    }
    words.push("A fila fica guardada.".to_owned());
    let asked = s.clone();
    s.confirm.ask("Reiniciar o servidor agora?", words.join(" "), "Reiniciar agora", move || {
        asked.ask_update("/api/ci/update/restart", &json!({}), |_| {});
    });
}
