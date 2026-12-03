//! The plugin `format-toml` of Raven Pennyworth: the pipeline in `.rpw.toml`.
//!
//! # Its role
//!
//! The core runs flows; it reads no file. This plugin reads the format of the house, a short TOML
//! that says what a declarative `Jenkinsfile` says without Groovy, and turns it into the flow a
//! build runs, with its parameters, post steps, publishers and time limit.
//!
//! # The file
//!
//! ```toml
//! # Keys of the top come before the first table, or TOML puts them inside it.
//! artifacts = ["target/*.tar.gz"]   # plugin artifacts
//! junit = ["**/junit.xml"]          # plugin junit
//! metrics = true                    # plugin metrics: what the steps measured
//!
//! [pipeline]
//! timeout = "30m"         # the whole build; the build is cancelled when it passes
//! keep = 10                # how many builds the job keeps
//! # "any", { label = "linux" }, { docker = { image = "rust:1" } }, { kubernetes = { … } }, or what the
//! # machine has to have and what is better if it has
//! agent = { requires = ["os:linux", "tool:cargo"], prefers = ["host:oficina"] }
//!
//! [placement]              # how to choose among the machines that serve
//! strategy = "local-first" # fastest, local-first, spread or stay
//! max_wait = "5m"
//!
//! [environment]
//! CARGO_TERM_COLOR = "always"
//!
//! [[parameters]]
//! name = "E2E"
//! type = "bool"            # bool, text or choice (with choices = ["a", "b"])
//! default = false
//! description = "Roda os testes de ponta a ponta"
//!
//! [[parameters]]
//! name = "PASTA"
//! type = "checkout"        # a folder of a checkout, which another machine can bring
//!
//! [[stages]]
//! name = "Teste"
//! when = { branch = "main" }       # or ["main", "release/*"], { pull_request = true }, { parameter = "E2E" }
//! timeout = "10m"                  # each step of the stage
//! retry = 2                        # each step tried up to 2 more times
//! lock = "maquina"                 # one build at a time holds it (plugin lock)
//! nice = 10                        # each sh runs under nice -n 10
//! container = { image = "rust:1" } # each sh runs in the image (plugin docker)
//! env = { RUST_BACKTRACE = "1" }   # each step of the stage
//! steps = [
//!   "cargo test",                                # a sh
//!   { sh = "./e2e.sh", timeout = "5m", name = "Ponta a ponta" },
//!   { sh = "npm ci", dir = "site", env = { CI = "true" }, shell = "bash" },
//!   { cargo = "clippy" },                        # plugin cargo
//!   { sh = "./so-no-linux.sh", when = "os == 'linux'" },
//!   { uses = "kubernetes/kubectl", with = { args = "apply -f k8s/" } },
//! ]
//!
//! [[stages]]
//! name = "Paralelo"
//! parallel = [
//!   { name = "linux", steps = ["make linux"] },
//!   { name = "web", steps = ["make web"] },
//! ]
//!
//! [[stages]]
//! name = "Aviso"
//! needs = ["Teste", "Paralelo"]    # what has to end before; not said, the stage above; [], nothing
//! when = { result = "failure" }    # success (as always was), failure or always; a step has it too
//!                                  # only_needs = true: only what the stages of needs did counts
//! steps = ["./avisa.sh"]
//!
//! [post]
//! always = ["./limpa.sh"]
//! failure = ["echo falhou"]
//! ```
//!
//! # How it works
//!
//! - **Every error at once**, each with its line: a field that does not exist, a value of the
//!   wrong type, a duration it cannot read, a stage with no steps, two stages with one name.
//! - **Steps are nodes.** Each step is a node of the flow with its stage ([`STAGE_KEY`](rpw_plugin_api::STAGE_KEY)) and the
//!   plugin it comes from ([`PLUGIN_KEY`](rpw_plugin_api::PLUGIN_KEY)): `sh` from `shell`, `cargo` from `cargo`, a step in a
//!   stage with `container` from `docker`, `lock` from `lock`, `uses = "p/k"` from `p`. With that
//!   plugin switched off, the core refuses the build saying "falta o plugin p".
//! - **`when.branch` and `when.pull_request`** are decided by the last part of the job's name, the
//!   head of a job of many branches (`main`, `PR-12`): a stage that does not run has its steps
//!   switched off, and they pass the build on. **`when.parameter`** is decided as the build runs,
//!   by an `if` of `ravenrs-flows` before the stage and a `merge` after it.
//! - **`when` of text**, in a stage or a step, is a [`Condition`](rpw_plugin_api::Condition) on the
//!   machine and the parameters, worked out on the machine the build runs on by the node `when`.
//! - **`agent` and `[placement]`** say where the build runs (the module `placing`); the core
//!   chooses, and moves a build that waits.
//! - **`parallel`** branches leave the step before, run at the same time (`FlowDefinition::together`)
//!   and meet in `merge` nodes after.
//! - **`needs` and `when.result`** change what a failure does. A file that says neither stops at the
//!   first step that fails, as ever. In one that says any, the stages that do not need what failed
//!   go on, each step gives its failure on an output of its own, and two nodes of this plugin
//!   decide, from what reached them, what runs next. The build still ends failed: what
//!   ran after does not undo it.
//! - **`env`, `dir`, `shell` and `expand`** are done by the step: the reader only says them in its
//!   parameters ([`ENV_KEY`](rpw_plugin_api::ENV_KEY) and its neighbours).
//! - **`timeout` and `retry` of a stage** go to each of its steps, as the node's own
//!   `timeout_ms` and `retry`.

mod build;
pub mod convert;
mod gate;
mod placing;
mod read;
mod resources;
pub mod schema;

pub use read::SHELLS;
pub use schema::schema;

use std::sync::Arc;

use ravenrs_app::{Module, ModuleManifest};
use ravenrs_flows::Catalog;
use rpw_plugin_api::{CiPlugin, FormatError, Pipeline, PipelineFormat};

/// The name of the file the format reads.
pub const FILE_NAME: &str = ".rpw.toml";

/// The plugin `format-toml`.
#[derive(Clone, Copy, Debug, Default)]
pub struct TomlFormatPlugin;

impl Module for TomlFormatPlugin {
    fn name(&self) -> &str {
        "format-toml"
    }

    fn manifest(&self) -> ModuleManifest {
        ModuleManifest::new().version(env!("CARGO_PKG_VERSION")).unwrap_or_default()
    }
}

impl CiPlugin for TomlFormatPlugin {
    fn summary(&self) -> String {
        "O pipeline em .rpw.toml: estágios, passos, parâmetros, when, post e erros com a linha.".to_owned()
    }

    fn pipeline_formats(&self) -> Vec<Arc<dyn PipelineFormat>> {
        vec![Arc::new(TomlFormat)]
    }

    fn steps(&self, catalog: &mut Catalog) {
        catalog.add(gate::Gate);
        catalog.add(gate::Split);
    }
}

/// The format `toml`. See the [crate](crate).
#[derive(Clone, Copy, Debug, Default)]
pub struct TomlFormat;

impl PipelineFormat for TomlFormat {
    fn id(&self) -> &str {
        "toml"
    }

    fn file_names(&self) -> Vec<String> {
        vec![FILE_NAME.to_owned(), rpw_plugin_api::legado::PIPELINE_FILE.to_owned()]
    }

    fn read(&self, job: &str, text: &str) -> Result<Pipeline, Vec<FormatError>> {
        read::read(job, text)
    }
}
