//! Staying signed in for days, and the door of a server, against the real service (#1175, #1173).
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
#![cfg(feature = "ui")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use ravenrs_app::{
    MemoryDatabase, ObjectSpace, Query, Role, SECURITY_USER, SpaceMaker, UserDirectory, security_entities,
};
use ravenrs_app_i18n::{Language, Texts};
use ravenrs_app_remote::{
    MemoryStore, RemoteClient, RemoteRequest, RemoteResponse, RenewError, SessionEnd, SessionStore,
    SignInGate, Transport,
};
use ravenrs_app_server::{ApiRequest, ApiService, FirstAccess, remembered_device_entity};
use ravenrs_core::{AccessAction, Event, Key, Modifiers, Role as AccessRole, Size};
use ravenrs_style::Theme;
use ravenrs_widgets::Ui;

const PASSWORD: &str = "uma-senha-de-teste";
const CODE: &str = "7KQX-M2PD";

struct Code;

impl FirstAccess for Code {
    fn check(&self, code: &str) -> Result<(), String> {
        if code == CODE { Ok(()) } else { Err("O código não confere.".to_owned()) }
    }
}

/// A server that may be restarted or go away, with the cookies a browser would keep.
#[derive(Clone)]
struct Server {
    database: MemoryDatabase,
    service: Rc<RefCell<ApiService>>,
    down: Rc<Cell<bool>>,
    asked: Rc<RefCell<Vec<String>>>,
    cookie: Rc<RefCell<Option<String>>>,
}

fn service(database: &MemoryDatabase) -> ApiService {
    let making = database.clone();
    let space: SpaceMaker = Rc::new(move || Box::new(making.space()) as Box<dyn ObjectSpace>);
    ApiService::new(space, vec![Role::new("Administradores").administrative()])
        .unwrap()
        .title("Teste")
        .first_access(Code)
}

impl Server {
    fn empty() -> Self {
        let entities = security_entities().into_iter().chain([remembered_device_entity()]).collect();
        let database = MemoryDatabase::new(entities).unwrap();
        Self {
            service: Rc::new(RefCell::new(service(&database))),
            database,
            down: Rc::default(),
            asked: Rc::default(),
            cookie: Rc::default(),
        }
    }

    fn with_ana() -> Self {
        let server = Self::empty();
        let making = server.database.clone();
        let space: SpaceMaker = Rc::new(move || Box::new(making.space()) as Box<dyn ObjectSpace>);
        let roles = vec![Role::new("Administradores").administrative()];
        UserDirectory::new(space, roles).unwrap().create_first_administrator("ana", PASSWORD).unwrap();
        server
    }

    /// What was in memory is gone, as after an update.
    fn restart(&self) {
        *self.service.borrow_mut() = service(&self.database);
    }

    fn client(&self) -> RemoteClient {
        RemoteClient::new("http://teste", self.clone()).device_name("Painel de teste")
    }

    fn times(&self, path: &str) -> usize {
        self.asked.borrow().iter().filter(|asked| asked.ends_with(path)).count()
    }
}

impl Transport for Server {
    fn send(&self, request: RemoteRequest, done: Box<dyn FnOnce(Result<RemoteResponse, String>)>) {
        if self.down.get() {
            return done(Err("connection refused".to_owned()));
        }
        let path = request.url.trim_start_matches("http://teste").to_owned();
        self.asked.borrow_mut().push(path.clone());
        let mut made = ApiRequest::new(&request.method, &path).client("10.0.0.7");
        if let Some(token) = &request.bearer {
            made = made.bearer(token);
        }
        if let Some(body) = &request.body {
            made.body = body.clone().into_bytes();
        }
        made.cookie = self.cookie.borrow().clone();
        let answer = self.service.borrow_mut().handle(made);
        if let Some(set) = &answer.set_cookie {
            // A browser forgets a cookie whose time is over.
            let over = set.contains("Max-Age=0");
            *self.cookie.borrow_mut() = set.split(';').next().filter(|_| !over).map(str::to_owned);
        }
        done(Ok(RemoteResponse::new(answer.status, answer.body.to_string())));
    }
}

fn sign_in(client: &RemoteClient, keep: bool) {
    client.sign_in_keeping("ana", PASSWORD, keep, |result| {
        assert_eq!(result.unwrap().name, "ana");
    });
}

fn status_of_me(client: &RemoteClient) -> Result<u16, String> {
    let put = Rc::new(RefCell::new(None));
    let slot = put.clone();
    client.get_json("/api/me", move |answer| *slot.borrow_mut() = Some(answer.map(|(status, _)| status)));
    put.take().expect("it answers at once")
}

fn renewed(client: &RemoteClient) -> Result<String, RenewError> {
    let put = Rc::new(RefCell::new(None));
    let slot = put.clone();
    client.renew(move |result| *slot.borrow_mut() = Some(result.map(|signed| signed.name)));
    put.take().expect("it answers at once")
}

#[test]
fn the_app_opens_signed_in_after_both_it_and_the_server_started_again() {
    let (server, store) = (Server::with_ana(), MemoryStore::default());
    sign_in(&server.client().keep_in(store.clone()), true);
    let first = store.read().expect("the token is in the store");
    server.restart();

    let again = server.client().keep_in(store.clone());
    assert_eq!(renewed(&again), Ok("ana".to_owned()));
    assert_eq!(status_of_me(&again), Ok(200));
    assert_ne!(store.read(), Some(first), "each use turns it");
}

#[test]
fn a_session_that_is_over_is_renewed_once_and_the_request_goes_again() {
    let (server, store) = (Server::with_ana(), MemoryStore::default());
    let client = server.client().keep_in(store);
    sign_in(&client, true);
    server.restart();
    assert_eq!(status_of_me(&client), Ok(200), "nobody sees the session was over");
    assert_eq!(server.times("/api/auth/refresh"), 1);
    assert_eq!(status_of_me(&client), Ok(200));
    assert_eq!(server.times("/api/auth/refresh"), 1, "and the new one lasts");
}

#[test]
fn without_asking_to_stay_nothing_is_kept_and_a_session_that_is_over_is_over() {
    let (server, store) = (Server::with_ana(), MemoryStore::default());
    let client = server.client().keep_in(store.clone());
    sign_in(&client, true);
    sign_in(&client, false);
    assert_eq!(store.read(), None, "what was there was of who was here before");
    server.restart();
    assert_eq!(status_of_me(&client), Ok(401));
    assert_eq!(server.times("/api/auth/refresh"), 0);
    assert_eq!(renewed(&client), Err(RenewError::Nobody));
}

#[test]
fn a_server_that_is_away_ends_nothing() {
    let (server, store) = (Server::with_ana(), MemoryStore::default());
    let client = server.client().keep_in(store.clone());
    sign_in(&client, true);
    server.down.set(true);
    assert!(status_of_me(&client).is_err());
    assert!(matches!(renewed(&client), Err(RenewError::Offline(_))));
    assert!(store.read().is_some());
    server.down.set(false);
    assert_eq!(renewed(&client), Ok("ana".to_owned()));
}

#[test]
fn signing_out_ends_the_device_and_takes_the_token_out_of_the_store() {
    let (server, store) = (Server::with_ana(), MemoryStore::default());
    let client = server.client().keep_in(store.clone());
    sign_in(&client, true);
    let kept = store.read().unwrap();
    client.sign_out();
    assert_eq!(store.read(), None);
    let copied = MemoryStore::default();
    copied.write(&kept);
    assert_eq!(renewed(&server.client().keep_in(copied)), Err(RenewError::Ended(SessionEnd::SignedOut)));
}

#[test]
fn a_token_copied_to_another_place_ends_in_both_and_each_says_why() {
    let (server, store) = (Server::with_ana(), MemoryStore::default());
    server.service.replace(service(&server.database).refresh_leeway(Duration::ZERO));
    let client = server.client().keep_in(store.clone());
    sign_in(&client, true);
    let copied = MemoryStore::default();
    copied.write(&store.read().unwrap());
    assert_eq!(renewed(&server.client().keep_in(copied)), Ok("ana".to_owned()));
    assert_eq!(renewed(&client), Err(RenewError::Ended(SessionEnd::Reused)));
    assert_eq!(client.take_ended(), Some(SessionEnd::Reused));
    assert_eq!(client.take_ended(), None, "said once");
    assert_eq!(store.read(), None);
}

#[test]
fn a_new_password_keeps_this_device_and_signs_out_the_others() {
    let server = Server::with_ana();
    let (here, there) = (MemoryStore::default(), MemoryStore::default());
    let (mine, other) = (server.client().keep_in(here), server.client().keep_in(there));
    sign_in(&mine, true);
    sign_in(&other, true);
    mine.change_password(PASSWORD, "outra-senha-longa", |result| result.unwrap());
    server.restart();
    assert_eq!(renewed(&mine), Ok("ana".to_owned()));
    assert!(matches!(renewed(&other), Err(RenewError::Ended(_))));
}

#[test]
fn in_a_browser_the_page_never_sees_the_token() {
    let server = Server::with_ana();
    sign_in(&server.client().keep_in_cookie(), true);
    assert!(server.cookie.borrow().as_ref().is_some_and(|cookie| cookie.contains("rvr_")));
    server.restart();
    // The page opened again: all it has is the browser's cookie.
    let again = server.client().keep_in_cookie();
    assert_eq!(renewed(&again), Ok("ana".to_owned()));
    assert_eq!(status_of_me(&again), Ok(200));
    again.sign_out();
    assert!(matches!(renewed(&server.client().keep_in_cookie()), Err(RenewError::Nobody)));
}

/// The door in a window, with what it lets in.
struct Window {
    ui: Ui,
    gate: SignInGate,
    entered: Rc<RefCell<Vec<String>>>,
}

fn window_with(client: RemoteClient, change: impl FnOnce(SignInGate) -> SignInGate) -> Window {
    let entered: Rc<RefCell<Vec<String>>> = Rc::default();
    let put = entered.clone();
    let texts = Texts::new(Language::BrazilianPortuguese);
    let gate = change(SignInGate::new("Teste", &texts, client))
        .on_entered(move |signed| put.borrow_mut().push(signed.name));
    let mut ui = Ui::new(gate.clone(), Theme::raven_dark());
    ui.set_viewport(Size::new(1200.0, 1000.0), 1.0);
    let mut window = Window { ui, gate, entered };
    window.settle();
    window
}

fn window(client: RemoteClient) -> Window {
    window_with(client, |gate| gate)
}

impl Window {
    fn settle(&mut self) {
        for _ in 0..4 {
            self.ui.update();
        }
    }

    fn says(&mut self, text: &str) -> bool {
        self.settle();
        self.ui.access_tree().nodes.iter().any(|node| {
            [&node.name, &node.value, &node.description]
                .into_iter()
                .any(|said| said.as_deref().is_some_and(|said| said.contains(text)))
        })
    }

    fn act(&mut self, role: AccessRole, name: &str, action: AccessAction) {
        self.settle();
        let tree = self.ui.access_tree();
        let found = tree.nodes.iter().find(|node| node.role == role && node.name.as_deref() == Some(name));
        let id = found.unwrap_or_else(|| panic!("no {name}")).id;
        self.ui.perform_action(id, action);
        self.settle();
    }

    fn press(&mut self, name: &str) {
        self.act(AccessRole::Button, name, AccessAction::Click);
    }

    fn type_into(&mut self, name: &str, text: &str) {
        self.act(AccessRole::TextInput, name, AccessAction::Focus);
        self.ui.handle_event(&Event::KeyDown {
            key: Key::Character(text.to_owned()),
            modifiers: Modifiers::default(),
        });
        self.settle();
    }
}

#[test]
fn the_door_offers_the_days_of_the_server_and_next_time_is_not_there() {
    let (server, store) = (Server::with_ana(), MemoryStore::default());
    let mut first = window(server.client().keep_in(store.clone()));
    assert!(first.says("Manter conectado por 30 dias"));
    first.type_into("Nome", "ana");
    first.type_into("Senha", PASSWORD);
    assert!(!first.says(PASSWORD));
    first.press("Mostrar senha");
    assert!(first.says(PASSWORD), "for who asks to see it");
    first.press("Entrar");
    assert!(first.gate.inside());
    assert_eq!(*first.entered.borrow(), ["ana"]);
    assert!(store.read().is_some(), "on the desktop the box starts ticked");

    server.restart();
    let again = window(server.client().keep_in(store));
    assert!(again.gate.inside(), "with nothing typed");
    assert_eq!(*again.entered.borrow(), ["ana"]);
}

#[test]
fn a_server_that_keeps_nobody_shows_no_box() {
    let server = Server::with_ana();
    *server.service.borrow_mut() = service(&server.database).remember_days(0);
    let mut window = window(server.client().keep_in(MemoryStore::default()));
    assert!(!window.says("Manter conectado"));
    assert!(window.says("Entre com a sua conta"));
}

#[test]
fn the_first_access_makes_the_administrator_only_for_who_has_the_code() {
    let server = Server::empty();
    let mut window = window(server.client().keep_in(MemoryStore::default()));
    assert!(window.says("Primeiro acesso"));
    window.type_into("Código de primeiro acesso", "0000-0000");
    window.type_into("Nome", "ana");
    window.type_into("Senha", "curta");
    window.type_into("Repita a senha", "outra");
    window.press("Criar e entrar");
    assert!(window.says("pelo menos 8 caracteres"), "under the field, before asking the server");
    assert!(window.says("As duas senhas não são iguais"));
    assert_eq!(server.times("/api/auth/setup"), 1, "only what the door asked");

    let mut window = self::window(server.client());
    window.type_into("Código de primeiro acesso", "0000-0000");
    window.type_into("Nome", "ana");
    window.type_into("Senha", PASSWORD);
    window.type_into("Repita a senha", PASSWORD);
    window.press("Criar e entrar");
    assert!(window.says("O código não confere."));
    assert!(!window.gate.inside());
    let space = server.database.space();
    assert!(space.query(SECURITY_USER, &Query::all()).unwrap().is_empty(), "and nobody was made");

    let mut window = window_with(server.client(), |gate| gate.code(CODE));
    assert!(window.says(CODE), "the address of the log brings it typed");
    window.type_into("Nome", "ana");
    window.type_into("Senha", PASSWORD);
    window.type_into("Repita a senha", PASSWORD);
    window.press("Criar e entrar");
    assert!(window.gate.inside());
    window.gate.sign_out();
    assert!(window.says("Entre com a sua conta"), "there is somebody now");
}

#[test]
fn who_comes_second_to_the_first_access_is_told_and_goes_to_sign_in() {
    let server = Server::empty();
    let mut late = window_with(server.client(), |gate| gate.code(CODE));
    server.client().set_up("ana", PASSWORD, CODE, false, |result| {
        result.unwrap();
    });
    late.type_into("Nome", "bia");
    late.type_into("Senha", PASSWORD);
    late.type_into("Repita a senha", PASSWORD);
    late.press("Criar e entrar");
    assert!(late.says("Este servidor já tem administrador"));
    late.press("Ir para a entrada");
    assert!(late.says("Entre com a sua conta"));
}

#[test]
fn a_server_that_does_not_answer_is_waited_for() {
    let (server, store) = (Server::with_ana(), MemoryStore::default());
    sign_in(&server.client().keep_in(store.clone()), true);
    server.down.set(true);
    let mut window = window(server.client().keep_in(store));
    assert!(window.says("O servidor não respondeu"));
    server.down.set(false);
    window.press("Tentar agora");
    assert!(window.gate.inside(), "with nothing typed");
}

#[test]
fn a_device_signed_out_by_somebody_else_comes_back_to_the_door_with_the_reason_and_the_place() {
    let (server, store) = (Server::with_ana(), MemoryStore::default());
    let client = server.client().keep_in(store);
    let mut window = window_with(client.clone(), |gate| {
        gate.on_session_over(|| Some("Você estava em Fila e agentes.".to_owned()))
    });
    window.gate.sign_in_as("ana", PASSWORD);
    assert!(window.gate.inside());
    let admin = server.client();
    sign_in(&admin, false);
    let other = admin.clone();
    admin.get_json("/api/auth/sessions", move |answer| {
        let (_, body) = answer.unwrap();
        let id = body["items"][0]["id"].as_str().unwrap().to_owned();
        assert_eq!(body["items"][0]["name"], "Painel de teste");
        other.send_json("DELETE", &format!("/api/auth/sessions/{id}"), &serde_json::Value::Null, |answer| {
            assert_eq!(answer.unwrap().0, 200);
        });
    });
    assert_eq!(status_of_me(&client), Ok(401));
    assert!(!window.gate.inside());
    assert!(window.says("A sua conexão neste aparelho foi encerrada"));
    assert!(window.says("Você estava em Fila e agentes."));
}
