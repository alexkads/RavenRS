//! The plugin `format-azure-pipelines` of Raven Pennyworth: an `azure-pipelines.yml`, run as it is
//! without publishing anything, or converted into a `.rpw.toml` by `rpw azure converter`.
//!
//! # Its role
//!
//! Who keeps the pipeline in Azure Pipelines finds out that it is broken by pushing and waiting for
//! a queue. This plugin runs the same file in the house, before the push: the stages and jobs in the
//! order of the file, the conditions decided for the branch, the templates and variables expanded,
//! and the scripts for real. What would publish (a `push` of an image, a `deployment`, a task of
//! deploy) is only told of in the log, until an administrator says otherwise in the settings of the
//! job. The file can never say it.
//!
//! # How it works
//!
//! - **Reading** gives each part its line and column, and those of the template it came from.
//! - **Templates** of the same repository, `${{ if }}`, `${{ each }}`, `${{ parameters.x }}` and the
//!   functions of the expressions are solved before anything else, as Azure does.
//! - **Conditions** are decided for the branch and the reason of the build: what does not run is
//!   not in the result, and who waited for it waits for what it waited for. `$[ … ]` too.
//! - **Each job is a stage** of the `.rpw.toml`, with `needs`; each leg of a matrix too. The whole
//!   build runs in one agent and one folder.
//! - **Tasks** have their counterpart one by one (`tasks.rs`). The one with none is an error on its
//!   line, and nothing runs: a pipeline never runs with a part missing.
//! - **The flow** is made by the plugin `format-toml` from the TOML, so every format runs a
//!   pipeline the same way.
//!
//! # How to use it
//!
//! In a job, the format `azure-pipelines`. In the settings of the job, what Azure keeps outside the
//! file:
//!
//! ```toml
//! [jobs.settings.azure]
//! publicar = false                                  # the default
//! imagens = { "ubuntu-*" = "any" }                  # the label of the agent of each image
//! grupos.site = { TOKEN = "site-token", AMBIENTE = { valor = "teste" } }
//! registros.casa = { endereco = "registro.exemplo", credencial = "registro" }
//! ```
//!
//! And in a terminal, with no server:
//!
//! ```text
//! rpw azure conferir azure-pipelines.yml --branch main
//! rpw azure converter azure-pipelines.yml --saida .rpw.toml
//! ```
//!
//! Both exit with 0 when everything was converted, 1 when a part was not, 2 when asked wrong.

mod convert;
mod expression;
mod job;
mod names;
mod plan;
mod steps;
mod tasks;
mod template;
mod variables;
mod yaml;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use ravenrs_app::{EntityInfo, FieldInfo, FieldKind, Module, ModuleManifest, VersionRange};
use ravenrs_flows::Catalog;
use rpw_plugin_api::{
    CiError, CiPlugin, CliCommand, FormatContext, FormatError, Host, HttpRequest, HttpResponse, Pipeline,
    PipelineFormat, ReadFile, Route,
};
use rpw_plugin_format_toml::convert::{Asked, answer, read_input, usage};
use serde_json::{Map, Value as Json, json};

pub use convert::{Request, convert};
pub(crate) use rpw_plugin_format_toml::convert::short;
pub use rpw_plugin_format_toml::convert::{Conversion, Note, NoteKind};
pub use variables::{Origin, Registry, Settings, Source};

/// The names of the file the format reads.
pub const FILE_NAMES: [&str; 2] = ["azure-pipelines.yml", "azure-pipelines.yaml"];

/// Where the plugin keeps what it was started with; none while it is off.
type Started = Arc<Mutex<Option<Arc<dyn Host>>>>;

/// The plugin `format-azure-pipelines`.
#[derive(Clone, Default)]
pub struct AzurePipelinesPlugin {
    host: Started,
}

impl std::fmt::Debug for AzurePipelinesPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AzurePipelinesPlugin").finish_non_exhaustive()
    }
}

impl AzurePipelinesPlugin {
    /// The plugin, off.
    pub fn new() -> Self {
        Self::default()
    }
}

impl Module for AzurePipelinesPlugin {
    fn name(&self) -> &str {
        "format-azure-pipelines"
    }

    fn manifest(&self) -> ModuleManifest {
        let manifest = ModuleManifest::new().version(env!("CARGO_PKG_VERSION")).unwrap_or_default();
        match VersionRange::compatible("0.1.0") {
            Ok(range) => manifest.requires("format-toml", range),
            Err(_) => manifest,
        }
    }
}

impl CiPlugin for AzurePipelinesPlugin {
    fn summary(&self) -> String {
        "O azure-pipelines.yml: roda direto, sem publicar nada, ou vira .rpw.toml, com o que não converte na linha."
            .to_owned()
    }

    fn config(&self) -> Option<EntityInfo> {
        Some(EntityInfo::new("AzurePipelinesSettings").field(FieldInfo::new("imagens", FieldKind::Text)))
    }

    fn start(&self, host: Arc<dyn Host>) -> Result<(), CiError> {
        // Said here, and not at the first build.
        Settings::read(None, host.settings().get("imagens")).map_err(CiError::failed)?;
        *self.host.lock().unwrap_or_else(PoisonError::into_inner) = Some(host);
        Ok(())
    }

    fn stop(&self) {
        self.host.lock().unwrap_or_else(PoisonError::into_inner).take();
    }

    fn pipeline_formats(&self) -> Vec<Arc<dyn PipelineFormat>> {
        vec![Arc::new(AzurePipelinesFormat { host: self.host.clone() })]
    }

    fn steps(&self, catalog: &mut Catalog) {
        steps::add(catalog);
    }

    fn cli_commands(&self) -> Vec<Arc<dyn CliCommand>> {
        vec![Arc::new(AzureCommand)]
    }

    fn routes(&self) -> Vec<Route> {
        vec![Route::new("POST", CONVERT_ROUTE, convert_route)]
    }
}

/// Where the panel asks for a conversion. The body is
/// `{"text": "<the file>", "file"?, "branch"?, "files"?: {"<path>": "<text>"}, "settings"?}`:
/// the path of the file and the templates it uses, the branch the conditions are decided for, and
/// what `azure` says in the settings of the job. The answer is the one of the Jenkinsfile:
/// `{"toml", "complete", "notes": [{"kind", "line", "column", "what", "why"}]}`.
pub const CONVERT_ROUTE: &str = "/api/ci/azure-pipelines/convert";

fn convert_route(request: &HttpRequest) -> HttpResponse {
    let asked: Json = serde_json::from_slice(&request.body).unwrap_or_default();
    let settings = match Settings::read(asked.get("settings"), None) {
        Ok(settings) => settings,
        Err(why) => return HttpResponse::json(400, &json!({ "message": why })),
    };
    answer(request, "falta o text, com o azure-pipelines.yml", |text, asked| {
        let files = |path: &str| Ok(asked["files"][path].as_str().map(str::to_owned));
        let branch = asked["branch"].as_str().unwrap_or(BRANCH).to_owned();
        convert(
            text,
            &Request {
                file: asked["file"].as_str().unwrap_or(FILE_NAMES[0]),
                files: Some(&files),
                origin: Origin { branch, ..Origin::default() },
                parameters: &Map::new(),
                settings,
                running: false,
            },
        )
    })
}

/// The format `azure-pipelines`. See the [crate](crate).
#[derive(Clone, Default)]
pub struct AzurePipelinesFormat {
    host: Started,
}

impl std::fmt::Debug for AzurePipelinesFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AzurePipelinesFormat").finish_non_exhaustive()
    }
}

impl PipelineFormat for AzurePipelinesFormat {
    fn id(&self) -> &str {
        "azure-pipelines"
    }

    fn file_names(&self) -> Vec<String> {
        FILE_NAMES.map(str::to_owned).to_vec()
    }

    fn read(&self, job: &str, text: &str) -> Result<Pipeline, Vec<FormatError>> {
        let (settings, parameters) = (Json::Null, Map::new());
        let cx = FormatContext {
            job,
            settings: &settings,
            parameters: &parameters,
            file: FILE_NAMES[0],
            files: None,
        };
        self.read_in(&cx, text)
    }

    fn read_in(&self, cx: &FormatContext<'_>, text: &str) -> Result<Pipeline, Vec<FormatError>> {
        let host = self.host.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let images = host.and_then(|host| host.settings().get("imagens").cloned());
        let settings = Settings::read(cx.settings.get("azure"), images.as_ref())
            .map_err(|why| vec![FormatError::whole(why)])?;
        let request = Request {
            file: cx.file,
            files: cx.files,
            origin: Origin::of(cx.job, cx.settings),
            parameters: cx.parameters,
            settings,
            running: true,
        };
        convert(text, &request).pipeline(cx.job)
    }
}

/// The branch a file is converted for when none is said.
const BRANCH: &str = "main";

/// A file of this machine, with the repository it is in.
#[derive(Clone, Debug)]
pub struct LocalFile {
    root: PathBuf,
    path: String,
}

impl LocalFile {
    /// Finds the repository of `file`: the nearest folder above it with a `.git`, or else its own.
    pub fn find(file: &Path) -> Self {
        let file = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
        let own = file.parent().unwrap_or(Path::new("")).to_path_buf();
        let root = own
            .ancestors()
            .find(|folder| folder.join(".git").exists())
            .map_or(own.clone(), Path::to_path_buf);
        let path = file.strip_prefix(&root).unwrap_or(&file);
        let path: Vec<_> = path.components().map(|part| part.as_os_str().to_string_lossy()).collect();
        Self { path: path.join("/"), root }
    }

    /// The path of the file, from the root of the repository.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The name of the folder of the repository.
    pub fn repository(&self) -> String {
        self.root.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// The text of another file of the repository; `None` when there is none.
    pub fn read(&self, path: &str) -> Result<Option<String>, String> {
        match std::fs::read_to_string(self.root.join(path)) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("não consegui ler {path}: {e}")),
        }
    }
}

/// The errors of the file `text`, as a build of a job with `settings` would read it, with no
/// server; of the branch `main` when they say no other.
pub fn check(file: &LocalFile, settings: &Json, text: &str) -> Result<Pipeline, Vec<FormatError>> {
    let mut settings = settings.clone();
    if settings.pointer("/scm/reference").is_none() {
        let mut all = settings.as_object().cloned().unwrap_or_default();
        let mut scm = all.get("scm").and_then(Json::as_object).cloned().unwrap_or_default();
        scm.insert("reference".into(), json!({ "branch": BRANCH }));
        all.insert("scm".into(), Json::Object(scm));
        settings = Json::Object(all);
    }
    let files = |path: &str| file.read(path);
    let cx = FormatContext {
        job: "validar",
        settings: &settings,
        parameters: &Map::new(),
        file: file.path(),
        files: Some(&files as &ReadFile<'_>),
    };
    AzurePipelinesFormat::default().read_in(&cx, text)
}

/// Converts the file of this machine at `path`, for `branch` (`main` when not said), with what the
/// key `azure` of the settings of the job says. Its templates are read from the repository it is in.
pub fn convert_file(path: &Path, branch: Option<&str>, azure: Option<&Json>) -> Result<Conversion, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(local(path, &text, branch, Settings::read(azure, None)?, false))
}

/// Converts `text`, the file of this machine at `path`.
fn local(path: &Path, text: &str, branch: Option<&str>, settings: Settings, running: bool) -> Conversion {
    let file = LocalFile::find(path);
    let files = |path: &str| file.read(path);
    let request = Request {
        file: file.path(),
        files: Some(&files),
        origin: Origin {
            job: file.repository(),
            branch: branch.unwrap_or(BRANCH).to_owned(),
            ..Origin::default()
        },
        parameters: &Map::new(),
        settings,
        running,
    };
    convert(text, &request)
}

/// `rpw azure conferir ARQUIVO` and `rpw azure converter ARQUIVO`.
#[derive(Clone, Copy, Debug, Default)]
pub struct AzureCommand;

const USAGE: &str = "uso: rpw azure conferir ARQUIVO [--branch NOME] [--ajustes ARQ]
     rpw azure converter ARQUIVO [--branch NOME] [--ajustes ARQ] [--saida ARQ] [--substituir]";

impl CliCommand for AzureCommand {
    fn name(&self) -> &str {
        "azure"
    }

    fn summary(&self) -> String {
        "confere um azure-pipelines.yml, ou o converte em .rpw.toml, listando o que não converte".to_owned()
    }

    fn run(&self, args: &[String], out: &mut dyn Write) -> Result<i32, CiError> {
        let Some((what, args)) = args.split_first() else {
            return usage(out, USAGE, "falta dizer conferir ou converter");
        };
        let running = match what.as_str() {
            "conferir" => true,
            "converter" => false,
            other => return usage(out, USAGE, &format!("não conheço {other}")),
        };
        let asked = match Asked::read(args, &[("--branch", "do nome da branch"), ("--ajustes", "do arquivo")])
        {
            Ok(asked) => asked,
            Err(why) => return usage(out, USAGE, &why),
        };
        let Some(input) = &asked.input else { return usage(out, USAGE, "falta o azure-pipelines.yml") };
        if running && (asked.output.is_some() || asked.replace) {
            return usage(out, USAGE, "conferir não escreve arquivo: use converter");
        }
        let text = read_input(input)?;
        let given = match asked.options.get("--ajustes") {
            None => Ok(Json::Null),
            Some(path) => toml::from_str::<Json>(&read_input(Path::new(path))?)
                .map_err(|e| format!("{path} não é TOML: {}", e.message())),
        };
        let settings = match given.and_then(|given| Settings::read(Some(&given), None)) {
            Ok(settings) => settings,
            Err(why) => return usage(out, USAGE, &why),
        };
        let branch = asked.options.get("--branch").map(String::as_str);
        let conversion = local(input, &text, branch, settings, running);
        if !running {
            return conversion.deliver(&asked, out);
        }
        say(&conversion, out).map_err(|e| CiError::failed(format!("não consegui escrever: {e}")))
    }
}

/// The notes of a conversion and what they add up to. The exit code is 0 when a build would run.
fn say(conversion: &Conversion, out: &mut dyn Write) -> std::io::Result<i32> {
    for note in &conversion.notes {
        writeln!(out, "{note}")?;
    }
    let pending = conversion.pending().count();
    if pending > 0 {
        writeln!(out, "não roda: {pending} parte(s) sem equivalente")?;
        return Ok(1);
    }
    match conversion.pipeline("conferir") {
        Ok(_) => {
            writeln!(out, "roda inteiro, com {} aviso(s) ou parte(s) ignorada(s)", conversion.notes.len())?;
            Ok(0)
        }
        Err(errors) => {
            for error in errors {
                writeln!(out, "{error}")?;
            }
            Ok(1)
        }
    }
}
