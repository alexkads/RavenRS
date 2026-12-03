//! Staying signed in on a device, and the first access of a server nobody signs in to yet (#1175, #1173).
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use ravenrs_app::{
    AuditMode, AuditSettings, MemoryDatabase, ObjectSpace, Query, Role, SECURITY_AUDIT_ENTRY, SECURITY_ROLE,
    SECURITY_USER, SECURITY_USER_ROLE, SpaceMaker, UserDirectory, Value, audit_entity, hash_password,
    security_entities,
};
use ravenrs_app_server::{
    ApiRequest, ApiResponse, ApiService, FirstAccess, REMEMBERED_DEVICE, remembered_device_entity,
};
use serde_json::{Value as Json, json};

const PASSWORD: &str = "uma-senha-de-teste";

fn roles() -> Vec<Role> {
    vec![Role::new("Administradores").administrative(), Role::new("Leitores")]
}

fn space_of(database: &MemoryDatabase) -> SpaceMaker {
    let database = database.clone();
    Rc::new(move || Box::new(database.space()) as Box<dyn ObjectSpace>)
}

fn database(with_devices: bool) -> MemoryDatabase {
    let devices = with_devices.then(remembered_device_entity);
    let entities = security_entities().into_iter().chain([audit_entity()]).chain(devices).collect();
    MemoryDatabase::new(entities).unwrap()
}

fn person(database: &MemoryDatabase, name: &str, role: &str) {
    let mut space = database.space();
    let found = space.query(SECURITY_ROLE, &Query::all()).unwrap();
    let role = found.iter().find(|found| found.get("name") == Value::Text(role.into())).unwrap().get("id");
    let mut user = space.new_object(SECURITY_USER).unwrap();
    let key = user.get("id");
    user.set("name", name);
    user.set("password_hash", hash_password(PASSWORD).unwrap());
    user.set("must_change_password", false);
    space.save(user).unwrap();
    let mut link = space.new_object(SECURITY_USER_ROLE).unwrap();
    link.set("user_id", key);
    link.set("role_id", role);
    space.save(link).unwrap();
    space.commit().unwrap();
}

fn change_user(database: &MemoryDatabase, name: &str, field: &str, value: impl Into<Value>) {
    let mut space = database.space();
    let users = space.query(SECURITY_USER, &Query::all()).unwrap();
    let mut user = users.into_iter().find(|user| user.get("name") == Value::Text(name.into())).unwrap();
    user.set(field, value);
    space.save(user).unwrap();
    space.commit().unwrap();
}

/// A server over `database`, as one that just started: what was in memory is gone.
fn started(database: &MemoryDatabase) -> ApiService {
    ApiService::new(space_of(database), roles())
        .unwrap()
        .title("Teste")
        .audit(AuditSettings::new(AuditMode::Full))
        .refresh_leeway(Duration::ZERO)
}

/// `ana`, an administrator, and `bia`.
fn people() -> (MemoryDatabase, ApiService) {
    let database = database(true);
    UserDirectory::new(space_of(&database), roles())
        .unwrap()
        .create_first_administrator("ana", PASSWORD)
        .unwrap();
    person(&database, "bia", "Leitores");
    let service = started(&database);
    (database, service)
}

fn post(service: &mut ApiService, path: &str, body: Json) -> ApiResponse {
    service.handle(ApiRequest::new("POST", path).client("10.0.0.7").json(&body))
}

fn keep(service: &mut ApiService, who: &str, device: &str) -> Json {
    let body = json!({ "name": who, "password": PASSWORD, "keep": true, "device": device });
    let answer = post(service, "/api/auth/token", body);
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    answer.body
}

fn refresh(service: &mut ApiService, token: &Json) -> ApiResponse {
    post(service, "/api/auth/refresh", json!({ "refresh": token }))
}

fn me(service: &mut ApiService, token: &Json) -> u16 {
    service.handle(ApiRequest::new("GET", "/api/me").bearer(token.as_str().unwrap())).status
}

fn devices(service: &mut ApiService, token: &Json, query: &[(&str, &str)]) -> ApiResponse {
    let mut asked = ApiRequest::new("GET", "/api/auth/sessions").bearer(token.as_str().unwrap());
    for (name, value) in query {
        asked = asked.query(name, value);
    }
    service.handle(asked)
}

#[test]
fn only_who_asks_to_stay_gets_a_refresh_token() {
    let (_database, mut service) = people();
    let body = json!({ "name": "ana", "password": PASSWORD });
    let plain = post(&mut service, "/api/auth/token", body).body;
    assert!(plain.get("refresh").is_none() && plain.get("remember_days").is_none());
    assert_eq!(plain["expires_in"], 8 * 3600);
    let kept = keep(&mut service, "ana", "Painel no notebook");
    assert_eq!((&kept["expires_in"], &kept["remember_days"]), (&json!(3600), &json!(30)));
    assert!(kept["refresh"].as_str().unwrap().starts_with("rvr_"));
}

#[test]
fn it_survives_the_server_starting_again_and_turns_at_each_use() {
    let (database, mut service) = people();
    let kept = keep(&mut service, "bia", "Painel");
    let mut service = {
        drop(service);
        started(&database)
    };
    assert_eq!(me(&mut service, &kept["token"]), 401, "the session was in memory");
    let first = refresh(&mut service, &kept["refresh"]);
    assert_eq!(first.status, 200, "{:?}", first.body);
    assert_eq!(me(&mut service, &first.body["token"]), 200);
    assert_ne!(first.body["refresh"], kept["refresh"]);
    let second = refresh(&mut service, &first.body["refresh"]);
    assert_eq!(second.status, 200);

    // The first one again: somebody copied it. The whole family ends, and the trail says so.
    let reused = refresh(&mut service, &kept["refresh"]);
    assert_eq!((reused.status, &reused.body["error"]), (401, &json!("session_reused")));
    assert_eq!(refresh(&mut service, &second.body["refresh"]).status, 401);
    for session in [&first, &second] {
        assert_eq!(me(&mut service, &session.body["token"]), 401);
    }
    let trail = database.space().query(SECURITY_AUDIT_ENTRY, &Query::all()).unwrap();
    assert!(trail.iter().any(|entry| format!("{entry:?}").contains("Refresh token reused")), "{trail:?}");
    assert!(database.space().query(REMEMBERED_DEVICE, &Query::all()).unwrap().is_empty());
}

#[test]
fn two_windows_that_ask_at_once_end_nothing() {
    let (_database, service) = people();
    let mut service = service.refresh_leeway(Duration::from_secs(10));
    let kept = keep(&mut service, "bia", "Painel");
    let first = refresh(&mut service, &kept["refresh"]).body;
    let late = refresh(&mut service, &kept["refresh"]);
    assert_eq!((late.status, &late.body["error"]), (401, &json!("session_renewed")));
    assert_eq!(me(&mut service, &first["token"]), 200);
    assert_eq!(refresh(&mut service, &first["refresh"]).status, 200, "the newer one is good");
}

#[test]
fn it_ends_with_the_days_the_password_and_the_person() {
    let (database, mut service) = people();
    // Not used for too long.
    let kept = keep(&mut service, "bia", "Painel");
    let mut space = database.space();
    let mut device = space.query(REMEMBERED_DEVICE, &Query::all()).unwrap().remove(0);
    let Value::Date(now) = device.get("used") else { panic!("a date") };
    device.set("expires", Value::Date(now));
    space.save(device).unwrap();
    space.commit().unwrap();
    assert_eq!(refresh(&mut service, &kept["refresh"]).body["error"], "session_expired");

    // Another password, wherever it was changed.
    let kept = keep(&mut service, "bia", "Painel");
    change_user(&database, "bia", "password_hash", hash_password("outra-senha-longa").unwrap());
    assert_eq!(refresh(&mut service, &kept["refresh"]).body["error"], "password_changed");
    change_user(&database, "bia", "password_hash", hash_password(PASSWORD).unwrap());

    // Turned off, and on again: nothing from before comes back.
    let kept = keep(&mut service, "bia", "Painel");
    change_user(&database, "bia", "active", false);
    assert_eq!(refresh(&mut service, &kept["refresh"]).status, 401);
    change_user(&database, "bia", "active", true);
    assert_eq!(refresh(&mut service, &kept["refresh"]).status, 401);

    // Signing out ends this one and not the others.
    let (one, other) = (keep(&mut service, "bia", "Um"), keep(&mut service, "bia", "Outro"));
    service.handle(ApiRequest::new("POST", "/api/auth/revoke").bearer(one["token"].as_str().unwrap()));
    assert_eq!(refresh(&mut service, &one["refresh"]).status, 401);
    let other = refresh(&mut service, &other["refresh"]).body;
    // With no session left, the token itself says which device it is.
    post(&mut service, "/api/auth/revoke", json!({ "refresh": other["refresh"] }));
    assert_eq!(refresh(&mut service, &other["refresh"]).status, 401);
}

#[test]
fn a_new_password_ends_every_device_but_the_one_it_was_changed_on() {
    let (_database, mut service) = people();
    let (here, there) = (keep(&mut service, "bia", "Aqui"), keep(&mut service, "bia", "Lá"));
    let changed = service.handle(
        ApiRequest::new("POST", "/api/auth/password")
            .bearer(here["token"].as_str().unwrap())
            .json(&json!({ "current": PASSWORD, "new": "outra-senha-longa" })),
    );
    assert_eq!(changed.status, 200, "{:?}", changed.body);
    assert_eq!(refresh(&mut service, &there["refresh"]).status, 401);
    assert_eq!(refresh(&mut service, &here["refresh"]).status, 401, "of the old password");
    assert_eq!(me(&mut service, &here["token"]), 200);
    let listed = devices(&mut service, &here["token"], &[]).body;
    assert_eq!(listed["items"][0]["name"], "Aqui");
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);
    assert_eq!(refresh(&mut service, &changed.body["refresh"]).status, 200);
}

#[test]
fn each_one_sees_and_ends_their_own_devices_and_administrators_everyones() {
    let (_database, mut service) = people();
    let (ana, bia) = (keep(&mut service, "ana", "Notebook"), keep(&mut service, "bia", "Celular"));
    let mine = devices(&mut service, &bia["token"], &[]).body;
    let items = mine["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(
        (&items[0]["name"], &items[0]["user"], &items[0]["current"], &items[0]["address"]),
        (&json!("Celular"), &json!("bia"), &json!(true), &json!("10.0.0.7"))
    );
    assert!(!mine.to_string().contains("hash"));
    assert_eq!(devices(&mut service, &bia["token"], &[("all", "true")]).status, 403);
    assert_eq!(devices(&mut service, &bia["token"], &[("user", "ana")]).status, 403);
    let all = devices(&mut service, &ana["token"], &[("all", "true")]).body;
    assert_eq!(all["items"].as_array().unwrap().len(), 2);
    let of_ana = devices(&mut service, &ana["token"], &[("user", "ana")]).body["items"][0]["id"].clone();
    let of_bia = items[0]["id"].clone();
    let mut end = |who: &Json, id: &Json| {
        let path = format!("/api/auth/sessions/{}", id.as_str().unwrap());
        service.handle(ApiRequest::new("DELETE", &path).bearer(who["token"].as_str().unwrap())).status
    };
    assert_eq!(end(&bia, &of_ana), 403);
    assert_eq!(end(&ana, &of_bia), 200);
    assert_eq!(end(&ana, &of_bia), 404);
    assert_eq!(me(&mut service, &bia["token"]), 401, "at once, not only at the next renewal");
    assert_eq!(refresh(&mut service, &bia["refresh"]).body["error"], "session_ended");
}

#[test]
fn a_page_gets_it_in_a_cookie_it_cannot_read() {
    let (_database, mut service) = people();
    let body = json!({ "name": "bia", "password": PASSWORD, "keep": true, "cookie": true });
    let signed = post(&mut service, "/api/auth/token", body);
    assert!(signed.body.get("refresh").is_none());
    let cookie = signed.set_cookie.expect("a cookie");
    for part in ["HttpOnly", "Secure", "SameSite=Strict", "Path=/api/auth", "Max-Age=2592000"] {
        assert!(cookie.contains(part), "{part}: {cookie}");
    }
    let pair = cookie.split(';').next().unwrap().to_owned();
    let asked = ApiRequest::new("POST", "/api/auth/refresh").cookie(format!("outro=1; {pair}"));
    let renewed = service.handle(asked.clone());
    assert_eq!(renewed.status, 200, "{:?}", renewed.body);
    assert!(renewed.body.get("refresh").is_none());
    assert_ne!(renewed.set_cookie.as_deref(), Some(cookie.as_str()));
    // Refused, the cookie is taken away.
    let refused = service.handle(asked);
    assert_eq!(refused.status, 401);
    assert!(refused.set_cookie.unwrap().contains("Max-Age=0"));
}

#[test]
fn with_no_days_or_a_storage_that_does_not_know_it_nothing_changes() {
    let (_database, service) = people();
    let mut service = service.remember_days(0);
    let asked = json!({ "name": "ana", "password": PASSWORD, "keep": true });
    let answer = post(&mut service, "/api/auth/token", asked.clone()).body;
    assert!(answer.get("refresh").is_none());
    assert_eq!(answer["expires_in"], 8 * 3600);
    assert_eq!(devices(&mut service, &answer["token"], &[]).body, json!({ "items": [] }));

    let plain = database(false);
    UserDirectory::new(space_of(&plain), roles())
        .unwrap()
        .create_first_administrator("ana", PASSWORD)
        .unwrap();
    let mut service = started(&plain);
    assert!(post(&mut service, "/api/auth/token", asked).body.get("refresh").is_none());
    let door = service.handle(ApiRequest::new("GET", "/api/auth/setup")).body;
    assert_eq!(door, json!({ "needed": false, "remember_days": 0 }));
}

/// A code that is good until somebody uses it.
struct Code(Rc<Cell<bool>>);

impl FirstAccess for Code {
    fn check(&self, code: &str) -> Result<(), String> {
        if code == "7KQX-M2PD" { Ok(()) } else { Err("o código não confere".to_owned()) }
    }
    fn done(&self) {
        self.0.set(true);
    }
}

#[test]
fn the_first_administrator_is_made_once_by_who_brings_the_code() {
    let database = database(true);
    let used = Rc::new(Cell::new(false));
    let mut service = started(&database).first_access(Code(used.clone()));
    let door = |service: &mut ApiService| service.handle(ApiRequest::new("GET", "/api/auth/setup")).body;
    assert_eq!(door(&mut service), json!({ "needed": true, "remember_days": 30 }));
    let asked = |code: &str, password: &str| json!({ "name": "ana", "password": password, "code": code, "keep": true });

    let wrong = post(&mut service, "/api/auth/setup", asked("0000-0000", PASSWORD));
    assert_eq!((wrong.status, &wrong.body["message"]), (403, &json!("o código não confere")));
    assert_eq!(post(&mut service, "/api/auth/setup", asked("7KQX-M2PD", "curta")).status, 422);
    assert!(UserDirectory::new(space_of(&database), roles()).unwrap().is_empty().unwrap());
    assert!(!used.get());

    let made = post(&mut service, "/api/auth/setup", asked("7KQX-M2PD", PASSWORD));
    assert_eq!(made.status, 201, "{:?}", made.body);
    assert!(used.get() && made.body["refresh"].is_string());
    let me = service.handle(ApiRequest::new("GET", "/api/me").bearer(made.body["token"].as_str().unwrap()));
    assert_eq!(me.body["roles"], json!(["Administradores"]));
    assert_eq!(door(&mut service)["needed"], false);
    assert_eq!(post(&mut service, "/api/auth/setup", asked("7KQX-M2PD", PASSWORD)).status, 409);

    // Without a code to check there is no such route.
    let mut service = started(&database);
    assert_eq!(post(&mut service, "/api/auth/setup", asked("", PASSWORD)).status, 404);
}

#[test]
fn who_has_to_choose_a_password_reaches_nothing_else_not_even_the_routes_of_the_application() {
    let (database, service) = people();
    change_user(&database, "bia", "must_change_password", true);
    let mut service = service.fallback(|request, who| {
        (request.path == ["meu"]).then(|| match who() {
            Some(caller) => ApiResponse::json(200, json!(caller.name)),
            None => ApiResponse::json(401, Json::Null),
        })
    });
    let signed = keep(&mut service, "bia", "Painel");
    assert_eq!(signed["must_change_password"], true);
    assert!(signed.get("refresh").is_none(), "not before the new password");
    let mut ask = |path: &str| {
        let answer = service.handle(ApiRequest::new("GET", path).bearer(signed["token"].as_str().unwrap()));
        (answer.status, answer.body["error"].clone())
    };
    assert_eq!(ask("/meu"), (403, json!("password_change_required")));
    assert_eq!(ask("/api/me"), (403, json!("password_change_required")));
    let changed = service.handle(
        ApiRequest::new("POST", "/api/auth/password")
            .bearer(signed["token"].as_str().unwrap())
            .json(&json!({ "current": PASSWORD, "new": "outra-senha-longa", "keep": true })),
    );
    assert_eq!(changed.status, 200, "{:?}", changed.body);
    assert_eq!(refresh(&mut service, &changed.body["refresh"]).status, 200);
    let answer = service.handle(ApiRequest::new("GET", "/meu").bearer(signed["token"].as_str().unwrap()));
    assert_eq!((answer.status, answer.body), (200, json!("bia")));
}
