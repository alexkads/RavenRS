//! The page "Máquinas" the plugin puts in the panel (#1217), clicked as a person does: pausing by the
//! dialog, the card that says until when, the pauses that repeat, and what who does not administer sees.
#![allow(clippy::expect_used, clippy::panic, reason = "tests fail loudly")]
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;

use ravenrs::prelude::{Size, Theme};
use ravenrs_e2e::E2e;
use rpw_core::Ci;
use rpw_core::agents::MachineState;
use rpw_painel::e2e::{PASSWORD, client_of, folder, server};
use rpw_painel::{Pagina, Painel};
use rpw_plugin_fleet::FleetPlugin;

/// The core of the tests with the plugin on.
fn fleet(dir: &std::path::Path) -> Arc<Ci> {
    let (ci, _) = server(dir).expect("the server of the tests");
    ci.add_plugin(Arc::new(FleetPlugin::new()));
    ci.apply_plugins().expect("on");
    ci
}

fn opened(ci: &Arc<Ci>, dir: &std::path::Path, who: &str) -> E2e {
    let client = client_of(ci, dir).expect("a client");
    let painel = Painel::new(client, false).abrir(Pagina::Plugin("machines".to_owned()));
    let mut session =
        E2e::new(rpw_painel::app_of(painel), Theme::raven_dark()).viewport(Size::new(1440.0, 1000.0), 1.0);
    play(
        &mut session,
        &format!(
            "fill #door:user = {who} | O usuário\nfill #door:password = {PASSWORD} | A senha\nclick Entrar | Entrar\n\
             wait oficina-1 | O cartão da máquina\n"
        ),
    );
    session
}

fn play(session: &mut E2e, steps: &str) {
    let text = format!("scenario: máquinas\nopen Raven Pennyworth | O painel\n{steps}");
    let scenario = ravenrs_e2e_wire::Scenario::parse(&text).expect("a scenario");
    scenario.play(session).unwrap_or_else(|why| panic!("{why}\n{}", session.snapshot()));
}

#[test]
fn a_machine_is_paused_by_the_dialog_and_put_back() {
    let dir = folder("maquinas-pausar");
    let ci = fleet(&dir);
    let mut session = opened(&ci, &dir, "ana");
    play(
        &mut session,
        "click Ações de oficina-1 | O que se faz com ela\n\
         click Pausar… | Abrir o diálogo\n\
         click Até um horário | Até que horas\n\
         fill 15:30 = 23:59 | A hora em que ela volta\n\
         fill #campo:Motivo = atualizando o sistema | Por quê\n\
         click Pausar até 23:59 | O botão diz até quando\n\
         wait Pausada | O cartão diz que está pausada\n",
    );
    let pause = ci.machine_pause("oficina-1").expect("paused");
    assert_eq!((pause.state, pause.by.as_str()), (MachineState::Paused, "ana"));
    assert_eq!(pause.reason.as_deref(), Some("atualizando o sistema"));
    assert!(pause.words(0).contains("23:59"), "{}", pause.words(0));
    play(
        &mut session,
        "click Retomar agora | Retomar pelo aviso do cartão\nwait À toa · 1 livre | Volta a receber\n",
    );
    assert!(ci.machine_pause("oficina-1").is_none());

    // At once, with a way back. The page opened again, as the note of the resume also has one.
    drop(session);
    let mut session = opened(&ci, &dir, "ana");
    play(
        &mut session,
        "click Ações de oficina-1 | O que se faz com ela\n\
         click Pausar 30 min | Sem perguntar nada\n\
         wait Pausada | O cartão diz que está pausada\n\
         click Desfazer | Voltar atrás pela nota\n\
         wait À toa · 1 livre | Volta a receber\n",
    );
    // Switched off has no hour to come back, so it asks first.
    play(
        &mut session,
        "click Ações de oficina-1 | O que se faz com ela\n\
         click Desligar… | Abrir a pergunta\n\
         wait Ela deixa de receber builds até alguém ligar de novo. O computador continua ligado. | Diz o que acontece\n\
         click Desligar | Desligar\n\
         wait Só volta quando alguém ligar | O cartão diz que não volta sozinha\n",
    );
    assert_eq!(ci.machine_pause("oficina-1").expect("off").state, MachineState::Off);
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_pause_that_repeats_is_marked_and_switched_off() {
    let dir = folder("maquinas-marcadas");
    let ci = fleet(&dir);
    let mut session = opened(&ci, &dir, "ana");
    play(
        &mut session,
        "click Pausas marcadas | Abrir as pausas\n\
         wait Nenhuma pausa marcada ainda. | Nenhuma ainda\n\
         select Máquina da pausa = oficina-1 | A máquina\n\
         fill #campo:Motivo = bateria noturna | Por quê\n\
         click Marcar | Marcar toda noite, das 23h às 7h\n\
         wait oficina-1 · todo dia, das 23:00 às 07:00 | Ela aparece na lista\n\
         click Ligar a pausa de oficina-1: todo dia, das 23:00 às 07:00 | Desligar sem apagar\n",
    );
    let kept = ci.registry().info("fleet").expect("the plugin").settings["schedule"].clone();
    assert_eq!(kept, "# oficina-1 23:00-07:00 bateria noturna");
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn who_only_reads_sees_the_machines_and_no_action() {
    let dir = folder("maquinas-leitor");
    let ci = fleet(&dir);
    let session = opened(&ci, &dir, "caio");
    let seen = session.snapshot();
    assert!(seen.contains("oficina-1") && seen.contains("À toa"), "{seen}");
    for action in ["Ações de", "Adicionar máquina", "Pausas marcadas"] {
        assert!(!seen.contains(action), "{action}: {seen}");
    }
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn adding_with_a_token_gives_the_command_that_installs_the_service() {
    let dir = folder("maquinas-adicionar");
    let ci = fleet(&dir);
    let mut session = opened(&ci, &dir, "ana");
    play(
        &mut session,
        "click Adicionar máquina | Abrir o diálogo\n\
         click Com um token | Por um comando nela\n\
         fill #campo:Nome = estudio | O nome\n\
         click Fazer o token | Fazer o token\n\
         wait Esperando estudio aparecer… | Ela é esperada\n",
    );
    let seen = session.snapshot();
    assert!(seen.contains("rpw-agent servico instalar") && seen.contains("--nome estudio"), "{seen}");
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}
