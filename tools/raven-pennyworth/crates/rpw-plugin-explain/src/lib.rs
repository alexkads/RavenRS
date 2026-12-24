//! The plugin `explain` of Raven Pennyworth: why a build failed, in two or three sentences, written by a
//! model of AI that runs on the machine (#942).
//!
//! # Its role
//!
//! Whoever looks at a build that failed, with no session of AI open (a person in the panel, a
//! script), gets the cause and what to change without reading the log. Nothing leaves the machine:
//! the model is local, from `ravenrs-ai`, and what it reads is the summary of the build (#941),
//! with the secrets already hidden.
//!
//! # How it works
//!
//! - **Off from the start** ([`CiPlugin::on_from_the_start`]): it needs the program of the model
//!   and a model downloaded, which a server does not have until someone installs them.
//! - **The model never runs in the server's process.** A model takes from 1 to 5 GB, and the
//!   service of the RPM holds the server to 256 MB. The plugin hands the summary to the program
//!   `rpw-explicador` ([`explainer`]) and reads its answer:
//!   - through the socket of systemd `socket` (`/run/rpw/explicador.sock` unless said), when
//!     it is there: the RPM's `rpw-explicador.socket` starts, for each request, an instance of
//!     its own with its own limit of memory and no network, which ends with the answer;
//!   - otherwise, the program `programa` (`rpw-explicador` beside the server unless said), run
//!     as a child with the summary on its input, as on a desktop or in a test.
//! - **`POST /api/ci/build/explain?job=&number=`** (Executores and Administradores) explains the
//!   build, or gives the explanation kept before, without running the model again. It refuses a
//!   build that did not fail. **`GET`** on the same path gives the one kept, or 404.
//! - **It waits [`WAIT`] at most** (#1370). The server answers no request after a minute, and on a
//!   busy machine the model takes minutes: the work goes on in a thread of its own, and the
//!   answer is `202 {"estado": "explicando"}`. `GET` says the same until the explanation is kept,
//!   and then gives it; a model that failed is said once by the next `GET`. Asking again while it
//!   explains starts nothing new.
//! - **What it keeps**: the attachment `explicacao.md`, of kind [`KIND`], with the build, its
//!   summary naming the model and how long it took.
//!
//! # Settings
//!
//! | Setting | Default | What it does |
//! |---|---|---|
//! | `modelo` | `qwen3-1.7b-q4` | the model of `ravenrs-ai` that writes it |
//! | `socket` | `/run/rpw/explicador.sock` | the socket of systemd that starts the program |
//! | `programa` | `rpw-explicador` beside the server | the program, when there is no socket |
//! | `pasta` | `modelos` in the plugin's folder | where the program finds the models, when run as a child |
//! | `prazo_s` | 300 | how long it may take |
//! | `espera_s` | 45 | how long a request waits before it answers `explicando` (1 to 55) |

use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ravenrs_app::{EntityInfo, FieldInfo, FieldKind, Module, ModuleManifest};
use rpw_plugin_api::{Attachment, CiError, CiPlugin, Host, HttpRequest, HttpResponse, Permission, Route};
use serde_json::{Value, json};

pub mod explainer;

/// The kind of the attachment it keeps.
pub const KIND: &str = "explicacao";
/// The name of the attachment.
pub const NAME: &str = "explicacao.md";
/// The path of its routes.
pub const PATH: &str = "/api/ci/build/explain";

/// How long a request waits for the model before it answers that it is still explaining, unless
/// `espera_s` says: under the minute after which the server answers no request (#1370).
pub const WAIT: Duration = Duration::from_secs(45);

/// How long a request waits for the model, as the settings say.
fn wait(host: &dyn Host) -> Duration {
    host.settings()
        .get("espera_s")
        .and_then(Value::as_u64)
        .map_or(WAIT, |s| Duration::from_secs(s.clamp(1, 55)))
}

type Shared = Arc<Mutex<Option<Arc<dyn Host>>>>;

/// How an explanation asked for is going, by job and number.
#[derive(Clone, Debug)]
enum Going {
    /// The model runs, since then.
    Running(Instant),
    /// It failed, with the status and the words to answer once.
    Failed(u16, String),
}

type Work = Arc<Mutex<HashMap<(String, u64), Going>>>;

/// The plugin `explain`.
#[derive(Default)]
pub struct ExplainPlugin {
    host: Shared,
    work: Work,
}

impl std::fmt::Debug for ExplainPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExplainPlugin").finish_non_exhaustive()
    }
}

impl ExplainPlugin {
    /// The plugin, switched off until the core starts it.
    pub fn new() -> Self {
        Self::default()
    }
}

impl Module for ExplainPlugin {
    fn name(&self) -> &str {
        "explain"
    }

    fn manifest(&self) -> ModuleManifest {
        ModuleManifest::new()
            .version(env!("CARGO_PKG_VERSION"))
            .unwrap_or_default()
            .capability(Permission::Process.capability())
            .capability(Permission::Disk.capability())
    }
}

impl CiPlugin for ExplainPlugin {
    fn summary(&self) -> String {
        "Explica por que um build falhou, com uma IA local, fora do processo do servidor.".to_owned()
    }

    fn on_from_the_start(&self) -> bool {
        false
    }

    fn config(&self) -> Option<EntityInfo> {
        Some(
            EntityInfo::new("ExplainSettings")
                .field(FieldInfo::new("modelo", FieldKind::Text))
                .field(FieldInfo::new("socket", FieldKind::Text))
                .field(FieldInfo::new("programa", FieldKind::Text))
                .field(FieldInfo::new("pasta", FieldKind::Text))
                .field(FieldInfo::new("prazo_s", FieldKind::Integer))
                .field(FieldInfo::new("espera_s", FieldKind::Integer)),
        )
    }

    fn start(&self, host: Arc<dyn Host>) -> Result<(), CiError> {
        host.require(Permission::Process, "rodar o programa que explica as falhas")?;
        *self.host.lock().unwrap_or_else(PoisonError::into_inner) = Some(host);
        Ok(())
    }

    fn stop(&self) {
        self.host.lock().unwrap_or_else(PoisonError::into_inner).take();
    }

    fn routes(&self) -> Vec<Route> {
        let (asked, read) = (self.host.clone(), self.host.clone());
        let (asked_work, read_work) = (self.work.clone(), self.work.clone());
        vec![
            Route::new("POST", PATH, move |request| answer(&asked, &asked_work, request, true)),
            Route::new("GET", PATH, move |request| answer(&read, &read_work, request, false)),
        ]
    }
}

fn refused(status: u16, message: impl Into<String>) -> HttpResponse {
    HttpResponse::json(status, &json!({ "error": "explain", "message": message.into() }))
}

/// The status and the words of a failure of the explanation.
fn failure(e: &CiError) -> (u16, String) {
    match e {
        CiError::Settings { reason, .. } => (400, reason.clone()),
        CiError::Unavailable(message) => (404, message.clone()),
        e => (500, e.to_string()),
    }
}

/// What is answered while the model still runs.
fn still_explaining(job: &str, number: u64, since: Instant) -> HttpResponse {
    HttpResponse::json(
        202,
        &json!({ "job": job, "number": number, "estado": "explicando", "ha_s": since.elapsed().as_secs() }),
    )
}

/// The explanation of `job` #`number` made in a thread of its own, waited for [`WAIT`] at most.
fn make_in_the_background(host: Arc<dyn Host>, work: &Work, job: &str, number: u64) -> HttpResponse {
    let key = (job.to_owned(), number);
    let started = {
        let mut going = work.lock().unwrap_or_else(PoisonError::into_inner);
        match going.get(&key) {
            Some(Going::Running(since)) => Some(*since),
            _ => {
                going.insert(key.clone(), Going::Running(Instant::now()));
                None
            }
        }
    };
    if let Some(since) = started {
        // Somebody asked already: wait for that one, not a model more.
        let until = Instant::now() + wait(host.as_ref());
        while Instant::now() < until {
            match explanation(host.as_ref(), job, number, false) {
                Ok(Some(body)) => return HttpResponse::json(200, &body),
                Ok(None)
                    if matches!(
                        work.lock().unwrap_or_else(PoisonError::into_inner).get(&key),
                        Some(Going::Running(_))
                    ) =>
                {
                    std::thread::sleep(Duration::from_millis(500));
                }
                _ => break,
            }
        }
        return still_explaining(job, number, since);
    }
    let limit = wait(host.as_ref());
    let (send, made) = mpsc::channel();
    let (shared, owned_job) = (work.clone(), job.to_owned());
    let since = Instant::now();
    let spawned = std::thread::Builder::new().name("rpw-explica".to_owned()).spawn(move || {
        let result = explanation(host.as_ref(), &owned_job, number, true);
        let mut going = shared.lock().unwrap_or_else(PoisonError::into_inner);
        match &result {
            Ok(_) => {
                going.remove(&(owned_job.clone(), number));
            }
            Err(e) => {
                let (status, words) = failure(e);
                going.insert((owned_job.clone(), number), Going::Failed(status, words));
            }
        }
        drop(going);
        let _ = send.send(result);
    });
    if let Err(e) = spawned {
        work.lock().unwrap_or_else(PoisonError::into_inner).remove(&key);
        return refused(500, e.to_string());
    }
    match made.recv_timeout(limit) {
        Ok(Ok(Some(body))) => HttpResponse::json(200, &body),
        Ok(Ok(None)) => {
            refused(404, format!("o build {job} #{number} ainda não tem explicação: peça com POST"))
        }
        Ok(Err(e)) => {
            // Said here: the next GET need not say it again.
            work.lock().unwrap_or_else(PoisonError::into_inner).remove(&key);
            let (status, words) = failure(&e);
            refused(status, words)
        }
        Err(_) => still_explaining(job, number, since),
    }
}

/// The answer to `request`: the explanation kept, or, when `make`, one made now and kept.
fn answer(shared: &Shared, work: &Work, request: &HttpRequest, make: bool) -> HttpResponse {
    let Some(host) = shared.lock().unwrap_or_else(PoisonError::into_inner).clone() else {
        return refused(
            503,
            "o plugin explain está desligado: ligue-o na página Plugins do painel, ou com rpw plugins ligar explain --servidor URL",
        );
    };
    if make && !request.may_run() {
        return refused(403, "só Executores e Administradores pedem a explicação de um build");
    }
    let Some(job) = request.query.get("job").filter(|job| !job.is_empty()) else {
        return refused(400, "falta job na consulta");
    };
    let Some(number) = request.query.get("number").and_then(|n| n.parse::<u64>().ok()) else {
        return refused(400, "falta number na consulta, um número");
    };
    if make {
        // A build that passed, or one not there, is refused at once, with no thread.
        if let Err(e) = explanation(host.as_ref(), job, number, false).and_then(|kept| match kept {
            Some(_) => Ok(()),
            None => must_have_failed(host.as_ref(), job, number),
        }) {
            let (status, words) = failure(&e);
            return refused(status, words);
        }
        return make_in_the_background(host, work, job, number);
    }
    let key = (job.clone(), number);
    let going = work.lock().unwrap_or_else(PoisonError::into_inner).get(&key).cloned();
    match going {
        Some(Going::Running(since)) => return still_explaining(job, number, since),
        Some(Going::Failed(status, words)) => {
            work.lock().unwrap_or_else(PoisonError::into_inner).remove(&key);
            return refused(status, words);
        }
        None => {}
    }
    match explanation(host.as_ref(), job, number, false) {
        Ok(Some(body)) => HttpResponse::json(200, &body),
        Ok(None) => refused(404, format!("o build {job} #{number} ainda não tem explicação: peça com POST")),
        Err(CiError::Settings { reason, .. }) => refused(400, reason),
        Err(CiError::Unavailable(message)) => refused(404, message),
        Err(e) => refused(500, e.to_string()),
    }
}

/// The explanation kept with the build, or, with `make`, one made now and kept; `None` when there
/// is none and it is not to be made.
pub fn explanation(host: &dyn Host, job: &str, number: u64, make: bool) -> Result<Option<Value>, CiError> {
    if let Some(kept) = host.attachments(job, Some(number), KIND)?.into_iter().next() {
        let (info, bytes) = host.attachment(kept.id)?;
        return Ok(Some(json!({
            "job": job,
            "number": number,
            "texto": String::from_utf8_lossy(&bytes),
            "modelo": info.summary.get("modelo"),
            "ms": info.summary.get("ms"),
            "guardada": true,
        })));
    }
    if !make {
        return Ok(None);
    }
    must_have_failed(host, job, number)?;
    let summary = host.build_summary(job, number)?;
    let settings = host.settings();
    let made = explainer::explain(host, &settings, &summary)?;
    let text = format!("{}\n", made.text.trim());
    let attachment = Attachment::new(KIND, NAME, "text/markdown", text.clone().into_bytes())
        .summary(json!({ "modelo": made.model, "ms": made.ms }));
    host.attach(job, number, &attachment)?;
    Ok(Some(json!({
        "job": job,
        "number": number,
        "texto": text,
        "modelo": made.model,
        "ms": made.ms,
        "guardada": false,
    })))
}

/// Refuses a build that did not fail: it has nothing to explain.
fn must_have_failed(host: &dyn Host, job: &str, number: u64) -> Result<(), CiError> {
    let summary = host.build_summary(job, number)?;
    let status = summary.get("status").and_then(Value::as_str).unwrap_or_default();
    if status != "failed" {
        return Err(CiError::settings(
            "number",
            format!("o build {job} #{number} não falhou ({status}): não há falha para explicar"),
        ));
    }
    Ok(())
}

/// How long the model may take unless the settings say.
pub(crate) fn deadline(settings: &Value) -> Duration {
    Duration::from_secs(settings.get("prazo_s").and_then(Value::as_u64).unwrap_or(300).max(1))
}
