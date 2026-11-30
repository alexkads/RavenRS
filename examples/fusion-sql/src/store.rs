//! On-disk state: connections, history, favorites and settings.
//!
//! Credentials live in the same file as Pi Cube kept them (a local SQLite database);
//! the file is created with mode 0600 on Unix and stays inside the user's config folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::oracle::Credentials;

pub const APP_DIR: &str = "Raven Fusion SQL";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Connection {
    pub name: String,
    pub url: String,
    pub username: String,
    #[serde(default)]
    pub sso: bool,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub token: Option<String>,
}

impl Connection {
    pub fn credentials(&self) -> Credentials {
        Credentials {
            host: self.url.clone(),
            username: self.username.clone(),
            password: if self.sso { None } else { self.password.clone() },
            token: if self.sso { self.token.clone() } else { None },
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub sql: String,
    pub connection: String,
    pub rows: usize,
    pub seconds: f64,
    pub date: String,
    pub status: String,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Favorite {
    pub name: String,
    pub sql: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub max_rows: u32,
    pub delimiter: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self { max_rows: 1000, delimiter: "|".to_owned() }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AppData {
    #[serde(default)]
    pub connections: Vec<Connection>,
    #[serde(default)]
    pub active: Option<String>,
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
    #[serde(default)]
    pub favorites: Vec<Favorite>,
    #[serde(default)]
    pub settings: Settings,
}

/// The state file and the operations the UI needs on it.
#[derive(Clone, Debug)]
pub struct Store {
    path: PathBuf,
    pub data: AppData,
}

impl Store {
    pub fn load() -> Self {
        let path = data_path();
        Self::at(path)
    }

    pub fn at(path: PathBuf) -> Self {
        let data = fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<AppData>(&text).ok())
            .unwrap_or_default();
        Self { path, data }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn save(&self) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("Cannot create {}: {error}", parent.display()))?;
        }
        let json = serde_json::to_string_pretty(&self.data).map_err(|error| error.to_string())?;
        let temporary = self.path.with_extension("json.tmp");
        fs::write(&temporary, json)
            .map_err(|error| format!("Cannot write {}: {error}", temporary.display()))?;
        restrict_permissions(&temporary);
        fs::rename(&temporary, &self.path)
            .map_err(|error| format!("Cannot replace {}: {error}", self.path.display()))?;
        Ok(())
    }

    pub fn connection(&self, name: &str) -> Option<&Connection> {
        self.data.connections.iter().find(|connection| connection.name == name)
    }

    pub fn active_connection(&self) -> Option<&Connection> {
        self.data.active.as_deref().and_then(|name| self.connection(name))
    }

    pub fn upsert_connection(&mut self, connection: Connection) {
        if let Some(existing) = self.data.connections.iter_mut().find(|item| item.name == connection.name) {
            *existing = connection;
        } else {
            self.data.connections.push(connection);
            self.data.connections.sort_by_key(|item| item.name.to_lowercase());
        }
        if self.data.active.is_none() {
            self.data.active = self.data.connections.first().map(|item| item.name.clone());
        }
    }

    pub fn remove_connection(&mut self, name: &str) {
        self.data.connections.retain(|connection| connection.name != name);
        if self.data.active.as_deref() == Some(name) {
            self.data.active = self.data.connections.first().map(|item| item.name.clone());
        }
        self.data.history.retain(|entry| entry.connection != name);
    }

    pub fn set_active(&mut self, name: &str) {
        if self.connection(name).is_some() {
            self.data.active = Some(name.to_owned());
        }
    }

    pub fn add_history(&mut self, entry: HistoryEntry) {
        if self.data.history.first().is_some_and(|last| last.sql == entry.sql && last.status == entry.status)
        {
            return;
        }
        self.data.history.insert(0, entry);
        self.data.history.truncate(200);
    }

    pub fn add_favorite(&mut self, favorite: Favorite) {
        if let Some(existing) =
            self.data.favorites.iter_mut().find(|item| item.name.eq_ignore_ascii_case(&favorite.name))
        {
            *existing = favorite;
        } else {
            self.data.favorites.push(favorite);
            self.data.favorites.sort_by_key(|item| item.name.to_lowercase());
        }
    }

    pub fn remove_favorite(&mut self, name: &str) {
        self.data.favorites.retain(|favorite| favorite.name != name);
    }
}

fn restrict_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

pub fn data_path() -> PathBuf {
    config_dir().join("data.json")
}

fn config_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = home {
            return home.join("Library/Application Support").join(APP_DIR);
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join(APP_DIR);
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(config) = std::env::var_os("XDG_CONFIG_HOME") {
            return PathBuf::from(config).join(APP_DIR);
        }
    }
    home.unwrap_or_else(|| PathBuf::from(".")).join(".config").join(APP_DIR)
}

/// `YYYY-MM-DD HH:MM:SS UTC`, made without a date library.
pub fn now_utc() -> String {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs());
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = rest / 3_600;
    let minute = (rest % 3_600) / 60;
    let second = rest % 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
}

/// Howard Hinnant's `civil_from_days`, for the Gregorian calendar.
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = (z - era * 146_097) as u64;
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 { month_prime + 3 } else { month_prime - 9 } as u32;
    if month <= 2 {
        year += 1;
    }
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_store() -> Store {
        let directory = std::env::temp_dir().join(format!("fusion-sql-test-{}", std::process::id()));
        Store::at(directory.join("data.json"))
    }

    #[test]
    fn round_trips_through_json() {
        let mut store = temporary_store();
        store.upsert_connection(Connection {
            name: "DEV".to_owned(),
            url: "https://dev.oraclecloud.com".to_owned(),
            username: "user@example.com".to_owned(),
            sso: false,
            password: Some("secret".to_owned()),
            token: None,
        });
        store.add_favorite(Favorite { name: "People".to_owned(), sql: "select 1 from dual".to_owned() });
        store.save().unwrap();

        let reloaded = Store::at(store.path().to_path_buf());
        assert_eq!(reloaded.data.connections.len(), 1);
        assert_eq!(reloaded.data.connections[0].name, "DEV");
        assert_eq!(reloaded.data.active.as_deref(), Some("DEV"));
        assert_eq!(reloaded.data.favorites.len(), 1);
        assert_eq!(reloaded.data.settings.max_rows, 1000);
    }

    #[test]
    fn skips_the_same_history_entry_twice() {
        let mut store = temporary_store();
        let entry = |status: &str| HistoryEntry {
            sql: "select 1 from dual".to_owned(),
            connection: "DEV".to_owned(),
            rows: 1,
            seconds: 0.2,
            date: now_utc(),
            status: status.to_owned(),
            error: None,
        };
        store.add_history(entry("success"));
        store.add_history(entry("success"));
        assert_eq!(store.data.history.len(), 1);
        store.add_history(entry("error"));
        assert_eq!(store.data.history.len(), 2);
    }

    #[test]
    fn formats_a_known_instant() {
        // 2026-11-30 00:00:00 UTC
        let seconds = 1_796_000_000u64;
        let days = (seconds / 86_400) as i64;
        let (year, month, day) = civil_from_days(days);
        assert_eq!((year, month, day), (2026, 11, 30));
    }
}
