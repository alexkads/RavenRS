//! The way into an application whose records are on a server.
//!
//! [`SignInGate`] is the screen at the door, by itself: signing in, staying signed in for days, the first access
//! of a server with nobody in it (#1173), choosing a password when somebody else gave the one there is, and
//! waiting for a server that does not answer. [`RemoteApp`] is an application of `ravenrs-app-ui` behind it; an
//! app with its own shell puts the gate in front of that.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ravenrs_app::{EntityInfo, Message, MessageKind, ModelError};
use ravenrs_app_i18n::Texts;
use ravenrs_app_ui::{App, Language, Session, Words};
use ravenrs_layout::{Align, Justify};
use ravenrs_reactive::State;
use ravenrs_style::{Semantic, TextStyle, Theme, Weight};
use ravenrs_widgets::{
    Alert, AnyView, BuildCx, Button, Card, Checkbox, FormField, HStack, Icon, IconButton, IconName, Keyed,
    Labels, Localized, NodeId, ProgressBar, Spinner, Text, TextField, Tone, UiWaker, VStack, View, ViewExt,
};

use crate::{
    Door, RemoteClient, RemoteDatabase, RemoteSettings, RenewError, SessionEnd, SetUpError, SignInError,
    SignedIn,
};

const FORM_WIDTH: f32 = 400.0;
/// What the card leaves on each side of a window narrower than it.
const GUTTER: f32 = 16.0;
/// How often a server that did not answer is asked again, in seconds.
const RETRY_EVERY: f64 = 5.0;
/// The shortest password the server takes.
const LEAST_PASSWORD: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Asking whether somebody is kept signed in.
    Opening,
    SignIn,
    FirstAccess,
    /// Somebody else was the first administrator.
    Taken,
    NewPassword,
    Offline,
    Inside,
}

type Entered = Rc<dyn Fn(SignedIn)>;
type Over = Rc<dyn Fn() -> Option<String>>;

struct Gate {
    title: String,
    texts: Texts,
    words: Words,
    client: RemoteClient,
    icon: Cell<Option<IconName>>,
    note: RefCell<Option<String>>,
    code_hint: RefCell<Option<String>>,
    on_entered: RefCell<Option<Entered>>,
    on_over: RefCell<Option<Over>>,
    started: Cell<bool>,
    /// The server said what the door has to know.
    known: Cell<bool>,
    stage: State<Stage>,
    door: State<Door>,
    name: State<String>,
    password: State<String>,
    new_password: State<String>,
    repeated: State<String>,
    code: State<String>,
    /// The code came with the address, so the name is the first thing to type.
    has_code: Cell<bool>,
    keep: State<bool>,
    shown: State<bool>,
    error: State<Option<String>>,
    code_error: State<Option<String>>,
    /// They tried to go on, so what is missing shows.
    tried: State<bool>,
    ended: State<Option<SessionEnd>>,
    came_from: State<Option<String>>,
    offline: State<String>,
    retry_at: Cell<Option<f64>>,
    /// Asking the server, so pressing again does not ask twice.
    asking: Cell<bool>,
    waker: RefCell<Option<UiWaker>>,
}

/// The screen at the door of an application over a server: who it is, the first access of a new server, and
/// choosing a password. Shown while [`inside`](Self::inside) is false. A clone is the same door.
#[derive(Clone)]
pub struct SignInGate(Rc<Gate>);

impl std::fmt::Debug for SignInGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignInGate")
            .field("title", &self.0.title)
            .field("stage", &*self.0.stage.peek())
            .finish_non_exhaustive()
    }
}

impl SignInGate {
    /// The door of the application `title`, in the words of `texts`, for who signs in through `client`. Someone
    /// `client` keeps signed in goes straight in.
    pub fn new(title: impl Into<String>, texts: &Texts, client: RemoteClient) -> Self {
        // On a page, the computer may be anybody's, so staying signed in is asked for.
        let keep = !cfg!(target_arch = "wasm32");
        let mine = Self(Rc::new(Gate {
            title: title.into(),
            words: Words::from_texts(texts),
            texts: texts.clone(),
            client: client.clone(),
            icon: Cell::new(None),
            note: RefCell::new(None),
            code_hint: RefCell::new(None),
            on_entered: RefCell::new(None),
            on_over: RefCell::new(None),
            started: Cell::new(false),
            known: Cell::new(false),
            stage: State::new(Stage::Opening),
            door: State::new(Door::default()),
            name: State::new(String::new()),
            password: State::new(String::new()),
            new_password: State::new(String::new()),
            repeated: State::new(String::new()),
            code: State::new(String::new()),
            has_code: Cell::new(false),
            keep: State::new(keep),
            shown: State::new(false),
            error: State::new(None),
            code_error: State::new(None),
            tried: State::new(false),
            ended: State::new(None),
            came_from: State::new(None),
            offline: State::new(String::new()),
            retry_at: Cell::new(None),
            asking: Cell::new(false),
            waker: RefCell::new(None),
        }));
        // The client outlives the door in an app that puts another one up, so it only knows it while it lasts.
        let door = Rc::downgrade(&mine.0);
        client.on_ended(move || {
            if let Some(gate) = door.upgrade() {
                Self(gate).session_over();
            }
        });
        mine
    }

    /// An icon beside the title.
    pub fn icon(self, icon: IconName) -> Self {
        self.0.icon.set(Some(icon));
        self
    }

    /// A line under the card, as the version and the address of the server.
    pub fn note(self, note: impl Into<String>) -> Self {
        *self.0.note.borrow_mut() = Some(note.into());
        self
    }

    /// The code of the first access already typed, as the address in the server's log brings it.
    pub fn code(self, code: impl Into<String>) -> Self {
        let code = code.into();
        self.0.has_code.set(!code.is_empty());
        self.0.code.set(code);
        self
    }

    /// Where the code of the first access is, instead of the usual words.
    pub fn code_hint(self, hint: impl Into<String>) -> Self {
        *self.0.code_hint.borrow_mut() = Some(hint.into());
        self
    }

    /// Whether the box of staying signed in starts ticked. It does on the desktop, and not in a browser.
    pub fn keep_ticked(self, ticked: bool) -> Self {
        self.0.keep.set(ticked);
        self
    }

    /// Runs this once someone is in, whichever way they came.
    pub fn on_entered(self, run: impl Fn(SignedIn) + 'static) -> Self {
        *self.0.on_entered.borrow_mut() = Some(Rc::new(run));
        self
    }

    /// Runs this when the session is over and nobody asked to leave: the application lets go of what it shows
    /// and gives the place to go back to, in its own words ("Você estava em Fila e agentes."), or nothing.
    pub fn on_session_over(self, run: impl Fn() -> Option<String> + 'static) -> Self {
        *self.0.on_over.borrow_mut() = Some(Rc::new(run));
        self
    }

    /// Whether someone is in, so the application shows instead.
    pub fn inside(&self) -> bool {
        self.0.stage.get() == Stage::Inside
    }

    /// Lets in whoever the client already presents a token of, as a key: nothing is asked.
    pub fn let_in(&self) {
        self.0.started.set(true);
        self.0.stage.set(Stage::Inside);
    }

    /// Back at the door because the session is over, saying why when the server did. One the client keeps and
    /// could not renew comes here by itself; an app calls it for a 401 of one it does not keep.
    pub fn session_over(&self) {
        if *self.0.stage.peek() != Stage::Inside {
            return;
        }
        let run = self.0.on_over.borrow().clone();
        let came_from = run.and_then(|run| run());
        self.0.ended.set(self.0.client.take_ended());
        self.0.came_from.set(came_from);
        self.shut();
    }

    /// Signs out, and shows the door to whoever comes next.
    pub fn sign_out(&self) {
        self.0.client.sign_out();
        self.0.name.set(String::new());
        self.0.ended.set(None);
        self.0.came_from.set(None);
        self.shut();
    }

    /// Signs in as `name` with `password`, as typing them and pressing the button does.
    pub fn sign_in_as(&self, name: &str, password: &str) {
        self.0.started.set(true);
        self.0.name.set(name.to_owned());
        self.0.password.set(password.to_owned());
        self.sign_in();
    }

    fn text(&self, key: &str) -> String {
        self.0.texts.get(key)
    }

    /// The door shut, at the first access when nobody is there yet.
    fn shut(&self) {
        let gate = &self.0;
        self.forget_typed();
        gate.error.set(None);
        if !gate.known.get() {
            // Whoever was let in with a key never had it asked.
            gate.started.set(false);
            gate.stage.set(Stage::Opening);
            return;
        }
        let first = gate.door.peek().needs_first_access;
        gate.stage.set(if first { Stage::FirstAccess } else { Stage::SignIn });
    }

    /// What was typed has no reason to stay around.
    fn forget_typed(&self) {
        let gate = &self.0;
        for secret in [&gate.password, &gate.new_password, &gate.repeated] {
            secret.set(String::new());
        }
        gate.shown.set(false);
        gate.tried.set(false);
    }

    fn wake(&self) {
        if let Some(waker) = self.0.waker.borrow().as_ref() {
            waker.wake();
        }
    }

    /// Asks the server what the door has to know, and for who is kept signed in.
    fn begin(&self) {
        let gate = &self.0;
        gate.started.set(true);
        gate.retry_at.set(None);
        let mine = self.clone();
        gate.client.door(move |door| {
            match door {
                Ok(door) => {
                    mine.0.door.set(door);
                    mine.0.known.set(true);
                    if door.needs_first_access && *mine.0.stage.peek() == Stage::SignIn {
                        mine.0.stage.set(Stage::FirstAccess);
                    }
                    mine.open_kept();
                }
                Err(why) => mine.no_answer(why),
            }
            mine.wake();
        });
    }

    fn open_kept(&self) {
        // Whoever typed faster than the server answered is on their way already.
        if !matches!(*self.0.stage.peek(), Stage::Opening | Stage::Offline) {
            return;
        }
        if !self.0.client.keeps() || self.0.door.peek().remember_days == 0 {
            return self.shut();
        }
        let mine = self.clone();
        self.0.client.renew(move |renewed| {
            match renewed {
                Ok(signed) => mine.enter(signed),
                Err(RenewError::Offline(why)) => mine.no_answer(why),
                Err(_) => {
                    mine.0.ended.set(mine.0.client.take_ended());
                    mine.shut();
                }
            }
            mine.wake();
        });
    }

    fn no_answer(&self, why: String) {
        self.0.offline.set(why);
        self.0.stage.set(Stage::Offline);
    }

    fn enter(&self, signed: SignedIn) {
        let gate = &self.0;
        self.forget_typed();
        gate.error.set(None);
        gate.ended.set(None);
        gate.came_from.set(None);
        gate.code.set(String::new());
        let found = *gate.door.peek();
        gate.door.set(Door { needs_first_access: false, ..found });
        gate.stage.set(Stage::Inside);
        let run = gate.on_entered.borrow().clone();
        if let Some(run) = run {
            run(signed);
        }
    }

    /// Whether the box is there and ticked.
    fn keeps(&self) -> bool {
        self.offers_to_keep() && *self.0.keep.peek()
    }

    fn offers_to_keep(&self) -> bool {
        self.0.client.keeps() && self.0.door.get().remember_days > 0
    }

    fn sign_in(&self) {
        let gate = &self.0;
        if gate.asking.replace(true) {
            return;
        }
        let name = gate.name.peek().trim().to_owned();
        let password = gate.password.peek().clone();
        let mine = self.clone();
        gate.client.sign_in_keeping(&name.clone(), &password, self.keeps(), move |result| {
            let gate = &mine.0;
            gate.asking.set(false);
            match result {
                Ok(signed) if signed.must_change_password => {
                    // What they typed is the password of now, which changing it asks for.
                    gate.error.set(None);
                    gate.shown.set(false);
                    gate.stage.set(Stage::NewPassword);
                }
                Ok(mut signed) => {
                    if signed.name.is_empty() {
                        signed.name = name;
                    }
                    mine.enter(signed);
                }
                Err(SignInError::Rejected) => gate.error.set(Some(gate.words.sign_in_failed.clone())),
                Err(SignInError::Other(why)) => gate.error.set(Some(why)),
            }
            mine.wake();
        });
    }

    /// What is wrong with the two passwords typed, said under the field it is about.
    fn wrong_with(&self, password: &str) -> (Option<String>, Option<String>) {
        let (words, repeated) = (&self.0.words, self.0.repeated.get());
        let short = password.chars().count() < LEAST_PASSWORD;
        let tried = self.0.tried.get();
        (
            (short && (tried || !password.is_empty())).then(|| words.password_too_short.clone()),
            (repeated != password && (tried || !repeated.is_empty())).then(|| words.passwords_differ.clone()),
        )
    }

    /// Whether the passwords can go to the server.
    fn passwords_are_fine(&self, password: &str) -> bool {
        self.0.tried.set(true);
        self.wrong_with(password) == (None, None)
    }

    fn set_up(&self) {
        let gate = &self.0;
        let password = gate.password.peek().clone();
        if !self.passwords_are_fine(&password) || gate.asking.replace(true) {
            return;
        }
        let (name, code) = (gate.name.peek().trim().to_owned(), gate.code.peek().trim().to_owned());
        gate.code_error.set(None);
        gate.error.set(None);
        let mine = self.clone();
        gate.client.set_up(&name.clone(), &password, &code, self.keeps(), move |result| {
            let gate = &mine.0;
            gate.asking.set(false);
            match result {
                Ok(mut signed) => {
                    if signed.name.is_empty() {
                        signed.name = name;
                    }
                    mine.enter(signed);
                }
                Err(SetUpError::WrongCode(why)) => gate.code_error.set(Some(why)),
                Err(SetUpError::HasAdministrator) => {
                    let found = *gate.door.peek();
                    gate.door.set(Door { needs_first_access: false, ..found });
                    mine.forget_typed();
                    gate.stage.set(Stage::Taken);
                }
                Err(SetUpError::Other(why)) => gate.error.set(Some(why)),
            }
            mine.wake();
        });
    }

    fn choose_password(&self) {
        let gate = &self.0;
        let (current, new) = (gate.password.peek().clone(), gate.new_password.peek().clone());
        if !self.passwords_are_fine(&new) {
            return;
        }
        if new == current {
            gate.error.set(Some(gate.words.password_same.clone()));
            return;
        }
        if gate.asking.replace(true) {
            return;
        }
        let mine = self.clone();
        gate.client.change_password(&current, &new, move |result| {
            mine.0.asking.set(false);
            match result {
                Ok(()) => {
                    mine.enter(SignedIn { name: mine.0.name.peek().trim().to_owned(), ..SignedIn::default() })
                }
                Err(why) => mine.0.error.set(Some(why)),
            }
            mine.wake();
        });
    }

    /// A password, with the eye that shows it.
    fn secret(&self, value: &State<String>, id: &str, submit: Option<Rc<dyn Fn()>>) -> AnyView {
        let shown = self.0.shown.clone();
        let (icon, label) = if shown.get() {
            (IconName::EyeOff, self.text("ui.door_hide"))
        } else {
            (IconName::Eye, self.text("ui.door_show"))
        };
        let toggle = shown.clone();
        let mut field = TextField::new(value.binding()).suffix(
            IconButton::new(icon).label(label).on_click(move || toggle.update(|shown| *shown = !*shown)),
        );
        if !shown.get() {
            field = field.secure();
        }
        if let Some(submit) = submit {
            field = field.on_submit(move |_| submit());
        }
        Box::new(field.test_id(format!("door:{id}")))
    }

    /// How hard a password is to guess, by its length and by how many kinds of character it has.
    fn strength(&self, password: &str) -> Option<AnyView> {
        if password.is_empty() {
            return None;
        }
        let (share, tone, word) = match strength_of(password) {
            Strength::Weak => (0.2, Tone::Danger, "ui.door_weak"),
            Strength::Fair => (0.5, Tone::Warning, "ui.door_fair"),
            Strength::Good => (0.8, Tone::Success, "ui.door_good"),
        };
        Some(Box::new(
            HStack::new((
                ProgressBar::new(share).tone(tone).height(4.0).label(self.text("ui.door_strength")).grow(1.0),
                Text::new(self.text(word)).style(TextStyle::Caption).foreground(Semantic::InkMuted),
            ))
            .spacing(10.0)
            .align(Align::Center),
        ))
    }

    fn user_field(&self, autofocus: bool) -> impl View + use<> {
        let mut field = TextField::new(self.0.name.binding());
        if autofocus {
            field = field.autofocus();
        }
        FormField::new(self.0.words.user_name.clone(), field.test_id("door:user"))
    }

    fn keep_box(&self) -> Option<AnyView> {
        if !self.offers_to_keep() {
            return None;
        }
        let days = self.0.door.get().remember_days.to_string();
        let label = self.0.texts.format("ui.door_keep", &[&days]);
        Some(Box::new(
            VStack::new((
                Checkbox::new(label, self.0.keep.binding()).test_id("door:keep"),
                Text::new(self.text("ui.door_keep_hint"))
                    .style(TextStyle::Caption)
                    .foreground(Semantic::InkMuted),
            ))
            .spacing(4.0)
            .align(Align::Stretch),
        ))
    }

    fn trouble(&self) -> Option<AnyView> {
        let why = self.0.error.get()?;
        Some(Box::new(Alert::message(why).tone(Tone::Danger)))
    }

    /// The card: an icon, what it is about, and the fields.
    fn card(&self, icon: IconName, tone: Semantic, title: String, detail: String, body: AnyView) -> AnyView {
        Box::new(
            VStack::new((
                VStack::new((
                    Icon::new(icon).color(tone),
                    Text::new(title).style(TextStyle::Title).font_weight(Weight::SEMIBOLD),
                    Text::new(detail).foreground(Semantic::InkMuted),
                ))
                .spacing(6.0)
                .align(Align::Stretch),
                body,
            ))
            .spacing(16.0)
            .align(Align::Stretch),
        )
    }

    fn sign_in_form(&self) -> AnyView {
        let gate = &self.0;
        let ended = gate.ended.get().map(|why| {
            let key = match why {
                SessionEnd::SignedOut => "ui.door_ended",
                SessionEnd::Expired => "ui.door_expired",
                SessionEnd::Reused => "ui.door_reused",
                SessionEnd::PasswordChanged => "ui.door_password_changed",
            };
            Alert::message(self.text(key)).tone(Tone::Warning)
        });
        let (by_key, by_button) = (self.clone(), self.clone());
        let came_from = gate.came_from.get();
        let title = if came_from.is_some() || ended.is_some() { "ui.door_again" } else { "ui.door_sign_in" };
        let body = VStack::new((
            ended,
            self.trouble(),
            self.user_field(true),
            FormField::new(
                gate.words.password.clone(),
                self.secret(&gate.password, "password", Some(Rc::new(move || by_key.sign_in()))),
            ),
            self.keep_box(),
            Button::new(gate.words.sign_in.clone())
                .full_width()
                .on_click(move || by_button.sign_in())
                .test_id("door:enter"),
        ))
        .spacing(12.0)
        .align(Align::Stretch);
        self.card(
            IconName::LogIn,
            Semantic::Accent,
            self.text(title),
            came_from.unwrap_or_else(|| self.text("ui.door_sign_in_detail")),
            Box::new(body),
        )
    }

    fn first_access_form(&self) -> AnyView {
        let gate = &self.0;
        let (by_key, by_button, tidying) = (self.clone(), self.clone(), self.clone());
        let password = gate.password.get();
        let (short, differ) = self.wrong_with(&password);
        let hint = gate.code_hint.borrow().clone().unwrap_or_else(|| self.text("ui.door_code_hint"));
        let has_code = gate.has_code.get();
        let mut code = TextField::new(gate.code.binding())
            .on_leave(move || tidying.0.code.update(|code| *code = tidy_code(code)));
        if !has_code {
            code = code.autofocus();
        }
        let body = VStack::new((
            self.trouble(),
            FormField::new(self.text("ui.door_code"), code.test_id("door:code"))
                .hint(hint)
                .error_text(gate.code_error.get()),
            self.user_field(has_code),
            FormField::new(gate.words.password.clone(), self.secret(&gate.password, "password", None))
                .error_text(short),
            self.strength(&password),
            FormField::new(
                gate.words.repeat_password.clone(),
                self.secret(&gate.repeated, "repeat", Some(Rc::new(move || by_key.set_up()))),
            )
            .error_text(differ),
            self.keep_box(),
            Button::new(self.text("ui.door_create"))
                .full_width()
                .on_click(move || by_button.set_up())
                .test_id("door:create"),
        ))
        .spacing(12.0)
        .align(Align::Stretch);
        self.card(
            IconName::Shield,
            Semantic::Accent,
            self.text("ui.door_first"),
            self.text("ui.door_first_detail"),
            Box::new(body),
        )
    }

    fn taken_card(&self) -> AnyView {
        let mine = self.clone();
        let go = Button::new(self.text("ui.door_go_sign_in"))
            .full_width()
            .on_click(move || mine.shut())
            .test_id("door:sign-in");
        self.card(
            IconName::Lock,
            Semantic::Warning,
            self.text("ui.door_taken"),
            self.text("ui.door_taken_detail"),
            Box::new(go),
        )
    }

    fn new_password_form(&self) -> AnyView {
        let gate = &self.0;
        let (by_key, by_button) = (self.clone(), self.clone());
        let password = gate.new_password.get();
        let (short, differ) = self.wrong_with(&password);
        let body = VStack::new((
            self.trouble(),
            FormField::new(
                gate.words.new_password.clone(),
                self.secret(&gate.new_password, "new-password", None),
            )
            .error_text(short),
            self.strength(&password),
            FormField::new(
                gate.words.repeat_password.clone(),
                self.secret(&gate.repeated, "repeat", Some(Rc::new(move || by_key.choose_password()))),
            )
            .error_text(differ),
            Button::new(gate.words.save_password.clone())
                .full_width()
                .on_click(move || by_button.choose_password())
                .test_id("door:save-password"),
        ))
        .spacing(12.0)
        .align(Align::Stretch);
        self.card(
            IconName::Key,
            Semantic::Accent,
            self.text("ui.door_choose"),
            gate.words.must_change_password.clone(),
            Box::new(body),
        )
    }

    fn offline_card(&self) -> AnyView {
        let mine = self.clone();
        let body = VStack::new((
            Alert::message(self.0.offline.get()).tone(Tone::Warning),
            Button::new(self.text("ui.door_retry"))
                .full_width()
                .on_click(move || mine.begin())
                .test_id("door:retry"),
        ))
        .spacing(12.0)
        .align(Align::Stretch);
        self.card(
            IconName::WifiOff,
            Semantic::Warning,
            self.text("ui.door_offline"),
            self.text("ui.door_retrying"),
            Box::new(body),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Strength {
    Weak,
    Fair,
    Good,
}

fn strength_of(password: &str) -> Strength {
    let length = password.chars().count();
    let kinds = [
        password.chars().any(char::is_lowercase),
        password.chars().any(char::is_uppercase),
        password.chars().any(char::is_numeric),
        password.chars().any(|letter| !letter.is_alphanumeric()),
    ]
    .into_iter()
    .filter(|has| *has)
    .count();
    match (length, kinds) {
        (..LEAST_PASSWORD, _) | (_, 0..=1) if length < 16 => Strength::Weak,
        (12.., 3..) | (16.., _) => Strength::Good,
        _ => Strength::Fair,
    }
}

/// A code as it was written, however it was pasted: in capitals, with its dash and no spaces.
fn tidy_code(typed: &str) -> String {
    let code: String =
        typed.chars().filter(char::is_ascii_alphanumeric).map(|one| one.to_ascii_uppercase()).collect();
    if code.len() == 8 { format!("{}-{}", &code[..4], &code[4..]) } else { code }
}

impl View for SignInGate {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let gate = &self.0;
        if gate.waker.borrow().is_none() {
            *gate.waker.borrow_mut() = Some(cx.ui_waker());
        }
        if !gate.started.get() {
            self.begin();
        }
        if gate.stage.get() == Stage::Offline {
            let now = cx.now();
            match gate.retry_at.get() {
                Some(at) if now >= at => self.begin(),
                Some(at) => cx.wake_at(at),
                None => {
                    gate.retry_at.set(Some(now + RETRY_EVERY));
                    cx.wake_at(now + RETRY_EVERY);
                }
            }
        }
        let stage = gate.stage.get();
        let form = match stage {
            Stage::Opening | Stage::Inside => return cx.child(&centered(Spinner::new())),
            Stage::SignIn => self.sign_in_form(),
            Stage::FirstAccess => self.first_access_form(),
            Stage::Taken => self.taken_card(),
            Stage::NewPassword => self.new_password_form(),
            Stage::Offline => self.offline_card(),
        };
        let width = FORM_WIDTH.min(cx.viewport().width - 2.0 * GUTTER).max(0.0);
        let brand = HStack::new((
            gate.icon.get().map(Icon::new),
            Text::new(gate.title.clone()).font_weight(Weight::SEMIBOLD),
        ))
        .spacing(10.0)
        .align(Align::Center);
        let note = gate
            .note
            .borrow()
            .clone()
            .map(|note| Text::new(note).style(TextStyle::Caption).foreground(Semantic::InkMuted));
        // Keyed by the step, so a field of one does not take the focus and the caret of another.
        let card = Keyed::new(stage as u64, Card::new(form).padding(24.0).width(width));
        cx.child(
            &VStack::new((brand, card, note))
                .spacing(24.0)
                .justify(Justify::Center)
                .align(Align::Center)
                .grow(1.0),
        )
    }
}

#[derive(Clone)]
enum Room {
    Loading,
    Ready(Rc<AnyView>),
    Broken(String),
}

struct Inner {
    title: String,
    words: Words,
    client: RemoteClient,
    entities: Vec<EntityInfo>,
    make: Box<dyn Fn(&RemoteDatabase) -> App>,
    gate: SignInGate,
    room: State<Room>,
    /// The theme at the door, for the next person: the one before may have chosen another.
    door_theme: Cell<Option<Theme>>,
    /// The records of whoever is inside.
    inside: RefCell<Option<RemoteDatabase>>,
}

/// An application whose records are on a server: it asks who is there, reads what they can see, and
/// opens what `make` puts together over those records.
#[derive(Clone)]
pub struct RemoteApp(Rc<Inner>);

impl std::fmt::Debug for RemoteApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteApp").field("title", &self.0.title).finish_non_exhaustive()
    }
}

impl RemoteApp {
    /// `make` gets the records and gives the application, with those records as its storage.
    pub fn view(
        title: impl Into<String>,
        language: Language,
        client: RemoteClient,
        entities: Vec<EntityInfo>,
        make: impl Fn(&RemoteDatabase) -> App + 'static,
    ) -> Result<impl View, ModelError> {
        let (texts, title) = (Texts::new(language), title.into());
        let mine = Self(Rc::new(Inner {
            words: Words::from_texts(&texts),
            gate: SignInGate::new(title.clone(), &texts, client.clone()),
            title,
            client,
            entities,
            make: Box::new(make),
            room: State::new(Room::Loading),
            door_theme: Cell::new(None),
            inside: RefCell::new(None),
        }));
        // The door knows the application only while it lasts, or the two would keep each other.
        let behind = Rc::downgrade(&mine.0);
        let left = behind.clone();
        let _ = mine
            .0
            .gate
            .clone()
            .on_entered(move |signed| {
                if let Some(inner) = behind.upgrade() {
                    Self(inner).open(signed);
                }
            })
            .on_session_over(move || {
                if let Some(records) = left.upgrade().and_then(|inner| inner.inside.borrow_mut().take()) {
                    records.forget();
                }
                None
            });
        Ok(Localized::new(Labels::from_texts(&texts), mine))
    }

    fn open(&self, signed: SignedIn) {
        let inner = &self.0;
        inner.room.set(Room::Loading);
        let database = match RemoteDatabase::new(inner.client.clone(), inner.entities.clone()) {
            Ok(database) => database,
            Err(error) => {
                inner.room.set(Room::Broken(error.to_string()));
                return;
            }
        };
        database.denied_message(inner.words.access_denied.clone());
        let (mine, loaded) = (self.clone(), database.clone());
        database.load(move |result| {
            if let Err(why) = result {
                mine.0.room.set(Room::Broken(why));
                return;
            }
            let settings = RemoteSettings::new(mine.0.client.clone());
            let (keeping, reading) = (settings.clone(), mine.clone());
            settings.load(
                vec!["theme".to_owned()],
                Box::new(move || reading.enter(&loaded, keeping, signed.name)),
            );
        });
    }

    fn enter(&self, loaded: &RemoteDatabase, settings: RemoteSettings, name: String) {
        *self.0.inside.borrow_mut() = Some(loaded.clone());
        let back = self.clone();
        let watching = loaded.clone();
        let app = (self.0.make)(loaded).settings(settings).signed_in_remotely(name, move || {
            if let Some(records) = back.0.inside.borrow_mut().take() {
                records.forget();
            }
            back.0.gate.sign_out();
        });
        let app = app.with_session(move |session: &Session| {
            let changed = session.clone();
            watching.on_changed(move || changed.records_changed());
            let told = session.clone();
            watching.on_problem(move |why| told.show_message(Message::new(why, MessageKind::Error)));
        });
        match app.build() {
            Ok(view) => self.0.room.set(Room::Ready(Rc::new(view))),
            Err(error) => self.0.room.set(Room::Broken(error.to_string())),
        }
    }
}

fn centered(content: impl View + 'static) -> impl View {
    HStack::new((content,)).justify(Justify::Center).align(Align::Center).grow(1.0)
}

impl View for RemoteApp {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let inner = &self.0;
        let at_door = !inner.gate.inside();
        match inner.door_theme.get() {
            None => inner.door_theme.set(Some(*cx.theme())),
            Some(door) if at_door && *cx.theme() != door => {
                cx.theme_state().set(door);
            }
            Some(_) => {}
        }
        if at_door {
            return cx.child(&inner.gate);
        }
        match inner.room.get() {
            Room::Ready(view) => view.build(cx),
            Room::Loading => cx.child(&centered(Spinner::new())),
            Room::Broken(why) => cx.child(&centered(
                Card::new(
                    VStack::new((
                        Text::new(inner.title.clone()).style(TextStyle::Title),
                        Alert::message(why).tone(Tone::Danger),
                    ))
                    .spacing(12.0)
                    .align(Align::Stretch),
                )
                .padding(24.0)
                .width(FORM_WIDTH),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Strength, strength_of, tidy_code};

    #[test]
    fn a_code_is_the_same_however_it_was_pasted() {
        for pasted in ["7KQX-M2PD", " 7kqx m2pd ", "7KQXM2PD"] {
            assert_eq!(tidy_code(pasted), "7KQX-M2PD");
        }
        assert_eq!(tidy_code("7kq"), "7KQ", "half of one is left to who types it");
    }

    #[test]
    fn a_password_is_as_strong_as_it_is_long_and_mixed() {
        assert_eq!(strength_of("abc1"), Strength::Weak);
        assert_eq!(strength_of("aaaaaaaaaa"), Strength::Weak);
        assert_eq!(strength_of("gaivota1"), Strength::Fair);
        assert_eq!(strength_of("Gaivota-1984"), Strength::Good);
        assert_eq!(strength_of("mel garfo ponte azul"), Strength::Good);
    }
}
