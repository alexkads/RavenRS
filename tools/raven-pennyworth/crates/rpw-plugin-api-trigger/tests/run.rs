//! The plugin api-trigger (#874), through the service of the core with no HTTP: who may ask, which
//! jobs take requests, parameters, and the number of the build.
#![allow(clippy::expect_used, reason = "tests fail loudly")]

use std::sync::Arc;

use ravenrs_app_server::{ApiRequest, ApiService};
use rpw_core::api::{create_user, service, users_file};
use rpw_core::{Ci, CiOptions, JobSpec};
use rpw_plugin_api::testing::Fake;
use rpw_plugin_api::{BuildStatus, Point, ROLE_READ, ROLE_RUN};
use rpw_plugin_api_trigger::ApiTriggerPlugin;
use serde_json::{Value, json};

const PASSWORD: &str = "senha-boa-de-teste";

struct Setup {
    dir: std::path::PathBuf,
    ci: Arc<Ci>,
    api: ApiService,
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn setup(name: &str) -> Setup {
    let dir = std::env::temp_dir().join(format!("rpw-api-trigger-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let ci =
        Arc::new(Ci::new(CiOptions { data_dir: Some(dir.clone()), ..CiOptions::default() }).expect("a core"));
    ci.add_plugin(Arc::new(ApiTriggerPlugin::new()));
    ci.add_plugin(Arc::new(Fake::new(Point::Step)));
    ci.add_plugin(Arc::new(Fake::new(Point::PipelineFormat)));
    ci.apply_plugins().expect("on");
    let users = users_file(&dir);
    create_user(&users, "ana", PASSWORD, ROLE_READ).expect("the admin");
    create_user(&users, "bia", PASSWORD, ROLE_RUN).expect("bia");
    create_user(&users, "caio", PASSWORD, ROLE_READ).expect("caio");
    let api = service(ci.clone(), &users).expect("the service");
    Setup { dir, ci, api }
}

impl Setup {
    fn token(&mut self, name: &str) -> String {
        let answer = self.api.handle(
            ApiRequest::new("POST", "/api/auth/token").json(&json!({ "name": name, "password": PASSWORD })),
        );
        answer.body["token"].as_str().expect("a token").to_owned()
    }

    fn run(&mut self, token: Option<&str>, body: &Value) -> (u16, Value) {
        let mut request = ApiRequest::new("POST", "/api/ci/run").json(body);
        if let Some(token) = token {
            request = request.bearer(token);
        }
        let answer = self.api.handle(request);
        let body = answer
            .raw
            .map_or(answer.body, |(_, bytes)| serde_json::from_slice(&bytes).unwrap_or(Value::Null));
        (answer.status, body)
    }

    fn get(&mut self, token: &str, path: &str, query: &[(&str, &str)]) -> (u16, Value) {
        let request =
            query.iter().fold(ApiRequest::new("GET", path).bearer(token), |request, (name, value)| {
                request.query(name, value)
            });
        let answer = self.api.handle(request);
        let body = answer
            .raw
            .map_or(answer.body, |(_, bytes)| serde_json::from_slice(&bytes).unwrap_or(Value::Null));
        (answer.status, body)
    }

    fn job(&self, name: &str, api: bool) {
        let pipeline = "Build: compila";
        let mut job = JobSpec::new(name, "fake-lines", pipeline);
        if api {
            job = job.settings(json!({ "triggers": [{ "id": "api" }] }));
        }
        self.ci.save_job(job).expect("saved");
    }
}

#[test]
fn someone_who_may_run_asks_for_a_build_and_gets_its_number() {
    let mut setup = setup("roda");
    setup.job("apps/site", true);
    assert!(setup.ci.watch_triggers().is_empty());
    let bia = setup.token("bia");
    let (status, said) =
        setup.run(Some(&bia), &json!({ "job": "apps/site", "parameters": { "ramo": "main" } }));
    assert_eq!(status, 201, "{said}");
    let number = said["number"].as_u64().expect("a number");
    let (_, again) = setup.run(Some(&bia), &json!({ "job": "apps/site", "parameters": { "ramo": "main" } }));
    assert_eq!(again["number"].as_u64(), Some(number), "an equal request joins the one in the queue");
    setup.ci.work_until_idle("e1").expect("runs");
    let build = setup.ci.build("apps/site", number).expect("build");
    assert_eq!(build.status, BuildStatus::Succeeded);
    assert_eq!((build.cause.as_str(), build.actor.as_deref()), ("pedido pela API", Some("bia")));
    assert_eq!(build.parameters["ramo"], "main");
    let ana = setup.token("ana");
    assert_eq!(setup.run(Some(&ana), &json!({ "job": "apps/site" })).0, 201, "an administrator may run");
}

#[test]
fn someone_who_only_reads_is_refused_and_no_one_is_asked_to_sign_in() {
    let mut setup = setup("recusa");
    setup.job("apps/site", true);
    setup.ci.watch_triggers();
    let caio = setup.token("caio");
    assert_eq!(setup.run(Some(&caio), &json!({ "job": "apps/site" })).0, 403);
    assert_eq!(setup.run(None, &json!({ "job": "apps/site" })).0, 401);
    assert!(setup.ci.queue().expect("queue").is_empty());
}

#[test]
fn a_job_that_does_not_take_requests_and_a_body_that_does_not_fit_are_said() {
    let mut setup = setup("erros");
    setup.job("fechado", false);
    setup.ci.watch_triggers();
    let bia = setup.token("bia");
    let (status, said) = setup.run(Some(&bia), &json!({ "job": "fechado" }));
    assert_eq!(status, 404);
    assert!(said["message"].as_str().unwrap_or_default().contains("não aceita pedidos pela API"), "{said}");
    assert_eq!(setup.run(Some(&bia), &json!({ "parameters": {} })).0, 400);
    assert_eq!(setup.run(Some(&bia), &json!({ "job": "fechado", "parameters": [1] })).0, 400);
}

/// A build asked for with where it runs goes with it, and what cannot be is refused with no build made
/// (#1216).
#[test]
fn where_a_build_runs_is_said_with_it_and_a_machine_that_is_not_there_is_refused() {
    let mut setup = setup("maquina");
    setup.job("apps/site", true);
    setup.ci.watch_triggers();
    let bia = setup.token("bia");
    for (field, value, says) in [
        ("on", json!("nao-existe"), "nao-existe"),
        ("placement", json!("qualquer"), "qualquer"),
        ("on", json!(7), "on é um texto"),
    ] {
        let (status, said) = setup.run(Some(&bia), &json!({ "job": "apps/site", field: value }));
        assert_eq!(status, 400, "{said}");
        assert!(said["message"].as_str().unwrap_or_default().contains(says), "{said}");
    }
    assert!(setup.ci.builds("apps/site").expect("builds").is_empty());
    let (status, said) = setup.run(Some(&bia), &json!({ "job": "apps/site", "placement": "local-first" }));
    assert_eq!(status, 201, "{said}");
}

/// The objective asked is kept apart from the cause, and the job's description stands in when
/// none is asked (#1214).
#[test]
fn the_objective_asked_is_kept_and_the_job_s_description_stands_in() {
    let mut setup = setup("objetivo");
    let job = JobSpec::new("apps/site", "fake-lines", "Build: compila")
        .settings(json!({ "triggers": [{ "id": "api" }] }))
        .description("Publica o site")
        .every_request();
    setup.ci.save_job(job).expect("saved");
    setup.ci.watch_triggers();
    let bia = setup.token("bia");
    let (status, said) =
        setup.run(Some(&bia), &json!({ "job": "apps/site", "objective": "  confere o login  " }));
    assert_eq!(status, 201, "{said}");
    let asked = said["number"].as_u64().expect("a number");
    let (_, said) = setup.run(Some(&bia), &json!({ "job": "apps/site" }));
    let plain = said["number"].as_u64().expect("a number");
    let build = setup.ci.build("apps/site", asked).expect("build");
    assert_eq!(
        (build.cause.as_str(), build.objective.as_deref()),
        ("pedido pela API", Some("confere o login"))
    );
    let build = setup.ci.build("apps/site", plain).expect("build");
    assert_eq!(build.objective.as_deref(), Some("Publica o site"), "the job's description stands in");
    let (_, said) = setup.run(Some(&bia), &json!({ "job": "apps/site", "objective": 7 }));
    assert!(said["message"].as_str().unwrap_or_default().contains("objective"), "{said}");
}

/// An objective past 200 letters is refused with 400 and the reason, and no build is made.
#[test]
fn an_objective_past_200_letters_is_refused_and_no_build_is_made() {
    let mut setup = setup("objetivo-longo");
    setup.job("apps/site", true);
    setup.ci.watch_triggers();
    let bia = setup.token("bia");
    let (status, said) = setup.run(Some(&bia), &json!({ "job": "apps/site", "objective": "x".repeat(201) }));
    assert_eq!(status, 400, "{said}");
    let message = said["message"].as_str().unwrap_or_default();
    assert!(message.contains("objective") && message.contains("201") && message.contains("200"), "{said}");
    assert!(setup.ci.queue().expect("queue").is_empty());
    assert!(setup.ci.builds("apps/site").expect("builds").is_empty());
    let (status, _) = setup.run(Some(&bia), &json!({ "job": "apps/site", "objective": "y".repeat(200) }));
    assert_eq!(status, 201, "200 letters fit");
}

/// Someone who only reads sees the objective of a build, and may not ask for one (#1214).
#[test]
fn someone_who_only_reads_sees_the_objective_and_may_not_run() {
    let mut setup = setup("objetivo-leitor");
    setup.job("apps/site", true);
    setup.ci.watch_triggers();
    let bia = setup.token("bia");
    let (_, said) = setup.run(Some(&bia), &json!({ "job": "apps/site", "objective": "confere o login" }));
    let number = said["number"].as_u64().expect("a number");
    let caio = setup.token("caio");
    let (status, said) =
        setup.get(&caio, "/api/ci/build", &[("job", "apps/site"), ("number", &number.to_string())]);
    assert_eq!(status, 200, "{said}");
    assert_eq!(said["build"]["objective"], "confere o login");
    let (status, said) = setup.get(&caio, "/api/ci/jobs", &[]);
    assert_eq!(status, 200, "{said}");
    assert!(said[0].get("objective").is_some(), "{said}");
    let (status, _) = setup.run(Some(&caio), &json!({ "job": "apps/site", "objective": "outro" }));
    assert_eq!(status, 403);
    assert_eq!(setup.ci.builds("apps/site").expect("builds").len(), 1);
}
