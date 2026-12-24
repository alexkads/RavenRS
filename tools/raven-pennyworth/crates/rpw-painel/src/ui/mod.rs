//! The shell of the panel (P-00, #884): signing in, the sidebar with the pages of the core and the
//! ones the plugins on put in, the status bar, and what keeps the screens up to date: the answers
//! of the server and the events of the live channel.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use ravenrs::prelude::*;
use ravenrs_app_remote::{LiveFeed, LiveState, RemoteClient, SignInGate};

use crate::Endereco;
use serde_json::{Value as Json, json};

mod admin;
pub(crate) mod aparelhos;
mod atualizacao;
mod bandeja;
mod build;
mod casca;
mod chaves;
mod config;
mod fila;
mod historico;
mod jobs;
mod maquinas;
mod paineis;
mod plugin;

/// The margins of a page beside the sidebar, as the boards draw them: 24 above, 32 on the sides
/// and below (T1).
const PAGE_PADDING: Insets = Insets { top: 24.0, right: 32.0, bottom: 32.0, left: 32.0 };

/// The role that administers the server.
const ADMIN: &str = "Administradores";
/// The role that runs builds.
const RUN: &str = "Executores";

/// How often the server is read again even with nothing heard (#1384): a server restarted from
/// outside the panel (`rpw/atualizar`, `launchctl kickstart`, `systemctl restart`) says its new version
/// within a minute.
const SHELL_EVERY: f64 = 60.0;

/// What the server says, in its own words, when it does not let someone do something; the panel says
/// it in Portuguese (#1384).
const DENIED_EN: &str = "You are not allowed to do this.";

/// A page of the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pagina {
    /// The jobs (T1).
    Jobs,
    /// Every build, the newest first.
    Historico,
    /// A build: its job and number (T2).
    Build(String, u64),
    /// The queue and the executors (T3).
    Fila,
    /// The pipeline of a job (T5).
    Configuracao,
    /// The plugins (T4).
    Plugins,
    /// The credentials.
    Credenciais,
    /// People and their roles.
    Usuarios,
    /// A page a plugin put in, by its name.
    Plugin(String),
}

/// Everything the screens keep between builds. Clones of `State` share their value.
pub(crate) struct S {
    client: RemoteClient,
    live_wanted: bool,
    page: State<Pagina>,
    /// Where the address of the page is shown (#969): the browser's bar.
    address: RefCell<Option<Endereco>>,
    /// Why the build an address asked for is not there: what the page of jobs says on top.
    gone: State<Option<String>>,
    /// The door: signing in, the first access and choosing a password, of the library.
    gate: SignInGate,
    /// The place of the live channel to go on from, while a session that was over is renewed.
    live_after: Cell<Option<u64>>,
    live_renewing: Cell<bool>,
    /// Whether the live channel was open at the last look, and whether it fell since: when it comes
    /// back, the server may be another version (#1384).
    live_up: Cell<bool>,
    live_lost: Cell<bool>,
    /// When the server and the screens of the plugins were last read ([`SHELL_EVERY`]).
    shell_read: Cell<f64>,
    /// Opened with a key (`RemoteClient::with_token`): it signs in by itself on its first frame.
    key_pending: Cell<bool>,
    roles: State<Vec<String>>,
    me: State<String>,
    // What the server said.
    server: State<Json>,
    screens: State<Json>,
    overview: State<Json>,
    occupancy: State<Json>,
    plugins: State<Json>,
    credentials: State<Json>,
    users: State<Json>,
    audit: State<Json>,
    build: State<Json>,
    /// The explanation of a failure asked on the page of a build (#942): `{job, number, state,
    /// texto, modelo, ms, message}`, `state` being `gerando`, `pronta` or `erro`.
    explanation: State<Json>,
    /// Where the build open runs and why (#1216), as `GET /api/ci/placement` says it.
    placement: State<Json>,
    placement_open: State<bool>,
    plugin_data: State<BTreeMap<String, Json>>,
    /// The page of a plugin: the filter and the search of its cards, the action whose form is open with
    /// what is filled in it and what the server refused, and when it was last read (#1217).
    cards_filter: State<usize>,
    cards_query: State<String>,
    action: State<Json>,
    action_values: State<BTreeMap<String, String>>,
    action_error: State<String>,
    screen_read: Cell<f64>,
    toasts: Toasts,
    /// The dialogs of the machines (#1217).
    maquinas: maquinas::Estado,
    /// The update of the server (#1168).
    atualizacao: atualizacao::Estado,
    /// Where people are signed in (#1175).
    aparelhos: aparelhos::Estado,
    /// The keys of a user (#1382).
    chaves: chaves::Estado,
    history: State<Json>,
    // How wide the window is, read at each build: the pages lay out by it (I7).
    width: Cell<f32>,
    sidebar: SidebarState,
    palette_open: State<bool>,
    message: State<String>,
    // The live channel, and when the log was last read without it.
    live: RefCell<Option<LiveFeed>>,
    waker: RefCell<Option<UiWaker>>,
    polled_at: Cell<f64>,
    confirm: ConfirmDialog,
    // The jobs (P-01).
    job_keys: State<BTreeSet<String>>,
    dispatch_open: State<bool>,
    dispatch_job: State<String>,
    dispatch_objective: State<String>,
    dispatch_values: State<ParamValues>,
    dispatch_error: State<String>,
    // A build (P-02).
    log: LogBuffer,
    log_of: RefCell<Option<(String, u64)>>,
    log_seq: Cell<u64>,
    log_section: RefCell<String>,
    log_sections: RefCell<BTreeMap<String, usize>>,
    stage_pick: State<FlowSelection>,
    stage_picked: RefCell<Vec<String>>,
    stage_of_step: RefCell<BTreeMap<String, String>>,
    build_tab: State<usize>,
    stage_only: State<Option<String>>,
    graph: State<FlowGraph>,
    graph_of: RefCell<String>,
    // The queue (P-03).
    selected_event: State<Option<u64>>,
    // The pipeline (P-04).
    config_job: State<Option<String>>,
    config_new: State<bool>,
    config_name: State<String>,
    config_pick: State<usize>,
    jobs_full: State<Json>,
    config_tab: State<usize>,
    config_text: State<String>,
    config_checked: RefCell<String>,
    config_errors: State<Vec<(usize, String)>>,
    jenkinsfile: State<String>,
    jenkinsfile_done: RefCell<String>,
    conversion: State<Json>,
    jenkinsfile_caret: State<Cursor>,
    jenkinsfile_focus: State<bool>,
    // Plugins and people (P-05).
    plugin_filter: State<usize>,
    plugin_query: State<String>,
    plugin_settings: State<ParamValues>,
    add_plugin_open: State<bool>,
    plugin_open: State<Option<String>>,
    sheet_open: State<bool>,
    admin_tab: State<usize>,
    // The form of a credential (#922): its name, kind, description and the values of its kind.
    cred_name: State<String>,
    cred_kind: State<usize>,
    cred_description: State<String>,
    cred_first: State<String>,
    cred_second: State<String>,
    new_user: State<String>,
    new_password: State<String>,
    new_role: State<usize>,
    // The icon beside the clock (#1163).
    bandeja: RefCell<Option<crate::Bandeja>>,
    tray_started: Cell<bool>,
    tray_queue: State<Json>,
    tray_machines: State<Json>,
    tray_seen: RefCell<BTreeSet<String>>,
    tray_notices: Cell<bool>,
    tray_before: RefCell<Json>,
    tray_down_since: RefCell<Option<f64>>,
    // The panels of the docked pages (#1225): where their arrangements are kept, and each one read.
    storage: RefCell<Rc<dyn ravenrs::core::Storage>>,
    docks: RefCell<[Option<State<DockLayout>>; 4]>,
}

/// The whole panel. A clone is the same panel: its state is shared.
#[derive(Clone)]
pub struct Painel {
    s: Rc<S>,
}

impl std::fmt::Debug for Painel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Painel").field("client", &self.s.client).finish_non_exhaustive()
    }
}

impl Painel {
    /// The panel over `client`; with `live`, it listens to the live channel once signed in.
    pub fn new(client: RemoteClient, live: bool) -> Self {
        let s = S {
            live_wanted: live,
            page: State::new(Pagina::Jobs),
            address: RefCell::new(None),
            gone: State::new(None),
            gate: casca::gate(&client),
            client,
            live_after: Cell::new(None),
            live_renewing: Cell::new(false),
            live_up: Cell::new(false),
            live_lost: Cell::new(false),
            shell_read: Cell::new(0.0),
            aparelhos: aparelhos::Estado::default(),
            chaves: chaves::Estado::default(),
            key_pending: Cell::new(false),
            roles: State::new(Vec::new()),
            me: State::new(String::new()),
            server: State::new(Json::Null),
            screens: State::new(json!([])),
            overview: State::new(Json::Null),
            occupancy: State::new(Json::Null),
            plugins: State::new(json!([])),
            credentials: State::new(json!([])),
            users: State::new(json!([])),
            audit: State::new(json!([])),
            build: State::new(Json::Null),
            explanation: State::new(Json::Null),
            placement: State::new(Json::Null),
            placement_open: State::new(false),
            plugin_data: State::new(BTreeMap::new()),
            cards_filter: State::new(0),
            cards_query: State::new(String::new()),
            action: State::new(Json::Null),
            action_values: State::new(BTreeMap::new()),
            action_error: State::new(String::new()),
            screen_read: Cell::new(0.0),
            toasts: Toasts::new(),
            maquinas: maquinas::Estado::default(),
            atualizacao: atualizacao::Estado::default(),
            history: State::new(Json::Null),
            width: Cell::new(1440.0),
            sidebar: SidebarState::new(true),
            palette_open: State::new(false),
            message: State::new(String::new()),
            live: RefCell::new(None),
            waker: RefCell::new(None),
            polled_at: Cell::new(0.0),
            confirm: ConfirmDialog::new(),
            job_keys: State::new(BTreeSet::new()),
            dispatch_open: State::new(false),
            dispatch_job: State::new(String::new()),
            dispatch_objective: State::new(String::new()),
            dispatch_values: State::new(ParamValues::new()),
            dispatch_error: State::new(String::new()),
            log: LogBuffer::new(),
            log_of: RefCell::new(None),
            log_seq: Cell::new(0),
            log_section: RefCell::new(String::new()),
            log_sections: RefCell::new(BTreeMap::new()),
            stage_pick: State::new(FlowSelection::default()),
            stage_picked: RefCell::new(Vec::new()),
            stage_of_step: RefCell::new(BTreeMap::new()),
            build_tab: State::new(0),
            stage_only: State::new(None),
            graph: State::new(FlowGraph::new()),
            graph_of: RefCell::new(String::new()),
            selected_event: State::new(None),
            config_job: State::new(None),
            config_new: State::new(false),
            config_name: State::new(String::new()),
            config_pick: State::new(0),
            jobs_full: State::new(json!([])),
            config_tab: State::new(0),
            config_text: State::new(String::new()),
            config_checked: RefCell::new(String::new()),
            config_errors: State::new(Vec::new()),
            jenkinsfile: State::new(String::new()),
            jenkinsfile_done: RefCell::new(String::new()),
            conversion: State::new(Json::Null),
            jenkinsfile_caret: State::new(Cursor::at(0)),
            jenkinsfile_focus: State::new(false),
            plugin_filter: State::new(0),
            plugin_query: State::new(String::new()),
            plugin_settings: State::new(ParamValues::new()),
            add_plugin_open: State::new(false),
            plugin_open: State::new(None),
            sheet_open: State::new(false),
            admin_tab: State::new(0),
            cred_name: State::new(String::new()),
            cred_kind: State::new(0),
            cred_description: State::new(String::new()),
            cred_first: State::new(String::new()),
            cred_second: State::new(String::new()),
            new_user: State::new(String::new()),
            new_password: State::new(String::new()),
            new_role: State::new(2),
            bandeja: RefCell::new(None),
            tray_started: Cell::new(false),
            tray_queue: State::new(bandeja::empty_queue()),
            tray_machines: State::new(Json::Null),
            tray_seen: RefCell::new(BTreeSet::new()),
            tray_notices: Cell::new(true),
            tray_before: RefCell::new(Json::Null),
            tray_down_since: RefCell::new(None),
            storage: RefCell::new(Rc::new(ravenrs::core::MemoryStorage::default())),
            docks: RefCell::new([None, None, None, None]),
        };
        let s = Rc::new(s);
        // The door is of the panel, so it knows it only while it lasts.
        let (entering, leaving) = (Rc::downgrade(&s), Rc::downgrade(&s));
        let _ = s
            .gate
            .clone()
            .on_entered(move |_| {
                if let Some(s) = entering.upgrade() {
                    s.entered();
                }
            })
            .on_session_over(move || leaving.upgrade().map(|s| s.left()));
        Self { s }
    }

    /// The panel with the code of the first access already typed (#1173), as the address in the log of the
    /// server brings it (`/painel/#codigo=7KQX-M2PD`).
    #[must_use]
    pub fn codigo(self, code: &str) -> Self {
        let _ = self.s.gate.clone().code(code);
        self
    }

    /// The panel keeping the icon beside the clock: its menu, its state and the notices of what
    /// ended (#1163).
    #[must_use]
    pub fn bandeja(self, link: crate::Bandeja) -> Self {
        *self.s.bandeja.borrow_mut() = Some(link);
        self
    }

    /// The panel keeping the arrangement of its panels in `storage` (#1225): a folder of the
    /// person's on the desktop, the browser's IndexedDB on the web. Without it, the arrangement
    /// lasts while the panel is open.
    #[must_use]
    pub fn guardando(self, storage: Rc<dyn ravenrs::core::Storage>) -> Self {
        *self.s.storage.borrow_mut() = storage;
        self.s.docks.borrow_mut().fill(None);
        self
    }

    /// The panel signed in with the key its client already presents (`RemoteClient::with_token`),
    /// with no sign-in screen: the desktop panel this computer's `rpw` opens with the key it keeps.
    /// A key the server refuses brings the sign-in screen back.
    #[must_use]
    pub fn com_chave(self) -> Self {
        self.s.key_pending.set(true);
        self
    }

    /// The panel opening on `page` instead of the jobs: what an address asked for. Not signed
    /// in, it goes there once someone signs in.
    #[must_use]
    pub fn abrir(self, page: Pagina) -> Self {
        self.s.page.set(page);
        self
    }

    /// The panel telling `address` each page it goes to, and going where `address` asks.
    #[must_use]
    pub fn endereco(self, address: Endereco) -> Self {
        *self.s.address.borrow_mut() = Some(address);
        self
    }

    /// Whether someone is signed in now: with a password, or with the key of [`Painel::com_chave`]
    /// that the server accepted.
    pub fn entrou(&self) -> bool {
        self.s.gate.inside()
    }

    /// Why the build an address asked for is not there, while the page of jobs says it.
    pub fn gone(&self) -> Option<String> {
        self.s.gone.get()
    }

    /// Signs in as `name` with `password`, as the screen of sign in does: what a test does
    /// before its first step.
    pub fn sign_in(&self, name: &str, password: &str) {
        self.s.gate.sign_in_as(name, password);
    }

    /// The client it talks to the server with.
    pub fn client(&self) -> RemoteClient {
        self.s.client.clone()
    }

    /// The page on screen.
    pub fn page(&self) -> Pagina {
        self.s.page.get()
    }
}

/// Nothing on screen: what a part that has nothing to show puts in its place.
pub(crate) fn nada() -> AnyView {
    Box::new(VStack::new(Vec::<AnyView>::new()))
}

/// The message a refusal of the server carries.
fn said(body: &Json) -> String {
    match body["message"].as_str() {
        Some(DENIED_EN) => "Você não tem permissão para isso.".to_owned(),
        Some(message) => message.to_owned(),
        None => "O servidor recusou.".to_owned(),
    }
}

/// Text put in a path of the API: `/` and the other reserved characters escaped.
pub(crate) fn escaped(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

impl S {
    /// Wakes the screen after an answer that came later, as in a browser.
    fn wake(&self) {
        if let Some(waker) = self.waker.borrow().as_ref() {
            waker.wake();
        }
    }

    /// Reads `path` and hands the JSON to `done` when it is a 200; anything else says why in the
    /// status bar, and a 401 goes back to signing in.
    pub(crate) fn read(self: &Rc<Self>, path: &str, done: impl FnOnce(&Rc<S>, Json) + 'static) {
        self.read_else(path, done, |s, body| s.message.set(said(&body)));
    }

    /// As [`read`](Self::read), but a 404 goes to `missing` with what the server said.
    pub(crate) fn read_else(
        self: &Rc<Self>,
        path: &str,
        done: impl FnOnce(&Rc<S>, Json) + 'static,
        missing: impl FnOnce(&Rc<S>, Json) + 'static,
    ) {
        let s = self.clone();
        self.client.get_json(path, move |answer| {
            match answer {
                Ok((200, body)) => done(&s, body),
                Ok((404, body)) => missing(&s, body),
                Ok((401, _)) => s.gate.session_over(),
                Ok((_, body)) => s.message.set(said(&body)),
                Err(why) => s.message.set(format!("O servidor não respondeu: {why}")),
            }
            s.wake();
        });
    }

    /// Sends `body` to `path` and hands `done` the status and the JSON, whatever the status.
    pub(crate) fn send(
        self: &Rc<Self>,
        path: &str,
        body: &Json,
        done: impl FnOnce(&Rc<S>, u16, Json) + 'static,
    ) {
        let s = self.clone();
        self.client.send_json("POST", path, body, move |answer| {
            match answer {
                Ok((401, _)) => s.gate.session_over(),
                Ok((status, body)) => done(&s, status, body),
                Err(why) => s.message.set(format!("O servidor não respondeu: {why}")),
            }
            s.wake();
        });
    }

    /// Asks `path` with `method` and no body (a `DELETE`), and hands `done` the status and the
    /// JSON, whatever the status.
    pub(crate) fn ask(
        self: &Rc<Self>,
        method: &str,
        path: &str,
        done: impl FnOnce(&Rc<S>, u16, Json) + 'static,
    ) {
        let s = self.clone();
        self.client.send_json(method, path, &Json::Null, move |answer| {
            match answer {
                Ok((401, _)) => s.gate.session_over(),
                Ok((status, body)) => done(&s, status, body),
                Err(why) => s.message.set(format!("O servidor não respondeu: {why}")),
            }
            s.wake();
        });
    }

    /// What follows signing in, with a password or with a key: who it is, the shell, the page and
    /// the live channel. A key the server refuses answers 401 to these, which shows the sign-in
    /// screen again.
    fn entered(self: &Rc<Self>) {
        self.read("/api/me", |s, me| {
            s.me.set(me["name"].as_str().unwrap_or_default().to_owned());
            let roles = me["roles"]
                .as_array()
                .map(|r| r.iter().filter_map(|role| role.as_str().map(str::to_owned)).collect());
            s.roles.set(roles.unwrap_or_default());
        });
        self.load_shell();
        self.load_update();
        self.go(self.page.get());
        self.listen();
    }

    fn sign_out(self: &Rc<Self>) {
        self.close();
        self.gate.sign_out();
    }

    /// Lets go of what only someone signed in has.
    fn close(&self) {
        if let Some(feed) = self.live.borrow_mut().take() {
            feed.close();
        }
        self.live_after.set(None);
        self.roles.set(Vec::new());
    }

    /// The session is over and nobody asked to leave: where they were, which is where they go back to.
    fn left(&self) -> String {
        self.close();
        format!("Você estava em {}. Volta para lá depois de entrar.", casca::place(&self.page.get()))
    }

    /// Whether whoever signed in administers the server.
    fn admin(&self) -> bool {
        self.roles.get().iter().any(|r| r == ADMIN)
    }

    /// Whether whoever signed in may act on builds.
    fn runs(&self) -> bool {
        self.roles.get().iter().any(|r| r == ADMIN || r == RUN)
    }

    /// What every page shows around it: the server and the screens of the plugins. A server that
    /// came back as another version, restarted from outside the panel, says so (#1384).
    fn load_shell(self: &Rc<Self>) {
        self.read_shell(true);
    }

    /// As [`load_shell`](Self::load_shell); `tell` says a new version with a notice, which the
    /// update the panel followed already did.
    fn read_shell(self: &Rc<Self>, tell: bool) {
        self.read("/api/ci/server", move |s, body| {
            crate::texto::set_offset(body["utc_offset_ms"].as_i64().unwrap_or(0));
            let was = s.server.get()["version"].as_str().unwrap_or_default().to_owned();
            let now = body["version"].as_str().unwrap_or_default().to_owned();
            if tell && !was.is_empty() && !now.is_empty() && was != now {
                s.toasts.show(
                    format!("O servidor agora roda a {now}"),
                    format!("Antes era a {was}."),
                    Tone::Success,
                );
            }
            s.server.set(body);
        });
        self.read("/api/ci/screens", |s, body| s.screens.set(body));
    }

    /// Reads the server again when the live channel comes back after falling, and every
    /// [`SHELL_EVERY`] seconds: the status bar never keeps the version of before a restart, nor a
    /// refusal heard while the server was away (#1384).
    fn keep_shell(self: &Rc<Self>, cx: &mut BuildCx<'_>) {
        let up = matches!(self.live_state(), Some(LiveState::Connected));
        if self.live_up.replace(up) && !up {
            self.live_lost.set(true);
        }
        let now = cx.now();
        if up && self.live_lost.replace(false) {
            self.message.set(String::new());
            self.shell_read.set(now);
            self.load_shell();
            self.load_update();
            self.go(self.page.get());
        } else if now - self.shell_read.get() >= SHELL_EVERY {
            self.shell_read.set(now);
            self.load_shell();
        }
        cx.wake_at(self.shell_read.get() + SHELL_EVERY);
    }

    /// Opens the live channel, when it is wanted and not open.
    fn listen(self: &Rc<Self>) {
        if !self.live_wanted || self.live_renewing.get() {
            return;
        }
        // A channel refused for a session that is over goes on from where it was, with a new one (#1175).
        if self.client.can_renew() && matches!(self.live_state(), Some(LiveState::Refused(401))) {
            let after = self.live.borrow_mut().take().map(|feed| feed.last_id());
            self.live_after.set(after);
            self.live_renewing.set(true);
            let s = self.clone();
            self.client.renew(move |_| {
                s.live_renewing.set(false);
                s.wake();
            });
            return;
        }
        if self.live.borrow().is_some() {
            return;
        }
        let Some(waker) = self.waker.borrow().clone() else { return };
        *self.live.borrow_mut() = Some(self.client.listen("ci", self.live_after.take(), waker));
    }

    /// How the live channel is doing, when there is one.
    fn live_state(&self) -> Option<LiveState> {
        self.live.borrow().as_ref().map(LiveFeed::state)
    }

    /// Goes to `page` and reads what it shows.
    pub(crate) fn go(self: &Rc<Self>, page: Pagina) {
        self.page.set(page.clone());
        self.gone.set(None);
        let address = self.address.borrow().clone();
        if let Some(address) = address {
            address.show(&page);
        }
        match page {
            Pagina::Jobs => {
                self.load_overview();
                self.load_occupancy();
            }
            Pagina::Historico => self.read("/api/ci/history?limit=200", |s, body| s.history.set(body)),
            Pagina::Build(job, number) => self.open_build(&job, number),
            Pagina::Fila => {
                // Its card is here: somebody who comes without the live channel sees it as it is.
                self.load_update();
                self.load_occupancy();
                self.load_overview();
            }
            Pagina::Configuracao => {
                self.load_overview();
                self.load_occupancy();
                self.read("/api/ci/jobs", |s, body| s.jobs_full.set(body));
            }
            Pagina::Plugins => {
                self.load_overview();
                self.read("/api/ci/plugins", |s, body| s.plugins.set(body));
                self.read("/api/ci/audit?limit=50", |s, body| s.audit.set(body));
            }
            Pagina::Credenciais => self.read("/api/ci/credentials", |s, body| s.credentials.set(body)),
            Pagina::Usuarios => {
                self.read("/api/ci/users", |s, body| s.users.set(body));
                self.read("/api/ci/audit?limit=50", |s, body| s.audit.set(body));
            }
            Pagina::Plugin(name) => self.load_plugin_page(&name, None),
        }
    }

    fn load_overview(self: &Rc<Self>) {
        self.read("/api/ci/overview", |s, body| s.overview.set(body));
    }

    fn load_occupancy(self: &Rc<Self>) {
        let now = self.server.get()["now_ms"].as_i64().unwrap_or(0);
        let since = (now - 2 * 3_600_000).max(0);
        self.read(&format!("/api/ci/occupancy?since_ms={since}"), |s, body| s.occupancy.set(body));
    }

    /// Takes what the live channel heard and sets each screen right: lines go to the log of the
    /// build open, a build that changed reads its page again, plugins that changed read the shell.
    fn hear(self: &Rc<Self>) {
        let events = match self.live.borrow().as_ref() {
            Some(feed) => feed.drain(),
            None => return,
        };
        let (mut builds, mut plugins, mut all) = (false, false, false);
        let mut kinds = BTreeSet::new();
        for event in events {
            kinds.insert(event.kind.clone());
            match event.kind.as_str() {
                "line" => self.heard_line(&event.data),
                "build" => builds = true,
                "plugins" => plugins = true,
                "update" => self.heard_update(&event.data),
                _ => all = true,
            }
        }
        if plugins || all {
            self.load_update();
            self.load_shell();
        }
        if builds || plugins || all {
            // The count of the queue in the menu comes from the overview, whatever the page; the
            // icon beside the clock reads it on every page.
            if self.bandeja.borrow().is_some()
                || !matches!(
                    self.page.get(),
                    Pagina::Jobs | Pagina::Fila | Pagina::Configuracao | Pagina::Plugins
                )
            {
                self.load_overview();
            }
            self.load_queue_for_tray();
            match self.page.get() {
                Pagina::Build(job, number) => self.reload_build(&job, number),
                Pagina::Plugins if plugins => self.go(Pagina::Plugins),
                Pagina::Jobs | Pagina::Fila | Pagina::Historico => self.go(self.page.get()),
                Pagina::Plugin(name) => self.plugin_page_heard(&name, &kinds),
                _ => {}
            }
        }
    }
}

impl View for Painel {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let s = &self.s;
        if s.waker.borrow().is_none() {
            *s.waker.borrow_mut() = Some(cx.ui_waker());
            if let Some(address) = s.address.borrow().as_ref() {
                address.wake_with(cx.ui_waker());
            }
        }
        if s.key_pending.take() {
            s.gate.let_in();
            s.entered();
        }
        // An address asked for a page: back, forward or a link. Not signed in, it is where the
        // panel goes once someone signs in.
        let asked = s.address.borrow().as_ref().and_then(Endereco::take);
        if let Some(page) = asked {
            if !s.gate.inside() {
                s.page.set(page);
            } else if page != s.page.get() {
                s.go(page);
            }
        }
        if !s.gate.inside() {
            return cx.child(&s.gate);
        }
        s.listen();
        s.hear();
        s.keep_tray(cx);
        S::poll_without_live(s, cx);
        S::poll_plugin_page(s, cx);
        s.follow_restart(cx);
        s.keep_shell(cx);
        s.fit_to(cx.viewport().width);
        let page = s.page.get();
        // Keyed by the kind of page: two pages never share the local state of a view at the same
        // place, as the grid of the jobs and the grid of the queue did when the notice of a build
        // gone moved the first to where the second is (#969).
        let kind = match &page {
            Pagina::Jobs => 1,
            Pagina::Historico => 2,
            Pagina::Build(..) => 3,
            Pagina::Fila => 4,
            Pagina::Configuracao => 5,
            Pagina::Plugins => 6,
            Pagina::Credenciais => 7,
            Pagina::Usuarios => 8,
            Pagina::Plugin(..) => 9,
        };
        let content: AnyView = match page {
            Pagina::Jobs => jobs::page(s),
            Pagina::Historico => historico::page(s),
            Pagina::Build(job, number) => build::page(s, &job, number),
            Pagina::Fila => fila::page(s),
            Pagina::Configuracao => config::page(s),
            Pagina::Plugins => admin::plugins(s),
            Pagina::Credenciais => admin::credentials(s),
            Pagina::Usuarios => admin::users(s),
            Pagina::Plugin(name) => plugin::page(s, &name),
        };
        // The pages of panels fill the room under the header with their dock (#1225), and the
        // pages of a grid with their grid (#1230): neither scrolls, the grid scrolls inside. The
        // others, and every page on a phone, scroll as they always did.
        let fills = s.arranjo_da_pagina().is_some() || s.pagina_de_grade();
        let page_room: AnyView = if fills && !s.phone() {
            Box::new(VStack::new((Keyed::new(kind, content),)).align(Align::Stretch).grow(1.0))
        } else {
            Box::new(ScrollView::new((Keyed::new(kind, content),)).grow(1.0))
        };
        // On a phone the menu hides behind a button on a bar of its own, and the status bar goes (T7).
        let top: AnyView = if s.phone() {
            let search = s.palette_open.clone();
            Box::new(
                TitleBar::new("Raven Pennyworth")
                    .leading(SidebarTrigger::new(s.sidebar.clone()).icon(IconName::Menu))
                    .action(
                        IconButton::new(IconName::Search)
                            .label("Buscar comandos")
                            .on_click(move || search.set(true)),
                    )
                    .mobile(),
            )
        } else {
            nada()
        };
        let page_room: AnyView = match atualizacao::restarting_notice(s, cx.now()) {
            Some(notice) => {
                Box::new(VStack::new((notice, page_room)).spacing(0.0).align(Align::Stretch).grow(1.0))
            }
            None => page_room,
        };
        let status: AnyView = if s.phone() { nada() } else { Box::new(self.status_bar()) };
        // The sidebar runs the height of the window; the page and its status bar sit beside it,
        // with no gap (T1).
        cx.child(
            &VStack::new((
                top,
                HStack::new((
                    self.sidebar(),
                    VStack::new((page_room, status)).spacing(0.0).align(Align::Stretch).grow(1.0),
                ))
                .spacing(0.0)
                .align(Align::Stretch)
                .grow(1.0),
                // Under the question "Revogar a chave?", which it asks.
                chaves::dialog(s),
                s.confirm.clone(),
                jobs::dispatch_dialog(s),
                self.palette(),
                plugin::action_dialog(s),
                maquinas::dialogs(s),
                atualizacao::dialog(s),
                aparelhos::dialog(s),
                Toaster::new(s.toasts.clone()).bottom_inset(40.0),
            ))
            .spacing(0.0)
            .align(Align::Stretch)
            .grow(1.0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_of_the_server_is_said_in_portuguese() {
        assert_eq!(said(&json!({ "message": DENIED_EN })), "Você não tem permissão para isso.");
        assert_eq!(said(&json!({ "message": "o job não existe" })), "o job não existe");
        assert_eq!(said(&json!({})), "O servidor recusou.");
    }
}
