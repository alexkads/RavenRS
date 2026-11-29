//! O cockpit ocupa a janela que tiver (#1180): sem coluna fixa no meio, uma coluna na janela
//! estreita e duas a partir de 720 de largura.
#![allow(clippy::panic, reason = "um teste que falha diz por quê")]
#![cfg(not(target_arch = "wasm32"))]

use ravenrs::core::Rect;
use ravenrs::prelude::{Size, Theme};

/// O setor em andamento da sessão de exemplo, pelo nome que o leitor de tela fala.
const SETOR: &str = "S4, Trocar money.rs e rateio (#858)";
/// A pista, pelo nome dela.
const PISTA: &str = "Pista da sessão";

/// Abre o Cockpit da sessão de exemplo numa janela deste tamanho e devolve onde ficaram o setor
/// em andamento e a pista.
fn medir(largura: f32, altura: f32) -> (Rect, Rect) {
    let e2e = ravenrs_e2e::E2e::new(lista_fixa_cockpit::app_demo_em(0), Theme::raven_dark())
        .viewport(Size::new(largura, altura), 1.0);
    let onde = |nome: &str| {
        e2e.tree()
            .nodes
            .iter()
            .find(|n| n.name.as_deref() == Some(nome))
            .map(|n| n.bounds)
            .unwrap_or_else(|| panic!("{nome} não está na tela de {largura}"))
    };
    (onde(SETOR), onde(PISTA))
}

#[test]
fn na_janela_de_400_fica_uma_coluna_com_a_pista_de_150_como_antes() {
    let (setor, pista) = medir(400.0, 880.0);
    assert!((pista.height() - 150.0).abs() < 1.0, "a pista tem {} de altura", pista.height());
    // A pista ocupa o card: a coluna de 368 menos a borda e o recuo do card.
    assert!(pista.width() > 340.0, "a pista tem {} de largura", pista.width());
    assert!(setor.y() > pista.y() + pista.height(), "os setores ficam embaixo da pista");
    assert!(setor.width() > 400.0 - 2.0 * 16.0 - 24.0, "o setor tem {} de largura", setor.width());
}

#[test]
fn na_janela_de_520_os_setores_ocupam_a_largura_e_nao_368() {
    let (setor, pista) = medir(520.0, 880.0);
    // A coluna fixa deixava 368 de conteúdo; agora é a janela menos as margens.
    assert!(setor.width() > 520.0 - 2.0 * 16.0 - 24.0, "o setor tem {} de largura", setor.width());
    assert!(pista.width() > 368.0, "a pista tem {} de largura", pista.width());
    assert!(setor.y() > pista.y(), "ainda é uma coluna só");
}

#[test]
fn na_janela_de_1000_os_setores_ficam_a_direita_da_pista() {
    let (setor, pista) = medir(1000.0, 800.0);
    assert!(
        setor.x() >= pista.x() + pista.width(),
        "o setor começa em {} e a pista acaba em {}",
        setor.x(),
        pista.x() + pista.width()
    );
    // Cada coluna tem metade da largura útil: a pista cresce com ela.
    assert!(pista.width() > 400.0, "a pista tem {} de largura", pista.width());
    assert!(pista.height() > 150.0, "a pista cresce com a coluna: {}", pista.height());
}

#[test]
fn no_zen_o_texto_fica_no_meio_da_janela_larga() {
    // O ZStack estica a poeira e o texto; o título continua centrado na janela.
    let e2e = ravenrs_e2e::E2e::new(lista_fixa_cockpit::app_demo_em(7), Theme::raven_dark())
        .viewport(Size::new(1000.0, 800.0), 1.0);
    let titulo = e2e
        .tree()
        .nodes
        .iter()
        .find(|n| n.name.as_deref() == Some("Trocar money.rs e rateio (#858)"))
        .map(|n| n.bounds)
        .unwrap_or_else(|| panic!("o passo atual não está no Zen"));
    let meio = titulo.x() + titulo.width() / 2.0;
    assert!((meio - 500.0).abs() < 40.0, "o título está centrado em {meio}");
    // E no meio da altura da poeira, não no topo.
    assert!(titulo.y() > 250.0, "o título está em y = {}", titulo.y());
}
