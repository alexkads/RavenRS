//! `Chat` and `FloatingPanel`.
#![allow(clippy::expect_used, reason = "test helpers fail loudly")]

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs_core::{AccessAction, Event, Key, Modifiers, Point, PointerButton, Role, Size};
use ravenrs_reactive::State;
use ravenrs_style::Theme;
use ravenrs_widgets::*;

fn running(root: impl View + 'static) -> Ui {
    let mut ui = Ui::new(root, Theme::raven_light());
    ui.set_viewport(Size::new(900.0, 700.0), 1.0);
    ui.update();
    ui
}

fn says(ui: &mut Ui, wanted: &str) -> bool {
    ui.access_tree().nodes.iter().any(|n| n.name.as_deref().is_some_and(|name| name.starts_with(wanted)))
}

fn click(ui: &mut Ui, name: &str) {
    let tree = ui.access_tree();
    let id = tree
        .nodes
        .iter()
        .find(|n| n.name.as_deref() == Some(name) && n.role == Role::Button)
        .unwrap_or_else(|| panic!("no button {name}"))
        .id;
    ui.perform_action(id, AccessAction::Click);
    ui.update();
}

fn press(ui: &mut Ui, key: Key) {
    ui.handle_event(&Event::KeyDown { key, modifiers: Modifiers::default() });
    ui.update();
}

fn write(ui: &mut Ui, text: &str) {
    let tree = ui.access_tree();
    let field = tree.nodes.iter().find(|n| n.role == Role::TextInput).expect("the field").id;
    ui.perform_action(field, AccessAction::Focus);
    ui.update();
    for letter in text.chars() {
        press(ui, Key::Character(letter.to_string()));
    }
}

type Running = (Ui, State<Vec<ChatMessage>>, Rc<RefCell<Vec<String>>>);

fn chat() -> Running {
    let messages = State::new(Vec::<ChatMessage>::new());
    let sent = Rc::new(RefCell::new(Vec::new()));
    let (seen, answers) = (sent.clone(), messages.clone());
    let view =
        Chat::new(messages.binding()).intro("Ask me").examples(["How do I start?"]).on_send(move |text| {
            seen.borrow_mut().push(text);
            answers.update(|all| all.push(ChatMessage::assistant("An answer")));
        });
    (running(VStack::new((view,)).height(500.0)), messages, sent)
}

#[test]
fn it_offers_examples_until_the_first_message() {
    let (mut ui, _, sent) = chat();
    assert!(says(&mut ui, "Ask me"));
    click(&mut ui, "How do I start?");
    assert_eq!(*sent.borrow(), ["How do I start?"]);
    assert!(!says(&mut ui, "Ask me"), "the conversation takes its place");
    assert!(says(&mut ui, "An answer"));
}

#[test]
fn enter_sends_what_was_written_and_empties_the_field() {
    let (mut ui, messages, sent) = chat();
    write(&mut ui, " oi ");
    press(&mut ui, Key::Enter);
    assert_eq!(*sent.borrow(), ["oi"], "without the spaces around it");
    let all = messages.get();
    assert_eq!(all.len(), 2);
    assert_eq!((all[0].author(), all[0].text().as_str()), (ChatAuthor::Person, "oi"));
    assert_eq!((all[1].author(), all[1].text().as_str()), (ChatAuthor::Assistant, "An answer"));
    press(&mut ui, Key::Enter);
    assert_eq!(sent.borrow().len(), 1, "an empty field sends nothing");
}

#[test]
fn the_send_button_sends_too() {
    let (mut ui, _, sent) = chat();
    write(&mut ui, "oi");
    click(&mut ui, "Send");
    assert_eq!(*sent.borrow(), ["oi"]);
}

#[test]
fn a_message_shows_its_card() {
    let messages = State::new(vec![ChatMessage::assistant("Look").card(|| Box::new(Button::new("Open it")))]);
    let mut ui = running(VStack::new((Chat::new(messages.binding()),)).height(500.0));
    assert!(says(&mut ui, "Open it"));
}

#[test]
fn an_answer_is_announced() {
    let (mut ui, _, _) = chat();
    click(&mut ui, "How do I start?");
    assert!(ui.access_tree().nodes.iter().any(|n| n.role == Role::Status));
}

fn panel(open: &State<bool>) -> Ui {
    running(FloatingPanel::new(open.binding(), "Assistant", || Box::new(Text::new("Inside"))))
}

#[test]
fn the_panel_starts_closed_and_its_button_opens_and_closes_it() {
    let open = State::new(false);
    let mut ui = panel(&open);
    assert!(!says(&mut ui, "Inside"));
    click(&mut ui, "Assistant");
    assert!(open.get());
    assert!(says(&mut ui, "Inside"));
    click(&mut ui, "Close");
    assert!(!open.get());
    assert!(!says(&mut ui, "Inside"));
}

#[test]
fn escape_closes_the_panel() {
    let open = State::new(true);
    let mut ui = panel(&open);
    assert!(says(&mut ui, "Inside"));
    press(&mut ui, Key::Escape);
    assert!(!open.get());
}

#[test]
fn the_app_behind_the_panel_stays_usable() {
    let open = State::new(true);
    let clicks = State::new(0);
    let counted = clicks.clone();
    let view = VStack::new((
        Button::new("Behind").on_click(move || counted.update(|n| *n += 1)),
        FloatingPanel::new(open.binding(), "Assistant", || Box::new(Text::new("Inside"))),
    ));
    let mut ui = running(view);
    click(&mut ui, "Behind");
    assert_eq!(clicks.get(), 1);
    assert!(open.get());
}

/// Where the sphere is in each corner of the 900 by 700 window of these tests.
const BOTTOM_RIGHT: Point = Point::new(866.0, 666.0);
const TOP_LEFT: Point = Point::new(34.0, 34.0);

fn pointer(ui: &mut Ui, event: Event) {
    ui.handle_event(&event);
    ui.update();
}

fn drag(ui: &mut Ui, from: Point, to: Point) {
    pointer(ui, Event::PointerMove { position: from });
    pointer(ui, Event::PointerDown { position: from, button: PointerButton::Primary });
    let middle = Point::new((from.x + to.x) / 2.0, (from.y + to.y) / 2.0);
    pointer(ui, Event::PointerMove { position: middle });
    pointer(ui, Event::PointerMove { position: to });
    pointer(ui, Event::PointerUp { position: to, button: PointerButton::Primary });
}

fn click_at(ui: &mut Ui, at: Point) {
    pointer(ui, Event::PointerMove { position: at });
    pointer(ui, Event::PointerDown { position: at, button: PointerButton::Primary });
    pointer(ui, Event::PointerUp { position: at, button: PointerButton::Primary });
}

#[test]
fn the_sphere_opens_with_a_click_where_it_rests() {
    let open = State::new(false);
    let mut ui = panel(&open);
    click_at(&mut ui, BOTTOM_RIGHT);
    assert!(open.get());
}

#[test]
fn dragging_the_sphere_sends_it_to_the_nearest_corner_without_opening_it() {
    let open = State::new(false);
    let mut ui = panel(&open);
    drag(&mut ui, BOTTOM_RIGHT, Point::new(200.0, 150.0));
    assert!(!open.get(), "a drag is not a click");
    click_at(&mut ui, BOTTOM_RIGHT);
    assert!(!open.get(), "it left this corner");
    click_at(&mut ui, TOP_LEFT);
    assert!(open.get(), "and rests in this one");
}

#[test]
fn arrow_keys_send_the_focused_sphere_to_another_corner() {
    let open = State::new(false);
    let mut ui = panel(&open);
    let tree = ui.access_tree();
    let sphere = tree.nodes.iter().find(|n| n.name.as_deref() == Some("Assistant")).expect("sphere").id;
    ui.perform_action(sphere, AccessAction::Focus);
    ui.update();
    press(&mut ui, Key::ArrowLeft);
    press(&mut ui, Key::ArrowUp);
    click_at(&mut ui, TOP_LEFT);
    assert!(open.get());
}

#[test]
fn the_panel_opens_toward_the_middle_from_any_corner() {
    let open = State::new(false);
    let mut ui = panel(&open);
    drag(&mut ui, BOTTOM_RIGHT, Point::new(200.0, 150.0));
    click_at(&mut ui, TOP_LEFT);
    assert!(says(&mut ui, "Inside"));
    click_at(&mut ui, TOP_LEFT);
    assert!(!open.get(), "the sphere stays where it was and closes it");
}

#[test]
fn the_sphere_asks_for_no_frames_until_the_pointer_is_on_it() {
    let open = State::new(false);
    let mut ui = panel(&open);
    ui.set_time(1.0);
    ui.update();
    assert_eq!(ui.next_wake(), None, "still, it sleeps");
    assert!(!ui.needs_redraw());
    pointer(&mut ui, Event::PointerMove { position: BOTTOM_RIGHT });
    ui.set_time(2.0);
    assert!(ui.needs_redraw(), "the pointer wakes it");
    pointer(&mut ui, Event::PointerMove { position: Point::new(100.0, 100.0) });
    for second in [3.0, 4.0] {
        ui.set_time(second);
        ui.update();
    }
    assert!(!ui.needs_redraw(), "and it sleeps again");
}

#[test]
fn an_answer_can_arrive_while_it_is_written() {
    let text = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let messages = State::new(vec![ChatMessage::assistant_writing(text.clone())]);
    let mut ui = running(VStack::new((Chat::new(messages.binding()),)).height(500.0));
    assert!(ui.access_tree().nodes.iter().any(|n| n.role == Role::ProgressIndicator), "on its way");
    text.lock().expect("text").push_str("Almost there");
    ui.ui_waker().wake();
    ui.update();
    assert!(says(&mut ui, "Almost there"));
}

#[test]
fn an_answer_can_be_heard_when_someone_listens() {
    struct Listening(State<Vec<ChatMessage>>, Rc<RefCell<Vec<String>>>);
    impl View for Listening {
        fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
            let heard = self.1.clone();
            cx.child(&Chat::new(self.0.binding()).on_listen(move |text| heard.borrow_mut().push(text)))
        }
    }
    let messages = State::new(vec![ChatMessage::person("Oi"), ChatMessage::assistant("Olá!")]);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let mut ui = running(Listening(messages, heard.clone()));
    let tree = ui.access_tree();
    let listen: Vec<_> = tree.nodes.iter().filter(|node| node.name.as_deref() == Some("Listen")).collect();
    assert_eq!(listen.len(), 1, "only the answer can be heard");
    ui.perform_action(listen[0].id, AccessAction::Click);
    ui.update();
    assert_eq!(*heard.borrow(), ["Olá!"]);
}

/// A page with a select and a dialog, and the panel built after them.
struct PageWithPanel {
    panel_open: State<bool>,
    chosen: State<usize>,
    dialog_open: State<bool>,
    messages: State<Vec<ChatMessage>>,
}

impl View for PageWithPanel {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let messages = self.messages.clone();
        let page = VStack::new((
            Select::new(self.chosen.binding(), ["First", "Second"]).label("Choice"),
            Dialog::new(self.dialog_open.binding(), "Form").content(Text::new("In the form")),
            FloatingPanel::new(self.panel_open.binding(), "Assistant", move || {
                Box::new(Chat::new(messages.binding()).placeholder("Ask"))
            }),
        ));
        cx.child(&page)
    }
}

fn page_with_panel() -> (Ui, State<bool>, State<bool>) {
    let page = PageWithPanel {
        panel_open: State::new(true),
        chosen: State::new(0),
        dialog_open: State::new(false),
        messages: State::new(Vec::new()),
    };
    let (panel, dialog) = (page.panel_open.clone(), page.dialog_open.clone());
    (running(page), panel, dialog)
}

fn place_of(ui: &mut Ui, name: &str) -> Option<usize> {
    ui.access_tree().nodes.iter().position(|node| node.name.as_deref() == Some(name))
}

fn open_choice(ui: &mut Ui) {
    let tree = ui.access_tree();
    let select = tree.nodes.iter().find(|node| node.role == Role::ComboBox).expect("the select").id;
    ui.perform_action(select, AccessAction::Click);
    ui.update();
}

#[test]
fn a_menu_opens_above_the_panel_built_after_it() {
    let (mut ui, _, _) = page_with_panel();
    open_choice(&mut ui);
    let close = place_of(&mut ui, "Close").expect("the panel");
    let option = place_of(&mut ui, "Second").expect("the option");
    assert!(close < option, "the menu is above the panel");
}

#[test]
fn opening_a_menu_keeps_what_is_written_in_the_panel() {
    let (mut ui, _, _) = page_with_panel();
    write(&mut ui, "half a question");
    assert!(says(&mut ui, "half a question") || field_says(&mut ui, "half a question"));
    open_choice(&mut ui);
    assert!(field_says(&mut ui, "half a question"), "the panel kept its state");
}

#[test]
fn escape_closes_the_menu_before_the_panel() {
    let (mut ui, panel, _) = page_with_panel();
    open_choice(&mut ui);
    assert!(place_of(&mut ui, "Second").is_some());
    press(&mut ui, Key::Escape);
    assert!(place_of(&mut ui, "Second").is_none(), "the menu closed");
    assert!(panel.get(), "the panel stayed");
    press(&mut ui, Key::Escape);
    assert!(!panel.get(), "and then the panel closes");
}

#[test]
fn a_dialog_covers_the_panel() {
    let (mut ui, panel, dialog) = page_with_panel();
    dialog.set(true);
    ui.update();
    assert!(says(&mut ui, "In the form"));
    assert_eq!(place_of(&mut ui, "Assistant"), None, "what is behind a dialog cannot be reached");
    assert!(panel.get(), "and stays open behind it");
}

fn field_says(ui: &mut Ui, wanted: &str) -> bool {
    ui.access_tree()
        .nodes
        .iter()
        .any(|node| node.role == Role::TextInput && node.value.as_deref() == Some(wanted))
}

#[test]
fn while_an_answer_is_on_its_way_nothing_is_sent() {
    struct Busy(State<Vec<ChatMessage>>, State<bool>, Rc<RefCell<Vec<String>>>);
    impl View for Busy {
        fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
            let sent = self.2.clone();
            cx.child(
                &Chat::new(self.0.binding())
                    .busy(self.1.get())
                    .on_send(move |text| sent.borrow_mut().push(text)),
            )
        }
    }
    let busy = State::new(true);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let mut ui = running(Busy(State::new(Vec::new()), busy.clone(), sent.clone()));
    write(&mut ui, "Oi");
    press(&mut ui, Key::Enter);
    assert!(sent.borrow().is_empty(), "it waits");
    assert!(field_says(&mut ui, "Oi"), "and what was written stays");
    busy.set(false);
    ui.update();
    press(&mut ui, Key::Enter);
    assert_eq!(*sent.borrow(), ["Oi"]);
}

/// A chat with an answer on its way, that counts how many times it was told to stop (#565).
struct Stoppable {
    busy: State<bool>,
    stops: Rc<RefCell<u32>>,
}

impl View for Stoppable {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let messages = cx.use_state(|| vec![ChatMessage::person("Oi")]);
        let stops = self.stops.clone();
        cx.child(
            &Chat::new(messages.binding()).busy(self.busy.get()).on_stop(move || *stops.borrow_mut() += 1),
        )
    }
}

fn stoppable() -> (Ui, State<bool>, Rc<RefCell<u32>>) {
    let (busy, stops) = (State::new(true), Rc::new(RefCell::new(0)));
    (running(Stoppable { busy: busy.clone(), stops: stops.clone() }), busy, stops)
}

fn has_button(ui: &mut Ui, name: &str) -> bool {
    ui.access_tree().find(Role::Button, name).is_some()
}

#[test]
fn the_button_interrupts_an_answer_on_its_way_and_goes_when_it_is_over() {
    let (mut ui, busy, stops) = stoppable();
    assert!(has_button(&mut ui, "Stop answering"), "screen readers hear its name");
    assert!(!has_button(&mut ui, "Send"), "it takes the place of the one that sends");
    click(&mut ui, "Stop answering");
    assert_eq!(*stops.borrow(), 1, "told once");
    assert!(has_button(&mut ui, "Stop answering"), "the app is who ends the answer");
    busy.set(false);
    ui.update();
    assert!(!has_button(&mut ui, "Stop answering"));
    assert!(has_button(&mut ui, "Send"));
}

#[test]
fn escape_interrupts_an_answer_on_its_way_and_nothing_else() {
    // From the field, with nothing focused, and from the button.
    for focused in [Some(Role::TextInput), None, Some(Role::Button)] {
        let (mut ui, busy, stops) = stoppable();
        if let Some(role) = focused {
            let tree = ui.access_tree();
            let id = tree.nodes.iter().find(|n| n.role == role).expect("the control").id;
            ui.perform_action(id, AccessAction::Focus);
            ui.update();
        }
        press(&mut ui, Key::Escape);
        assert_eq!(*stops.borrow(), 1, "told once, from {focused:?}");
        busy.set(false);
        ui.update();
        press(&mut ui, Key::Escape);
        assert_eq!(*stops.borrow(), 1, "no answer to interrupt, from {focused:?}");
    }
}

#[test]
fn escape_interrupts_the_answer_before_it_closes_the_panel_around_the_chat() {
    let (busy, stops, open) = (State::new(true), Rc::new(RefCell::new(0)), State::new(true));
    let (waiting, count) = (busy.clone(), stops.clone());
    let panel = FloatingPanel::new(open.binding(), "Assistant", move || {
        Box::new(Stoppable { busy: waiting.clone(), stops: count.clone() })
    });
    let mut ui = running(panel);
    write(&mut ui, "a");
    press(&mut ui, Key::Escape);
    assert_eq!((*stops.borrow(), open.get()), (1, true));
    busy.set(false);
    ui.update();
    press(&mut ui, Key::Escape);
    assert_eq!((*stops.borrow(), open.get()), (1, false), "with no answer, Escape is the panel's");
}

#[test]
fn a_message_being_written_can_be_interrupted_too() {
    let text = std::sync::Arc::new(std::sync::Mutex::new("Almost".to_owned()));
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let messages =
        State::new(vec![ChatMessage::assistant_writing(text).when_done(done.clone(), |_whole| {})]);
    let ended = done.clone();
    let chat = Chat::new(messages.binding())
        .on_stop(move || ended.store(true, std::sync::atomic::Ordering::Release));
    let mut ui = running(VStack::new((chat,)).height(500.0));
    click(&mut ui, "Stop answering");
    ui.ui_waker().wake();
    ui.update();
    assert!(has_button(&mut ui, "Send"), "its writer stopped, and the chat sends again");
}

/// Whether something says exactly `wanted`.
fn says_exactly(ui: &mut Ui, wanted: &str) -> bool {
    ui.access_tree().nodes.iter().any(|n| n.name.as_deref() == Some(wanted))
}

/// Where the text `wanted` shows, by its left edge.
fn left_of(ui: &mut Ui, wanted: &str) -> f32 {
    ui.access_tree()
        .nodes
        .iter()
        .find(|n| n.name.as_deref() == Some(wanted))
        .unwrap_or_else(|| panic!("no {wanted}"))
        .bounds
        .x()
}

fn team_and_customer() -> State<Vec<ChatMessage>> {
    State::new(vec![
        ChatMessage::from("cliente", "Oi, quero ver as fotos"),
        ChatMessage::from("bot", "Aqui está o link da galeria"),
        ChatMessage::system("Ana assumiu · bot pausado"),
        ChatMessage::from("ana", "Oi! Já separei as suas"),
    ])
}

fn people() -> Vec<ChatParticipant> {
    vec![
        ChatParticipant::new("cliente", "Maria"),
        ChatParticipant::new("bot", "Bot da sessão"),
        ChatParticipant::new("ana", "Ana"),
    ]
}

#[test]
fn the_viewer_writes_on_the_right_whoever_it_is() {
    let messages = team_and_customer();
    let phone = Chat::new(messages.binding()).participants(people()).viewer("cliente");
    let inbox = Chat::new(messages.binding()).participants(people()).viewer("ana");
    let mut phone = running(phone);
    let mut inbox = running(inbox);
    let (customer, team) = ("Oi, quero ver as fotos", "Oi! Já separei as suas");
    assert!(
        left_of(&mut phone, customer) > left_of(&mut phone, team),
        "on the phone the customer is on the right"
    );
    assert!(left_of(&mut inbox, customer) < left_of(&mut inbox, team), "in the inbox Ana is on the right");
    // The others are named over their messages; the viewer is not.
    assert!(says_exactly(&mut inbox, "Maria") && says_exactly(&mut inbox, "Bot da sessão"));
    assert!(!says_exactly(&mut inbox, "Ana"), "the viewer is not named over their own messages");
    assert!(says_exactly(&mut phone, "Ana"));
    // A line of the conversation is said as it is, without a bubble or a name.
    assert!(says(&mut inbox, "Ana assumiu · bot pausado"));
}

#[test]
fn a_run_of_messages_names_its_writer_once() {
    let messages = State::new(vec![
        ChatMessage::from("cliente", "Primeira"),
        ChatMessage::from("cliente", "Segunda"),
        ChatMessage::from("ana", "Resposta"),
        ChatMessage::from("cliente", "Terceira"),
    ]);
    let mut ui = running(Chat::new(messages.binding()).participants(people()).viewer("ana"));
    let named = ui.access_tree().nodes.iter().filter(|n| n.name.as_deref() == Some("Maria")).count();
    // The avatar and the name say it at each run: two runs of Maria's.
    assert_eq!(named % 2, 0, "{named}");
    assert_eq!(named / 2, 2, "once per run, not per message");
}

#[test]
fn a_controlled_chat_leaves_the_messages_to_the_app() {
    let messages = State::new(Vec::<ChatMessage>::new());
    let sent = Rc::new(RefCell::new(Vec::new()));
    let (seen, kept) = (sent.clone(), messages.clone());
    let view = Chat::new(messages.binding()).viewer("ana").controlled(true).on_send(move |text| {
        seen.borrow_mut().push(text.clone());
        kept.update(|all| all.push(ChatMessage::from("ana", text)));
    });
    let mut ui = running(view);
    write(&mut ui, "Bom dia");
    press(&mut ui, Key::Enter);
    assert_eq!(*sent.borrow(), vec!["Bom dia".to_string()]);
    assert_eq!(messages.get().len(), 1, "only what the app added: the chat added nothing");
    assert_eq!(messages.get()[0].sender(), "ana");
}

#[test]
fn without_participants_the_two_authors_stay_as_they_were() {
    let messages = State::new(vec![ChatMessage::person("Pergunta"), ChatMessage::assistant("Resposta")]);
    let mut ui = running(Chat::new(messages.binding()));
    assert!(left_of(&mut ui, "Pergunta") > left_of(&mut ui, "Resposta"));
    assert_eq!(messages.get()[0].sender(), "person");
    assert_eq!(messages.get()[1].sender(), "assistant");
}

#[test]
fn a_note_of_the_team_says_so() {
    let messages = State::new(vec![ChatMessage::from("ana", "Cliente pediu desconto").internal()]);
    let mut ui = running(Chat::new(messages.binding()).participants(people()).viewer("ana"));
    assert!(says(&mut ui, "Internal note"));
    assert!(says(&mut ui, "Cliente pediu desconto"));
}

#[test]
fn a_receipt_is_said_and_a_failed_message_can_go_again() {
    let messages = State::new(vec![
        ChatMessage::from("ana", "Chegou?").receipt(ChatReceipt::Read),
        ChatMessage::from("ana", "E esta?").receipt(ChatReceipt::Failed),
    ]);
    let retried = Rc::new(RefCell::new(Vec::new()));
    let seen = retried.clone();
    let view =
        Chat::new(messages.binding()).viewer("ana").on_retry(move |index| seen.borrow_mut().push(index));
    let mut ui = running(view);
    assert!(says(&mut ui, "Read"));
    assert!(says(&mut ui, "Not sent"));
    click(&mut ui, "Try again");
    assert_eq!(*retried.borrow(), vec![1], "the place of the failed message");
}

#[test]
fn without_on_retry_a_failed_message_offers_nothing() {
    let messages = State::new(vec![ChatMessage::from("ana", "E esta?").receipt(ChatReceipt::Failed)]);
    let mut ui = running(Chat::new(messages.binding()).viewer("ana"));
    assert!(says(&mut ui, "Not sent"));
    assert!(!says(&mut ui, "Try again"));
}
