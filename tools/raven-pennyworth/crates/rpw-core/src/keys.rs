//! The keys of programs, by the user each acts as: made, listed and revoked, with each change in the audit
//! (#1370, #1382).
//!
//! # Its role
//!
//! A program (another server of `remote_servers`, a session of AI, a script) comes in with a key, and does
//! what its user does. When a key leaks, or its program is gone, somebody ends that key alone: the others
//! of the same user go on.
//!
//! # Who uses it
//!
//! `rpw usuario chave`, `chaves` and `revogar-chave` on the folder of data, and the routes of
//! [`panel`](crate::panel) for an administrator. What is done at `/api/auth/keys`, the routes of
//! `ravenrs-app-server` for an administrator signed in with a password, comes here to be told in the audit
//! ([`heard`]).
//!
//! The value of a key shows once, when it is made. Nothing here lists it, and only its hash is kept.

use std::path::Path;

use ravenrs_app::{Query, SECURITY_USER, Value};
use ravenrs_app_server::{KeyAct, KeyChange, KeyInfo};
use rpw_plugin_api::CiError;
use rusqlite::OptionalExtension;

use crate::Ci;
use crate::panel::record;
use crate::people::{roles, users};

/// How many letters of the id of a key people read and type. The key itself has them too, after `rvk_`, so
/// whoever finds one knows which it is.
const SHORT: usize = 8;

/// A key of a user, with everything but the key.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct UserKey {
    /// Its id.
    pub id: String,
    /// The start of its id, which is enough to revoke it.
    pub short: String,
    /// What it is called.
    pub name: String,
    /// When it was made, in the time of the server (`2026-12-22T21:35:00`). None on a key from before the
    /// server kept it.
    pub created: Option<String>,
    /// When it stops working; none for never.
    pub expires: Option<String>,
    /// When it was last used, give or take five minutes; none while nobody used it.
    pub used: Option<String>,
    /// Whether it still opens the door: not past its date.
    pub works: bool,
}

fn failed(e: impl std::fmt::Display) -> CiError {
    CiError::failed(format!("as chaves: {e}"))
}

fn short_of(id: &str) -> &str {
    id.get(..SHORT).unwrap_or(id)
}

/// `2026-12-22T21:35:00`, always with the time.
fn moment(at: Value) -> Option<String> {
    let Value::Date(at) = at else { return None };
    let ((year, month, day), (hour, minute, second)) = (at.ymd(), at.hms());
    Some(format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}"))
}

impl From<KeyInfo> for UserKey {
    fn from(key: KeyInfo) -> Self {
        let when = |at| moment(Option::map_or(at, Value::Null, Value::Date));
        Self {
            short: short_of(&key.id).to_owned(),
            created: when(key.created),
            expires: when(key.expires),
            used: when(key.used),
            works: key.works,
            name: key.name,
            id: key.id,
        }
    }
}

/// The keys of the user `name`, by the name of each, over the people in `file`.
///
/// # Errors
///
/// When there is no such user, or the file cannot be read.
pub fn user_keys(file: &Path, name: &str) -> Result<Vec<UserKey>, CiError> {
    let name = name.trim();
    let maker = users(file)?;
    let found = maker().query(SECURITY_USER, &Query::all()).map_err(failed)?;
    let user = found
        .iter()
        .find(|user| user.get("name") == Value::Text(name.to_owned()))
        .map(|user| user.get("id"))
        .ok_or_else(|| CiError::unavailable(format!("não há o usuário {name}")))?;
    let keys = ravenrs_app_server::list_keys(&maker).map_err(failed)?;
    Ok(keys.into_iter().filter(|key| key.user_id == user).map(UserKey::from).collect())
}

/// A key of a program for the user `name`, called `label`, made on the file of people itself, on the
/// machine of the server (#1370): what a server that reads another (`remote_servers`) keeps in its
/// vault. `POST /api/auth/keys` makes one too, but only for a session of an administrator signed
/// in with a password; a key of an administrator does not make keys. With `days`, it stops working
/// then. `by` made it, for the audit. The key, shown only here.
///
/// # Errors
///
/// When there is no such user, the name of the key is empty, or `days` is not from 1 to ten years.
pub fn issue_user_key(
    ci: &Ci,
    file: &Path,
    name: &str,
    label: &str,
    days: Option<i64>,
    by: &str,
) -> Result<String, CiError> {
    let maker = users(file)?;
    let issued = ravenrs_app_server::issue_key(&maker, roles(), name, label, &[], days)
        .map_err(|e| CiError::settings("usuario", format!("{e:?}")))?;
    told(ci, KeyAct::Made, &issued.id, label, name, by);
    Ok(issued.key)
}

/// Ends one key of the user `name`: what comes with it is refused from the next request on, and their other
/// keys go on. `asked` is the name of the key or its id, whole or from its first eight letters on. `by` did
/// it, for the audit. The key that ended.
///
/// # Errors
///
/// When there is no such user or key, when `asked` fits more than one, and when the key is the one of an agent,
/// which leaves with `rpw agentes remover`.
pub fn revoke_user_key(ci: &Ci, file: &Path, name: &str, asked: &str, by: &str) -> Result<UserKey, CiError> {
    let (name, asked) = (name.trim(), asked.trim());
    let mut keys = user_keys(file, name)?;
    keys.retain(|key| key.name == asked || (asked.len() >= SHORT && key.id.starts_with(asked)));
    if keys.len() > 1 {
        let shorts: Vec<&str> = keys.iter().map(|key| key.short.as_str()).collect();
        return Err(CiError::settings(
            "chave",
            format!("{name} tem {} chaves assim; diga o id de uma: {}", shorts.len(), shorts.join(", ")),
        ));
    }
    // What was asked is not said back: somebody may have given the key itself.
    let key = keys.pop().ok_or_else(|| {
        CiError::unavailable(format!("{name} não tem essa chave; diga o nome dela ou o começo do id"))
    })?;
    let agent: Option<String> = ci
        .db()
        .query_row("SELECT name FROM ci_agents WHERE key_id = ?1", [&key.id], |row| row.get(0))
        .optional()
        .map_err(failed)?;
    if let Some(agent) = agent {
        return Err(CiError::settings(
            "chave",
            format!("é a do agente {agent}, que sai com: rpw agentes remover {agent}"),
        ));
    }
    ravenrs_app_server::revoke_key(&users(file)?, &key.id).map_err(failed)?;
    told(ci, KeyAct::Revoked, &key.id, &key.name, name, by);
    Ok(key)
}

/// Puts in the audit what was done with a key at `/api/auth/keys`.
pub(crate) fn heard(ci: &Ci, change: &KeyChange) {
    told(ci, change.act, &change.id, &change.name, &change.user, &change.by);
}

fn told(ci: &Ci, act: KeyAct, id: &str, name: &str, user: &str, by: &str) {
    let did = match act {
        KeyAct::Made => "criou a chave",
        KeyAct::Rotated => "trocou o valor da chave",
        KeyAct::Revoked => "revogou a chave",
        _ => "mudou a chave",
    };
    record(ci, by, &format!("{did} {name} ({}) de {user}", short_of(id)));
}
