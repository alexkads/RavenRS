//! Raven Pennyworth for sessions of AI (#941), on the binary: the MCP server spoken to over its standard
//! input as Claude Code speaks to it, against `rpw servir` on a free port, with the key of an
//! administrator and of a reader; and the schema, the check of a file and the installation, with
//! no server.

use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, ChildStdout, Stdio};

use rpw_core::{Ci, JobSpec};
use serde_json::{Value, json};

use crate::server::{Running, create_user, raven, start_with, token};

/// A session of MCP with `rpw mcp`.
struct Session {
    child: std::process::Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
}

impl Session {
    fn start(running: &Running, key: &str) -> Self {
        let mut child = raven(&running.dir)
            .arg("mcp")
            .env("RPW_SERVIDOR", format!("http://{}", running.address))
            .env("RPW_TOKEN", key)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the MCP starts");
        let input = child.stdin.take().expect("stdin");
        let output = BufReader::new(child.stdout.take().expect("stdout"));
        let mut session = Self { child, input, output, next: 1 };
        let hello = session.ask(
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "teste", "version": "1" } }),
        );
        assert_eq!(hello["serverInfo"]["name"], "rpw", "{hello}");
        session.say("notifications/initialized", json!({}));
        session
    }

    fn say(&mut self, method: &str, params: Value) {
        let message = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        writeln!(self.input, "{message}").expect("written");
        self.input.flush().expect("flushed");
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        writeln!(self.input, "{message}").expect("written");
        self.input.flush().expect("flushed");
        loop {
            let mut line = String::new();
            assert!(self.output.read_line(&mut line).expect("read") > 0, "the MCP closed");
            let answer: Value = serde_json::from_str(&line).expect("json");
            if answer["id"] == id {
                return answer.get("result").cloned().unwrap_or(answer);
            }
        }
    }

    fn tools(&mut self) -> Vec<String> {
        let listed = self.ask("tools/list", json!({}));
        listed["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .map(|t| t["name"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    fn call(&mut self, tool: &str, arguments: Value) -> (bool, Value) {
        let result = self.ask("tools/call", json!({ "name": tool, "arguments": arguments }));
        let error = result["isError"] == true;
        let content = result.get("structuredContent").cloned().unwrap_or(result);
        (error, content)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn jobs(dir: &std::path::Path) {
    let ci = Ci::open(dir).expect("a core");
    let settings = json!({ "triggers": [{ "id": "api" }] });
    ci.save_job(
        JobSpec::new("passa", "toml", "[[stages]]\nname = \"Ok\"\nsteps = [\"echo tudo-certo\"]\n")
            .settings(settings.clone()),
    )
    .expect("passa");
    ci.save_job(
        JobSpec::new("quebra", "toml", "[[stages]]\nname = \"Testa\"\nsteps = [\"echo antes\", \"echo o-erro-que-importa >&2; exit 4\"]\n")
            .settings(settings),
    )
    .expect("quebra");
}

#[test]
fn a_session_of_ai_runs_waits_and_reads_why_a_build_failed_through_mcp() {
    let running = start_with("mcp", jobs);
    let key = token(&running, "ana");
    let mut session = Session::start(&running, &key);
    let tools = session.tools();
    for tool in [
        "resumo_geral",
        "build",
        "log",
        "rodar",
        "cancelar",
        "repetir",
        "explicar",
        "validar_pipeline",
        "converter_jenkinsfile",
        "converter_azure_pipelines",
        "esquema_pipeline",
        "evidencia",
        "fila_e_agentes",
        "historico",
        "machines",
        "machine",
        "overview",
        "placement",
    ] {
        assert!(tools.iter().any(|t| t == tool), "{tool} in {tools:?}");
    }

    let (error, passed) = session.call("rodar", json!({ "job": "passa", "esperar": true }));
    assert!(!error, "{passed}");
    assert_eq!(passed["status"], "succeeded", "{passed}");

    let (_, failed) = session.call("rodar", json!({ "job": "quebra", "esperar": true }));
    assert_eq!(failed["status"], "failed", "{failed}");
    assert_eq!(failed["failed"]["stage"], "Testa");
    assert!(failed["failed"]["tail"].to_string().contains("o-erro-que-importa"), "{failed}");
    let step = failed["failed"]["step"].as_str().expect("the step").to_owned();

    let (_, again) = session.call("build", json!({ "job": "quebra" }));
    assert_eq!(again["number"], 1, "the last build when no number");
    let (_, lines) = session.call("log", json!({ "job": "quebra", "numero": 1, "passo": step, "limite": 5 }));
    let texts = lines["lines"].to_string();
    assert!(texts.contains("o-erro-que-importa") && !texts.contains("antes"), "only that step: {texts}");

    // Where it ran comes with the build and with its log, and the fleet says the same machine (#1215).
    let ran_on = again["machine"]["host"].as_str().expect("the machine").to_owned();
    assert_eq!(lines["machine"]["host"], ran_on.as_str(), "{lines}");
    let (error, fleet) = session.call("machines", json!({}));
    assert!(!error, "{fleet}");
    assert!(fleet["machines"].as_array().is_some_and(|all| all.iter().any(|m| m["name"] == ran_on.as_str())));
    let (error, machine) = session.call("machine", json!({ "name": ran_on }));
    assert!(!error && machine["kind"] == "server" && machine["last_hour"].is_array(), "{machine}");
    let (error, unknown) = session.call("machine", json!({ "name": "nao-ha" }));
    assert!(error && unknown["codigo"] == "recusado", "{unknown}");

    let (_, overview) = session.call("resumo_geral", json!({}));
    assert_eq!(overview["jobs"].as_array().map(Vec::len), Some(2), "{overview}");

    let (_, checked) =
        session.call("validar_pipeline", json!({ "texto": "[[stages]]\nname = \"a\"\nstep = [\"x\"]\n" }));
    assert_eq!(checked["valido"], false, "{checked}");
    assert!(checked["erros"].to_string().contains("step"), "{checked}");
    let (_, schema) = session.call("esquema_pipeline", json!({}));
    assert!(schema["properties"]["stages"].is_object(), "{schema}");
    let (_, converted) = session.call(
        "converter_jenkinsfile",
        json!({ "texto": "pipeline {\n  agent any\n  stages {\n    stage('A') { steps { sh 'make' } }\n  }\n}\n" }),
    );
    assert_eq!(converted["completo"], true, "{converted}");
    let azure = running.dir.join("azure-pipelines.yml");
    std::fs::write(&azure, "steps:\n- script: make\n- task: Nenhuma@1\n").expect("written");
    let (error, converted) =
        session.call("converter_azure_pipelines", json!({ "arquivo": azure.display().to_string() }));
    assert!(!error, "{converted}");
    assert_eq!(converted["completo"], false, "{converted}");
    assert_eq!(converted["notas"][0]["linha"], 3, "{converted}");
    let (_, checked) = session.call(
        "validar_pipeline",
        json!({ "texto": "steps:\n- script: make\n", "arquivo": azure.display().to_string() }),
    );
    assert_eq!(checked["formato"], "azure-pipelines", "{checked}");
    assert_eq!(checked["valido"], true, "{checked}");

    let folder = running.dir.join("evidencia-mcp");
    let (error, evidence) = session
        .call("evidencia", json!({ "job": "quebra", "numero": 1, "pasta": folder.display().to_string() }));
    assert!(!error, "{evidence}");
    let summary = std::fs::read_to_string(folder.join("resumo.md")).expect("the resumo.md");
    assert!(summary.starts_with("# quebra #1: falhou"), "{summary}");

    // The plugin explain is off from the start: the tool says how to switch it on (#942).
    let (error, off) = session.call("explicar", json!({ "job": "quebra" }));
    assert!(error, "{off}");
    assert!(off["mensagem"].as_str().unwrap_or_default().contains("plugins ligar explain"), "{off}");

    let (error, missing) = session.call("build", json!({ "job": "nao/existe", "numero": 1 }));
    assert!(error, "{missing}");
    assert_eq!(missing["codigo"], "recusado", "{missing}");
}

#[test]
fn a_key_of_a_reader_sees_no_tool_that_acts_and_cannot_run_one() {
    let running = start_with("mcp-leitor", jobs);
    create_user(&running.dir, "caio", "Leitores");
    let key = token(&running, "caio");
    let mut session = Session::start(&running, &key);
    let tools = session.tools();
    for acting in ["rodar", "cancelar", "repetir", "explicar"] {
        assert!(!tools.iter().any(|t| t == acting), "{acting} in {tools:?}");
    }
    for reading in ["build", "machines", "machine", "overview", "placement"] {
        assert!(tools.iter().any(|t| t == reading), "{reading} in {tools:?}");
    }
    let (error, overview) = session.call("overview", json!({}));
    assert!(!error && overview["machines"].is_array() && overview["queue"].is_array(), "{overview}");
    let refused = session.ask("tools/call", json!({ "name": "rodar", "arguments": { "job": "passa" } }));
    let said = refused.to_string();
    assert!(refused.get("error").is_some() || refused["isError"] == true, "a reader ran a build: {said}");
}

#[test]
fn a_session_reads_the_jobs_of_another_server_through_this_one_and_acts_on_none() {
    // The other server, as the fedora is to the Mac (#1370): a failed build, and a key of a reader.
    let fedora = start_with("mcp-lido", jobs);
    let mut there = Session::start(&fedora, &token(&fedora, "ana"));
    let (_, failed) = there.call("rodar", json!({ "job": "quebra", "esperar": true }));
    assert_eq!(failed["status"], "failed", "{failed}");
    create_user(&fedora.dir, "leo", "Leitores");
    let reader = token(&fedora, "leo");

    // This server reads it with that key, kept in its vault.
    let mac = start_with("mcp-leitor-de-outro", |_| {});
    let mut child = raven(&mac.dir)
        .args(["credencial", "criar", "fedora-leitor", "--tipo", "token"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("runs");
    let given = json!({ "token": reader }).to_string();
    child.stdin.take().expect("stdin").write_all(given.as_bytes()).expect("written");
    assert!(child.wait_with_output().expect("ends").status.success());
    let file = mac.dir.join("servidores.toml");
    let config = format!(
        "[[remote_servers]]\nname = \"fedora\"\nurl = \"http://{}\"\nkey = \"fedora-leitor\"\n",
        fedora.address
    );
    std::fs::write(&file, config).expect("written");
    let admin = token(&mac, "ana");
    let applied = raven(&mac.dir)
        .arg("aplicar")
        .arg(&file)
        .args(["--servidor", &format!("http://{}", mac.address)])
        .env("RPW_TOKEN", &admin)
        .output()
        .expect("runs");
    assert!(applied.status.success(), "{}", String::from_utf8_lossy(&applied.stdout));

    let mut session = Session::start(&mac, &admin);
    let (error, overview) = session.call("resumo_geral", json!({}));
    assert!(!error, "{overview}");
    assert_eq!(overview["jobs"].as_array().map(Vec::len), Some(0), "its own: {overview}");
    let other = &overview["outros_servidores"][0];
    assert_eq!(other["servidor"], "fedora", "{overview}");
    let names = other["jobs"].to_string();
    assert!(names.contains("quebra") && names.contains("passa"), "{overview}");
    let (_, only) = session.call("resumo_geral", json!({ "servidor": "fedora" }));
    assert_eq!(only["jobs"].as_array().map(Vec::len), Some(2), "{only}");

    let (error, summary) = session.call("build", json!({ "job": "quebra", "servidor": "fedora" }));
    assert!(!error, "{summary}");
    assert_eq!((summary["number"].as_u64(), &summary["status"]), (Some(1), &json!("failed")), "{summary}");
    assert!(summary["failed"]["tail"].to_string().contains("o-erro-que-importa"), "{summary}");
    let step = summary["failed"]["step"].as_str().expect("the step").to_owned();
    let (error, lines) =
        session.call("log", json!({ "job": "quebra", "numero": 1, "passo": step, "servidor": "fedora" }));
    assert!(!error && lines["lines"].to_string().contains("o-erro-que-importa"), "{lines}");
    let (error, history) = session.call("historico", json!({ "servidor": "fedora" }));
    assert!(!error && history.to_string().contains("quebra"), "{history}");

    // Nothing acts on the other server through this one, and a server it does not read is said.
    let (error, refused) = session.call("explicar", json!({ "job": "quebra", "servidor": "fedora" }));
    assert!(error && refused["mensagem"].as_str().unwrap_or_default().contains("só se lê"), "{refused}");
    let (error, unknown) = session.call("build", json!({ "job": "quebra", "servidor": "nao-ha" }));
    let said = unknown["mensagem"].as_str().unwrap_or_default();
    assert!(error && said.contains("nao-ha") && said.contains("fedora"), "{unknown}");
}

#[test]
fn a_build_that_broke_is_told_to_each_session_once_by_the_hook_of_the_plugin() {
    let running = start_with("avisos", jobs);
    let key = token(&running, "ana");
    let mut session = Session::start(&running, &key);
    let (_, failed) = session.call("rodar", json!({ "job": "quebra", "esperar": true }));
    assert_eq!(failed["status"], "failed", "{failed}");
    let (_, passed) = session.call("rodar", json!({ "job": "passa", "esperar": true }));
    assert_eq!(passed["status"], "succeeded", "{passed}");

    let home = running.dir.join("casa");
    std::fs::create_dir_all(&home).expect("a home");
    let hook = |id: &str, server: &str| {
        let mut child = raven(&running.dir)
            .args(["avisos", "--hook"])
            .env("HOME", &home)
            .env("RPW_SERVIDOR", server)
            .env("RPW_TOKEN", &key)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("runs");
        let event = json!({ "session_id": id, "hook_event_name": "UserPromptSubmit", "prompt": "oi" });
        child.stdin.take().expect("stdin").write_all(event.to_string().as_bytes()).expect("written");
        let out = child.wait_with_output().expect("ends");
        assert_eq!(out.status.code(), Some(0), "a hook never stops the message");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let here = format!("http://{}", running.address);

    let said = hook("sessao-1", &here);
    let answer: Value = serde_json::from_str(said.trim()).expect("json");
    assert_eq!(answer["hookSpecificOutput"]["hookEventName"], "UserPromptSubmit", "{answer}");
    let text = answer["hookSpecificOutput"]["additionalContext"].as_str().expect("the context");
    assert!(text.contains("- quebra #1 falhou: estágio Testa"), "{text}");
    assert!(text.contains("o-erro-que-importa"), "the last lines come with it: {text}");
    assert!(!text.contains("passa"), "what passed is no warning: {text}");

    assert_eq!(hook("sessao-1", &here), "", "told once");
    assert!(hook("sessao-2", &here).contains("quebra #1"), "another session is told too");
    assert_eq!(hook("sessao-3", "http://127.0.0.1:9"), "", "a server down says nothing");

    // The summary goes to the pull request with the gh of this machine (#1370).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let bin = running.dir.join("bin-falso");
        std::fs::create_dir_all(&bin).expect("a folder");
        let asked = running.dir.join("gh-pedido.txt");
        let gh = bin.join("gh");
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\necho https://github.com/x/y/pull/7#issuecomment-1\n",
            asked.display()
        );
        std::fs::write(&gh, script).expect("written");
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).expect("runnable");
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
        let folder = running.dir.join("evidencia-pr");
        let out = raven(&running.dir)
            .args([
                "evidencia",
                "quebra",
                "1",
                &folder.display().to_string(),
                "--pr",
                "7",
                "--format",
                "json",
            ])
            .env("RPW_SERVIDOR", &here)
            .env("RPW_TOKEN", &key)
            .env("PATH", path)
            .output()
            .expect("runs");
        let said: Value = serde_json::from_slice(&out.stdout).expect("json");
        assert_eq!(said["comentario"], "https://github.com/x/y/pull/7#issuecomment-1", "{said}");
        let words = std::fs::read_to_string(&asked).expect("gh was asked");
        assert!(words.starts_with("pr\ncomment\n7\n--body-file\n"), "{words}");
        assert!(words.contains("resumo.md"), "{words}");
    }

    // Mended: once a newer build of the job passes, it is no warning to a new session.
    let fixed = "[[stages]]\nname = \"Testa\"\nsteps = [\"echo ok\"]\n";
    Ci::open(&running.dir)
        .expect("a core")
        .save_job(JobSpec::new("quebra", "toml", fixed).settings(json!({ "triggers": [{ "id": "api" }] })))
        .expect("saved");
    let (_, again) = session.call("rodar", json!({ "job": "quebra", "esperar": true }));
    assert_eq!(again["status"], "succeeded", "{again}");
    assert_eq!(hook("sessao-4", &here), "", "mended");
}

#[test]
fn installing_with_the_plugin_of_claude_code_registers_no_second_mcp() {
    let dir = std::env::temp_dir().join(format!("rpw-ia-plugin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let claude = dir.join("claude");
    std::fs::create_dir_all(claude.join("plugins")).expect("a folder");
    let install = |more: &[&str]| {
        let out = raven(&dir)
            .args(["ia", "instalar", "--so-mostrar"])
            .args(more)
            .env("CLAUDE_CONFIG_DIR", &claude)
            .env("RPW_SERVIDOR", "http://127.0.0.1:8090")
            .env_remove("RPW_TOKEN")
            .output()
            .expect("runs");
        assert_eq!(out.status.code(), Some(0));
        String::from_utf8_lossy(&out.stdout).into_owned()
    };

    // No plugin: the MCP is registered, and the plugin is offered by its real name.
    let text = install(&[]);
    assert!(text.contains("claude mcp add rpw --scope user"), "{text}");
    assert!(text.contains("claude plugin install raven-pennyworth@ravenrs"), "{text}");

    std::fs::write(
        claude.join("plugins").join("installed_plugins.json"),
        r#"{"version": 2, "plugins": {"raven-pennyworth@ravenrs": [{"scope": "user", "version": "0.1.12"}]}}"#,
    )
    .expect("written");
    let text = install(&[]);
    assert!(!text.contains("claude mcp add"), "the plugin brings it: {text}");
    assert!(text.contains("já traz o MCP rpw") && text.contains("claude mcp remove rpw"), "{text}");
    // The same server said aloud is still the plugin's.
    assert!(!install(&["--servidor", "http://127.0.0.1:8090/"]).contains("claude mcp add"));
    // Another server, or when asked, needs its own registration.
    assert!(install(&["--servidor", "http://ci:8090"]).contains("claude mcp add rpw"));
    assert!(install(&["--forcar-mcp"]).contains("claude mcp add rpw"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_schema_the_check_and_the_installation_need_no_server() {
    let dir = std::env::temp_dir().join(format!("rpw-ia-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    let schema = raven(&dir).arg("esquema").output().expect("runs");
    assert!(schema.status.success());
    let schema: Value = serde_json::from_slice(&schema.stdout).expect("json");
    assert_eq!(schema["title"], ".rpw.toml");

    let good = dir.join(".rpw.toml");
    std::fs::write(&good, "[[stages]]\nname = \"a\"\nsteps = [\"echo x\", { cargo = \"test\" }]\n")
        .expect("written");
    let checked = raven(&dir)
        .args(["validar", &good.display().to_string(), "--format", "json"])
        .output()
        .expect("runs");
    assert_eq!(checked.status.code(), Some(0), "{}", String::from_utf8_lossy(&checked.stdout));
    // With no description it is still right, with a warning (#1214).
    let said: Value = serde_json::from_slice(&checked.stdout).expect("json");
    assert_eq!(said["valido"], true, "{said}");
    assert!(said["avisos"][0].as_str().unwrap_or_default().contains("description"), "{said}");
    // What the machine has to have, as its steps show (#1216).
    let needed = said["requisitos"].as_array().expect("what it needs");
    assert!(needed.contains(&json!("tool:cargo (deduzido de um passo do cargo)")), "{said}");
    std::fs::write(
        &good,
        "[pipeline]\ndescription = \"Testa o site\"\n\n[[stages]]\nname = \"a\"\nsteps = [\"echo x\"]\n",
    )
    .expect("written");
    let checked = raven(&dir).args(["validar", &good.display().to_string()]).output().expect("runs");
    let text = String::from_utf8_lossy(&checked.stdout);
    assert_eq!(checked.status.code(), Some(0), "{text}");
    assert!(!text.contains("aviso"), "{text}");
    let bad = dir.join("ruim.rpw.toml");
    std::fs::write(
        &bad,
        "[[stages]]\nname = \"a\"\nsteps = [{ uses = \"nada/passo\" }]\ntimeout = \"logo\"\n",
    )
    .expect("written");
    let checked =
        raven(&dir).args(["validar", &bad.display().to_string(), "--format", "json"]).output().expect("runs");
    assert_eq!(checked.status.code(), Some(1));
    let said: Value = serde_json::from_slice(&checked.stdout).expect("json");
    assert_eq!(said["valido"], false);
    assert!(said["erros"].to_string().contains("logo"), "{said}");
    let missing = raven(&dir).args(["validar", "/nao/existe.toml"]).output().expect("runs");
    assert_eq!(missing.status.code(), Some(6));

    // A file of jobs of `aplicar` is checked job by job, not as one pipeline (#946).
    let jobs = dir.join("oficina.toml");
    std::fs::write(
        &jobs,
        "[[jobs]]\nname = \"certo\"\npipeline = \"\"\"\n[[stages]]\nname = \"a\"\nsteps = [\"true\"]\n\"\"\"\n\n\
         [[jobs]]\nname = \"ruim\"\npipeline = \"\"\"\n[[stages]]\nname = \"a\"\nstep = [\"x\"]\n\"\"\"\n",
    )
    .expect("written");
    let checked = raven(&dir)
        .args(["validar", &jobs.display().to_string(), "--format", "json"])
        .output()
        .expect("runs");
    let said: Value = serde_json::from_slice(&checked.stdout).expect("json");
    assert_eq!(checked.status.code(), Some(1), "{said}");
    assert_eq!(said["formato"], "jobs", "{said}");
    let warned = said["avisos"].to_string();
    assert!(warned.contains("job certo: falta description"), "{said}");
    let errors = said["erros"].as_array().expect("errors");
    assert!(errors.iter().all(|e| e["job"] == "ruim"), "only the job that is wrong: {said}");
    assert!(
        errors.iter().any(|e| e["mensagem"].as_str().unwrap_or_default().contains("job ruim: linha")),
        "{said}"
    );

    // A pipeline left blank is refused, as `aplicar` does (#1267), unless the repository has it.
    let blank = |settings: &str| {
        let job = format!("[[jobs]]\nname = \"vazio\"\npipeline = \"\"\n{settings}");
        std::fs::write(&jobs, job).expect("written");
        raven(&dir).args(["validar", &jobs.display().to_string()]).output().expect("runs").status.code()
    };
    assert_eq!(blank(""), Some(1));
    assert_eq!(
        blank("settings = { pipeline_from = \"scm\", scm = { id = \"git\", url = \"u\" } }\n"),
        Some(0)
    );

    // And so are its templates of agents: a machine list that nothing here can read is no list (#1215).
    let fleet = dir.join("frota.toml");
    let template = |settings: &str| {
        let head =
            "[[agent_templates]]\nname = \"frota\"\nlauncher = \"agent-remote\"\nlabels = [\"linux\"]\n";
        std::fs::write(&fleet, format!("{head}settings = {settings}\n")).expect("written");
        let checked =
            raven(&dir).args(["validar", &fleet.display().to_string(), "--format", "json"]).output();
        let checked = checked.expect("runs");
        let said: Value = serde_json::from_slice(&checked.stdout).expect("json");
        (checked.status.code(), said)
    };
    let (code, said) =
        template("{ hosts = { tailscale = { tag = \"tag:rpw\", program = \"tailscale-que-nao-ha\" } } }");
    assert_eq!((code, &said["formato"]), (Some(1), &json!("jobs")), "{said}");
    let why = said["erros"][0]["mensagem"].as_str().unwrap_or_default();
    assert!(why.contains("modelo de agente frota") && why.contains("não está no PATH"), "{said}");
    let (code, said) = template("{ hosts = [\"fedora\", \"mac\"] }");
    assert_eq!((code, &said["valido"]), (Some(0), &json!(true)), "{said}");

    let install = raven(&dir)
        .args(["ia", "instalar", "--servidor", "http://ci:8090", "--so-mostrar"])
        .env("CLAUDE_CONFIG_DIR", dir.join("sem-claude"))
        .env_remove("RPW_TOKEN")
        .output()
        .expect("runs");
    let text = String::from_utf8_lossy(&install.stdout);
    assert_eq!(install.status.code(), Some(0), "{text}");
    assert!(text.contains("claude mcp add rpw --scope user -e RPW_SERVIDOR=http://ci:8090 --"), "{text}");
    assert!(text.contains("\"RPW_SERVIDOR\": \"http://ci:8090\""), "{text}");
    let guide = raven(&dir).arg("ia").output().expect("runs");
    assert!(String::from_utf8_lossy(&guide.stdout).contains("3 sem_servidor"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_stage_whose_when_did_not_hold_is_skipped_and_not_done() {
    // A release with PUBLICAR=false showed "✅ Publicar (done)", as if it had published (#1370).
    let running = start_with("estagio-pulado", |dir| {
        let ci = Ci::open(dir).expect("a core");
        let pipeline = "[[parameters]]\nname = \"PUBLICAR\"\ntype = \"bool\"\ndefault = false\n\n\
            [[stages]]\nname = \"Pacote\"\nsteps = [\"echo pacote\"]\n\n\
            [[stages]]\nname = \"Publicar\"\nwhen = { parameter = \"PUBLICAR\" }\nsteps = [\"echo publicou\"]\n";
        ci.save_job(
            JobSpec::new("release", "toml", pipeline).settings(json!({ "triggers": [{ "id": "api" }] })),
        )
        .expect("saved");
    });
    let mut session = Session::start(&running, &token(&running, "ana"));
    let (_, built) = session.call("rodar", json!({ "job": "release", "esperar": true }));
    assert_eq!(built["status"], "succeeded", "{built}");
    let stages: Vec<(String, String)> = built["stages"]
        .as_array()
        .expect("the stages")
        .iter()
        .map(|s| {
            (
                s["name"].as_str().unwrap_or_default().to_owned(),
                s["status"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        stages,
        [("Pacote".to_owned(), "done".to_owned()), ("Publicar".to_owned(), "skipped".to_owned())]
    );
}
