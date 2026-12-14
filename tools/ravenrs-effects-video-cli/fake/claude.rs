//! A Claude CLI for the tests, which spends nothing and needs no network. It answers
//! `--version`, `--help` and `auth status` (logged out with `FAKE_CLAUDE_LOGGED_OUT`), and for a
//! run (`-p`) it starts the MCP server named in `--mcp-config`, as the real CLI does, and calls
//! on it the tools listed in `FAKE_CLAUDE_CALLS` (a JSON array of `{"name", "arguments"}`),
//! writing each as the `stream-json` events of the real CLI. `FAKE_CLAUDE_COST` is what the run
//! costs; past `--max-budget-usd` it stops with the CLI's budget error.
#![allow(clippy::expect_used, reason = "a program for tests, which fails loudly")]

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("2.9.9 (Claude Code, falso)");
        return;
    }
    if args.iter().any(|a| a == "--help") {
        println!(
            "Usage: claude [options]\n  --output-format <format> (choices: \"stream-json\")\n  --permission-mode <mode>\n  --allowedTools\n  --disallowedTools\n  --max-budget-usd <amount>\n  --max-turns <turns>\n  --model <model>\n  --mcp-config <configs...>\n  --strict-mcp-config"
        );
        return;
    }
    if args.first().is_some_and(|a| a == "auth") {
        let logged = std::env::var("FAKE_CLAUDE_LOGGED_OUT").is_err();
        println!("{}", json!({ "loggedIn": logged, "authMethod": "claude.ai" }));
        return;
    }
    let mut prompt = String::new();
    std::io::stdin().read_to_string(&mut prompt).expect("the prompt");
    let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    println!("{}", json!({ "type": "system", "subtype": "init", "session_id": "fake-1", "args": args }));
    let cost: f64 = std::env::var("FAKE_CLAUDE_COST").ok().and_then(|c| c.parse().ok()).unwrap_or(0.01);
    if let Some(budget) = after("--max-budget-usd").and_then(|b| b.parse::<f64>().ok())
        && cost > budget
    {
        println!(
            "{}",
            json!({ "type": "result", "subtype": "error_max_budget_usd", "is_error": true, "result": format!("Reached maximum budget (${budget})"), "total_cost_usd": cost, "session_id": "fake-1" })
        );
        return;
    }
    let calls: Vec<Value> = std::env::var("FAKE_CLAUDE_CALLS")
        .ok()
        .and_then(|c| serde_json::from_str(&c).ok())
        .unwrap_or_default();
    let config: Value = after("--mcp-config")
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    let Some((name, server)) = config["mcpServers"].as_object().and_then(|s| s.iter().next()) else {
        println!(
            "{}",
            json!({ "type": "result", "subtype": "success", "is_error": true, "result": "no MCP server", "session_id": "fake-1" })
        );
        return;
    };
    let mut command = Command::new(server["command"].as_str().expect("command"));
    command.args(server["args"].as_array().into_iter().flatten().filter_map(Value::as_str));
    for (key, value) in server["env"].as_object().into_iter().flatten() {
        command.env(key, value.as_str().unwrap_or_default());
    }
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("the MCP server");
    let mut input = child.stdin.take().expect("stdin");
    let mut output = BufReader::new(child.stdout.take().expect("stdout")).lines();
    let mut ask = |id: u64, method: &str, params: Value| -> Value {
        writeln!(input, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .expect("write");
        input.flush().expect("flush");
        loop {
            let line = output.next().expect("an answer").expect("a line");
            let value: Value = serde_json::from_str(&line).expect("JSON");
            if value["id"] == id {
                return value;
            }
        }
    };
    ask(
        0,
        "initialize",
        json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "fake-claude" } }),
    );
    let mut failed = None;
    for (i, call) in calls.iter().enumerate() {
        let tool = call["name"].as_str().unwrap_or_default();
        println!(
            "{}",
            json!({ "type": "assistant", "message": { "content": [ { "type": "tool_use", "id": format!("t{i}"), "name": format!("mcp__{name}__{tool}"), "input": call["arguments"] } ] } })
        );
        let answer = ask(i as u64 + 1, "tools/call", json!({ "name": tool, "arguments": call["arguments"] }));
        println!(
            "{}",
            json!({ "type": "user", "message": { "content": [ { "type": "tool_result", "tool_use_id": format!("t{i}"), "content": answer["result"]["content"] } ] } })
        );
        if answer.get("error").is_some() || answer["result"]["isError"] == true {
            failed = Some(format!("{tool}: {}", answer));
            break;
        }
    }
    drop(input);
    let _ = child.wait();
    match failed {
        Some(why) => println!(
            "{}",
            json!({ "type": "result", "subtype": "success", "is_error": true, "result": why, "total_cost_usd": cost, "session_id": "fake-1" })
        ),
        None => println!(
            "{}",
            json!({ "type": "result", "subtype": "success", "is_error": false, "result": format!("Feito ({} chamadas).", calls.len()), "total_cost_usd": cost, "session_id": "fake-1" })
        ),
    }
}
