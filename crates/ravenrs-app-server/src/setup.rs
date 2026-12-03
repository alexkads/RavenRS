//! The first access of a server nobody signs in to yet (#1173): its first administrator, made by whoever set
//! the server up, from the app itself.
//!
//! # Its role
//!
//! A server is reached by everyone on its network, so the first to open it cannot simply become its
//! administrator. Whoever set it up is the one who can read its log or its folder: the application gives them a
//! code there, and `POST /api/auth/setup` makes the first administrator only for who brings it.
//!
//! # How it works
//!
//! [`ApiService::first_access`] takes a [`FirstAccess`], which checks the code and is told when it is no longer
//! needed. `GET /api/auth/setup` answers, to anyone, whether the administrator is missing and for how many days
//! the server offers to keep people signed in: what the screen at the door has to know. With somebody already
//! there the route answers 409, for good.

use std::rc::Rc;

use ravenrs_app::PasswordError;
use serde_json::{Value as Json, json};

use crate::{ApiRequest, ApiService, Failure, body_of};

/// Who knows the code of the first access.
pub trait FirstAccess {
    /// Whether `code` is the one; `Err` with what to tell who brought it, in the words of the application.
    fn check(&self, code: &str) -> Result<(), String>;

    /// The first administrator is there: the code is worth nothing any more.
    fn done(&self) {}
}

impl ApiService {
    /// Lets the first administrator be made at `POST /api/auth/setup`, by who brings the code of `access`.
    /// Without it, the first user is made in the setup of the server, as before.
    pub fn first_access(mut self, access: impl FirstAccess + 'static) -> Self {
        self.setup = Some(Rc::new(access));
        self
    }

    /// `GET /api/auth/setup`: what the screen at the door has to know.
    pub(crate) fn door(&self) -> Result<(u16, Json), Failure> {
        let needed = self.setup.is_some() && self.directory.is_empty()?;
        Ok((200, json!({ "needed": needed, "remember_days": self.days_offered() })))
    }

    /// `POST /api/auth/setup` with `name`, `password` and `code`: the first administrator, signed in.
    pub(crate) fn set_up(&mut self, request: &ApiRequest) -> Result<(u16, Json), Failure> {
        let access = self.setup.clone().ok_or_else(Failure::not_found)?;
        let body = body_of(request)?;
        let text = |name: &str| body.get(name).and_then(Json::as_str).unwrap_or("").to_owned();
        if text("password").len() > crate::MOST_PASSWORD {
            return Err(Failure::bad_request("The password is too long."));
        }
        // One at a time, so two who come together do not both become the first.
        let shared = self.shared.clone();
        let _turn = shared.turning();
        if !self.directory.is_empty()? {
            return Err(Failure::new(409, "has_administrator", "This server already has an administrator."));
        }
        self.count_try(request)?;
        access.check(&text("code")).map_err(|why| Failure::new(403, "wrong_code", why))?;
        let identity =
            self.directory.create_first_administrator(&text("name"), &text("password")).map_err(|error| {
                match error {
                    PasswordError::NotAllowed => {
                        Failure::new(409, "has_administrator", "This server already has an administrator.")
                    }
                    error => Failure::new(422, "refused", error.to_string()),
                }
            })?;
        access.done();
        Ok((201, self.grant(identity, &body, request)?))
    }
}
