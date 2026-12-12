//! O corpo de qualquer layout rola na vertical, com a barra de layouts fixa no topo (#1190).
#![allow(clippy::panic, reason = "um teste que falha diz por quê")]
#![cfg(not(target_arch = "wasm32"))]

use lista_fixa_cockpit::foto::{self, Passo};
use lista_fixa_cockpit::{Fonte, app};
use ravenrs::core::{AccessNode, Event, Point};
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

#[test]
fn com_20_passos_em_400_por_600_o_corpo_rola_ate_o_ultimo_setor() {
    let mut e2e =
        ravenrs_e2e::E2e::new(app(Fonte::Fixa(sessao_longa())), Theme::raven_dark()).viewport(JANELA, 1.0);
    let ultimo = "S20, Passo 20";
    let barra_antes = no(&e2e, "Layout do painel").bounds;
    eprintln!("DBG ultimo bounds={:?} visible={:?}", no(&e2e, ultimo).bounds, no(&e2e, ultimo).visible);
    for n in e2e.tree().nodes.iter().filter(|n| format!("{:?}", n.role).contains("Scroll")) {
        eprintln!("DBG scroll {:?} {:?} {:?}", n.role, n.bounds, n.visible);
    }
    assert!(no(&e2e, ultimo).visible.height() < 1.0, "o último setor já começa à vista; não há o que rolar");
    // A roda do mouse sobre o corpo, para baixo, até o fim.
    e2e.ui_mut()
        .handle_event(&Event::Scroll { position: Point::new(200.0, 400.0), delta: Point::new(0.0, -5000.0) });
    let e2e = e2e.viewport(JANELA, 1.0);
    let setor = no(&e2e, ultimo);
    assert!(
        setor.visible.height() > 1.0,
        "depois de rolar, o último setor continua fora da vista: {:?}",
        setor.visible
    );
    assert!(
        setor.visible.y() + setor.visible.height() <= JANELA.height + 1.0,
        "o último setor passa do pé da janela"
    );
    // A barra de layouts não rola com o corpo.
    assert_eq!(no(&e2e, "Layout do painel").bounds, barra_antes, "a barra de layouts saiu do lugar");
}
