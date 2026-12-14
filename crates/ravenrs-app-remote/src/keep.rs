//! Signing in, and staying signed in for days (#1175).
//!
//! # Its role
//!
//! `ravenrs-app-server` gives an app that asks to be remembered a *refresh token*, which turns at each use.
//! [`RemoteClient`] keeps it in a [`SessionStore`] and trades it by itself: when the app opens
//! ([`RemoteClient::renew`]) and when a request finds the session over, which is then asked again. The screens
//! see no difference.
//!
//! # How it works
//!
//! | Where the app runs | Who keeps the token |
//! |---|---|
//! | On the desktop | `SystemStore` (feature `system-keyring`): Keychain, Credential Manager or Secret Service |
//! | In a browser | The browser, in a cookie the page cannot read ([`RemoteClient::keep_in_cookie`]) |
//! | In a test | [`MemoryStore`] |
//!
//! One renewal runs at a time, and whoever asks for another meanwhile waits for that one: the token turns, and
//! two at once would look like a copy of it. Two processes of the same person may still meet; the one the
//! server refuses for that reads the store again, where the other left the newer token. A server that does not
//! answer ends nothing: the token stays for when it is back.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use serde_json::{Map, Value as Json, json};

use crate::{Answered, RemoteClient, SignInError, message_of};

/// Where what keeps someone signed in stays between runs. What fails to be kept lasts while the app is open.
pub trait SessionStore {
    /// What is kept.
    fn read(&self) -> Option<String>;

    /// Keeps it, over what was there.
    fn write(&self, refresh: &str);

    /// Takes it out.
    fn forget(&self);
}

/// Kept in memory, for a test. A clone is the same place.
#[derive(Clone, Debug, Default)]
pub struct MemoryStore(Rc<RefCell<Option<String>>>);

impl SessionStore for MemoryStore {
    fn read(&self) -> Option<String> {
        self.0.borrow().clone()
    }

    fn write(&self, refresh: &str) {
        *self.0.borrow_mut() = Some(refresh.to_owned());
    }

    fn forget(&self) {
        *self.0.borrow_mut() = None;
    }
}

/// Kept in the system's own store: Keychain, Credential Manager or Secret Service. Where there is none, as on a
/// server with no desktop, the person stays signed in only while the app is open.
#[cfg(all(feature = "system-keyring", not(target_arch = "wasm32")))]
#[derive(Clone, Debug)]
pub struct SystemStore(ravenrs_secrets::SystemSecret);

#[cfg(all(feature = "system-keyring", not(target_arch = "wasm32")))]
impl SystemStore {
    /// For the app with this identifier, over the server at this address: each server has its own.
    pub fn new(app: impl Into<String>, server: &str) -> Self {
        Self(ravenrs_secrets::SystemSecret::new(app, server.trim_end_matches('/')))
    }
}

#[cfg(all(feature = "system-keyring", not(target_arch = "wasm32")))]
impl SessionStore for SystemStore {
    fn read(&self) -> Option<String> {
        self.0.get().ok().flatten().map(|kept| kept.as_str().to_owned())
    }

    fn write(&self, refresh: &str) {
        let _ = self.0.set(refresh);
    }

    fn forget(&self) {
        let _ = self.0.forget();
    }
}

/// How signing in went.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SignedIn {
    /// Who it is, as the server calls them; empty from a server that does not say.
    pub name: String,
    /// They have to choose a new password before anything else.
    pub must_change_password: bool,
}

/// What the screen at the door has to know before anyone signs in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Door {
    /// Nobody signs in to this server yet: it waits for its first administrator.
    pub needs_first_access: bool,
    /// For how many days without use it keeps someone signed in; 0 when it does not.
    pub remember_days: u32,
}

/// Why the first administrator was not made.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SetUpError {
    /// The code is not the one, in the server's words.
    WrongCode(String),
    /// Somebody else was the first.
    HasAdministrator,
    /// The name or the password will not do, or the server could not be reached, in its own words.
    Other(String),
}

/// Why someone who was signed in is not any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SessionEnd {
    /// This device was signed out, here or by somebody else.
    SignedOut,
    /// It went unused for longer than the server keeps anyone.
    Expired,
    /// Its token was used in two places, so the server ended it in both.
    Reused,
    /// The password changed since.
    PasswordChanged,
}

/// Why a session was not renewed.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RenewError {
    /// Nobody is kept signed in here.
    Nobody,
    /// The server ended it.
    Ended(SessionEnd),
    /// The server did not answer, or could not. What is kept stays, for when it does.
    Offline(String),
}

type Waiting = Box<dyn FnOnce(Result<SignedIn, RenewError>)>;

/// What a client keeps someone signed in with.
#[derive(Default)]
pub(crate) struct Keeping {
    store: RefCell<Option<Rc<dyn SessionStore>>>,
    in_cookie: Cell<bool>,
    device: RefCell<String>,
    /// What is kept now, when the store could not keep it either.
    refresh: RefCell<Option<String>>,
    /// Whether the person here asked to stay signed in, or was when the app opened.
    kept: Cell<bool>,
    /// They asked to, and still have to choose a password.
    wants: Cell<bool>,
    renewing: RefCell<Option<Vec<Waiting>>>,
    ended: Cell<Option<SessionEnd>>,
    on_ended: RefCell<Option<Rc<dyn Fn()>>>,
}

impl RemoteClient {
    /// The same client keeping in `store` who asks to stay signed in.
    pub fn keep_in(self, store: impl SessionStore + 'static) -> Self {
        *self.0.keeping.store.borrow_mut() = Some(Rc::new(store));
        self
    }

    /// The same client with the browser keeping who asks to stay signed in, in a cookie the page cannot read.
    /// The page has to come from the server it talks to, over HTTPS or from this computer.
    pub fn keep_in_cookie(self) -> Self {
        self.0.keeping.in_cookie.set(true);
        self
    }

    /// The same client saying it runs on `name` ("Painel no MacBook"): how its line reads in the list of
    /// devices somebody is signed in on.
    pub fn device_name(self, name: impl Into<String>) -> Self {
        *self.0.keeping.device.borrow_mut() = name.into();
        self
    }

    /// Whether it has where to keep someone signed in.
    pub fn keeps(&self) -> bool {
        self.0.keeping.in_cookie.get() || self.0.keeping.store.borrow().is_some()
    }

    /// Whether a session that is over can be renewed with nobody typing anything.
    pub fn can_renew(&self) -> bool {
        self.0.keeping.kept.get()
    }

    /// Why the server ended the session this client was keeping, once: what to say at the door.
    pub fn take_ended(&self) -> Option<SessionEnd> {
        self.0.keeping.ended.take()
    }

    /// Runs this when the server ends the session this client was keeping, in place of what ran before.
    pub fn on_ended(&self, run: impl Fn() + 'static) {
        *self.0.keeping.on_ended.borrow_mut() = Some(Rc::new(run));
    }

    /// Signs in, keeping the token for what comes next.
    pub fn sign_in(
        &self,
        name: &str,
        password: &str,
        done: impl FnOnce(Result<SignedIn, SignInError>) + 'static,
    ) {
        self.sign_in_keeping(name, password, false, done);
    }

    /// Signs in and, with `keep`, stays signed in for the days the server says.
    pub fn sign_in_keeping(
        &self,
        name: &str,
        password: &str,
        keep: bool,
        done: impl FnOnce(Result<SignedIn, SignInError>) + 'static,
    ) {
        let client = self.clone();
        let mut body = self.keep_body(keep);
        body.insert("name".to_owned(), json!(name));
        body.insert("password".to_owned(), json!(password));
        let body = Json::Object(body);
        self.ask_once("POST", "/api/auth/token", Some(&body), move |answer| match answer {
            Ok((200, body)) => done(Ok(client.entered(&body, keep))),
            Ok((401, _)) => done(Err(SignInError::Rejected)),
            Ok((_, body)) => done(Err(SignInError::Other(message_of(&body)))),
            Err(why) => done(Err(SignInError::Other(why))),
        });
    }

    /// Asks what the door has to know. A server that does not say is one with people in it, that keeps nobody.
    pub fn door(&self, done: impl FnOnce(Result<Door, String>) + 'static) {
        self.ask_once("GET", "/api/auth/setup", None, move |answer| match answer {
            Ok((200, body)) => done(Ok(Door {
                needs_first_access: body["needed"] == true,
                remember_days: body["remember_days"]
                    .as_u64()
                    .and_then(|days| u32::try_from(days).ok())
                    .unwrap_or(0),
            })),
            Ok(_) => done(Ok(Door::default())),
            Err(why) => done(Err(why)),
        });
    }

    /// Makes the first administrator of a server that waits for one, with the `code` of who set it up, and
    /// signs them in.
    pub fn set_up(
        &self,
        name: &str,
        password: &str,
        code: &str,
        keep: bool,
        done: impl FnOnce(Result<SignedIn, SetUpError>) + 'static,
    ) {
        let client = self.clone();
        let mut body = self.keep_body(keep);
        body.insert("name".to_owned(), json!(name));
        body.insert("password".to_owned(), json!(password));
        body.insert("code".to_owned(), json!(code));
        let body = Json::Object(body);
        self.ask_once("POST", "/api/auth/setup", Some(&body), move |answer| match answer {
            Ok((201, body)) => done(Ok(client.entered(&body, keep))),
            Ok((403, body)) => done(Err(SetUpError::WrongCode(message_of(&body)))),
            Ok((409, _)) => done(Err(SetUpError::HasAdministrator)),
            Ok((_, body)) => done(Err(SetUpError::Other(message_of(&body)))),
            Err(why) => done(Err(SetUpError::Other(why))),
        });
    }

    /// Opens a session with what is kept, and no password: what an app does when it opens. Requests do it by
    /// themselves when they find the session over.
    pub fn renew(&self, done: impl FnOnce(Result<SignedIn, RenewError>) + 'static) {
        if let Some(waiting) = self.0.keeping.renewing.borrow_mut().as_mut() {
            waiting.push(Box::new(done));
            return;
        }
        let Some(kept) = self.kept_token() else { return done(Err(RenewError::Nobody)) };
        *self.0.keeping.renewing.borrow_mut() = Some(vec![Box::new(done)]);
        self.trade(kept, true);
    }

    /// The token to trade: `None` when there is none, and `Some(None)` when the browser has it.
    fn kept_token(&self) -> Option<Option<String>> {
        let keeping = &self.0.keeping;
        if keeping.in_cookie.get() {
            return Some(None);
        }
        // The store first: another window of the same person may have left a newer one there.
        let stored = keeping.store.borrow().as_ref().and_then(|store| store.read());
        stored.or_else(|| keeping.refresh.borrow().clone()).map(Some)
    }

    fn trade(&self, kept: Option<String>, again: bool) {
        let body = match &kept {
            Some(refresh) => json!({ "refresh": refresh }),
            None => json!({ "cookie": true }),
        };
        let client = self.clone();
        self.ask_once("POST", "/api/auth/refresh", Some(&body), move |answer| {
            let result = client.traded(&answer, kept.as_deref());
            if let Err(RenewError::Nobody) = &result
                && again
                && is_renewed(&answer)
            {
                // Another window traded it a moment ago, and left the next one in the same place.
                let next = client.kept_token();
                if let Some(next) = next.filter(|next| next.is_none() || *next != kept) {
                    return client.trade(next, false);
                }
            }
            let waiting = client.0.keeping.renewing.borrow_mut().take().unwrap_or_default();
            for done in waiting {
                done(result.clone());
            }
        });
    }

    fn traded(&self, answer: &Answered, used: Option<&str>) -> Result<SignedIn, RenewError> {
        match answer {
            Ok((200, body)) => Ok(self.entered(body, true)),
            Ok((401, body)) => {
                let why = match body["error"].as_str() {
                    Some("session_ended") => SessionEnd::SignedOut,
                    Some("session_expired") => SessionEnd::Expired,
                    Some("session_reused") => SessionEnd::Reused,
                    Some("password_changed") => SessionEnd::PasswordChanged,
                    // No token, or one traded a moment ago.
                    _ => return Err(RenewError::Nobody),
                };
                self.forget_kept(used);
                self.0.keeping.ended.set(Some(why));
                let run = self.0.keeping.on_ended.borrow().clone();
                if let Some(run) = run {
                    run();
                }
                Err(RenewError::Ended(why))
            }
            Ok((_, body)) => Err(RenewError::Offline(message_of(body))),
            Err(why) => Err(RenewError::Offline(why.clone())),
        }
    }

    /// Lets go of what is kept, unless somebody signed in again meanwhile and the store has another.
    fn forget_kept(&self, used: Option<&str>) {
        let keeping = &self.0.keeping;
        keeping.kept.set(false);
        keeping.refresh.borrow_mut().take();
        self.0.token.borrow_mut().take();
        let store = keeping.store.borrow().clone();
        if let Some(store) = store
            && (used.is_none() || store.read().as_deref() == used)
        {
            store.forget();
        }
    }

    /// What asking to stay signed in adds to a request.
    fn keep_body(&self, keep: bool) -> Map<String, Json> {
        let keeping = &self.0.keeping;
        let mut body = Map::new();
        if keep && self.keeps() {
            body.insert("keep".to_owned(), json!(true));
            body.insert("device".to_owned(), json!(*keeping.device.borrow()));
            if keeping.in_cookie.get() {
                body.insert("cookie".to_owned(), json!(true));
            }
        }
        body
    }

    /// Takes the session and the token an answer brings.
    fn entered(&self, body: &Json, keep: bool) -> SignedIn {
        let text = |name: &str| body[name].as_str().map(str::to_owned);
        *self.0.token.borrow_mut() = text("token");
        self.0.keeping.ended.take();
        let must_change_password = body["must_change_password"] == true;
        self.0.keeping.wants.set(keep && must_change_password);
        self.keep(body);
        SignedIn { name: text("name").unwrap_or_default(), must_change_password }
    }

    /// Keeps the token of an answer, when it gives one, here or in the cookie.
    fn keep(&self, body: &Json) {
        let keeping = &self.0.keeping;
        if let Some(refresh) = body["refresh"].as_str() {
            *keeping.refresh.borrow_mut() = Some(refresh.to_owned());
            let store = keeping.store.borrow().clone();
            if let Some(store) = store {
                store.write(refresh);
            }
            keeping.kept.set(true);
        } else {
            // What was there was of whoever was here before.
            keeping.refresh.borrow_mut().take();
            let store = keeping.store.borrow().clone();
            if let Some(store) = store {
                store.forget();
            }
            keeping.kept.set(keeping.in_cookie.get() && body["remember_days"].as_u64().is_some());
        }
    }

    /// Changes the password of whoever signed in. Whoever was staying signed in here goes on, and is signed
    /// out of everywhere else.
    pub fn change_password(&self, current: &str, new: &str, done: impl FnOnce(Result<(), String>) + 'static) {
        let mut body = self.keep_body(self.can_renew() || self.0.keeping.wants.get());
        body.insert("current".to_owned(), json!(current));
        body.insert("new".to_owned(), json!(new));
        let client = self.clone();
        let body = Json::Object(body);
        self.ask("POST", "/api/auth/password", Some(&body), move |answer| match answer {
            Ok((200, body)) => {
                client.0.keeping.wants.set(false);
                client.keep(&body);
                done(Ok(()));
            }
            Ok((_, body)) => done(Err(message_of(&body))),
            Err(why) => done(Err(why)),
        });
    }

    /// Ends the session, here and on the server, with what keeps it.
    pub fn sign_out(&self) {
        let body = match self.0.keeping.refresh.borrow().as_ref() {
            Some(refresh) => json!({ "refresh": refresh }),
            None => json!({}),
        };
        self.ask_once("POST", "/api/auth/revoke", Some(&body), |_| {});
        self.forget_kept(None);
        self.0.keeping.wants.set(false);
    }
}

fn is_renewed(answer: &Answered) -> bool {
    matches!(answer, Ok((401, body)) if body["error"] == "session_renewed")
}
