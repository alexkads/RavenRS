//! The server of the tests as the panel reads it: what each page asks for answers, a build asked
//! for goes to the queue, and a reader may not act on builds.
#![allow(clippy::expect_used, reason = "tests fail loudly")]
#![cfg(not(target_arch = "wasm32"))]

use std::cell::RefCell;
use std::rc::Rc;

use rpw_painel::RemoteClient;
use rpw_painel::e2e::{PASSWORD, folder, server};
use serde_json::{Value, json};

fn signed(client: &RemoteClient, name: &str) {
    client.sign_in(name, PASSWORD, |answer| {
        answer.expect("signed in");
    });
}

fn get(client: &RemoteClient, path: &str) -> (u16, Value) {
    let got = Rc::new(RefCell::new((0, Value::Null)));
    let keep = got.clone();
    client.get_json(path, move |answer| *keep.borrow_mut() = answer.expect("an answer"));
    got.borrow().clone()
}

fn post(client: &RemoteClient, path: &str, body: Value) -> (u16, Value) {
    let got = Rc::new(RefCell::new((0, Value::Null)));
    let keep = got.clone();
    client.send_json("POST", path, &body, move |answer| *keep.borrow_mut() = answer.expect("an answer"));
    got.borrow().clone()
}

#[test]
fn every_page_reads_what_it_shows() {
    let dir = folder("paginas");
    let (_ci, client) = server(&dir).expect("the server of the tests");
    signed(&client, "ana");
    for path in [
        "/api/me",
        "/api/ci/server",
        "/api/ci/screens",
        "/api/ci/overview",
        "/api/ci/occupancy?since_ms=0",
        "/api/ci/jobs",
        "/api/ci/plugins",
        "/api/ci/credentials",
        "/api/ci/users",
        "/api/ci/users/keys?name=caio",
        "/api/ci/audit?limit=5",
        "/api/ci/build?job=apps%2Fsite&number=2",
        "/api/ci/log?job=apps%2Fsite&number=2&after=0",
        "/api/ci/demonstracao/travas",
    ] {
        let (status, body) = get(&client, path);
        assert_eq!(status, 200, "{path}: {body}");
    }
    let (_, overview) = get(&client, "/api/ci/overview");
    assert_eq!(overview["jobs"].as_array().map(Vec::len), Some(5), "{overview}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_build_asked_for_goes_to_the_queue_and_a_reader_may_not_act() {
    let dir = folder("disparo");
    let (_ci, client) = server(&dir).expect("the server of the tests");
    signed(&client, "bia");
    let (status, said) = post(&client, "/api/ci/run", json!({ "job": "imagens-base", "parameters": {} }));
    assert_eq!(status, 201, "{said}");
    assert_eq!(said["number"], 1);
    let (_, overview) = get(&client, "/api/ci/overview");
    assert_eq!(overview["queued"], 1, "{overview}");
    let reader = server(&folder("disparo-leitor")).expect("another").1;
    signed(&reader, "caio");
    let (status, _) = post(&reader, "/api/ci/rebuild", json!({ "job": "apps/site", "number": 1 }));
    assert_eq!(status, 403);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(folder("disparo-leitor"));
}

/// The panel opened on `page`, not signed in, over the core of the tests in `dir`, and the core.
fn opened_on(dir: &std::path::Path, page: rpw_painel::Pagina) -> ravenrs_e2e::E2e {
    let (_ci, client) = server(dir).expect("the server of the tests");
    let painel = rpw_painel::Painel::new(client, false).abrir(page);
    ravenrs_e2e::E2e::new(rpw_painel::app_of(painel), ravenrs::prelude::Theme::raven_dark())
        .viewport(ravenrs::prelude::Size::new(1440.0, 900.0), 1.0)
}

/// Signs in as bia, then waits for `shown`, as a scenario of Raven Test Studio does.
fn sign_in_and_see(session: &mut ravenrs_e2e::E2e, shown: &str) {
    let text = format!(
        "scenario: Raven Pennyworth: abrir pelo endereço\n\
         open Raven Pennyworth | Abrir o painel no endereço de um aviso\n\
         fill #door:user = bia | Escrever o usuário\n\
         fill #door:password = {PASSWORD} | Escrever a senha\n\
         click Entrar | Entrar\n\
         wait {shown} | A página do endereço abre\n"
    );
    let scenario = ravenrs_e2e_wire::Scenario::parse(&text).expect("the scenario reads");
    scenario.play(session).expect("the scenario plays");
}

#[test]
fn the_link_of_a_notice_opens_its_build_once_someone_signs_in() {
    let dir = folder("endereco");
    let (ci, _) = server(&folder("endereco-nucleo")).expect("the server of the tests");
    ci.store().set_setting("url", "http://ci.exemplo:8090").expect("the address");
    // What the core links to is what the panel opens.
    let link = ci.build_url("apps/site", 2).expect("a link");
    assert_eq!(link, "http://ci.exemplo:8090/painel/#/build/apps%2Fsite/2");
    let page = rpw_painel::Pagina::from_path(&link).expect("the panel reads the link");
    assert_eq!(page, rpw_painel::Pagina::Build("apps/site".to_owned(), 2));
    let mut session = opened_on(&dir, page);
    sign_in_and_see(&mut session, "Build #2");
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(folder("endereco-nucleo"));
}

#[test]
fn the_link_to_a_build_that_is_not_there_lands_on_the_jobs_saying_so() {
    let dir = folder("endereco-sem-build");
    let mut session = opened_on(&dir, rpw_painel::Pagina::Build("apps/site".to_owned(), 99));
    sign_in_and_see(&mut session, "Não há o build #99 de apps/site.");
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_panel_opened_with_a_key_needs_no_sign_in_and_a_refused_key_asks_again() {
    use ravenrs::prelude::*;
    let dir = folder("chave");
    let (_ci, client) = server(&dir).expect("the server of the tests");
    signed(&client, "ana");
    let (status, made) = post(&client, "/api/auth/keys", json!({ "name": "painel deste computador" }));
    assert_eq!(status, 201, "{made}");
    let key = made["key"].as_str().expect("the key").to_owned();

    // A panel that never signed in, over a client that presents only the key.
    let open = |token: &str| {
        let painel = rpw_painel::Painel::new(client.clone().with_token(token), false).com_chave();
        let mut ui = Ui::new(Localized::new(Labels::pt_br(), painel.clone()), Theme::raven_dark());
        ui.set_viewport(Size::new(1440.0, 900.0), 1.0);
        for _ in 0..6 {
            ui.update();
        }
        painel.entrou()
    };
    assert!(open(&key), "a good key opens the panel signed in");
    assert!(!open("rk_nada_falsa"), "a refused key brings the sign-in screen back");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The page of a build says which stage runs from when its first step starts, and only that one
/// (#1164).
#[test]
fn the_page_of_a_build_shows_the_stage_that_runs() {
    let dir = folder("estagio-rodando");
    let (ci, client) = server(&dir).expect("the server of the tests");
    let pipeline = "[[stages]]\nname = \"Demora\"\nsteps = [\"sleep 60\"]\n\n[[stages]]\nname = \"Fim\"\nsteps = [\"echo fim\"]\n";
    ci.save_job(rpw_core::JobSpec::new("lento", "toml", pipeline)).expect("saved");
    let number = ci.request_build(rpw_plugin_api::BuildRequest::new("lento", "teste")).expect("asked").number;
    let (body, screen) = std::thread::scope(|scope| {
        scope.spawn(|| ci.work_until_idle("executor-1").expect("runs"));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while ci.stages("lento", number).expect("stages")[0].status != "running"
            && std::time::Instant::now() < until
        {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        signed(&client, "bia");
        let (_, body) = get(&client, &format!("/api/ci/build?job=lento&number={number}"));
        let painel = rpw_painel::Painel::new(client.clone(), false)
            .abrir(rpw_painel::Pagina::Build("lento".to_owned(), number));
        let mut session =
            ravenrs_e2e::E2e::new(rpw_painel::app_of(painel), ravenrs::prelude::Theme::raven_dark())
                .viewport(ravenrs::prelude::Size::new(1440.0, 900.0), 1.0);
        sign_in_and_see(&mut session, &format!("Build #{number}"));
        let screen = session.snapshot();
        // Before any assert: one that fails would wait for the step to end.
        ci.cancel("lento", number, "chega").expect("asked");
        (body, screen)
    });
    assert_eq!(body["stages"][0]["status"], "running", "{body}");
    assert_eq!(body["stages"][1]["status"], "pending", "{body}");
    assert!(screen.contains("Estágio 1 de 2 · Demora"), "{screen}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The panel on the page of build #2 of apps/site, keeping its arrangements in `kept`, signed in.
fn build_page_keeping(dir: &std::path::Path, kept: &Rc<ravenrs::core::MemoryStorage>) -> ravenrs_e2e::E2e {
    let (_ci, client) = server(dir).expect("the server of the tests");
    let storage: Rc<dyn ravenrs::core::Storage> = kept.clone();
    let painel = rpw_painel::Painel::new(client, false)
        .guardando(storage)
        .abrir(rpw_painel::Pagina::Build("apps/site".to_owned(), 2));
    let mut session =
        ravenrs_e2e::E2e::new(rpw_painel::app_of(painel), ravenrs::prelude::Theme::raven_dark())
            .viewport(ravenrs::prelude::Size::new(1440.0, 900.0), 1.0);
    sign_in_and_see(&mut session, "Build #2");
    session
}

/// Plays the steps of `lines` on `session`.
fn play(session: &mut ravenrs_e2e::E2e, lines: &str) {
    let text =
        format!("scenario: Raven Pennyworth: painéis\nopen Raven Pennyworth | O painel aberto\n{lines}");
    let scenario = ravenrs_e2e_wire::Scenario::parse(&text).expect("the scenario reads");
    scenario.play(session).expect("the scenario plays");
}

#[test]
fn the_panels_of_a_build_come_back_as_they_were_left_until_restored() {
    use ravenrs::core::Storage as _;
    let dir = folder("paineis");
    let kept = Rc::new(ravenrs::core::MemoryStorage::default());

    // Detalhes goes to the edge, and the arrangement is kept as the change ends.
    let mut session = build_page_keeping(&dir, &kept);
    play(&mut session, "click Ocultar Detalhes automaticamente | Ocultar os detalhes na borda\n");
    let saved = kept.read("paineis-build.txt").expect("the storage reads").expect("the arrangement was kept");
    assert!(!saved.is_empty());
    drop(session);

    // The next time the page opens, Detalhes waits at the edge.
    let again = folder("paineis-de-novo");
    let mut session = build_page_keeping(&again, &kept);
    play(&mut session, "wait Detalhes, oculto na doca direita | Os detalhes seguem na borda\n");

    // Restaurar painéis puts them back and forgets what was kept.
    play(
        &mut session,
        "click Buscar comandos | Abrir a paleta de comandos\n\
         click Restaurar painéis | Restaurar os painéis\n\
         wait Painéis restaurados. | O painel diz que restaurou\n",
    );
    assert!(
        kept.read("paineis-build.txt").expect("the storage reads").is_none(),
        "the kept arrangement is gone"
    );
    let hidden = session.by_text("Detalhes, oculto na doca direita").count().expect("a count");
    assert_eq!(hidden, 0, "Detalhes is back in its dock");
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&again);
}

/// Two machines, `mesa` and `casa`, where the builds of `apps/pesado` took 14 and 6 minutes, and one of
/// them waiting.
fn two_machines(ci: &rpw_core::Ci, dir: &std::path::Path) -> u64 {
    use rpw_core::agents::{Hello, Join};
    let db = rusqlite::Connection::open(dir.join(rpw_core::DATABASE_FILE)).expect("the file");
    let past = |name: &str, minutes: i64| {
        for n in 0..3 {
            db.execute(
                "INSERT INTO ci_past_runs (run_id, job, machine, passed, wait_ms, prep_ms, steps_ms, warm, at_ms)
                 VALUES (?1, 'apps/pesado', ?2, 1, 0, 0, ?3, 0, ?4)",
                rusqlite::params![format!("{name}-{n}"), name, minutes * 60_000, n],
            )
            .expect("kept");
        }
    };
    // The agent of the demonstration may take it too: as slow as mesa, or it would end with casa.
    past("oficina-1", 14);
    for (name, minutes) in [("mesa", 14), ("casa", 6)] {
        let token = ci.agent_token(name, &[], 1).expect("a token");
        let hello = Hello {
            executors: 1,
            free: 1,
            session: "s1".to_owned(),
            machine: Some(rpw_core::machines::Machine {
                load1: Some(0.4),
                cpus: Some(8),
                ..rpw_core::machines::Machine::default()
            }),
            ..Hello::default()
        };
        ci.agent_join(&Join { name: name.to_owned(), token, hello }).expect("in");
        past(name, minutes);
    }
    let spec =
        rpw_core::JobSpec::new("apps/pesado", "toml", "[[stages]]\nname = \"Um\"\nsteps = [\"echo um\"]\n");
    ci.save_job(spec).expect("the job");
    let asked = rpw_plugin_api::BuildRequest::new("apps/pesado", "teste");
    let number = ci.request_build(asked).expect("asked").number;
    ci.tick_agents();
    number
}

#[test]
fn a_build_is_sent_where_it_would_end_sooner_and_says_why() {
    let dir = folder("colocacao");
    let (ci, client) = server(&dir).expect("the server of the tests");
    let number = two_machines(&ci, &dir);
    let goes = ci.placement("apps/pesado", number).expect("where it goes");
    assert_eq!(goes.suggestion.as_ref().map(|s| s.machine.as_str()), Some("casa"), "{goes:#?}");
    let painel = rpw_painel::Painel::new(client, false).abrir(rpw_painel::Pagina::Fila);
    let mut session =
        ravenrs_e2e::E2e::new(rpw_painel::app_of(painel), ravenrs::prelude::Theme::raven_dark())
            .viewport(ravenrs::prelude::Size::new(1440.0, 900.0), 1.0);
    sign_in_and_see(&mut session, "#panel:esperando");
    play(
        &mut session,
        "wait apps · pesado #1 sugestão: casa, −8 min Mandar para casa | A fila diz onde ele terminaria antes\n\
         click Mandar para casa | Mandar para lá\n\
         wait apps · pesado #1 mandado por bia Deixar o servidor escolher | O build vai, e a fila diz quem mandou\n\
         click Deixar o servidor escolher | Voltar atrás\n\
         wait Mandar para casa | A sugestão volta\n",
    );
    drop(session);
    // On the page of the build, where it goes and the comparison.
    let client = rpw_painel::e2e::client_of(&ci, &dir).expect("a client");
    let page = rpw_painel::Pagina::Build("apps/pesado".to_owned(), 1);
    let painel = rpw_painel::Painel::new(client, false).abrir(page);
    let mut session =
        ravenrs_e2e::E2e::new(rpw_painel::app_of(painel), ravenrs::prelude::Theme::raven_dark())
            .viewport(ravenrs::prelude::Size::new(1440.0, 900.0), 1.0);
    sign_in_and_see(&mut session, "Por que aqui?");
    play(
        &mut session,
        "wait a primeira que ficar livre | Ninguém o prendeu a uma máquina\n\
         wait terminaria antes em casa | E onde terminaria antes\n\
         click Por que aqui? | Abrir a comparação\n\
         mention Comparado agora. Quem decidiu: padrão. = padrão | Quem decidiu\n\
         click Ver a máquina | Ir às máquinas\n\
         wait #panel:agentes | A página das máquinas abre\n",
    );
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

/// How much of each machine the builds take, at the top of the queue, and why one waits (#1162).
#[test]
fn the_queue_says_how_much_of_each_machine_is_in_use() {
    use rpw_core::agents::{Hello, Join};
    let dir = folder("capacidade");
    let (ci, client) = server(&dir).expect("the server of the tests");
    let token = ci.agent_token("mesa", &["mesa".to_owned()], 2).expect("a token");
    let capacity = rpw_core::capacity::Capacity { cpu: 8, memory_bytes: 12 << 30 };
    let hello = Hello {
        executors: 2,
        free: 2,
        session: "s1".to_owned(),
        capacity: Some(capacity),
        ..Hello::default()
    };
    ci.agent_join(&Join { name: "mesa".to_owned(), token, hello }).expect("in");
    let painel = rpw_painel::Painel::new(client, false).abrir(rpw_painel::Pagina::Fila);
    let mut session =
        ravenrs_e2e::E2e::new(rpw_painel::app_of(painel), ravenrs::prelude::Theme::raven_dark())
            .viewport(ravenrs::prelude::Size::new(1440.0, 900.0), 1.0);
    sign_in_and_see(&mut session, "CAPACIDADE EM USO");
    let mesa = ravenrs_e2e::Query::role(ravenrs::core::Role::ProgressIndicator).name("mesa");
    session.locate(mesa).expect().to_mention("0 de 8 núcleos · 0 KB de 12,0 GB").expect("what is in use");
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}
