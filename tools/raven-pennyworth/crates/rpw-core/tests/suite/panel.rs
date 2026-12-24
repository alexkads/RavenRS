//! What the panel reads and does (#884–#890), through the service with no HTTP: the screens of the
//! plugins on, the overview, the occupancy, acting on builds by role, the plugins, people, the
//! audit, the files of the panel and the live watch.

use std::cell::RefCell;
use std::sync::Arc;

use ravenrs_app::{ModelNode, Module, ModuleManifest};
use ravenrs_app_server::{ApiRequest, ApiService};
use rpw_core::api::{create_user, service_with};
use rpw_core::panel::{LiveWatch, PanelOptions};
use rpw_core::{Ci, JobSpec};
use rpw_plugin_api::testing::Fake;
use rpw_plugin_api::{BuildRequest, CiPlugin, Point, ROLE_READ, ROLE_RUN};
use serde_json::{Value, json};

use crate::common::OnDisk;

const PASSWORD: &str = "uma-senha-boa-de-teste";

/// A plugin that puts a page in the menu and a tab on the page of a build, the way a module of
/// `ravenrs-app` puts a dashboard in the model.
struct Telas;

impl Module for Telas {
    fn name(&self) -> &str {
        "telas"
    }
    fn manifest(&self) -> ModuleManifest {
        ModuleManifest::new().version("1.0.0").unwrap_or_default()
    }
    fn extend_model(&self, root: &mut ModelNode) {
        let dashboard = |name: &str, caption: &str, control: &str| {
            ModelNode::new(format!("{name}_DashboardView"))
                .with("Kind", "DashboardView")
                .with("Caption", caption)
                .child(
                    ModelNode::new("Items").child(
                        ModelNode::new("dados")
                            .with("Caption", caption)
                            .with("Control", control)
                            .with("Index", 0),
                    ),
                )
        };
        if let Some(views) = root.children.iter_mut().find(|n| n.id == "Views") {
            views.children.push(dashboard("travas", "Travas", "/api/ci/telas/travas"));
            views.children.push(dashboard("cobertura", "Cobertura", "/api/ci/telas/{job}/{number}"));
        }
        if let Some(navigation) = root.children.iter_mut().find(|n| n.id == "NavigationItems") {
            navigation.children.push(ModelNode::new("Servidor").with("Caption", "Servidor").child(
                ModelNode::new("travas").with("Caption", "Travas").with("View", "travas_DashboardView"),
            ));
            navigation.children.push(
                ModelNode::new("build").with("Caption", "build").child(
                    ModelNode::new("cobertura")
                        .with("Caption", "Cobertura")
                        .with("View", "cobertura_DashboardView"),
                ),
            );
        }
    }
}

impl CiPlugin for Telas {}

struct Painel {
    disk: OnDisk,
    ci: Arc<Ci>,
    api: ApiService,
    files: std::path::PathBuf,
}

fn painel(name: &str) -> Painel {
    let disk = OnDisk::new(name);
    let ci = Arc::new(disk.open(rpw_core::MemorySecrets::default()));
    ci.add_plugin(Arc::new(Telas));
    ci.add_plugin(Arc::new(Fake::new(Point::Step)));
    ci.add_plugin(Arc::new(Fake::new(Point::PipelineFormat)));
    ci.apply_plugins().expect("on");
    let users = rpw_core::api::users_file(&disk.dir);
    create_user(&users, "ana", PASSWORD, ROLE_READ).expect("the first, an administrator");
    create_user(&users, "bia", PASSWORD, ROLE_RUN).expect("bia");
    create_user(&users, "caio", PASSWORD, ROLE_READ).expect("caio");
    let files = disk.dir.join("web");
    std::fs::create_dir_all(files.join("pkg")).expect("the folder of the panel");
    std::fs::write(files.join("index.html"), "<!doctype html><title>Raven Pennyworth</title>")
        .expect("index");
    std::fs::write(files.join("pkg/painel.wasm"), b"\0asm").expect("wasm");
    let options = PanelOptions {
        executors: 2,
        files: Some(files.clone()),
        version: "0.1.0".to_owned(),
        users_file: None,
        keep_days: None,
    };
    let api = service_with(ci.clone(), &users, options).expect("the service");
    Painel { disk, ci, api, files }
}

impl Painel {
    fn token(&mut self, name: &str) -> String {
        let answer = self.api.handle(
            ApiRequest::new("POST", "/api/auth/token").json(&json!({ "name": name, "password": PASSWORD })),
        );
        assert_eq!(answer.status, 200, "{answer:?}");
        answer.body["token"].as_str().expect("a token").to_owned()
    }

    fn ask(&mut self, method: &str, path: &str, token: Option<&str>, body: Option<Value>) -> (u16, Value) {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let mut request = ApiRequest::new(method, path);
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            request = request.query(k, v);
        }
        if let Some(token) = token {
            request = request.bearer(token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let answer = self.api.handle(request);
        let body = match &answer.raw {
            Some((_, bytes)) => {
                serde_json::from_slice(bytes).unwrap_or_else(|_| json!(String::from_utf8_lossy(bytes)))
            }
            None => answer.body.clone(),
        };
        (answer.status, body)
    }

    fn get(&mut self, path: &str, token: &str) -> (u16, Value) {
        self.ask("GET", path, Some(token), None)
    }

    fn post(&mut self, path: &str, token: &str, body: Value) -> (u16, Value) {
        self.ask("POST", path, Some(token), Some(body))
    }

    /// A job with two stages, built once.
    fn built(&self, job: &str) -> u64 {
        self.ci.save_job(JobSpec::new(job, "fake-lines", "Compilar: compila\nTestar: testa")).expect("saved");
        let n = self.ci.request_build(BuildRequest::new(job, "teste")).expect("asked").number;
        self.ci.work_until_idle("executor-1").expect("runs");
        n
    }
}

#[test]
fn a_plugin_puts_a_page_and_a_tab_and_switched_off_takes_them_away() {
    let mut painel = painel("painel-telas");
    let token = painel.token("caio");
    let (status, screens) = painel.get("/api/ci/screens", &token);
    assert_eq!(status, 200, "{screens}");
    let screens = screens.as_array().expect("a list");
    assert_eq!(screens.len(), 2, "{screens:?}");
    let page = screens.iter().find(|s| s["kind"] == "page").expect("a page");
    assert_eq!(page["caption"], "Travas");
    assert_eq!(page["group"], "Servidor");
    assert_eq!(page["items"][0]["source"], "/api/ci/telas/travas");
    let tab = screens.iter().find(|s| s["kind"] == "build_tab").expect("a tab");
    assert_eq!(tab["items"][0]["source"], "/api/ci/telas/{job}/{number}");
    painel.ci.disable_plugin("telas").expect("off");
    let (_, screens) = painel.get("/api/ci/screens", &token);
    assert_eq!(screens, json!([]), "a plugin switched off leaves the panel");
}

#[test]
fn the_overview_has_every_job_with_its_last_build_and_trend() {
    let mut painel = painel("painel-visao");
    painel.built("apps/site");
    painel.built("apps/site");
    painel.ci.save_job(JobSpec::new("api", "fake-lines", "Compilar: compila")).expect("a job never built");
    let token = painel.token("caio");
    let (status, overview) = painel.get("/api/ci/overview", &token);
    assert_eq!(status, 200, "{overview}");
    let jobs = overview["jobs"].as_array().expect("jobs");
    let site = jobs.iter().find(|j| j["name"] == "apps/site").expect("the site");
    assert_eq!(site["folder"], "apps");
    assert_eq!(site["last"]["number"], 2);
    assert_eq!(site["last"]["status"], "succeeded");
    assert_eq!(site["trend_ms"].as_array().map(Vec::len), Some(2));
    let never = jobs.iter().find(|j| j["name"] == "api").expect("the api");
    assert!(never["last"].is_null());
    assert_eq!(overview["formats"], json!(["fake-lines"]));
    let (_, server) = painel.get("/api/ci/server", &token);
    assert_eq!(server["executors"], 2);
    assert_eq!(server["version"], "0.1.0");
}

#[test]
fn the_occupancy_says_which_executor_ran_each_build() {
    let mut painel = painel("painel-ocupacao");
    let n = painel.built("site");
    let token = painel.token("caio");
    let (status, occupancy) = painel.get("/api/ci/occupancy?since_ms=0", &token);
    assert_eq!(status, 200, "{occupancy}");
    let names: Vec<&str> = occupancy["executors"]
        .as_array()
        .expect("executors")
        .iter()
        .filter_map(|e| e["name"].as_str())
        .collect();
    assert_eq!(names, ["executor-1", "executor-2"]);
    let build = &occupancy["builds"][0];
    assert_eq!(build["number"], n);
    assert_eq!(build["worker"], "executor-1");
    assert!(build["start_ms"].as_i64().is_some() && build["end_ms"].as_i64().is_some(), "{build}");
}

#[test]
fn only_executors_and_administrators_act_on_builds() {
    let mut painel = painel("painel-acoes");
    let n = painel.built("site");
    let (caio, bia) = (painel.token("caio"), painel.token("bia"));
    let asked = json!({ "job": "site", "number": n });
    for path in ["/api/ci/cancel", "/api/ci/rebuild", "/api/ci/priority"] {
        assert_eq!(painel.post(path, &caio, asked.clone()).0, 403, "{path}: a reader");
    }
    let (status, again) = painel.post("/api/ci/rebuild", &bia, asked);
    assert_eq!(status, 200, "{again}");
    let again = again["number"].as_u64().expect("a number");
    let (status, cancelled) = painel.post("/api/ci/cancel", &bia, json!({ "job": "site", "number": again }));
    assert_eq!(status, 200, "{cancelled}");
    assert_eq!(cancelled["status"], "cancelled");
    let (status, _) = painel.post("/api/ci/cancel", &bia, json!({ "job": "site" }));
    assert_eq!(status, 400, "the number is missing");
}

#[test]
fn a_pipeline_is_checked_with_its_lines_and_saved_only_by_an_administrator() {
    let mut painel = painel("painel-pipeline");
    let (caio, ana) = (painel.token("caio"), painel.token("ana"));
    let wrong = json!({ "format": "fake-lines", "text": "Compilar: compila\nsem dois pontos" });
    let (status, checked) = painel.post("/api/ci/pipeline/check", &caio, wrong.clone());
    assert_eq!(status, 200);
    assert_eq!(checked["errors"][0]["line"], 2, "{checked}");
    let job = |text: &str| json!({ "name": "novo", "format": "fake-lines", "pipeline": text });
    assert_eq!(painel.post("/api/ci/job", &caio, job("Compilar: compila")).0, 403);
    let (status, refused) = painel.post("/api/ci/job", &ana, job("sem dois pontos"));
    assert_eq!(status, 400, "{refused}");
    assert_eq!(refused["errors"][0]["line"], 1);
    let (status, _) = painel.post("/api/ci/job", &ana, job("Compilar: compila"));
    assert_eq!(status, 200);
    assert_eq!(painel.ci.job("novo").expect("saved").pipeline, "Compilar: compila");
    let (status, _) = painel.post("/api/ci/pipeline/check", &caio, json!({ "format": "yaml", "text": "" }));
    assert_eq!(status, 404, "no plugin reads that format");
}

#[test]
fn an_administrator_switches_plugins_makes_people_and_reads_the_audit() {
    let mut painel = painel("painel-admin");
    let (bia, ana) = (painel.token("bia"), painel.token("ana"));
    for path in ["/api/ci/plugins", "/api/ci/users", "/api/ci/audit"] {
        assert_eq!(painel.get(path, &bia).0, 403, "{path}: an executor");
    }
    let (status, plugins) = painel.get("/api/ci/plugins", &ana);
    assert_eq!(status, 200);
    assert!(plugins.as_array().expect("a list").iter().any(|p| p["name"] == "telas"));
    let (status, _) = painel.post("/api/ci/plugins/disable", &ana, json!({ "name": "telas" }));
    assert_eq!(status, 200);
    assert!(painel.ci.registry().on().iter().all(|p| p.name() != "telas"));
    let (status, _) = painel.post("/api/ci/plugins/enable", &ana, json!({ "name": "telas" }));
    assert_eq!(status, 200);
    let made = json!({ "name": "davi", "password": PASSWORD, "role": ROLE_READ, "definitive": true });
    let (status, said) = painel.post("/api/ci/users", &ana, made);
    assert_eq!(status, 200, "{said}");
    let (_, users) = painel.get("/api/ci/users", &ana);
    let davi = users.as_array().expect("people").iter().find(|u| u["name"] == "davi").expect("davi");
    assert_eq!(davi["roles"], json!([ROLE_READ]));
    let davi = painel.token("davi");
    assert_eq!(painel.get("/api/ci/overview", &davi).0, 200, "davi reads");
    let (_, audit) = painel.get("/api/ci/audit", &ana);
    let said: Vec<&str> =
        audit.as_array().expect("lines").iter().filter_map(|l| l["what"].as_str()).collect();
    assert!(said.contains(&"desligou o plugin telas"), "{said:?}");
    assert!(said.contains(&"criou o usuário davi com o papel Leitores"), "{said:?}");
}

/// Who gave the password is not who uses it (#1173): the provisional one is said once, only administrators make
/// it, and it opens nothing but the choice of another.
#[test]
fn somebody_made_by_an_administrator_chooses_a_password_before_anything_else() {
    let mut painel = painel("painel-provisoria");
    let (caio, bia, ana) = (painel.token("caio"), painel.token("bia"), painel.token("ana"));
    for reader in [&caio, &bia] {
        assert_eq!(painel.post("/api/ci/users", reader, json!({ "name": "eva" })).0, 403);
        assert_eq!(painel.post("/api/ci/users/password", reader, json!({ "name": "ana" })).0, 403);
    }
    assert_eq!(painel.post("/api/ci/users", &ana, json!({ "name": "eva", "definitive": true })).0, 400);
    let (status, made) = painel.post("/api/ci/users", &ana, json!({ "name": "eva", "role": ROLE_RUN }));
    assert_eq!((status, &made["must_change_password"]), (200, &json!(true)), "{made}");
    let given = made["password"].as_str().expect("said once").to_owned();
    assert!(!painel.get("/api/ci/users", &ana).1.to_string().contains(&given));
    assert!(!painel.get("/api/ci/audit", &ana).1.to_string().contains(&given));

    let enter = |painel: &mut Painel, password: &str| {
        let body = json!({ "name": "eva", "password": password });
        let answer = painel.api.handle(ApiRequest::new("POST", "/api/auth/token").json(&body));
        (answer.status, answer.body)
    };
    let (_, entered) = enter(&mut painel, &given);
    assert_eq!(entered["must_change_password"], true, "{entered}");
    let eva = entered["token"].as_str().expect("a token").to_owned();
    for path in ["/api/ci/overview", "/api/me"] {
        let (status, why) = painel.get(path, &eva);
        assert_eq!((status, &why["error"]), (403, &json!("password_change_required")), "{path}: {why}");
    }
    let (status, _) =
        painel.post("/api/auth/password", &eva, json!({ "current": given, "new": "só a eva sabe" }));
    assert_eq!(status, 200);
    assert_eq!(painel.get("/api/ci/overview", &eva).0, 200);

    // She forgot it: another provisional one, and the one she chose is worth nothing.
    let (status, again) = painel.post("/api/ci/users/password", &ana, json!({ "name": "eva" }));
    assert_eq!(status, 200, "{again}");
    assert_eq!(enter(&mut painel, "só a eva sabe").0, 401);
    let provisional = again["password"].as_str().expect("a password").to_owned();
    assert_eq!(enter(&mut painel, &provisional).1["must_change_password"], true);
    let (_, audit) = painel.get("/api/ci/audit", &ana);
    assert!(audit.to_string().contains("gerou uma senha provisória para eva"), "{audit}");
}

/// A key is chosen without a doubt or not at all (#1382), and what is done at `/api/auth/keys` is in the audit too.
#[test]
fn a_key_is_revoked_by_its_name_or_id_and_each_change_is_in_the_audit() {
    let mut painel = painel("painel-chaves");
    let (ana, bia) = (painel.token("ana"), painel.token("bia"));
    let make = |painel: &mut Painel, name: &str| {
        let (status, made) = painel.post("/api/auth/keys", &ana, json!({ "name": name, "user": "caio" }));
        assert_eq!(status, 201, "{made}");
        let text = |field: &str| made[field].as_str().expect("text").to_owned();
        (text("id"), text("key"))
    };
    let (first, _) = make(&mut painel, "script");
    let (second, key) = make(&mut painel, "script");
    let (third, _) = make(&mut painel, "sala");
    let revoke = |painel: &mut Painel, who: &str, asked: &str| {
        painel.ask("DELETE", &format!("/api/ci/users/keys?name=caio&key={asked}"), Some(who), None)
    };
    assert_eq!(revoke(&mut painel, &bia, &second).0, 403, "an executor");
    let (status, why) = revoke(&mut painel, &ana, "script");
    assert_eq!(status, 400, "two are called that: {why}");
    let said = why["message"].as_str().expect("why");
    assert!(said.contains(&first[..8]) && said.contains(&second[..8]), "{said}");
    assert_eq!(revoke(&mut painel, &ana, &second[..4]).0, 404, "too short to be sure");
    let (status, why) = revoke(&mut painel, &ana, &key);
    assert_eq!(status, 404, "the key itself is not how it is called");
    assert!(!why.to_string().contains(&key), "and it is not said back: {why}");
    assert_eq!(painel.get("/api/ci/users/keys?name=caio", &ana).1.as_array().map(Vec::len), Some(3));

    assert_eq!(painel.get("/api/me", &key).0, 200);
    let (status, ended) = revoke(&mut painel, &ana, &second[..8]);
    assert_eq!((status, &ended["revoked"]["id"]), (200, &json!(second)), "{ended}");
    assert_eq!(painel.get("/api/me", &key).0, 401);
    assert_eq!(revoke(&mut painel, &ana, "sala").0, 200);
    assert_eq!(painel.ask("DELETE", &format!("/api/auth/keys/{first}"), Some(&ana), None).0, 200);
    let (_, left) = painel.get("/api/ci/users/keys?name=caio", &ana);
    assert_eq!(left, json!([]), "none is left");
    assert_eq!(painel.get("/api/ci/users/keys?name=eva", &ana).0, 404);
    assert_eq!(painel.get("/api/ci/users/keys", &ana).0, 400);

    let (_, audit) = painel.get("/api/ci/audit", &ana);
    let lines: Vec<&str> =
        audit.as_array().expect("lines").iter().filter_map(|line| line["what"].as_str()).collect();
    for (id, name) in [(&first, "script"), (&second, "script"), (&third, "sala")] {
        for did in ["criou", "revogou"] {
            let line = format!("{did} a chave {name} ({}) de caio", &id[..8]);
            assert_eq!(lines.iter().filter(|said| **said == line).count(), 1, "{line}: {lines:?}");
        }
    }
}

/// A folder of data from before the server kept when keys are used (#1382): its keys go on, say no date of
/// making, and can be revoked.
#[test]
fn a_key_from_an_older_server_is_listed_used_and_revoked() {
    let mut painel = painel("painel-chave-antiga");
    let file = rpw_core::api::users_file(&painel.disk.dir);
    let key = rpw_core::api::issue_user_key(&painel.ci, &file, "caio", "antiga", None, "ana").expect("made");
    let old = rusqlite::Connection::open(&file).expect("the people");
    old.execute_batch("DROP TABLE ci_securityapikeyuse").expect("as an older server left it");
    drop(old);
    let only = || rpw_core::api::user_keys(&file, "caio").expect("the keys").remove(0);
    let before = only();
    assert_eq!((before.works, before.created, before.used), (true, None, None));
    assert_eq!(painel.get("/api/me", &key).0, 200);
    let after = only();
    assert_eq!((after.created, after.used.is_some()), (None, true), "used now, made nobody knows when");
    rpw_core::api::revoke_user_key(&painel.ci, &file, "caio", "antiga", "ana").expect("revoked");
    assert_eq!(painel.get("/api/me", &key).0, 401);
}

/// The key of an agent goes with the agent (#1382): ended alone, the machine would stay on the list with
/// nothing that lets it in.
#[test]
fn the_key_of_an_agent_leaves_with_the_agent() {
    let mut painel = painel("painel-chave-de-agente");
    let ana = painel.token("ana");
    let token = painel.ci.agent_token("linux-1", &["linux".to_owned()], 1).expect("a token");
    let hello = rpw_core::agents::Hello::default();
    let join = rpw_core::agents::Join { name: "linux-1".to_owned(), token, hello };
    painel.ci.agent_join(&join).expect("it comes in");
    let path = "/api/ci/users/keys?name=agente:linux-1";
    let (_, keys) = painel.get(path, &ana);
    let id = keys[0]["id"].as_str().expect("a key").to_owned();
    let (status, why) = painel.ask("DELETE", &format!("{path}&key={id}"), Some(&ana), None);
    assert_eq!(status, 400, "{why}");
    assert!(why["message"].as_str().is_some_and(|why| why.contains("agentes remover linux-1")), "{why}");
    painel.ci.remove_agent("linux-1").expect("removed");
    assert_eq!(painel.get(path, &ana).1, json!([]));
}

/// The first administrator comes from the panel, with the code of this server, and only once (#1173).
#[test]
fn the_first_access_needs_the_code_and_happens_once() {
    let disk = OnDisk::new("painel-primeiro");
    let ci = Arc::new(disk.open(rpw_core::MemorySecrets::default()));
    let users = rpw_core::api::users_file(&disk.dir);
    let made = rpw_core::first_access::prepare(&disk.dir, Some("http://127.0.0.1:8090/painel/"))
        .expect("prepared")
        .expect("nobody is there");
    assert!(made.line().contains(&format!("http://127.0.0.1:8090/painel/#codigo={}", made.code)));
    let file = disk.dir.join(rpw_core::first_access::FIRST_ACCESS_FILE);
    #[cfg(unix)]
    {
        let mode = std::os::unix::fs::PermissionsExt::mode(&file.metadata().expect("kept").permissions());
        assert_eq!(mode & 0o777, 0o600);
    }
    let again = rpw_core::first_access::prepare(&disk.dir, None).expect("prepared").expect("still nobody");
    assert_eq!(again.code, made.code, "a restart keeps the code somebody copied");
    let mut api = service_with(ci, &users, PanelOptions::default()).expect("the service");
    let mut ask = |method: &str, body: Option<Value>| {
        let mut request = ApiRequest::new(method, "/api/auth/setup");
        if let Some(body) = body {
            request = request.json(&body);
        }
        let answer = api.handle(request);
        (answer.status, answer.body)
    };
    assert_eq!(ask("GET", None).1["needed"], true);
    let with = |code: &str| Some(json!({ "name": "ana", "password": PASSWORD, "code": code }));
    let (status, why) = ask("POST", with("AAAA-AAAA"));
    assert_eq!(status, 403, "{why}");
    assert!(why["message"].as_str().is_some_and(|why| why.contains("código não confere")), "{why}");
    assert_eq!(ask("GET", None).1["needed"], true, "nothing was made");
    let (status, entered) = ask("POST", with(&made.code));
    assert_eq!(status, 201, "{entered}");
    assert!(entered["token"].is_string(), "in at once: {entered}");
    assert_eq!(ask("GET", None).1["needed"], false);
    assert!(!file.exists());
    assert_eq!(ask("POST", with(&made.code)).0, 409);
    assert!(rpw_core::first_access::prepare(&disk.dir, None).expect("prepared").is_none());
}

/// Guessing goes nowhere: after a few wrong codes, the one written down is worth nothing.
#[test]
fn the_code_of_the_first_access_changes_after_a_few_wrong_ones() {
    let disk = OnDisk::new("painel-codigos");
    let ci = Arc::new(disk.open(rpw_core::MemorySecrets::default()));
    let first = rpw_core::first_access::prepare(&disk.dir, None).expect("prepared").expect("nobody");
    let mut api = service_with(ci, &rpw_core::api::users_file(&disk.dir), PanelOptions::default())
        .expect("the service");
    for _ in 0..5 {
        let body = json!({ "name": "ana", "password": PASSWORD, "code": "AAAA-AAAA" });
        assert_eq!(api.handle(ApiRequest::new("POST", "/api/auth/setup").json(&body)).status, 403);
    }
    let now = rpw_core::first_access::waiting(&disk.dir).expect("another one");
    assert_ne!(now.code, first.code);
    let body = json!({ "name": "ana", "password": PASSWORD, "code": first.code });
    assert_eq!(api.handle(ApiRequest::new("POST", "/api/auth/setup").json(&body)).status, 403);
}

#[test]
fn the_files_of_the_panel_come_with_no_one_signed_in_and_never_from_outside_its_folder() {
    let mut painel = painel("painel-arquivos");
    let index = painel.api.handle(ApiRequest::new("GET", "/painel/"));
    assert_eq!(index.status, 200);
    let (kind, bytes) = index.raw.expect("raw");
    assert!(kind.starts_with("text/html"));
    assert!(String::from_utf8_lossy(&bytes).contains("Raven Pennyworth"));
    let wasm = painel.api.handle(ApiRequest::new("GET", "/painel/pkg/painel.wasm"));
    assert_eq!(wasm.raw.expect("raw").0, "application/wasm");
    assert!(painel.files.join("index.html").exists());
    let outside = painel.api.handle(ApiRequest::new("GET", "/painel/../usuarios.sqlite"));
    assert!(outside.status == 400 || outside.status == 404, "{outside:?}");
    let missing = painel.api.handle(ApiRequest::new("GET", "/painel/nada.js"));
    assert_eq!(missing.status, 404);
    let token = painel.token("caio");
    assert_eq!(painel.get("/api/ci/screens", &token).0, 200);
}

#[test]
fn the_live_watch_tells_the_lines_and_the_status_of_builds() {
    let painel = painel("painel-ao-vivo");
    let n = painel.built("site");
    let heard = RefCell::new(Vec::new());
    LiveWatch::look_once(&painel.ci, &|kind, data| heard.borrow_mut().push((kind.to_owned(), data)));
    let heard = heard.into_inner();
    assert!(
        heard
            .iter()
            .any(|(kind, data)| kind == "build" && data["number"] == n && data["status"] == "succeeded"),
        "{heard:?}"
    );
    let watch = LiveWatch::start(painel.ci.clone(), std::time::Duration::from_millis(10), |_, _| {});
    drop(watch);
}

#[test]
fn the_build_says_when_each_stage_ran_and_which_plugins_it_used() {
    let mut painel = painel("painel-estagios");
    let n = painel.built("site");
    let token = painel.token("caio");
    let (status, body) = painel.get(&format!("/api/ci/build?job=site&number={n}"), &token);
    assert_eq!(status, 200, "{body}");
    // The time of a stage comes from when its steps started and ended, kept by the queue: the
    // steps of the tests write no line and still each stage says when it ran (#1230).
    let stages = body["stages"].as_array().expect("stages").len();
    let times = body["stage_times"].as_array().expect("stage_times");
    assert_eq!(times.len(), stages, "{body}");
    assert!(times.iter().all(|t| t["end_ms"].as_i64() >= t["start_ms"].as_i64()), "{body}");
    assert!(body["started_ms"].as_i64().is_some(), "{body}");
    let plugins: Vec<&str> =
        body["plugins"].as_array().expect("plugins").iter().filter_map(Value::as_str).collect();
    assert!(plugins.contains(&"fake-step") && plugins.contains(&"fake-pipeline-format"), "{plugins:?}");
    assert_eq!(body["build"]["worker"], "executor-1");
    assert_eq!(body["build"]["commit"], Value::Null, "a job with no code fetches no commit");
}

#[test]
fn the_history_has_every_build_newest_first_and_pages_by_time() {
    let mut painel = painel("painel-historico");
    let first = painel.built("site");
    let second = painel.built("api");
    let token = painel.token("caio");
    let (status, body) = painel.get("/api/ci/history?limit=1", &token);
    assert_eq!(status, 200, "{body}");
    let builds = body["builds"].as_array().expect("builds");
    assert_eq!(builds.len(), 1, "the limit");
    assert_eq!((builds[0]["job"].as_str(), builds[0]["number"].as_u64()), (Some("api"), Some(second)));
    let before = builds[0]["created_ms"].as_i64().expect("when") + 1;
    let (_, all) = painel.get(&format!("/api/ci/history?before_ms={before}"), &token);
    let jobs: Vec<(&str, u64)> = all["builds"]
        .as_array()
        .expect("builds")
        .iter()
        .filter_map(|b| Some((b["job"].as_str()?, b["number"].as_u64()?)))
        .collect();
    assert!(jobs.contains(&("site", first)) && jobs.contains(&("api", second)), "{jobs:?}");
    assert_eq!(painel.ask("GET", "/api/ci/history", None, None).0, 401, "only for who signed in");
}

#[test]
fn the_overview_and_the_occupancy_tell_the_agents_and_what_runs_now() {
    let mut painel = painel("painel-agentes");
    painel.built("site");
    let token = painel.token("caio");
    let (_, overview) = painel.get("/api/ci/overview", &token);
    assert_eq!(overview["agents"]["total"], 0, "{overview}");
    assert_eq!(overview["running_now"], json!([]), "nothing runs after the build");
    assert_eq!(overview["jobs"][0]["last"]["worker"], "executor-1", "{overview}");
    let (_, occupancy) = painel.get("/api/ci/occupancy?since_ms=0", &token);
    assert_eq!(occupancy["agents"], json!([]), "{occupancy}");
    assert_eq!(occupancy["templates"], json!([]), "{occupancy}");
    assert_eq!(occupancy["builds"][0]["waiting"], Value::Null, "an ended build waits for nothing");
}

#[test]
fn an_administrator_changes_the_settings_of_a_plugin_and_makes_a_token_for_an_agent() {
    let mut painel = painel("painel-config-plugin");
    let (ana, bia) = (painel.token("ana"), painel.token("bia"));
    let asked = json!({ "name": "telas", "settings": { "limite": 3 } });
    assert_eq!(painel.post("/api/ci/plugins/settings", &bia, asked.clone()).0, 403, "only administrators");
    let (status, body) = painel.post("/api/ci/plugins/settings", &ana, asked);
    assert_eq!(status, 200, "{body}");
    let (_, plugins) = painel.get("/api/ci/plugins", &ana);
    let telas =
        plugins.as_array().expect("plugins").iter().find(|p| p["name"] == "telas").cloned().expect("telas");
    assert_eq!(telas["settings"]["limite"], 3, "{telas}");
    assert_eq!(
        painel.post("/api/ci/plugins/settings", &ana, json!({ "name": "telas", "settings": 3 })).0,
        400
    );

    let (status, token) =
        painel.post("/api/ci/agents/token", &ana, json!({ "name": "linux-1", "labels": ["linux"] }));
    assert_eq!(status, 200, "{token}");
    assert!(token["token"].as_str().is_some_and(|t| !t.is_empty()), "{token}");
    assert_eq!(painel.post("/api/ci/agents/token", &bia, json!({ "name": "linux-2" })).0, 403);
}
