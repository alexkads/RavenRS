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
//!
//! `check` goes through the server and not through this terminal because the keys of the SSH and
//! the way to each machine are the server's: what counts is what it reaches. It tries each machine
//! of each template, and ends with 1 when one of them would not take a build.
//!
//! With `--json` (or `--format json`) the answer of the server comes out whole, the same the tool
//! `machines` of the MCP gives.

use std::io::Write;

use rpw_core::agents::BuildMachine;
use rpw_core::fleet::{FleetMachine, MachineBuild, MachineCheck, MachineKind, span};
use rpw_plugin_api::{CiError, memory_words};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::cliente::Server;
use crate::saida::{Exit, Refused, Said, refuse};

const USAGE: &str = "uso: rpw machines [check] [--json] [--servidor URL]";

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
    let mut rest = Vec::new();
    let mut given = words.iter();
    while let Some(word) = given.next() {
        match word.as_str() {
            "--servidor" => {
                let wanted = || (Refused::usage("--servidor precisa de um endereço"), json);
                server = Some(given.next().cloned().ok_or_else(wanted)?);
            }
            "--json" => json = true,
            "--format" => json = given.next().is_some_and(|format| format == "json"),
            word => rest.push(word),
        }
    }
    let server = Server::new(server);
    let said = match rest.as_slice() {
        [] => list(&server, json, out),
        ["check"] => check(&server, json, out),
        _ => Err(Refused::usage(USAGE)),
    };
    said.map_err(|refused| (refused, json))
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
        machine.version.clone().unwrap_or_else(|| "—".to_owned()),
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
