//! The update of the server on the panel (#1168), clicked as a person does: the line on the status bar, the
//! news, the card that follows it, the restart and the server that comes back as the new version.
#![allow(clippy::expect_used, clippy::panic, reason = "tests fail loudly")]
#![cfg(not(target_arch = "wasm32"))]

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ravenrs::prelude::{Size, Theme};
use ravenrs_app_remote::{RemoteClient, RemoteRequest, RemoteResponse, Transport};
use ravenrs_e2e::E2e;
use rpw_core::Ci;
use rpw_core::update::{InstalledBy, Release, UpdateStatus, UpgradeFailure, Upgrader};
use rpw_painel::Painel;
use rpw_painel::e2e::{PASSWORD, folder, server, transport_of};

const HOUR: Duration = Duration::from_secs(3600);

/// Who updates the server of the tests, and installs nothing.
struct Casa {
    by: InstalledBy,
    fails: AtomicBool,
}

fn release(version: &str, title: &str) -> Release {
    Release {
        version: version.to_owned(),
        title: title.to_owned(),
        news: vec![format!("O que a {version} trouxe")],
        issues: vec![1168],
        date: Some("2026-12-04".to_owned()),
        ..Release::default()
    }
}

impl Upgrader for Casa {
    fn version(&self) -> String {
        "0.1.0".to_owned()
    }
    fn installed_by(&self) -> InstalledBy {
        self.by.clone()
    }
    fn look(&self) -> Result<Option<Release>, String> {
        Ok(Some(release("0.2.0", "Cada build vai para onde termina antes")))
    }
    fn history(&self) -> Vec<Release> {
        vec![release("0.2.0", "Cada build vai para onde termina antes"), release("0.1.0", "A primeira")]
    }
    fn install(
        &self,
        _: &Release,
        on_stage: &dyn Fn(String),
        _: &dyn Fn() -> bool,
    ) -> Result<(), UpgradeFailure> {
        on_stage("compilando".to_owned());
        if self.fails.load(Ordering::SeqCst) {
            let log = Some("error: linker `cc` not found".to_owned());
            return Err(UpgradeFailure { why: "a compilação falhou".to_owned(), log });
        }
        Ok(())
    }
    fn restarts(&self) -> bool {
        true
    }
    fn restart(&self) {}
}

/// The transport of the tests, where the server may have come back as the new version.
#[derive(Clone)]
struct Back<T> {
    inner: T,
    back: Rc<Cell<bool>>,
}

impl<T: Transport> Transport for Back<T> {
    fn send(&self, request: RemoteRequest, done: Box<dyn FnOnce(Result<RemoteResponse, String>)>) {
        if self.back.get() && request.url.ends_with("/api/ci/update") {
            let body = serde_json::json!({ "status": "up_to_date", "version": "0.2.0", "message": "" });
            return done(Ok(RemoteResponse::new(200, body.to_string())));
        }
        if self.back.get() && request.url.ends_with("/api/ci/server") {
            // Restarted from outside the panel: the server answers as the new version.
            return self.inner.send(
                request,
                Box::new(move |answer| {
                    done(answer.map(|mut response| {
                        if let Ok(mut body) = serde_json::from_str::<serde_json::Value>(&response.body) {
                            body["version"] = serde_json::json!("0.2.0");
                            response.body = body.to_string();
                        }
                        response
                    }));
                }),
            );
        }
        self.inner.send(request, done);
    }
}

struct Seen {
    ci: Arc<Ci>,
    casa: Arc<Casa>,
    back: Rc<Cell<bool>>,
    session: E2e,
}

/// The panel with `who` signed in, over a server for which there is the version 0.2.0.
fn opened(dir: &std::path::Path, by: InstalledBy, who: &str) -> Seen {
    let (ci, _) = server(dir).expect("the server of the tests");
    let casa = Arc::new(Casa { by, fails: AtomicBool::new(false) });
    ci.start_updates(casa.clone());
    ci.look_for_update();
    let back = Rc::new(Cell::new(false));
    let transport = Back { inner: transport_of(&ci, dir).expect("a transport"), back: back.clone() };
    let painel = Painel::new(RemoteClient::new("http://rpw.e2e", transport), false);
    let mut session =
        E2e::new(rpw_painel::app_of(painel), Theme::raven_dark()).viewport(Size::new(1440.0, 1000.0), 1.0);
    play(
        &mut session,
        &format!(
            "fill #door:user = {who} | O usuário\nfill #door:password = {PASSWORD} | A senha\nclick Entrar | Entrar\n\
             wait #item:Fila e agentes | O painel abre\n"
        ),
    );
    Seen { ci, casa, back, session }
}

fn play(session: &mut E2e, steps: &str) {
    let text = format!("scenario: atualização\nopen Raven Pennyworth | O painel\n{steps}");
    let scenario = ravenrs_e2e_wire::Scenario::parse(&text).expect("a scenario");
    scenario.play(session).unwrap_or_else(|why| panic!("{why}\n{}", session.snapshot()));
}

#[test]
fn an_administrator_updates_the_server_and_sees_it_come_back() {
    let dir = folder("atualiza");
    let mut seen = opened(&dir, InstalledBy::Installer, "ana");
    play(
        &mut seen.session,
        "wait Versão 0.2.0 disponível | A barra de estado avisa\n\
         click Novidades | Ver o que mudou\n\
         wait Cada build vai para onde termina antes | O que a versão nova traz\n\
         click Atualizar para 0.2.0 | Pedir a atualização\n\
         wait Baixar o código | O cartão mostra cada etapa\n",
    );
    assert_eq!(seen.ci.update_view().status, UpdateStatus::Queued);
    // The server does its part, with a build of an agent in the middle.
    seen.ci.work_once("executor-1").expect("runs");
    seen.ci.tend_update(HOUR).expect("tended");
    play(
        &mut seen.session,
        "click #item:Jobs | Sair da página\nclick #item:Fila e agentes | E voltar a ela\n\
         wait Pedido por ana. Reinicia sozinho quando os builds terminarem. Nenhum build novo começa até lá. | O cartão acompanha\n\
         click Adiar | Deixar para depois\n\
         click Daqui a 2 horas | Em duas horas\n",
    );
    let view = seen.ci.update_view();
    assert!(view.restart_ms.is_some() && !seen.ci.draining(), "{view:?}");
    play(
        &mut seen.session,
        "click Reiniciar agora… | Mudou de ideia\n\
         wait Nada roda agora. A fila fica guardada. | Diz o que acontece com o que roda\n\
         click Reiniciar agora | Reiniciar\n\
         wait O servidor está reiniciando | A tela fica, e avisa\n",
    );
    assert_eq!(seen.ci.update_view().status, UpdateStatus::Restarting);
    seen.back.set(true);
    play(&mut seen.session, "wait Atualizado para 0.2.0 | Ele volta na versão nova\n");
    assert!(!seen.session.snapshot().contains("O servidor está reiniciando"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_update_that_failed_says_the_server_goes_on_as_it_was() {
    let dir = folder("atualiza-falha");
    let mut seen = opened(&dir, InstalledBy::Installer, "ana");
    seen.casa.fails.store(true, Ordering::SeqCst);
    seen.ci.request_update("ana").expect("asked");
    seen.ci.work_once("executor-1").expect("runs");
    play(
        &mut seen.session,
        "click #item:Fila e agentes | Ir à fila\n\
         wait A atualização para 0.2.0 falhou | O cartão diz que falhou\n\
         wait error: linker `cc` not found | Com o fim do log\n\
         wait O servidor continua na 0.1.0 e a fila seguiu andando. Nada foi trocado. | E que nada mudou\n\
         click Tentar de novo | Pedir outra vez\n\
         wait Pedido por ana. Os builds continuam normalmente enquanto compila. | Vai para a fila de novo\n",
    );
    assert_eq!(seen.ci.update_view().status, UpdateStatus::Queued);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn not_now_silences_it_and_who_does_not_administer_never_sees_it() {
    let dir = folder("atualiza-agora-nao");
    let mut seen = opened(&dir, InstalledBy::Installer, "ana");
    play(
        &mut seen.session,
        "wait Versão 0.2.0 disponível | A barra avisa\nclick Novidades | Abrir\nclick Agora não | Calar o aviso\n",
    );
    assert!(!seen.session.snapshot().contains("Versão 0.2.0 disponível"));
    for who in ["bia", "caio"] {
        let again = folder(&format!("atualiza-{who}"));
        let seen = opened(&again, InstalledBy::Installer, who);
        let snapshot = seen.session.snapshot();
        assert!(!snapshot.contains("0.2.0") && !snapshot.contains("Atualizar"), "{who}: {snapshot}");
        let _ = std::fs::remove_dir_all(&again);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_server_of_the_package_shows_the_command_and_no_button() {
    let dir = folder("atualiza-rpm");
    let mut seen = opened(&dir, InstalledBy::Package("sudo dnf upgrade rpw".to_owned()), "ana");
    play(
        &mut seen.session,
        "click Como atualizar | Ver como\nwait sudo dnf upgrade rpw | O comando do pacote\n",
    );
    assert!(!seen.session.snapshot().contains("Atualizar para 0.2.0"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_server_restarted_from_outside_shows_its_new_version_within_a_minute() {
    let dir = folder("atualiza-por-fora");
    let mut seen = opened(&dir, InstalledBy::Installer, "ana");
    let footer = |version: &str| format!("Raven Pennyworth {version} · painel {}", rpw_painel::VERSION);
    play(&mut seen.session, &format!("wait {} | O rodapé diz a versão de agora\n", footer("0.1.0")));
    // Restarted by `rpw/atualizar` or `systemctl restart`: the panel did not follow it (#1384).
    seen.back.set(true);
    seen.session.advance(61.0);
    play(
        &mut seen.session,
        &format!(
            "wait {} | O rodapé passa à versão nova sozinho\nwait O servidor agora roda a 0.2.0 | E avisa a troca\n",
            footer("0.2.0")
        ),
    );
    assert!(!seen.session.snapshot().contains(&footer("0.1.0")));
    let _ = std::fs::remove_dir_all(&dir);
}
