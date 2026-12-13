//! The devices someone stays signed in on (#1175): a session that lasts days, renewed without the password.
//!
//! # Its role
//!
//! A session opened with a password is short, and lives in the memory of the process. For an app a person
//! opens every day that means typing the password every day, and again whenever the server restarts. With
//! `"keep": true`, signing in also gives a **refresh token**: the app keeps it where the system keeps
//! secrets and trades it for a new session at `POST /api/auth/refresh`.
//!
//! # How it works
//!
//! - **One record for each device** ([`remembered_device_entity`]), which storage has to know. Only hashes of
//!   the token are kept, as for the keys, so a copy of the file signs nobody in.
//! - **Each use turns the token**: the answer carries the next one, and the one used is worth nothing. One
//!   that comes back after that was copied by someone, so the device is signed out, with the sessions it
//!   opened, and the audit trail says so. Two windows of the same person may ask at the same moment, so
//!   the one before is only refused, with nothing ended, for [a few seconds](ApiService::refresh_leeway).
//! - **It ends** days after its last use, on signing out, when its owner is turned off, when somebody ends it
//!   at `DELETE /api/auth/sessions/{id}`, and when the password changes, wherever it was changed: the record
//!   carries a mark of the password it was made with.
//! - **In a browser** the token goes in a cookie the page cannot read (`"cookie": true`): `HttpOnly`, `Secure`,
//!   `SameSite=Strict`, sent only to `/api/auth`.

use std::time::{Duration, Instant};

use ravenrs_app::{
    EntityInfo, FieldInfo, FieldKind, Identity, Object, Permissions, Query, SECURITY_USER, Value, local_now,
    value_to_json,
};
use ravenrs_criteria::DateTime;
use serde_json::{Map, Value as Json, json};

use crate::keys::{Who, hash_of, new_secret, same};
use crate::shared::Signed;
use crate::{ApiRequest, ApiService, Failure};

/// The entity of the devices, which storage has to know for [`ApiService::remember_days`].
pub const REMEMBERED_DEVICE: &str = "SecurityRememberedDevice";

const PREFIX: &str = "rvr_";
/// The most days a device stays signed in without being used.
pub(crate) const MOST_DAYS: u32 = 365;
/// The longest name of a device kept.
const MOST_NAME: usize = 120;

/// The devices people stay signed in on. It keeps hashes of the tokens, never a token.
pub fn remembered_device_entity() -> EntityInfo {
    EntityInfo::new(REMEMBERED_DEVICE)
        .caption("Devices signed in")
        .field(FieldInfo::new("id", FieldKind::Guid).key())
        .field(FieldInfo::new("user_id", FieldKind::Reference(SECURITY_USER.to_owned())).caption("User"))
        .field(FieldInfo::new("name", FieldKind::Text).default_property())
        .field(FieldInfo::new("address", FieldKind::Text))
        .field(FieldInfo::new("secret_hash", FieldKind::Text).secret())
        .field(FieldInfo::new("previous_hash", FieldKind::Text).secret())
        .field(FieldInfo::new("password_mark", FieldKind::Text).secret())
        .field(FieldInfo::new("created", FieldKind::DateTime))
        .field(FieldInfo::new("used", FieldKind::DateTime))
        .field(FieldInfo::new("expires", FieldKind::DateTime))
}

fn text(record: &Object, field: &str) -> String {
    match record.get(field) {
        Value::Text(text) => text,
        _ => String::new(),
    }
}

fn after(now: DateTime, days: u32) -> Value {
    Value::Date(DateTime { days: now.days + i64::from(days), seconds: now.seconds })
}

/// How long ago `then` was, at `now`.
fn since(then: &Value, now: DateTime) -> Option<Duration> {
    let Value::Date(then) = then else { return None };
    let seconds = (now.days - then.days) * 24 * 60 * 60 + i64::from(now.seconds) - i64::from(then.seconds);
    Some(Duration::from_secs(u64::try_from(seconds).unwrap_or(0)))
}

/// Why a device is not signed in any more, with a code for the app to say it in its own words.
fn ended(code: &'static str, message: &str) -> Failure {
    Failure::new(401, code, message)
}

fn gone() -> Failure {
    ended("session_ended", "This device was signed out.")
}

impl ApiService {
    /// For how many days without use someone who asked to stay signed in (`"keep": true` at
    /// `POST /api/auth/token`) does: thirty by default, at most 365, and 0 to give nobody that. It works only
    /// over a storage that knows [`remembered_device_entity`]; with one that does not, nothing changes.
    pub fn remember_days(mut self, days: u32) -> Self {
        self.remember_days = days.min(MOST_DAYS);
        self
    }

    /// How long a session lasts when the app can renew it by itself. An hour by default; one opened without
    /// `"keep"` lasts [`session_lifetime`](Self::session_lifetime).
    pub fn access_lifetime(mut self, lifetime: Duration) -> Self {
        self.access_lifetime = lifetime;
        self
    }

    /// For how long a refresh token that was just traded is refused with nothing ended, as two windows of the
    /// same person may ask at once. Ten seconds by default.
    pub fn refresh_leeway(mut self, leeway: Duration) -> Self {
        self.refresh_leeway = leeway;
        self
    }

    /// The days it offers to keep someone signed in; 0 when it does not.
    pub(crate) fn days_offered(&self) -> u32 {
        let known = self.entities.iter().any(|entity| entity.name == REMEMBERED_DEVICE);
        if known { self.remember_days } else { 0 }
    }

    /// The name of the cookie: of this application, as another on the same host has its own.
    fn cookie_name(&self) -> String {
        let name: String = self
            .title
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|letter| letter.to_ascii_lowercase())
            .collect();
        format!("ravenrs_refresh_{name}")
    }

    fn put_cookie(&mut self, value: &str, days: u32) {
        let (name, age) = (self.cookie_name(), u64::from(days) * 24 * 60 * 60);
        self.set_cookie =
            Some(format!("{name}={value}; Path=/api/auth; Max-Age={age}; HttpOnly; Secure; SameSite=Strict"));
    }

    /// The refresh token a request brings: in the body, or in the cookie of a page.
    fn refresh_of(&self, request: &ApiRequest) -> Option<(String, bool)> {
        let body = serde_json::from_slice::<Json>(&request.body).ok();
        if let Some(token) = body.as_ref().and_then(|body| body["refresh"].as_str()) {
            return Some((token.to_owned(), false));
        }
        let name = self.cookie_name();
        let mut cookies = request.cookie.as_deref()?.split(';').filter_map(|one| one.trim().split_once('='));
        cookies
            .find(|(known, value)| *known == name && !value.is_empty())
            .map(|(_, value)| (value.to_owned(), true))
    }

    /// A mark of the password `user` has now, which changes with it and tells nothing about it.
    fn password_mark(&self, user: &Value) -> Result<String, Failure> {
        let found = (self.space)().find(SECURITY_USER, user)?;
        Ok(found.map(|user| hash_of(&text(&user, "password_hash"))).unwrap_or_default())
    }

    /// Keeps `user` signed in on the device `body` names: its id and the token, which shows only here.
    fn remember(
        &self,
        user: &Value,
        body: &Map<String, Json>,
        request: &ApiRequest,
    ) -> Result<(String, String), Failure> {
        let (id, secret, now) = (uuid::Uuid::new_v4().simple().to_string(), new_secret(), local_now());
        let mut space = (self.space)();
        // Those past their time go when somebody comes in.
        for old in space.query(REMEMBERED_DEVICE, &Query::all())? {
            if self.is_over(&old, now) {
                space.delete(REMEMBERED_DEVICE, &old.get("id"))?;
            }
        }
        let mut device = space.new_object(REMEMBERED_DEVICE)?;
        let name: String = body
            .get("device")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .trim()
            .chars()
            .take(MOST_NAME)
            .collect();
        device.set("id", id.clone());
        device.set("user_id", user.clone());
        device.set("name", name);
        device.set("address", request.client.clone().unwrap_or_default());
        device.set("secret_hash", hash_of(&secret));
        device.set("password_mark", self.password_mark(user)?);
        device.set("created", Value::Date(now));
        device.set("used", Value::Date(now));
        device.set("expires", after(now, self.remember_days));
        space.insert(device)?;
        space.commit()?;
        Ok((id.clone(), format!("{PREFIX}{id}_{secret}")))
    }

    fn is_over(&self, device: &Object, now: DateTime) -> bool {
        match device.get("expires") {
            Value::Date(expires) => (expires.days, expires.seconds) <= (now.days, now.seconds),
            // A date nobody can read is not a device signed in forever.
            _ => true,
        }
    }

    /// Opens a session for `identity`, and what keeps it: what signing in, the first access and a new
    /// password answer. `body` says whether to stay signed in, on which device, and whether the token goes in
    /// a cookie.
    pub(crate) fn grant(
        &mut self,
        identity: Identity,
        body: &Map<String, Json>,
        request: &ApiRequest,
    ) -> Result<Json, Failure> {
        let flag = |name: &str| body.get(name) == Some(&Json::Bool(true));
        let must_change_password = identity.must_change_password;
        let days = if flag("keep") && !must_change_password { self.days_offered() } else { 0 };
        let kept = if days > 0 { Some(self.remember(&identity.key, body, request)?) } else { None };
        let (device, refresh) = kept.unzip();
        let mut answer = self.open(identity, device);
        if let Some(object) = answer.as_object_mut() {
            object.insert("must_change_password".to_owned(), json!(must_change_password));
            self.give(object, refresh, days, flag("cookie"));
        }
        Ok(answer)
    }

    /// Puts the refresh token where the app asked for it.
    fn give(&mut self, answer: &mut Map<String, Json>, refresh: Option<String>, days: u32, cookie: bool) {
        let Some(refresh) = refresh else { return };
        answer.insert("remember_days".to_owned(), json!(days));
        if cookie {
            self.put_cookie(&refresh, days);
        } else {
            answer.insert("refresh".to_owned(), json!(refresh));
        }
    }

    /// Opens a session, of `device` when there is one.
    fn open(&mut self, identity: Identity, device: Option<String>) -> Json {
        let now = Instant::now();
        let lifetime = if device.is_some() { self.access_lifetime } else { self.lifetime };
        let signed = Signed {
            user: identity.key.clone(),
            author: identity.name.clone(),
            expires: now + lifetime,
            device,
        };
        let session = self.session_for(identity, &signed);
        let (token, name) = (crate::token(), signed.author.clone());
        self.shared.open(token.clone(), signed);
        self.sessions.insert(token.clone(), session);
        json!({ "token": token, "expires_in": lifetime.as_secs(), "name": name })
    }

    /// `POST /api/auth/refresh`: trades the token of a device for a session and the next token.
    pub(crate) fn refresh(&mut self, request: &ApiRequest) -> Result<(u16, Json), Failure> {
        // With no token there was nothing to renew, which is not a session that ended.
        let (token, cookie) = self.refresh_of(request).ok_or_else(Failure::unauthorized)?;
        // One at a time: of two threads with the same token, one turns it and the other finds it turned.
        let shared = self.shared.clone();
        let _turn = shared.turning();
        let answer = self.turn(&token, cookie, request);
        if cookie && answer.as_ref().is_err_and(|failure| failure.code != RENEWED) {
            self.put_cookie("", 0);
        }
        answer
    }

    fn turn(&mut self, token: &str, cookie: bool, request: &ApiRequest) -> Result<(u16, Json), Failure> {
        let (id, secret) =
            token.strip_prefix(PREFIX).and_then(|rest| rest.split_once('_')).ok_or_else(gone)?;
        let days = self.days_offered();
        if days == 0 {
            return Err(gone());
        }
        let mut space = (self.space)();
        let key = Value::Text(id.to_owned());
        let Some(mut device) = space.find(REMEMBERED_DEVICE, &key)? else { return Err(gone()) };
        let now = local_now();
        if self.is_over(&device, now) {
            self.forget(id)?;
            return Err(ended("session_expired", "This device was not used for too long."));
        }
        let user = device.get("user_id");
        let presented = hash_of(secret);
        if !same(&presented, &text(&device, "secret_hash")) {
            let just_now = same(&presented, &text(&device, "previous_hash"))
                && since(&device.get("used"), now).is_some_and(|ago| ago < self.refresh_leeway);
            if just_now {
                return Err(ended(RENEWED, "This session was renewed a moment ago."));
            }
            self.forget(id)?;
            self.note_reuse(&user, &device);
            return Err(ended(
                "session_reused",
                "This session was used in two places, so it was signed out in both.",
            ));
        }
        let Some(identity) = self.directory.identity_by_key(&user)? else {
            self.forget_all_of(&user)?;
            return Err(gone());
        };
        if !same(&self.password_mark(&user)?, &text(&device, "password_mark")) {
            self.forget(id)?;
            return Err(ended("password_changed", "The password changed. Sign in with the new one."));
        }
        let next = new_secret();
        device.set("previous_hash", presented);
        device.set("secret_hash", hash_of(&next));
        device.set("used", Value::Date(now));
        device.set("expires", after(now, days));
        if let Some(client) = &request.client {
            device.set("address", client.clone());
        }
        space.save(device)?;
        space.commit()?;
        let mut answer = self.open(identity, Some(id.to_owned()));
        if let Some(object) = answer.as_object_mut() {
            self.give(object, Some(format!("{PREFIX}{id}_{next}")), days, cookie);
        }
        Ok((200, answer))
    }

    fn note_reuse(&self, user: &Value, device: &Object) {
        tracing::warn!(device = %text(device, "id"), "a refresh token came back after it was traded");
        let Some(settings) = self.audit.clone() else { return };
        let author = match self.directory.identity_by_key(user) {
            Ok(Some(identity)) => identity.name,
            _ => String::new(),
        };
        let trail = ravenrs_app::AuditTrail::new(settings, move || author.clone());
        trail.write_with(self.space.clone());
        trail.custom(REMEMBERED_DEVICE, &device.get("id"), "secret_hash", "Refresh token reused: signed out");
    }

    /// Signs the device `id` out, with the sessions it opened.
    fn forget(&self, id: &str) -> Result<(), Failure> {
        let mut space = (self.space)();
        let key = Value::Text(id.to_owned());
        if space.find(REMEMBERED_DEVICE, &key)?.is_some() {
            space.delete(REMEMBERED_DEVICE, &key)?;
            space.commit()?;
        }
        self.shared.close_device(id);
        Ok(())
    }

    /// Signs `user` out of every device.
    pub(crate) fn forget_all_of(&self, user: &Value) -> Result<(), Failure> {
        if self.days_offered() == 0 {
            return Ok(());
        }
        let mut space = (self.space)();
        for device in space.query(REMEMBERED_DEVICE, &Query::all())? {
            if device.get("user_id") == *user {
                space.delete(REMEMBERED_DEVICE, &device.get("id"))?;
            }
        }
        space.commit()?;
        Ok(())
    }

    /// `POST /api/auth/revoke`: ends the session, and the device it is of.
    pub(crate) fn sign_out(&mut self, request: &ApiRequest) -> Result<(u16, Json), Failure> {
        if let Some(token) = &request.bearer {
            if let Some(device) = self.shared.session(token, Instant::now()).and_then(|signed| signed.device)
            {
                self.forget(&device)?;
            }
            self.shared.close(token);
            self.sessions.remove(token);
        }
        // With the session already over, the token of the device still says which one it is.
        if let Some((refresh, cookie)) = self.refresh_of(request) {
            if let Some((id, secret)) = refresh.strip_prefix(PREFIX).and_then(|rest| rest.split_once('_')) {
                let found = (self.space)().find(REMEMBERED_DEVICE, &Value::Text(id.to_owned()));
                if let Ok(Some(device)) = found
                    && same(&hash_of(secret), &text(&device, "secret_hash"))
                {
                    self.forget(id)?;
                }
            }
            if cookie {
                self.put_cookie("", 0);
            }
        }
        Ok((200, json!({})))
    }

    /// After a new password: every device of `user` is signed out, and the one this request came from goes
    /// on, with a token of the new password.
    pub(crate) fn remember_again(
        &mut self,
        user: &Value,
        body: &Map<String, Json>,
        request: &ApiRequest,
    ) -> Result<Json, Failure> {
        let days = self.days_offered();
        let token = request.bearer.clone().unwrap_or_default();
        let device = self.shared.session(&token, Instant::now()).and_then(|signed| signed.device);
        let mut answer = Map::new();
        if days == 0 {
            return Ok(Json::Object(answer));
        }
        let mut body = body.clone();
        if let Some(id) = &device
            && let Some(old) = (self.space)().find(REMEMBERED_DEVICE, &Value::Text(id.clone()))?
        {
            body.insert("device".to_owned(), json!(text(&old, "name")));
        }
        self.forget_all_of(user)?;
        if device.is_some() || body.get("keep") == Some(&Json::Bool(true)) {
            let (id, refresh) = self.remember(user, &body, request)?;
            self.shared.belongs_to(&token, &id);
            let cookie = body.get("cookie") == Some(&Json::Bool(true));
            self.give(&mut answer, Some(refresh), days, cookie);
        }
        Ok(Json::Object(answer))
    }

    /// `GET /api/auth/sessions`: the devices of who asks. An administrator may ask for those of `user`, or of
    /// everyone with `all=true`.
    pub(crate) fn list_devices(&self, request: &ApiRequest, who: &Who) -> Result<(u16, Json), Failure> {
        let asks_all = request.query.get("all").is_some_and(|all| all == "true");
        let of = request.query.get("user");
        if (asks_all || of.is_some()) && !who.0.with(Permissions::is_administrator) {
            return Err(Failure::denied());
        }
        if self.days_offered() == 0 {
            return Ok((200, json!({ "items": [] })));
        }
        let mine = who.0.identity().key;
        let space = (self.space)();
        let users = space.query(SECURITY_USER, &Query::all())?;
        let name_of = |key: &Value| {
            users
                .iter()
                .find(|user| user.get("id") == *key)
                .map(|user| text(user, "name"))
                .unwrap_or_default()
        };
        let token = request.bearer.as_deref().unwrap_or_default();
        let here = self.shared.session(token, Instant::now()).and_then(|signed| signed.device);
        let now = local_now();
        let date = |device: &Object, field: &str| value_to_json(&device.get(field));
        let mut found: Vec<Object> = space
            .query(REMEMBERED_DEVICE, &Query::all())?
            .into_iter()
            .filter(|device| !self.is_over(device, now))
            .filter(|device| match of {
                Some(name) => name_of(&device.get("user_id")) == *name,
                None => asks_all || device.get("user_id") == mine,
            })
            .collect();
        found.sort_by_key(|device| match device.get("used") {
            Value::Date(used) => std::cmp::Reverse((used.days, used.seconds)),
            _ => std::cmp::Reverse((i64::MIN, 0)),
        });
        let items: Vec<Json> = found
            .iter()
            .map(|device| {
                let id = text(device, "id");
                json!({
                    "user": name_of(&device.get("user_id")),
                    "name": text(device, "name"),
                    "address": text(device, "address"),
                    "created": date(device, "created"),
                    "used": date(device, "used"),
                    "expires": date(device, "expires"),
                    "current": here.as_ref() == Some(&id),
                    "id": id,
                })
            })
            .collect();
        Ok((200, json!({ "items": items })))
    }

    /// `DELETE /api/auth/sessions/{id}`: signs a device out. Someone else's is for administrators, and to the
    /// others is a device that is not there.
    pub(crate) fn end_device(&self, id: &str, who: &Who) -> Result<(u16, Json), Failure> {
        if self.days_offered() == 0 {
            return Err(Failure::not_found());
        }
        let found = (self.space)().find(REMEMBERED_DEVICE, &Value::Text(id.to_owned()))?;
        let device = found.ok_or_else(Failure::not_found)?;
        if device.get("user_id") != who.0.identity().key && !who.0.with(Permissions::is_administrator) {
            return Err(Failure::denied());
        }
        self.forget(id)?;
        if let Some(trail) = &who.1 {
            trail.custom(REMEMBERED_DEVICE, &device.get("id"), "secret_hash", "Device signed out");
        }
        Ok((200, json!({})))
    }
}

/// What a token that was just traded is refused with: the app reads the newer one it keeps and asks again.
pub(crate) const RENEWED: &str = "session_renewed";
