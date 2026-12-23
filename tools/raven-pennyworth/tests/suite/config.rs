//! The configuration as code (#898), on the binary against `rpw servir` running: a file with
//! two jobs applied with no restart, the one with `cron` built by its schedule, the file changed and
//! applied again (the next build runs the new pipeline), a job taken out kept until `--remover`,
//! and the routes refused to who is not an administrator.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::server::{Running, create_user, raven, start_with, token};

fn apply(running: &Running, key: &str, file: &Path, more: &[&str]) -> Output {
    raven(&running.dir)
        .arg("aplicar")
        .arg(file)
        .args(more)
        .args(["--servidor", &format!("http://{}", running.address)])
        .env("RPW_TOKEN", key)
        .output()
        .expect("runs")
}

fn said(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

fn get(running: &Running, key: &str, path: &str) -> Value {
    let mut answer = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .new_agent()
        .get(&format!("http://{}{path}", running.address))
        .header("Authorization", &format!("Bearer {key}"))
        .call()
        .expect("answered");
    serde_json::from_str(&answer.body_mut().read_to_string().unwrap_or_default()).unwrap_or(Value::Null)
}

/// The log of the last build of `job` that ended, once one whose log has `text` ended.
fn wait_for(running: &Running, key: &str, job: &str, text: &str) -> String {
    let began = Instant::now();
    loop {
        let builds = get(running, key, &format!("/api/ci/builds?job={job}"));
        for build in builds.as_array().into_iter().flatten() {
            let ended = !matches!(build["status"].as_str(), Some("queued" | "running") | None);
            let number = build["number"].as_u64().unwrap_or_default();
            if ended {
                let lines = get(running, key, &format!("/api/ci/log?job={job}&number={number}&after=0"));
                let log: Vec<&str> =
                    lines.as_array().into_iter().flatten().filter_map(|l| l["text"].as_str()).collect();
                if log.iter().any(|line| line.contains(text)) {
                    return log.join("\n");
                }
            }
        }
        assert!(began.elapsed() < Duration::from_secs(30), "no build of {job} said {text}: {builds}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn file(dir: &Path, agenda: &str, with_manual: bool) -> PathBuf {
    let mut text = "[plugins.cron]\nsettings = { tick_ms = 100 }\n\n[folders]\nnoite = \"Noturnos\"\n\n[[jobs]]\nname = \"noite/agenda\"\nfile = \"agenda.toml\"\nsettings = { triggers = [{ id = \"cron\", every = \"1s\" }] }\n".to_owned();
    if with_manual {
        text.push_str("\n[[jobs]]\nname = \"manual\"\npipeline = \"\"\"\n[[stages]]\nname = \"A mão\"\nsteps = [\"echo manual\"]\n\"\"\"\nsettings = { triggers = [{ id = \"api\" }] }\n");
    }
    std::fs::write(
        dir.join("agenda.toml"),
        format!("[[stages]]\nname = \"Agenda\"\nsteps = [\"echo {agenda}\"]\n"),
    )
    .expect("written");
    let path = dir.join("rpw.toml");
    std::fs::write(&path, text).expect("written");
    path
}

#[test]
fn a_file_applied_to_a_running_server_makes_its_jobs_and_a_change_takes_with_no_restart() {
    let running = start_with("config", |_| {});
    let key = token(&running, "ana");
    let config = running.dir.join("config");
    std::fs::create_dir_all(&config).expect("a folder");

    let first = apply(&running, &key, &file(&config, "primeira-versao", true), &[]);
    assert_eq!(first.status.code(), Some(0), "{}", said(&first));
    let text = said(&first);
    assert!(text.contains("noite/agenda: criado") && text.contains("manual: criado"), "{text}");
    wait_for(&running, &key, "noite/agenda", "primeira-versao");

    let again = apply(&running, &key, &file(&config, "segunda-versao", true), &[]);
    assert!(said(&again).contains("noite/agenda: mudado"), "{}", said(&again));
    wait_for(&running, &key, "noite/agenda", "segunda-versao");
    let same = apply(&running, &key, &file(&config, "segunda-versao", true), &[]);
    assert!(said(&same).contains("nada mudou"), "{}", said(&same));

    let kept = apply(&running, &key, &file(&config, "segunda-versao", false), &[]);
    assert!(said(&kept).contains("manual: fora do arquivo; fica"), "{}", said(&kept));
    let removed = apply(&running, &key, &file(&config, "segunda-versao", false), &["--remover"]);
    assert!(said(&removed).contains("manual: removido"), "{}", said(&removed));
    let jobs = get(&running, &key, "/api/ci/jobs");
    let names: Vec<&str> = jobs.as_array().into_iter().flatten().filter_map(|j| j["name"].as_str()).collect();
    assert_eq!(names, ["noite/agenda"]);
}

/// `rpw.toml` in `dir` with the jobs `apps/play`, whose pipeline is in a file and has a parameter of the
/// type `kind`, and `manual`, which says `says`.
fn two_jobs(dir: &Path, kind: &str, says: &str) -> PathBuf {
    std::fs::create_dir_all(dir.join("pipelines")).expect("a folder");
    std::fs::write(
        dir.join("pipelines/play.rpw.toml"),
        format!("[[parameters]]\nname = \"FAIXA\"\ntype = \"{kind}\"\n\n[[stages]]\nname = \"Play\"\nsteps = [\"echo {says}\"]\n"),
    )
    .expect("written");
    let path = dir.join("rpw.toml");
    let text = format!(
        "[[jobs]]\nname = \"manual\"\ndescription = \"{says}\"\npipeline = \"\"\"\n[[stages]]\nname = \"A\"\nsteps = [\"echo {says}\"]\n\"\"\"\n\n\
         [[jobs]]\nname = \"apps/play\"\ndescription = \"{says}\"\nfile = \"pipelines/play.rpw.toml\"\n"
    );
    std::fs::write(&path, text).expect("written");
    path
}

/// What `rpw validar` says of a pipeline is what `rpw aplicar` refuses it with, and then no job changes,
/// not even the one that is right (#1267).
#[test]
fn a_pipeline_validar_refuses_is_refused_by_aplicar_and_no_job_changes() {
    let running = start_with("config-recusa", |_| {});
    create_user(&running.dir, "bia", "Executores");
    let (ana, bia) = (token(&running, "ana"), token(&running, "bia"));
    let config = running.dir.join("config");
    let summary = || {
        let args = ["resumo", "--servidor", &format!("http://{}", running.address)];
        said(&raven(&running.dir).args(args).env("RPW_TOKEN", &ana).output().expect("runs"))
    };

    let first = apply(&running, &ana, &two_jobs(&config, "text", "antes"), &[]);
    assert_eq!(first.status.code(), Some(0), "{}", said(&first));
    let (jobs, shown) = (get(&running, &ana, "/api/ci/jobs"), summary());
    assert!(shown.contains("apps/play") && shown.contains("antes"), "{shown}");

    let wrong = two_jobs(&config, "string", "depois");
    let pipeline = config.join("pipelines/play.rpw.toml");
    let checked = said(&raven(&running.dir).arg("validar").arg(&pipeline).output().expect("runs"));
    let line = format!(
        "{}: linha 3: o tipo string não existe; use bool, text, choice, choices ou checkout",
        pipeline.display()
    );
    assert!(checked.lines().any(|said| said == line), "{checked}");
    for more in [&[][..], &["--remover"]] {
        let refused = apply(&running, &ana, &wrong, more);
        assert_eq!(refused.status.code(), Some(5), "{}", said(&refused));
        assert_eq!(said(&refused), format!("{line}\nnada foi aplicado: os jobs ficam como estavam\n"));
    }
    let as_json = apply(&running, &ana, &wrong, &["--format", "json"]);
    let refused: Value = serde_json::from_slice(&as_json.stdout).expect("json");
    assert_eq!(refused["codigo"], "recusado", "{refused}");
    assert!(refused["mensagem"].as_str().is_some_and(|said| said.starts_with(&line)), "{refused}");
    assert_eq!(get(&running, &ana, "/api/ci/jobs"), jobs);
    assert_eq!(summary(), shown);

    // Who may not apply is told only that: its pipelines were not read.
    let denied = apply(&running, &bia, &wrong, &[]);
    assert_eq!(denied.status.code(), Some(4), "{}", said(&denied));
    assert!(said(&denied).contains("só administradores"), "{}", said(&denied));
    assert!(!said(&denied).contains("linha 3"), "{}", said(&denied));

    let fixed = said(&apply(&running, &ana, &two_jobs(&config, "text", "depois"), &[]));
    assert!(fixed.contains("apps/play: mudado") && fixed.contains("manual: mudado"), "{fixed}");
    assert!(summary().contains("depois"), "{}", summary());
}

#[test]
fn only_administrators_change_jobs_and_a_wrong_field_is_named() {
    let running = start_with("config-papeis", |_| {});
    assert!(create_user(&running.dir, "bia", "Executores").contains("Executores"));
    let agent = ureq::Agent::config_builder().http_status_as_error(false).build().new_agent();
    let post = |path: &str, key: Option<&str>, body: &Value| {
        let mut request = agent
            .post(&format!("http://{}{path}", running.address))
            .header("Content-Type", "application/json");
        if let Some(key) = key {
            request = request.header("Authorization", &format!("Bearer {key}"));
        }
        let mut answer = request.send(body.to_string()).expect("answered");
        (answer.status().as_u16(), answer.body_mut().read_to_string().unwrap_or_default())
    };
    let job = json!({ "name": "site", "pipeline": "[[stages]]\nname = \"A\"\nsteps = [\"echo a\"]\n" });
    assert_eq!(post("/api/ci/jobs", None, &job).0, 401);
    let bia = token(&running, "bia");
    assert_eq!(post("/api/ci/jobs", Some(&bia), &job).0, 403);
    let ana = token(&running, "ana");
    let (status, body) = post("/api/ci/jobs", Some(&ana), &job);
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"created\":true"), "{body}");
    let (status, body) =
        post("/api/ci/jobs", Some(&ana), &json!({ "name": "x", "pipeline": "y", "agenda": 1 }));
    assert_eq!(status, 400);
    assert!(body.contains("agenda"), "{body}");
    assert_eq!(post("/api/ci/config", Some(&bia), &json!({})).0, 403);
}

#[test]
fn a_file_is_applied_to_the_folder_of_data_with_no_server() {
    let dir = std::env::temp_dir().join(format!("rpw-aplicar-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    let path = file(&dir, "local", true);
    let done = raven(&dir.join("dados"))
        .arg("aplicar")
        .arg(&path)
        .env_remove("RPW_SERVIDOR")
        .output()
        .expect("runs");
    assert_eq!(done.status.code(), Some(0), "{}", said(&done));
    assert!(said(&done).contains("noite/agenda: criado"), "{}", said(&done));
    let broken = dir.join("quebrado.toml");
    std::fs::write(&broken, "[[jobs]]\nname = \"a\"\nfile = \"nao-existe.toml\"\n").expect("written");
    let refused = raven(&dir.join("dados"))
        .arg("aplicar")
        .arg(&broken)
        .env_remove("RPW_SERVIDOR")
        .output()
        .expect("runs");
    assert_eq!(refused.status.code(), Some(2));
    assert!(said(&refused).contains("jobs.a.file"), "{}", said(&refused));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Applies `file` to the folder of data `data`, with no server: how it ended and what it said.
fn apply_here(data: &PathBuf, file: &Path) -> (Option<i32>, String) {
    let done = raven(data).arg("aplicar").arg(file).env_remove("RPW_SERVIDOR").output().expect("runs");
    (done.status.code(), said(&done))
}

/// The same refusal with no server, for the parameter and for a step that no plugin has; one of a plugin
/// that is off is taken (#1267).
#[test]
fn a_wrong_pipeline_is_refused_with_no_server_too() {
    let dir = std::env::temp_dir().join(format!("rpw-aplicar-recusa-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let data = dir.join("dados");
    assert_eq!(apply_here(&data, &two_jobs(&dir, "text", "antes")).0, Some(0));
    let (code, text) = apply_here(&data, &two_jobs(&dir, "string", "depois"));
    assert_eq!(code, Some(2), "{text}");
    let pipeline = dir.join("pipelines/play.rpw.toml");
    assert!(text.contains(&format!("{}: linha 3: o tipo string não existe", pipeline.display())), "{text}");
    let (code, text) = apply_here(&data, &two_jobs(&dir, "text", "antes"));
    assert_eq!((code, text.contains("nada mudou")), (Some(0), true), "as it was: {text}");

    let one = dir.join("um.toml");
    let with = |stage: &str| {
        let head = "[plugins.docker]\nenabled = false\n\n[[jobs]]\nname = \"um\"\npipeline = \"\"\"\n";
        let text = format!("{head}[[stages]]\nname = \"A\"\n{stage}\n\"\"\"\n");
        std::fs::write(&one, text).expect("written");
        apply_here(&data, &one)
    };
    let (code, text) = with("steps = [{ uses = \"foguete/lancar\" }]");
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("job um: o passo ") && text.contains("que nenhum plugin deste servidor"), "{text}");
    for _ in ["with the plugin on", "and with it off"] {
        let (code, text) = with("container = { image = \"rust:1\" }\nsteps = [\"true\"]");
        assert_eq!(code, Some(0), "{text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A server whose `--config` has a pipeline with an error comes up all the same, with the jobs it had,
/// and its log says why (#1267): an update that reads more strictly must not stop the builds.
#[test]
fn a_server_starts_with_the_jobs_it_had_when_a_pipeline_of_its_file_is_wrong() {
    let dir = std::env::temp_dir().join(format!("rpw-config-inicio-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let data = dir.join("dados");
    assert_eq!(apply_here(&data, &two_jobs(&dir, "text", "antes")).0, Some(0));

    let mut server = raven(&data)
        .args(["servir", "--endereco", "127.0.0.1:0", "--sem-atualizacao", "--config"])
        .arg(two_jobs(&dir, "string", "depois"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the server starts");
    let mut at = String::new();
    BufReader::new(server.stdout.take().expect("stdout")).read_line(&mut at).expect("it says where");
    let _ = server.kill();
    let log = server.wait_with_output().expect("ends").stderr;
    let log = String::from_utf8_lossy(&log);
    assert!(at.contains("http://127.0.0.1:"), "{at}{log}");
    let pipeline = dir.join("pipelines/play.rpw.toml");
    for line in [
        format!("config: {}: linha 3: o tipo string não existe", pipeline.display()),
        "config: nada foi aplicado: os jobs ficam como estavam".to_owned(),
    ] {
        assert!(log.lines().any(|said| said.starts_with(&line)), "{line}: {log}");
    }
    let (code, text) = apply_here(&data, &two_jobs(&dir, "text", "antes"));
    assert_eq!((code, text.contains("nada mudou")), (Some(0), true), "as they were: {text}");
    let _ = std::fs::remove_dir_all(&dir);
}
