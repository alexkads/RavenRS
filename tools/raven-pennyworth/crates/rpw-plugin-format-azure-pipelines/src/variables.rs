//! What Azure gives a pipeline and a server does not have by itself: the predefined variables, the
//! variable groups, the service connections and the images of the hosted agents.
//!
//! The ones with an answer here get it ([`predefined`]); the others come from the settings of the
//! job, under `azure` ([`Settings`]), and a pipeline that uses one nobody gave is not converted.

use std::collections::BTreeMap;

use rpw_plugin_api::{Reference, variable_name};
use serde_json::Value as Json;

/// The folder, in the folder of the build, that takes the place of what Azure keeps beside it.
pub const AZURE: &str = ".azure";

/// Where the value of a variable of a group comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A credential of the vault: `nome` or `nome:campo`.
    Credential(String),
    /// The text itself.
    Text(String),
}

/// A service connection of Docker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registry {
    /// The address that goes before the name of the image.
    pub address: String,
    /// Who enters it, in the vault.
    pub credential: Option<String>,
}

/// What the settings of a job say under `azure`, with what the plugin says for every job.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// Whether the build publishes. Only who saves the job says it, never the file.
    pub publish: bool,
    /// The variable groups, by name, each with its variables.
    pub groups: BTreeMap<String, BTreeMap<String, Source>>,
    /// Variables of Azure that have no value here, and secret ones the pipeline has outside the
    /// file.
    pub variables: BTreeMap<String, Source>,
    /// The service connections of Docker, by name.
    pub registries: BTreeMap<String, Registry>,
    /// The label of the agent of each image or pool, the first that matches.
    pub images: Vec<(String, String)>,
}

/// The labels when the settings say none: `any` is whatever agent.
const IMAGES: &[(&str, &str)] = &[("ubuntu-*", "linux"), ("macos-*", "macos"), ("windows-*", "windows")];

impl Settings {
    /// Reads `azure` of the settings of the job and `imagens` of the plugin's. What is wrong comes
    /// in words.
    pub fn read(job: Option<&Json>, plugin: Option<&Json>) -> Result<Self, String> {
        let mut out = Self::default();
        let empty = serde_json::Map::new();
        let given = match job {
            None | Some(Json::Null) => &empty,
            Some(Json::Object(given)) => given,
            Some(_) => return Err("azure, nos ajustes do job, tem de ser uma tabela".to_owned()),
        };
        for (key, value) in given {
            let wrong = || format!("azure.{key}, nos ajustes do job, não está no formato do guia");
            match key.as_str() {
                "publicar" => out.publish = value.as_bool().ok_or_else(wrong)?,
                "grupos" => {
                    for (name, variables) in value.as_object().ok_or_else(wrong)? {
                        out.groups.insert(name.clone(), sources(variables).ok_or_else(wrong)?);
                    }
                }
                "variaveis" => out.variables = sources(value).ok_or_else(wrong)?,
                "registros" => {
                    for (name, registry) in value.as_object().ok_or_else(wrong)? {
                        let text = |field: &str| registry[field].as_str().map(str::to_owned);
                        let address = text("endereco").ok_or_else(wrong)?;
                        let address = address.trim_start_matches("https://").trim_end_matches('/').to_owned();
                        out.registries
                            .insert(name.clone(), Registry { address, credential: text("credencial") });
                    }
                }
                "imagens" => out.images = labels(value).ok_or_else(wrong)?,
                _ => return Err(format!("azure.{key}, nos ajustes do job, não é uma chave que eu conheça")),
            }
        }
        if let Some(images) = plugin {
            out.images
                .extend(labels(images).ok_or(
                    "imagens, nos ajustes do plugin, é um texto como ubuntu-*=linux, macos-*=macos",
                )?);
        }
        out.images.extend(IMAGES.iter().map(|(image, label)| ((*image).to_owned(), (*label).to_owned())));
        Ok(out)
    }

    /// The label of the agent of the image or the pool `name`; `None` when nothing says it.
    pub fn label(&self, name: &str) -> Option<&str> {
        let name = name.to_lowercase();
        let matches = |pattern: &str| match pattern.to_lowercase().strip_suffix('*') {
            Some(start) => name.starts_with(start),
            None => pattern.eq_ignore_ascii_case(&name),
        };
        self.images.iter().find(|(pattern, _)| matches(pattern)).map(|(_, label)| label.as_str())
    }
}

/// `{"VAR": "credencial"}` or `{"VAR": {"valor": "texto"}}`.
fn sources(value: &Json) -> Option<BTreeMap<String, Source>> {
    let read = |value: &Json| match value {
        Json::String(credential) => Some(Source::Credential(credential.clone())),
        Json::Object(_) => value["valor"].as_str().map(|text| Source::Text(text.to_owned())),
        _ => None,
    };
    value.as_object()?.iter().map(|(name, value)| Some((name.clone(), read(value)?))).collect()
}

/// `{"ubuntu-*": "linux"}`, or the same in a text, as the settings of a plugin are written:
/// `ubuntu-*=linux, macos-*=macos`.
fn labels(value: &Json) -> Option<Vec<(String, String)>> {
    if let Some(text) = value.as_str() {
        let pairs = text.split([',', ';', '\n']).map(str::trim).filter(|pair| !pair.is_empty());
        return pairs
            .map(|pair| {
                pair.split_once('=').map(|(image, label)| (image.trim().to_owned(), label.trim().to_owned()))
            })
            .collect();
    }
    value
        .as_object()?
        .iter()
        .map(|(image, label)| Some((image.clone(), label.as_str()?.to_owned())))
        .collect()
}

/// What is being built.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origin {
    /// The job.
    pub job: String,
    /// The branch; of a pull request, the one it goes into.
    pub branch: String,
    /// The number of the pull request, when it is one.
    pub pull: Option<u64>,
    /// The address of the repository.
    pub url: Option<String>,
}

impl Origin {
    /// What the job `job` builds, as its settings say, or else the last part of its name.
    pub fn of(job: &str, settings: &Json) -> Self {
        let scm = &settings["scm"];
        let url = scm["url"].as_str().map(str::to_owned);
        let name = job.rsplit('/').next().unwrap_or(job).to_owned();
        let reference = serde_json::from_value::<Reference>(scm["reference"].clone()).ok();
        let (branch, pull) = match reference {
            Some(Reference::Branch(branch)) => (branch, None),
            Some(Reference::PullRequest { number, target }) => (target, Some(number)),
            _ => match name.strip_prefix("PR-").and_then(|number| number.parse().ok()) {
                Some(number) => (String::new(), Some(number)),
                None => (name, None),
            },
        };
        Self { job: job.to_owned(), branch, pull, url }
    }

    /// `Build.SourceBranch`.
    pub fn source_branch(&self) -> String {
        match self.pull {
            Some(number) => format!("refs/pull/{number}/merge"),
            None => format!("refs/heads/{}", self.branch),
        }
    }
}

/// A variable Azure gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Predefined {
    /// Its name.
    pub name: &'static str,
    /// Its value here, which may name the variables of the build.
    pub value: String,
    /// Whether the value is known before anything runs, so an expression may use it.
    pub early: bool,
}

/// The variables of Azure that have an answer here, for a build of `origin` in an agent with
/// `label`.
pub fn predefined(origin: &Origin, label: Option<&str>) -> Vec<Predefined> {
    let source = origin.source_branch();
    let source_name = source.rsplit('/').next().unwrap_or_default().to_owned();
    let reason = if origin.pull.is_some() { "PullRequest" } else { "IndividualCI" };
    let inside = |folder: &str| format!("$(WORKSPACE)/{AZURE}{folder}");
    let mut early = vec![
        ("Build.SourceBranch", source),
        ("Build.SourceBranchName", source_name),
        ("Build.Reason", reason.to_owned()),
        ("Build.DefinitionName", origin.job.clone()),
        ("System.HostType", "build".to_owned()),
        ("System.JobAttempt", "1".to_owned()),
        ("System.StageAttempt", "1".to_owned()),
        ("TF_BUILD", "True".to_owned()),
    ];
    if let Some(number) = origin.pull {
        early.push(("System.PullRequest.PullRequestId", number.to_string()));
        early.push(("System.PullRequest.PullRequestNumber", number.to_string()));
        if !origin.branch.is_empty() {
            early.push(("System.PullRequest.TargetBranch", format!("refs/heads/{}", origin.branch)));
            early.push(("System.PullRequest.TargetBranchName", origin.branch.clone()));
        }
    }
    let repository = origin.url.as_deref().map(|url| url.trim_end_matches('/').trim_end_matches(".git"));
    if let Some(name) =
        repository.and_then(|url| url.rsplit(['/', ':']).next()).filter(|name| !name.is_empty())
    {
        early.push(("Build.Repository.Name", name.to_owned()));
    }
    let system = match label {
        Some("linux") => Some("Linux"),
        Some("macos") => Some("Darwin"),
        Some("windows") => Some("Windows_NT"),
        _ => None,
    };
    early.extend(system.map(|system| ("Agent.OS", system.to_owned())));
    let late = [
        ("Build.BuildId", "$(BUILD_NUMBER)".to_owned()),
        ("Build.BuildNumber", "$(BUILD_NUMBER)".to_owned()),
        ("Build.SourceVersion", "$(GIT_COMMIT)".to_owned()),
        ("Build.SourcesDirectory", "$(WORKSPACE)".to_owned()),
        ("Build.Repository.LocalPath", "$(WORKSPACE)".to_owned()),
        ("System.DefaultWorkingDirectory", "$(WORKSPACE)".to_owned()),
        ("Build.ArtifactStagingDirectory", inside("/a")),
        ("Build.StagingDirectory", inside("/a")),
        ("System.ArtifactsDirectory", inside("/a")),
        ("Build.BinariesDirectory", inside("/b")),
        ("Common.TestResultsDirectory", inside("/TestResults")),
        ("Agent.TempDirectory", inside("/tmp")),
        ("Pipeline.Workspace", inside("")),
        ("Agent.BuildDirectory", inside("")),
    ];
    early
        .into_iter()
        .map(|(name, value)| Predefined { name, value, early: true })
        .chain(late.into_iter().map(|(name, value)| Predefined { name, value, early: false }))
        .collect()
}

/// Whether the name is of a variable only Azure gives.
pub fn is_azure(name: &str) -> bool {
    let name = name.to_lowercase();
    const STARTS: &[&str] =
        &["build.", "system.", "agent.", "pipeline.", "environment.", "strategy.", "checks.", "common."];
    name != "system.debug" && STARTS.iter().any(|start| name.starts_with(start))
}

/// The variables of Azure as a program sees them, the ones in no [`predefined`] included.
const IN_ENVIRONMENT: &[&str] = &[
    "AGENT_BUILDDIRECTORY",
    "AGENT_CONTAINERMAPPING",
    "AGENT_HOMEDIRECTORY",
    "AGENT_ID",
    "AGENT_JOBNAME",
    "AGENT_JOBSTATUS",
    "AGENT_MACHINENAME",
    "AGENT_NAME",
    "AGENT_OS",
    "AGENT_OSARCHITECTURE",
    "AGENT_TEMPDIRECTORY",
    "AGENT_TOOLSDIRECTORY",
    "AGENT_WORKFOLDER",
    "BUILD_ARTIFACTSTAGINGDIRECTORY",
    "BUILD_BINARIESDIRECTORY",
    "BUILD_BUILDID",
    "BUILD_BUILDNUMBER",
    "BUILD_BUILDURI",
    "BUILD_CONTAINERID",
    "BUILD_DEFINITIONNAME",
    "BUILD_DEFINITIONVERSION",
    "BUILD_QUEUEDBY",
    "BUILD_QUEUEDBYID",
    "BUILD_REASON",
    "BUILD_REPOSITORY_CLEAN",
    "BUILD_REPOSITORY_GIT_SUBMODULECHECKOUT",
    "BUILD_REPOSITORY_ID",
    "BUILD_REPOSITORY_LOCALPATH",
    "BUILD_REPOSITORY_NAME",
    "BUILD_REPOSITORY_PROVIDER",
    "BUILD_REPOSITORY_URI",
    "BUILD_REQUESTEDFOR",
    "BUILD_REQUESTEDFOREMAIL",
    "BUILD_REQUESTEDFORID",
    "BUILD_SOURCEBRANCH",
    "BUILD_SOURCEBRANCHNAME",
    "BUILD_SOURCESDIRECTORY",
    "BUILD_SOURCEVERSION",
    "BUILD_SOURCEVERSIONAUTHOR",
    "BUILD_SOURCEVERSIONMESSAGE",
    "BUILD_STAGINGDIRECTORY",
    "COMMON_TESTRESULTSDIRECTORY",
    "ENVIRONMENT_ID",
    "ENVIRONMENT_NAME",
    "ENVIRONMENT_RESOURCEID",
    "ENVIRONMENT_RESOURCENAME",
    "PIPELINE_WORKSPACE",
    "STRATEGY_CYCLENAME",
    "STRATEGY_NAME",
    "SYSTEM_ACCESSTOKEN",
    "SYSTEM_COLLECTIONID",
    "SYSTEM_COLLECTIONURI",
    "SYSTEM_DEFAULTWORKINGDIRECTORY",
    "SYSTEM_DEFINITIONID",
    "SYSTEM_HOSTTYPE",
    "SYSTEM_JOBATTEMPT",
    "SYSTEM_JOBDISPLAYNAME",
    "SYSTEM_JOBID",
    "SYSTEM_JOBNAME",
    "SYSTEM_OIDCREQUESTURI",
    "SYSTEM_PHASEATTEMPT",
    "SYSTEM_PHASEDISPLAYNAME",
    "SYSTEM_PHASENAME",
    "SYSTEM_PLANID",
    "SYSTEM_PULLREQUEST_ISFORK",
    "SYSTEM_PULLREQUEST_PULLREQUESTID",
    "SYSTEM_PULLREQUEST_PULLREQUESTNUMBER",
    "SYSTEM_PULLREQUEST_SOURCEBRANCH",
    "SYSTEM_PULLREQUEST_SOURCECOMMITID",
    "SYSTEM_PULLREQUEST_SOURCEREPOSITORYURI",
    "SYSTEM_PULLREQUEST_TARGETBRANCH",
    "SYSTEM_PULLREQUEST_TARGETBRANCHNAME",
    "SYSTEM_STAGEATTEMPT",
    "SYSTEM_STAGEDISPLAYNAME",
    "SYSTEM_STAGENAME",
    "SYSTEM_TEAMFOUNDATIONCOLLECTIONURI",
    "SYSTEM_TEAMPROJECT",
    "SYSTEM_TEAMPROJECTID",
    "SYSTEM_TIMELINEID",
];

/// Variables the server writes in every build: a pipeline may not have one with the name.
pub const OF_THE_BUILD: &[&str] = &["JOB_NAME", "BUILD_NUMBER", "BRANCH_NAME", "WORKSPACE", "GIT_COMMIT"];

/// The names in each `$(NOME)` of `text`.
pub fn macros(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for (at, _) in text.match_indices("$(") {
        let inner = &text[at + 2..];
        let end = inner
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '-')))
            .unwrap_or(inner.len());
        if end > 0 && inner[end..].starts_with(')') {
            out.push(&inner[..end]);
        }
    }
    out
}

/// The variables a script reads from the environment, as the environment has them: `$NOME`,
/// `${NOME}`, `$env:nome`, `%nome%`.
pub fn reads(script: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (at, sign) in script.match_indices(['$', '%']) {
        let rest = &script[at + 1..];
        let rest = if sign == "$" { rest.strip_prefix('{').unwrap_or(rest) } else { rest };
        // Only a shell of Unix tells `$nome` from `$NOME`.
        let env = sign == "$" && rest.get(..4).is_some_and(|start| start.eq_ignore_ascii_case("env:"));
        let rest = if env { &rest[4..] } else { rest };
        let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
        let name = &rest[..end];
        if name.is_empty() || (sign == "%" && !rest[end..].starts_with('%')) {
            continue;
        }
        let known = variable_name(name);
        if (env || sign == "%" || known == name) && !out.contains(&known) {
            out.push(known);
        }
    }
    out
}

/// Whether Azure gives every program the variable `name` of the environment.
pub fn is_in_environment(name: &str) -> bool {
    IN_ENVIRONMENT.contains(&name)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn what_is_built_comes_from_the_settings_or_the_name() {
        let of = |job: &str, settings: Json| Origin::of(job, &settings);
        let branch = of("loja/x", json!({ "scm": { "reference": { "branch": "feature/x" } } }));
        assert_eq!((branch.source_branch().as_str(), branch.pull), ("refs/heads/feature/x", None));
        let pull = of(
            "loja/PR-7",
            json!({ "scm": { "reference": { "pull_request": { "number": 7, "target": "main" } } } }),
        );
        assert_eq!((pull.source_branch().as_str(), pull.branch.as_str()), ("refs/pull/7/merge", "main"));
        assert_eq!(of("loja/main", Json::Null).source_branch(), "refs/heads/main");
        assert_eq!(of("loja/PR-9", Json::Null).pull, Some(9));

        let given = predefined(&branch, Some("linux"));
        let value =
            |name: &str| given.iter().find(|known| known.name == name).map(|known| known.value.as_str());
        assert_eq!(value("Build.SourceBranchName"), Some("x"));
        assert_eq!(value("Agent.OS"), Some("Linux"));
        assert_eq!(value("Build.ArtifactStagingDirectory"), Some("$(WORKSPACE)/.azure/a"));
    }

    #[test]
    fn the_settings_are_read_and_a_wrong_one_is_said() {
        let settings = Settings::read(
            Some(&json!({
                "publicar": true,
                "grupos": { "loja": { "SENHA": "loja-senha", "ONDE": { "valor": "aqui" } } },
                "registros": { "acr": { "endereco": "https://exemplo.azurecr.io/", "credencial": "acr" } },
                "imagens": { "ubuntu-*": "any" },
            })),
            Some(&json!({ "Casa": "oficina", "ubuntu-*": "linux" })),
        )
        .expect("the settings are read");
        assert!(settings.publish);
        assert_eq!(settings.groups["loja"]["SENHA"], Source::Credential("loja-senha".into()));
        assert_eq!(settings.groups["loja"]["ONDE"], Source::Text("aqui".into()));
        assert_eq!(settings.registries["acr"].address, "exemplo.azurecr.io");
        assert_eq!(settings.label("Ubuntu-Latest"), Some("any"));
        assert_eq!(settings.label("casa"), Some("oficina"));
        assert_eq!(settings.label("windows-2022"), Some("windows"));
        assert_eq!(settings.label("outra"), None);

        for wrong in [
            json!({ "publica": true }),
            json!({ "publicar": "sim" }),
            json!({ "grupos": { "a": 1 } }),
            json!([]),
        ] {
            assert!(Settings::read(Some(&wrong), None).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_variables_of_a_text_are_found() {
        assert_eq!(macros("a $(Build.BuildId) $(pwd) $(date +%s) $(x"), ["Build.BuildId", "pwd"]);
        assert_eq!(
            reads(
                "$BUILD_BUILDID ${Build_Reason} $env:Agent_OS %system_jobid% $(X) 10% BUILD_URI ${TAG}-$TAG"
            ),
            ["BUILD_BUILDID", "AGENT_OS", "SYSTEM_JOBID", "TAG"]
        );
        assert!(is_in_environment("BUILD_REASON") && !is_in_environment("TAG"));
        assert!(is_azure("Build.Nada") && is_azure("system.accessToken"));
        assert!(!is_azure("onde") && !is_azure("System.Debug"));
    }
}
