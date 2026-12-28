//! `rpw machines`: the machines of the fleet, as the server sees them (#1215).
//!
//! # Its role
//!
//! With one server and an agent on each machine, who asks for a build wants to know where it can
//! run now, and why it waits when it does. The panel shows it; this says the same in the terminal,
//! and in JSON for programs.
//!
//! # How it works
//!
//! The server (`--servidor URL` or `RPW_SERVIDOR`, the key in `RPW_TOKEN`) does the work:
//!
//! | Words | Route | Who |
//! |---|---|---|
//! | `machines` | `GET /api/ci/machines` | who may enter |
//! | `machines check` | `POST /api/ci/machines/check` | an administrator |
//! | `machines pause NAME --for 30m` (or `--until 18:00`) | `POST /api/ci/agents/NAME/pause` | an administrator |
//! | `machines off NAME`, `maintenance NAME`, `resume NAME` | `POST /api/ci/agents/NAME/…` | an administrator |
//!
//! `check` goes through the server and not through this terminal because the keys of the SSH and
//! the way to each machine are the server's: what counts is what it reaches. It tries each machine
//! of each template, and ends with 1 when one of them would not take a build.
//!
//! With `--json` (or `--format json`) the answer of the server comes out whole, the same the tool
//! `machines` of the MCP gives.

use std::io::Write;

use rpw_core::agents::{BuildMachine, MachineHeld, time_of};
use rpw_core::fleet::{FleetMachine, MachineBuild, MachineCheck, MachineKind, span};
use rpw_plugin_api::{CiError, memory_words};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::cliente::{Server, encode};
use crate::saida::{Exit, Refused, Said, refuse};

const USAGE: &str = "uso: rpw machines [check | pause NOME --for 30m | off NOME | maintenance NOME | resume NOME] [--until HH:MM] [--reason TEXTO] [--cancel-running] [--json] [--servidor URL]";

/// Runs `words` when they are of the machines; `None` for any other command.
pub fn run(words: &[String], json: bool, out: &mut dyn Write) -> Option<Result<i32, CiError>> {
    if words.first()? != "machines" {
        return None;
    }
    Some(match asked(&words[1..], json, out) {
        Ok(code) => Ok(code),
        Err((refused, json)) => refuse(out, &refused, json),
    })
}

fn asked(words: &[String], json: bool, out: &mut dyn Write) -> Result<i32, (Refused, bool)> {
    let mut json = json;
    let mut server = None;
    let mut order = Map::new();
    let mut rest = Vec::new();
    let mut given = words.iter();
    while let Some(word) = given.next() {
        match word.as_str() {
            "--servidor" => {
                let wanted = || (Refused::usage("--servidor precisa de um endereço"), json);
                server = Some(given.next().cloned().ok_or_else(wanted)?);
            }
            "--json" => json = true,
            "--cancel-running" => {
                order.insert("cancel_running".to_owned(), json!(true));
            }
            word @ ("--for" | "--until" | "--reason") => {
                let said = given
                    .next()
                    .ok_or_else(|| (Refused::usage(format!("{word} precisa de um valor")), json))?;
                let (field, value) = match word {
                    "--for" => ("minutes", minutes(said)),
                    "--until" => ("until_ms", time_of(said, now_ms()).map(|at| json!(at))),
                    _ => ("reason", Some(json!(said))),
                };
                let value = value.ok_or_else(|| {
                    let use_it =
                        if word == "--for" { "30m, 2h ou 1d" } else { "18:00 ou \"2026-12-04 08:00\"" };
                    (Refused::usage(format!("{word} {said}: use {use_it}")), json)
                })?;
                order.insert(field.to_owned(), value);
            }
            "--format" => json = given.next().is_some_and(|format| format == "json"),
            word => rest.push(word),
        }
    }
    let server = Server::new(server);
    let said = match rest.as_slice() {
        [] => list(&server, json, out),
        ["check"] => check(&server, json, out),
        [what @ ("pause" | "off" | "maintenance" | "resume"), name] => {
            hold(&server, what, name, &Value::Object(order), json, out)
        }
        _ => Err(Refused::usage(USAGE)),
    };
    said.map_err(|refused| (refused, json))
}

/// `30m`, `2h` or `1d` in whole minutes, the next one up.
fn minutes(text: &str) -> Option<Value> {
    let each = match text.chars().last()? {
        's' => 1,
        'm' => 60,
        'h' => 60 * 60,
        'd' => 24 * 60 * 60,
        _ => return None,
    };
    let seconds = text[..text.len() - 1].trim().parse::<u64>().ok()?.checked_mul(each)?;
    Some(json!(seconds.div_ceil(60)))
}

fn now_ms() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

/// Stops the machine `name`, or the one an agent of that name is on, or lets it go on: `what` is the
/// last part of the route. What the MCP's `pause`, `off`, `maintenance` and `resume` do.
pub(crate) fn act(server: &Server, what: &str, name: &str, order: &Value) -> Result<Value, Refused> {
    server.post(&format!("/api/ci/agents/{}/{what}", encode(name)), order)
}

fn hold(server: &Server, what: &str, name: &str, order: &Value, json: bool, out: &mut dyn Write) -> Said {
    let answer = act(server, what, name, order)?;
    if json {
        writeln!(out, "{answer:#}")?;
        return Ok(0);
    }
    let held: MachineHeld = read(&answer)?;
    writeln!(out, "{}: {}", held.machine, held.words)?;
    for moved in &held.again {
        writeln!(out, "  {} #{} foi cancelado e volta como #{}", moved.job, moved.number, moved.again)?;
    }
    Ok(0)
}

/// The machines, as the server answers: what `--json` writes and the MCP's `machines` gives.
pub(crate) fn machines(server: &Server) -> Result<Value, Refused> {
    server.get("/api/ci/machines", &[])
}

/// The machine `build`, the JSON of a build, ran on; `None` while it waits, or with a server that
/// does not say it.
pub(crate) fn of_build(build: &Value) -> Option<BuildMachine> {
    serde_json::from_value(build.get("machine")?.clone()).ok()
}

fn read<T: DeserializeOwned>(answer: &Value) -> Result<T, Refused> {
    serde_json::from_value(answer.clone())
        .map_err(|e| Refused::new(format!("o servidor respondeu o que este rpw não lê: {e}")))
}

fn list(server: &Server, json: bool, out: &mut dyn Write) -> Said {
    let answer = machines(server)?;
    if json {
        writeln!(out, "{answer:#}")?;
        return Ok(0);
    }
    let machines: Vec<FleetMachine> = read(&answer)?;
    let rows: Vec<[String; 6]> = machines.iter().map(row).collect();
    let heads = ["MÁQUINA", "SITUAÇÃO", "CARGA", "MEMÓRIA LIVRE", "EXECUTORES", "VERSÃO"].map(str::to_owned);
    let mut widths = [0; 6];
    for row in rows.iter().chain([&heads]) {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    write_row(out, &heads, widths)?;
    for (machine, row) in machines.iter().zip(&rows) {
        write_row(out, row, widths)?;
        if let Some(error) = machine.forecast_error {
            writeln!(out, "  {}", rpw_core::placement::error_words(error))?;
        }
        for build in &machine.builds {
            writeln!(out, "  {}", build_words(build))?;
            if let Some(sharing) = &build.sharing {
                writeln!(out, "    {sharing}")?;
            }
            if let Some(stalled) = &build.stalled {
                writeln!(out, "    ⚠ {stalled}")?;
            }
        }
        if let Some(left) = machine.grace_ms_left.filter(|_| !machine.builds.is_empty()) {
            writeln!(out, "  o build espera a máquina voltar por mais {}", span(left))?;
        }
    }
    Ok(0)
}

fn write_row(out: &mut dyn Write, cells: &[String; 6], widths: [usize; 6]) -> Result<(), Refused> {
    let padded: Vec<String> =
        cells.iter().zip(widths).map(|(cell, width)| format!("{cell:<width$}")).collect();
    writeln!(out, "{}", padded.join("  ").trim_end())?;
    Ok(())
}

/// What the table says of `machine`.
fn row(machine: &FleetMachine) -> [String; 6] {
    let name = match machine.kind {
        MachineKind::Server => format!("{} (este servidor)", machine.name),
        MachineKind::Agent | MachineKind::Host => machine.name.clone(),
    };
    let state = match &machine.why {
        Some(why) => why.clone(),
        None if machine.idle => "ociosa".to_owned(),
        None if machine.online => "ocupada".to_owned(),
        None => "fora do ar".to_owned(),
    };
    let load = match (machine.load_per_cpu, machine.load.cpus) {
        (None, _) => "—".to_owned(),
        (Some(_), None) => machine.load.load_words(),
        (Some(_), Some(cpus)) => format!("{} ({cpus} CPUs)", machine.load.load_words()),
    };
    let memory = match (machine.load.mem_free_bytes, machine.load.mem_total_bytes) {
        (Some(free), Some(total)) => format!("{} de {}", memory_words(free), memory_words(total)),
        (Some(free), None) => memory_words(free),
        _ => "—".to_owned(),
    };
    [
        name,
        state,
        load,
        memory,
        format!("{} de {} livres", machine.free, machine.executors),
        match (&machine.version, &machine.wanted_version) {
            (Some(version), Some(wanted)) if version != wanted => {
                format!("{version} (o servidor é {wanted})")
            }
            (_, Some(wanted)) => format!("{wanted}, com um agente mais velho"),
            (Some(version), None) => version.clone(),
            (None, None) => "—".to_owned(),
        },
    ]
}

/// A build of a machine in a line: `apps/site #12: confere o login (testes · cargo test)`.
fn build_words(build: &MachineBuild) -> String {
    let mut out = format!("{} #{}", build.job, build.number);
    if let Some(objective) = &build.objective {
        out.push_str(&format!(": {objective}"));
    }
    let doing: Vec<&str> =
        [&build.stage, &build.activity].into_iter().flatten().map(String::as_str).collect();
    if !doing.is_empty() {
        out.push_str(&format!(" ({})", doing.join(" · ")));
    }
    out
}

fn check(server: &Server, json: bool, out: &mut dyn Write) -> Said {
    let answer = server.post("/api/ci/machines/check", &json!({}))?;
    let tried: Vec<MachineCheck> = read(&answer)?;
    let all_ready = tried.iter().all(|check| check.ready);
    if json {
        writeln!(out, "{answer:#}")?;
    } else if tried.is_empty() {
        writeln!(
            out,
            "nenhum modelo de agente: crie um com rpw agentes modelo, ou com [[agent_templates]] no arquivo do servidor"
        )?;
    } else {
        for check in &tried {
            writeln!(out, "{}", check_words(check))?;
        }
    }
    Ok(if all_ready { Exit::Done.code() } else { Exit::BuildFailed.code() })
}

/// What a machine answered, in a line.
fn check_words(check: &MachineCheck) -> String {
    let host = &check.host;
    let head = format!("{} {} ({})", if check.ready { "✓" } else { "✗" }, host.name, check.template);
    let mut said = Vec::new();
    if !host.reached {
        said.push(host.why.clone().unwrap_or_else(|| "não respondeu".to_owned()));
        return format!("{head}: {}", said.join(" · "));
    }
    said.push("a SSH respondeu".to_owned());
    match (&host.version, &check.wanted_version) {
        (Some(version), Some(wanted)) => {
            said.push(format!("rpw-agent {version}, e o servidor é {wanted}: atualize"))
        }
        (Some(version), None) => said.push(format!("rpw-agent {version}")),
        (None, _) => {}
    }
    if host.reaches_server == Some(true) {
        said.push("chega a este servidor".to_owned());
    }
    said.extend(host.why.clone());
    format!("{head}: {}", said.join(" · "))
}
