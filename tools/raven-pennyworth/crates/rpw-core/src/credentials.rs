//! Credentials with a name, sealed in a vault: what a job names (`"credential": "github"`) and a
//! plugin reads with `Host::secret`.
//!
//! # How it works
//!
//! - **The vault** is `ravenrs-secrets`: ChaCha20-Poly1305 records in `cofre/` in the folder of
//!   data, under a key in `cofre.chave` (only its owner reads it) or, when it is set, in the
//!   variable `RPW_CHAVE` (64 hexadecimal digits), as a service manager hands secrets over.
//! - **The index** is the table `ci_credentials` of the core's file: the name, the kind, who made
//!   it and when, and the id of its record in the vault. No value ever goes there.
//! - **What is sealed** for a credential is what was filled in its form, with what its
//!   [`CredentialKind`](rpw_plugin_api::CredentialKind) says a plugin gets (`secret`) and a
//!   log hides (`hidden`), worked out when it was saved, so reading it needs no plugin.
//! - **Saving a name again** rotates its record: the old value stays out of every log.
//! - **Deleting** revokes the record and forgets the name.
//! - **One field** of a credential is read as `nome:campo` (`github:user`), so a step can take the
//!   user and the password of one credential apart; the log hides every value the credential
//!   hides, whichever field was read. A name never has `:`, so there is no doubt.
//! - **The description** says what the credential is for, as Jenkins's does; the list says, with it,
//!   which jobs and plugins name it ([`Ci::credentials`](crate::Ci::credentials)).

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use ravenrs_secrets::{FileStorage, KeyFile, KeyFromEnv, KeySource, SecretRef, Vault};
use rpw_plugin_api::CiError;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::host::{Secrets, ServerLog};
use crate::store::{Store, db};

/// The folder of the vault's records, in the folder of data.
pub const VAULT_DIR: &str = "cofre";
/// The file of the vault's key, in the folder of data.
pub const KEY_FILE: &str = "cofre.chave";
/// The variable that holds the key instead, as 64 hexadecimal digits.
pub const KEY_VARIABLE: &str = "RPW_CHAVE";
/// Who the core is to the vault. It is written into every record the vault keeps, so it stays the
/// name of before #1140: a vault made by Raven CI would no longer open its records under a new one.
const OWNER: &str = "raven-ci";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS ci_credentials (
    name TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    secret TEXT NOT NULL,
    created_by TEXT,
    created_ms INTEGER NOT NULL,
    updated_ms INTEGER NOT NULL
);
";

/// The column the vaults of 0.1.4 and before did not have.
const DESCRIPTION: &str = "ALTER TABLE ci_credentials ADD COLUMN description TEXT";

/// A credential as it is listed: never its value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CredentialInfo {
    /// What jobs name it by.
    pub name: String,
    /// Its kind, by the id of a plugin's kind: `token`.
    pub kind: String,
    /// What it is for, in words.
    pub description: Option<String>,
    /// The jobs and plugins whose settings or pipeline name it: `job loja/main`, `plugin email`.
    pub used_by: Vec<String>,
    /// Who made it.
    pub created_by: Option<String>,
    /// When it was made, on the core's clock.
    pub created_ms: i64,
    /// When its value last changed.
    pub updated_ms: i64,
}

/// What is sealed for one credential.
#[derive(Serialize, Deserialize)]
struct Sealed {
    fields: Value,
    secret: String,
    hidden: Vec<String>,
}

/// The vault of the core and its index.
pub struct Credentials {
    vault: Mutex<Vault<FileStorage>>,
    store: Arc<Store>,
    log: Arc<ServerLog>,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials").finish_non_exhaustive()
    }
}

fn vault_error(e: impl std::fmt::Display) -> CiError {
    CiError::failed(format!("o cofre: {e}"))
}

/// Checks a name of a credential: letters, numbers, `-`, `_` and `.`.
fn checked(name: &str) -> Result<&str, CiError> {
    let fine = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if fine {
        Ok(name)
    } else {
        Err(CiError::settings("nome", format!("{name:?} não serve: use letras, números, '-', '_' e '.'")))
    }
}

impl Credentials {
    /// The vault of the folder of data `dir`, made the first time.
    pub(crate) fn open(dir: &Path, store: Arc<Store>, log: Arc<ServerLog>) -> Result<Self, CiError> {
        store.db().execute_batch(SCHEMA).map_err(db)?;
        let has_description = store.db().prepare("SELECT description FROM ci_credentials LIMIT 0").is_ok();
        if !has_description {
            store.db().execute_batch(DESCRIPTION).map_err(db)?;
        }
        let storage = FileStorage::new(dir.join(VAULT_DIR)).map_err(vault_error)?;
        let source: Box<dyn KeySource> = if let Some(name) = rpw_plugin_api::legado::present(KEY_VARIABLE) {
            Box::new(KeyFromEnv(name))
        } else {
            Box::new(KeyFile::new(dir.join(KEY_FILE)))
        };
        let vault = Vault::open(source.as_ref(), storage).map_err(vault_error)?;
        Ok(Self { vault: Mutex::new(vault), store, log })
    }

    fn vault(&self) -> std::sync::MutexGuard<'_, Vault<FileStorage>> {
        self.vault.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn reference(&self, name: &str) -> Result<Option<(SecretRef, String)>, CiError> {
        let found: Option<(String, String)> = self
            .store
            .db()
            .query_row("SELECT secret, kind FROM ci_credentials WHERE name = ?1", params![name], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()
            .map_err(db)?;
        Ok(found.and_then(|(text, kind)| SecretRef::parse(&text).map(|secret| (secret, kind))))
    }

    /// Seals `fields` of the kind `kind` as `name`, with what a plugin gets and what a log hides
    /// (`secret`, `hidden`); rotates it when the name is there already.
    pub(crate) fn save(
        &self,
        name: &str,
        kind: &str,
        fields: &Value,
        (secret, hidden): (String, Vec<String>),
        description: Option<&str>,
        by: Option<&str>,
    ) -> Result<(), CiError> {
        let name = checked(name)?;
        let sealed = serde_json::to_string(&Sealed { fields: fields.clone(), secret, hidden })
            .map_err(|e| CiError::failed(e.to_string()))?;
        let now = self.store.now_ms();
        match self.reference(name)? {
            Some((secret, was)) if was == kind => {
                self.vault().rotate(&secret, &sealed, OWNER).map_err(vault_error)?;
                self.store
                    .db()
                    .execute(
                        "UPDATE ci_credentials SET updated_ms = ?2, description = COALESCE(?3, description) WHERE name = ?1",
                        params![name, now, description],
                    )
                    .map_err(db)?;
            }
            Some((_, was)) => {
                return Err(CiError::settings(
                    "tipo",
                    format!("a credencial {name} é do tipo {was}; apague-a antes de criá-la como {kind}"),
                ));
            }
            None => {
                let secret = self.vault().put(kind, &sealed, OWNER).map_err(vault_error)?;
                self.store
                    .db()
                    .execute(
                        "INSERT INTO ci_credentials (name, kind, secret, created_by, created_ms, updated_ms, description) VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
                        params![name, kind, secret.to_string(), by, now, description],
                    )
                    .map_err(db)?;
            }
        }
        Ok(())
    }

    /// Every credential, by name, with no value.
    pub fn list(&self) -> Result<Vec<CredentialInfo>, CiError> {
        let db = self.store.db();
        let mut stmt = db
            .prepare(
                "SELECT name, kind, created_by, created_ms, updated_ms, description FROM ci_credentials ORDER BY name",
            )
            .map_err(crate::store::db)?;
        let rows = stmt
            .query_map([], |row| {
                Ok(CredentialInfo {
                    name: row.get(0)?,
                    kind: row.get(1)?,
                    description: row.get(5)?,
                    used_by: Vec::new(),
                    created_by: row.get(2)?,
                    created_ms: row.get(3)?,
                    updated_ms: row.get(4)?,
                })
            })
            .map_err(crate::store::db)?;
        rows.collect::<Result<_, _>>().map_err(crate::store::db)
    }

    /// Revokes `name` and forgets it.
    pub(crate) fn delete(&self, name: &str) -> Result<(), CiError> {
        let (secret, _) = self
            .reference(name)?
            .ok_or_else(|| CiError::unavailable(format!("não há a credencial {name}")))?;
        self.vault().revoke(&secret, OWNER).map_err(vault_error)?;
        self.store.db().execute("DELETE FROM ci_credentials WHERE name = ?1", params![name]).map_err(db)?;
        Ok(())
    }

    fn sealed(&self, name: &str) -> Option<Sealed> {
        let (secret, _) = self.reference(name).ok()??;
        let text = self.vault().reveal(&secret, OWNER).ok()?;
        serde_json::from_str(&text).ok()
    }
}

/// `nome:campo` apart: the credential and, when there is one, the field.
pub(crate) fn field_of(asked: &str) -> (&str, Option<&str>) {
    match asked.split_once(':') {
        Some((name, field)) => (name, Some(field)),
        None => (asked, None),
    }
}

/// The value of `field` in what was filled for a credential, as text.
fn field_value(fields: &Value, field: &str) -> Option<String> {
    match fields.get(field)? {
        Value::String(text) => Some(text.clone()),
        Value::Null => None,
        other => Some(other.to_string()),
    }
}

impl Secrets for Credentials {
    fn get(&self, asked: &str) -> Option<String> {
        let (name, field) = field_of(asked);
        let sealed = self.sealed(name)?;
        let value = match field {
            None => sealed.secret,
            Some(field) => field_value(&sealed.fields, field)?,
        };
        self.log.add_hidden(&value);
        Some(value)
    }

    fn hidden(&self, asked: &str) -> Vec<String> {
        let (name, _) = field_of(asked);
        self.sealed(name)
            .map(|sealed| {
                let mut hidden = sealed.hidden;
                hidden.push(sealed.secret);
                hidden
            })
            .unwrap_or_default()
    }
}

/// The secrets a core reads: its vault, or what it was given, as a test gives.
pub(crate) struct Either {
    pub vault: Option<Arc<Credentials>>,
    pub given: Arc<dyn Secrets>,
}

impl Secrets for Either {
    fn get(&self, name: &str) -> Option<String> {
        self.vault.as_ref().and_then(|vault| vault.get(name)).or_else(|| self.given.get(name))
    }

    fn hidden(&self, name: &str) -> Vec<String> {
        let mut hidden = self.vault.as_ref().map(|vault| vault.hidden(name)).unwrap_or_default();
        hidden.extend(self.given.hidden(name));
        hidden
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_owner_of_the_records_never_follows_the_name_of_the_product() {
        // The vaults in use were sealed under this owner; changing it makes every secret unreadable
        // ("não há o segredo", 0.1.10 in production).
        assert_eq!(super::OWNER, "raven-ci");
    }
}
