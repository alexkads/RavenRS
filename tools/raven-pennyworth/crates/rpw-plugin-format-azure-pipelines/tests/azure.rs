//! The `azure-pipelines.yml` read and converted: what it becomes, what it refuses and on which line
//! (#1250). Every file here is made up. The ones that run are in `rodando.rs`.
#![allow(clippy::expect_used, reason = "tests fail loudly")]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rpw_core::Ci;
use rpw_plugin_api::{CiPlugin, CliCommand, FormatContext, HttpRequest, PipelineFormat};
use rpw_plugin_format_azure_pipelines::{
    AzureCommand, AzurePipelinesFormat, AzurePipelinesPlugin, CONVERT_ROUTE, Conversion, Origin, Request,
    Settings, convert,
};
use rpw_plugin_format_toml::TomlFormatPlugin;
use serde_json::{Map, Value, json};

/// Converts `text` for a build of `branch`, with `azure` as the settings say and the other files of
/// the repository.
fn converted(text: &str, branch: &str, azure: Value, files: &[(&str, &str)]) -> Conversion {
    let files: BTreeMap<&str, &str> = files.iter().copied().collect();
    let read = |path: &str| Ok(files.get(path).map(|text| (*text).to_owned()));
    convert(
        text,
        &Request {
            file: "azure-pipelines.yml",
            files: Some(&read),
            origin: Origin { job: "loja/main".into(), branch: branch.into(), ..Origin::default() },
            parameters: &Map::new(),
            settings: Settings::read(Some(&azure), None).expect("settings"),
            running: true,
        },
    )
}

/// The parts of `text` that are not converted, as `linha: o quê`, with why.
fn refused(text: &str, azure: Value, files: &[(&str, &str)]) -> Vec<(usize, String, String)> {
    let conversion = converted(text, "main", azure, files);
    conversion.pending().map(|note| (note.line, note.what.clone(), note.why.clone())).collect()
}

/// The TOML of `text`, which has to be whole and read back.
fn whole(text: &str, azure: Value) -> String {
    let conversion = converted(text, "main", azure, &[]);
    let pending: Vec<String> = conversion.pending().map(ToString::to_string).collect();
    assert_eq!(pending, Vec::<String>::new(), "{}", conversion.toml);
    if let Err(errors) = conversion.pipeline("loja") {
        panic!("{errors:?}\n{}", conversion.toml);
    }
    conversion.toml
}

#[test]
fn what_a_build_of_the_branch_does_not_run_is_not_in_it() {
    let text = "\
stages:
- stage: Testar
  jobs:
  - job: unidade
    steps:
    - script: make testar
- stage: Publicar
  condition: and(succeeded(), eq(variables['Build.SourceBranch'], 'refs/heads/main'))
  jobs:
  - job: imagem
    steps:
    - script: make imagem
";
    let main = whole(text, json!({}));
    assert!(main.contains("make imagem"), "{main}");
    let other = converted(text, "feature/x", json!({}), &[]);
    assert!(other.complete() && !other.toml.contains("make imagem"), "{}", other.toml);
    assert!(other.toml.contains("make testar"), "{}", other.toml);
}

#[test]
fn every_job_is_a_stage_that_waits_for_the_last_ones_of_the_stage_before() {
    let toml = whole(
        "\
stages:
- stage: Build
  jobs:
  - job: api
    steps: [{ script: make api }]
  - job: site
    steps: [{ script: make site }]
  - job: junta
    dependsOn: [api, site]
    steps: [{ script: make junta }]
- stage: Teste
  jobs:
  - job: ponta
    steps: [{ script: make ponta }]
- stage: Lint
  dependsOn: []
  jobs:
  - job: clippy
    steps: [{ script: make lint }]
",
        json!({}),
    );
    let read: toml::Table = toml::from_str(&toml).expect("toml");
    let stages: BTreeMap<String, Vec<String>> = read["stages"]
        .as_array()
        .expect("stages")
        .iter()
        .enumerate()
        .map(|(at, stage)| {
            let name = |stage: &toml::Value| stage["name"].as_str().expect("name").to_owned();
            let above = at.checked_sub(1).map(|at| name(&read["stages"][at]));
            let needs = match stage.get("needs") {
                None => above.into_iter().collect(),
                Some(needs) => needs
                    .as_array()
                    .expect("list")
                    .iter()
                    .map(|n| n.as_str().expect("text").to_owned())
                    .collect(),
            };
            (name(stage), needs)
        })
        .collect();
    let needs = |name: &str| stages[name].iter().map(String::as_str).collect::<Vec<_>>();
    assert_eq!(needs("Build / api"), Vec::<&str>::new(), "{toml}");
    assert_eq!(needs("Build / site"), Vec::<&str>::new(), "{toml}");
    assert_eq!(needs("Build / junta"), ["Build / api", "Build / site"], "{toml}");
    assert_eq!(needs("Teste / ponta"), ["Build / junta"], "{toml}");
    assert_eq!(needs("Lint / clippy"), Vec::<&str>::new(), "{toml}");
}

#[test]
fn each_leg_of_a_matrix_is_a_stage_with_its_variables() {
    let toml = whole(
        "\
jobs:
- job: teste
  strategy:
    matrix:
      antigo: { versao: '8' }
      novo: { versao: '9' }
  steps:
  - script: echo $(versao)
- job: fim
  dependsOn: teste
  steps:
  - script: echo fim
",
        json!({}),
    );
    assert!(toml.contains("teste antigo") && toml.contains("teste novo"), "{toml}");
    let read: toml::Table = toml::from_str(&toml).expect("toml");
    assert_eq!(read["stages"][2]["needs"].as_array().expect("needs").len(), 2, "{toml}");
}

#[test]
fn a_part_with_no_counterpart_is_an_error_on_its_line() {
    let text = "\
trigger:
- main

variables:
  nome: loja

steps:
- checkout: self

- script: make
  displayName: Compilar

# Uma task que a casa não tem.
- task: PublicaNaLua@3
  inputs:
    foguete: grande

- script: echo fim

resources:
  repositories:
  - repository: modelos
    type: git
    name: outro/modelos
";
    let found = refused(text, json!({}), &[]);
    let lines: Vec<usize> = found.iter().map(|(line, ..)| *line).collect();
    assert_eq!(lines, [14, 20], "{found:?}");
    assert!(found[0].1.contains("PublicaNaLua@3"), "{found:?}");
    let errors = AzurePipelinesFormat::default().read("loja", text).expect_err("not whole");
    let lines: Vec<Option<usize>> = errors.iter().map(|error| error.line).collect();
    assert_eq!(lines, [Some(14), Some(20)], "{errors:?}");
}

#[test]
fn a_group_needs_its_map_in_the_settings_of_the_job() {
    let text = "\
variables:
- group: site
- name: nome
  value: loja
steps:
- script: ./envia.sh $(TOKEN)
";
    let found = refused(text, json!({}), &[]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, 2, "{found:?}");
    assert!(found[0].1.contains("site") || found[0].2.contains("site"), "{found:?}");
    let toml =
        whole(text, json!({ "grupos": { "site": { "TOKEN": "site-token", "AREA": { "valor": "teste" } } } }));
    assert!(toml.contains("site-token"), "the secret comes from the vault: {toml}");
    assert!(toml.contains("AREA = \"teste\""), "{toml}");
}

#[test]
fn yaml_that_is_not_yaml_says_the_line() {
    for text in
        ["steps:\n- script: 'a\n", "steps:\n  - script: a\n - script: b\n", "a: [1, 2\n", "\t- x: 1\n"]
    {
        let found = refused(text, json!({}), &[]);
        assert_eq!(found.len(), 1, "{text:?}: {found:?}");
        assert!(found[0].0 >= 1, "{text:?}: {found:?}");
    }
    for text in
        ["", "- a\n- b\n", "só texto", "steps:\n", "steps: []\n", "jobs:\n- nada: 1\n", "stages:\n- 1\n"]
    {
        assert!(!refused(text, json!({}), &[]).is_empty(), "{text:?}");
    }
}

#[test]
fn a_cycle_in_depends_on_is_an_error() {
    let text = "\
jobs:
- job: a
  dependsOn: b
  steps: [{ script: make a }]
- job: b
  dependsOn: a
  steps: [{ script: make b }]
";
    let found = refused(text, json!({}), &[]);
    assert!(found.iter().any(|(_, _, why)| why.contains("→")), "{found:?}");
}

#[test]
fn a_template_outside_the_repository_or_that_calls_itself_is_an_error_on_its_line() {
    let outside = refused("steps:\n- script: a\n- template: ../../segredo.yml\n", json!({}), &[]);
    assert_eq!(outside.iter().map(|(line, ..)| *line).collect::<Vec<_>>(), [3], "{outside:?}");
    let itself = [("passos.yml", "steps:\n- script: a\n- template: passos.yml\n")];
    let itself = refused("steps:\n- script: a\n- template: passos.yml\n", json!({}), &itself);
    assert_eq!(itself.len(), 1, "{itself:?}");
    let none = refused("steps:\n- template: nao-existe.yml\n", json!({}), &[]);
    assert_eq!(none.iter().map(|(line, ..)| *line).collect::<Vec<_>>(), [2], "{none:?}");
}

#[test]
fn an_image_is_built_and_what_would_be_sent_is_only_told() {
    let text = "\
steps:
- task: Docker@2
  displayName: Imagem
  inputs:
    command: buildAndPush
    containerRegistry: casa
    repository: loja/site
    Dockerfile: site/Dockerfile
    tags: |
      $(Build.BuildId)
      latest
";
    let registry = json!({ "casa": { "endereco": "registro.exemplo", "credencial": "registro" } });
    let toml = whole(text, json!({ "registros": registry }));
    assert!(toml.contains("docker/docker-build"), "{toml}");
    assert!(!toml.contains("push = true"), "{toml}");
    assert!(
        toml.contains("format-azure-pipelines/azure-publicaria")
            && toml.contains("registro.exemplo/loja/site"),
        "{toml}"
    );
    let toml = whole(text, json!({ "publicar": true, "registros": registry }));
    assert!(toml.contains("push = true") && !toml.contains("publicaria"), "{toml}");
}

#[test]
fn what_the_arguments_would_send_out_is_only_told() {
    let docker = "\
steps:
- task: Docker@2
  inputs:
    command: build
    repository: loja/site
    Dockerfile: Dockerfile
    arguments: --build-arg COR=azul --push
";
    let toml = whole(docker, json!({}));
    assert!(toml.contains("docker build com --push") && toml.contains("azure-publicaria"), "{toml}");
    assert!(toml.contains("\"COR=azul\"") && !toml.contains("\"--push\""), "{toml}");
    let toml = whole(docker, json!({ "publicar": true }));
    assert!(toml.contains("\"--push\"") && !toml.contains("publicaria"), "{toml}");

    let dotnet = "\
variables:
  acao: push
steps:
- task: DotNetCoreCLI@2
  displayName: Pacote
  inputs:
    command: custom
    custom: nuget
    arguments: $(acao) loja.nupkg
";
    let toml = whole(dotnet, json!({}));
    assert!(toml.contains("azure-publicaria") && !toml.contains("dotnet nuget"), "{toml}");
}

#[test]
fn the_arguments_are_split_with_the_variables_filled() {
    let dotnet = |value: &str, arguments: &str| {
        whole(
            &format!(
                "\
variables:
  opcoes: {value}
steps:
- task: DotNetCoreCLI@2
  inputs:
    command: build
    projects: loja.csproj
    arguments: {arguments}
"
            ),
            json!({}),
        )
    };
    let toml = dotnet("-c Release --no-restore", "$(opcoes)");
    assert!(toml.contains("-c Release --no-restore") && !toml.contains("$(opcoes)"), "{toml}");
    // A quote in the value cannot end the one of the script.
    let toml = dotnet("\"d'agua\"", "-p:Nome=$(opcoes)");
    assert!(toml.contains("RPW_ARG_1 = \"-p:Nome=$(opcoes)\""), "{toml}");
}

#[test]
fn a_file_that_grows_too_much_is_refused_once() {
    let one = |text: &str, part: &str| {
        let found = refused(text, json!({}), &[]);
        assert_eq!(found.len(), 1, "{part}: {} refused", found.len());
        assert!(found[0].2.contains(part), "{part}: {found:?}");
    };
    let mut doubled = "variables:\n  v0: x\n".to_owned();
    for at in 1..60 {
        doubled += &format!("  v{at}: $(v{0})$(v{0})\n", at - 1);
    }
    one(&format!("{doubled}steps:\n- script: echo\n  displayName: $(v59)\n"), "crescem demais");

    let items: Vec<String> = (0..100).map(|n| n.to_string()).collect();
    let items = format!("parameters:\n- name: itens\n  type: object\n  default: [{}]\n", items.join(", "));
    let each = "\
steps:
- ${{ each a in parameters.itens }}:
  - ${{ each b in parameters.itens }}:
    - ${{ each c in parameters.itens }}:
      - script: echo ${{ a }} ${{ b }} ${{ c }}
";
    one(&format!("{items}{each}"), "grande demais");
    let whole_list = "\
steps:
- ${{ each a in parameters.itens }}:
  - ${{ each b in parameters.itens }}:
    - script: echo ${{ a }} ${{ b }}
      env: ${{ parameters.itens }}
";
    one(&format!("{items}{whole_list}"), "grande demais");

    let legs: String = (0..301).map(|n| format!("      v{n}: {{ n: '{n}' }}\n")).collect();
    one(
        &format!("jobs:\n- job: a\n  strategy:\n    matrix:\n{legs}  steps:\n  - script: echo $(n)\n"),
        "300",
    );
    let jobs: String = (0..301).map(|n| format!("- job: j{n}\n  steps:\n  - script: echo {n}\n")).collect();
    one(&format!("jobs:\n{jobs}"), "300");
}

#[test]
fn the_artifact_with_no_name_takes_the_one_of_the_job_without_bars() {
    let toml = whole(
        "\
stages:
- stage: Build
  jobs:
  - job: api
    steps:
    - task: PublishPipelineArtifact@1
      inputs:
        targetPath: saida
- stage: Testar
  jobs:
  - job: site
    steps:
    - script: make site
",
        json!({}),
    );
    assert!(toml.contains("nome = \"Build - api\""), "{toml}");
}

#[test]
fn a_condition_of_the_template_reads_the_settings_and_the_numbers() {
    let text = "\
parameters:
- name: n
  type: number
  default: 10
- name: versao
  type: number
  default: 3.10
steps:
- script: echo sempre ${{ parameters.versao }}
- ${{ if gt(parameters.n, 9) }}:
  - script: echo maior
- ${{ if eq(variables['ligado'], 'sim') }}:
  - script: echo ligado
";
    let toml = whole(text, json!({ "variaveis": { "ligado": { "valor": "sim" } } }));
    for part in ["echo maior", "echo ligado", "echo sempre 3.10"] {
        assert!(toml.contains(part), "{part}: {toml}");
    }
    assert!(!whole(text, json!({})).contains("echo ligado"));

    let wrong = "\
steps:
- ${{ if eq(1, 1) }}:
  - script: echo um
- ${{ else if eq(1, 2) }}:
  - script: echo dois
";
    let found = refused(wrong, json!({}), &[]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].0 == 4 && found[0].2.contains("elseif"), "{found:?}");
}

#[test]
fn a_parameter_is_asked_of_who_starts_the_build() {
    let toml = whole(
        "\
parameters:
- name: ambiente
  displayName: Onde
  type: string
  default: teste
  values: [teste, producao]
- name: completo
  type: boolean
  default: false
steps:
- script: make ${{ parameters.ambiente }}
- ${{ if eq(parameters.completo, true) }}:
  - script: make completo
",
        json!({}),
    );
    let read: toml::Table = toml::from_str(&toml).expect("toml");
    let parameters = read["parameters"].as_array().expect("parameters");
    assert_eq!(parameters[0]["name"].as_str(), Some("ambiente"));
    assert_eq!(parameters[0]["type"].as_str(), Some("choice"));
    assert_eq!(parameters[1]["type"].as_str(), Some("bool"));
    assert!(toml.contains("make teste") && !toml.contains("make completo"), "{toml}");
}

#[test]
fn the_settings_of_the_job_say_the_label_of_the_agent_and_only_one() {
    let text = "pool: { vmImage: ubuntu-latest }\nsteps:\n- script: make\n";
    assert!(whole(text, json!({})).contains("label = \"linux\""));
    assert!(!whole(text, json!({ "imagens": { "ubuntu-*": "any" } })).contains("label ="));
    let two = "\
jobs:
- job: a
  pool: { vmImage: ubuntu-latest }
  steps: [{ script: make }]
- job: b
  pool: { vmImage: macos-latest }
  steps: [{ script: make }]
";
    let found = refused(two, json!({}), &[]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].2.contains("macos") && found[0].2.contains("linux"), "{found:?}");
}

#[test]
fn the_settings_are_read_with_what_is_wrong_said() {
    for wrong in [json!({ "publica": true }), json!({ "publicar": "sim" }), json!([]), json!({ "grupos": 1 })]
    {
        let settings = json!({ "azure": wrong });
        let cx = FormatContext {
            job: "loja",
            settings: &settings,
            parameters: &Map::new(),
            file: "azure-pipelines.yml",
            files: None,
        };
        let errors =
            AzurePipelinesFormat::default().read_in(&cx, "steps:\n- script: a\n").expect_err("wrong");
        assert!(errors[0].message.contains("azure"), "{errors:?}");
    }
}

#[test]
fn the_route_converts_with_the_files_it_is_given() {
    let ask = |body: &Value| {
        let plugin = AzurePipelinesPlugin::new();
        let route = plugin.routes().into_iter().find(|route| route.path == CONVERT_ROUTE).expect("the route");
        let answer = (route.handler)(&HttpRequest {
            method: "POST".into(),
            path: CONVERT_ROUTE.into(),
            body: body.to_string().into_bytes(),
            ..HttpRequest::default()
        });
        (answer.status, serde_json::from_slice::<Value>(&answer.body).expect("json"))
    };
    let (status, body) = ask(&json!({
        "text": "steps:\n- template: ci/passos.yml\n- task: Nenhuma@1\n",
        "files": { "ci/passos.yml": "steps:\n- script: make\n" },
        "branch": "main",
    }));
    assert_eq!(status, 200, "{body}");
    assert!(body["toml"].as_str().expect("toml").contains("make"), "{body}");
    assert_eq!(body["complete"], false, "{body}");
    assert!(body["notes"].as_array().expect("notes").iter().any(|n| n["line"] == 3), "{body}");
    assert_eq!(ask(&json!({})).0, 400);
    assert_eq!(ask(&json!({ "text": "a", "settings": { "x": 1 } })).0, 400);
}

/// A folder that goes away with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("rpw-azure-{}-{name}", std::process::id()));
        drop(std::fs::remove_dir_all(&path));
        std::fs::create_dir_all(path.join(".git")).expect("folder");
        Self(path)
    }

    fn write(&self, name: &str, text: &str) -> String {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        std::fs::write(&path, text).expect("written");
        path.to_string_lossy().into_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

fn command(args: &[&str]) -> (i32, String) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let mut out = Vec::new();
    let code = AzureCommand.run(&args, &mut out).expect("ran");
    (code, String::from_utf8(out).expect("text"))
}

#[test]
fn the_command_checks_and_converts_a_file_of_this_machine() {
    let folder = Folder::new("comando");
    let file = folder.write("ci/azure-pipelines.yml", "steps:\n- template: passos.yml\n");
    folder.write("ci/passos.yml", "steps:\n- script: make loja\n");
    let (code, said) = command(&["conferir", &file]);
    assert_eq!(code, 0, "{said}");
    let (code, said) = command(&["converter", &file]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("make loja"), "{said}");

    let output = folder.write(".rpw.toml", "# meu\n");
    let (code, said) = command(&["converter", &file, "--saida", &output]);
    assert_eq!(code, 1, "{said}");
    assert_eq!(std::fs::read_to_string(&output).expect("read"), "# meu\n", "kept");
    let (code, said) = command(&["converter", &file, "--saida", &output, "--substituir"]);
    assert_eq!(code, 0, "{said}");
    assert!(std::fs::read_to_string(&output).expect("read").contains("make loja"));

    let grouped = folder.write("grupo.yml", "variables:\n- group: site\nsteps:\n- script: echo $(AREA)\n");
    assert_eq!(command(&["conferir", &grouped]).0, 1);
    let settings = folder.write("ajustes.toml", "grupos.site = { AREA = { valor = \"teste\" } }\n");
    let (code, said) = command(&["conferir", &grouped, "--ajustes", &settings]);
    assert_eq!(code, 0, "{said}");
}

#[test]
fn the_command_asked_wrong_exits_with_2() {
    for args in [
        &[][..],
        &["outro"],
        &["converter"],
        &["conferir"],
        &["converter", "a.yml", "--saida"],
        &["converter", "a.yml", "--nada"],
        &["conferir", "a.yml", "--saida", "b.toml"],
    ] {
        let (code, said) = command(args);
        assert_eq!(code, 2, "{args:?}: {said}");
        assert!(said.contains("uso: rpw azure"), "{said}");
    }
}

#[test]
fn without_format_toml_the_plugin_stays_out_and_says_why() {
    let ci = Ci::in_memory().expect("a core");
    ci.add_plugin(Arc::new(TomlFormatPlugin));
    ci.add_plugin(Arc::new(AzurePipelinesPlugin::new()));
    ci.apply_plugins().expect("applied");
    let state = || {
        let plugins = ci.registry().list().expect("the plugins");
        plugins.into_iter().find(|p| p.name == "format-azure-pipelines").expect("listed").state.words()
    };
    assert_eq!(state(), "ligado");
    ci.registry().disable("format-toml").expect("off");
    assert!(state().contains("recusado") && state().contains("format-toml"), "{}", state());
}
