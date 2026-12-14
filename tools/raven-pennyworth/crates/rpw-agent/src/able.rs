//! What this machine can do for a build (#1216): its system, its tools, its speed, the caches it
//! has warm, and which of the folders the server asked about are here.
//!
//! Asking a tool its version runs a program, so a thread of its own looks, once a minute; the hello
//! only says what it last saw, and only when it changed since the server last heard it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rpw_core::agents::has_path;
use rpw_core::capabilities::Capabilities;

use crate::VERSION;

/// How long between two looks.
pub const LOOK: Duration = Duration::from_secs(60);

#[derive(Debug, Default)]
struct State {
    turn: u32,
    now: Option<Capabilities>,
    heard: bool,
    asked: Vec<String>,
}

/// What this machine can do, as last seen.
#[derive(Debug, Default)]
pub struct Able(Mutex<State>);

impl Able {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The first look, which runs no program: the first hello already says the system and the tools.
    pub fn glance(&self, dir: &Path, plugins: Vec<String>, warm: &[PathBuf]) {
        self.lock().now = Some(Capabilities::glance(dir, plugins, warm));
    }

    /// Looks again: the speed is measured once for each version and kept in `dir`.
    pub fn look(&self, dir: &Path, plugins: Vec<String>, warm: &[PathBuf]) {
        let (turn, last) = {
            let state = self.lock();
            (state.turn, state.now.clone())
        };
        let seen = Capabilities::look(turn, last, dir, VERSION, plugins, warm);
        let mut state = self.lock();
        state.turn = state.turn.wrapping_add(1);
        state.heard = state.heard && state.now.as_ref() == Some(&seen);
        state.now = Some(seen);
    }

    /// What the next hello says: nothing when the server has already heard it.
    pub fn news(&self) -> Option<Capabilities> {
        let state = self.lock();
        if state.heard { None } else { state.now.clone() }
    }

    /// The server answered the hello that said `said`, asking about the folders `asked`.
    pub fn answered(&self, said: Option<&Capabilities>, asked: Vec<String>) {
        let mut state = self.lock();
        state.heard = state.heard || (said.is_some() && state.now.as_ref() == said);
        state.asked = asked;
    }

    /// The server may have forgotten this machine: the next hello says everything.
    pub fn say_again(&self) {
        self.lock().heard = false;
    }

    /// Which of the folders the server asked about are on this machine.
    pub fn paths(&self) -> BTreeMap<String, bool> {
        let asked = self.lock().asked.clone();
        asked.into_iter().map(|path| (path.clone(), has_path(&path))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_hears_only_what_changed() {
        let able = Able::default();
        let dir = std::env::temp_dir();
        assert_eq!(able.news(), None);
        able.glance(&dir, vec!["shell".to_owned()], &[]);
        let said = able.news();
        assert_eq!(said.as_ref().map(|c| c.os.as_str()), Some(std::env::consts::OS));
        able.answered(said.as_ref(), Vec::new());
        assert_eq!(able.news(), None);
        able.say_again();
        assert_eq!(able.news(), said);
        // A hello on its way when a look found something else does not count as heard.
        let old = Capabilities { cpus: 999, ..said.clone().unwrap_or_default() };
        able.answered(Some(&old), Vec::new());
        assert_eq!(able.news(), said);
    }

    #[test]
    fn it_says_which_of_the_folders_asked_about_are_here() {
        let able = Able::default();
        let here = std::env::temp_dir().display().to_string();
        able.answered(None, vec![here.clone(), "/nao/existe/aqui".to_owned()]);
        assert_eq!(able.paths(), BTreeMap::from([(here, true), ("/nao/existe/aqui".to_owned(), false)]));
    }
}
