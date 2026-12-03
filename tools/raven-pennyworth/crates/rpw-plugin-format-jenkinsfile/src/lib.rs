//! The plugin `format-jenkinsfile` of Raven Pennyworth: a declarative `Jenkinsfile`, read as it is or
//! converted into a `.rpw.toml` by `rpw converter`.
//!
//! # Its role
//!
//! Moving from Jenkins should not mean writing every job again. This plugin reads the declarative
//! part of a `Jenkinsfile` (the `pipeline { }` with its agent, environment, parameters, options,
//! stages, `when`, `parallel` and `post`) and says the same pipeline in the format of the house. It
//! never guesses: what has no counterpart is listed with its line and why, and the rest is still
//! converted.
//!
//! # How it works
//!
//! - **Reading** is a small reader of the Groovy the declarative pipeline uses: calls with and
//!   without parentheses, named arguments, blocks, the four kinds of strings with their escapes and
//!   interpolation. `script { }` and `expression { }` are kept as text, unread.
//! - **Converting** writes the `.rpw.toml`. Every part ends converted, **ignored** (Raven Pennyworth
//!   does it alone, like `checkout scm`, or it belongs to the job, like `triggers`), or **not
//!   converted** (Groovy code, steps with no counterpart). A part converted
//!   with a difference, like the `timeout` of a stage that becomes the limit of each step, is a
//!   **warning**. Every note goes in comments at the start of the TOML, with the line in the
//!   `Jenkinsfile`.
//! - **`${env.X}` and `${params.X}`** in a `sh` become `${X}`: the core puts each parameter in
//!   the environment of the build, under its name, as Jenkins does. Any other interpolation is
//!   Groovy code and is not converted.
//! - **The flow** is made by the plugin `format-toml` from the TOML: this plugin depends on it
//!   and makes no flow of its own, so the two formats never run a pipeline differently.
//! - **As a format** (`jenkinsfile`, file `Jenkinsfile`), a job reads the `Jenkinsfile` of its
//!   repository straight. With any part not converted, the job is refused with an error on each
//!   line, so a pipeline never runs with a part missing.
//!
//! # How to use it
//!
//! ```text
//! rpw converter Jenkinsfile                      # the TOML on the screen
//! rpw converter Jenkinsfile --saida .rpw.toml
//! rpw converter Jenkinsfile --saida .rpw.toml --substituir
//! ```
//!
//! It exits with 0 when everything was converted, 1 when a part was not, 2 when asked wrong.

mod convert;
mod groovy;

use std::io::Write;
use std::sync::Arc;

use ravenrs_app::{Module, ModuleManifest, VersionRange};
use rpw_plugin_api::{
    CiError, CiPlugin, CliCommand, FormatError, HttpRequest, HttpResponse, Pipeline, PipelineFormat, Route,
};
use rpw_plugin_format_toml::convert::{Asked, answer, read_input, usage};

pub use convert::convert;
pub use rpw_plugin_format_toml::convert::{Conversion, Note, NoteKind};

/// The name of the file the format reads.
pub const FILE_NAME: &str = "Jenkinsfile";

/// The plugin `format-jenkinsfile`.
#[derive(Clone, Copy, Debug, Default)]
pub struct JenkinsfilePlugin;

impl Module for JenkinsfilePlugin {
    fn name(&self) -> &str {
        "format-jenkinsfile"
    }

    fn manifest(&self) -> ModuleManifest {
        let manifest = ModuleManifest::new().version(env!("CARGO_PKG_VERSION")).unwrap_or_default();
        match VersionRange::compatible("0.1.0") {
            Ok(range) => manifest.requires("format-toml", range),
            Err(_) => manifest,
        }
    }
}

impl CiPlugin for JenkinsfilePlugin {
    fn summary(&self) -> String {
        "O Jenkinsfile declarativo: lido direto ou convertido em .rpw.toml, com o que não converte na linha."
            .to_owned()
    }

    fn pipeline_formats(&self) -> Vec<Arc<dyn PipelineFormat>> {
        vec![Arc::new(JenkinsfileFormat)]
    }

    fn cli_commands(&self) -> Vec<Arc<dyn CliCommand>> {
        vec![Arc::new(ConvertCommand)]
    }

    fn routes(&self) -> Vec<Route> {
        vec![Route::new("POST", CONVERT_ROUTE, convert_route)]
    }
}

/// Where the panel asks for a conversion: `{"text": "<Jenkinsfile>"}` gives
/// `{"toml", "complete", "notes": [{"kind", "line", "column", "what", "why"}]}`, for anyone signed
/// in (#919).
pub const CONVERT_ROUTE: &str = "/api/ci/jenkinsfile/convert";

fn convert_route(request: &HttpRequest) -> HttpResponse {
    answer(request, "falta o text, com o Jenkinsfile", |text, _| convert(text))
}

/// The format `jenkinsfile`. See the [crate](crate).
#[derive(Clone, Copy, Debug, Default)]
pub struct JenkinsfileFormat;

impl PipelineFormat for JenkinsfileFormat {
    fn id(&self) -> &str {
        "jenkinsfile"
    }

    fn file_names(&self) -> Vec<String> {
        vec![FILE_NAME.to_owned()]
    }

    fn read(&self, job: &str, text: &str) -> Result<Pipeline, Vec<FormatError>> {
        convert(text).pipeline(job)
    }
}

/// `rpw converter ARQUIVO [--saida ARQ] [--substituir]`.
#[derive(Clone, Copy, Debug, Default)]
pub struct ConvertCommand;

const USAGE: &str = "uso: rpw converter ARQUIVO [--saida ARQ] [--substituir]";

impl CliCommand for ConvertCommand {
    fn name(&self) -> &str {
        "converter"
    }

    fn summary(&self) -> String {
        "converte um Jenkinsfile declarativo em .rpw.toml, listando o que não converte".to_owned()
    }

    fn run(&self, args: &[String], out: &mut dyn Write) -> Result<i32, CiError> {
        let asked = match Asked::read(args, &[]) {
            Ok(asked) => asked,
            Err(why) => return usage(out, USAGE, &why),
        };
        let Some(input) = &asked.input else { return usage(out, USAGE, "falta o Jenkinsfile") };
        convert(&read_input(input)?).deliver(&asked, out)
    }
}
