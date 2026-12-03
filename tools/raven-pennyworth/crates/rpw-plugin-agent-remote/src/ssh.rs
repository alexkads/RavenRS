//! The `ssh` of the plugin: the words that reach the other machine, quoted as its shell reads them,
//! and the file its key goes to.

use std::path::PathBuf;

use rpw_plugin_api::{CiError, Host, LaunchRequest};
use serde_json::Value;

/// `text` as a POSIX shell reads it as one word.
pub fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// `text` as `cmd.exe` and the programs of Windows read it as one word: in double quotes, with a
/// `"` inside doubled (#906). `%VARIAVEL%` is still expanded, as the default folder wants.
pub fn quoted_cmd(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// The shell of the other machine, as the template's `sistema` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    /// `sh`, `bash`, `zsh`: Linux and macOS. The default.
    Posix,
    /// `cmd.exe`, where the OpenSSH of Windows runs a command.
    Windows,
}

impl System {
    /// The system of `request`, refused when it names one there is not.
    pub fn of(request: &LaunchRequest) -> Result<Self, CiError> {
        Self::in_settings(&request.settings)
    }

    /// The system the settings of a template say, `posix` when they say none.
    pub(crate) fn in_settings(settings: &Value) -> Result<Self, CiError> {
        match settings["sistema"].as_str().filter(|text| !text.is_empty()) {
            None | Some("posix") => Ok(Self::Posix),
            Some("windows") => Ok(Self::Windows),
            Some(other) => {
                Err(CiError::settings("sistema", format!("{other} não existe; use posix ou windows")))
            }
        }
    }

    /// `word` quoted for this shell.
    pub fn quote(self, word: &str) -> String {
        match self {
            Self::Posix => quoted(word),
            Self::Windows => quoted_cmd(word),
        }
    }

    /// The agent's program unless the template says it.
    pub fn program(self) -> &'static str {
        match self {
            Self::Posix => "rpw-agent",
            Self::Windows => "rpw-agent.exe",
        }
    }

    /// The agent's folder unless the template says it.
    pub fn folder(self, name: &str) -> String {
        match self {
            Self::Posix => format!("rpw-agente/{name}"),
            Self::Windows => format!("%USERPROFILE%\\rpw-agente\\{name}"),
        }
    }
}

/// The arguments of `ssh` up to the command: its options, the port, the key in `key` when there is
/// one, and where the settings say the machine is.
pub(crate) fn destination(settings: &Value, key: Option<&str>) -> Result<Vec<String>, CiError> {
    let text = |name: &str| settings[name].as_str().filter(|text| !text.is_empty());
    let host = text("host").ok_or_else(|| CiError::settings("host", "o modelo diz a máquina"))?;
    let mut args: Vec<String> =
        ["-T", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=accept-new"].map(str::to_owned).to_vec();
    let port = match &settings["porta"] {
        Value::Number(number) => Some(number.to_string()),
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        _ => None,
    };
    if let Some(port) = port {
        args.extend(["-p".to_owned(), port]);
    }
    if let Some(key) = key {
        args.extend(["-i".to_owned(), key.to_owned()]);
    }
    let destination = match text("usuario") {
        Some(user) => format!("{user}@{host}"),
        None => host.to_owned(),
    };
    // One that starts with a hyphen would be an option of `ssh`, not a machine.
    if destination.starts_with('-') {
        return Err(CiError::settings("host", format!("{destination} não é uma máquina")));
    }
    args.extend([destination, "--".to_owned()]);
    Ok(args)
}

/// The key of the credential `name`, in a file only its owner reads.
pub(crate) fn key_file(host: &dyn Host, name: &str, agent: &str) -> Result<PathBuf, CiError> {
    let key = host.secret(name)?;
    let file = host.data_dir()?.join(format!("chave-{agent}"));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut out = options.open(&file).map_err(|e| CiError::failed(format!("{}: {e}", file.display())))?;
    let text = if key.ends_with('\n') { key } else { format!("{key}\n") };
    std::io::Write::write_all(&mut out, text.as_bytes()).map_err(|e| CiError::failed(e.to_string()))?;
    Ok(file)
}
