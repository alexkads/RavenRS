//! The commands that speak to a server of Raven Pennyworth over its HTTP API (#882): `rodar`, `status`,
//! `log`, `resumo` and `evidencia`; and `aplicar` and `credencial` when a server is named (#922).
//!
//! # Its role
//!
//! The commands of [`cli`](crate::cli) open the core on this machine's disk; these do not. They
//! are for whoever operates a server from a terminal, a script or a session of an AI: ask for a
//! build with its parameters, follow its log, see where everything is and take its evidence, with
//! no screen and no `curl` put together by hand.
//!
//! # How it works
//!
//! - **The server** is `--servidor URL`, else `RPW_SERVIDOR`, else `http://127.0.0.1:8080`
//!   (where `rpw servir` listens unless told). **The token** is `RPW_TOKEN`: a key of a
//!   program (`POST /api/auth/keys`) or the token of a session (`POST /api/auth/token`), sent as
//!   `Authorization: Bearer`.
//! - `rodar` is `POST /api/ci/run` (the plugin `api-trigger`); `status`, `log` and `resumo` read
//!   `/api/ci/build`, `/api/ci/builds`, `/api/ci/log?after=`, `/api/ci/jobs` and `/api/ci/queue`;
//!   `evidencia` lists `/api/ci/artifacts` (the plugin `artifacts`) and downloads each with
//!   `/api/ci/artifact?id=`.
//! - **Following** (`log --seguir`, `rodar --esperar`) asks for the lines after the last one seen
//!   every half second until the build ends, then once more, so no line is lost.
//! - **`--format json`** gives what the server answered; `log --seguir` gives one line of JSON per
//!   line of the log.
//! - **What goes wrong** says what to do: no token, a server that does not answer (and where it
//!   was looked for), or what the server said.

use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use rpw_core::config::{ApplyError, PipelineError, ServerConfig};
use rpw_plugin_api::CiError;
use serde_json::{Map, Value, json};

use crate::cliente::Server;
use crate::saida::refuse;
pub(crate) use crate::saida::{Exit, Refused, Said};

/// How often a command that follows asks again.
const FOLLOW_EVERY: Duration = Duration::from_millis(500);

/// The names of the commands of this module.
pub const COMMANDS: [&str; 8] =
    ["atualizar", "rodar", "status", "log", "resumo", "evidencia", "explicar", "esperar"];
/// How long `esperar` waits when `--prazo` says nothing.
const WAIT_LIMIT: Duration = Duration::from_secs(30 * 60);
/// How long `esperar` keeps asking a server that went quiet, so one that restarts does not end it.
const QUIET_FOR: Duration = Duration::from_secs(30);

fn failed(e: impl std::fmt::Display) -> CiError {
    CiError::failed(e.to_string())
}

/// What the words after a command say: the plain words, and the flags.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Args {
    words: Vec<String>,
    server: Option<String>,
    json: bool,
    params: Vec<(String, String)>,
    priority: Option<i64>,
    wait: bool,
    follow: bool,
    remove: bool,
    look: bool,
    kind: Option<String>,
    description: Option<String>,
    objective: Option<String>,
    on: Option<String>,
    placement: Option<String>,
    limit: Option<Duration>,
    latest: bool,
    /// `evidencia --pr`: the pull request that gets the `resumo.md` as a comment (#1370).
    pr: Option<String>,
}

impl Args {
    fn parse(words: &[String]) -> Result<Self, String> {
        let mut args = Self::default();
        let mut rest = words.iter();
        while let Some(word) = rest.next() {
            let mut value =
                |flag: &str| rest.next().cloned().ok_or_else(|| format!("{flag} precisa de um valor"));
            match word.as_str() {
                "--servidor" => args.server = Some(value("--servidor")?),
                "--format" => match value("--format")?.as_str() {
                    "json" => args.json = true,
                    "text" | "md" => args.json = false,
                    other => return Err(format!("--format aceita json, text ou md, não {other}")),
                },
                "--param" => {
                    let pair = value("--param")?;
                    let (name, value) =
                        pair.split_once('=').ok_or_else(|| format!("--param é NOME=VALOR, não {pair}"))?;
                    args.params.push((name.to_owned(), value.to_owned()));
                }
                "--prioridade" => {
                    args.priority =
                        Some(value("--prioridade")?.parse().map_err(|_| "--prioridade é um número")?);
                }
                "--esperar" => args.wait = true,
                "--seguir" => args.follow = true,
                "--remover" => args.remove = true,
                "--ver" => args.look = true,
                "--tipo" => args.kind = Some(value("--tipo")?),
                "--descricao" => args.description = Some(value("--descricao")?),
                "--objetivo" => args.objective = Some(value("--objetivo")?),
                "--pr" => args.pr = Some(value("--pr")?),
                "--on" => args.on = Some(value("--on")?),
                "--placement" => args.placement = Some(value("--placement")?),
                "--prazo" => {
                    let text = value("--prazo")?;
                    args.limit = Some(
                        crate::drenar::limit(&text)
                            .ok_or_else(|| format!("--prazo: {text} não é um prazo (30m, 90s, 2h)"))?,
                    );
                }
                "--ultimo" => args.latest = true,
                flag if flag.starts_with("--") => return Err(format!("opção desconhecida: {flag}")),
                _ => args.words.push(word.clone()),
            }
        }
        Ok(args)
    }
}

/// Runs `words` when they are one of these commands, writing to `out`; the exit code, or `None`
/// for words that are not these commands. `json` is the `--format json` given before the command.
pub fn run(words: &[String], json: bool, out: &mut dyn Write) -> Option<Result<i32, CiError>> {
    let command = words.first()?;
    // `aplicar` and `credencial` are of the folder of data unless a server is named
    // (`crate::apply`).
    let to_server = matches!(command.as_str(), "aplicar" | "credencial") && crate::apply::to_server(words);
    if !COMMANDS.contains(&command.as_str()) && !to_server {
        return None;
    }
    Some(run_command(command, &words[1..], json, out))
}

fn run_command(command: &str, words: &[String], json: bool, out: &mut dyn Write) -> Result<i32, CiError> {
    let wants_json = json || words.windows(2).any(|pair| pair[0] == "--format" && pair[1] == "json");
    let mut args = match Args::parse(words) {
        Ok(args) => args,
        Err(why) => return refuse(out, &Refused::usage(why), wants_json),
    };
    args.json |= json;
    let server = Server::new(args.server.clone());
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    let said = match (command, words.as_slice()) {
        ("atualizar", []) => atualizar(&server, &args, out),
        ("rodar", [job]) => rodar(&server, job, &args, out),
        // `status --esperar` is `esperar` for whoever already uses `status` (#1160).
        ("status", [job, numbers @ ..]) if args.wait => esperar(&server, job, numbers, &args, out),
        ("status", [job]) => status(&server, job, None, &args, out),
        ("status", [job, number]) => status(&server, job, Some(number), &args, out),
        ("esperar", [job, numbers @ ..]) => esperar(&server, job, numbers, &args, out),
        ("log", [job, number]) => log(&server, job, number, &args, out),
        ("resumo", []) => resumo(&server, &args, out),
        ("resumo", [job]) => resumo_do_build(&server, job, None, &args, out),
        ("resumo", [job, number]) => resumo_do_build(&server, job, Some(number), &args, out),
        ("explicar", [job]) => explicar(&server, job, None, &args, out),
        ("explicar", [job, number]) => explicar(&server, job, Some(number), &args, out),
        ("aplicar", [file]) => aplicar(&server, file, &args, out),
        ("credencial", ["criar", name]) => {
            let mut text = String::new();
            match std::io::Read::read_to_string(&mut std::io::stdin(), &mut text) {
                Ok(_) => credencial_criar(&server, name, &text, &args, out),
                Err(e) => Err(Refused::local(format!("a entrada: {e}"))),
            }
        }
        ("credencial", ["listar"]) => credencial_listar(&server, &args, out),
        ("credencial", ["apagar", name]) => credencial_apagar(&server, name, &args, out),
        ("evidencia", [job, number, folder]) => {
            evidencia(&server, job, number, Path::new(folder), &args, out)
        }
        _ => {
            if args.json {
                return refuse(
                    out,
                    &Refused::usage(format!("{command}: palavras que ele não aceita; veja rpw ajuda")),
                    true,
                );
            }
            writeln!(out, "{}", crate::cli::USAGE).map_err(failed)?;
            return Ok(Exit::Usage.code());
        }
    };
    match said {
        Ok(code) => Ok(code),
        Err(refused) => refuse(out, &refused, args.json),
    }
}

/// The status of a build in its JSON (`succeeded`), in words for people.
fn words(status: &str) -> &str {
    match status {
        "queued" => "na fila",
        "running" => "rodando",
        "succeeded" => "passou",
        "failed" => "falhou",
        "unstable" => "instável",
        "cancelled" => "cancelado",
        "timed_out" => "passou do prazo",
        // The agent of the build went away (#803, phase 3): it ended, neither failed nor cancelled.
        "interrupted" => "interrompido",
        other => other,
    }
}

fn ended(status: &str) -> bool {
    !matches!(status, "queued" | "running" | "")
}

/// How long the stage `name` ran so far, in ms, as the server says in `stage_times`.
fn took_so_far(answer: &Value, name: &str) -> Option<i64> {
    let times = answer.get("stage_times")?.as_array()?;
    let of = times.iter().find(|times| times["stage"] == name)?;
    Some(of.get("end_ms")?.as_i64()? - of.get("start_ms")?.as_i64()?)
}

/// A time in few letters: `42s`, `6m`, `1h05m`.
fn for_long(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    match (s / 3600, s / 60 % 60) {
        (0, 0) => format!("{s}s"),
        (0, m) => format!("{m}m"),
        (h, m) => format!("{h}h{m:02}m"),
    }
}

fn number_of(text: &str) -> Result<u64, Refused> {
    text.parse().map_err(|_| Refused::usage(format!("{text} não é o número de um build")))
}

fn write_json(out: &mut dyn Write, value: &Value) -> Result<(), Refused> {
    writeln!(out, "{value:#}")?;
    Ok(())
}

/// `rodar JOB [--param NOME=VALOR]... [--prioridade N] [--objetivo TEXTO] [--on MAQUINA]
/// [--placement ESTRATEGIA] [--esperar]`. The objective (#1214) says what the build is for; the
/// server refuses one past 200 letters. `--on` and `--placement` (#1216) say where it runs, over
/// what the job says, and the server refuses a machine that can never run it.
fn rodar(server: &Server, job: &str, args: &Args, out: &mut dyn Write) -> Said {
    let parameters: Map<String, Value> =
        args.params.iter().map(|(name, value)| (name.clone(), Value::String(value.clone()))).collect();
    let mut body = json!({ "job": job, "parameters": parameters });
    if let Some(priority) = args.priority {
        body["priority"] = json!(priority);
    }
    if let Some(objective) = &args.objective {
        body["objective"] = json!(objective);
    }
    if let Some(machine) = &args.on {
        body["on"] = json!(machine);
    }
    if let Some(placement) = &args.placement {
        body["placement"] = json!(placement);
    }
    let answer = server.post("/api/ci/run", &body)?;
    let number = answer.get("number").and_then(Value::as_u64).unwrap_or_default();
    if !args.wait {
        if args.json {
            write_json(out, &answer)?;
        } else {
            writeln!(out, "{job} #{number}: pedido")?;
        }
        return Ok(0);
    }
    if !args.json {
        writeln!(out, "{job} #{number}: pedido; seguindo o log")?;
    }
    let status = follow(server, job, number, args.json, out)?;
    if args.json {
        write_json(out, &server.build(job, number)?)?;
    } else {
        writeln!(out, "{job} #{number}: {}", words(&status))?;
    }
    Ok(exit_of(&status))
}

/// `atualizar [--ver] [--esperar]` (#1168): the server updates itself, through its queue, and restarts when
/// nothing else runs. `--ver` only says where it is. Only administrators ask for it; the refusal of the
/// server ends with 4. `--esperar` follows the log of the installer, and ends when it does: the restart
/// comes after, when the builds that run end.
fn atualizar(server: &Server, args: &Args, out: &mut dyn Write) -> Said {
    if args.look {
        let view = server.get("/api/ci/update", &[])?;
        if args.json {
            write_json(out, &view)?;
            return Ok(0);
        }
        writeln!(out, "{}", view["message"].as_str().unwrap_or_default())?;
        for news in view.pointer("/latest/news").and_then(Value::as_array).into_iter().flatten() {
            writeln!(out, "  - {}", news.as_str().unwrap_or_default())?;
        }
        for line in view["log"].as_str().unwrap_or_default().lines() {
            writeln!(out, "  {line}")?;
        }
        return Ok(0);
    }
    let answer = server.post("/api/ci/update", &json!({}))?;
    let job = answer["job"].as_str().unwrap_or(rpw_core::update::JOB).to_owned();
    let number = answer.get("number").and_then(Value::as_u64).unwrap_or_default();
    if !args.wait {
        if args.json {
            write_json(out, &answer)?;
        } else if answer["joined"] == true {
            writeln!(out, "{job} #{number}: já está em andamento")?;
        } else {
            writeln!(out, "{job} #{number}: pedido; o servidor reinicia quando nada mais rodar")?;
        }
        return Ok(0);
    }
    let status = follow(server, &job, number, args.json, out)?;
    if args.json {
        write_json(out, &server.get("/api/ci/update", &[])?)?;
    } else {
        writeln!(out, "{job} #{number}: {}", words(&status))?;
    }
    Ok(exit_of(&status))
}

/// Writes the lines of the log of the build as they come, until it ends; its status. In words, it
/// also says why the build waits, each time the reason changes, and the machine it went to (#1215).
fn follow(
    server: &Server,
    job: &str,
    number: u64,
    json: bool,
    out: &mut dyn Write,
) -> Result<String, Refused> {
    let mut after = 0;
    let mut place = String::new();
    loop {
        // The status first: the lines read after it ended are all of them.
        let build = server.build(job, number)?;
        let status = build.pointer("/build/status").and_then(Value::as_str).unwrap_or_default().to_owned();
        if !json {
            let now = match build.pointer("/waiting/why").and_then(Value::as_str) {
                Some(why) => why.to_owned(),
                None => crate::machines::of_build(&build["build"])
                    .map(|machine| format!("máquina: {}", machine.place()))
                    .unwrap_or_default(),
            };
            if !now.is_empty() && now != place {
                writeln!(out, "{now}")?;
                place = now;
            }
        }
        for line in server.log(job, number, after)? {
            after = line.get("seq").and_then(Value::as_u64).unwrap_or(after).max(after);
            write_line(out, &line, json)?;
        }
        out.flush()?;
        if ended(&status) {
            return Ok(status);
        }
        std::thread::sleep(FOLLOW_EVERY);
    }
}

fn write_line(out: &mut dyn Write, line: &Value, json: bool) -> Result<(), Refused> {
    if json {
        writeln!(out, "{line}")?;
    } else {
        let step = line.get("step").and_then(Value::as_str).unwrap_or_default();
        let text = line.get("text").and_then(Value::as_str).unwrap_or_default();
        writeln!(out, "[{step}] {text}")?;
    }
    Ok(())
}

/// The number of the last build of `job`.
fn last(server: &Server, job: &str) -> Result<u64, Refused> {
    let builds = server.get("/api/ci/builds", &[("job", job.to_owned())])?;
    builds
        .as_array()
        .and_then(|list| list.iter().filter_map(|b| b.get("number").and_then(Value::as_u64)).max())
        .ok_or_else(|| Refused::new(format!("o job {job} ainda não tem builds")))
}

/// `status JOB [NUMERO]`.
fn status(server: &Server, job: &str, number: Option<&&str>, args: &Args, out: &mut dyn Write) -> Said {
    let number = match number {
        Some(text) => number_of(text)?,
        None => last(server, job)?,
    };
    let answer = server.build(job, number)?;
    if args.json {
        write_json(out, &answer)?;
        return Ok(0);
    }
    let build = &answer["build"];
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    writeln!(out, "{job} #{number}: {}", words(&text(build, "status")))?;
    writeln!(out, "causa:       {}", text(build, "cause"))?;
    let objective = match build.get("objective").and_then(Value::as_str) {
        Some(objective) => Some(objective.to_owned()),
        None => job_objective(server, job)?,
    };
    writeln!(out, "objetivo:    {}", objective.as_deref().unwrap_or(rpw_core::NO_OBJECTIVE))?;
    if let Some(actor) = build.get("actor").and_then(Value::as_str) {
        writeln!(out, "pedido por:  {actor}")?;
    }
    if let Some(reason) = build.get("reason").and_then(Value::as_str) {
        writeln!(out, "motivo:      {reason}")?;
    }
    if let (Some(start), Some(end)) =
        (build.get("created_ms").and_then(Value::as_i64), build.get("ended_ms").and_then(Value::as_i64))
    {
        writeln!(out, "duração:     {:.1} s", (end - start) as f64 / 1000.0)?;
    }
    if let Some(why) = answer.pointer("/waiting/why").and_then(Value::as_str) {
        writeln!(out, "espera:      {why}")?;
    }
    // What it gave of the CPU to builds of higher priority beside it (#1438).
    if let Some(gave) = answer.get("yielded").and_then(Value::as_str) {
        writeln!(out, "prioridade:  {gave}")?;
    }
    // Where it goes and when it would end on each machine (#1216). A server older than that does
    // not say it, and the rest of the status is worth as much.
    let query = [("job", job.to_owned()), ("number", number.to_string())];
    let goes = server.get("/api/ci/placement", &query).unwrap_or_default();
    match (crate::machines::of_build(build), goes.get("line").and_then(Value::as_str)) {
        (Some(machine), _) => writeln!(out, "máquina:     {}", machine.words())?,
        (None, Some(line)) => writeln!(out, "máquina:     {line}")?,
        (None, None) => {}
    }
    for line in goes.get("words").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        writeln!(out, "  {line}")?;
    }
    if let Some(parameters) = build.get("parameters").and_then(Value::as_object).filter(|p| !p.is_empty()) {
        let list: Vec<String> = parameters.iter().map(|(name, value)| format!("{name}={value}")).collect();
        writeln!(out, "parâmetros:  {}", list.join(", "))?;
    }
    for stage in answer["stages"].as_array().into_iter().flatten() {
        let name = text(stage, "name");
        match text(stage, "status").as_str() {
            // For how long it runs so far (#1164).
            "running" => {
                let took = took_so_far(&answer, &name).map(|ms| format!("  {}", for_long(ms)));
                writeln!(out, "  {name:<28}running{}", took.unwrap_or_default())?;
            }
            status => writeln!(out, "  {name:<28}{status}")?,
        }
        // What each running step is doing now (#1208).
        for step in stage.get("steps").and_then(Value::as_array).into_iter().flatten() {
            let Some(activity) = step.get("activity") else { continue };
            writeln!(out, "    {}: {}", text(step, "title"), text(activity, "words"))?;
            if let Some(stalled) = activity.get("stalled").and_then(Value::as_str) {
                writeln!(out, "    ⚠ {stalled}")?;
            }
        }
    }
    let usage: Vec<&Value> = answer["usage"].as_array().into_iter().flatten().collect();
    if !usage.is_empty() {
        writeln!(out, "CPU e memória (pico · média · memória pico):")?;
        for step in usage {
            let number = |key: &str| step.get(key).and_then(Value::as_u64).unwrap_or_default();
            writeln!(
                out,
                "  {:<28}{}% · {}% · {}",
                text(step, "step"),
                number("cpu_peak"),
                number("cpu_avg"),
                rpw_plugin_api::memory_words(number("rss_peak"))
            )?;
        }
    }
    for attachment in answer["attachments"].as_array().into_iter().flatten() {
        let size = attachment.get("size").and_then(Value::as_u64).unwrap_or_default();
        writeln!(out, "  anexo {} {} ({size} bytes)", text(attachment, "kind"), text(attachment, "name"))?;
    }
    Ok(0)
}

/// `log JOB NUMERO [--seguir]`. In words, the first line says the machine of the build (#1215).
fn log(server: &Server, job: &str, number: &str, args: &Args, out: &mut dyn Write) -> Said {
    let number = number_of(number)?;
    if args.follow {
        let status = follow(server, job, number, args.json, out)?;
        if !args.json {
            writeln!(out, "{job} #{number}: {}", words(&status))?;
        }
        // It ends with the result of the build, as `rodar --esperar` (#1160).
        return Ok(exit_of(&status));
    }
    let lines = server.log(job, number, 0)?;
    if args.json {
        write_json(out, &Value::Array(lines))?;
    } else {
        if let Some(machine) = crate::machines::of_build(&server.build(job, number)?["build"]) {
            writeln!(out, "máquina: {}", machine.words())?;
        }
        for line in &lines {
            write_line(out, line, false)?;
        }
    }
    Ok(0)
}

/// `resumo`.
/// `resumo JOB [NUMERO]`: the summary of a build for programs and sessions of AI (#941), in
/// Markdown, or in JSON with `--format json`. It ends with 1 when the build failed.
fn resumo_do_build(
    server: &Server,
    job: &str,
    number: Option<&str>,
    args: &Args,
    out: &mut dyn Write,
) -> Said {
    let mut query = vec![("job", job.to_owned())];
    if let Some(number) = number {
        query.push(("number", number_of(number)?.to_string()));
    }
    let summary = server.get("/api/ci/build/summary", &query)?;
    if args.json {
        write_json(out, &summary)?;
    } else {
        query.push(("format", "md".to_owned()));
        let (_, _, bytes) = server.fetch("/api/ci/build/summary", &query)?;
        out.write_all(&bytes)?;
    }
    let status = summary.get("status").and_then(Value::as_str).unwrap_or_default();
    Ok(exit_of(status))
}

/// `esperar JOB N [N…] [--ultimo] [--prazo 30m]` (#1160): waits for the builds to end without
/// following their log, one line each time one changes, and ends with the worst of their results;
/// 8 when the time runs out first. A server that goes quiet is asked again for 30 s before 3.
fn esperar(server: &Server, job: &str, numbers: &[&str], args: &Args, out: &mut dyn Write) -> Said {
    let mut asked: Vec<u64> = numbers.iter().map(|n| number_of(n)).collect::<Result<_, _>>()?;
    if args.latest {
        asked.push(last(server, job)?);
    }
    if asked.is_empty() {
        return Err(Refused::usage("esperar: diga os números dos builds, ou --ultimo"));
    }
    asked.dedup();
    let until = Instant::now() + args.limit.unwrap_or(WAIT_LIMIT);
    let mut seen: Vec<String> = vec![String::new(); asked.len()];
    let mut quiet_since: Option<Instant> = None;
    loop {
        for (index, number) in asked.iter().enumerate() {
            if ended(&seen[index]) {
                continue;
            }
            let build = match server.build(job, *number) {
                Ok(build) => {
                    quiet_since = None;
                    build
                }
                Err(refused) if refused.exit() == Exit::Unreachable => {
                    let since = *quiet_since.get_or_insert_with(Instant::now);
                    if since.elapsed() >= QUIET_FOR {
                        return Err(refused);
                    }
                    continue;
                }
                Err(refused) => return Err(refused),
            };
            let status =
                build.pointer("/build/status").and_then(Value::as_str).unwrap_or_default().to_owned();
            if status != seen[index] {
                if !args.json {
                    writeln!(out, "{job} #{number}: {}", words(&status))?;
                    out.flush()?;
                }
                seen[index] = status;
            }
        }
        if seen.iter().all(|status| ended(status)) {
            break;
        }
        if Instant::now() >= until {
            let running: Vec<String> = asked
                .iter()
                .zip(&seen)
                .filter(|(_, status)| !ended(status))
                .map(|(number, status)| format!("#{number} {}", words(status)))
                .collect();
            return Err(Refused::with(
                Exit::TimedOut,
                format!("o prazo passou e {job} ainda não acabou: {}", running.join(", ")),
            ));
        }
        std::thread::sleep(FOLLOW_EVERY);
    }
    if args.json {
        let builds: Vec<Value> = asked
            .iter()
            .zip(&seen)
            .map(|(number, status)| json!({ "job": job, "number": number, "status": status, "saida": exit_of(status) }))
            .collect();
        write_json(out, &Value::Array(builds))?;
    }
    // The worst: failed, then unstable, then passed.
    let codes: Vec<i32> = seen.iter().map(|status| exit_of(status)).collect();
    let worst = [Exit::BuildFailed, Exit::Unstable].into_iter().find(|exit| codes.contains(&exit.code()));
    Ok(worst.unwrap_or(Exit::Done).code())
}

/// How a command about a build ends by its status: 0 passed or not ended, 7 unstable (#947), 1
/// any other end.
pub(crate) fn exit_of(status: &str) -> i32 {
    match status {
        "unstable" => Exit::Unstable.code(),
        _ if ended(status) && status != "succeeded" => Exit::BuildFailed.code(),
        _ => Exit::Done.code(),
    }
}

/// What `evidencia` downloads, as JSON: for the MCP's `evidencia`.
pub(crate) fn evidencia_json(
    server: &Server,
    job: &str,
    number: u64,
    folder: &Path,
    pr: Option<String>,
) -> Result<Value, Refused> {
    let args = Args { json: true, pr, ..Args::default() };
    let mut said = Vec::new();
    evidencia(server, job, &number.to_string(), folder, &args, &mut said)?;
    serde_json::from_slice(&said).map_err(|e| Refused::local(e.to_string()))
}

/// The objective of `job` as the server says it: its description, or its pipeline's (#1214).
fn job_objective(server: &Server, job: &str) -> Result<Option<String>, Refused> {
    let jobs = server.get("/api/ci/jobs", &[])?;
    Ok(jobs
        .as_array()
        .into_iter()
        .flatten()
        .find(|spec| spec.get("name").and_then(Value::as_str) == Some(job))
        .and_then(|spec| spec.get("objective").or_else(|| spec.get("description")))
        .and_then(Value::as_str)
        .map(str::to_owned))
}

/// A job of `resumo` and of the MCP's `resumo_geral`: its name, what it is for, and its last
/// build with what that was for (#1214).
fn row_of(job: &Value, name: String, latest: Option<&Value>) -> Value {
    let said =
        |value: Option<&Value>| value.and_then(Value::as_str).unwrap_or(rpw_core::NO_OBJECTIVE).to_owned();
    let description = said(job.get("objective").or_else(|| job.get("description")));
    json!({
        "job": name,
        "description": description,
        "last": latest.and_then(|b| b.get("number")).cloned().unwrap_or(Value::Null),
        "status": latest.and_then(|b| b.get("status")).cloned().unwrap_or(Value::Null),
        "objective": latest.map(|b| {
            b.get("objective").and_then(Value::as_str).map_or_else(|| description.clone(), str::to_owned)
        }),
    })
}

/// Every job with its last build, and the queue: what `resumo` shows and the MCP's
/// `resumo_geral` gives.
pub(crate) fn overview(server: &Server) -> Result<Value, Refused> {
    let jobs = server.get("/api/ci/jobs", &[])?;
    let queue = server.get("/api/ci/queue", &[])?;
    let mut rows = Vec::new();
    for job in jobs.as_array().into_iter().flatten() {
        let name = job.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
        let builds = server.get("/api/ci/builds", &[("job", name.clone())])?;
        let latest = builds
            .as_array()
            .and_then(|list| list.iter().max_by_key(|b| b.get("number").and_then(Value::as_u64)))
            .cloned();
        rows.push(row_of(job, name, latest.as_ref()));
    }
    let queue: Vec<Value> = queue
        .as_array()
        .into_iter()
        .flatten()
        .map(|b| {
            json!({
                "job": b.get("job"),
                "number": b.get("number"),
                "status": b.get("status"),
                "objective": b.get("objective"),
                // Why it has not left: that it does not fit, or that the machine is busy (#1162).
                "waiting": b.pointer("/waiting/why"),
            })
        })
        .collect();
    Ok(json!({ "jobs": rows, "queue": queue, "capacity": capacity(server) }))
}

/// How much of each machine its builds take (#1162); `null` in a server that does not say.
pub(crate) fn capacity(server: &Server) -> Value {
    let occupancy = server.get("/api/ci/occupancy", &[]).unwrap_or(Value::Null);
    occupancy.get("capacity").cloned().unwrap_or(Value::Null)
}

/// Asks the explanation of `job` #`number` and waits for it: the server answers `explicando`
/// while the local AI runs past its minute (#1370), and it is asked again until it is kept.
pub(crate) fn explain_and_wait(server: &Server, job: &str, number: u64) -> Result<Value, Refused> {
    let path = format!("/api/ci/build/explain?job={}&number={number}", crate::cliente::encode(job));
    let mut answer = server.post(&path, &json!({}))?;
    let until = std::time::Instant::now() + crate::cliente::EXPLAIN_WAIT;
    while answer.get("estado").and_then(Value::as_str) == Some("explicando") {
        if std::time::Instant::now() > until {
            return Err(Refused::new(format!(
                "a IA local ainda explica {job} #{number}: peça de novo depois (rpw explicar {job} {number})"
            )));
        }
        std::thread::sleep(std::time::Duration::from_secs(3));
        answer = server
            .get("/api/ci/build/explain", &[("job", job.to_owned()), ("number", number.to_string())])?;
    }
    Ok(answer)
}

/// `explicar JOB [NUMERO]`: why the build failed, written by the local AI of the plugin `explain`
/// (#942), kept with the build so it is written once.
fn explicar(server: &Server, job: &str, number: Option<&str>, args: &Args, out: &mut dyn Write) -> Said {
    let number = match number {
        Some(number) => number_of(number)?,
        None => last(server, job)?,
    };
    let answer = explain_and_wait(server, job, number)?;
    if args.json {
        write_json(out, &answer)?;
    } else {
        writeln!(out, "{}", answer.get("texto").and_then(Value::as_str).unwrap_or_default().trim())?;
        let model = answer.get("modelo").and_then(Value::as_str).unwrap_or_default();
        let kept = if answer.get("guardada") == Some(&json!(true)) { ", guardada antes" } else { "" };
        writeln!(out, "({model}{kept})")?;
    }
    Ok(Exit::Done.code())
}

fn resumo(server: &Server, args: &Args, out: &mut dyn Write) -> Said {
    let jobs = server.get("/api/ci/jobs", &[])?;
    let queue = server.get("/api/ci/queue", &[])?;
    let drain = server.get("/api/ci/drain", &[]);
    let mut rows = Vec::new();
    for job in jobs.as_array().into_iter().flatten() {
        let name = job.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
        let builds = server.get("/api/ci/builds", &[("job", name.clone())])?;
        let latest = builds
            .as_array()
            .and_then(|list| list.iter().max_by_key(|b| b.get("number").and_then(Value::as_u64)))
            .cloned();
        rows.push(row_of(job, name, latest.as_ref()));
    }
    if args.json {
        let capacity = capacity(server);
        let drain = match &drain {
            Ok(drain) => drain.clone(),
            Err(refused) => json!({ "unknown": refused.why() }),
        };
        write_json(out, &json!({ "jobs": rows, "queue": queue, "drain": drain, "capacity": capacity }))?;
        return Ok(0);
    }
    if rows.is_empty() {
        writeln!(out, "nenhum job")?;
    }
    // The widest name and two spaces: the job of a branch (`repo/rpw-teste-mundo-real`)
    // passes 32 letters and ran into its number.
    let width =
        rows.iter().map(|row| row["job"].as_str().unwrap_or_default().chars().count()).max().unwrap_or(0) + 2;
    for row in &rows {
        let name = row["job"].as_str().unwrap_or_default();
        match row["last"].as_u64() {
            Some(number) => {
                writeln!(
                    out,
                    "{name:<width$}#{number:<6}{}",
                    words(row["status"].as_str().unwrap_or_default())
                )?;
            }
            None => writeln!(out, "{name:<width$}sem builds")?,
        }
        writeln!(out, "  {}", row["description"].as_str().unwrap_or(rpw_core::NO_OBJECTIVE))?;
    }
    let waiting = queue.as_array().map_or(0, Vec::len);
    writeln!(out, "na fila: {waiting}")?;
    for build in queue.as_array().into_iter().flatten() {
        let (job, number) = (build["job"].as_str().unwrap_or_default(), build["number"].as_u64());
        if let (Some(number), Some(why)) = (number, build.pointer("/waiting/why").and_then(Value::as_str)) {
            writeln!(out, "  {job} #{number}: {why}")?;
        }
    }
    if let Some(line) = drain_line(&drain) {
        writeln!(out, "{line}")?;
    }
    Ok(0)
}

/// The last line of `rpw resumo` about the drain (#1205): the drain when it drains, nothing when it
/// does not or the server is from before #1153 (404), and a refusal said as such, never read as
/// "not draining".
fn drain_line(drain: &Result<Value, Refused>) -> Option<String> {
    match drain {
        Ok(drain) => {
            (drain.get("draining").and_then(Value::as_bool) == Some(true)).then(|| crate::drenar::line(drain))
        }
        Err(refused) if refused.why().starts_with("o servidor respondeu 404") => None,
        Err(refused) => Some(format!("não deu para saber se o servidor drena: {}", refused.why())),
    }
}

/// `aplicar ARQUIVO [--remover] --servidor URL`: the file read here, the `file` of its jobs with
/// it, and the whole sent to `POST /api/ci/config`.
fn aplicar(server: &Server, file: &str, args: &Args, out: &mut dyn Write) -> Said {
    let config = ServerConfig::read(Path::new(file))?;
    let body = serde_json::to_value(&config).map_err(|e| Refused::local(e.to_string()))?;
    let path = if args.remove { "/api/ci/config?remover=1" } else { "/api/ci/config" };
    let answer = server.post(path, &body).map_err(|refused| with_files(refused, &config))?;
    let changes: Vec<String> = answer["changes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    crate::apply::write_changes(out, &changes, args.json)?;
    Ok(0)
}

/// `refused`, with each pipeline the server refused said by its file, which only this machine knows.
fn with_files(refused: Refused, config: &ServerConfig) -> Refused {
    let mut errors: Vec<PipelineError> = serde_json::from_value(refused.errors.clone()).unwrap_or_default();
    if errors.is_empty() {
        return refused;
    }
    for error in &mut errors {
        let job = config.jobs.iter().find(|job| job.name == error.job);
        error.file = job.and_then(|job| job.read_from.clone());
    }
    Refused::new(ApplyError::Pipelines(errors).to_string())
}

/// `credencial criar NOME --tipo TIPO [--descricao TEXTO]`, with the fields in JSON in `text` (the
/// standard input): never in the words of the command, which anyone on the machine reads in `ps`.
fn credencial_criar(server: &Server, name: &str, text: &str, args: &Args, out: &mut dyn Write) -> Said {
    let Some(kind) = &args.kind else {
        return Err(Refused::usage(
            "diga o tipo: --tipo token, user-password, ssh-key ou arquivo".to_owned(),
        ));
    };
    let fields: Value = serde_json::from_str(text).map_err(|_| {
        Refused::usage(
            "os campos vêm em JSON na entrada: echo '{\"token\": \"...\"}' | rpw credencial criar NOME --tipo token --servidor URL"
                .to_owned(),
        )
    })?;
    let mut body = json!({ "name": name, "kind": kind, "fields": fields });
    if let Some(description) = &args.description {
        body["description"] = json!(description);
    }
    let answer = server.post("/api/ci/credentials", &body)?;
    if args.json {
        write_json(out, &answer)?;
    } else {
        let what = if answer["created"] == json!(true) { "guardada" } else { "girada" };
        writeln!(out, "{name}: {what} no cofre de {}, do tipo {kind}", server.base)?;
    }
    Ok(0)
}

/// `credencial listar`: the credentials of the server, with no value.
fn credencial_listar(server: &Server, args: &Args, out: &mut dyn Write) -> Said {
    let list = server.get("/api/ci/credentials", &[])?;
    if args.json {
        write_json(out, &list)?;
        return Ok(0);
    }
    let all = list.as_array().cloned().unwrap_or_default();
    if all.is_empty() {
        writeln!(out, "nenhuma credencial")?;
    }
    for credential in all {
        let text = |field: &str| credential.get(field).and_then(Value::as_str).unwrap_or_default().to_owned();
        let used: Vec<String> = credential["used_by"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let used = if used.is_empty() { String::new() } else { format!("  usada por: {}", used.join(", ")) };
        writeln!(out, "{:<24}{:<16}{}{used}", text("name"), text("kind"), text("description"))?;
    }
    Ok(0)
}

/// `credencial apagar NOME`: revoked on the server.
fn credencial_apagar(server: &Server, name: &str, args: &Args, out: &mut dyn Write) -> Said {
    let answer = server.delete("/api/ci/credentials", &[("name", name.to_owned())])?;
    if args.json {
        write_json(out, &answer)?;
    } else {
        writeln!(out, "{name}: revogada e apagada em {}", server.base)?;
    }
    Ok(0)
}

/// Where the artifact `name` goes in `folder`: refused when it would leave it.
fn inside(folder: &Path, name: &str) -> Option<PathBuf> {
    let relative = Path::new(name);
    let safe = relative.components().all(|part| matches!(part, Component::Normal(_)));
    (safe && !name.is_empty()).then(|| folder.join(relative))
}

/// Puts `summary` on the pull request `pr` (its URL, or its number in the repository of this
/// folder) as a comment, with the `gh` signed in on this machine (#1370); the URL of the comment.
fn comment_on_pr(pr: &str, summary: &Path) -> Result<String, Refused> {
    let file = summary.display().to_string();
    let said = ravenrs_process::Spec::new("gh")
        .args(["pr", "comment", pr, "--body-file", file.as_str()])
        .output()
        .map_err(|_| {
            Refused::local("não achei o gh no PATH: instale e entre com gh auth login".to_owned())
        })?;
    if said.end != ravenrs_process::End::Code(0) {
        return Err(Refused::local(format!("o gh não comentou no PR {pr}: {}", said.stderr.join(" "))));
    }
    Ok(said
        .stdout
        .iter()
        .rev()
        .find(|line| line.starts_with("http"))
        .cloned()
        .unwrap_or_else(|| pr.to_owned()))
}

/// `evidencia JOB NUMERO PASTA [--pr URL|NUMERO]`.
pub(crate) fn evidencia(
    server: &Server,
    job: &str,
    number: &str,
    folder: &Path,
    args: &Args,
    out: &mut dyn Write,
) -> Said {
    let number = number_of(number)?;
    let list = server.get("/api/ci/artifacts", &[("job", job.to_owned()), ("number", number.to_string())])?;
    std::fs::create_dir_all(folder)?;
    let mut kept = Vec::new();
    for artifact in list.as_array().into_iter().flatten() {
        let name = artifact.get("name").and_then(Value::as_str).unwrap_or_default();
        let id = artifact.get("id").and_then(Value::as_i64).unwrap_or_default();
        let Some(path) = inside(folder, name) else {
            writeln!(out, "pulado: {name} sairia da pasta")?;
            continue;
        };
        let (_, _, bytes) = server.fetch("/api/ci/artifact", &[("id", id.to_string())])?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, &bytes)?;
        kept.push(json!({ "name": name, "path": path.display().to_string(), "size": bytes.len() }));
    }
    let lines = server.log(job, number, 0)?;
    let text: String = lines
        .iter()
        .map(|line| {
            format!(
                "[{}] {}\n",
                line.get("step").and_then(Value::as_str).unwrap_or_default(),
                line.get("text").and_then(Value::as_str).unwrap_or_default()
            )
        })
        .collect();
    let log_path = folder.join("log.txt");
    std::fs::write(&log_path, text)?;
    // The summary beside them: what goes with a pull request (#941).
    let summary_path = folder.join("resumo.md");
    let query = [("job", job.to_owned()), ("number", number.to_string()), ("format", "md".to_owned())];
    let (_, _, summary) = server.fetch("/api/ci/build/summary", &query)?;
    std::fs::write(&summary_path, summary)?;
    let commented = match &args.pr {
        Some(pr) => Some(comment_on_pr(pr, &summary_path)?),
        None => None,
    };
    if args.json {
        write_json(
            out,
            &json!({ "artifacts": kept, "log": log_path.display().to_string(), "resumo": summary_path.display().to_string(), "comentario": commented }),
        )?;
    } else {
        if let Some(url) = &commented {
            writeln!(out, "resumo.md comentado no PR: {url}")?;
        }
        for item in &kept {
            writeln!(out, "{} ({} bytes)", item["path"].as_str().unwrap_or_default(), item["size"])?;
        }
        writeln!(out, "{} ({} linhas)", log_path.display(), lines.len())?;
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cliente::encode;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn the_flags_go_anywhere_after_the_command() {
        let args = Args::parse(&words(&[
            "demo",
            "--param",
            "ALVO=x=y",
            "--servidor",
            "http://h:1",
            "--format",
            "json",
            "--esperar",
        ]))
        .expect("reads");
        assert_eq!(args.words, ["demo"]);
        assert_eq!(args.params, [("ALVO".to_owned(), "x=y".to_owned())]);
        assert_eq!(args.server.as_deref(), Some("http://h:1"));
        assert!(args.json && args.wait);
        assert!(Args::parse(&words(&["--param", "sem-igual"])).is_err());
        assert!(Args::parse(&words(&["--inventado"])).is_err());
        assert!(run(&words(&["plugins", "listar"]), false, &mut Vec::new()).is_none(), "not one of these");
    }

    #[test]
    fn a_job_with_a_slash_and_a_name_that_would_leave_the_folder() {
        assert_eq!(encode("apps/site ç"), "apps%2Fsite%20%C3%A7");
        let folder = Path::new("/ev");
        assert_eq!(inside(folder, "saida/a.txt"), Some(PathBuf::from("/ev/saida/a.txt")));
        assert_eq!(inside(folder, "../fora.txt"), None);
        assert_eq!(inside(folder, "/etc/passwd"), None);
        assert_eq!(inside(folder, ""), None);
    }

    #[test]
    fn a_running_stage_says_for_how_long_in_few_letters() {
        for (ms, said) in [(-5, "0s"), (42_900, "42s"), (6 * 60_000, "6m"), (65 * 60_000, "1h05m")] {
            assert_eq!(for_long(ms), said);
        }
        let answer = json!({ "stage_times": [{ "stage": "xtask", "start_ms": 1_000, "end_ms": 4_000 }] });
        assert_eq!(took_so_far(&answer, "xtask"), Some(3_000));
        assert_eq!(took_so_far(&answer, "Conferir"), None);
    }

    #[test]
    fn the_summary_says_the_drain_and_says_when_it_could_not_know() {
        let draining = json!({ "draining": true, "running": [], "queued": 2, "now_ms": 0 });
        assert_eq!(drain_line(&Ok(draining)).as_deref(), Some("drenando: nada rodando, 2 na fila"));
        assert_eq!(drain_line(&Ok(json!({ "draining": false }))), None);
        let old = Refused::new("o servidor respondeu 404: não há /api/ci/drain");
        assert_eq!(drain_line(&Err(old)), None, "a server from before the drain");
        let denied = Refused::with(Exit::Denied, "o servidor não aceitou o RPW_TOKEN; confira a chave");
        assert_eq!(
            drain_line(&Err(denied)).as_deref(),
            Some(
                "não deu para saber se o servidor drena: o servidor não aceitou o RPW_TOKEN; confira a chave"
            )
        );
    }
}
