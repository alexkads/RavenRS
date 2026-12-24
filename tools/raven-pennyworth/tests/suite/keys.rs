//! The keys of programs of a user (#1382), on the binary against `rpw servir`: listed without their values and
//! one of them revoked, on the folder of data and through the server, and who may not.

use rpw_core::JobSpec;
use serde_json::{Value, json};

use crate::remote::{remote, said};
use crate::server::{Running, create_user, get, raven, start_with, token};

/// A server with a reader and an executor.
fn start(name: &str) -> Running {
    let running = start_with(name, |dir| {
        let ci = rpw_core::Ci::open(dir).expect("a core");
        ci.save_job(JobSpec::new("demo", "toml", "[[stages]]\nname = \"A\"\nsteps = [\"echo a\"]\n"))
            .expect("a job");
    });
    create_user(&running.dir, "leitor", "Leitores");
    create_user(&running.dir, "bia", "Executores");
    running
}

/// `rpw` with `words` on the folder of data of the server: how it ended, and what it said.
fn on_the_folder(running: &Running, words: &[&str]) -> (Option<i32>, String) {
    let ran = raven(&running.dir).args(words).env_remove("RPW_SERVIDOR").output().expect("runs");
    (ran.status.code(), said(&ran))
}

fn make(running: &Running, user: &str, more: &[&str]) -> String {
    let words: Vec<&str> = ["usuario", "chave", user].iter().chain(more).copied().collect();
    let (code, key) = on_the_folder(running, &words);
    assert_eq!(code, Some(0), "{key}");
    key.trim().to_owned()
}

fn enters(running: &Running, key: &str) -> u16 {
    get(running, "/api/ci/jobs", Some(key)).0
}

fn secret(key: &str) -> &str {
    key.rsplit('_').next().expect("a secret")
}

#[test]
fn the_keys_of_a_user_are_listed_without_values_and_one_revoked_leaves_the_other() {
    let running = start("chaves-na-pasta");
    let mac = make(&running, "leitor", &["--nome", "o Mac lê este"]);
    let phone = make(&running, "leitor", &["--nome", "celular", "--dias", "30"]);
    assert_eq!((enters(&running, &mac), enters(&running, &phone)), (200, 200));

    let (code, list) = on_the_folder(&running, &["usuario", "chaves", "leitor"]);
    assert_eq!(code, Some(0), "{list}");
    assert_eq!(list.lines().count(), 3, "a title and two keys: {list}");
    assert!(list.contains("o Mac lê este") && list.contains("celular"), "{list}");
    assert!(![&mac, &phone].iter().any(|key| list.contains(secret(key))), "a value shows: {list}");
    let (_, keys) = on_the_folder(&running, &["usuario", "chaves", "leitor", "--format", "json"]);
    let keys: Value = serde_json::from_str(&keys).expect("json");
    let phones = &keys[0];
    assert_eq!((&phones["name"], &phones["works"]), (&json!("celular"), &json!(true)), "{keys}");
    assert!(["created", "used", "expires"].iter().all(|when| phones[when].is_string()), "{keys}");
    assert_eq!(keys[1]["expires"], Value::Null, "{keys}");

    let (code, gone) = on_the_folder(&running, &["usuario", "revogar-chave", "leitor", "celular"]);
    assert_eq!(code, Some(0), "{gone}");
    assert!(gone.contains("celular") && gone.contains("revogada"), "{gone}");
    // The server is up all along, and the next request already counts.
    assert_eq!((enters(&running, &phone), enters(&running, &mac)), (401, 200));
    let (_, list) = on_the_folder(&running, &["usuario", "chaves", "leitor"]);
    assert!(!list.contains("celular") && list.contains("o Mac lê este"), "{list}");

    for words in [
        ["usuario", "revogar-chave", "leitor", "celular"].as_slice(),
        &["usuario", "revogar-chave", "ninguem", "celular"],
        &["usuario", "chaves", "ninguem"],
        &["usuario", "revogar-chave", "leitor"],
    ] {
        assert_eq!(on_the_folder(&running, words).0, Some(2), "{words:?}");
    }
    assert_eq!(enters(&running, &mac), 200);
}

#[test]
fn only_an_administrator_reads_and_revokes_the_keys_of_others_on_the_server() {
    let running = start("chaves-no-servidor");
    let key = make(&running, "leitor", &["--nome", "painel da sala"]);
    let other = make(&running, "leitor", &["--nome", "script"]);
    // A key of an administrator does it too: a program has no password.
    let admin = make(&running, "ana", &["--nome", "automação"]);
    let list = ["usuario", "chaves", "leitor"];
    let revoke = ["usuario", "revogar-chave", "leitor", "painel da sala"];
    let path = "/api/ci/users/keys?name=leitor";

    let executor = token(&running, "bia");
    let reader = token(&running, "leitor");
    for who in [&executor, &reader, &other] {
        assert_eq!(get(&running, path, Some(who)).0, 403);
        for words in [&list[..], &revoke] {
            let refused = remote(&running, Some(who), words);
            assert_eq!(refused.status.code(), Some(4), "no permission: {}", said(&refused));
        }
    }
    assert_eq!(get(&running, path, None).0, 401);
    assert_eq!(enters(&running, &key), 200, "nobody ended it");

    let listed = said(&remote(&running, Some(&admin), &list));
    assert!(listed.contains("painel da sala") && listed.contains("script"), "{listed}");
    assert!(!listed.contains(secret(&key)) && !listed.contains(secret(&other)), "{listed}");
    let short = &key["rvk_".len()..][..8];
    let gone = remote(&running, Some(&admin), &["usuario", "revogar-chave", "leitor", short]);
    assert_eq!(gone.status.code(), Some(0), "by the start of its id: {}", said(&gone));
    assert_eq!((enters(&running, &key), enters(&running, &other)), (401, 200));
    let again = remote(&running, Some(&admin), &revoke);
    assert_eq!(again.status.code(), Some(5), "{}", said(&again));

    let (_, audit) = get(&running, "/api/ci/audit?limit=50", Some(&admin));
    let lines = audit.as_array().expect("lines");
    let said_of = |what: &str| lines.iter().filter(|line| line["what"] == what).count();
    assert_eq!(said_of(&format!("criou a chave painel da sala ({short}) de leitor")), 1, "{audit}");
    let revoked = format!("revogou a chave painel da sala ({short}) de leitor");
    assert_eq!(said_of(&revoked), 1, "{audit}");
    assert!(lines.iter().any(|line| line["what"] == revoked && line["who"] == "ana"), "{audit}");
    assert!(!audit.to_string().contains(secret(&key)), "{audit}");
}
