//! An `azure-pipelines.yml` run as it is, in the core (#1250). Every file here is made up. Scripts
//! are said for `sh` and for `cmd`, so the tests run on Linux, macOS and Windows.
#![allow(clippy::expect_used, reason = "tests fail loudly")]

use std::sync::Arc;

use rpw_core::config::{JobConfig, PluginConfig, ServerConfig};
use rpw_core::{Ci, JobSpec};
use rpw_plugin_api::{BuildRequest, BuildStatus};
use rpw_plugin_artifacts::ArtifactsPlugin;
use rpw_plugin_format_azure_pipelines::AzurePipelinesPlugin;
use rpw_plugin_format_toml::TomlFormatPlugin;
use rpw_plugin_shell::ShellPlugin;
use serde_json::{Value, json};

fn ci() -> Ci {
    let ci = Ci::in_memory().expect("a core");
    ci.add_plugin(Arc::new(TomlFormatPlugin));
    ci.add_plugin(Arc::new(ShellPlugin::new()));
    ci.add_plugin(Arc::new(ArtifactsPlugin::new()));
    ci.add_plugin(Arc::new(AzurePipelinesPlugin::new()));
    ci.apply_plugins().expect("on");
    ci
}

/// What [`ServerConfig`] says of applying a job of `pipeline` with `settings`, and `plugin` as the
/// settings of the plugin of this format.
fn applied(pipeline: &str, settings: Value, plugin: Option<Value>) -> Result<Vec<String>, String> {
    let mut config = ServerConfig::default();
    config.jobs.push(JobConfig {
        name: "loja".to_owned(),
        format: Some("azure-pipelines".to_owned()),
        pipeline: Some(pipeline.to_owned()),
        settings: Some(settings),
        ..JobConfig::default()
    });
    if plugin.is_some() {
        let plugin = PluginConfig { enabled: None, settings: plugin };
        config.plugins.insert("format-azure-pipelines".to_owned(), plugin);
    }
    ci().apply_config(&config, false).map_err(|e| e.to_string())
}

/// The core after a build of `pipeline`, whose job says `settings`, and the number of the build.
fn built(format: &str, pipeline: &str, mut settings: Value) -> (Ci, u64) {
    let ci = ci();
    // Any agent: a file that asks for none would go to a Linux one.
    settings["azure"]["imagens"] = json!({ "*": "any" });
    let mut job = JobSpec::new("loja", format, pipeline).every_request();
    job.settings = settings;
    ci.save_job(job).expect("saved");
    let number = ci.request_build(BuildRequest::new("loja", "teste")).expect("asked").number;
    ci.work_until_idle("e1").expect("runs");
    (ci, number)
}

/// The status and the log of a build of `pipeline`.
fn run_with(format: &str, pipeline: &str, settings: Value) -> (BuildStatus, Vec<String>) {
    let (ci, number) = built(format, pipeline, settings);
    let log = ci.build_log("loja", number, 0).expect("log");
    let log = log.into_iter().map(|l| l.text.trim().to_owned()).collect();
    (ci.build("loja", number).expect("build").status, log)
}

fn run(pipeline: &str) -> (BuildStatus, Vec<String>) {
    run_with("azure-pipelines", pipeline, json!({}))
}

/// The lines of `log` that are one of `words`, in order.
fn said<'a>(log: &'a [String], words: &[&str]) -> Vec<&'a str> {
    log.iter().map(String::as_str).filter(|line| words.contains(line)).collect()
}

/// A script that writes a line of command, as `sh` and as `cmd` read it.
fn command(line: &str) -> String {
    if cfg!(windows) { format!("'echo {line}'") } else { format!("'echo \"{line}\"'") }
}

/// What writes the variable `name` after `before`, from the environment.
fn show(before: &str, name: &str) -> String {
    if cfg!(windows) { format!("echo {before}%{name}%") } else { format!("echo {before}${name}") }
}

#[test]
fn the_jobs_run_in_the_order_of_their_dependencies_as_the_same_toml_does() {
    let azure = "\
stages:
- stage: Build
  jobs:
  - job: pacote
    dependsOn: [api, site]
    steps:
    - script: echo pacote
  - job: site
    dependsOn: api
    steps:
    - script: echo site
  - job: api
    steps:
    - script: echo api
- stage: Fim
  jobs:
  - job: aviso
    steps:
    - script: echo aviso
";
    let toml = r#"
[[stages]]
name = "Build / pacote"
needs = ["Build / api", "Build / site"]
steps = ["echo pacote"]

[[stages]]
name = "Build / site"
needs = ["Build / api"]
steps = ["echo site"]

[[stages]]
name = "Build / api"
needs = []
steps = ["echo api"]

[[stages]]
name = "Fim / aviso"
needs = ["Build / pacote"]
steps = ["echo aviso"]
"#;
    let words = ["api", "site", "pacote", "aviso"];
    let (status, log) = run(azure);
    assert_eq!(status, BuildStatus::Succeeded, "{log:?}");
    assert_eq!(said(&log, &words), words, "{log:?}");
    let (status, toml) = run_with("toml", toml, json!({}));
    assert_eq!(status, BuildStatus::Succeeded, "{toml:?}");
    assert_eq!(said(&toml, &words), said(&log, &words));
}

#[test]
fn a_file_with_only_steps_and_one_with_only_jobs_run() {
    let (status, log) = run("steps:\n- script: echo um\n- script: echo dois\n");
    assert_eq!(status, BuildStatus::Succeeded, "{log:?}");
    assert_eq!(said(&log, &["um", "dois"]), ["um", "dois"]);
    let (status, log) = run("jobs:\n- job: a\n  steps:\n  - script: echo um\n");
    assert_eq!(status, BuildStatus::Succeeded, "{log:?}");
    assert_eq!(said(&log, &["um"]), ["um"]);
}

#[test]
fn a_variable_a_step_sets_reaches_the_next_one_by_its_macro_and_by_the_environment() {
    let (status, log) = run(&format!(
        "\
variables:
  base: '1.0'
steps:
- script: {set}
- script: echo macro=$(versao)
- script: {env}
- script: {secret}
- script: echo segredo=$(senha)
",
        set = command("##vso[task.setvariable variable=versao]$(base).$(Build.BuildId)"),
        env = show("ambiente=", "VERSAO"),
        secret = command("##vso[task.setvariable variable=senha;issecret=true]abacaxi"),
    ));
    assert_eq!(status, BuildStatus::Succeeded, "{log:?}");
    assert_eq!(said(&log, &["macro=1.0.1", "ambiente=1.0.1"]), ["macro=1.0.1", "ambiente=1.0.1"], "{log:?}");
    assert!(log.iter().any(|line| line.starts_with("segredo=")), "{log:?}");
    assert!(!log.iter().any(|line| line.contains("segredo=abacaxi")), "{log:?}");
}

#[test]
fn what_is_asked_to_run_always_runs_after_a_failure_and_the_build_ends_failed() {
    let (status, log) = run("\
jobs:
- job: testes
  steps:
  - script: echo antes
  - script: exit 3
  - script: echo depois
  - script: echo limpeza
    condition: always()
  - script: echo aviso
    condition: failed()
- job: pacote
  dependsOn: testes
  steps:
  - script: echo pacote
- job: relatorio
  dependsOn: testes
  condition: always()
  steps:
  - script: echo relatorio
");
    assert_eq!(status, BuildStatus::Failed, "{log:?}");
    let words = ["antes", "depois", "limpeza", "aviso", "pacote", "relatorio"];
    assert_eq!(said(&log, &words), ["antes", "limpeza", "aviso", "relatorio"], "{log:?}");
}

#[test]
fn a_step_that_may_fail_does_not_stop_the_ones_after_it() {
    let (status, log) = run("\
steps:
- script: exit 1
  continueOnError: true
- script: echo segue
");
    assert_eq!(said(&log, &["segue"]), ["segue"], "{log:?}");
    assert_eq!(status, BuildStatus::Unstable, "{log:?}");
}

#[test]
fn a_deployment_is_skipped_and_the_build_says_why() {
    let yaml = "\
jobs:
- job: imagem
  steps:
  - script: echo imagem
- deployment: site
  dependsOn: imagem
  environment: producao
  strategy:
    runOnce:
      deploy:
        steps:
        - script: echo publicado
";
    let (status, log) = run(yaml);
    assert_eq!(status, BuildStatus::Succeeded, "{log:?}");
    assert_eq!(said(&log, &["imagem", "publicado"]), ["imagem"], "{log:?}");
    let told = |what: &str| log.iter().any(|line| line.contains(what));
    assert!(told("pulado por ser publicação") && told("producao"), "{log:?}");
    assert!(told("azure.publicar"), "{log:?}");
    let (status, log) = run_with("azure-pipelines", yaml, json!({ "azure": { "publicar": true } }));
    assert_eq!(status, BuildStatus::Succeeded, "{log:?}");
    assert_eq!(said(&log, &["imagem", "publicado"]), ["imagem", "publicado"], "{log:?}");
}

#[test]
fn an_artifact_passes_from_one_job_to_the_next() {
    let read = if cfg!(windows) {
        "type $(Pipeline.Workspace)\\pacote\\nome.txt"
    } else {
        "cat $(Pipeline.Workspace)/pacote/nome.txt"
    };
    let (status, log) = run(&format!(
        "\
jobs:
- job: monta
  steps:
  - script: echo conteudo> $(Build.ArtifactStagingDirectory)/nome.txt
  - publish: $(Build.ArtifactStagingDirectory)
    artifact: pacote
- job: usa
  dependsOn: monta
  steps:
  - download: current
    artifact: pacote
  - script: {read}
"
    ));
    assert_eq!(status, BuildStatus::Succeeded, "{log:?}");
    assert_eq!(said(&log, &["conteudo"]), ["conteudo"], "{log:?}");
}

/// Why the build of `pipeline` failed.
fn failure(pipeline: &str) -> String {
    let (ci, number) = built("azure-pipelines", pipeline, json!({}));
    let build = ci.build("loja", number).expect("build");
    assert_eq!(build.status, BuildStatus::Failed, "{:?}", build.reason);
    build.reason.unwrap_or_default()
}

#[test]
fn what_is_kept_is_not_copied_into_itself() {
    let why = failure(
        "\
steps:
- script: echo conteudo> $(Build.ArtifactStagingDirectory)/nome.txt
- publish: $(Build.ArtifactStagingDirectory)
  artifact: pacote
- publish: $(Pipeline.Workspace)/guardados
  artifact: tudo
",
    );
    assert!(why.contains("já está entre os artefatos guardados"), "{why}");
    let why = failure(
        "\
steps:
- script: echo conteudo> $(Build.ArtifactStagingDirectory)/nome.txt
- publish: $(Build.ArtifactStagingDirectory)
  artifact: guardados
- download: current
  artifact: guardados
",
    );
    assert!(why.contains("fica entre os artefatos guardados"), "{why}");
}

#[test]
fn a_step_runs_in_its_folder_with_its_variables() {
    let script = show("cor=", "COR");
    let here = if cfg!(windows) { "cd" } else { "pwd" };
    let (status, log) = run(&format!(
        "\
steps:
- script: mkdir loja
- script: {here}
  workingDirectory: loja
- script: {script}
  env:
    COR: azul
"
    ));
    assert_eq!(status, BuildStatus::Succeeded, "{log:?}");
    assert!(log.iter().any(|line| line.ends_with("loja") && line.len() > 10), "{log:?}");
    assert_eq!(said(&log, &["cor=azul"]), ["cor=azul"], "{log:?}");
}

#[test]
fn a_file_with_a_part_it_cannot_run_runs_nothing_and_says_every_line() {
    let ci = ci();
    let yaml = "\
steps:
- script: echo antes
- task: Nenhuma@1
- script: echo meio
- task: OutraNenhuma@2
";
    let saved = ci.save_job(JobSpec::new("loja", "azure-pipelines", yaml).every_request());
    let said = match saved {
        Err(refused) => refused.to_string(),
        Ok(_) => ci.request_build(BuildRequest::new("loja", "teste")).expect_err("refused").to_string(),
    };
    for part in ["linha 3", "Nenhuma@1", "linha 5", "OutraNenhuma@2"] {
        assert!(said.contains(part), "{part}: {said}");
    }
}

#[test]
fn a_parameter_changes_what_the_build_runs() {
    let ci = ci();
    let yaml = "\
parameters:
- name: completo
  type: boolean
  default: false
steps:
- script: echo sempre
- ${{ if eq(parameters.completo, true) }}:
  - script: echo completo
";
    let mut job = JobSpec::new("loja", "azure-pipelines", yaml).every_request();
    job.settings = json!({ "azure": { "imagens": { "*": "any" } } });
    ci.save_job(job).expect("saved");
    let log = |parameters: &[(&str, Value)]| {
        let mut request = BuildRequest::new("loja", "teste");
        for (name, value) in parameters {
            request = request.parameter(*name, value.clone());
        }
        let number = ci.request_build(request).expect("asked").number;
        ci.work_until_idle("e1").expect("runs");
        let log = ci.build_log("loja", number, 0).expect("log");
        let log: Vec<String> = log.into_iter().map(|l| l.text.trim().to_owned()).collect();
        said(&log, &["sempre", "completo"]).len()
    };
    assert_eq!(log(&[]), 1);
    assert_eq!(log(&[("completo", json!(true))]), 2);
}

/// `rpw aplicar` refuses what no build could run, and only that (#1267): what depends on the
/// repository, on the settings of this same file or on the branch is not known yet.
#[test]
fn a_job_is_applied_unless_no_build_of_it_could_run() {
    let scm = json!({ "scm": { "id": "git", "url": "u" } });
    let template = "steps:\n- template: passos.yml\n";
    let changes = applied(template, scm, None).expect("only the build reads the repository");
    assert_eq!(changes, ["loja: criado"]);
    let refused = applied(template, json!({}), None).expect_err("there is no repository to read");
    assert!(refused.starts_with("job loja: linha 2 do pipeline: "), "{refused}");

    let pool = "pool:\n  name: Oficina\nsteps:\n- script: echo a\n";
    let refused = applied(pool, json!({}), None).expect_err("no agent has this name");
    assert!(refused.contains("linha 2 do pipeline: ") && refused.contains("Oficina"), "{refused}");
    let images = json!({ "imagens": "Oficina=linux" });
    let changes = applied(pool, json!({}), Some(images)).expect("the same file says the agent");
    assert!(changes.contains(&"loja: criado".to_owned()), "{changes:?}");

    let main =
        "steps:\n- ${{ if eq(variables['Build.SourceBranch'], 'refs/heads/main') }}:\n  - script: echo a\n";
    let branches = json!({ "branches": { "id": "git", "url": "u" } });
    assert_eq!(applied(main, branches, None).expect("each branch reads it"), ["loja: criado"]);
}
