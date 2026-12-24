//! Keys for other systems, which present them in place of a token from signing in. A key acts as a
//! user, and never as more: with roles of its own, it gets those the user still has and no others.
//!
//! # When each was made and last used
//!
//! Who looks at a list of keys to end one asks which is still in use. Over a storage that knows
//! [`api_key_use_entity`], the list says when each key was made and last used (#1382). That is a record of
//! its own, beside the key: noting a use never writes the key again, so it cannot bring back one that was
//! revoked, or the secret of one that was rotated, in between.

use std::collections::BTreeMap;
use std::rc::Rc;

use ravenrs_app::{
    AuditTrail, EntityInfo, FieldInfo, FieldKind, Identity, Object, ObjectSpace, Permissions, Query, Role,
    RoleMerge, SECURITY_API_KEY, SECURITY_USER, SecurityContext, SpaceError, SpaceMaker, UserDirectory,
    Value, local_now,
};
use ravenrs_criteria::DateTime;
use serde_json::{Map, Value as Json, json};
use sha2::{Digest, Sha256};

use crate::{ApiRequest, ApiService, Failure, body_of};

const PREFIX: &str = "rvk_";
const MOST_DAYS: i64 = 3650;
/// How long a key in use goes without its last use being written again, in seconds.
const USE_EVERY: i64 = 5 * 60;

/// The entity of when each key was made and last used, which storage has to know for the list to say it.
pub const API_KEY_USE: &str = "SecurityApiKeyUse";

/// When each key was made and last used, by the id of the key. The last use is written at most every five
/// minutes, so a program that asks all the time does not write all the time.
pub fn api_key_use_entity() -> EntityInfo {
    EntityInfo::new(API_KEY_USE)
        .caption("Use of the API keys")
        .field(FieldInfo::new("id", FieldKind::Guid).key())
        .field(FieldInfo::new("created", FieldKind::DateTime))
        .field(FieldInfo::new("used", FieldKind::DateTime))
}

/// Whether `space` keeps when keys are used.
fn keeps_use(space: &dyn ObjectSpace) -> bool {
    space.entities().iter().any(|entity| entity.name == API_KEY_USE)
}

/// What an application does when it hears of a change to a key.
pub(crate) type Heard = Rc<dyn Fn(&KeyChange)>;

pub(crate) type Who = (Rc<SecurityContext>, Option<Rc<AuditTrail>>);

pub(crate) fn is_key(token: &str) -> bool {
    token.starts_with(PREFIX)
}

pub(crate) fn hash_of(secret: &str) -> String {
    Sha256::digest(secret.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Compares without stopping at the first difference.
pub(crate) fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0_u8, |difference, (x, y)| difference | (x ^ y)) == 0
}

pub(crate) fn new_secret() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

/// `key` as the API says it, with when it was made and last used when `kept` knows.
fn public(key: &Object, kept: Option<&Object>) -> Json {
    let said = |value: Value| match value {
        Value::Text(text) => Json::String(text),
        Value::Date(date) => Json::String(date.to_string()),
        Value::Bool(on) => Json::Bool(on),
        _ => Json::Null,
    };
    let text = |name: &str| said(key.get(name));
    let when = |name: &str| said(kept.map_or(Value::Null, |kept| kept.get(name)));
    json!({
        "id": text("id"),
        "name": text("name"),
        "user_id": ravenrs_app::value_to_json(&key.get("user_id")),
        "roles": text("roles"),
        "active": text("active"),
        "expires": text("expires"),
        "created": when("created"),
        "used": when("used"),
    })
}

/// The records of use there are, by the id of the key; none when `space` does not keep them.
fn uses(space: &dyn ObjectSpace) -> Result<BTreeMap<String, Object>, SpaceError> {
    if !keeps_use(space) {
        return Ok(BTreeMap::new());
    }
    let kept = space.query(API_KEY_USE, &Query::all())?;
    Ok(kept.into_iter().map(|record| (text_of(&record, "id"), record)).collect())
}

/// The record of use of the key `id`. Read after the key was kept: a failure here only leaves the dates out,
/// since the answer has the new key, which shows once.
fn use_of(space: &dyn ObjectSpace, id: &str) -> Option<Object> {
    if !keeps_use(space) {
        return None;
    }
    space.find(API_KEY_USE, &Value::Text(id.to_owned())).ok().flatten()
}

/// Whether `key` still opens the door at `now`: on, and not past its date.
fn works(key: &Object, now: DateTime) -> bool {
    key.get("active") == Value::Bool(true)
        && match key.get("expires") {
            Value::Null => true,
            Value::Date(expires) => (expires.days, expires.seconds) > (now.days, now.seconds),
            // A date nobody can read is not a key that lasts forever.
            _ => false,
        }
}

fn stored(failed: ravenrs_app::SpaceError) -> Failure {
    Failure::from(failed)
}

impl ApiService {
    pub(crate) fn session_of_key(&self, token: &str) -> Result<Who, Failure> {
        let parts = token.strip_prefix(PREFIX).and_then(|rest| rest.split_once('_'));
        let (id, secret) = parts.ok_or_else(Failure::unauthorized)?;
        let mut space = (self.space)();
        let key = space
            .find(SECURITY_API_KEY, &Value::Text(id.to_owned()))
            .map_err(stored)?
            .ok_or_else(Failure::unauthorized)?;
        let Value::Text(hash) = key.get("secret_hash") else { return Err(Failure::unauthorized()) };
        let now = local_now();
        if !same(&hash, &hash_of(secret)) || !works(&key, now) {
            return Err(Failure::unauthorized());
        }
        // Who the user is now: losing a role or being turned off counts at once for their keys.
        let owner = self
            .directory
            .identity_by_key(&key.get("user_id"))
            .map_err(stored)?
            .ok_or_else(Failure::unauthorized)?;
        if self.keeps_key_use
            && let Err(why) = note_use(&mut *space, id, now)
        {
            // Two threads may note the same use, and the key may have been revoked a moment ago: what
            // was asked goes on, and the next use is noted.
            tracing::debug!(error = %why, "the use of a key was not noted");
        }
        let identity = narrowed(owner, &key, self.merge);
        let name = format!("{} ({})", identity.name, text_of(&key, "name"));
        let mut context =
            SecurityContext::new(identity, self.directory.clone(), self.entities.clone(), self.merge);
        let trail = self.audit.clone().map(|settings| {
            let trail = Rc::new(AuditTrail::new(settings, move || name.clone()));
            trail.write_with(self.space.clone());
            trail
        });
        if let Some(trail) = &trail {
            context = context.with_audit_trail(trail.clone());
        }
        Ok((Rc::new(context), trail))
    }

    fn only_administrators(&self, who: &Who) -> Result<(), Failure> {
        if who.0.with(Permissions::is_administrator) { Ok(()) } else { Err(Failure::denied()) }
    }

    /// `name`, and optionally `user`, `roles` and `expires_in_days`. The key shows here and never again.
    pub(crate) fn make_key(&self, request: &ApiRequest, who: &Who) -> Result<(u16, Json), Failure> {
        self.only_administrators(who)?;
        let body = body_of(request)?;
        let name = body
            .get("name")
            .and_then(Json::as_str)
            .filter(|name| !name.trim().is_empty())
            .ok_or_else(|| Failure::bad_request("A key has a name."))?;
        let owner = match body.get("user").and_then(Json::as_str) {
            Some(user) => self
                .directory
                .identity_of(user)
                .map_err(stored)?
                .ok_or_else(|| Failure::bad_request("There is no such active user."))?,
            None => who.0.identity(),
        };
        let roles = roles_asked(&body, &owner, self.merge)?;
        let days = match body.get("expires_in_days") {
            Some(days) => Some(
                days.as_i64()
                    .filter(|days| (1..=MOST_DAYS).contains(days))
                    .ok_or_else(|| Failure::bad_request("expires_in_days goes from 1 to ten years."))?,
            ),
            None => None,
        };
        let (key, secret) = insert_key(&self.space, &owner, name, &roles, days)?;
        note(who, &key, "API key made");
        self.tell_key(KeyAct::Made, &key, who);
        let mut answer = public(&key, use_of(&*(self.space)(), &text_of(&key, "id")).as_ref());
        if let Some(object) = answer.as_object_mut() {
            object.insert("key".to_owned(), json!(secret));
        }
        Ok((201, answer))
    }

    pub(crate) fn list_keys(&self, who: &Who) -> Result<(u16, Json), Failure> {
        self.only_administrators(who)?;
        let space = (self.space)();
        let found = space.query(SECURITY_API_KEY, &Query::all()).map_err(stored)?;
        let kept = uses(&*space).map_err(stored)?;
        let items: Vec<Json> = found.iter().map(|key| public(key, kept.get(&text_of(key, "id")))).collect();
        Ok((200, json!({ "items": items })))
    }

    pub(crate) fn rotate_key(&self, id: &str, who: &Who) -> Result<(u16, Json), Failure> {
        self.only_administrators(who)?;
        let mut space = (self.space)();
        let mut key = space
            .find(SECURITY_API_KEY, &Value::Text(id.to_owned()))
            .map_err(stored)?
            .ok_or_else(Failure::not_found)?;
        let secret = new_secret();
        key.set("secret_hash", hash_of(&secret));
        space.save(key.clone()).map_err(stored)?;
        space.commit().map_err(stored)?;
        note(who, &key, "API key rotated");
        self.tell_key(KeyAct::Rotated, &key, who);
        let mut answer = public(&key, use_of(&*space, id).as_ref());
        if let Some(object) = answer.as_object_mut() {
            object.insert("key".to_owned(), json!(format!("{PREFIX}{id}_{secret}")));
        }
        Ok((200, answer))
    }

    pub(crate) fn revoke_key(&self, id: &str, who: &Who) -> Result<(u16, Json), Failure> {
        self.only_administrators(who)?;
        let mut space = (self.space)();
        let key = forget(&mut *space, id).map_err(stored)?.ok_or_else(Failure::not_found)?;
        note(who, &key, "API key revoked");
        self.tell_key(KeyAct::Revoked, &key, who);
        Ok((200, json!({})))
    }

    /// Tells `heard` each key made, rotated or revoked at `/api/auth/keys`, once it is kept, for an
    /// application that keeps a history of its own. What the application itself does with [`issue_key`] and
    /// [`revoke_key`] is not told: it knows.
    pub fn on_key_change(mut self, heard: impl Fn(&KeyChange) + 'static) -> Self {
        self.key_heard = Some(Rc::new(heard));
        self
    }

    fn tell_key(&self, act: KeyAct, key: &Object, who: &Who) {
        let Some(heard) = &self.key_heard else { return };
        let owner = (self.space)().find(SECURITY_USER, &key.get("user_id")).ok().flatten();
        heard(&KeyChange {
            act,
            id: text_of(key, "id"),
            name: text_of(key, "name"),
            user: owner.map(|owner| text_of(&owner, "name")).unwrap_or_default(),
            by: who.0.identity().name,
        });
    }
}

/// What happened to a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyAct {
    /// It was made.
    Made,
    /// It has a new secret, and the one before opens nothing.
    Rotated,
    /// It is gone.
    Revoked,
}

/// A key made, rotated or revoked, as [`ApiService::on_key_change`] tells it. The key itself is not in it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct KeyChange {
    /// What happened.
    pub act: KeyAct,
    /// The id of the key.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// The name of the user it acts as.
    pub user: String,
    /// The name of who did it.
    pub by: String,
}

/// Writes that the key `id` was used at `now`, unless that was written a moment ago.
fn note_use(space: &mut dyn ObjectSpace, id: &str, now: DateTime) -> Result<(), SpaceError> {
    let kept = space.find(API_KEY_USE, &Value::Text(id.to_owned()))?;
    if let Some(Value::Date(used)) = kept.as_ref().map(|kept| kept.get("used")) {
        let ago = (now.days - used.days) * 24 * 60 * 60 + i64::from(now.seconds) - i64::from(used.seconds);
        // A last use ahead of now, from a clock put back, is written again too.
        if (0..USE_EVERY).contains(&ago) {
            return Ok(());
        }
    }
    let mut record = match kept {
        Some(kept) => kept,
        // A key from before storage kept this: when it was made, nobody knows.
        None => {
            let mut new = space.new_object(API_KEY_USE)?;
            new.set("id", id);
            new
        }
    };
    record.set("used", Value::Date(now));
    space.save(record)?;
    space.commit()
}

/// Deletes the key `id`, with the record of its use, and gives it back; `None` when it is not there.
fn forget(space: &mut dyn ObjectSpace, id: &str) -> Result<Option<Object>, SpaceError> {
    let id = Value::Text(id.to_owned());
    let Some(key) = space.find(SECURITY_API_KEY, &id)? else { return Ok(None) };
    space.delete(SECURITY_API_KEY, &id)?;
    if keeps_use(space) && space.find(API_KEY_USE, &id)?.is_some() {
        space.delete(API_KEY_USE, &id)?;
    }
    space.commit()?;
    Ok(Some(key))
}

fn text_of(key: &Object, field: &str) -> String {
    match key.get(field) {
        Value::Text(text) => text,
        _ => String::new(),
    }
}

/// The names of roles a key keeps, from how they are kept: joined by commas.
fn names_in(kept: &str) -> impl Iterator<Item = &str> {
    kept.split(',').map(str::trim).filter(|name| !name.is_empty())
}

/// The roles of the user that the key may use: all of them, if it names none. When every role has
/// to allow something, leaving one out would take away what it denies, so a key keeps them all.
fn narrowed(mut owner: Identity, key: &Object, merge: RoleMerge) -> Identity {
    let wanted = text_of(key, "roles");
    if wanted.is_empty() || merge != RoleMerge::default() {
        return owner;
    }
    let named: Vec<&str> = names_in(&wanted).collect();
    owner.roles.retain(|role| named.contains(&role.name()));
    owner
}

fn roles_asked(body: &Map<String, Json>, owner: &Identity, merge: RoleMerge) -> Result<String, Failure> {
    let Some(asked) = body.get("roles") else { return Ok(String::new()) };
    if merge != RoleMerge::default() {
        return Err(Failure::bad_request(
            "Here every role has to allow something, so a key cannot leave any of them out.",
        ));
    }
    let names = asked.as_array().ok_or_else(|| Failure::bad_request("roles is a list of names."))?;
    let mut kept = Vec::with_capacity(names.len());
    for name in names {
        let name = name.as_str().ok_or_else(|| Failure::bad_request("roles is a list of names."))?;
        // They are kept separated by commas, so one with a comma would read as others.
        if name.contains(',') || !owner.roles.iter().any(|role| role.name() == name) {
            return Err(Failure::bad_request(format!("The user does not have the role {name}.")));
        }
        kept.push(name);
    }
    if kept.is_empty() {
        return Err(Failure::bad_request("A key with roles names at least one."));
    }
    Ok(kept.join(","))
}

fn note(who: &Who, key: &Object, what: &str) {
    if let Some(trail) = &who.1 {
        trail.custom(SECURITY_API_KEY, &key.get("id"), "secret_hash", what);
    }
}

/// Keeps a new key of `owner`, called `name`, with `roles` (as kept: names joined by commas, or
/// empty for all of the owner's) and lasting `days` when given; the key as kept, and the key
/// itself, which shows only here.
fn insert_key(
    space: &SpaceMaker,
    owner: &Identity,
    name: &str,
    roles: &str,
    days: Option<i64>,
) -> Result<(Object, String), Failure> {
    let mut space = space();
    let mut key = space.new_object(SECURITY_API_KEY).map_err(stored)?;
    let id = uuid::Uuid::new_v4().simple().to_string();
    let secret = new_secret();
    key.set("id", id.clone());
    key.set("name", name);
    key.set("user_id", owner.key.clone());
    key.set("roles", roles);
    key.set("active", true);
    key.set("secret_hash", hash_of(&secret));
    let now = local_now();
    if let Some(days) = days {
        key.set("expires", Value::Date(DateTime { days: now.days + days, seconds: now.seconds }));
    }
    space.insert(key.clone()).map_err(stored)?;
    if keeps_use(&*space) {
        let mut made = space.new_object(API_KEY_USE).map_err(stored)?;
        made.set("id", id.clone());
        made.set("created", Value::Date(now));
        space.insert(made).map_err(stored)?;
    }
    space.commit().map_err(stored)?;
    Ok((key, format!("{PREFIX}{id}_{secret}")))
}

/// A key a program gets without anyone signing in to ask for it: what a server hands a build
/// agent that came with a token used once, say.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct IssuedKey {
    /// Its id: what [`revoke_key`] takes, and what `GET /api/auth/keys` lists.
    pub id: String,
    /// The key, as a program presents it in place of a token. It shows only here.
    pub key: String,
}

/// Makes a key for the user `user`, called `name`, over the users and roles that `space` keeps,
/// as an administrator does at `POST /api/auth/keys`, for the application itself to hand out.
/// With `roles`, the key keeps only those (each one the user has); with none, all of the user's.
/// With `expires_in_days` (1 to ten years), it stops working then.
///
/// **Its role.** Some programs cannot sign in: a build agent that comes up with a token used once
/// has no password to give. The application checks what it brought, then makes it a key of its
/// own, and from then on the agent is checked like anyone else, by the same service.
///
/// ```
/// # use std::rc::Rc;
/// # use ravenrs_app::{MemoryDatabase, ObjectSpace, Role, UserDirectory, security_entities};
/// # use ravenrs_app_server::{ApiRequest, ApiService, issue_key};
/// let database = MemoryDatabase::new(security_entities()).expect("entities");
/// let space: ravenrs_app::SpaceMaker = Rc::new(move || Box::new(database.space()) as Box<dyn ObjectSpace>);
/// let roles = vec![Role::new("agent")];
/// let directory = UserDirectory::new(space.clone(), roles.clone()).expect("directory");
/// directory.create_first_administrator("ana", "a-long-password").expect("first");
/// let issued = issue_key(&space, roles.clone(), "ana", "agent linux-1", &[], None).expect("made");
/// let mut service = ApiService::new(space, roles).expect("service");
/// let me = service.handle(ApiRequest::new("GET", "/api/me").bearer(issued.key));
/// assert_eq!(me.status, 200);
/// ```
pub fn issue_key(
    space: &SpaceMaker,
    roles: Vec<Role>,
    user: &str,
    name: &str,
    keep: &[&str],
    expires_in_days: Option<i64>,
) -> Result<IssuedKey, Failure> {
    if name.trim().is_empty() {
        return Err(Failure::bad_request("A key has a name."));
    }
    if expires_in_days.is_some_and(|days| !(1..=MOST_DAYS).contains(&days)) {
        return Err(Failure::bad_request("expires_in_days goes from 1 to ten years."));
    }
    let directory = UserDirectory::new(space.clone(), roles).map_err(stored)?;
    let owner = directory
        .identity_of(user)
        .map_err(stored)?
        .ok_or_else(|| Failure::bad_request("There is no such active user."))?;
    let mut body = Map::new();
    if !keep.is_empty() {
        body.insert("roles".to_owned(), json!(keep));
    }
    let roles = roles_asked(&body, &owner, RoleMerge::default())?;
    let (key, secret) = insert_key(space, &owner, name, &roles, expires_in_days)?;
    Ok(IssuedKey { id: text_of(&key, "id"), key: secret })
}

/// Forgets the key `id` that [`issue_key`] made, so it no longer works: a build agent removed.
/// A key that is not there is not an error.
pub fn revoke_key(space: &SpaceMaker, id: &str) -> Result<(), Failure> {
    forget(&mut *space(), id).map(|_| ()).map_err(stored)
}

/// A key there is, with everything but the key: what [`list_keys`] gives.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct KeyInfo {
    /// Its id: what [`revoke_key`] takes.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// The user it acts as, by the key of their record.
    pub user_id: Value,
    /// The roles it keeps, by name; empty for all of the user's.
    pub roles: Vec<String>,
    /// When it stops working, if it has a date.
    pub expires: Option<DateTime>,
    /// Whether it is on and not past its date. Its user may still be turned off.
    pub works: bool,
    /// When it was made, if storage kept it ([`api_key_use_entity`]).
    pub created: Option<DateTime>,
    /// When it was last used, give or take five minutes, if storage kept it.
    pub used: Option<DateTime>,
}

/// The keys there are, over what `space` keeps, for the application itself to show: as an administrator
/// reads at `GET /api/auth/keys`, with nobody signed in. By the name of the key.
///
/// ```
/// # use std::rc::Rc;
/// # use ravenrs_app::{MemoryDatabase, ObjectSpace, Role, UserDirectory, security_entities};
/// # use ravenrs_app_server::{api_key_use_entity, issue_key, list_keys, revoke_key};
/// let entities = security_entities().into_iter().chain([api_key_use_entity()]).collect();
/// let database = MemoryDatabase::new(entities).expect("entities");
/// let space: ravenrs_app::SpaceMaker = Rc::new(move || Box::new(database.space()) as Box<dyn ObjectSpace>);
/// let roles = vec![Role::new("agent")];
/// let directory = UserDirectory::new(space.clone(), roles.clone()).expect("directory");
/// directory.create_first_administrator("ana", "a-long-password").expect("first");
/// issue_key(&space, roles, "ana", "nightly job", &[], Some(30)).expect("made");
/// let keys = list_keys(&space).expect("read");
/// assert!(keys[0].works && keys[0].created.is_some() && keys[0].used.is_none());
/// revoke_key(&space, &keys[0].id).expect("revoked");
/// assert!(list_keys(&space).expect("read").is_empty());
/// ```
pub fn list_keys(space: &SpaceMaker) -> Result<Vec<KeyInfo>, Failure> {
    let space = space();
    let found = space.query(SECURITY_API_KEY, &Query::all()).map_err(stored)?;
    let kept = uses(&*space).map_err(stored)?;
    let date = |record: &Object, field: &str| match record.get(field) {
        Value::Date(date) => Some(date),
        _ => None,
    };
    let now = local_now();
    let mut keys: Vec<KeyInfo> = found
        .iter()
        .map(|key| {
            let id = text_of(key, "id");
            let of_use = kept.get(&id);
            KeyInfo {
                name: text_of(key, "name"),
                user_id: key.get("user_id"),
                roles: names_in(&text_of(key, "roles")).map(str::to_owned).collect(),
                expires: date(key, "expires"),
                works: works(key, now),
                created: of_use.and_then(|kept| date(kept, "created")),
                used: of_use.and_then(|kept| date(kept, "used")),
                id,
            }
        })
        .collect();
    keys.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    Ok(keys)
}
