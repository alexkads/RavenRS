//! `lista-fixa-cockpit --serve`: a página, o retrato mais recente e as recusas, num servidor de
//! verdade numa porta livre.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "um teste que falha diz onde")]
#![cfg(not(target_arch = "wasm32"))]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};

use lista_fixa_cockpit::servidor::Servidor;

/// Uma pasta nova no diretório temporário, apagada no fim.
struct Pasta(PathBuf);

impl Pasta {
    fn nova(nome: &str) -> Self {
        let p = std::env::temp_dir().join(format!("cockpit-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for Pasta {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn retrato(sessao: &str, escrito: u64, encerrada: bool) -> String {
    format!(
        r#"{{"versao":1,"sessao":"{sessao}","pasta":"app","escrito":{escrito},"encerrada":{encerrada},
        "lista":{{"passos":[{{"titulo":"Ler","situacao":"agora","inicio":0}}],"comecou":0,"rodando":true,"concluida":false}},
        "saude":{{"contexto":40,"discoGB":80}},"trabalhos":[]}}"#
    )
}

fn subir(web: &Path, retratos: &Path) -> SocketAddr {
    let s = Servidor::abrir("127.0.0.1:0".parse().unwrap(), web.to_owned(), retratos.to_owned()).unwrap();
    let endereco = s.endereco().unwrap();
    std::thread::spawn(move || s.rodar());
    endereco
}

/// Faz um GET e devolve (status, cabeçalhos e corpo juntos).
fn get(endereco: SocketAddr, caminho: &str, host: &str) -> (u16, String) {
    let mut conexao = TcpStream::connect(endereco).unwrap();
    write!(conexao, "GET {caminho} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").unwrap();
    let mut resposta = String::new();
    conexao.read_to_string(&mut resposta).unwrap();
    let status = resposta.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    (status, resposta)
}

#[test]
fn entrega_o_retrato_mais_recente_e_a_pagina() {
    let web = Pasta::nova("web");
    let retratos = Pasta::nova("retratos");
    std::fs::write(web.0.join("index.html"), "<canvas id=\"raven-canvas\">").unwrap();
    std::fs::create_dir_all(web.0.join("pkg")).unwrap();
    std::fs::write(web.0.join("pkg/x_bg.wasm"), b"\0asm").unwrap();
    std::fs::write(retratos.0.join("velha.json"), retrato("velha", 1, false)).unwrap();
    std::fs::write(retratos.0.join("nova.json"), retrato("nova", 2, false)).unwrap();
    // Mais nova, mas encerrada: perde para a viva, como no app nativo.
    std::fs::write(retratos.0.join("fim.json"), retrato("fim", 3, true)).unwrap();
    let endereco = subir(&web.0, &retratos.0);
    let host = endereco.to_string();

    let (status, corpo) = get(endereco, "/sessao.json", &host);
    assert_eq!(status, 200, "{corpo}");
    assert!(corpo.contains("\"sessao\":\"nova\""), "{corpo}");
    assert!(corpo.to_lowercase().contains("cache-control: no-store"), "{corpo}");

    let (status, corpo) = get(endereco, "/", &format!("localhost:{}", endereco.port()));
    assert_eq!(status, 200);
    assert!(corpo.contains("raven-canvas"));
    let (status, corpo) = get(endereco, "/pkg/x_bg.wasm", &host);
    assert_eq!(status, 200);
    assert!(corpo.to_lowercase().contains("content-type: application/wasm"), "{corpo}");
    assert_eq!(get(endereco, "/pkg/../../segredo", &host).0, 404);
    assert_eq!(get(endereco, "/nao-existe.js", &host).0, 404);
}

#[test]
fn sem_retrato_responde_null() {
    let web = Pasta::nova("web-vazia");
    let retratos = Pasta::nova("sem-retratos");
    let endereco = subir(&web.0, &retratos.0);
    let (status, corpo) = get(endereco, "/sessao.json", &endereco.to_string());
    assert_eq!(status, 200);
    assert!(corpo.ends_with("null"), "{corpo}");
}

#[test]
fn recusa_quem_nao_e_o_proprio_computador() {
    let web = Pasta::nova("web-recusa");
    let retratos = Pasta::nova("retratos-recusa");
    std::fs::write(retratos.0.join("s.json"), retrato("s", 1, false)).unwrap();
    // Escutar fora do próprio computador não é aceito.
    let fora = Servidor::abrir("0.0.0.0:0".parse().unwrap(), web.0.clone(), retratos.0.clone());
    assert_eq!(fora.unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
    // Uma página de outro nome que aponte para 127.0.0.1 (DNS rebinding) não lê o retrato.
    let endereco = subir(&web.0, &retratos.0);
    let (status, corpo) = get(endereco, "/sessao.json", &format!("cockpit.example.com:{}", endereco.port()));
    assert_eq!(status, 403);
    assert!(!corpo.contains("\"sessao\""));
}
