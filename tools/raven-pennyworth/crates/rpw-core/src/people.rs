//! The people of the server and their roles, in `usuarios.sqlite`: the bottom that the API, the
//! panel and the agents all read.
//!
//! # Its place
//!
//! It names no other module of the core. [`api`](crate::api), [`panel`](crate::panel) and
//! [`agents`](crate::agents) use it, and `api` gives it again at its old paths
//! (`api::users`, `api::create_user`, `api::roles`, `api::USERS_FILE`), so nothing outside changes.
//!
//! # Whose password it is
//!
//! A password somebody else gave is changed on the first entry (#1173): the one an administrator types for a
//! person, and the provisional one the server makes when none is typed, which is said once, to who asked for
//! it, and kept only as a hash. Automation asks for one that stays ([`GivenPassword::Definitive`]).

use std::path::Path;
use std::rc::Rc;

use ravenrs_app::{
    ObjectSpace, Query, Role, SECURITY_ROLE, SECURITY_USER, SECURITY_USER_ROLE, SpaceMaker, UserDirectory,
    Value, hash_password, security_entities,
};
use ravenrs_app_server::remembered_device_entity;
use ravenrs_app_sqlite::{SqliteDatabase, TableMap};
use rpw_plugin_api::{CiError, ROLE_ADMIN, ROLE_AGENT, ROLE_READ, ROLE_RUN};

/// The file of people and roles, in the folder of data.
pub const USERS_FILE: &str = "usuarios.sqlite";

/// The roles of the CI, as the server knows them.
pub fn roles() -> Vec<Role> {
    vec![
        Role::new(ROLE_ADMIN).administrative(),
        Role::new(ROLE_RUN),
        Role::new(ROLE_READ),
        Role::new(ROLE_AGENT),
    ]
}

fn failed(e: impl std::fmt::Display) -> CiError {
    CiError::failed(format!("os usuários: {e}"))
}

/// What makes units of work over the people in `file`: each thread that answers opens it.
pub fn users(file: &Path) -> Result<SpaceMaker, CiError> {
    let connection = Rc::new(rusqlite::Connection::open(file).map_err(failed)?);
    // With the devices people stay signed in on (#1175), beside who they are of.
    let entities = security_entities().into_iter().chain([remembered_device_entity()]);
    let builder = entities.into_iter().try_fold(SqliteDatabase::builder(connection), |builder, entity| {
        let table = TableMap::new(format!("ci_{}", entity.name.to_lowercase()));
        builder.managed(entity, table)
    });
    let database = builder.map_err(failed)?.build();
    Ok(Rc::new(move || Box::new(database.space()) as Box<dyn ObjectSpace>))
}

/// The password somebody gives another person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GivenPassword<'a> {
    /// One the server makes, to be changed on the first entry.
    Provisional,
    /// This one, to be changed on the first entry.
    ToChange(&'a str),
    /// This one, which stays: for automation.
    Definitive(&'a str),
}

/// A person who was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Created {
    /// The role they have, which is the administrator's for the first.
    pub role: String,
    /// The provisional password, when the server made it: this is the only time it is said.
    pub provisional: Option<String>,
    /// Whether they choose a password on the first entry.
    pub must_change_password: bool,
}

/// Makes the person `name` with `password`, which stays, and the role `role` in `file`. The first person is
/// an administrator whatever `role` says; after that, `role` has to be one of the CI's, and a name already
/// there is refused.
pub fn create_user(file: &Path, name: &str, password: &str, role: &str) -> Result<String, CiError> {
    create_person(file, name, GivenPassword::Definitive(password), role).map(|created| created.role)
}

/// [`create_user`] with a password that may be provisional. The first person chose their own, so it stays,
/// and the server makes none for them.
pub fn create_person(
    file: &Path,
    name: &str,
    password: GivenPassword<'_>,
    role: &str,
) -> Result<Created, CiError> {
    let made = provisional();
    let (secret, must_change_password) = match password {
        GivenPassword::Provisional => (made.as_str(), true),
        GivenPassword::ToChange(secret) => (secret, true),
        GivenPassword::Definitive(secret) => (secret, false),
    };
    let first = nobody(file)?;
    if first && password == GivenPassword::Provisional {
        return Err(CiError::settings(
            "senha",
            "o primeiro usuário é o administrador: crie no painel, pelo primeiro acesso, ou mande a senha na entrada",
        ));
    }
    let role = create(file, name, Some(secret), role, must_change_password)?;
    Ok(Created {
        role,
        must_change_password: must_change_password && !first,
        provisional: (password == GivenPassword::Provisional).then_some(made),
    })
}

/// Gives `name`, who forgot theirs, a provisional password, changed on the next entry; the devices they were
/// signed in on ask for it. It is said once, here.
pub fn reset_password(file: &Path, name: &str) -> Result<String, CiError> {
    let name = name.trim();
    let mut space = users(file)?();
    let found = space.query(SECURITY_USER, &Query::all()).map_err(failed)?;
    let mut user = found
        .into_iter()
        .find(|user| user.get("name") == Value::Text(name.to_owned()))
        .ok_or_else(|| CiError::settings("nome", format!("não há o usuário {name}")))?;
    if user.get("password_hash") == Value::Text(NO_PASSWORD.to_owned()) {
        return Err(CiError::settings("nome", format!("{name} é de um agente e entra só com a chave dele")));
    }
    let password = provisional();
    user.set("password_hash", hash_password(&password).map_err(failed)?);
    user.set("must_change_password", true);
    user.set("failed_attempts", 0.0);
    user.set("locked_until", Value::Null);
    space.save(user).map_err(failed)?;
    space.commit().map_err(failed)?;
    Ok(password)
}

/// Whether nobody is in `file` yet.
fn nobody(file: &Path) -> Result<bool, CiError> {
    UserDirectory::new(users(file)?, roles()).map_err(failed)?.is_empty().map_err(failed)
}

/// A key of a program for the user `name`, called `label`, made on the file of people itself, on the
/// machine of the server (#1370): what a server that reads another (`remote_servers`) keeps in its
/// vault. `POST /api/auth/keys` makes one too, but only for a session of an administrator signed
/// in with a password; a key of an administrator does not make keys. With `days`, it stops working
/// then. The key, shown only here.
pub fn issue_user_key(file: &Path, name: &str, label: &str, days: Option<i64>) -> Result<String, CiError> {
    let maker = users(file)?;
    let issued = ravenrs_app_server::issue_key(&maker, roles(), name, label, &[], days)
        .map_err(|e| CiError::settings("usuario", format!("{e:?}")))?;
    Ok(issued.key)
}

/// A password to be typed once: three groups of four letters nobody takes for one another.
fn provisional() -> String {
    let (mut one, two) = (crate::first_access::new_code(), crate::first_access::new_code());
    one.push('-');
    one.push_str(&two[..4]);
    one
}

/// What a user with no password keeps where the hash goes: no hash reads it, so no password
/// ever matches, and it signs in only with a key.
const NO_PASSWORD: &str = "!sem-senha";

/// Makes the user of an agent (#916): it comes in with its key only, so it has no password, and
/// the server spends no hash on one. Argon2 asks about 19 MiB for each hash, and the allocator kept
/// that much in each thread of HTTP that let an agent in: 20 MiB more for the second agent and the
/// third, for good.
pub(crate) fn create_keyed_user(file: &Path, name: &str, role: &str) -> Result<String, CiError> {
    create(file, name, None, role, false)
}

fn create(
    file: &Path,
    name: &str,
    password: Option<&str>,
    role: &str,
    must_change_password: bool,
) -> Result<String, CiError> {
    let maker = users(file)?;
    let directory = UserDirectory::new(maker.clone(), roles()).map_err(failed)?;
    if directory.is_empty().map_err(failed)? {
        let password = password.ok_or_else(|| failed("o primeiro usuário, o administrador, tem senha"))?;
        directory.create_first_administrator(name, password).map_err(failed)?;
        return Ok(ROLE_ADMIN.to_owned());
    }
    if !roles().iter().any(|known| known.name() == role) {
        return Err(CiError::settings(
            "papel",
            format!("{role} não existe; use {ROLE_ADMIN}, {ROLE_RUN} ou {ROLE_READ}"),
        ));
    }
    let name = name.trim();
    if name.is_empty() {
        return Err(CiError::settings("nome", "um usuário tem nome"));
    }
    if directory.identity_of(name).map_err(failed)?.is_some() {
        return Err(CiError::settings("nome", format!("já há o usuário {name}")));
    }
    let mut space = maker();
    let records = space.query(SECURITY_ROLE, &Query::all()).map_err(failed)?;
    let role_key = records
        .iter()
        .find(|record| record.get("name") == Value::Text(role.to_owned()))
        .map(|record| record.get("id"))
        .ok_or_else(|| failed(format!("o papel {role} não está no arquivo")))?;
    let mut user = space.new_object(SECURITY_USER).map_err(failed)?;
    user.set("name", name);
    let hash = match password {
        Some(password) => hash_password(password).map_err(failed)?,
        None => NO_PASSWORD.to_owned(),
    };
    user.set("password_hash", hash);
    user.set("must_change_password", must_change_password);
    let key = user.get("id");
    space.save(user).map_err(failed)?;
    let mut link = space.new_object(SECURITY_USER_ROLE).map_err(failed)?;
    link.set("user_id", key);
    link.set("role_id", role_key);
    space.save(link).map_err(failed)?;
    space.commit().map_err(failed)?;
    Ok(role.to_owned())
}

#[cfg(test)]
mod tests {
    use ravenrs_app::{Authenticator, Credentials};

    use super::*;

    #[test]
    fn the_user_of_an_agent_has_no_password_and_no_password_lets_it_in() {
        let dir = std::env::temp_dir().join(format!("rpw-pessoas-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a folder");
        let file = dir.join(USERS_FILE);
        create_user(&file, "ana", "senha-da-ana-123", ROLE_ADMIN).expect("the administrator");
        // The first user must have a password: it is the administrator.
        let empty = dir.join("vazio.sqlite");
        assert!(create_keyed_user(&empty, "agente:x", ROLE_AGENT).is_err());

        create_keyed_user(&file, "agente:linux-1", ROLE_AGENT).expect("the agent's user");
        let directory = UserDirectory::new(users(&file).expect("users"), roles()).expect("a directory");
        for password in ["", "!sem-senha", "qualquer"] {
            let tried = Credentials::new("agente:linux-1", password);
            assert!(directory.authenticate(&tried).is_err(), "{password:?} let it in");
        }
        assert!(reset_password(&file, "agente:linux-1").is_err(), "an agent has no password to forget");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_password_somebody_else_gave_is_changed_on_the_first_entry() {
        let dir = std::env::temp_dir().join(format!("rpw-pessoas-provisoria-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a folder");
        let file = dir.join(USERS_FILE);
        let why = create_person(&file, "ana", GivenPassword::Provisional, ROLE_READ);
        assert!(why.is_err_and(|why| why.to_string().contains("primeiro acesso")));
        let ana = create_person(&file, "ana", GivenPassword::ToChange("senha-da-ana-123"), ROLE_READ);
        let ana = ana.expect("the administrator");
        assert_eq!((ana.role.as_str(), ana.must_change_password), (ROLE_ADMIN, false), "it is her own");

        let bia = create_person(&file, "bia", GivenPassword::Provisional, ROLE_RUN).expect("bia");
        let given = bia.provisional.expect("one the server made");
        assert_eq!((given.len(), bia.must_change_password), (14, true));
        create_person(&file, "caio", GivenPassword::ToChange("senha-do-caio"), ROLE_READ).expect("caio");
        create_person(&file, "robo", GivenPassword::Definitive("senha-do-robo"), ROLE_RUN).expect("robo");
        let directory = UserDirectory::new(users(&file).expect("users"), roles()).expect("a directory");
        let enters = |name: &str, password: &str| {
            directory.authenticate(&Credentials::new(name, password)).map(|who| who.must_change_password)
        };
        assert!(matches!(enters("bia", &given), Ok(true)));
        assert!(matches!(enters("caio", "senha-do-caio"), Ok(true)));
        assert!(matches!(enters("robo", "senha-do-robo"), Ok(false)));

        let again = reset_password(&file, "robo").expect("a new one");
        assert!(enters("robo", "senha-do-robo").is_err(), "the old one is worth nothing");
        assert!(matches!(enters("robo", &again), Ok(true)));
        assert!(reset_password(&file, "ninguem").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
