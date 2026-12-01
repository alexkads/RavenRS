//! The window's state: tabs live in the hub, everything else is here.

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs::prelude::*;

use crate::model::{Binds, Hub};

pub struct App {
    pub hub: Hub,
    pub rail: State<usize>,
    pub filter: State<String>,
    pub pinned: State<Vec<String>>,
    pub expanded: State<Vec<String>>,
    pub connections_open: State<bool>,
    pub form_open: State<bool>,
    pub form_name: State<String>,
    pub form_url: State<String>,
    pub form_user: State<String>,
    pub form_sso: State<bool>,
    pub form_secret: State<String>,
    pub form_note: State<String>,
    pub form_editing: Rc<RefCell<Option<String>>>,
    pub favorite_name_open: State<bool>,
    pub favorite_name: State<String>,
    pub binds: Rc<RefCell<Option<Binds>>>,
    pub binds_open: State<bool>,
    pub settings_max_rows: State<String>,
    pub settings_delimiter: State<String>,
    pub settings_note: State<String>,
}

impl std::fmt::Debug for App {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("App").finish_non_exhaustive()
    }
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}
