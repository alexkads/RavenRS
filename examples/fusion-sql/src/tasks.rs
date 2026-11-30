//! Background work: queries, connection tests and installing the BI Publisher runner.
//!
//! The UI thread never blocks: each job runs in a thread of its own and sends its outcome
//! over a channel. A `UiWaker` asks for a rebuild when the answer arrives.

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, channel};

use ravenrs::prelude::UiWaker;

use crate::oracle::{Credentials, OracleClient, SqlResult};
use crate::store::Connection;

/// The bundled BI Publisher catalog object that makes SQL possible.
pub const CATALOG: &[u8] = include_bytes!("../resources/DataViewerTool.xdrz");

pub enum Outcome {
    Tested { name: String, result: Result<bool, String> },
    Installed { name: String, result: Result<(), String> },
    Queried { tab: u64, result: Result<SqlResult, String> },
}

#[derive(Default)]
pub struct Tasks {
    pending: RefCell<Vec<Receiver<Outcome>>>,
    waker: RefCell<Option<UiWaker>>,
}

impl Tasks {
    pub fn new() -> Self {
        Self::default()
    }

    /// Called from the build with the window's waker, so a finished thread can ask for a redraw.
    pub fn attach(&self, waker: UiWaker) {
        *self.waker.borrow_mut() = Some(waker);
    }

    /// Every outcome that arrived since the last build.
    pub fn poll(&self) -> Vec<Outcome> {
        let mut outcomes = Vec::new();
        let mut pending = self.pending.borrow_mut();
        let mut index = 0;
        while index < pending.len() {
            match pending[index].try_recv() {
                Ok(outcome) => {
                    outcomes.push(outcome);
                    pending.remove(index);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => index += 1,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    pending.remove(index);
                }
            }
        }
        outcomes
    }

    fn spawn(&self, work: impl FnOnce() -> Outcome + Send + 'static) {
        let (send, receive) = channel();
        self.pending.borrow_mut().push(receive);
        let waker = self.waker.borrow().clone();
        std::thread::spawn(move || {
            let outcome = work();
            let _ = send.send(outcome);
            if let Some(waker) = waker {
                waker.wake();
            }
        });
    }

    pub fn test_connection(&self, connection: &Connection) {
        let name = connection.name.clone();
        let credentials = connection.credentials();
        self.spawn(move || {
            let client = OracleClient::new(credentials);
            let result = client.validate_login().map_err(|error| error.to_string());
            Outcome::Tested { name, result }
        });
    }

    pub fn install_runner(&self, connection: &Connection) {
        let name = connection.name.clone();
        let credentials = connection.credentials();
        self.spawn(move || {
            let client = OracleClient::new(credentials);
            let result = client.upload_dataviewer_catalog(CATALOG).map_err(|error| error.to_string());
            Outcome::Installed { name, result }
        });
    }

    pub fn run_query(&self, tab: u64, connection: &Connection, sql: &str, max_rows: u32) {
        let credentials: Credentials = connection.credentials();
        let sql = sql.to_owned();
        self.spawn(move || {
            let client = OracleClient::new(credentials);
            let result = client.run_sql(&sql, max_rows).map_err(|error| error.to_string());
            Outcome::Queried { tab, result }
        });
    }
}
