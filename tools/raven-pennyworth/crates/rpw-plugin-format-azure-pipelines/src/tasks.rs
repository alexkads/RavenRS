//! What each task of Azure is here.
//!
//! A task that is a command in disguise becomes the command; one that publishes becomes the step
//! that says what would go out, unless the job publishes; any other is not converted, with its line.

use rpw_plugin_format_toml::convert::{Step, quoted};
use serde_json::{Map, Value as Json, json};

use crate::job::{Job, Task};
use crate::names::Known;
use crate::steps::{ARTIFACTS, BRING, KEEP, NOT_IN_A_NAME, WOULD_PUBLISH};
use crate::variables::macros;
use crate::yaml::At;

/// Tasks that send something out, as they start.
const PUBLISHERS: &[&str] = &[
    "AppCenterDistribute@",
    "AppStoreRelease@",
    "AzureAppServiceManage@",
    "AzureAppServiceSettings@",
    "AzureCLI@",
    "AzureCloudPowerShellDeployment@",
    "AzureContainerApps@",
    "AzureFileCopy@",
    "AzureFunctionApp@",
    "AzureFunctionAppContainer@",
    "AzureKeyVault@",
    "AzureMysqlDeployment@",
    "AzurePowerShell@",
    "AzureResourceManagerTemplateDeployment@",
    "AzureRmWebAppDeployment@",
    "AzureStaticWebApp@",
    "AzureWebApp@",
    "AzureWebAppContainer@",
    "CopyFilesOverSSH@",
    "FtpUpload@",
    "GitHubRelease@",
    "GooglePlayRelease@",
    "HelmDeploy@",
    "IISWebAppDeploymentOnMachineGroup@",
    "Kubernetes@",
    "KubernetesManifest@",
    "PublishSymbols@",
    "SSH@",
    "SqlAzureDacpacDeployment@",
    "TwineAuthenticate@",
    "UniversalPackages@",
    "WindowsMachineFileCopy@",
];

/// The parameters of a step.
fn with(fields: &[(&str, Json)]) -> Map<String, Json> {
    fields.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect()
}

/// The step that says `what` would be published.
pub fn would_publish(what: &str) -> Step {
    Step::uses(WOULD_PUBLISH, with(&[("o_que", json!(what))]))
}

/// The lines of `text` that say something.
fn lines(text: &str) -> Vec<&str> {
    text.lines().map(str::trim).filter(|line| !line.is_empty()).collect()
}

/// The words of `text`, as a command line splits them.
fn words(text: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut word: Option<String> = None;
    let mut open: Option<char> = None;
    for c in text.chars() {
        match open {
            Some(quote) if c == quote => open = None,
            None if c == '"' || c == '\'' => {
                open = Some(c);
                word.get_or_insert_default();
            }
            None if c.is_whitespace() => out.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    if open.is_some() {
        return Err(format!("há uma aspa sem par em {}", crate::short(text)));
    }
    out.extend(word);
    Ok(out)
}

/// The options of `docker build` that send nothing out, and whether each takes a value.
const LOCAL_BUILD_OPTIONS: &[(&str, bool)] = &[
    ("--add-host", true),
    ("--annotation", true),
    ("--attest", true),
    ("--build-arg", true),
    ("--build-context", true),
    ("--cache-from", true),
    ("--cgroup-parent", true),
    ("--cpu-period", true),
    ("--cpu-quota", true),
    ("--cpu-shares", true),
    ("--cpuset-cpus", true),
    ("--cpuset-mems", true),
    ("--file", true),
    ("-f", true),
    ("--iidfile", true),
    ("--isolation", true),
    ("--label", true),
    ("--memory", true),
    ("-m", true),
    ("--memory-swap", true),
    ("--metadata-file", true),
    ("--network", true),
    ("--no-cache-filter", true),
    ("--platform", true),
    ("--progress", true),
    ("--secret", true),
    ("--security-opt", true),
    ("--shm-size", true),
    ("--ssh", true),
    ("--tag", true),
    ("-t", true),
    ("--target", true),
    ("--ulimit", true),
    ("--compress", false),
    ("--disable-content-trust", false),
    ("--force-rm", false),
    ("--load", false),
    ("--no-cache", false),
    ("--pull", false),
    ("--quiet", false),
    ("-q", false),
    ("--rm", false),
    ("--squash", false),
];

/// Whether `--output` or `--cache-to` (`name`) with `value` keeps everything in the machine.
fn stays(name: &str, value: &str) -> bool {
    let fields: Vec<(String, String)> = value
        .split(',')
        .filter_map(|field| field.split_once('='))
        .map(|(name, value)| (name.trim().to_lowercase(), value.trim().to_lowercase()))
        .collect();
    let has = |wanted: &str| fields.iter().any(|(name, _)| name == wanted);
    let kinds: Vec<&str> =
        fields.iter().filter(|(name, _)| name == "type").map(|(_, kind)| kind.as_str()).collect();
    match kinds[..] {
        // A folder.
        [] => name != "--cache-to" && fields.is_empty(),
        [kind] if name == "--cache-to" => matches!(kind, "inline" | "local"),
        [kind] => {
            matches!(kind, "local" | "tar" | "docker" | "oci" | "cacheonly")
                && !has("push")
                && !has("registry")
        }
        _ => false,
    }
}

/// The `words` of a `docker build` that keep the image here, and the ones that would send it out.
/// `fill` puts in a word the values known now, which the options are read with.
fn without_sending(
    words: Vec<String>,
    fill: &dyn Fn(&str) -> String,
) -> Result<(Vec<String>, Vec<String>), String> {
    let refused = |what: &str| {
        format!("com publicar desligado, {what} não é lido em arguments: pode mandar a imagem para fora")
    };
    let (mut here, mut sent) = (Vec::new(), Vec::new());
    let mut rest = words.into_iter();
    while let Some(word) = rest.next() {
        let read = fill(&word);
        if !read.starts_with('-') {
            if read.contains("$(") {
                return Err(refused(&word));
            }
            here.push(word);
            continue;
        }
        let short = !read.starts_with("--");
        let (name, attached) = match read.char_indices().nth(2) {
            // `-tname`
            Some((at, _)) if short => {
                let value = &read[at..];
                (&read[..at], Some(value.strip_prefix('=').unwrap_or(value)))
            }
            _ => read.split_once('=').map_or((read.as_str(), None), |(name, value)| (name, Some(value))),
        };
        if name == "--push" {
            if attached.is_none_or(|value| !value.eq_ignore_ascii_case("false")) {
                sent.push(read.clone());
            }
            continue;
        }
        let mut next = || {
            let value = rest.next().filter(|value| !fill(value).starts_with('-'));
            value.ok_or_else(|| format!("{name} está sem o valor em arguments: diga {name}=valor"))
        };
        if matches!(name, "--output" | "-o" | "--cache-to") {
            let value = match attached {
                Some(value) => value.to_owned(),
                None => fill(&next()?),
            };
            if value.contains('"') || macros(&value).iter().any(|name| *name != "WORKSPACE") {
                return Err(refused(&read));
            }
            let option = format!("{}={value}", if name == "-o" { "--output" } else { name });
            if stays(name, &value) {
                here.push(option)
            } else {
                sent.push(option)
            }
            continue;
        }
        let takes = LOCAL_BUILD_OPTIONS
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, takes)| *takes)
            .or_else(|| (attached.is_some() && matches!(name, "--provenance" | "--sbom")).then_some(false))
            .filter(|takes| *takes || !short || attached.is_none())
            .ok_or_else(|| refused(name))?;
        // As written when the option is, so the value is the one of the build that runs.
        here.push(if word.starts_with(name) { word.clone() } else { read.clone() });
        if takes && attached.is_none() {
            here.push(next()?);
        }
    }
    Ok((here, sent))
}

/// Whether `dotnet words` sends something out, or changes a database.
fn dotnet_sends(words: &[String]) -> Result<bool, String> {
    let words: Vec<String> = words.iter().map(|word| word.to_lowercase()).collect();
    if words.first().is_some_and(|word| word.contains("$(")) {
        return Err("com publicar desligado, o comando do dotnet tem de estar no arquivo".to_owned());
    }
    let commands: Vec<&str> =
        words.iter().map(String::as_str).filter(|word| !word.starts_with('-')).collect();
    let acts = |word: Option<&&str>, ones: &[&str]| {
        word.is_some_and(|word| word.contains("$(") || ones.contains(word))
    };
    let nuget = commands.first() == Some(&"nuget") && acts(commands.get(1), &["push", "delete"]);
    let database = commands
        .iter()
        .skip_while(|word| !matches!(**word, "ef" | "dotnet-ef"))
        .skip_while(|word| **word != "database" && !word.contains("$("))
        .nth(1);
    let sending = ["publishprofile=", "containerregistry=", "deployonbuild=true", "webpublishmethod="];
    let option = words.iter().any(|word| sending.iter().any(|one| word.contains(one)));
    Ok(nuget || acts(database, &["update", "drop"]) || option)
}

/// The projects of a command of `dotnet`.
enum Projects {
    None,
    One(String),
    /// The ones that match: regular expressions of what comes in and of what goes out.
    Many {
        patterns: String,
        inside: Vec<String>,
        outside: Vec<String>,
    },
}

/// The pattern of `glob`, a path from the folder of the build: `**`, `*`, `?` and `[ab]`.
fn pattern(glob: &str) -> Result<String, String> {
    let mut out = String::from("^");
    let mut rest = glob;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("**/") {
            out.push_str("(.*/)?");
            rest = after;
            continue;
        }
        if let Some(after) = rest.strip_prefix("**") {
            out.push_str(".*");
            rest = after;
            continue;
        }
        rest = &rest[c.len_utf8()..];
        match c {
            '*' => out.push_str("[^/]*"),
            '?' => out.push_str("[^/]"),
            '[' => {
                let end = rest.find(']').ok_or_else(|| format!("o padrão {glob} tem um [ sem ]"))?;
                let inside = &rest[..end];
                if !inside.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.')) {
                    return Err(format!("o padrão {glob} não se converte"));
                }
                out.push_str(&format!("[{inside}]"));
                rest = &rest[end + 1..];
            }
            '{' | '}' | '(' | ')' | '!' | '\'' | '"' | '$' => {
                return Err(format!("o padrão {glob} não se converte: só *, **, ? e [ab]"));
            }
            '.' | '+' | '^' | '|' => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out.push('$');
    Ok(out)
}

impl Job<'_, '_> {
    /// What the task `id` is here; `Err` says why it is nothing.
    pub fn task(&mut self, id: &str, task: &mut Task) -> Result<Vec<Step>, String> {
        match id {
            "CmdLine@1" | "CmdLine@2" => self.command_line(task),
            "Bash@3" => self.bash(task),
            "PowerShell@1" | "PowerShell@2" => self.power_shell(task),
            "checkout" => self.checkout(task),
            "Docker@2" => self.docker(task),
            "DotNetCoreCLI@2" => self.dotnet(task),
            "UseDotNet@2" => self.use_dotnet(task),
            "UseNode@1" | "NodeTool@0" => self.use_node(task),
            "Cache@2" => {
                task.ignore(&["key"]);
                task.ignore(&["path"]);
                task.ignore(&["restoreKeys"]);
                task.ignore(&["cacheHitVar"]);
                self.ignored(
                    &task.at.clone(),
                    &task.what.clone(),
                    "o build usa o que a máquina do agente já tem guardado",
                );
                Ok(Vec::new())
            }
            "PublishTestResults@1" | "PublishTestResults@2" => self.test_results(task),
            "PublishPipelineArtifact@0" | "PublishPipelineArtifact@1" => {
                let name = self.name.replace(NOT_IN_A_NAME, "-");
                self.keep(task, "$(Pipeline.Workspace)", &name)
            }
            "PublishBuildArtifacts@1" => self.keep(task, "$(Build.ArtifactStagingDirectory)", "drop"),
            "download" => self.download(task),
            "DownloadPipelineArtifact@1" | "DownloadPipelineArtifact@2" => self.bring(task, false),
            "DownloadBuildArtifacts@0" | "DownloadBuildArtifacts@1" => self.bring(task, true),
            _ if PUBLISHERS.iter().any(|start| id.starts_with(start)) => self.publisher(id, task),
            _ => Err("esta tarefa não se converte; um script com o comando dela faz o mesmo aqui e no Azure"
                .to_owned()),
        }
    }

    /// A task that only sends something out.
    fn publisher(&mut self, id: &str, task: &mut Task) -> Result<Vec<Step>, String> {
        let said =
            ["appName", "WebAppName", "azureContainerApps", "namespace", "chartName", "azureSubscription"]
                .iter()
                .find_map(|name| {
                    task.take(&[name]).map(|value| format!("{name} = {}", self.names.fill(&value)))
                });
        if self.shared.settings.publish {
            return Err(
                "esta tarefa publica, e não se converte; um script com o comando dela faz o mesmo".to_owned()
            );
        }
        task.forget();
        let what = match (&task.display, said) {
            (Some(display), Some(said)) => format!("{display} ({id}, {said})"),
            (Some(display), None) => format!("{display} ({id})"),
            (None, Some(said)) => format!("{id}, {said}"),
            (None, None) => id.to_owned(),
        };
        let mut step = would_publish(&what);
        step.name = Some(id.to_owned());
        Ok(vec![step])
    }

    fn workdir(&self, task: &mut Task) -> Option<String> {
        let dir = task.take(&["workingDirectory", "workingDir", "cwd", "workFolder"])?;
        let here = self.relative(&dir);
        (here != ".").then_some(here)
    }

    /// `path` from the folder of the build, when it is in it.
    fn relative(&self, path: &str) -> String {
        let filled = self.names.fill(path.trim()).replace('\\', "/");
        let here =
            filled.strip_prefix("$(WORKSPACE)").map_or(filled.as_str(), |rest| rest.trim_start_matches('/'));
        let here = here.strip_prefix("./").unwrap_or(here).trim_end_matches('/');
        if here.is_empty() { ".".to_owned() } else { here.to_owned() }
    }

    fn no_stderr(&self, task: &mut Task) -> Result<(), String> {
        if self.flag(task, &["failOnStderr", "failOnStandardError"], false)? {
            return Err(
                "failOnStderr não tem correspondente: aqui só o código de saída diz se falhou".to_owned()
            );
        }
        Ok(())
    }

    fn shell_step(&self, shell: &str, script: String, dir: Option<String>) -> Result<Step, String> {
        if self.container && !matches!(shell, "sh" | "bash") {
            return Err("num contêiner o script é de sh ou de bash".to_owned());
        }
        let mut step = Step::sh(script);
        step.shell = (shell != "sh").then(|| shell.to_owned());
        step.dir = dir;
        step.expand = true;
        Ok(step)
    }

    /// `script` in bash, which Azure does not stop at the first command that fails.
    fn bash_step(&self, script: &str, dir: Option<String>) -> Result<Step, String> {
        self.shell_step("bash", format!("set +e\n{}", script.trim_end()), dir)
    }

    fn command_line(&mut self, task: &mut Task) -> Result<Vec<Step>, String> {
        self.no_stderr(task)?;
        let dir = self.workdir(task);
        let script = task.take(&["script"]).ok_or("falta o script")?;
        let step = if self.windows {
            self.shell_step("cmd", script.trim_end().to_owned(), dir)
        } else {
            self.bash_step(&script, dir)
        };
        Ok(vec![step?])
    }

    fn bash(&mut self, task: &mut Task) -> Result<Vec<Step>, String> {
        self.no_stderr(task)?;
        let dir = self.workdir(task);
        let mut env = Vec::new();
        let script = match self.file(task)? {
            None => task.take(&["script"]).ok_or("falta o script")?,
            Some((file, arguments)) => {
                let file = self.rooted(&file, dir.is_some());
                let file = self
                    .through_environment(&file, false, &mut env)
                    .unwrap_or_else(|| format!("'{}'", file.replace('\'', r"'\''")));
                format!("bash {file} {arguments}").trim_end().to_owned()
            }
        };
        let mut step = self.bash_step(&script, dir)?;
        step.env = env;
        Ok(vec![step])
    }

    /// The file a task runs, and its arguments; `None` when the script is in the pipeline.
    fn file(&self, task: &mut Task) -> Result<Option<(String, String)>, String> {
        let kind =
            self.names.decided(&task.take(&["targetType"]).unwrap_or_else(|| "filePath".to_owned()))?;
        let arguments = task.take(&["arguments"]).unwrap_or_default();
        if kind.eq_ignore_ascii_case("inline") {
            return Ok(None);
        }
        task.ignore(&["script"]);
        let file = task.take(&["filePath"]).ok_or("falta filePath, o arquivo do script")?;
        Ok(Some((self.relative(&file), arguments.trim().to_owned())))
    }

    /// A path from the folder of the build, for a step that is in `elsewhere`.
    fn rooted(&self, path: &str, elsewhere: bool) -> String {
        let absolute = path.starts_with('/') || path.starts_with("$(") || path.contains(':');
        if elsewhere && !absolute { format!("$(WORKSPACE)/{path}") } else { path.to_owned() }
    }

    fn power_shell(&mut self, task: &mut Task) -> Result<Vec<Step>, String> {
        self.no_stderr(task)?;
        if self.flag(task, &["ignoreLASTEXITCODE"], false)? {
            return Err("ignoreLASTEXITCODE não tem correspondente; termine o script com exit 0".to_owned());
        }
        for preference in [
            "warningPreference",
            "informationPreference",
            "verbosePreference",
            "debugPreference",
            "progressPreference",
        ] {
            task.ignore(&[preference]);
        }
        task.ignore(&["showWarnings"]);
        task.ignore(&["runScriptInSeparateScope"]);
        let core = self.flag(task, &["pwsh"], false)?;
        let shell = if core || !self.windows { "pwsh" } else { "powershell" };
        let dir = self.workdir(task);
        let (mut script, mut env) = (String::new(), Vec::new());
        let preference = task.take(&["errorActionPreference"]).unwrap_or_default();
        if !preference.is_empty() && !preference.eq_ignore_ascii_case("stop") && preference != "default" {
            script = format!("$ErrorActionPreference = '{}'\n", self.names.decided(&preference)?);
        }
        match self.file(task)? {
            None => script.push_str(task.take(&["script"]).ok_or("falta o script")?.trim_end()),
            Some((file, arguments)) => {
                let file = self.rooted(&file, dir.is_some());
                let file = if file.starts_with("$(") || file.starts_with('/') || file.contains(':') {
                    file
                } else {
                    format!("./{file}")
                };
                let file = self
                    .through_environment(&file, true, &mut env)
                    .unwrap_or_else(|| format!("'{}'", file.replace('\'', "''")));
                script.push_str(format!("& {file} {arguments}").trim_end());
            }
        }
        let mut step = self.shell_step(shell, script, dir)?;
        step.env = env;
        Ok(vec![step])
    }

    fn checkout(&mut self, task: &mut Task) -> Result<Vec<Step>, String> {
        let what = task.take(&["checkout"]).unwrap_or_default();
        let at = task.at.clone();
        match what.as_str() {
            "self" => {}
            "none" => {
                self.ignored(&at, "checkout", "o servidor já traz o código para a pasta do build");
                task.forget();
                return Ok(Vec::new());
            }
            other => return Err(format!("traz {other}, e aqui um build só tem o repositório do job")),
        }
        if task.take(&["path"]).is_some() {
            return Err("path não tem correspondente: o código fica na pasta do build".to_owned());
        }
        for (input, what) in [
            ("persistCredentials", "o git do build não fica com a senha do repositório"),
            ("submodules", "os submódulos não vêm com o código; traga-os num script"),
            ("lfs", "os arquivos do LFS não vêm com o código; traga-os num script"),
        ] {
            let Some(value) = task.take(&[input]) else { continue };
            if value.eq_ignore_ascii_case("recursive") || self.truth(&value)? {
                self.warn(&at, input, what);
            }
        }
        for input in ["sparseCheckoutDirectories", "sparseCheckoutPatterns"] {
            if task.take(&[input]).is_some() {
                self.warn(&at, input, "o código vem inteiro");
            }
        }
        for input in ["clean", "fetchDepth", "fetchTags", "fetchFilter", "workspaceRepo", "name"] {
            task.ignore(&[input]);
        }
        self.ignored(&at, "checkout", "o servidor já traz o código para a pasta do build");
        Ok(Vec::new())
    }

    fn docker(&mut self, task: &mut Task) -> Result<Vec<Step>, String> {
        let command = task.take(&["command"]).unwrap_or_else(|| "buildAndPush".to_owned());
        let command = self.names.decided(&command)?.trim().to_lowercase();
        let registry = task.take(&["containerRegistry"]).map(|name| self.names.decided(&name)).transpose()?;
        task.ignore(&["addPipelineData"]);
        task.ignore(&["addBaseImageData"]);
        if matches!(command.as_str(), "login" | "logout") {
            task.forget();
            let why = "cada passo de imagem entra no registro com a credencial de azure.registros";
            self.ignored(&task.at.clone(), &task.what.clone(), why);
            return Ok(Vec::new());
        }
        if !matches!(command.as_str(), "build" | "push" | "buildandpush") {
            return Err(format!("command: {command} não tem correspondente"));
        }
        let repository = task.take(&["repository"]).ok_or("falta repository, o nome da imagem")?;
        let publish = self.shared.settings.publish;
        let known = registry.as_ref().and_then(|name| self.shared.settings.registries.get(name)).cloned();
        if let (Some(name), None) = (&registry, &known) {
            let why = format!("o registro {name} não está em azure.registros, nos ajustes do job");
            if publish && command != "build" {
                return Err(why);
            }
            self.warn(
                &task.at.clone(),
                &task.what.clone(),
                format!("{why}: a imagem fica sem o endereço dele"),
            );
        }
        let address = known.as_ref().map(|known| known.address.clone()).unwrap_or_default();
        let credential = known.and_then(|known| known.credential);
        let filled = self.names.fill(&repository);
        let image = if address.is_empty() || filled.starts_with(&format!("{address}/")) {
            repository
        } else {
            format!("{address}/{repository}")
        };
        let tags = task.take(&["tags"]).unwrap_or_else(|| "$(Build.BuildId)".to_owned());
        let images: Vec<String> = tags
            .split(['\n', ','])
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(|tag| format!("{image}:{tag}"))
            .collect();
        let mut pushing = with(&[("image", json!(images))]);
        if let Some(credential) = &credential {
            pushing.insert("credential".to_owned(), json!(credential));
        }
        let push = || {
            let mut step = if publish {
                Step::uses("docker/docker-push", pushing.clone())
            } else {
                would_publish(&format!("docker push {}", images.join(", ")))
            };
            step.expand = publish;
            step.name = Some("enviar".to_owned());
            step
        };
        if command == "push" {
            task.forget();
            return Ok(vec![push()]);
        }
        let file = self.dockerfile(task)?;
        let context = match task.take(&["buildContext"]).map(|context| self.relative(&context)) {
            Some(context) if context != "**" => context,
            _ => file.rsplit_once('/').map_or_else(|| ".".to_owned(), |(folder, _)| folder.to_owned()),
        };
        let mut fields = with(&[("tag", json!(images)), ("context", json!(context)), ("file", json!(file))]);
        let mut elsewhere = Vec::new();
        if let Some(arguments) = task.take(&["arguments"]) {
            if command == "build" {
                let mut arguments = self.words(&arguments, &task.at.clone())?;
                if !publish {
                    (arguments, elsewhere) = without_sending(arguments, &|word| self.names.fill(word))?;
                }
                fields.insert("args".to_owned(), json!(arguments));
            } else {
                self.warn(
                    &task.at.clone(),
                    "arguments",
                    "o Azure não usa arguments com buildAndPush, e aqui também não",
                );
            }
        }
        if let Some(credential) = credential {
            // The base image may come from the registry too.
            fields.insert("credential".to_owned(), json!(credential));
        }
        let send = command == "buildandpush";
        if send && publish {
            fields.insert("push".to_owned(), json!(true));
        }
        let mut build = Step::uses("docker/docker-build", fields);
        build.expand = true;
        let mut steps = vec![build];
        if send && !publish {
            steps.push(push());
        }
        if !elsewhere.is_empty() {
            let mut would = would_publish(&format!("docker build com {}", elsewhere.join(" ")));
            would.name = Some("enviar".to_owned());
            steps.push(would);
        }
        Ok(steps)
    }

    /// The Dockerfile, from the folder of the build.
    fn dockerfile(&mut self, task: &mut Task) -> Result<String, String> {
        let asked = task.take(&["Dockerfile"]).unwrap_or_else(|| "**/Dockerfile".to_owned());
        let asked = self.relative(&asked);
        if !asked.contains(['*', '?']) {
            return Ok(asked);
        }
        let file = asked.strip_prefix("**/").filter(|file| !file.contains(['*', '?']));
        let file = file.ok_or_else(|| format!("diga o caminho do Dockerfile no lugar de {asked}"))?;
        match self.shared.files.map(|read| read(file)) {
            Some(Ok(Some(_))) => {}
            Some(_) => {
                return Err(format!(
                    "não há {file} na raiz do repositório; diga o caminho dele em Dockerfile"
                ));
            }
            None => self.warn(
                &task.at.clone(),
                "Dockerfile",
                format!("{asked} fica {file}, na raiz do repositório"),
            ),
        }
        Ok(file.to_owned())
    }

    // ---------------------------------------------------------------- dotnet

    fn dotnet(&mut self, task: &mut Task) -> Result<Vec<Step>, String> {
        let at = task.at.clone();
        let command = self.names.decided(&task.take(&["command"]).unwrap_or_else(|| "build".to_owned()))?;
        let command = command.trim().to_lowercase();
        task.ignore(&["requestTimeout"]);
        let mut line = vec!["dotnet".to_owned()];
        let mut projects = "projects";
        let mut name_in_output = false;
        match command.as_str() {
            "build" | "run" => line.push(command.clone()),
            "custom" => {
                let custom = task.take(&["custom"]).ok_or("falta custom, o comando do dotnet")?;
                line.extend(self.words(&custom, &at)?);
            }
            "test" => {
                line.push(command.clone());
                if self.flag(task, &["publishTestResults"], true)? {
                    let why = "o resultado de cada teste não vai para o painel, que lê JUnit; o passo falha se um teste falha";
                    self.warn(&at, "publishTestResults", why);
                }
                task.ignore(&["testRunTitle"]);
            }
            "publish" => {
                line.push(command.clone());
                if self.flag(task, &["publishWebProjects"], true)? {
                    return Err(
                        "publishWebProjects procura os projetos web sozinho; diga publishWebProjects: false e projects"
                            .to_owned(),
                    );
                }
                name_in_output = self.flag(task, &["modifyOutputPath"], true)?;
                if self.flag(task, &["zipAfterPublish"], true)? {
                    self.warn(&at, "zipAfterPublish", "a pasta publicada fica sem virar zip");
                }
            }
            "restore" => {
                line.push(command.clone());
                self.restore(task)?;
            }
            "pack" => {
                line.push(command.clone());
                projects = "packagesToPack";
            }
            "push" => return self.publisher("DotNetCoreCLI@2 push", task),
            other => return Err(format!("command: {other} não tem correspondente")),
        }
        let dir = self.workdir(task);
        let given = task.take(&[projects, "projects", "searchPatternPack"]);
        let given = given.or_else(|| (command == "pack").then(|| "**/*.csproj".to_owned()));
        let given = self.projects(given.as_deref().unwrap_or_default())?;
        let mut after = match command.as_str() {
            "restore" => self.restore_arguments(task)?,
            "pack" => self.pack_arguments(task)?,
            _ => {
                let arguments = task.take(&["arguments"]).unwrap_or_default();
                self.words(&arguments, &at)?
            }
        };
        if !self.shared.settings.publish {
            let project = match &given {
                Projects::One(project) => Some(project),
                _ => None,
            };
            let whole = line.iter().skip(1).chain(project).chain(&after);
            if dotnet_sends(&whole.map(|word| self.names.fill(word)).collect::<Vec<_>>())? {
                return self.publisher(&format!("DotNetCoreCLI@2 {command}"), task);
            }
        }
        for input in
            ["feedsToUse", "selectOrConfig", "includeNuGetOrg", "nuGetFeedType", "allowPackageConflicts"]
        {
            task.ignore(&[input]);
        }
        let output = after
            .iter()
            .position(|word| matches!(word.as_str(), "--output" | "-o"))
            .map(|at| at + 1)
            .filter(|at| name_in_output && *at < after.len());
        let shell = if self.windows { "powershell" } else { "sh" };
        let project = match &given {
            Projects::None => None,
            Projects::One(project) => Some(self.rooted(project, dir.is_some())),
            Projects::Many { .. } => None,
        };
        if let (Some(at), Projects::One(project)) = (output, &given) {
            let folder = self.names.decided(project)?;
            let folder = folder.rsplit('/').nth(1).unwrap_or("s").to_owned();
            if let Some(path) = after.get_mut(at) {
                *path = format!("{}/{folder}", path.trim_end_matches('/'));
            }
        }
        let run = command == "run";
        let mut env = Vec::new();
        let Projects::Many { patterns, inside, outside } = given else {
            if run && project.is_some() {
                line.push("--project".to_owned());
            }
            line.extend(project);
            line.extend(after);
            let script = self.line(&line, &mut env);
            let mut step = self.shell_step(shell, script, dir)?;
            step.env = env;
            return Ok(vec![step]);
        };
        // The project goes where it is found, so the words are written around it.
        let start = self.line(&line, &mut env) + if run { " --project" } else { "" };
        let end: Vec<String> = after
            .iter()
            .enumerate()
            .map(|(at, word)| {
                let word = if Some(at) == output { word.trim_end_matches('/') } else { word };
                let mut word = self.word(word, &mut env);
                if Some(at) == output {
                    word = if self.windows {
                        let word = if word.starts_with(['\'', '$']) { word } else { format!("'{word}'") };
                        format!("({word} + '/' + (Split-Path (Split-Path $projeto) -Leaf))")
                    } else {
                        format!("{word}/\"$(basename \"$(dirname \"$projeto\")\")\"")
                    };
                }
                word
            })
            .collect();
        let end = if end.is_empty() { String::new() } else { format!(" {}", end.join(" ")) };
        let script = if self.windows {
            each_project_in_power_shell(&patterns, &inside, &outside, &start, &end)
        } else {
            each_project(&patterns, &inside, &outside, &start, &end)
        };
        let mut step = self.shell_step(shell, script, dir)?;
        step.env = env;
        Ok(vec![step])
    }

    /// The words of `text`, split as Azure does: with the variables filled. They stay as written when
    /// that splits the same, so each value is the one of the build that runs.
    fn words(&mut self, text: &str, at: &At) -> Result<Vec<String>, String> {
        let written = words(text);
        let filled = match words(&self.names.fill(text)) {
            Ok(filled) => filled,
            // A quote in a value is of the value.
            Err(why) => return written.map_err(|_| why),
        };
        let written = written.unwrap_or_default();
        let same = written.len() == filled.len()
            && written.iter().zip(&filled).all(|(written, filled)| self.names.fill(written) == *filled);
        let out = if same { written } else { filled };
        for word in &out {
            let alone = word.strip_prefix("$(").and_then(|rest| rest.strip_suffix(')'));
            if alone.is_some_and(|name| matches!(self.names.get(name), Some(Known::Running(_)))) {
                self.warn(at, word, "só tem valor com o build rodando, e vai como uma palavra só");
            }
        }
        Ok(out)
    }

    /// How a script reads `word` when what it names cannot be written in it: from a variable in
    /// `env`, where nothing in the value is read as a command.
    fn through_environment(
        &self,
        word: &str,
        power_shell: bool,
        env: &mut Vec<(String, String)>,
    ) -> Option<String> {
        if macros(word).iter().all(|name| self.names.goes_in_quotes(name)) {
            return None;
        }
        let name = format!("RPW_ARG_{}", env.len() + 1);
        let read = if power_shell { format!("$env:{name}") } else { format!("\"${name}\"") };
        env.push((name, word.to_owned()));
        Some(read)
    }

    fn word(&self, word: &str, env: &mut Vec<(String, String)>) -> String {
        if let Some(read) = self.through_environment(word, self.windows, env) {
            return read;
        }
        if !self.windows {
            return quoted(word);
        }
        let safe =
            !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:+\\".contains(c));
        if safe { word.to_owned() } else { format!("'{}'", word.replace('\'', "''")) }
    }

    fn line(&self, words: &[String], env: &mut Vec<(String, String)>) -> String {
        words.iter().map(|word| self.word(word, env)).collect::<Vec<_>>().join(" ")
    }

    fn projects(&self, text: &str) -> Result<Projects, String> {
        let given = lines(text);
        match given[..] {
            [] => return Ok(Projects::None),
            [one] if !self.names.fill(one).contains(['*', '?', '[', '!']) => {
                return Ok(Projects::One(self.relative(one)));
            }
            _ => {}
        }
        let (mut inside, mut outside) = (Vec::new(), Vec::new());
        for line in &given {
            let line = self.relative(&self.names.decided_path(line)?);
            match line.strip_prefix('!') {
                Some(out) => outside.push(pattern(out)?),
                None if !outside.is_empty() => {
                    return Err("em projects, o que fica de fora (!) vem depois do que entra".to_owned());
                }
                None => inside.push(pattern(&line)?),
            }
        }
        Ok(Projects::Many { patterns: given.join(", "), inside, outside })
    }

    fn restore(&self, task: &mut Task) -> Result<(), String> {
        for input in ["feedRestore", "vstsFeed", "externalFeedCredentials", "externalEndpoints"] {
            if task.take(&[input]).is_some() {
                return Err(format!(
                    "{input} pede um feed do Azure; com um nuget.config e o script do restore, dá"
                ));
            }
        }
        Ok(())
    }

    fn restore_arguments(&mut self, task: &mut Task) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        if let Some(config) = task.take(&["nugetConfigPath"]) {
            out.extend(["--configfile".to_owned(), self.rooted(&self.relative(&config), true)]);
        }
        if self.flag(task, &["noCache"], false)? {
            out.push("--no-cache".to_owned());
        }
        for (input, option) in [
            (&["packagesDirectory", "restoreDirectory"][..], "--packages"),
            (&["verbosityRestore"][..], "--verbosity"),
        ] {
            if let Some(value) = task.take(input) {
                out.extend([option.to_owned(), value]);
            }
        }
        let more = task.take(&["restoreArguments"]).unwrap_or_default();
        out.extend(self.words(&more, &task.at.clone())?);
        Ok(out)
    }

    fn pack_arguments(&mut self, task: &mut Task) -> Result<Vec<String>, String> {
        let scheme = task.take(&["versioningScheme"]).unwrap_or_else(|| "off".to_owned());
        if !scheme.eq_ignore_ascii_case("off") {
            return Err(format!(
                "versioningScheme: {scheme} não tem correspondente; diga a versão em buildProperties"
            ));
        }
        let folder = task.take(&["packDirectory", "outputDir"]);
        let mut out = vec!["--output".to_owned()];
        out.push(folder.unwrap_or_else(|| "$(Build.ArtifactStagingDirectory)".to_owned()));
        let configuration = task.take(&["configuration", "configurationToPack"]);
        let known = self.names.get("BuildConfiguration").map(|_| "$(BuildConfiguration)".to_owned());
        if let Some(configuration) = configuration.or(known) {
            out.extend(["--configuration".to_owned(), configuration]);
        }
        for (input, option) in [
            ("nobuild", "--no-build"),
            ("includesymbols", "--include-symbols"),
            ("includesource", "--include-source"),
        ] {
            if self.flag(task, &[input], false)? {
                out.push(option.to_owned());
            }
        }
        for property in task.take(&["buildProperties"]).unwrap_or_default().split(';') {
            if !property.trim().is_empty() {
                out.push(format!("-p:{}", property.trim()));
            }
        }
        if let Some(verbosity) = task.take(&["verbosityPack"]) {
            out.extend(["--verbosity".to_owned(), verbosity]);
        }
        Ok(out)
    }

    /// A step that fails when the agent has no `what` in `version`; `list` says which there are.
    fn has_version(&self, what: &str, list: &str, start: &str, version: &str) -> Result<Vec<Step>, String> {
        let parts: Vec<&str> = version.trim().trim_start_matches(['v', '=']).split('.').collect();
        let numbers: Vec<&str> =
            parts.iter().take_while(|part| part.parse::<u32>().is_ok()).copied().collect();
        let open = parts[numbers.len()..].iter().all(|part| matches!(*part, "x" | "X" | "*"));
        if numbers.is_empty() || parts.len() > 3 || !open {
            return Err(format!("a versão {version} não se converte: diga 22.x, 11.0.x ou a versão exata"));
        }
        let end = if numbers.len() == 3 { "($| )" } else { "\\." };
        let pattern = format!("^{start}{}{end}", numbers.join("\\."));
        let missing = format!(
            "##vso[task.logissue type=error]o agente não tem {what} {version}; instale nele, que o build não instala"
        );
        let script = if self.windows {
            format!(
                "$achado = {list} | Select-String '{pattern}'\nif (-not $achado) {{ Write-Host '{missing}'; exit 1 }}\n$achado"
            )
        } else {
            format!("{list} | grep -E '{pattern}' || {{ echo '{missing}'; exit 1; }}")
        };
        Ok(vec![self.shell_step(if self.windows { "powershell" } else { "sh" }, script, None)?])
    }

    fn use_dotnet(&mut self, task: &mut Task) -> Result<Vec<Step>, String> {
        for input in [
            "includePreviewVersions",
            "performMultiLevelLookup",
            "installationPath",
            "vsVersion",
            "workingDirectory",
        ] {
            task.ignore(&[input]);
        }
        let kind = task.take(&["packageType"]).unwrap_or_else(|| "sdk".to_owned());
        let version = task.take(&["version"]);
        if self.flag(task, &["useGlobalJson"], false)? {
            // `dotnet` itself fails when the version of `global.json` is not there.
            let shell = if self.windows { "powershell" } else { "sh" };
            return Ok(vec![self.shell_step(shell, "dotnet --version".to_owned(), None)?]);
        }
        let version = self.names.decided(&version.ok_or("falta version")?)?;
        if kind.eq_ignore_ascii_case("runtime") {
            let start = r"Microsoft\.NETCore\.App ";
            return self.has_version("o runtime do .NET", "dotnet --list-runtimes", start, &version);
        }
        self.has_version("o SDK do .NET", "dotnet --list-sdks", "", &version)
    }

    fn use_node(&mut self, task: &mut Task) -> Result<Vec<Step>, String> {
        for input in ["checkLatest", "force32bit", "nodejsMirror", "retryCountOnDownloadFails"] {
            task.ignore(&[input]);
        }
        if task.take(&["versionSource"]).is_some_and(|source| !source.eq_ignore_ascii_case("spec")) {
            return Err("versionSource: fromFile não se converte; diga a versão".to_owned());
        }
        let version = task.take(&["version", "versionSpec"]).ok_or("falta a versão")?;
        let version = self.names.decided(&version)?;
        self.has_version("o Node", "node --version", "v", &version)
    }

    // ---------------------------------------------------------------- artifacts and reports

    fn test_results(&mut self, task: &mut Task) -> Result<Vec<Step>, String> {
        let at = task.at.clone();
        let format = task.take(&["testResultsFormat", "testRunner"]).unwrap_or_else(|| "JUnit".to_owned());
        let files = task.take(&["testResultsFiles"]).unwrap_or_else(|| "**/TEST-*.xml".to_owned());
        let folder =
            task.take(&["searchFolder"]).map_or_else(|| ".".to_owned(), |folder| self.relative(&folder));
        let fail = self.flag(task, &["failTaskOnFailedTests"], false)?;
        task.forget();
        if !self.names.decided(&format)?.eq_ignore_ascii_case("junit") {
            self.warn(
                &at,
                "PublishTestResults",
                format!("o painel lê JUnit, e não {format}: o relatório fica de fora"),
            );
            return Ok(Vec::new());
        }
        if fail {
            self.warn(
                &at,
                "failTaskOnFailedTests",
                "um teste que falhou não falha o build; quem falha é o passo do teste",
            );
        }
        for file in lines(&files) {
            let file = self.names.decided(&self.relative(&self.names.fill(file)))?;
            if file.starts_with('!') {
                return Err(format!("o padrão {file}, do que fica de fora, não se converte"));
            }
            let file = if folder == "." || file.starts_with('/') { file } else { format!("{folder}/{file}") };
            if file.starts_with('/') || file.contains("$(") {
                return Err(format!("o relatório {file} está fora da pasta do build"));
            }
            if !self.shared.junit.contains(&file) {
                self.shared.junit.push(file);
            }
        }
        self.warn(
            &at,
            "PublishTestResults",
            "os relatórios são lidos no fim do build, que falha se nenhum aparecer",
        );
        Ok(Vec::new())
    }

    /// Publishing an artifact: the step keeps it, and the build saves what was kept.
    fn keep(&mut self, task: &mut Task, from: &str, name: &str) -> Result<Vec<Step>, String> {
        let place = task.take(&["publishLocation", "artifactType", "ArtifactType"]).unwrap_or_default();
        if place.eq_ignore_ascii_case("filepath") {
            return Err("um artefato numa pasta da rede não tem correspondente; copie num script".to_owned());
        }
        if self.flag(task, &["StoreAsTar"], false)? {
            return Err("StoreAsTar não tem correspondente; faça o tar num script".to_owned());
        }
        for input in ["parallel", "parallelCount", "properties", "MaxArtifactSize"] {
            task.ignore(&[input]);
        }
        let from = task.take(&["targetPath", "path", "PathtoPublish"]).unwrap_or_else(|| from.to_owned());
        let name = task.take(&["artifact", "artifactName"]).unwrap_or_else(|| name.to_owned());
        self.shared.artifacts = true;
        self.folders = true;
        let mut step = Step::uses(KEEP, with(&[("de", json!(from)), ("nome", json!(name))]));
        step.name = Some(format!("Guardar {}", self.names.fill(&name)));
        Ok(vec![step])
    }

    fn all_files(task: &mut Task) -> Result<(), String> {
        match task.take(&["patterns", "itemPattern"]) {
            Some(pattern) if !matches!(pattern.trim(), "**" | "**/*") => {
                Err(format!("busca só {}, e aqui um artefato vem inteiro", crate::short(&pattern)))
            }
            _ => Ok(()),
        }
    }

    /// The step that brings the artifact `name`, or all of them, into `to`.
    pub fn bring_step(&mut self, name: Option<&str>, to: &str) -> Step {
        self.folders = true;
        let mut fields = with(&[("para", json!(to))]);
        if let Some(name) = name {
            fields.insert("nome".to_owned(), json!(name));
        }
        let mut step = Step::uses(BRING, fields);
        step.name =
            Some(name.map_or_else(|| "Buscar os artefatos".to_owned(), |name| format!("Buscar {name}")));
        step
    }

    fn download(&mut self, task: &mut Task) -> Result<Vec<Step>, String> {
        let source = task.take(&["download"]).unwrap_or_default();
        let name = task.take(&["artifact"]);
        match source.as_str() {
            "none" => return Ok(Vec::new()),
            "current" => {}
            other => return Err(format!("busca de {other}, e aqui só há os artefatos deste build")),
        }
        Self::all_files(task)?;
        let to = name.as_ref().map_or_else(
            || "$(Pipeline.Workspace)".to_owned(),
            |name| format!("$(Pipeline.Workspace)/{name}"),
        );
        Ok(vec![self.bring_step(name.as_deref(), &to)])
    }

    fn bring(&mut self, task: &mut Task, of_the_build: bool) -> Result<Vec<Step>, String> {
        let source = task.take(&["buildType", "source"]).unwrap_or_else(|| "current".to_owned());
        if !source.eq_ignore_ascii_case("current") {
            return Err(format!("busca de outro pipeline ({source}), e aqui só há os artefatos deste build"));
        }
        Self::all_files(task)?;
        let specific = task.take(&["downloadType"]).is_some_and(|kind| kind.eq_ignore_ascii_case("specific"));
        let name = task.take(&["artifact", "artifactName"]).filter(|_| !specific);
        let start = if of_the_build { "$(System.ArtifactsDirectory)" } else { "$(Pipeline.Workspace)" };
        let to = task.take(&["targetPath", "path", "downloadPath"]).unwrap_or_else(|| start.to_owned());
        for input in [
            "allowPartiallySucceededBuilds",
            "allowFailedBuilds",
            "parallelizationLimit",
            "checkDownloadedFiles",
        ] {
            task.ignore(&[input]);
        }
        // Only the old task makes a folder with the name.
        let to = match &name {
            Some(name) if of_the_build => format!("{}/{name}", to.trim_end_matches('/')),
            _ => to,
        };
        Ok(vec![self.bring_step(name.as_deref(), &to)])
    }
}

/// What a script says when a pattern matches nothing: Azure only warns too.
fn nothing(patterns: &str) -> String {
    format!("##vso[task.logissue type=warning]nenhum projeto em {}", patterns.replace('\'', ""))
}

/// The script that runs `start PROJETO end` for each project, to the last, and fails when one does.
fn each_project(patterns: &str, inside: &[String], outside: &[String], start: &str, end: &str) -> String {
    let each = |patterns: &[String]| patterns.iter().map(|one| format!(" -e '{one}'")).collect::<String>();
    let out = if outside.is_empty() { String::new() } else { format!(" | grep -Ev{}", each(outside)) };
    format!(
        "projetos=$(cd \"$WORKSPACE\" && find . -path ./.azure -prune -o -path ./.git -prune -o -type f -print | sed 's|^\\./||' | grep -E{}{out} | sort)\n\
         if [ -z \"$projetos\" ]; then echo '{}'; exit 0; fi\n\
         falhou=0\n\
         while IFS= read -r projeto; do\n  \
           echo \"== $projeto\"\n  \
           {start} \"$WORKSPACE/$projeto\"{end} </dev/null || falhou=1\n\
         done <<PROJETOS\n\
         $projetos\n\
         PROJETOS\n\
         exit $falhou",
        each(inside),
        nothing(patterns),
    )
}

/// [`each_project`] on Windows.
fn each_project_in_power_shell(
    patterns: &str,
    inside: &[String],
    outside: &[String],
    start: &str,
    end: &str,
) -> String {
    let any = |patterns: &[String]| patterns.join("|");
    let out =
        if outside.is_empty() { String::new() } else { format!(" -and $_ -cnotmatch '{}'", any(outside)) };
    format!(
        "$raiz = (Resolve-Path $env:WORKSPACE).Path.TrimEnd('\\', '/')\n\
         $projetos = @(Get-ChildItem $raiz -Recurse -File | ForEach-Object {{ $_.FullName.Substring($raiz.Length + 1).Replace('\\', '/') }} | \
         Where-Object {{ $_ -notlike '.azure/*' -and $_ -match '{}'{out} }} | Sort-Object)\n\
         if ($projetos.Count -eq 0) {{ Write-Host '{}'; exit 0 }}\n\
         $falhou = 0\n\
         foreach ($projeto in $projetos) {{\n  \
           Write-Host \"== $projeto\"\n  \
           {start} \"$raiz/$projeto\"{end}\n  \
           if ($LASTEXITCODE -ne 0) {{ $falhou = 1 }}\n\
         }}\n\
         exit $falhou",
        any(inside),
        nothing(patterns),
    )
}

/// What the build keeps of the artifacts.
pub fn kept() -> String {
    format!("{ARTIFACTS}/**")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glob_becomes_the_expression_that_matches_the_same() {
        assert_eq!(pattern("**/*.csproj").as_deref(), Ok(r"^(.*/)?[^/]*\.csproj$"));
        assert_eq!(
            pattern("src/**/*[Tt]ests/*.csproj").as_deref(),
            Ok(r"^src/(.*/)?[^/]*[Tt]ests/[^/]*\.csproj$")
        );
        assert!(pattern("**/*.{cs,fs}proj").is_err());
        assert!(pattern("a[").is_err());
    }

    #[test]
    fn the_words_of_a_command_line() {
        let split = |text: &str| words(text).map(|words| words.join("|"));
        assert_eq!(split("--a 'b c'  --d=\"e f\"\n-g").as_deref(), Ok("--a|b c|--d=e f|-g"));
        assert_eq!(split("a ''").as_deref(), Ok("a|"));
        assert!(split("'a").is_err());
    }

    #[test]
    fn what_would_send_an_image_out_is_taken_from_its_arguments() {
        let split = |text: &str| {
            let fill = |word: &str| word.replace("$(OPCAO)", "--push");
            let (here, sent) = without_sending(words(text).expect("words"), &fill)?;
            Ok::<_, String>((here.join(" "), sent.join(" ")))
        };
        for (text, here, sent) in [
            ("--build-arg COR=azul --no-cache .", "--build-arg COR=azul --no-cache .", ""),
            ("--push", "", "--push"),
            ("--push=false --pull", "--pull", ""),
            ("--pull $(OPCAO)", "--pull", "--push"),
            ("--output type=registry", "", "--output=type=registry"),
            ("--output type=image,push=true", "", "--output=type=image,push=true"),
            ("-o saida", "--output=saida", ""),
            ("-osaida --output=type=local,dest=saida", "--output=saida --output=type=local,dest=saida", ""),
            ("-tloja:dois -t loja:tres", "-tloja:dois -t loja:tres", ""),
            ("--cache-to type=registry,ref=x", "", "--cache-to=type=registry,ref=x"),
            (
                "--cache-to type=inline --cache-from loja:cache",
                "--cache-to=type=inline --cache-from loja:cache",
                "",
            ),
            ("--provenance=false", "--provenance=false", ""),
        ] {
            assert_eq!(split(text), Ok((here.to_owned(), sent.to_owned())), "{text}");
        }
        for refused in
            ["--builder longe", "$(X)", "--output $(X)", "--tag", "--tag --push", "-qx", "--allow=tudo"]
        {
            assert!(split(refused).is_err(), "{refused}: {:?}", split(refused));
        }
    }

    #[test]
    fn a_dotnet_that_sends_something_out_is_known() {
        let sends = |text: &str| dotnet_sends(&words(text).expect("words"));
        for yes in [
            "nuget push pacote.nupkg",
            "nuget delete loja 1.0",
            "nuget $(acao) pacote.nupkg",
            "ef database update",
            "ef --verbose database drop",
            "tool run dotnet-ef database update",
            "publish loja.csproj -p:PublishProfile=site",
            "publish /p:ContainerRegistry=registro.exemplo",
        ] {
            assert_eq!(sends(yes), Ok(true), "{yes}");
        }
        for no in ["build loja.csproj -c Release", "nuget locals all --clear", "ef migrations script", "test"]
        {
            assert_eq!(sends(no), Ok(false), "{no}");
        }
        assert!(sends("$(comando) a").is_err());
    }
}
