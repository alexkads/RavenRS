//! What makes Raven Pennyworth friendly to sessions of AI and to programs (#941), apart from the server:
//! `esquema`, `validar`, `ia instalar` and `ia` (what a session needs to know, in one page). The
//! command `mcp` is [`crate::mcp`], run by [`crate::cli`].
//!
//! # Its role
//!
//! A session of AI writes a pipeline, asks for a build and reads why it failed. These commands
//! are what it needs on its own machine, with no server: the JSON Schema of `.rpw.toml` to
//! write a pipeline right ([`schema`]), the check of a file before it is applied, with each error
//! on its line, and the installation of the MCP server ([`crate::mcp`]) in Claude Code.
//!
//! # How it works
//!
//! - **`esquema`** prints the JSON Schema of the format `toml`, made from the same lists of
//!   fields its reader takes (`rpw_plugin_format_toml::schema`).
//! - **`validar ARQUIVO`** reads the file with the format its name says (`Jenkinsfile`,
//!   `azure-pipelines.yml`, else `.rpw.toml`), as the server would, and checks that every step is
//!   of a plugin that comes with Raven Pennyworth. It ends with 0 when the file is right, 1 with the errors, 6 when the file
//!   cannot be read. With `--format json`: `{arquivo, formato, valido, erros: [{linha, mensagem}],
//!   avisos: [...]}`. A warning does not make the file wrong: a `.rpw.toml` with no
//!   `[pipeline].description`, a job with no `description` and none in its pipeline (#1214). A file
//!   of a server (`rpw.toml`) has each `[[agent_templates]]` checked by its launcher too: a fleet
//!   through Tailscale is refused where there is no `tailscale` (#1215), so check it on the server's
//!   machine.
//! - **`ia instalar`** saves the key (from the standard input, `--chave -`) in [`key_file`](crate::chave::key_file), only
//!   its owner reads it, and registers the server `rpw mcp` in Claude Code
//!   (`claude mcp add --scope user`) with the address of the server; the key never goes to the
//!   configuration of Claude Code. With `--so-mostrar` it only says what it would do. When the
//!   plugin `raven-pennyworth` of Claude Code is already installed ([`plugin_installed`]), it
//!   brings `rpw mcp` with it, pointed at the server of this computer: registering it again would
//!   show the tools twice in every session (#1370), so `ia instalar` only keeps the key and says
//!   how to take an older registration out. `--servidor` with another server, or `--forcar-mcp`,
//!   registers it all the same.

use std::io::Write;
use std::path::Path;

use rpw_core::Ci;
use rpw_plugin_api::{CiError, PipelineFormat};
use serde_json::{Value, json};

use crate::saida::Exit;

fn failed(e: impl std::fmt::Display) -> CiError {
    CiError::failed(e.to_string())
}

/// Runs `words` when they are one of these commands; the exit code, or `None` for other words.
pub fn run(words: &[String], json: bool, out: &mut dyn Write) -> Option<Result<i32, CiError>> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let json = json || words.windows(2).any(|pair| pair == ["--format", "json"]);
    // The words that are not flags nor the value of one.
    let takes_value = ["--servidor", "--chave", "--format"];
    let plain: Vec<&str> = words
        .iter()
        .enumerate()
        .filter(|(n, word)| !word.starts_with("--") && (*n == 0 || !takes_value.contains(&words[n - 1])))
        .map(|(_, word)| *word)
        .collect();
    Some(match plain.as_slice() {
        ["esquema"] => esquema(out),
        ["validar", file] => validar(Path::new(file), json, out),
        ["ia", "instalar"] => instalar(&words, out),
        ["ia"] => guia(out),
        _ => return None,
    })
}

fn esquema(out: &mut dyn Write) -> Result<i32, CiError> {
    let schema = rpw_plugin_format_toml::schema();
    writeln!(out, "{}", serde_json::to_string_pretty(&schema).map_err(failed)?).map_err(failed)?;
    Ok(Exit::Done.code())
}

/// The format the name of a file says, by its id, as the server picks it.
fn format_of(name: &str) -> &'static str {
    match Path::new(name).file_name().and_then(|n| n.to_str()).unwrap_or(name) {
        "Jenkinsfile" => "jenkinsfile",
        file if rpw_plugin_format_azure_pipelines::FILE_NAMES.contains(&file) => "azure-pipelines",
        _ => "toml",
    }
}

/// The errors of the pipeline `text`, whose file is called `name`: the format the name says, and
/// every step of a plugin that comes with Raven Pennyworth. The format's id and the errors.
pub fn check(name: &str, text: &str) -> Result<(String, Vec<Value>), CiError> {
    check_with(name, &Value::Null, text)
}

/// [`check`], for a job with `settings`.
fn check_with(name: &str, settings: &Value, text: &str) -> Result<(String, Vec<Value>), CiError> {
    let format = format_of(name);
    let read = match format {
        "jenkinsfile" => rpw_plugin_format_jenkinsfile::JenkinsfileFormat.read("validar", text),
        "azure-pipelines" => {
            // Its templates are read from the repository the file is in.
            let file = rpw_plugin_format_azure_pipelines::LocalFile::find(Path::new(name));
            rpw_plugin_format_azure_pipelines::check(&file, settings, text)
        }
        _ => rpw_plugin_format_toml::TomlFormat.read("validar", text),
    };
    let id = format.to_owned();
    let pipeline = match read {
        Ok(pipeline) => pipeline,
        Err(errors) => {
            let errors = errors.iter().map(|e| json!({ "linha": e.line, "mensagem": e.message })).collect();
            return Ok((id, errors));
        }
    };
    let ci = Ci::in_memory()?;
    for plugin in crate::plugins::builtin() {
        ci.add_plugin(plugin);
    }
    ci.apply_plugins()?;
    let catalog = ci.registry().catalog();
    let errors = pipeline
        .flow
        .nodes
        .iter()
        .filter(|node| catalog.get(&node.kind, node.version).is_none())
        .map(|node| {
            json!({ "linha": null, "mensagem": format!("o passo {} usa {}, que nenhum plugin que vem com o Raven Pennyworth oferece", node.id, node.kind) })
        })
        .collect();
    Ok((id, errors))
}

/// What a pipeline with no description is warned (#1214).
const NO_DESCRIPTION: &str = "falta description em [pipeline]: diga para que serve o job; sem ela, o painel, o resumo e o MCP mostram \"sem objetivo escrito\"";

/// The warnings of the pipeline `text`, whose file is called `name`: a `.rpw.toml` that does not
/// say what the job is for. A warning never makes the file wrong.
pub fn warnings(name: &str, text: &str) -> Vec<String> {
    if format_of(name) != "toml" {
        return Vec::new();
    }
    match rpw_plugin_format_toml::TomlFormat.read("validar", text) {
        Ok(pipeline) if pipeline.description.is_none() => vec![NO_DESCRIPTION.to_owned()],
        _ => Vec::new(),
    }
}

/// What a machine has to have to run the pipeline `text`, whose file is called `name`: what it declares, else
/// what its steps show, said as deduced (#1216). Nothing for a file with an error, which says it already.
pub fn needs(name: &str, text: &str) -> Result<Vec<rpw_core::placement::Requirement>, CiError> {
    if format_of(name) != "toml" {
        return Ok(Vec::new());
    }
    let Ok(pipeline) = rpw_plugin_format_toml::TomlFormat.read("validar", text) else {
        return Ok(Vec::new());
    };
    let ci = Ci::in_memory()?;
    for plugin in crate::plugins::builtin() {
        ci.add_plugin(plugin);
    }
    ci.apply_plugins()?;
    ci.needs_of_pipeline(&pipeline)
}

/// The warnings of a file of jobs: each job that says no `description`, and whose pipeline,
/// when it is in the file, says none either.
fn jobs_warnings(file: &Path) -> Vec<String> {
    let Ok(config) = rpw_core::config::ServerConfig::read(file) else { return Vec::new() };
    config
        .jobs
        .iter()
        .filter(|job| job.description.as_deref().is_none_or(|d| d.trim().is_empty()))
        .filter(|job| match job.pipeline.as_deref() {
            Some(pipeline) if job.format.as_deref().unwrap_or("toml") == "toml" => {
                !warnings(".rpw.toml", pipeline).is_empty()
            }
            _ => true,
        })
        .map(|job| {
            format!("job {}: falta description (nem o job nem o pipeline dizem para que serve)", job.name)
        })
        .collect()
}

/// Whether `text` is a file of `rpw aplicar` (jobs, templates of agents, other servers), not a
/// pipeline (#946).
fn is_jobs_file(text: &str) -> bool {
    let tables = ["[[jobs]]", "[[agent_templates]]", "[[remote_servers]]"];
    text.lines().any(|line| tables.contains(&line.trim()))
}

/// What is wrong with the templates of agents of `config`, each as its launcher says it. A launcher
/// that does not come with Raven Pennyworth is the server's to check, when the file is applied.
fn templates_errors(config: &rpw_core::config::ServerConfig) -> Result<Vec<Value>, CiError> {
    if config.agent_templates.is_empty() {
        return Ok(Vec::new());
    }
    let ci = Ci::in_memory()?;
    for plugin in crate::plugins::builtin() {
        ci.add_plugin(plugin);
    }
    ci.apply_plugins()?;
    let mut errors = Vec::new();
    for template in &config.agent_templates {
        // The launcher has the name of its plugin; one off here would let anything pass.
        let _ = ci.enable_plugin(&template.launcher);
        if let Err(e) = ci.check_agent_template(template) {
            let said = format!("modelo de agente {}: {e}", template.name);
            errors.push(json!({ "linha": null, "mensagem": said }));
        }
    }
    Ok(errors)
}

/// The errors of a file of jobs: the file itself (a field it does not know, a job twice), then its
/// templates of agents, then the pipeline of each job that has one, each error naming its job. A job that reads its pipeline from
/// the repository has none here to check.
fn check_jobs(file: &Path) -> Result<(String, Vec<Value>), CiError> {
    let config = match rpw_core::config::ServerConfig::read(file) {
        Ok(config) => config,
        Err(e) => return Ok(("jobs".to_owned(), vec![json!({ "linha": null, "mensagem": e.to_string() })])),
    };
    let mut errors = templates_errors(&config)?;
    for job in &config.jobs {
        let Some(pipeline) = job.pipeline.as_deref().filter(|p| !p.trim().is_empty()) else { continue };
        let name = match job.format.as_deref() {
            Some("jenkinsfile") => "Jenkinsfile",
            Some("azure-pipelines") => rpw_plugin_format_azure_pipelines::FILE_NAMES[0],
            _ => ".rpw.toml",
        };
        let name = file.with_file_name(name);
        let settings = job.settings.as_ref().unwrap_or(&Value::Null);
        let (_, found) = check_with(&name.to_string_lossy(), settings, pipeline)?;
        for mut error in found {
            let said = error["mensagem"].as_str().unwrap_or_default().to_owned();
            let at =
                error["linha"].as_u64().map(|line| format!("linha {line} do pipeline: ")).unwrap_or_default();
            error["job"] = json!(job.name);
            error["mensagem"] = json!(format!("job {}: {at}{said}", job.name));
            error["linha"] = Value::Null;
            errors.push(error);
        }
    }
    Ok(("jobs".to_owned(), errors))
}

fn validar(file: &Path, json: bool, out: &mut dyn Write) -> Result<i32, CiError> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) => {
            let said = format!("{}: {e}", file.display());
            if json {
                writeln!(
                    out,
                    "{}",
                    json!({ "codigo": Exit::Local.name(), "saida": Exit::Local.code(), "mensagem": said })
                )
                .map_err(failed)?;
            } else {
                writeln!(out, "{said}").map_err(failed)?;
            }
            return Ok(Exit::Local.code());
        }
    };
    let ((format, errors), warned, needed) = if is_jobs_file(&text) {
        (check_jobs(file)?, jobs_warnings(file), Vec::new())
    } else {
        let name = file.display().to_string();
        (check(&name, &text)?, warnings(&name, &text), needs(&name, &text)?)
    };
    let needed: Vec<String> = needed.iter().map(rpw_core::placement::Requirement::words).collect();
    if json {
        let said = json!({ "arquivo": file.display().to_string(), "formato": format, "valido": errors.is_empty(), "erros": errors, "avisos": warned, "requisitos": needed });
        writeln!(out, "{said}").map_err(failed)?;
        return Ok(if errors.is_empty() { Exit::Done.code() } else { Exit::BuildFailed.code() });
    }
    for warning in &warned {
        writeln!(out, "{}: aviso: {warning}", file.display()).map_err(failed)?;
    }
    if errors.is_empty() {
        writeln!(out, "{}: certo ({format})", file.display()).map_err(failed)?;
        if !needed.is_empty() {
            writeln!(out, "{}: a máquina precisa de {}", file.display(), needed.join(", "))
                .map_err(failed)?;
        }
    } else {
        for error in &errors {
            let at = error["linha"].as_u64().map(|line| format!("linha {line}: ")).unwrap_or_default();
            writeln!(out, "{}: {at}{}", file.display(), error["mensagem"].as_str().unwrap_or_default())
                .map_err(failed)?;
        }
    }
    Ok(if errors.is_empty() { Exit::Done.code() } else { Exit::BuildFailed.code() })
}

/// The name of the plugin of Claude Code that brings `rpw mcp` and the skill.
pub const PLUGIN: &str = "raven-pennyworth";

/// Where Claude Code keeps its configuration: `CLAUDE_CONFIG_DIR`, else `~/.claude`.
fn claude_dir() -> Option<std::path::PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|dir| !dir.is_empty()) {
        return Some(dir.into());
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    Some(Path::new(&home).join(".claude"))
}

/// Whether the plugin [`PLUGIN`] is installed in Claude Code, from any marketplace, as its file
/// `plugins/installed_plugins.json` says (#1370).
pub fn plugin_installed() -> bool {
    let Some(file) = claude_dir().map(|dir| dir.join("plugins").join("installed_plugins.json")) else {
        return false;
    };
    let Ok(text) = std::fs::read_to_string(file) else { return false };
    let Ok(read) = serde_json::from_str::<Value>(&text) else { return false };
    // Version 2 keeps them under "plugins"; the first kept them at the top.
    let plugins = read.get("plugins").filter(|p| p.is_object()).unwrap_or(&read);
    plugins.as_object().is_some_and(|all| {
        all.iter().any(|(name, installs)| {
            name.split('@').next() == Some(PLUGIN) && installs.as_array().is_none_or(|list| !list.is_empty())
        })
    })
}

/// The value after `flag` in `words`.
fn flag<'w>(words: &[&'w str], flag: &str) -> Option<&'w str> {
    words.iter().position(|word| *word == flag).and_then(|at| words.get(at + 1)).copied()
}

fn instalar(words: &[&str], out: &mut dyn Write) -> Result<i32, CiError> {
    let only_show = words.contains(&"--so-mostrar");
    let asked_server = flag(words, "--servidor").map(str::to_owned);
    // The plugin's MCP finds the server of this computer: another server needs its own registration.
    let other_server = asked_server
        .as_deref()
        .is_some_and(|asked| asked.trim_end_matches('/') != crate::app::local_server().trim_end_matches('/'));
    let by_plugin = plugin_installed() && !other_server && !words.contains(&"--forcar-mcp");
    let server = asked_server.unwrap_or_else(crate::app::local_server);
    let program = std::env::current_exe().map_err(failed)?.display().to_string();
    if flag(words, "--chave") == Some("-") {
        let mut key = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut key).map_err(failed)?;
        let key = key.trim();
        if key.is_empty() {
            writeln!(out, "a chave veio vazia na entrada").map_err(failed)?;
            return Ok(Exit::Usage.code());
        }
        if !only_show {
            crate::chave::save_key(key).map_err(failed)?;
            writeln!(out, "chave guardada em {} (só o dono lê)", crate::chave::key_file().display())
                .map_err(failed)?;
        }
    }
    let add = vec![
        "mcp".to_owned(),
        "add".to_owned(),
        "rpw".to_owned(),
        "--scope".to_owned(),
        "user".to_owned(),
        "-e".to_owned(),
        format!("RPW_SERVIDOR={server}"),
        "--".to_owned(),
        program.clone(),
        "mcp".to_owned(),
    ];
    let config = json!({ "mcpServers": { "rpw": {
        "command": program,
        "args": ["mcp"],
        "env": { "RPW_SERVIDOR": server },
    }}});
    if by_plugin {
        writeln!(
            out,
            "o plugin {PLUGIN} do Claude Code já traz o MCP rpw, apontado para o servidor deste computador: não registro outro, para as ferramentas não aparecerem duas vezes"
        )
        .map_err(failed)?;
        writeln!(
            out,
            "se um registro antigo ainda aparece em claude mcp list, tire com: claude mcp remove rpw --scope user (ou --scope local, na pasta do projeto)"
        )
        .map_err(failed)?;
    } else {
        writeln!(out, "Claude Code: claude {}", add.join(" ")).map_err(failed)?;
        writeln!(out, "a skill e o MCP juntos, no lugar disto: claude plugin marketplace add alexkads/RavenRS && claude plugin install {PLUGIN}@ravenrs")
            .map_err(failed)?;
    }
    writeln!(out, "outro cliente de MCP:\n{}", serde_json::to_string_pretty(&config).map_err(failed)?)
        .map_err(failed)?;
    if crate::chave::saved_key().is_none() && rpw_plugin_api::legado::var("RPW_TOKEN").is_err() {
        writeln!(
            out,
            "falta a chave: crie uma de programa (POST /api/auth/keys) e guarde com: echo CHAVE | rpw ia instalar --chave -"
        )
        .map_err(failed)?;
    }
    if only_show || by_plugin {
        return Ok(Exit::Done.code());
    }
    match ravenrs_process::Spec::new("claude").args(&add).output() {
        Ok(output) if output.end == ravenrs_process::End::Code(0) => {
            writeln!(out, "registrado no Claude Code: rpw").map_err(failed)?;
            Ok(Exit::Done.code())
        }
        Ok(output) => {
            writeln!(out, "o claude recusou: {}", output.stderr.join(" ")).map_err(failed)?;
            Ok(Exit::Local.code())
        }
        Err(_) => {
            writeln!(out, "não achei o claude no PATH: registre com o comando ou o JSON acima")
                .map_err(failed)?;
            Ok(Exit::Local.code())
        }
    }
}

/// `rpw ia`: what a session of AI needs to know, in one page.
fn guia(out: &mut dyn Write) -> Result<i32, CiError> {
    let codes: Vec<String> =
        Exit::ALL.iter().map(|exit| format!("{} {}", exit.code(), exit.name())).collect();
    let text = format!(
        "Raven Pennyworth para sessões de IA (docs/ai.md)\n\
         \n\
         - MCP: rpw mcp (rpw ia instalar registra no Claude Code)\n\
         - um build: rpw rodar JOB --objetivo \"para que serve este build\" --esperar > /dev/null; rpw resumo JOB --format json\n\
         - sempre mande --objetivo (no MCP, objetivo em rodar): até 200 caracteres, o painel e o resumo mostram\n\
         - por que falhou: rpw resumo JOB [NUMERO] (o passo, as últimas linhas, os testes, os diagnósticos)\n\
         - um passo inteiro: rpw log JOB NUMERO, só quando o resumo não basta\n\
         - as máquinas (carga, executor livre, o que cada uma roda): rpw machines --json; no MCP, machines\n\
         - o que está rodando em todas as máquinas e o que espera, com o porquê: no MCP, overview\n\
         - os jobs dos outros servidores que este lê: no MCP, outros_servidores do resumo_geral; build, log e historico com servidor\n\
         - o que quebrou desde a última vez: rpw avisos (o plugin raven-pennyworth conta sozinho, antes de cada mensagem)\n\
         - antes de aplicar: rpw validar .rpw.toml --format json (diz também o que a máquina precisa ter); rpw esquema\n\
         - num pipeline novo: agent = {{ requires = [\"os:macos\", \"tool:cargo\"] }} diz onde ele roda, e um parâmetro de pasta é do tipo checkout, para o código poder ir a outra máquina\n\
         - saída: {}\n",
        codes.join(", ")
    );
    out.write_all(text.as_bytes()).map_err(failed)?;
    Ok(Exit::Done.code())
}
