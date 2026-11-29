//! The names Raven Pennyworth had when it was called Raven CI (#1140), still read where the new
//! one is missing, so a machine that had it installed goes on working after the update.
//!
//! - A variable `RPW_X` falls back to `RAVEN_CI_X` ([`var`], [`var_os`], [`present`]).
//! - The folder of data `~/.rpw` falls back to `~/.raven-ci` when only the old one exists
//!   ([`home_data`]).
//! - The database `rpw.sqlite` takes the place of `raven-ci.sqlite` in a folder that has only
//!   the old one ([`move_database`]).
//! - A repository with no `.rpw.toml` has its `.raven-ci.toml` read ([`PIPELINE_FILE`]).
//!
//! The new name always wins: an old name is looked at only when the new one is not there.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The prefix of the variables now.
pub const PREFIX: &str = "RPW_";
/// The prefix of the variables of Raven CI.
pub const OLD_PREFIX: &str = "RAVEN_CI_";
/// The folder of data under the home, now.
pub const HOME_DIR: &str = ".rpw";
/// The folder of data of Raven CI under the home.
pub const OLD_HOME_DIR: &str = ".raven-ci";
/// The database of the core of Raven CI, in its folder of data.
pub const OLD_DATABASE_FILE: &str = "raven-ci.sqlite";
/// The pipeline file of Raven CI in a repository.
pub const PIPELINE_FILE: &str = ".raven-ci.toml";

/// The old name of the variable `name` (`RPW_TOKEN` → `RAVEN_CI_TOKEN`), or none when it is not
/// one of `RPW_`.
pub fn old_name(name: &str) -> Option<String> {
    name.strip_prefix(PREFIX).map(|rest| format!("{OLD_PREFIX}{rest}"))
}

/// The value of `name` from `get`, else of its old name.
pub fn lookup(name: &str, get: impl Fn(&str) -> Option<OsString>) -> Option<OsString> {
    get(name).or_else(|| old_name(name).and_then(|old| get(&old)))
}

/// The variable `name` of the environment, else its old name.
pub fn var_os(name: &str) -> Option<OsString> {
    lookup(name, |n| std::env::var_os(n))
}

/// As [`std::env::var`], with the old name when the new one is not set.
pub fn var(name: &str) -> Result<String, std::env::VarError> {
    match std::env::var(name) {
        Err(std::env::VarError::NotPresent) => match old_name(name) {
            Some(old) => std::env::var(old),
            None => Err(std::env::VarError::NotPresent),
        },
        found => found,
    }
}

/// The name under which `name` is set in the environment: itself, its old name, or none.
pub fn present(name: &str) -> Option<String> {
    if std::env::var_os(name).is_some() {
        return Some(name.to_owned());
    }
    old_name(name).filter(|old| std::env::var_os(old).is_some())
}

/// The folder of data under `home`: `.rpw`, or `.raven-ci` when only that one exists.
pub fn home_data(home: &Path) -> PathBuf {
    let new = home.join(HOME_DIR);
    let old = home.join(OLD_HOME_DIR);
    if !new.exists() && old.is_dir() { old } else { new }
}

/// Renames `raven-ci.sqlite` (and its `-wal` and `-shm`) to `database` in `dir` when the folder
/// has only the old one. Says whether it moved anything.
pub fn move_database(dir: &Path, database: &str) -> std::io::Result<bool> {
    let old = dir.join(OLD_DATABASE_FILE);
    if dir.join(database).exists() || !old.is_file() {
        return Ok(false);
    }
    for suffix in ["-wal", "-shm"] {
        let side = dir.join(format!("{OLD_DATABASE_FILE}{suffix}"));
        if side.is_file() {
            std::fs::rename(&side, dir.join(format!("{database}{suffix}")))?;
        }
    }
    std::fs::rename(&old, dir.join(database))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rpw-legado-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_variable_falls_back_to_the_old_name_and_the_new_one_wins() {
        let only_old = |n: &str| (n == "RAVEN_CI_HOME").then(|| OsString::from("/srv/ci"));
        assert_eq!(lookup("RPW_HOME", only_old), Some("/srv/ci".into()));
        let both = |n: &str| match n {
            "RPW_HOME" => Some(OsString::from("/novo")),
            "RAVEN_CI_HOME" => Some(OsString::from("/velho")),
            _ => None,
        };
        assert_eq!(lookup("RPW_HOME", both), Some("/novo".into()));
        assert_eq!(lookup("HOME", only_old), None);
        assert_eq!(old_name("RPW_TOKEN").as_deref(), Some("RAVEN_CI_TOKEN"));
    }

    #[test]
    fn the_old_folder_of_data_is_used_only_when_the_new_one_is_missing() {
        let home = temp("home");
        assert_eq!(home_data(&home), home.join(".rpw"));
        std::fs::create_dir(home.join(".raven-ci")).unwrap();
        assert_eq!(home_data(&home), home.join(".raven-ci"));
        std::fs::create_dir(home.join(".rpw")).unwrap();
        assert_eq!(home_data(&home), home.join(".rpw"));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn the_old_database_is_renamed_with_its_journal_once() {
        let dir = temp("db");
        std::fs::write(dir.join("raven-ci.sqlite"), "dados").unwrap();
        std::fs::write(dir.join("raven-ci.sqlite-wal"), "wal").unwrap();
        assert!(move_database(&dir, "rpw.sqlite").unwrap());
        assert_eq!(std::fs::read_to_string(dir.join("rpw.sqlite")).unwrap(), "dados");
        assert_eq!(std::fs::read_to_string(dir.join("rpw.sqlite-wal")).unwrap(), "wal");
        assert!(!dir.join("raven-ci.sqlite").exists());
        std::fs::write(dir.join("raven-ci.sqlite"), "outro").unwrap();
        assert!(!move_database(&dir, "rpw.sqlite").unwrap(), "the new one wins");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
