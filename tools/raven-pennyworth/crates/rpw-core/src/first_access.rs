//! The code of the first access (#1173): what proves that who makes the first administrator from the panel also
//! reaches this machine.
//!
//! # Its place
//!
//! [`api::service_with`](crate::api::service_with) hands [`FirstAccessCode`] to the library, whose route
//! `POST /api/auth/setup` asks it whether a code is the one. `rpw servir` calls [`prepare`] before it answers,
//! and `rpw servico instalar` and `estado` read the same file with [`waiting`].
//!
//! # How it works
//!
//! The code is in `<dados>/primeiro-acesso`, which only the server's user reads (600), with the address of the
//! panel. It is written to the log whenever it is made, is asked for whoever comes, from this machine too
//! (behind a proxy everyone comes from 127.0.0.1), changes after [`MOST_ERRORS`] wrong ones, and goes away with
//! the first administrator.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ravenrs_app_server::FirstAccess;
use rpw_plugin_api::CiError;

use crate::Ci;

/// The file of the code, in the folder of data.
pub const FIRST_ACCESS_FILE: &str = "primeiro-acesso";
/// How many wrong codes before it changes.
const MOST_ERRORS: u32 = 5;
/// Letters and digits nobody takes for one another: no 0 and O, 1, I and L.
const ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";

/// A first access somebody still has to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    /// The code, as `7KQX-M2PD`.
    pub code: String,
    /// The address of the panel, when the server serves it.
    pub panel: Option<String>,
    errors: u32,
}

impl Waiting {
    /// The line that tells whoever set the server up what to do.
    pub fn line(&self) -> String {
        match &self.panel {
            Some(panel) => format!(
                "Primeiro acesso: abra {panel}#codigo={code} ou use o código {code}",
                code = self.code
            ),
            None => format!("Primeiro acesso: no painel, use o código {}", self.code),
        }
    }
}

fn failed(e: impl std::fmt::Display) -> CiError {
    CiError::failed(format!("o primeiro acesso: {e}"))
}

pub(crate) fn new_code() -> String {
    let random = uuid::Uuid::new_v4();
    let count = ALPHABET.len() as u128;
    // The bits a UUID fixes are past what eight letters take of the first half.
    let mut rest = u128::from_be_bytes(*random.as_bytes()) >> 80;
    let mut code = String::with_capacity(9);
    for at in 0..8 {
        if at == 4 {
            code.push('-');
        }
        code.push(char::from(ALPHABET[usize::try_from(rest % count).unwrap_or(0)]));
        rest /= count;
    }
    code
}

/// A code with neither dashes nor spaces, in capitals: how it is compared.
fn plain(code: &str) -> String {
    code.chars().filter(char::is_ascii_alphanumeric).map(|one| one.to_ascii_uppercase()).collect()
}

fn write(data: &Path, waiting: &Waiting) -> Result<(), CiError> {
    use std::io::Write;
    let file = data.join(FIRST_ACCESS_FILE);
    let partial = data.join(format!("{FIRST_ACCESS_FILE}.parcial"));
    let _ = std::fs::remove_file(&partial);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut made = options.open(&partial).map_err(failed)?;
    let panel = waiting.panel.as_deref().unwrap_or_default();
    writeln!(made, "{}\n{}\n{panel}", waiting.code, waiting.errors).map_err(failed)?;
    drop(made);
    std::fs::rename(&partial, &file).map_err(failed)
}

/// The first access the server whose data is in `data` waits for, if it does.
pub fn waiting(data: &Path) -> Option<Waiting> {
    let text = std::fs::read_to_string(data.join(FIRST_ACCESS_FILE)).ok()?;
    let mut lines = text.lines();
    let code = lines.next().filter(|code| plain(code).len() == 8)?.to_owned();
    let errors = lines.next().and_then(|errors| errors.parse().ok()).unwrap_or(0);
    let panel = lines.next().filter(|panel| !panel.is_empty()).map(str::to_owned);
    Some(Waiting { code, panel, errors })
}

/// Takes the code away: somebody is there.
pub fn over(data: &Path) {
    let _ = std::fs::remove_file(data.join(FIRST_ACCESS_FILE));
}

/// Leaves the first access ready in `data`, with the panel at `panel`, when nobody signs in to this server yet;
/// otherwise there is none. A code that was there goes on, so a restart does not void what somebody copied.
pub fn prepare(data: &Path, panel: Option<&str>) -> Result<Option<Waiting>, CiError> {
    let maker = crate::people::users(&crate::api::users_file(data))?;
    let directory = ravenrs_app::UserDirectory::new(maker, crate::people::roles()).map_err(failed)?;
    if !directory.is_empty().map_err(failed)? {
        over(data);
        return Ok(None);
    }
    let (code, errors) =
        waiting(data).map_or_else(|| (new_code(), 0), |waiting| (waiting.code, waiting.errors));
    let made = Waiting { code, errors, panel: panel.map(str::to_owned) };
    write(data, &made)?;
    Ok(Some(made))
}

/// Checks the code for the library, over the file every thread of the server shares.
pub(crate) struct FirstAccessCode {
    pub(crate) ci: Arc<Ci>,
    pub(crate) data: PathBuf,
}

impl FirstAccessCode {
    fn change(&self, panel: Option<String>) {
        let made = Waiting { code: new_code(), errors: 0, panel };
        match write(&self.data, &made) {
            Ok(()) => self.ci.log().write(&made.line()),
            Err(why) => self.ci.log().write(&why.to_string()),
        }
    }
}

impl FirstAccess for FirstAccessCode {
    fn check(&self, code: &str) -> Result<(), String> {
        let Some(now) = waiting(&self.data) else {
            // Nobody prepared it, as in a server that was emptied while it ran.
            self.change(None);
            return Err("O código não confere. Veja o código no log do servidor.".to_owned());
        };
        if plain(code) == plain(&now.code) {
            return Ok(());
        }
        let errors = now.errors + 1;
        if errors >= MOST_ERRORS {
            self.change(now.panel);
            return Err(format!(
                "O código mudou depois de {MOST_ERRORS} erros. Veja o novo no log do servidor."
            ));
        }
        if let Err(why) = write(&self.data, &Waiting { errors, ..now }) {
            self.ci.log().write(&why.to_string());
            return Err("O servidor não conseguiu conferir o código. Veja o log dele.".to_owned());
        }
        Err("O código não confere. Copie de novo do log do servidor.".to_owned())
    }

    fn done(&self) {
        over(&self.data);
        self.ci.log().write("o primeiro administrador foi criado pelo painel");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_eight_letters_nobody_takes_for_one_another_and_never_the_same() {
        let codes: std::collections::BTreeSet<String> = (0..200).map(|_| new_code()).collect();
        assert_eq!(codes.len(), 200);
        for code in &codes {
            assert_eq!((code.len(), code.as_bytes()[4]), (9, b'-'));
            assert!(plain(code).bytes().all(|one| ALPHABET.contains(&one)), "{code}");
        }
        assert_eq!(plain(" 7kqx m2pd "), plain("7KQX-M2PD"));
    }
}
