//! `lista-fixa-cockpit --serve [porta]`: entrega a página web do cockpit e o retrato mais recente
//! da sessão por HTTP, para o cockpit abrir no navegador embutido do Claude Desktop.
//!
//! Escuta só no próprio computador (`127.0.0.1`) e só atende pedidos cujo `Host` é o próprio
//! computador: uma página de fora que aponte um nome para 127.0.0.1 (DNS rebinding) não lê o retrato.

use std::io;
use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use crate::{ROTA_RETRATO, foto};

/// A porta de quando não se diz outra.
pub const PORTA: u16 = 4873;

#[derive(Debug)]
struct Pastas {
    /// A pasta `web/` do exemplo, com o `index.html` e o `pkg/` do `cargo xtask web`.
    web: PathBuf,
    /// A pasta onde o mod lista-fixa grava os retratos.
    retratos: PathBuf,
    /// A porta em que se escuta, para conferir o `Host`.
    porta: u16,
}

/// O servidor, já ligado ao endereço.
#[derive(Debug)]
pub struct Servidor {
    ouvinte: std::net::TcpListener,
    pastas: Arc<Pastas>,
}

impl Servidor {
    /// Liga o servidor a `endereco`, que tem de ser do próprio computador (`127.0.0.1` ou `::1`).
    /// A porta 0 escolhe uma livre.
    pub fn abrir(endereco: SocketAddr, web: PathBuf, retratos: PathBuf) -> io::Result<Self> {
        if !endereco.ip().is_loopback() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("o cockpit só escuta no próprio computador, não em {endereco}"),
            ));
        }
        let ouvinte = std::net::TcpListener::bind(endereco)?;
        ouvinte.set_nonblocking(true)?;
        let porta = ouvinte.local_addr()?.port();
        Ok(Self { ouvinte, pastas: Arc::new(Pastas { web, retratos, porta }) })
    }

    /// O endereço em que escuta.
    pub fn endereco(&self) -> io::Result<SocketAddr> {
        self.ouvinte.local_addr()
    }

    /// Atende até o processo acabar.
    pub fn rodar(self) -> io::Result<()> {
        let pastas = self.pastas.clone();
        let rotas = Router::new()
            .route(ROTA_RETRATO, get(retrato))
            .fallback(arquivo)
            .layer(middleware::from_fn_with_state(pastas.clone(), so_local))
            .with_state(pastas);
        let execucao = tokio::runtime::Builder::new_current_thread().enable_io().build()?;
        execucao.block_on(async move {
            let ouvinte = tokio::net::TcpListener::from_std(self.ouvinte)?;
            axum::serve(ouvinte, rotas).await
        })
    }
}

/// Recusa o pedido cujo `Host` não é o próprio computador.
async fn so_local(State(pastas): State<Arc<Pastas>>, pedido: Request, seguir: Next) -> Response {
    let host = pedido.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or_default();
    if host_local(host, pastas.porta) {
        seguir.run(pedido).await
    } else {
        (StatusCode::FORBIDDEN, "o cockpit só atende o próprio computador").into_response()
    }
}

/// `127.0.0.1:porta`, `localhost:porta` ou `[::1]:porta`.
fn host_local(host: &str, porta: u16) -> bool {
    ["127.0.0.1", "localhost", "[::1]"].iter().any(|nome| host == format!("{nome}:{porta}"))
}

fn sem_cache(mut resposta: Response) -> Response {
    resposta.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resposta
}

async fn retrato(State(pastas): State<Arc<Pastas>>) -> Response {
    let corpo = foto::mais_recente(&pastas.retratos)
        .and_then(|f| serde_json::to_string(&f).ok())
        .unwrap_or_else(|| "null".to_owned());
    sem_cache(([(header::CONTENT_TYPE, "application/json; charset=utf-8")], corpo).into_response())
}

/// O caminho dentro de `web/`, sem `..` nem raiz: o que sai da pasta não existe.
fn dentro(web: &Path, caminho: &str) -> Option<PathBuf> {
    let relativo = Path::new(caminho.trim_start_matches('/'));
    if relativo.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    let alvo = web.join(relativo);
    Some(if caminho.ends_with('/') || relativo.as_os_str().is_empty() {
        alvo.join("index.html")
    } else {
        alvo
    })
}

fn tipo(caminho: &Path) -> &'static str {
    match caminho.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        // `WebAssembly.instantiateStreaming` só aceita este tipo.
        Some("wasm") => "application/wasm",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    }
}

async fn arquivo(State(pastas): State<Arc<Pastas>>, pedido: Request) -> Response {
    let Some(alvo) = dentro(&pastas.web, pedido.uri().path()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match std::fs::read(&alvo) {
        // Sem cache: um `cargo xtask web` novo aparece no próximo recarregar.
        Ok(bytes) => sem_cache(([(header::CONTENT_TYPE, tipo(&alvo))], bytes).into_response()),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o_caminho_nao_sai_da_pasta_web() {
        let web = Path::new("/w");
        assert_eq!(dentro(web, "/"), Some(PathBuf::from("/w/index.html")));
        assert_eq!(dentro(web, "/pkg/a.js"), Some(PathBuf::from("/w/pkg/a.js")));
        assert_eq!(dentro(web, "/../Cargo.toml"), None);
        assert_eq!(dentro(web, "/pkg/../../x"), None);
    }

    #[test]
    fn so_o_proprio_computador_e_host() {
        assert!(host_local("127.0.0.1:4873", 4873));
        assert!(host_local("localhost:4873", 4873));
        assert!(!host_local("127.0.0.1:80", 4873));
        assert!(!host_local("cockpit.example.com:4873", 4873));
        assert!(!host_local("", 4873));
    }
}
