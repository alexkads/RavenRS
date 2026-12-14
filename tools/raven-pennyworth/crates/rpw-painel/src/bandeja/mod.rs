//! The panel beside the clock (#1163): the icon says how the queue is, the menu says what runs,
//! what waits and how each job last ended, and the system tells when a task ends.
//!
//! Raven Pennyworth queues any heavy task, not only builds: checks, recording a film, exporting
//! the design system, a backup. So the words here say "tarefa".
//!
//! This module only reads what the server said (the overview and the queue) and says what to
//! show: [`quadro`] gives the menu, the state of the icon and the words beside it, and
//! [`avisos`] gives the notices between two readings. It knows no platform, so it is tested here
//! and the same on every system; the icons are in [`icones`].
//!
//! The design is the board "Tray do rpw (#1163)": the menu in each state, the icons and the
//! interactions I1 to I7.

pub mod icones;

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use ravenrs::core::{TrayEntry, TrayMenu};
use ravenrs::prelude::UiWaker;
use serde_json::Value as Json;

use crate::texto::{ago, duration};

/// What the icon says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Estado {
    /// Nothing runs and nothing ended badly that nobody saw.
    Ocioso,
    /// A task runs.
    Rodando,
    /// A job's last task failed, and nobody opened it yet.
    Falhou,
    /// A job's last task ended unstable, and nobody opened it yet.
    Instavel,
    /// The queue takes no new tasks. The server has no pause yet: the icon is ready for it.
    Pausada,
    /// The server does not answer.
    ForaDoAr,
}

impl Estado {
    /// Every state, for the tests of the icons.
    pub const TODOS: [Estado; 6] = [
        Estado::Ocioso,
        Estado::Rodando,
        Estado::Falhou,
        Estado::Instavel,
        Estado::Pausada,
        Estado::ForaDoAr,
    ];

    /// How a screen reader says the icon.
    pub fn palavras(self) -> &'static str {
        match self {
            Estado::Ocioso => "ocioso",
            Estado::Rodando => "rodando",
            Estado::Falhou => "uma tarefa falhou",
            Estado::Instavel => "uma tarefa ficou instável",
            Estado::Pausada => "fila pausada",
            Estado::ForaDoAr => "servidor fora do ar",
        }
    }
}

/// The ids of the menu. One that starts with `open:` opens the window first.
pub mod ids {
    /// The page of a task: `open:rpw:build:<número>:<job>`.
    pub const BUILD: &str = "open:rpw:build:";
    /// The page of the queue.
    pub const FILA: &str = "open:rpw:fila";
    /// Runs a job with no parameters at once: `rpw:disparar:<job>`.
    pub const DISPARAR: &str = "rpw:disparar:";
    /// Opens Disparar of the panel, for a job with parameters: `open:rpw:disparar:<job>`.
    pub const DISPARAR_NO_PAINEL: &str = "open:rpw:disparar:";
    /// Runs a task again: `rpw:repetir:<número>:<job>`.
    pub const REPETIR: &str = "rpw:repetir:";
    /// The page of the machines (#1217).
    pub const MAQUINAS: &str = "open:rpw:maquinas";
    /// Pauses a machine for half an hour: `rpw:pausar:<máquina>`.
    pub const PAUSAR: &str = "rpw:pausar:";
    /// The news of the newer version, with its button (#1168).
    pub const ATUALIZAR: &str = "open:rpw:atualizar";
    /// Switches the notices on and off.
    pub const AVISAR: &str = "rpw:avisar";
}

/// What a chosen id asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pedido {
    /// Open this task.
    Build(String, u64),
    /// Open the queue.
    Fila,
    /// Open the machines.
    Maquinas,
    /// Pause this machine for half an hour.
    Pausar(String),
    /// Run this job at once.
    Disparar(String),
    /// Open Disparar of the panel on this job.
    DispararNoPainel(String),
    /// Run this task again.
    Repetir(String, u64),
    /// Open the news of the newer version.
    Atualizar,
    /// Switch the notices.
    Avisar,
}

/// `<número>:<job>`, as the ids carry a task.
fn tarefa(resto: &str) -> Option<(String, u64)> {
    let (numero, job) = resto.split_once(':')?;
    Some((job.to_owned(), numero.parse().ok()?))
}

/// What `id` asks for, or `None` for an id that is not of this menu.
pub fn pedido(id: &str) -> Option<Pedido> {
    if let Some(resto) = id.strip_prefix(ids::BUILD) {
        return tarefa(resto).map(|(job, n)| Pedido::Build(job, n));
    }
    if let Some(resto) = id.strip_prefix(ids::REPETIR) {
        return tarefa(resto).map(|(job, n)| Pedido::Repetir(job, n));
    }
    if let Some(job) = id.strip_prefix(ids::DISPARAR_NO_PAINEL) {
        return Some(Pedido::DispararNoPainel(job.to_owned()));
    }
    if let Some(job) = id.strip_prefix(ids::DISPARAR) {
        return Some(Pedido::Disparar(job.to_owned()));
    }
    if let Some(maquina) = id.strip_prefix(ids::PAUSAR) {
        return Some(Pedido::Pausar(maquina.to_owned()));
    }
    match id {
        ids::FILA => Some(Pedido::Fila),
        ids::MAQUINAS => Some(Pedido::Maquinas),
        ids::ATUALIZAR => Some(Pedido::Atualizar),
        ids::AVISAR => Some(Pedido::Avisar),
        _ => None,
    }
}

/// The key of a task, as the panel keeps the failures it saw.
pub fn chave(job: &str, numero: u64) -> String {
    format!("{numero}:{job}")
}

fn id_build(job: &str, numero: u64) -> String {
    format!("{}{}", ids::BUILD, chave(job, numero))
}

/// What the panel knows when it draws the menu.
#[derive(Clone, Copy, Debug)]
pub struct Leitura<'a> {
    /// `GET /api/ci/overview`.
    pub visao: &'a Json,
    /// `GET /api/ci/queue`.
    pub fila: &'a Json,
    /// `GET /api/ci/machines`, when there is the page of the machines; null when not.
    pub maquinas: &'a Json,
    /// The machine this panel runs on may be paused from here: an administrator, beside the server.
    pub pausa_esta: bool,
    /// The newer version there is for this server, when who signed in may get it.
    pub atualizar: Option<&'a str>,
    /// The failed or unstable tasks already opened, by [`chave`].
    pub vistos: &'a BTreeSet<String>,
    /// The key signed in only reads (Leitores): nothing to run.
    pub so_le: bool,
    /// The notices are on.
    pub avisar: bool,
    /// The server does not answer, at this address.
    pub fora_do_ar: Option<&'a str>,
}

/// What the icon beside the clock shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Quadro {
    /// The state of the icon.
    pub estado: Estado,
    /// The words beside it: how many tasks wait.
    pub titulo: Option<String>,
    /// The menu, between "Abrir o painel" and "Sair".
    pub entradas: Vec<TrayEntry>,
}

/// How many of the last ones the menu shows.
const ULTIMAS: usize = 3;

fn texto<'a>(valor: &'a Json, campo: &str) -> &'a str {
    valor[campo].as_str().unwrap_or_default()
}

fn ruim(status: &str) -> bool {
    matches!(status, "failed" | "timed_out" | "unstable")
}

/// The words of an ended status, in the menu.
fn como_terminou(status: &str) -> &'static str {
    match status {
        "succeeded" => "passou",
        "failed" => "falhou",
        "timed_out" => "passou do prazo",
        "unstable" => "instável",
        "cancelled" => "cancelada",
        "interrupted" => "interrompida",
        "running" => "rodando",
        "queued" => "na fila",
        _ => "",
    }
}

/// The menu, the icon and its words, from what the server said.
pub fn quadro(leitura: &Leitura<'_>) -> Quadro {
    let agora = leitura.visao["now_ms"].as_i64().unwrap_or(0);
    let vazio = Vec::new();
    let jobs = leitura.visao["jobs"].as_array().unwrap_or(&vazio);
    let rodando = leitura.visao["running_now"].as_array().unwrap_or(&vazio);
    let esperando: Vec<&Json> =
        leitura.fila.as_array().unwrap_or(&vazio).iter().filter(|b| texto(b, "status") == "queued").collect();
    let na_fila = leitura.visao["queued"].as_u64().map_or(esperando.len(), |n| n as usize);

    // The last task of each job that ended badly and nobody opened.
    let nao_vista = jobs.iter().find_map(|job| {
        let ultima = &job["last"];
        let status = texto(ultima, "status");
        let numero = ultima["number"].as_u64()?;
        let nome = texto(job, "name");
        (ruim(status) && !leitura.vistos.contains(&chave(nome, numero))).then_some((nome, numero, ultima))
    });

    let mut entradas = Vec::new();
    let estado = if let Some(endereco) = leitura.fora_do_ar {
        entradas.push(TrayEntry::status("Servidor fora do ar", Some(format!("{endereco} não responde"))));
        Estado::ForaDoAr
    } else if let Some((nome, numero, ultima)) = nao_vista {
        let status = texto(ultima, "status");
        let falhou = status != "unstable";
        let titulo = if falhou { "Falhou" } else { "Instável" };
        let quando = ago(ultima["ended_ms"].as_i64().unwrap_or(agora), agora);
        entradas.push(TrayEntry::status(format!("{titulo}: {nome} #{numero}"), Some(quando)));
        entradas.push(TrayEntry::item(id_build(nome, numero), format!("Ver {nome} #{numero}")));
        if falhou {
            let repetir = TrayEntry::item(
                format!("{}{}", ids::REPETIR, chave(nome, numero)),
                format!("Repetir {nome} #{numero}"),
            );
            entradas.push(if leitura.so_le {
                repetir.enabled(false).detail("sua chave é de Leitores: só lê")
            } else {
                repetir
            });
        }
        if falhou { Estado::Falhou } else { Estado::Instavel }
    } else if let Some(primeira) = rodando.first() {
        let (nome, numero) = (texto(primeira, "job"), primeira["number"].as_u64().unwrap_or(0));
        let titulo = if rodando.len() > 1 {
            format!("Rodando: {nome} #{numero} e mais {}", rodando.len() - 1)
        } else {
            format!("Rodando: {nome} #{numero}")
        };
        let inicio = jobs
            .iter()
            .find(|j| texto(j, "name") == nome && j["last"]["number"].as_u64() == Some(numero))
            .and_then(|j| j["last"]["created_ms"].as_i64());
        let mut detalhe = Vec::new();
        if let Some(estagio) = primeira["stage"].as_str() {
            detalhe.push(format!("estágio {estagio}"));
        }
        if let Some(inicio) = inicio {
            detalhe.push(ago(inicio, agora));
        }
        entradas.push(TrayEntry::status(titulo, (!detalhe.is_empty()).then(|| detalhe.join(" · "))));
        Estado::Rodando
    } else {
        let ultima = jobs.iter().filter_map(|j| j["last"]["ended_ms"].as_i64()).max();
        entradas.push(TrayEntry::status(
            "Ocioso",
            ultima.map(|quando| format!("última tarefa {}", ago(quando, agora))),
        ));
        Estado::Ocioso
    };

    // The queue.
    if na_fila == 0 {
        entradas.push(TrayEntry::item(ids::FILA, "Na fila: nenhuma").enabled(false));
    } else {
        let mut fila: Vec<TrayEntry> = esperando
            .iter()
            .map(|b| {
                let (nome, numero) = (texto(b, "job"), b["number"].as_u64().unwrap_or(0));
                let motivo = b["reason"].as_str().unwrap_or("espera o executor");
                let quando = ago(b["created_ms"].as_i64().unwrap_or(agora), agora);
                TrayEntry::item(id_build(nome, numero), format!("{nome} #{numero}"))
                    .detail(format!("{motivo} · {quando}"))
            })
            .collect();
        fila.push(TrayEntry::Separator);
        fila.push(TrayEntry::item(ids::FILA, "Abrir a fila no painel"));
        entradas.push(TrayEntry::submenu(format!("Na fila: {na_fila}"), fila));
    }

    // The machines (#1217): how many, how many stopped, and the pause of this one.
    let maquinas = leitura.maquinas.as_array().unwrap_or(&vazio);
    if !maquinas.is_empty() && leitura.fora_do_ar.is_none() {
        let parada = |m: &&Json| matches!(texto(m, "state"), "paused" | "off" | "maintenance");
        let paradas = maquinas.iter().filter(parada).count();
        let mut titulo = match maquinas.len() {
            1 => "1 máquina".to_owned(),
            n => format!("{n} máquinas"),
        };
        match paradas {
            0 => {}
            1 => titulo.push_str(" · 1 pausada"),
            n => titulo.push_str(&format!(" · {n} pausadas")),
        }
        entradas.push(TrayEntry::item(ids::MAQUINAS, titulo));
        let esta = maquinas.iter().find(|m| texto(m, "kind") == "server").filter(|_| leitura.pausa_esta);
        if let Some(esta) = esta.filter(|m| !parada(m)) {
            let id = format!("{}{}", ids::PAUSAR, texto(esta, "name"));
            entradas.push(TrayEntry::item(id, "Pausar esta máquina 30 min"));
        }
    }

    if let Some(versao) = leitura.atualizar.filter(|_| leitura.fora_do_ar.is_none()) {
        entradas.push(TrayEntry::item(ids::ATUALIZAR, format!("Atualizar para {versao}…")));
    }

    // The last ones, the newest first.
    let mut ultimas: Vec<&Json> = jobs.iter().filter(|j| j["last"]["number"].is_u64()).collect();
    ultimas.sort_by_key(|j| std::cmp::Reverse(j["last"]["created_ms"].as_i64().unwrap_or(0)));
    if !ultimas.is_empty() {
        entradas.push(TrayEntry::Separator);
        entradas.push(TrayEntry::status("Últimas tarefas", None));
        for job in ultimas.into_iter().take(ULTIMAS) {
            let (nome, ultima) = (texto(job, "name"), &job["last"]);
            let numero = ultima["number"].as_u64().unwrap_or(0);
            let status = texto(ultima, "status");
            let mut detalhe = como_terminou(status).to_owned();
            if crate::texto::ended(status) {
                detalhe.push_str(&format!(" · {}", duration(ultima["duration_ms"].as_i64().unwrap_or(0))));
            }
            entradas
                .push(TrayEntry::item(id_build(nome, numero), format!("{nome} #{numero}")).detail(detalhe));
        }
    }

    // What to do.
    entradas.push(TrayEntry::Separator);
    if leitura.fora_do_ar.is_none() && !jobs.is_empty() {
        let disparar = jobs
            .iter()
            .map(|job| {
                let nome = texto(job, "name");
                let com_parametros = job["parameters"].as_array().is_some_and(|p| !p.is_empty());
                let item = if com_parametros {
                    TrayEntry::item(format!("{}{nome}", ids::DISPARAR_NO_PAINEL), format!("{nome}…"))
                } else {
                    TrayEntry::item(format!("{}{nome}", ids::DISPARAR), nome)
                };
                if leitura.so_le { item.enabled(false) } else { item }
            })
            .collect::<Vec<_>>();
        let mut disparar = disparar;
        if leitura.so_le {
            disparar.push(TrayEntry::Separator);
            disparar.push(TrayEntry::status("Sua chave é de Leitores: só lê", None));
        }
        entradas.push(TrayEntry::submenu("Disparar", disparar));
    }
    entradas.push(TrayEntry::check(ids::AVISAR, "Avisar quando uma tarefa terminar", leitura.avisar));

    let titulo = (na_fila > 0 && leitura.fora_do_ar.is_none()).then(|| na_fila.to_string());
    Quadro { estado, titulo, entradas }
}

/// A notice for the system to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Aviso {
    /// The title.
    pub titulo: String,
    /// The line under it.
    pub corpo: String,
    /// The job: a later notice of the same job takes its place.
    pub job: String,
    /// The task.
    pub numero: u64,
    /// The buttons, as (id, words).
    pub acoes: Vec<(String, String)>,
}

/// The id of the button that opens the task.
pub const VER: &str = "ver";
/// The id of the button that runs it again.
pub const REPETIR: &str = "repetir";

/// The notices of what ended between two readings of the overview: a failure and an unstable end
/// always, the first success after one of them, and a success of a task `eu` asked for. The first
/// reading (`antes` empty) says nothing: what ended before the panel opened is old news.
pub fn avisos(antes: &Json, depois: &Json, eu: &str, so_le: bool) -> Vec<Aviso> {
    let vazio = Vec::new();
    let Some(antigos) = antes["jobs"].as_array() else { return Vec::new() };
    let mut avisos = Vec::new();
    for job in depois["jobs"].as_array().unwrap_or(&vazio) {
        let nome = texto(job, "name");
        let ultima = &job["last"];
        let (Some(numero), status) = (ultima["number"].as_u64(), texto(ultima, "status")) else { continue };
        if !crate::texto::ended(status) {
            continue;
        }
        let anterior = antigos.iter().find(|j| texto(j, "name") == nome).map(|j| &j["last"]);
        let ja_sabia =
            anterior.is_some_and(|a| a["number"].as_u64() == Some(numero) && texto(a, "status") == status);
        if ja_sabia {
            continue;
        }
        // How the job ended before this one: the last that the earlier reading saw ended.
        let antes_ruim =
            anterior.is_some_and(|a| ruim(texto(a, "status")) && a["number"].as_u64() != Some(numero));
        let tempo = duration(ultima["duration_ms"].as_i64().unwrap_or(0));
        let ver = (VER.to_owned(), "Ver".to_owned());
        let (titulo, corpo, acoes) = match status {
            "failed" | "timed_out" => {
                let mut acoes = vec![ver];
                if !so_le {
                    acoes.push((REPETIR.to_owned(), "Repetir".to_owned()));
                }
                (format!("{nome} #{numero} {}", como_terminou(status)), format!("depois de {tempo}"), acoes)
            }
            "unstable" => (format!("{nome} #{numero} ficou instável"), format!("em {tempo}"), vec![ver]),
            "succeeded" if antes_ruim => {
                (format!("{nome} #{numero} voltou a passar"), format!("em {tempo}"), Vec::new())
            }
            "succeeded" if !eu.is_empty() && ultima["actor"].as_str() == Some(eu) => {
                (format!("{nome} #{numero} passou"), format!("em {tempo}"), Vec::new())
            }
            _ => continue,
        };
        avisos.push(Aviso { titulo, corpo, job: nome.to_owned(), numero, acoes });
    }
    avisos
}

/// What the panel and the icon beside the clock share: the menu the icon shows, the choices
/// made on it or on a notice, and who shows the notices. Give [`Bandeja::menu`] to the
/// `SystemTray`, and [`Bandeja::escolher`] to its `on_select` and to the notifier's `on_action`.
#[derive(Clone)]
pub struct Bandeja {
    menu: TrayMenu,
    escolhas: Arc<Mutex<Vec<String>>>,
    waker: Arc<Mutex<Option<UiWaker>>>,
    avisar: Rc<dyn Fn(&Aviso)>,
    /// The state the icon was last drawn for: a picture is drawn again only when it changes, as
    /// each drawing is a new picture to the platform.
    desenhado: Rc<std::cell::Cell<Option<Estado>>>,
}

impl std::fmt::Debug for Bandeja {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bandeja").field("menu", &self.menu).finish_non_exhaustive()
    }
}

impl Bandeja {
    /// A link that sets `menu`, showing no notices until [`Self::com_avisos`].
    pub fn new(menu: TrayMenu) -> Self {
        Self {
            menu,
            escolhas: Arc::default(),
            waker: Arc::default(),
            avisar: Rc::new(|_| {}),
            desenhado: Rc::default(),
        }
    }

    /// Who shows a notice: on the desktop, the system's notifier, away from the UI thread.
    #[must_use]
    pub fn com_avisos(mut self, avisar: impl Fn(&Aviso) + 'static) -> Self {
        self.avisar = Rc::new(avisar);
        self
    }

    /// The menu the icon shows.
    pub fn menu(&self) -> &TrayMenu {
        &self.menu
    }

    /// Keeps a choice for the panel's next build, from any thread, and wakes it: what the menu's
    /// `on_select` and the notices' `on_action` call.
    pub fn escolhedor(&self) -> impl Fn(&str) + Send + Sync + Clone + 'static {
        let (escolhas, waker) = (self.escolhas.clone(), self.waker.clone());
        move |id: &str| {
            escolhas.lock().unwrap_or_else(PoisonError::into_inner).push(id.to_owned());
            if let Some(waker) = waker.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
                waker.wake();
            }
        }
    }

    /// Keeps a choice, on the thread of the interface.
    pub fn escolher(&self, id: &str) {
        (self.escolhedor())(id);
    }

    /// The choices since the last build.
    pub(crate) fn tomar(&self) -> Vec<String> {
        std::mem::take(&mut *self.escolhas.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Who wakes the panel when a choice comes from another thread.
    pub(crate) fn acordar_com(&self, waker: UiWaker) {
        *self.waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker);
    }

    /// Shows the menu, the icon and its words.
    pub(crate) fn mostrar(&self, quadro: Quadro) {
        self.menu.set(quadro.entradas);
        if self.desenhado.get() != Some(quadro.estado) {
            self.desenhado.set(Some(quadro.estado));
            self.menu.set_icon(icones::icone(quadro.estado));
        }
        self.menu.set_title(quadro.titulo);
    }

    /// Shows a notice.
    pub(crate) fn avisar(&self, aviso: &Aviso) {
        (self.avisar)(aviso);
    }
}

#[cfg(test)]
mod testes {
    use serde_json::json;

    use super::*;

    fn visao(jobs: Json, rodando: Json, na_fila: u64) -> Json {
        json!({ "now_ms": 3_600_000, "jobs": jobs, "running_now": rodando, "queued": na_fila })
    }

    fn job(nome: &str, numero: u64, status: &str, parametros: Json) -> Json {
        json!({
            "name": nome,
            "last": {
                "number": numero, "status": status, "actor": "alex", "duration_ms": 420_000,
                "created_ms": 3_000_000 + numero as i64, "ended_ms": 3_420_000,
            },
            "parameters": parametros,
        })
    }

    fn ler<'a>(visao: &'a Json, fila: &'a Json, vistos: &'a BTreeSet<String>) -> Leitura<'a> {
        Leitura {
            visao,
            fila,
            vistos,
            maquinas: &Json::Null,
            pausa_esta: false,
            atualizar: None,
            so_le: false,
            avisar: true,
            fora_do_ar: None,
        }
    }

    #[test]
    fn rodando_com_fila_diz_a_tarefa_o_estagio_e_o_numero_da_fila() {
        let v = visao(
            json!([
                job("filmes/gravar-treinamento", 12, "running", json!([])),
                job("ravenrs/pr", 4, "succeeded", json!([{"name": "PASTA"}]))
            ]),
            json!([{ "job": "filmes/gravar-treinamento", "number": 12, "stage": "narrar" }]),
            2,
        );
        let fila = json!([
            { "job": "ravenrs/pr", "number": 5, "status": "queued", "created_ms": 3_480_000 },
            { "job": "backup/noturno", "number": 30, "status": "queued", "created_ms": 3_540_000 },
        ]);
        let vistos = BTreeSet::new();
        let q = quadro(&ler(&v, &fila, &vistos));
        assert_eq!(q.estado, Estado::Rodando);
        assert_eq!(q.titulo.as_deref(), Some("2"));
        assert_eq!(
            q.entradas[0],
            TrayEntry::status(
                "Rodando: filmes/gravar-treinamento #12",
                Some("estágio narrar · há 9 min".into())
            )
        );
        let TrayEntry::Submenu { label, entries } = &q.entradas[1] else {
            panic!("a fila: {:?}", q.entradas[1])
        };
        assert_eq!(label, "Na fila: 2");
        assert_eq!(
            entries[0],
            TrayEntry::item("open:rpw:build:5:ravenrs/pr", "ravenrs/pr #5")
                .detail("espera o executor · há 2 min")
        );
        let disparar = q.entradas.iter().find_map(|e| match e {
            TrayEntry::Submenu { label, entries } if label == "Disparar" => Some(entries.clone()),
            _ => None,
        });
        let disparar = disparar.expect("o submenu Disparar");
        assert_eq!(
            disparar[0],
            TrayEntry::item("rpw:disparar:filmes/gravar-treinamento", "filmes/gravar-treinamento")
        );
        assert_eq!(
            disparar[1],
            TrayEntry::item("open:rpw:disparar:ravenrs/pr", "ravenrs/pr…"),
            "com parâmetros, abre o painel"
        );
    }

    #[test]
    fn uma_falha_nao_vista_vence_e_some_quando_aberta() {
        let v = visao(json!([job("ravenrs/pr", 5, "failed", json!([]))]), json!([]), 0);
        let fila = json!([]);
        let mut vistos = BTreeSet::new();
        let q = quadro(&ler(&v, &fila, &vistos));
        assert_eq!(q.estado, Estado::Falhou);
        assert_eq!(q.entradas[0], TrayEntry::status("Falhou: ravenrs/pr #5", Some("há 3 min".into())));
        assert_eq!(q.entradas[1], TrayEntry::item("open:rpw:build:5:ravenrs/pr", "Ver ravenrs/pr #5"));
        assert_eq!(q.entradas[2], TrayEntry::item("rpw:repetir:5:ravenrs/pr", "Repetir ravenrs/pr #5"));
        assert_eq!(q.titulo, None);
        vistos.insert(chave("ravenrs/pr", 5));
        assert_eq!(quadro(&ler(&v, &fila, &vistos)).estado, Estado::Ocioso, "vista, o ícone volta ao normal");
    }

    #[test]
    fn com_chave_de_leitores_nada_se_dispara_nem_se_repete() {
        let v = visao(json!([job("ravenrs/pr", 5, "failed", json!([]))]), json!([]), 0);
        let (fila, vistos) = (json!([]), BTreeSet::new());
        let q = quadro(&Leitura { so_le: true, ..ler(&v, &fila, &vistos) });
        assert_eq!(
            q.entradas[2],
            TrayEntry::item("rpw:repetir:5:ravenrs/pr", "Repetir ravenrs/pr #5")
                .enabled(false)
                .detail("sua chave é de Leitores: só lê")
        );
        let disparar = q.entradas.iter().find_map(|e| match e {
            TrayEntry::Submenu { label, entries } if label == "Disparar" => Some(entries.clone()),
            _ => None,
        });
        assert_eq!(
            disparar.expect("o submenu")[0],
            TrayEntry::item("rpw:disparar:ravenrs/pr", "ravenrs/pr").enabled(false)
        );
    }

    #[test]
    fn fora_do_ar_diz_o_endereco_e_nao_oferece_disparar() {
        let v = visao(json!([job("ravenrs/pr", 4, "succeeded", json!([]))]), json!([]), 0);
        let (fila, vistos) = (json!([]), BTreeSet::new());
        let q = quadro(&Leitura { fora_do_ar: Some("127.0.0.1:8090"), ..ler(&v, &fila, &vistos) });
        assert_eq!(q.estado, Estado::ForaDoAr);
        assert_eq!(
            q.entradas[0],
            TrayEntry::status("Servidor fora do ar", Some("127.0.0.1:8090 não responde".into()))
        );
        assert!(
            !q.entradas.iter().any(|e| matches!(e, TrayEntry::Submenu { label, .. } if label == "Disparar"))
        );
    }

    #[test]
    fn ocioso_diz_quando_foi_a_ultima_e_a_fila_vazia_fica_desligada() {
        let v = visao(json!([job("design-system/exportar", 8, "succeeded", json!([]))]), json!([]), 0);
        let (fila, vistos) = (json!([]), BTreeSet::new());
        let q = quadro(&ler(&v, &fila, &vistos));
        assert_eq!(q.estado, Estado::Ocioso);
        assert_eq!(q.entradas[0], TrayEntry::status("Ocioso", Some("última tarefa há 3 min".into())));
        assert_eq!(q.entradas[1], TrayEntry::item("open:rpw:fila", "Na fila: nenhuma").enabled(false));
        assert!(
            q.entradas.contains(
                &TrayEntry::item("open:rpw:build:8:design-system/exportar", "design-system/exportar #8")
                    .detail("passou · 7 min 00 s")
            )
        );
        assert_eq!(
            q.entradas.last(),
            Some(&TrayEntry::check("rpw:avisar", "Avisar quando uma tarefa terminar", true))
        );
    }

    #[test]
    fn as_maquinas_dizem_quantas_estao_pausadas_e_a_daqui_se_pausa() {
        let v = visao(json!([job("ravenrs/pr", 4, "succeeded", json!([]))]), json!([]), 0);
        let (fila, vistos) = (json!([]), BTreeSet::new());
        let maquinas = json!([
            { "name": "casa", "kind": "server", "state": "active" },
            { "name": "mesa", "kind": "agent", "state": "paused" },
        ]);
        let pausar = TrayEntry::item("rpw:pausar:casa", "Pausar esta máquina 30 min");
        let q = quadro(&Leitura { maquinas: &maquinas, pausa_esta: true, ..ler(&v, &fila, &vistos) });
        assert!(q.entradas.contains(&TrayEntry::item("open:rpw:maquinas", "2 máquinas · 1 pausada")));
        assert!(q.entradas.contains(&pausar));
        assert_eq!(pedido("rpw:pausar:casa"), Some(Pedido::Pausar("casa".to_owned())));
        // From another computer, or for who does not administer, it is not there.
        let q = quadro(&Leitura { maquinas: &maquinas, ..ler(&v, &fila, &vistos) });
        assert!(!q.entradas.contains(&pausar));
    }

    #[test]
    fn uma_versao_nova_se_abre_pelo_menu() {
        let v = visao(json!([]), json!([]), 0);
        let (fila, vistos) = (json!([]), BTreeSet::new());
        let item = TrayEntry::item("open:rpw:atualizar", "Atualizar para 0.2.0…");
        assert!(!quadro(&ler(&v, &fila, &vistos)).entradas.contains(&item));
        let q = quadro(&Leitura { atualizar: Some("0.2.0"), ..ler(&v, &fila, &vistos) });
        assert!(q.entradas.contains(&item));
        assert_eq!(pedido("open:rpw:atualizar"), Some(Pedido::Atualizar));
    }

    #[test]
    fn uma_escolha_de_outra_thread_espera_o_proximo_build() {
        let bandeja = Bandeja::new(TrayMenu::default());
        let escolher = bandeja.escolhedor();
        std::thread::spawn(move || escolher("rpw:avisar")).join().ok();
        bandeja.escolher("open:rpw:fila");
        assert_eq!(bandeja.tomar(), ["rpw:avisar", "open:rpw:fila"]);
        assert!(bandeja.tomar().is_empty(), "tomadas, saem");
    }

    #[test]
    fn mostrar_poe_o_menu_o_icone_e_o_numero() {
        let bandeja = Bandeja::new(TrayMenu::default());
        bandeja.mostrar(Quadro {
            estado: Estado::Rodando,
            titulo: Some("2".into()),
            entradas: vec![TrayEntry::Separator],
        });
        assert_eq!(bandeja.menu().entries(), [TrayEntry::Separator]);
        assert_eq!(bandeja.menu().title().as_deref(), Some("2"));
        assert!(bandeja.menu().icon().is_some_and(|i| !i.is_template()), "rodando tem cor");
        let ouvido = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let o = ouvido.clone();
        bandeja.menu().on_change(move || {
            o.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        let de_novo = Quadro {
            estado: Estado::Rodando,
            titulo: Some("2".into()),
            entradas: vec![TrayEntry::Separator],
        };
        bandeja.mostrar(de_novo);
        assert_eq!(
            ouvido.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "o mesmo estado não desenha o ícone de novo"
        );
    }

    #[test]
    fn cada_id_volta_ao_seu_pedido() {
        assert_eq!(pedido("open:rpw:build:5:ravenrs/pr"), Some(Pedido::Build("ravenrs/pr".into(), 5)));
        assert_eq!(pedido("rpw:repetir:5:ravenrs/pr"), Some(Pedido::Repetir("ravenrs/pr".into(), 5)));
        assert_eq!(pedido("rpw:disparar:backup/noturno"), Some(Pedido::Disparar("backup/noturno".into())));
        assert_eq!(
            pedido("open:rpw:disparar:ravenrs/pr"),
            Some(Pedido::DispararNoPainel("ravenrs/pr".into()))
        );
        assert_eq!(pedido("open:rpw:fila"), Some(Pedido::Fila));
        assert_eq!(pedido("rpw:avisar"), Some(Pedido::Avisar));
        assert_eq!(pedido("ravenrs:update"), None);
    }

    #[test]
    fn avisa_a_falha_o_instavel_a_volta_e_o_que_eu_pedi() {
        let antes = visao(
            json!([
                job("ravenrs/pr", 4, "failed", json!([])),
                job("filmes/gravar", 11, "succeeded", json!([])),
                job("backup/noturno", 29, "succeeded", json!([])),
                job("design-system/exportar", 7, "succeeded", json!([])),
            ]),
            json!([]),
            0,
        );
        let mut outro = job("backup/noturno", 30, "succeeded", json!([]));
        outro["last"]["actor"] = json!("cron");
        let depois = visao(
            json!([
                job("ravenrs/pr", 5, "succeeded", json!([])),
                job("filmes/gravar", 12, "unstable", json!([])),
                outro,
                job("design-system/exportar", 8, "failed", json!([])),
            ]),
            json!([]),
            0,
        );
        let avisos = avisos(&antes, &depois, "alex", false);
        let titulos: Vec<&str> = avisos.iter().map(|a| a.titulo.as_str()).collect();
        assert_eq!(
            titulos,
            [
                "ravenrs/pr #5 voltou a passar",
                "filmes/gravar #12 ficou instável",
                "design-system/exportar #8 falhou"
            ],
            "o backup do cron passou e não interrompe ninguém"
        );
        assert_eq!(
            avisos[2].acoes,
            [("ver".to_owned(), "Ver".to_owned()), ("repetir".to_owned(), "Repetir".to_owned())]
        );
        assert_eq!(avisos[2].corpo, "depois de 7 min 00 s");
    }

    #[test]
    fn a_primeira_leitura_nao_avisa_nada_e_o_que_ja_se_sabia_tambem_nao() {
        let agora = visao(json!([job("ravenrs/pr", 5, "failed", json!([]))]), json!([]), 0);
        assert!(avisos(&Json::Null, &agora, "alex", false).is_empty());
        assert!(avisos(&agora, &agora, "alex", false).is_empty());
    }

    #[test]
    fn passou_o_que_eu_pedi_avisa_e_leitores_nao_ganham_repetir() {
        let antes = visao(json!([job("design-system/exportar", 7, "succeeded", json!([]))]), json!([]), 0);
        let depois = visao(json!([job("design-system/exportar", 8, "succeeded", json!([]))]), json!([]), 0);
        assert_eq!(avisos(&antes, &depois, "alex", false)[0].titulo, "design-system/exportar #8 passou");
        let falhou = visao(json!([job("design-system/exportar", 8, "failed", json!([]))]), json!([]), 0);
        assert_eq!(avisos(&antes, &falhou, "ana", true)[0].acoes, [("ver".to_owned(), "Ver".to_owned())]);
    }
}
