//! Keys the application itself hands out, with no one signed in to ask: `issue_key`, `list_keys` and
//! `revoke_key`, checked by the same service as any other key; and when each was made and last used (#1382).
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs_app::{
    MemoryDatabase, ObjectSpace, Query, Role, SpaceMaker, UserDirectory, Value, local_now, security_entities,
};
use ravenrs_app_server::{
    API_KEY_USE, ApiRequest, ApiService, KeyAct, KeyChange, api_key_use_entity, issue_key, list_keys,
    revoke_key,
};
use serde_json::{Value as Json, json};

fn roles() -> Vec<Role> {
    vec![Role::new("admin").administrative(), Role::new("agent")]
}

fn space() -> SpaceMaker {
    space_that(false)
}

/// Storage with `ana`, an administrator, which knows when keys are used or not.
fn space_that(keeps_use: bool) -> SpaceMaker {
    let of_use = keeps_use.then(api_key_use_entity);
    let entities = security_entities().into_iter().chain(of_use).collect();
    let database = MemoryDatabase::new(entities).expect("entities");
    let space: SpaceMaker = Rc::new(move || Box::new(database.space()) as Box<dyn ObjectSpace>);
    let directory = UserDirectory::new(space.clone(), roles()).expect("directory");
    directory.create_first_administrator("ana", "uma-senha-de-teste").expect("first");
    space
}

#[test]
fn an_issued_key_acts_as_its_user_with_only_the_roles_it_keeps_until_it_is_revoked() {
    let space = space();
    let issued = issue_key(&space, roles(), "ana", "agente linux-1", &["admin"], Some(30)).expect("made");
    assert!(issued.key.starts_with("rvk_"));
    let mut service = ApiService::new(space.clone(), roles()).expect("service");
    let me = service.handle(ApiRequest::new("GET", "/api/me").bearer(&issued.key));
    assert_eq!(me.status, 200, "{:?}", me.body);
    revoke_key(&space, &issued.id).expect("revoked");
    revoke_key(&space, &issued.id).expect("a key that is gone is not an error");
    let mut service = ApiService::new(space, roles()).expect("service");
    let after = service.handle(ApiRequest::new("GET", "/api/me").bearer(&issued.key));
    assert_eq!(after.status, 401);
}

#[test]
fn a_key_for_no_user_a_role_the_user_lacks_or_no_name_is_refused() {
    let space = space();
    let refused = |user: &str, name: &str, keep: &[&str], days: Option<i64>| {
        issue_key(&space, roles(), user, name, keep, days).expect_err("refused").status()
    };
    assert_eq!(refused("bia", "x", &[], None), 400);
    assert_eq!(refused("ana", "x", &["agent"], None), 400);
    assert_eq!(refused("ana", " ", &[], None), 400);
    assert_eq!(refused("ana", "x", &[], Some(0)), 400);
}

/// The status `GET /api/me` answers `key`, by a service that just started.
fn enters(space: &SpaceMaker, key: &str) -> u16 {
    let mut service = ApiService::new(space.clone(), roles()).expect("service");
    service.handle(ApiRequest::new("GET", "/api/me").bearer(key)).status
}

#[test]
fn the_list_says_when_each_key_was_made_and_last_used_and_never_the_key() {
    let space = space_that(true);
    let before = local_now();
    let erp = issue_key(&space, roles(), "ana", "erp", &["admin"], Some(30)).expect("made");
    let backup = issue_key(&space, roles(), "ana", "backup", &[], None).expect("made");
    let keys = list_keys(&space).expect("read");
    let names: Vec<&str> = keys.iter().map(|key| key.name.as_str()).collect();
    assert_eq!(names, ["backup", "erp"], "by name");
    assert!(keys.iter().all(|key| key.works && key.used.is_none()), "nobody used them: {keys:?}");
    assert!(keys.iter().all(|key| key.created.is_some_and(|at| at.days >= before.days)), "{keys:?}");
    assert_eq!((keys[1].roles.as_slice(), keys[1].expires.is_some()), (&["admin".to_owned()][..], true));
    let said = format!("{keys:?}");
    for key in [&erp.key, &backup.key] {
        let secret = key.rsplit('_').next().expect("a secret");
        assert!(!said.contains(secret), "the key is in the list");
    }

    assert_eq!(enters(&space, &erp.key), 200);
    let keys = list_keys(&space).expect("read");
    assert_eq!((keys[0].used, keys[1].used.is_some()), (None, true), "{keys:?}");
    assert_eq!(keys[1].created.map(|at| at.days), Some(before.days), "using it leaves when it was made");
}

/// Puts `minutes` ago as the last use of the only key there is, and gives what is there after `key` is used.
fn used_again(space: &SpaceMaker, key: &str, minutes: u32) -> (Value, Value) {
    let mut written = space();
    let mut kept = written.query(API_KEY_USE, &Query::all()).expect("read").remove(0);
    let mut at = local_now();
    if at.seconds < minutes * 60 {
        (at.days, at.seconds) = (at.days - 1, at.seconds + 24 * 60 * 60);
    }
    at.seconds -= minutes * 60;
    kept.set("used", Value::Date(at));
    written.save(kept).expect("saved");
    written.commit().expect("kept");
    assert_eq!(enters(space, key), 200);
    let after = space().query(API_KEY_USE, &Query::all()).expect("read").remove(0).get("used");
    (Value::Date(at), after)
}

#[test]
fn a_key_in_use_all_the_time_is_noted_only_now_and_then() {
    let space = space_that(true);
    let key = issue_key(&space, roles(), "ana", "agente", &[], None).expect("made").key;
    let (before, after) = used_again(&space, &key, 2);
    assert_eq!(before, after, "two minutes ago is close enough");
    let (before, after) = used_again(&space, &key, 6);
    assert_ne!(before, after, "six minutes ago is written again");
}

#[test]
fn a_key_that_was_refused_is_not_a_use_and_a_revoked_one_leaves_nothing() {
    let space = space_that(true);
    let issued = issue_key(&space, roles(), "ana", "erp", &[], None).expect("made");
    let wrong = format!("{}x", &issued.key[..issued.key.len() - 1]);
    assert_eq!(enters(&space, &wrong), 401);
    assert_eq!(list_keys(&space).expect("read")[0].used, None);
    assert_eq!(enters(&space, &issued.key), 200);

    // A service that is up saw the key working: it stops there too, and noting the use brings nothing back.
    let mut service = ApiService::new(space.clone(), roles()).expect("service");
    let mut me = || service.handle(ApiRequest::new("GET", "/api/me").bearer(&issued.key)).status;
    assert_eq!(me(), 200);
    revoke_key(&space, &issued.id).expect("revoked");
    assert_eq!((me(), me()), (401, 401));
    assert!(list_keys(&space).expect("read").is_empty());
    assert!(space().query(API_KEY_USE, &Query::all()).expect("read").is_empty());
}

#[test]
fn over_storage_that_does_not_know_the_use_of_keys_they_work_all_the_same() {
    let space = space();
    let issued = issue_key(&space, roles(), "ana", "erp", &[], None).expect("made");
    assert_eq!(enters(&space, &issued.key), 200);
    let keys = list_keys(&space).expect("read");
    assert_eq!((keys[0].works, keys[0].created, keys[0].used), (true, None, None));
}

#[test]
fn the_application_hears_of_each_key_an_administrator_makes_rotates_and_revokes() {
    let space = space_that(true);
    let heard: Rc<RefCell<Vec<KeyChange>>> = Rc::default();
    let mut service = ApiService::new(space.clone(), roles()).expect("service").on_key_change({
        let heard = heard.clone();
        move |change| heard.borrow_mut().push(change.clone())
    });
    let mut ask = |method: &str, path: &str, token: &str, body: Json| {
        let answer = service.handle(ApiRequest::new(method, path).bearer(token).json(&body));
        (answer.status, answer.body)
    };
    let entry = json!({ "name": "ana", "password": "uma-senha-de-teste" });
    let ana = ask("POST", "/api/auth/token", "", entry).1["token"].as_str().expect("a token").to_owned();
    let (status, made) = ask("POST", "/api/auth/keys", &ana, json!({ "name": "erp" }));
    assert_eq!(status, 201, "{made}");
    assert!(made["created"].is_string() && made["used"].is_null(), "{made}");
    let (id, key) = (made["id"].as_str().expect("an id"), made["key"].as_str().expect("a key"));
    // Refused, so nothing happened to tell.
    assert_eq!(ask("DELETE", &format!("/api/auth/keys/{id}"), key, Json::Null).0, 403);
    assert_eq!(ask("POST", &format!("/api/auth/keys/{id}/rotate"), &ana, Json::Null).0, 200);
    let (_, listed) = ask("GET", "/api/auth/keys", &ana, Json::Null);
    assert!(listed["items"][0]["used"].is_string(), "it asked with the key: {listed}");
    assert_eq!(ask("DELETE", &format!("/api/auth/keys/{id}"), &ana, Json::Null).0, 200);
    assert_eq!(ask("DELETE", &format!("/api/auth/keys/{id}"), &ana, Json::Null).0, 404);

    let heard = heard.borrow();
    let acts: Vec<KeyAct> = heard.iter().map(|change| change.act).collect();
    assert_eq!(acts, [KeyAct::Made, KeyAct::Rotated, KeyAct::Revoked]);
    for change in heard.iter() {
        let said = (change.id.as_str(), change.name.as_str(), change.user.as_str(), change.by.as_str());
        assert_eq!(said, (id, "erp", "ana", "ana"));
    }
}
