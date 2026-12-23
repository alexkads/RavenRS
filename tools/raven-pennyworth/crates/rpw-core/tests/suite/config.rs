//! The configuration as code against pipelines that a build could not read (#1267): one with an error
//! refuses the whole file and changes nothing, and what only a build can read is left to it.

use std::sync::Arc;

use ravenrs_app::{Module, ModuleManifest};
use rpw_core::config::{ApplyError, PipelineError, ServerConfig};
use rpw_core::{Ci, JobSpec};
use rpw_plugin_api::testing::FakeLines;
use rpw_plugin_api::{CiPlugin, FormatContext, FormatError, Pipeline, PipelineFormat};

use crate::common::ready;

/// A plugin whose format needs a repository: its text names the file of it that has the lines of
/// `fake-lines`, or says `só na main`, which only the job of that branch runs. Blank is an error.
struct Modelos;

impl Module for Modelos {
    fn name(&self) -> &str {
        "modelos"
    }
    fn manifest(&self) -> ModuleManifest {
        ModuleManifest::new().version("1.0.0").unwrap_or_default()
    }
}

impl CiPlugin for Modelos {
    fn pipeline_formats(&self) -> Vec<Arc<dyn PipelineFormat>> {
        vec![Arc::new(Modelo)]
    }
}

struct Modelo;

impl PipelineFormat for Modelo {
    fn id(&self) -> &str {
        "modelo"
    }
    fn file_names(&self) -> Vec<String> {
        vec!["modelo.txt".to_owned()]
    }
    fn read(&self, _: &str, _: &str) -> Result<Pipeline, Vec<FormatError>> {
        Err(vec![FormatError::whole("não há repositório")])
    }
    fn read_in(&self, cx: &FormatContext<'_>, text: &str) -> Result<Pipeline, Vec<FormatError>> {
        let Some(files) = cx.files else { return self.read(cx.job, text) };
        match text.trim() {
            "" => Err(vec![FormatError::whole("vazio")]),
            "só na main" if cx.job.ends_with("/main") => FakeLines.read(cx.job, "Build: compila"),
            "só na main" => Err(vec![FormatError::whole("só na main")]),
            file => match files(file) {
                Ok(lines) => FakeLines.read(cx.job, &lines.unwrap_or_default()),
                Err(why) => Err(vec![FormatError::at(1, why)]),
            },
        }
    }
}

fn config(text: &str) -> ServerConfig {
    ServerConfig::parse(text).expect("reads")
}

/// A job `name` of the format `format`, as the file says it, with the lines `more`.
fn job(name: &str, format: &str, pipeline: &str, more: &str) -> String {
    format!(
        "[[jobs]]\nname = \"{name}\"\nformat = \"{format}\"\npipeline = \"\"\"\n{pipeline}\"\"\"\n{more}\n"
    )
}

/// The errors `ci` refuses the file `text` for.
fn refused(ci: &Ci, text: &str) -> Vec<PipelineError> {
    match ci.apply_config(&config(text), true).expect_err("refused") {
        ApplyError::Pipelines(errors) => errors,
        other @ ApplyError::Core(_) => panic!("not for its pipelines: {other}"),
    }
}

#[test]
fn a_pipeline_with_an_error_refuses_the_whole_file_and_changes_nothing() {
    let ci = ready();
    ci.save_job(JobSpec::new("site", "fake-lines", "Build: antes")).expect("saved");
    ci.save_job(JobSpec::new("velho", "fake-lines", "Build: antes")).expect("saved");
    let before = ci.jobs().expect("jobs");
    let folders = ci.folders().expect("folders");

    let head = "url = \"http://ci\"\n[folders]\napps = \"Aplicativos\"\n";
    let good = job("site", "fake-lines", "Build: depois\n", "");
    let bad = job("apps/loja", "fake-lines", "Build: compila\nsem dois pontos\nnem aqui\n", "");
    let errors = refused(&ci, &format!("{head}{good}{bad}"));
    let at = |line| PipelineError {
        job: "apps/loja".to_owned(),
        file: None,
        line: Some(line),
        message: "falta o ':' entre o estágio e o passo".to_owned(),
    };
    assert_eq!(errors, [at(2), at(3)], "every error, on its line");
    assert_eq!(
        ApplyError::Pipelines(errors).to_string(),
        "job apps/loja: linha 2 do pipeline: falta o ':' entre o estágio e o passo\n\
         job apps/loja: linha 3 do pipeline: falta o ':' entre o estágio e o passo\n\
         nada foi aplicado: os jobs ficam como estavam"
    );
    assert_eq!(ci.jobs().expect("jobs"), before, "neither changed, made nor removed");
    assert_eq!(ci.folders().expect("folders"), folders);
    assert_eq!(ci.url().expect("url"), None);

    // The same file with the pipeline fixed is applied whole.
    let fixed = job("apps/loja", "fake-lines", "Build: compila\n", "");
    let changes = ci.apply_config(&config(&format!("{head}{good}{fixed}")), true).expect("applied");
    for change in ["site: mudado", "apps/loja: criado", "velho: removido"] {
        assert!(changes.iter().any(|said| said == change), "{change}: {changes:?}");
    }
    assert_eq!(ci.url().expect("url").as_deref(), Some("http://ci"));
}

#[test]
fn what_only_a_build_can_read_is_left_to_it() {
    let ci = ready();
    ci.add_plugin(Arc::new(Modelos));
    ci.apply_plugins().expect("on");
    let scm = "settings = { scm = { id = \"git\", url = \"u\" } }";
    let from_scm = "settings = { pipeline_from = \"scm\", scm = { id = \"git\", url = \"u\" } }";
    let branches = "settings = { branches = { id = \"git\", url = \"u\" } }";
    let left = [
        ("no plugin on reads its format", job("a", "de-outro-plugin", "x", "")),
        ("it takes another file of the repository", job("b", "modelo", "comum.txt", scm)),
        ("the repository has it, and it is blank here", job("c", "modelo", "", from_scm)),
        ("each branch reads it, with a repository", job("d", "modelo", "só na main", branches)),
    ];
    for (why, text) in left {
        let changes = ci.apply_config(&config(&text), false).unwrap_or_else(|e| panic!("{why}: {e}"));
        assert!(changes.iter().any(|said| said.ends_with(": criado")), "{why}: {changes:?}");
    }

    // What no build could run is refused all the same.
    for (text, said) in [
        (job("e", "modelo", "comum.txt", ""), "job e: não há repositório"),
        (job("f", "modelo", "só na main", scm), "job f: só na main"),
        (job("g", "modelo", "", scm), "job g: vazio"),
    ] {
        let errors: Vec<String> = refused(&ci, &text).iter().map(ToString::to_string).collect();
        assert_eq!(errors, [said]);
    }
}
