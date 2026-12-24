//! `rpw avisos`: the builds that broke, told to a session of AI that did not wait for them
//! (#1370).
//!
//! # Its role
//!
//! A session asks for a build and goes on with something else; a cron breaks at night. Before
//! this, who found the failure was a person, in the panel. Now the plugin `raven-pennyworth` of
//! Claude Code runs `rpw avisos --hook` before each message of the person (`UserPromptSubmit`),
//! and what broke since the last message comes into the session with the start of its summary.
//!
//! # How it works
//!
//! - **What is a warning:** the last build of a job, on this server or on one it reads
//!   (`remote_servers`, through `GET /api/ci/remote`), that ended `failed`, `timed_out` or
//!   `interrupted` after the last time this session was told. A job whose newer build passed is no
//!   warning any more: it was mended.
//! - **Since when:** the moment the session was last told, kept in
//!   `~/.rpw/avisos/<sessão>` with the time of the server; a session told for the first time
//!   sees the last `--horas` hours (12 unless said). With no session, every time.
//! - **What it says:** for each failure (up to [`MOST_DETAILED`] with detail), the job, the
//!   number, the server, the stage and step that failed and the last lines of the summary, and how
//!   to read the whole summary with the MCP (`build`, with `servidor` when it is another).
//! - **As a hook** (`--hook`) it reads the event of Claude Code on its input (`session_id`) and
//!   answers `hookSpecificOutput.additionalContext`, or nothing when nothing broke. It never stops
//!   a message: a server down, a key missing, anything wrong ends with 0 and says nothing.
//! - **On the terminal**, `rpw avisos [--sessao ID] [--horas N] [--format json]` says the same.

use std::io::{Read, Write};
use std::path::PathBuf;

use rpw_plugin_api::CiError;
use serde_json::{Value, json};

use crate::cliente::Server;
use crate::saida::{Exit, Refused};

/// How many failures come with their stage, step and last lines; the others only by name.
const MOST_DETAILED: usize = 3;
/// How many of the last lines of a failed step come with it.
const TAIL_LINES: usize = 6;
/// How far back a session told for the first time looks, unless said.
const FIRST_HOURS: u64 = 12;
/// The statuses of a build that broke.
const BROKE: [&str; 3] = ["failed", "timed_out", "interrupted"];

fn failed(e: impl std::fmt::Display) -> CiError {
    CiError::failed(e.to_string())
}

/// A build that broke and is still the last of its job.
#[derive(Debug, Clone, PartialEq)]
struct Broken {
    /// The other server it is on; none for this one.
    server: Option<String>,
    job: String,
    number: u64,
    status: String,
    ended_ms: i64,
    objective: Option<String>,
}

/// Runs `words` when they are `avisos`; the exit code, or `None` for other words.
pub fn run(words: &[String], json: bool, out: &mut dyn Write) -> Option<Result<i32, CiError>> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let ["avisos", rest @ ..] = words.as_slice() else { return None };
    let flag = |name: &str| rest.iter().position(|w| *w == name).and_then(|at| rest.get(at + 1)).copied();
    let json = json || flag("--format") == Some("json");
    let hours = flag("--horas").and_then(|h| h.parse().ok()).unwrap_or(FIRST_HOURS);
    let server = Server::new(flag("--servidor").map(str::to_owned));
    if rest.contains(&"--hook") {
        // A hook never stops the person's message: whatever goes wrong, nothing is said.
        let _ = hook(&server, hours, out);
        return Some(Ok(Exit::Done.code()));
    }
    let session = flag("--sessao").map(str::to_owned);
    Some(terminal(&server, session.as_deref(), hours, json, out))
}

/// Where the moment a session was last told is kept.
fn mark_file(session: &str) -> PathBuf {
    let safe: String = session
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    crate::versao::APP.home().join("avisos").join(safe)
}

fn last_told(session: Option<&str>) -> Option<i64> {
    let text = std::fs::read_to_string(mark_file(session?)).ok()?;
    text.trim().parse().ok()
}

fn mark_told(session: Option<&str>, at_ms: i64) -> Result<(), CiError> {
    let Some(session) = session else { return Ok(()) };
    let file = mark_file(session);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    std::fs::write(file, at_ms.to_string()).map_err(failed)
}

/// The builds that broke after `since_ms` and are the last of their jobs, on this server and on
/// each it reads; and the time of the server now.
fn broken(server: &Server, since_ms: Option<i64>, hours: u64) -> Result<(Vec<Broken>, i64), Refused> {
    let own = server.get("/api/ci/history", &[("limit", "200".to_owned())])?;
    let now = own["now_ms"].as_i64().unwrap_or_default();
    let since =
        since_ms.unwrap_or_else(|| now.saturating_sub(i64::try_from(hours * 3_600_000).unwrap_or(i64::MAX)));
    let mut found = last_broken(None, &own, since);
    let fleet = server.get(rpw_core::fleet::FLEET_PATH, &[]).unwrap_or(Value::Null);
    for name in fleet["servers"].as_array().into_iter().flatten().filter_map(|s| s["name"].as_str()) {
        let through = Server::new(Some(server.base.clone())).through(Some(name.to_owned()));
        // A server that does not answer warns of nothing: its failures come when it answers.
        if let Ok(there) = through.get("/api/ci/history", &[("limit", "200".to_owned())]) {
            found.extend(last_broken(Some(name), &there, since));
        }
    }
    found.sort_by_key(|b| std::cmp::Reverse(b.ended_ms));
    Ok((found, now))
}

/// Of the `history` of one server, the last build of each job when it broke after `since`.
fn last_broken(server: Option<&str>, history: &Value, since: i64) -> Vec<Broken> {
    let mut last: std::collections::BTreeMap<&str, &Value> = std::collections::BTreeMap::new();
    for build in history["builds"].as_array().into_iter().flatten() {
        let Some(job) = build["job"].as_str() else { continue };
        let number = build["number"].as_u64().unwrap_or_default();
        let newer = last.get(job).is_none_or(|kept| kept["number"].as_u64().unwrap_or_default() < number);
        if newer {
            last.insert(job, build);
        }
    }
    last.into_iter()
        .filter_map(|(job, build)| {
            let status = build["status"].as_str()?;
            let ended_ms = build["ended_ms"].as_i64()?;
            (BROKE.contains(&status) && ended_ms > since).then(|| Broken {
                server: server.map(str::to_owned),
                job: job.to_owned(),
                number: build["number"].as_u64().unwrap_or_default(),
                status: status.to_owned(),
                ended_ms,
                objective: build["objective"].as_str().map(str::to_owned),
            })
        })
        .collect()
}

/// The words of a status that broke.
fn status_words(status: &str) -> &'static str {
    match status {
        "timed_out" => "passou do prazo",
        "interrupted" => "foi interrompido (o agente sumiu)",
        _ => "falhou",
    }
}

/// What is said of `build`: its name, and with `detail`, the stage, the step and the last lines.
fn told(server: &Server, build: &Broken, detail: bool) -> Value {
    let mut said = json!({
        "job": build.job,
        "numero": build.number,
        "servidor": build.server,
        "estado": build.status,
        "objetivo": build.objective,
        "terminou_ms": build.ended_ms,
    });
    if detail {
        let through = Server::new(Some(server.base.clone())).through(build.server.clone());
        let query = [("job", build.job.clone()), ("number", build.number.to_string())];
        if let Ok(summary) = through.get("/api/ci/build/summary", &query) {
            let tail: Vec<Value> = summary
                .pointer("/failed/tail")
                .and_then(Value::as_array)
                .map(|lines| lines.iter().rev().take(TAIL_LINES).rev().cloned().collect())
                .unwrap_or_default();
            said["estagio"] = summary.pointer("/failed/stage").cloned().unwrap_or(Value::Null);
            said["passo"] = summary.pointer("/failed/step").cloned().unwrap_or(Value::Null);
            said["ultimas_linhas"] = json!(tail);
        }
    }
    said
}

/// The text a session reads, from the warnings of [`told`].
fn text_of(warnings: &[Value]) -> String {
    let mut text = format!(
        "Raven Pennyworth: {} build(s) quebrado(s) desde a última mensagem (rpw avisos).\n",
        warnings.len()
    );
    for warning in warnings {
        let job = warning["job"].as_str().unwrap_or_default();
        let number = warning["numero"].as_u64().unwrap_or_default();
        let at = warning["servidor"].as_str().map(|s| format!(" no servidor {s}")).unwrap_or_default();
        let how = status_words(warning["estado"].as_str().unwrap_or_default());
        text.push_str(&format!("- {job} #{number}{at} {how}"));
        if let Some(objective) = warning["objetivo"].as_str() {
            text.push_str(&format!(" ({objective})"));
        }
        if let (Some(stage), Some(step)) = (warning["estagio"].as_str(), warning["passo"].as_str()) {
            text.push_str(&format!(": estágio {stage}, passo {step}"));
        }
        text.push('\n');
        for line in warning["ultimas_linhas"].as_array().into_iter().flatten() {
            let line = line.as_str().map_or_else(|| line.to_string(), str::to_owned);
            text.push_str(&format!("    | {line}\n"));
        }
    }
    text.push_str(
        "O resumo inteiro: ferramenta build do MCP rpw (job, numero e, quando é de outro servidor, servidor). \
         Diga à pessoa o que quebrou antes de seguir, se tiver relação com o trabalho.\n",
    );
    text
}

/// The warnings for `session` since it was last told, marked as told.
fn warnings(server: &Server, session: Option<&str>, hours: u64) -> Result<Vec<Value>, Refused> {
    let (found, now) = broken(server, last_told(session), hours)?;
    let said: Vec<Value> =
        found.iter().enumerate().map(|(n, build)| told(server, build, n < MOST_DETAILED)).collect();
    mark_told(session, now).map_err(|e| Refused::local(e.to_string()))?;
    Ok(said)
}

fn hook(server: &Server, hours: u64, out: &mut dyn Write) -> Result<(), CiError> {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).map_err(failed)?;
    let event: Value = serde_json::from_str(&input).unwrap_or(Value::Null);
    let session = event["session_id"].as_str().filter(|s| !s.is_empty());
    let name = event["hook_event_name"].as_str().unwrap_or("UserPromptSubmit");
    let said = warnings(server, session, hours).map_err(|e| failed(e.to_json()))?;
    if said.is_empty() {
        return Ok(());
    }
    let answer =
        json!({ "hookSpecificOutput": { "hookEventName": name, "additionalContext": text_of(&said) } });
    writeln!(out, "{answer}").map_err(failed)
}

fn terminal(
    server: &Server,
    session: Option<&str>,
    hours: u64,
    json: bool,
    out: &mut dyn Write,
) -> Result<i32, CiError> {
    match warnings(server, session, hours) {
        Ok(said) if json => {
            writeln!(out, "{}", json!({ "avisos": said })).map_err(failed)?;
            Ok(Exit::Done.code())
        }
        Ok(said) if said.is_empty() => {
            writeln!(out, "nada quebrou").map_err(failed)?;
            Ok(Exit::Done.code())
        }
        Ok(said) => {
            write!(out, "{}", text_of(&said)).map_err(failed)?;
            Ok(Exit::Done.code())
        }
        Err(refused) => {
            if json {
                writeln!(out, "{}", refused.to_json()).map_err(failed)?;
            } else {
                writeln!(out, "{}", refused.to_json()["mensagem"].as_str().unwrap_or_default())
                    .map_err(failed)?;
            }
            Ok(refused.to_json()["saida"].as_i64().and_then(|c| i32::try_from(c).ok()).unwrap_or(1))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_build_of_a_job_warns_and_only_when_it_broke_after_the_mark() {
        let history = json!({ "builds": [
            { "job": "a", "number": 2, "status": "succeeded", "ended_ms": 50 },
            { "job": "a", "number": 1, "status": "failed", "ended_ms": 40 },
            { "job": "b", "number": 7, "status": "failed", "ended_ms": 60, "objective": "a loja" },
            { "job": "c", "number": 3, "status": "timed_out", "ended_ms": 10 },
            { "job": "d", "number": 1, "status": "running" },
        ]});
        let found = last_broken(Some("fedora"), &history, 20);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].job.as_str(), found[0].number), ("b", 7));
        assert_eq!(found[0].server.as_deref(), Some("fedora"));
        assert_eq!(last_broken(None, &history, 0).len(), 2, "c too, from the start");
    }

    #[test]
    fn the_text_says_the_server_the_step_and_the_last_lines() {
        let said = [json!({
            "job": "loja/testes", "numero": 9, "servidor": "fedora", "estado": "failed",
            "objetivo": "o caixa", "estagio": "Testa", "passo": "s2", "ultimas_linhas": ["erro: caixa"],
        })];
        let text = text_of(&said);
        assert!(
            text.contains("- loja/testes #9 no servidor fedora falhou (o caixa): estágio Testa, passo s2"),
            "{text}"
        );
        assert!(text.contains("    | erro: caixa"), "{text}");
    }

    #[test]
    fn a_session_name_never_leaves_the_folder() {
        let file = mark_file("../../etc/x");
        assert_eq!(file.file_name().and_then(|n| n.to_str()), Some("______etc_x"));
    }
}
