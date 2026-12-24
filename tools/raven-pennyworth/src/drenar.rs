//! `rpw drenar` (#1153): stop handing out builds and wait for the ones running to end, so an
//! upgrade or a restart never kills a build in the middle.
//!
//! # Its role
//!
//! Whoever updates the server (by hand, or the `%pre` of the RPM) asks it to drain first. The
//! server keeps taking requests into the queue, but no build starts, neither on its executors nor
//! on its agents; `rpw drenar` waits until the builds running end, saying what is left, and
//! returns. `--cancelar` sends the queue on again.
//!
//! # How it works
//!
//! - **By the API** (the default): `POST /api/ci/drain` with `{"on": true}` (only for
//!   administrators: 403, exit 4, otherwise), then `GET /api/ci/drain` every second until nothing
//!   runs. The server and the token are those of the other remote commands (`--servidor`,
//!   `RPW_SERVIDOR`, `RPW_TOKEN`).
//! - **On the machine** (`--local`, as the owner of the data or root, with no token): it writes
//!   the mark `<dados>/drenando` the server reads, and follows the report the server writes beside
//!   it every second while it drains (`<dados>/drenando.json`). With no server running on the
//!   folder there is nothing to drain: it says so and ends well.
//! - **The time limit** is `--prazo` (`30m`, `90s`, `2h`; 30 minutes unless said). Past it, it
//!   ends with an error that names the builds still running, which go on, and the server stays
//!   draining: whoever asked decides to wait more or `--cancelar`.

use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use rpw_plugin_api::CiError;
use serde_json::{Value, json};

use crate::cliente::Server;
use crate::saida::{Exit, Refused, refuse};

/// The report the server writes while it drains, beside the mark.
pub const REPORT_FILE: &str = "drenando.json";
/// How long it waits unless told.
const DEFAULT_LIMIT: Duration = Duration::from_secs(30 * 60);
/// How often it looks again.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How often the line of the drain is written again when nothing changed, to show it is alive.
const ALIVE_EVERY: Duration = Duration::from_secs(30);
/// How long `--local` waits for the first report of a server that is running.
const FIRST_REPORT: Duration = Duration::from_secs(10);

/// A time limit in words: `90s`, `30m`, `2h`, or a number of seconds.
pub(crate) fn limit(text: &str) -> Option<Duration> {
    let text = text.trim();
    let (number, unit) = match text.char_indices().last()? {
        (at, 's') => (&text[..at], 1),
        (at, 'm') => (&text[..at], 60),
        (at, 'h') => (&text[..at], 3600),
        _ => (text, 1),
    };
    number.parse::<u64>().ok().map(|n| Duration::from_secs(n * unit))
}

/// What the words after `drenar` say.
#[derive(Debug, PartialEq, Eq)]
struct Asked {
    local: bool,
    cancel: bool,
    limit: Duration,
    server: Option<String>,
    json: bool,
}

fn parse(words: &[String]) -> Result<Asked, String> {
    let mut asked = Asked { local: false, cancel: false, limit: DEFAULT_LIMIT, server: None, json: false };
    let mut rest = words.iter();
    while let Some(word) = rest.next() {
        match word.as_str() {
            "--local" => asked.local = true,
            "--cancelar" => asked.cancel = true,
            "--prazo" => {
                let text = rest.next().ok_or("--prazo precisa de um valor: 30m, 90s, 2h")?;
                asked.limit =
                    limit(text).ok_or_else(|| format!("--prazo: {text} não é um prazo (30m, 90s, 2h)"))?;
            }
            "--servidor" => {
                asked.server = Some(rest.next().ok_or("--servidor precisa de um endereço")?.clone())
            }
            "--format" => asked.json = rest.next().is_some_and(|f| f == "json"),
            other => return Err(format!("drenar: não aceita {other}")),
        }
    }
    Ok(asked)
}

/// The builds of a report, in words: `termostato/varredura #9, há 2m10s`.
fn running_words(report: &Value) -> Vec<String> {
    let now = report.get("now_ms").and_then(Value::as_i64).unwrap_or(0);
    report
        .get("running")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|build| {
            let job = build.get("job").and_then(Value::as_str).unwrap_or("?");
            let number = build.get("number").and_then(Value::as_u64).unwrap_or(0);
            let since = build.get("since_ms").and_then(Value::as_i64).unwrap_or(now);
            let secs = ((now - since).max(0) / 1000) as u64;
            format!("{job} #{number}, há {}m{:02}s", secs / 60, secs % 60)
        })
        .collect()
}

/// `drenando: 1 build rodando (…), 4 na fila`.
pub(crate) fn line(report: &Value) -> String {
    let running = running_words(report);
    let queued = report.get("queued").and_then(Value::as_u64).unwrap_or(0);
    if running.is_empty() {
        format!("drenando: nada rodando, {queued} na fila")
    } else {
        format!("drenando: {} build(s) rodando ({}), {queued} na fila", running.len(), running.join("; "))
    }
}

/// What the line of a report says apart from the time: the builds running and the queue. The line
/// is written again when this changes, not each second its "há 2m10s" does (#1205).
fn what_changes(report: &Value) -> String {
    let running: Vec<String> = report
        .get("running")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|build| {
            format!("{}#{}", build["job"].as_str().unwrap_or("?"), build["number"].as_u64().unwrap_or(0))
        })
        .collect();
    format!("{} | {}", running.join(" "), report.get("queued").and_then(Value::as_u64).unwrap_or(0))
}

fn none_running(report: &Value) -> bool {
    report.get("running").and_then(Value::as_array).is_none_or(Vec::is_empty)
}

/// `rpw drenar …`; the exit code.
pub fn run(data: &Path, words: &[String], json: bool, out: &mut dyn Write) -> Result<i32, CiError> {
    let asked = match parse(words) {
        Ok(asked) => asked,
        Err(why) => return refuse(out, &Refused::usage(why), json),
    };
    let json = json || asked.json;
    let said = if asked.local { local(data, &asked, out) } else { remote(&asked, out) };
    match said {
        Ok(code) => Ok(code),
        Err(refused) => refuse(out, &refused, json),
    }
}

fn io(e: std::io::Error) -> Refused {
    Refused::local(e.to_string())
}

fn remote(asked: &Asked, out: &mut dyn Write) -> Result<i32, Refused> {
    let server = Server::new(asked.server.clone());
    let _ = server.post("/api/ci/drain", &json!({ "on": !asked.cancel }))?;
    if asked.cancel {
        writeln!(out, "o servidor parou de drenar: a fila volta a andar").map_err(io)?;
        return Ok(Exit::Done.code());
    }
    wait(asked, out, || server.get("/api/ci/drain", &[]))
}

fn local(data: &Path, asked: &Asked, out: &mut dyn Write) -> Result<i32, Refused> {
    let mark = data.join(rpw_core::DRAIN_FILE);
    let report_file = data.join(REPORT_FILE);
    if asked.cancel {
        match std::fs::remove_file(&mark) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(io(e)),
            _ => {}
        }
        writeln!(out, "o servidor parou de drenar: a fila volta a andar").map_err(io)?;
        return Ok(Exit::Done.code());
    }
    // With no server on the folder there is nothing running to wait for.
    if let Ok(lock) = rpw_core::backup::ServerLock::take(data) {
        drop(lock);
        writeln!(out, "nenhum servidor no ar em {}: nada a drenar", data.display()).map_err(io)?;
        return Ok(Exit::Done.code());
    }
    let _ = std::fs::remove_file(&report_file);
    std::fs::write(&mark, b"drenando\n").map_err(|e| Refused::local(format!("{}: {e}", mark.display())))?;
    let asked_at = Instant::now();
    wait(asked, out, || match std::fs::read(&report_file) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|e| Refused::local(format!("{}: {e}", report_file.display()))),
        // The server writes the first report within a second of seeing the mark; an old server
        // that does not know the mark never writes one, and nothing it runs is waited for.
        Err(_) if asked_at.elapsed() < FIRST_REPORT => Ok(json!({ "pending": true })),
        Err(_) => Err(Refused::local(format!(
            "o servidor não respondeu à marca {} em {} s: é anterior à drenagem (#1153)?",
            mark.display(),
            FIRST_REPORT.as_secs()
        ))),
    })
}

/// Follows `read` until nothing runs or the time limit passes.
fn wait(
    asked: &Asked,
    out: &mut dyn Write,
    mut read: impl FnMut() -> Result<Value, Refused>,
) -> Result<i32, Refused> {
    let until = Instant::now() + asked.limit;
    let mut last = String::new();
    let mut written = Instant::now();
    loop {
        let report = read()?;
        if report.get("pending").is_none() {
            if none_running(&report) {
                let queued = report.get("queued").and_then(Value::as_u64).unwrap_or(0);
                writeln!(out, "drenado: nada rodando, {queued} na fila esperando; nenhum build novo começa")
                    .map_err(io)?;
                return Ok(Exit::Done.code());
            }
            let now = what_changes(&report);
            if now != last || written.elapsed() >= ALIVE_EVERY {
                writeln!(out, "{}", line(&report)).map_err(io)?;
                last = now;
                written = Instant::now();
            }
            if Instant::now() >= until {
                return Err(Refused::with(
                    Exit::Refused,
                    format!(
                        "o prazo de {} s passou e ainda roda: {}. O servidor continua drenando; espere mais ou rpw drenar --cancelar",
                        asked.limit.as_secs(),
                        running_words(&report).join("; ")
                    ),
                ));
            }
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_limit_reads_in_seconds_minutes_and_hours() {
        assert_eq!(limit("90s"), Some(Duration::from_secs(90)));
        assert_eq!(limit("30m"), Some(Duration::from_secs(1800)));
        assert_eq!(limit("2h"), Some(Duration::from_secs(7200)));
        assert_eq!(limit("45"), Some(Duration::from_secs(45)));
        assert_eq!(limit("dez"), None);
    }

    #[test]
    fn the_line_says_what_runs_and_for_how_long() {
        let report = json!({
            "draining": true,
            "running": [{ "job": "termostato/varredura", "number": 9, "since_ms": 0 }],
            "queued": 4,
            "now_ms": 130_000,
        });
        assert_eq!(
            line(&report),
            "drenando: 1 build(s) rodando (termostato/varredura #9, há 2m10s), 4 na fila"
        );
    }

    #[test]
    fn the_line_is_written_again_when_what_runs_changes_not_when_the_time_does() {
        let asked = Asked { local: false, cancel: false, limit: DEFAULT_LIMIT, server: None, json: false };
        let report = |now_ms: i64, queued: u64, running: bool| {
            let running =
                if running { json!([{ "job": "loja", "number": 3, "since_ms": 0 }]) } else { json!([]) };
            json!({ "draining": true, "running": running, "queued": queued, "now_ms": now_ms })
        };
        let mut reports = vec![
            report(1_000, 2, true),
            report(2_000, 2, true),
            report(3_000, 1, true),
            report(4_000, 1, false),
        ]
        .into_iter();
        let mut out = Vec::new();
        let code = wait(&asked, &mut out, || Ok(reports.next().expect("a report"))).ok().expect("ends");
        assert_eq!(code, Exit::Done.code());
        let said = String::from_utf8(out).expect("words");
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(lines.len(), 3, "the second second says nothing new: {said}");
        assert!(lines[0].ends_with("2 na fila") && lines[1].ends_with("1 na fila"), "{said}");
        assert!(lines[2].starts_with("drenado:"), "{said}");
    }

    #[test]
    fn a_wrong_word_is_refused() {
        assert!(parse(&["--prazo".to_owned(), "x".to_owned()]).is_err());
        assert!(parse(&["--nada".to_owned()]).is_err());
        let asked = parse(&["--local".to_owned(), "--prazo".to_owned(), "10s".to_owned()]).expect("reads");
        assert!(asked.local);
        assert_eq!(asked.limit, Duration::from_secs(10));
    }
}
