//! O corpo de qualquer layout rola na vertical, com a barra de layouts fixa no topo (#1190).
#![allow(clippy::panic, reason = "um teste que falha diz por quê")]
#![cfg(not(target_arch = "wasm32"))]

use lista_fixa_cockpit::foto::{self, Passo};
use lista_fixa_cockpit::{Fonte, app};
use ravenrs::core::{AccessNode, Event, Key, Point};
use ravenrs::prelude::{Size, Theme};

const JANELA: Size = Size::new(400.0, 600.0);

/// Uma sessão de 20 passos: 3 feitos, o quarto em andamento e o resto por fazer.
fn sessao_longa() -> foto::Foto {
    let mut f = foto::demo(0.0);
    let m = 60_000.0;
    f.lista.comecou = -40.0 * m;
    f.lista.passos = (1..=20)
        .map(|i| {
            let (situacao, inicio, fim) = match i {
                1..=3 => (
                    "feito",
                    Some(-40.0 * m + f64::from(i) * 8.0 * m),
                    Some(-40.0 * m + f64::from(i + 1) * 8.0 * m),
                ),
                4 => ("agora", Some(-8.0 * m), None),
                _ => ("pendente", None, None),
            };
            Passo { titulo: format!("Passo {i}"), situacao: situacao.to_owned(), inicio, fim }
        })
        .collect();
    f
}

fn no(e2e: &ravenrs_e2e::E2e, nome: &str) -> AccessNode {
    e2e.tree()
        .nodes
        .iter()
        .find(|n| n.name.as_deref() == Some(nome))
        .cloned()
        .unwrap_or_else(|| panic!("{nome} não está na árvore"))
}

/// A roda do mouse sobre o corpo, para baixo, até o fim.
fn rolar(e2e: ravenrs_e2e::E2e) -> ravenrs_e2e::E2e {
    let mut e2e = e2e;
    e2e.ui_mut()
        .handle_event(&Event::Scroll { position: Point::new(200.0, 400.0), delta: Point::new(0.0, -5000.0) });
    e2e.viewport(JANELA, 1.0)
}

#[test]
fn com_20_passos_em_400_por_600_o_corpo_rola_ate_o_ultimo_setor() {
    let e2e =
        ravenrs_e2e::E2e::new(app(Fonte::Fixa(sessao_longa())), Theme::raven_dark()).viewport(JANELA, 1.0);
    let ultimo = "S20, Passo 20";
    let barra_antes = no(&e2e, "Layout do painel").bounds;
    assert!(no(&e2e, ultimo).visible.height() < 1.0, "o último setor já começa à vista; não há o que rolar");
    let e2e = rolar(e2e);
    // O fim do corpo é a telemetria e o rádio, com os últimos setores logo acima deles.
    let radio = no(&e2e, "RÁDIO DO BOX").visible;
    assert!(radio.height() > 1.0 && radio.max_y() <= JANELA.height, "o rádio fica fora da vista: {radio:?}");
    // A barra de layouts não rola com o corpo.
    assert_eq!(no(&e2e, "Layout do painel").bounds, barra_antes, "a barra de layouts saiu do lugar");
    // Um pouco para cima, o último setor inteiro.
    let mut e2e = e2e;
    let falta = 200.0 - no(&e2e, ultimo).bounds.y();
    e2e.ui_mut()
        .handle_event(&Event::Scroll { position: Point::new(200.0, 400.0), delta: Point::new(0.0, falta) });
    let setor = no(&e2e.viewport(JANELA, 1.0), ultimo);
    assert!((setor.visible.height() - setor.bounds.height()).abs() < 0.5, "o setor fica cortado: {setor:?}");
}

#[test]
fn a_roda_sobre_a_pista_tambem_rola_o_corpo() {
    let mut e2e =
        ravenrs_e2e::E2e::new(app(Fonte::Fixa(sessao_longa())), Theme::raven_dark()).viewport(JANELA, 1.0);
    let pista = no(&e2e, "Pista da sessão").bounds;
    e2e.ui_mut().handle_event(&Event::Scroll { position: pista.center(), delta: Point::new(0.0, -30.0) });
    let depois = no(&e2e.viewport(JANELA, 1.0), "Pista da sessão").bounds;
    assert!((pista.y() - depois.y() - 30.0).abs() < 0.5, "a pista prendeu a roda: {pista:?} {depois:?}");
}

#[test]
fn em_todo_layout_o_que_passa_da_janela_aparece_ao_rolar() {
    for layout in 0..8 {
        let janela = Size::new(400.0, 360.0);
        let mut e2e = ravenrs_e2e::E2e::new(lista_fixa_cockpit::app_demo_em(layout), Theme::raven_dark())
            .viewport(janela, 1.0);
        let fim = |e2e: &ravenrs_e2e::E2e| {
            e2e.tree().nodes.iter().map(|n| n.bounds.max_y()).fold(0.0_f32, f32::max)
        };
        assert!(fim(&e2e) > janela.height, "o layout {layout} cabe inteiro; não há o que rolar");
        e2e.ui_mut().handle_event(&Event::Scroll {
            position: Point::new(200.0, 300.0),
            delta: Point::new(0.0, -5000.0),
        });
        let e2e = e2e.viewport(janela, 1.0);
        assert!(fim(&e2e) <= janela.height + 1.0, "o layout {layout} não rola até o fim: {}", fim(&e2e));
    }
}

#[test]
fn na_janela_alta_a_linha_de_saude_continua_no_pe() {
    let e2e = ravenrs_e2e::E2e::new(lista_fixa_cockpit::app_demo_em(1), Theme::raven_dark())
        .viewport(Size::new(400.0, 880.0), 1.0);
    let saude = e2e
        .tree()
        .nodes
        .iter()
        .find(|n| n.name.as_deref().is_some_and(|nome| nome.starts_with("Contexto 49%")))
        .map(|n| n.bounds)
        .unwrap_or_else(|| panic!("a linha de saúde não está na tela"));
    assert!(saude.max_y() > 840.0 && saude.max_y() <= 880.0, "a linha de saúde está em {saude:?}");
}

/// Deixa o relógio andar, até 10 s de verdade, enquanto `pronto` não vale: a thread que vigia a
/// pasta a lê a cada 400 ms.
fn esperar(
    mut e2e: ravenrs_e2e::E2e,
    o_que: &str,
    pronto: impl Fn(&ravenrs_e2e::E2e) -> bool,
) -> ravenrs_e2e::E2e {
    for volta in 0..200 {
        e2e.ui_mut().set_time(f64::from(volta));
        e2e = e2e.viewport(JANELA, 1.0);
        if pronto(&e2e) {
            return e2e;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("{o_que} não aconteceu em 10 s")
}

#[test]
fn o_retrato_novo_mantem_a_rolagem_e_trocar_de_sessao_ou_de_layout_volta_ao_topo() {
    let raiz = std::env::temp_dir().join(format!("cockpit-rolagem-{}", std::process::id()));
    let pasta = raiz.join("cockpit");
    let gravar = |nome: &str, texto: String| {
        std::fs::create_dir_all(&pasta)
            .and_then(|()| std::fs::write(pasta.join(nome), texto))
            .unwrap_or_else(|e| panic!("gravar {nome}: {e}"));
    };
    let retrato = |sessao: &str, primeiro: &str| {
        let mut f = sessao_longa();
        f.sessao = sessao.to_owned();
        if let Some(passo) = f.lista.passos.first_mut() {
            passo.titulo = primeiro.to_owned();
        }
        serde_json::to_string(&f).unwrap_or_else(|e| panic!("{e}"))
    };
    let tem = |nome: &'static str| {
        move |e: &ravenrs_e2e::E2e| e.tree().nodes.iter().any(|n| n.name.as_deref() == Some(nome))
    };
    let topo = |e: &ravenrs_e2e::E2e| no(e, "Pista da sessão").bounds.y();

    gravar("a.json", retrato("a", "Antes"));
    gravar("atual.json", r#"{"versao":1,"sessao":"a"}"#.to_owned());
    let e2e = ravenrs_e2e::E2e::new(app(Fonte::Pasta(pasta.clone())), Theme::raven_dark());
    let e2e = esperar(e2e, "a sessão A", tem("S1, Antes"));
    let no_topo = topo(&e2e);
    let e2e = rolar(e2e);
    let rolado = topo(&e2e);
    assert!(rolado < no_topo - 100.0, "o corpo rolou de {no_topo} para {rolado}");

    // O mesmo id com outro conteúdo: a posição fica.
    gravar("a.json", retrato("a", "Depois"));
    let e2e = esperar(e2e, "o retrato novo", tem("S1, Depois"));
    assert!((topo(&e2e) - rolado).abs() < 0.5, "o retrato novo mexeu na rolagem: {}", topo(&e2e));

    // Outra sessão: volta ao topo.
    gravar("b.json", retrato("b", "Outra"));
    gravar("atual.json", r#"{"versao":1,"sessao":"b"}"#.to_owned());
    let e2e = esperar(e2e, "a sessão B", tem("S1, Outra"));
    assert!((topo(&e2e) - no_topo).abs() < 0.5, "a sessão nova abriu rolada: {}", topo(&e2e));

    // Ir a outro layout e voltar: também no topo.
    let mut e2e = rolar(e2e);
    assert!(topo(&e2e) < no_topo - 100.0);
    e2e.press(Key::Character("2".to_owned()));
    let atividades = no(&e2e, "Atividades").visible;
    assert!(atividades.height() > 1.0, "a Linha do tempo abriu rolada");
    e2e.press(Key::Character("1".to_owned()));
    // A escolha ficou ao lado da pasta do teste, e não na de quem roda o teste.
    assert!(raiz.join("cockpit-layout").exists());
    drop(e2e);
    let _ = std::fs::remove_dir_all(&raiz);
}
