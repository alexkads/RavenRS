//! The client of the HTTP API of a server of Raven Pennyworth that the remote commands ([`crate::remote`])
//! and the MCP server ([`crate::mcp`]) speak through: where the server is, the key, and what a
//! failure of HTTP means as a [`Refused`].
//!
//! The server is `--servidor`, else `RPW_SERVIDOR`, else the one of the service installed on this
//! computer ([`crate::app::local_server`]): the MCP of the plugin `raven-pennyworth` says no
//! address, and the service of the Mac listens on 8090, not on the default (#1370).

use std::time::Duration;

use serde_json::Value;

use crate::saida::{Exit, Refused};

/// How long `explicar` waits for the local AI, asking again: the 5 minutes the plugin `explain`
/// gives its model, and some room.
pub(crate) const EXPLAIN_WAIT: Duration = Duration::from_secs(6 * 60);

/// Where the server is when nothing says, not even an installed service.
pub const DEFAULT_SERVER: &str = "http://127.0.0.1:8080";

/// A server of Raven Pennyworth, and how to reach it.
pub(crate) struct Server {
    pub(crate) base: String,
    token: Option<String>,
    agent: ureq::Agent,
    /// Another server that this one reads (`remote_servers`), whose readings go through this one
    /// (#1370); only reading.
    via: Option<String>,
}

/// `text` as a value of a query: what is not a letter, a digit or `-._~` goes as `%XX`.
pub(crate) fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

impl Server {
    pub(crate) fn new(server: Option<String>) -> Self {
        let base = server
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(crate::app::local_server)
            .trim_end_matches('/')
            .to_owned();
        // The key: RPW_TOKEN, else the one `ia instalar` saved (#941).
        let token = rpw_plugin_api::legado::var("RPW_TOKEN")
            .ok()
            .filter(|t| !t.trim().is_empty())
            .or_else(crate::chave::saved_key);
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(60)))
            .build()
            .new_agent();
        Self { base, token, agent, via: None }
    }

    /// The same server, reading the other server `name` through it (#1370): `GET` goes to
    /// `/api/ci/remote`, and what would act is refused here.
    pub(crate) fn through(mut self, name: Option<String>) -> Self {
        self.via = name.filter(|name| !name.trim().is_empty());
        self
    }

    /// Refuses acting on another server: through this one it is only read.
    fn only_reading(&self) -> Result<(), Refused> {
        match &self.via {
            Some(name) => Err(Refused::with(
                Exit::Refused,
                format!("o servidor {name} só se lê por aqui; para agir nele, fale com ele mesmo"),
            )),
            None => Ok(()),
        }
    }

    /// `GET` of `path` with `query`: the status, the type and the bytes of the answer.
    pub(crate) fn fetch(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<(u16, String, Vec<u8>), Refused> {
        if let Some(server) = &self.via {
            let mut through = vec![("server", server.clone()), ("path", path.to_owned())];
            through.extend(query.iter().filter(|(name, _)| !matches!(*name, "server" | "path")).cloned());
            let direct = self.clone_reaching();
            return direct.fetch(rpw_core::fleet::REMOTE_PATH, &through);
        }
        let mut url = format!("{}{path}", self.base);
        for (i, (name, value)) in query.iter().enumerate() {
            url.push(if i == 0 { '?' } else { '&' });
            url.push_str(&format!("{name}={}", encode(value)));
        }
        let mut request = self.agent.get(&url);
        if let Some(token) = &self.token {
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        let answer = request.call().map_err(|e| self.unreachable(&e))?;
        self.read(answer)
    }

    fn unreachable(&self, e: &ureq::Error) -> Refused {
        Refused::with(
            Exit::Unreachable,
            format!(
                "o servidor em {} não respondeu ({e}); ele está de pé? (rpw servir, ou --servidor URL)",
                self.base
            ),
        )
    }

    fn read(&self, mut answer: ureq::http::Response<ureq::Body>) -> Result<(u16, String, Vec<u8>), Refused> {
        let status = answer.status().as_u16();
        let kind = answer
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let bytes = answer
            .body_mut()
            .with_config()
            .limit(u64::MAX)
            .read_to_vec()
            .map_err(|e| Refused::new(format!("a resposta de {}: {e}", self.base)))?;
        if status == 401 {
            let why = if self.token.is_some() {
                "o servidor não aceitou o RPW_TOKEN; confira a chave"
            } else {
                "o servidor pede login: ponha uma chave em RPW_TOKEN (crie com POST /api/auth/keys)"
            };
            return Err(Refused::with(Exit::Denied, why.to_owned()));
        }
        if !(200..300).contains(&status) {
            let said = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
            let message = said
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| String::from_utf8_lossy(&bytes).chars().take(200).collect());
            let exit = if status == 403 { Exit::Denied } else { Exit::Refused };
            let mut refused = Refused::with(exit, format!("o servidor respondeu {status}: {message}"));
            refused.errors = said.get("errors").cloned().unwrap_or_default();
            return Err(refused);
        }
        Ok((status, kind, bytes))
    }

    pub(crate) fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value, Refused> {
        let (_, _, bytes) = self.fetch(path, query)?;
        serde_json::from_slice(&bytes)
            .map_err(|e| Refused::new(format!("a resposta de {path} não é JSON: {e}")))
    }

    /// The same server and key, with no other server to read through.
    fn clone_reaching(&self) -> Self {
        Self { base: self.base.clone(), token: self.token.clone(), agent: self.agent.clone(), via: None }
    }

    pub(crate) fn post(&self, path: &str, body: &Value) -> Result<Value, Refused> {
        self.only_reading()?;
        let mut request =
            self.agent.post(&format!("{}{path}", self.base)).header("Content-Type", "application/json");
        if let Some(token) = &self.token {
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        let answer = request.send(body.to_string()).map_err(|e| self.unreachable(&e))?;
        let (_, _, bytes) = self.read(answer)?;
        serde_json::from_slice(&bytes)
            .map_err(|e| Refused::new(format!("a resposta de {path} não é JSON: {e}")))
    }

    pub(crate) fn delete(&self, path: &str, query: &[(&str, String)]) -> Result<Value, Refused> {
        self.only_reading()?;
        let mut url = format!("{}{path}", self.base);
        for (i, (name, value)) in query.iter().enumerate() {
            url.push(if i == 0 { '?' } else { '&' });
            url.push_str(&format!("{name}={}", encode(value)));
        }
        let mut request = self.agent.delete(&url);
        if let Some(token) = &self.token {
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        let answer = request.call().map_err(|e| self.unreachable(&e))?;
        let (_, _, bytes) = self.read(answer)?;
        serde_json::from_slice(&bytes)
            .map_err(|e| Refused::new(format!("a resposta de {path} não é JSON: {e}")))
    }

    /// The build `number` of `job`, with its stages and attachments.
    pub(crate) fn build(&self, job: &str, number: u64) -> Result<Value, Refused> {
        self.get("/api/ci/build", &[("job", job.to_owned()), ("number", number.to_string())])
    }

    /// The lines of the log of the build after `after`.
    pub(crate) fn log(&self, job: &str, number: u64, after: u64) -> Result<Vec<Value>, Refused> {
        let lines = self.get(
            "/api/ci/log",
            &[("job", job.to_owned()), ("number", number.to_string()), ("after", after.to_string())],
        )?;
        Ok(lines.as_array().cloned().unwrap_or_default())
    }
}
