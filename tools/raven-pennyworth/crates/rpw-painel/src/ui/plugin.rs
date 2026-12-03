//! The screens the plugins on put in the panel (P-00, #884): a page of the menu, or a tab on the
//! page of a build. Each piece shows the JSON of its route: a list of records in a grid, a record
//! as rows of name and value, or a deck of cards, each with its state, its numbers and its menu.
//!
//! A page acts too (#1217): its buttons and the menus of its cards are the `actions` the plugin says, each
//! a route with a question or a short form before it. It reads its routes again when an event it names
//! comes by the live channel, and every few seconds, with no flash: what is there stays until the answer.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use ravenrs::prelude::*;
use serde_json::{Value as Json, json};

use super::{Pagina, S, escaped, nada};
use crate::texto;

/// Every how many seconds a page that says it is live reads again.
const AGAIN: f64 = 10.0;
/// Below this width of the window the cards go in one column.
const TWO_CARDS: f32 = 1000.0;
/// When the morning of who pauses a machine overnight begins.
const TOMORROW: &str = "08:00";

impl S {
    /// Reads the routes of the page `name` of a plugin (of the build `build`, for a tab).
    pub(super) fn load_plugin_page(self: &Rc<Self>, name: &str, build: Option<(&str, u64)>) {
        let screens = self.screens.get();
        let Some(screen) = screens.as_array().into_iter().flatten().find(|sc| sc["name"] == name) else {
            return;
        };
        for source in sources(screen, build) {
            self.load_source(&source);
        }
    }

    /// Reads `source` and keeps its JSON for the screens that show it.
    fn load_source(self: &Rc<Self>, source: &str) {
        let mut data = self.plugin_data.get();
        if !data.contains_key(source) {
            data.insert(source.to_owned(), Json::Null);
            self.plugin_data.set(data);
        }
        let key = source.to_owned();
        self.read(source, move |s, body| {
            let mut data = s.plugin_data.get();
            data.insert(key, body);
            s.plugin_data.set(data);
        });
    }
}

/// The routes of the pieces of `screen`, with `{job}` and `{number}` of `build` put in.
fn sources(screen: &Json, build: Option<(&str, u64)>) -> Vec<String> {
    screen["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["source"].as_str())
        .map(|source| match build {
            Some((job, number)) => {
                source.replace("{job}", &escaped(job)).replace("{number}", &number.to_string())
            }
            None => source.to_owned(),
        })
        .collect()
}

/// The icon called `name`, as `pause`.
pub(super) fn icon_named(name: &str) -> Option<IconName> {
    IconName::ALL.iter().copied().find(|icon| icon.name() == name)
}

/// The tone a plugin says.
fn tone_named(name: &Json) -> Tone {
    match name.as_str() {
        Some("accent") => Tone::Accent,
        Some("success") => Tone::Success,
        Some("warning") => Tone::Warning,
        Some("danger") => Tone::Danger,
        _ => Tone::Neutral,
    }
}

impl S {
    /// The routes of the page of a plugin are read again, with what is on the screen left there meanwhile.
    fn read_plugin_page_again(self: &Rc<Self>, name: &str) {
        self.load_plugin_page(name, None);
    }

    /// The live channel heard events of these `kinds`: the page `name` reads again when it is for one.
    pub(super) fn plugin_page_heard(self: &Rc<Self>, name: &str, kinds: &BTreeSet<String>) {
        let screens = self.screens.get();
        let screen = screens.as_array().into_iter().flatten().find(|sc| sc["name"] == name);
        let live = screen.and_then(|screen| screen["live"].as_array());
        if live.into_iter().flatten().filter_map(Json::as_str).any(|kind| kinds.contains(kind)) {
            self.read_plugin_page_again(name);
        }
    }

    /// A page that says it is live also reads again every [`AGAIN`]: the load of a machine is in no event.
    pub(super) fn poll_plugin_page(self: &Rc<Self>, cx: &mut BuildCx<'_>) {
        let Pagina::Plugin(name) = self.page.get() else { return };
        let screens = self.screens.get();
        let screen = screens.as_array().into_iter().flatten().find(|sc| sc["name"] == name.as_str());
        if screen.and_then(|screen| screen["live"].as_array()).is_none_or(Vec::is_empty) {
            return;
        }
        let now = cx.now();
        if now - self.screen_read.get() >= AGAIN {
            self.screen_read.set(now);
            self.read_plugin_page_again(&name);
        }
        cx.wake_at(self.screen_read.get() + AGAIN);
    }

    /// Whether whoever signed in sees `action`.
    fn sees(&self, action: &Json) -> bool {
        match action["need"].as_str() {
            Some("read") => true,
            Some("run") => self.runs(),
            _ => self.admin(),
        }
    }

    /// Does `action`, or asks first what it says to ask.
    fn act(self: &Rc<Self>, action: &Json) {
        match action["opens"].as_str() {
            Some("add-machine") => return super::maquinas::open(self, super::maquinas::BY_TAILNET),
            Some("schedule") => return super::maquinas::open_schedule(self),
            _ => {}
        }
        let ask = &action["ask"];
        let form = action["form"].as_array().is_some_and(|form| !form.is_empty());
        if !form && ask.is_null() {
            return self.perform(action, BTreeMap::new());
        }
        if !form && ask["warning"].is_null() {
            let (s, done) = (self.clone(), action.clone());
            let text = |key: &str| ask[key].as_str().unwrap_or_default().to_owned();
            let run = move || s.perform(&done, BTreeMap::new());
            if ask["danger"] == true {
                self.confirm.ask(text("title"), text("text"), text("button"), run);
            } else {
                self.confirm.ask_plainly(text("title"), text("text"), text("button"), run);
            }
            return;
        }
        // The hours of the form are counted from the clock of the server, read now.
        self.load_shell();
        self.action_error.set(String::new());
        self.action_values.set(BTreeMap::new());
        self.action.set(action.clone());
    }

    /// Sends `action` with what was filled in, and says how it went.
    fn perform(self: &Rc<Self>, action: &Json, filled: BTreeMap<String, Json>) {
        let mut body = action["body"].as_object().cloned().unwrap_or_default();
        body.extend(filled);
        let method = action["method"].as_str().unwrap_or("POST").to_owned();
        let route = action["route"].as_str().unwrap_or_default().to_owned();
        let (s, action) = (self.clone(), action.clone());
        self.client.send_json(&method, &route, &Json::Object(body), move |answer| {
            match answer {
                Ok((401, _)) => s.signed_in.set(false),
                Ok((status, said)) if (200..300).contains(&status) => s.performed(&action, &said),
                Ok((_, said)) => s.not_performed(super::said(&said)),
                Err(why) => s.not_performed(format!("O servidor não respondeu: {why}")),
            }
            s.wake();
        });
    }

    fn performed(self: &Rc<Self>, action: &Json, said: &Json) {
        self.action.set(Json::Null);
        let name = said["machine"].as_str().map(|name| format!("{name}: ")).unwrap_or_default();
        let words = said["words"].as_str().map(|words| format!("{name}{words}"));
        let done =
            action["done"].as_str().map(str::to_owned).or(words).unwrap_or_else(|| "Feito.".to_owned());
        let undo = &action["undo"];
        let extras = if undo.is_null() {
            ToastExtras::new()
        } else {
            let (s, undo) = (self.clone(), undo.clone());
            ToastExtras::new().action("Desfazer", move || s.perform(&undo, BTreeMap::new()))
        };
        self.toasts.show_with(done, "", Tone::Success, 8.0, extras);
        if let Pagina::Plugin(name) = self.page.get() {
            self.read_plugin_page_again(&name);
        }
        self.load_overview();
    }

    fn not_performed(&self, why: String) {
        // Said where the person is: in the form, when it is open.
        if self.action.get().is_null() {
            self.toasts.show("Não deu certo", why, Tone::Danger);
        } else {
            self.action_error.set(why);
        }
    }

    /// What is filled in the field `name` of the form open.
    fn filled(self: &Rc<Self>, name: &str) -> Binding<String> {
        let (read, write) = (self.action_values.clone(), self.action_values.clone());
        let (get, set) = (name.to_owned(), name.to_owned());
        Binding::new(
            move || read.get().get(&get).cloned().unwrap_or_default(),
            move |text: String| {
                write.update(|values| {
                    values.insert(set.clone(), text);
                })
            },
        )
    }
}

/// The choice of a field of [`until`](until_field): the index, and the hour typed.
fn until_of(s: &Rc<S>, field: &Json) -> (usize, String) {
    let name = field["name"].as_str().unwrap_or_default();
    let values = s.action_values.get();
    let index = values.get(name).and_then(|text| text.parse().ok()).unwrap_or(1);
    (index, values.get(&format!("{name}:clock")).cloned().unwrap_or_default())
}

/// How many minutes each choice of `field` is.
fn minutes_of(field: &Json) -> Vec<i64> {
    field["minutes"].as_array().into_iter().flatten().filter_map(Json::as_i64).collect()
}

/// Until when the form says, in words: "15:39", "08:00 de amanhã"; none while no hour was typed.
fn until_words(s: &Rc<S>, field: &Json) -> Option<String> {
    let minutes = minutes_of(field);
    let (index, clock) = until_of(s, field);
    let now = s.server.get()["now_ms"].as_i64().unwrap_or(0);
    match minutes.get(index) {
        Some(minutes) => Some(texto::clock(now + minutes * 60_000)),
        None if index == minutes.len() => (!clock.trim().is_empty()).then(|| clock.trim().to_owned()),
        None => Some(TOMORROW.to_owned()),
    }
}

/// The choice of until when: some numbers of minutes, an hour, or tomorrow morning.
fn until_field(s: &Rc<S>, field: &Json) -> AnyView {
    let name = field["name"].as_str().unwrap_or_default().to_owned();
    let minutes = minutes_of(field);
    let mut options: Vec<String> = minutes
        .iter()
        .map(|m| if m % 60 == 0 { format!("{} h", m / 60) } else { format!("{m} min") })
        .collect();
    options.extend(["Até um horário".to_owned(), format!("Até as {TOMORROW}")]);
    let chosen = s.filled(&name);
    let (read, write) = (s.clone(), chosen);
    let of = field.clone();
    let index =
        Binding::new(move || until_of(&read, &of).0, move |index: usize| write.set(index.to_string()));
    let label = field["label"].as_str().unwrap_or_default().to_owned();
    let clock: AnyView = if until_of(s, field).0 == minutes.len() {
        Box::new(
            TextField::new(s.filled(&format!("{name}:clock"))).placeholder("15:30").width(120.0).autofocus(),
        )
    } else {
        nada()
    };
    let hint = field["hint"].as_str().unwrap_or_default();
    let back = until_words(s, field).map(|at| format!("Volta às {at}. ")).unwrap_or_default();
    Box::new(
        VStack::new((
            FormField::new(label.clone(), SegmentedControl::new(index, options).label(label)),
            clock,
            Text::new(format!("{back}{hint}")).style(TextStyle::Caption).foreground(Semantic::InkMuted),
        ))
        .spacing(8.0)
        .align(Align::Stretch),
    )
}

/// What the form open sends, or the field that is missing.
fn body_of(s: &Rc<S>, action: &Json) -> Result<BTreeMap<String, Json>, String> {
    let values = s.action_values.get();
    let mut body = BTreeMap::new();
    for field in action["form"].as_array().into_iter().flatten() {
        let name = field["name"].as_str().unwrap_or_default();
        let text = values.get(name).map(|text| text.trim()).unwrap_or_default();
        match field["kind"].as_str() {
            Some("flag") => {
                body.insert(name.to_owned(), json!(text == "1"));
            }
            Some("until") => {
                let minutes = minutes_of(field);
                let (index, _) = until_of(s, field);
                match minutes.get(index) {
                    Some(minutes) => body.insert("minutes".to_owned(), json!(minutes)),
                    None => {
                        let at = until_words(s, field).ok_or("Escreva até que horas, como 15:30.")?;
                        body.insert("until".to_owned(), json!(at))
                    }
                };
            }
            Some("choice") => {
                let first = field["options"][0][0].as_str().unwrap_or_default();
                body.insert(name.to_owned(), json!(if text.is_empty() { first } else { text }));
            }
            _ if text.is_empty() => {}
            _ => {
                body.insert(name.to_owned(), json!(text));
            }
        }
    }
    Ok(body)
}

/// A field of the form of an action.
fn field_view(s: &Rc<S>, field: &Json) -> AnyView {
    let text = |key: &str| field[key].as_str().unwrap_or_default().to_owned();
    let (name, label, hint) = (text("name"), text("label"), text("hint"));
    let value = s.filled(&name);
    let hinted = |view: AnyView| -> AnyView {
        if hint.is_empty() {
            return view;
        }
        let hint = Text::new(hint.clone()).style(TextStyle::Caption).foreground(Semantic::InkMuted);
        Box::new(VStack::new((view, hint)).spacing(4.0).align(Align::Stretch))
    };
    match field["kind"].as_str() {
        Some("until") => until_field(s, field),
        Some("flag") => {
            let write = value.clone();
            let on = Binding::new(
                move || value.get() == "1",
                move |on: bool| write.set(if on { "1" } else { "" }.to_owned()),
            );
            hinted(Box::new(Checkbox::new(label, on)))
        }
        Some("choice") => {
            let options: Vec<(String, String)> =
                serde_json::from_value(field["options"].clone()).unwrap_or_default();
            let (keys, write) = (options.clone(), value.clone());
            let find = options.clone();
            let index = Binding::new(
                move || find.iter().position(|(key, _)| *key == value.get()).unwrap_or(0),
                move |index: usize| {
                    write.set(keys.get(index).map(|(key, _)| key.clone()).unwrap_or_default())
                },
            );
            let words: Vec<String> = options.into_iter().map(|(_, words)| words).collect();
            hinted(Box::new(FormField::new(label.clone(), Select::new(index, words).label(label).fill())))
        }
        _ => {
            let id = format!("campo:{label}");
            hinted(Box::new(FormField::new(label, TextField::new(value).test_id(id))))
        }
    }
}

/// The dialog of the action open: what it does, its form and its button.
pub(super) fn action_dialog(s: &Rc<S>) -> AnyView {
    let action = s.action.get();
    if action.is_null() {
        return nada();
    }
    let ask = &action["ask"];
    let text = |key: &str| ask[key].as_str().unwrap_or_default().to_owned();
    let fields: Vec<&Json> = action["form"].as_array().into_iter().flatten().collect();
    let until = fields.iter().find(|field| field["kind"] == "until").and_then(|field| until_words(s, field));
    let values = s.action_values.get();
    let turned = fields.iter().find_map(|field| {
        let on = values.get(field["name"].as_str()?).is_some_and(|value| value == "1");
        field["button"].as_str().filter(|_| on).map(str::to_owned)
    });
    let danger = ask["danger"] == true || turned.is_some();
    let button = turned.unwrap_or_else(|| {
        let button = text("button");
        match until {
            Some(at) => button.replace("{until}", &at),
            None => button.replace(" até {until}", ""),
        }
    });
    let mut content: Vec<AnyView> = Vec::new();
    if let Some(warning) = ask["warning"].as_str() {
        content.push(Box::new(Alert::message(warning).tone(Tone::Warning)));
    }
    content.extend(fields.iter().map(|field| field_view(s, field)));
    let error = s.action_error.get();
    if !error.is_empty() {
        content.push(Box::new(Alert::message(error).tone(Tone::Danger)));
    }
    let close = s.clone();
    let open = {
        let (read, write) = (s.action.clone(), s.action.clone());
        Binding::new(
            move || !read.get().is_null(),
            move |open: bool| {
                if !open {
                    write.set(Json::Null);
                }
            },
        )
    };
    let run = {
        let (s, action) = (s.clone(), action.clone());
        move || match body_of(&s, &action) {
            Ok(body) => s.perform(&action, body),
            Err(why) => s.action_error.set(why),
        }
    };
    Box::new(
        Dialog::new(open, text("title"))
            .description(text("text"))
            .width(560.0)
            .content(VStack::new(content).spacing(16.0).align(Align::Stretch))
            .action(
                Button::new("Cancelar")
                    .style(ButtonStyle::Secondary)
                    .on_click(move || close.action.set(Json::Null)),
            )
            .action(
                Button::new(button)
                    .style(if danger { ButtonStyle::Danger } else { ButtonStyle::Primary })
                    .on_click(run),
            ),
    )
}

/// A button of `action`, or nothing for who may not do it.
fn action_button(s: &Rc<S>, action: &Json, primary: bool) -> Option<Button> {
    if !s.sees(action) {
        return None;
    }
    let mut button = Button::new(action["label"].as_str().unwrap_or_default());
    if let Some(icon) = action["icon"].as_str().and_then(icon_named) {
        button = button.icon(icon);
    }
    if !primary {
        button = button.style(ButtonStyle::Secondary);
    }
    let (s, action) = (s.clone(), action.clone());
    Some(button.on_click(move || s.act(&action)))
}

/// The cards of a deck: the filters with how many each has, the search, and the cards in two columns, or
/// one in a narrow window.
fn deck_view(s: &Rc<S>, deck: &Json) -> AnyView {
    let none = Vec::new();
    let cards = deck["cards"].as_array().unwrap_or(&none);
    if let (true, Some(title)) = (cards.is_empty(), deck["empty"][0].as_str()) {
        let mut empty = EmptyState::new(title).icon(IconName::Monitor);
        if let Some(text) = deck["empty"][1].as_str() {
            empty = empty.description(text);
        }
        return Box::new(empty);
    }
    let filters: Vec<(&str, &str)> = deck["filters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|filter| Some((filter["key"].as_str()?, filter["label"].as_str()?)))
        .collect();
    let mut options = vec![format!("Todas {}", cards.len())];
    options.extend(filters.iter().map(|(key, label)| {
        format!("{label} {}", cards.iter().filter(|card| card["group"] == *key).count())
    }));
    let chosen = s.cards_filter.get().checked_sub(1).and_then(|at| filters.get(at)).map(|(key, _)| *key);
    let query = s.cards_query.get().trim().to_lowercase();
    let shown = cards.iter().filter(|card| chosen.is_none_or(|key| card["group"] == key)).filter(|card| {
        let tags = card["tags"].as_array().into_iter().flatten();
        let mut words = tags.chain([&card["name"], &card["subtitle"]]).filter_map(Json::as_str);
        query.is_empty() || words.any(|word| word.to_lowercase().contains(&query))
    });
    let shown: Vec<AnyView> = shown.map(|card| card_view(s, card)).collect();
    let grid: AnyView = if shown.is_empty() {
        Box::new(Text::new("Nenhuma com este filtro.").foreground(Semantic::InkMuted))
    } else {
        Box::new(Grid::new(if s.width.get() < TWO_CARDS { 1 } else { 2 }, shown).spacing(16.0))
    };
    let search = TextField::new(s.cards_query.binding())
        .placeholder("Buscar por nome ou rótulo")
        .icon(IconName::Search)
        .clearable();
    let filter = SegmentedControl::new(s.cards_filter.binding(), options).label("Filtrar");
    let top: AnyView = if s.phone() {
        Box::new(VStack::new((filter, search)).spacing(12.0).align(Align::Stretch))
    } else {
        Box::new(HStack::new((filter, Spacer::new(), search.width(240.0))).spacing(16.0).align(Align::Center))
    };
    Box::new(VStack::new((top, grid)).spacing(16.0).align(Align::Stretch))
}

/// A line of a card, whose build opens.
fn line_view(s: &Rc<S>, line: &Json) -> AnyView {
    let text = line["text"].as_str().unwrap_or_default().to_owned();
    let strong = line["strong"] == true;
    let mut said = Text::new(text).style(TextStyle::Callout);
    if line["mono"] == true {
        said = said.mono().truncate();
    }
    said = if strong { said.font_weight(Weight::SEMIBOLD) } else { said.foreground(Semantic::InkMuted) };
    let mut parts: Vec<AnyView> = Vec::new();
    if let Some(icon) = line["icon"].as_str().and_then(icon_named) {
        parts.push(Box::new(Icon::new(icon).size(14.0).color(Semantic::InkMuted)));
    }
    if let (Some(job), Some(number)) = (line["build"][0].as_str(), line["build"][1].as_u64()) {
        let (s, job) = (s.clone(), job.to_owned());
        parts.push(Box::new(
            Button::new(format!("{} #{number}", job.replace('/', " · ")))
                .style(ButtonStyle::Ghost)
                .size(ButtonSize::Small)
                .on_click(move || s.go(Pagina::Build(job.clone(), number))),
        ));
    }
    if parts.is_empty() {
        return Box::new(said);
    }
    parts.push(Box::new(said));
    Box::new(HStack::new(parts).spacing(6.0).align(Align::Center))
}

/// One card: its name and state, what stands out, what it says, its numbers, how it went and its foot.
fn card_view(s: &Rc<S>, card: &Json) -> AnyView {
    let text = |key: &str| card[key].as_str().unwrap_or_default().to_owned();
    let name = text("name");
    let mark = &card["mark"];
    let mut badge = Badge::new(mark["text"].as_str().unwrap_or_default()).tone(tone_named(&mark["tone"]));
    if let Some(icon) = mark["icon"].as_str().and_then(icon_named) {
        badge = badge.icon(icon);
    }
    let actions: Vec<&Json> =
        card["actions"].as_array().into_iter().flatten().filter(|action| s.sees(action)).collect();
    let menu: AnyView = if actions.is_empty() {
        nada()
    } else {
        let mut menu = DropdownMenu::new(format!("Ações de {name}"))
            .icon_only()
            .icon(IconName::Ellipsis)
            .style(ButtonStyle::Ghost);
        for action in actions {
            let mut entry = MenuItem::new(action["label"].as_str().unwrap_or_default());
            if let Some(icon) = action["icon"].as_str().and_then(icon_named) {
                entry = entry.icon(icon);
            }
            if action["ask"]["danger"] == true {
                entry = entry.destructive();
            }
            let (s, action) = (s.clone(), action.clone());
            menu = menu.item(entry.on_select(move || s.act(&action)));
        }
        Box::new(menu)
    };
    let icon = card["icon"].as_str().and_then(icon_named).unwrap_or(IconName::Monitor);
    let mut parts: Vec<AnyView> = vec![Box::new(
        HStack::new((
            IconTile::new(icon),
            VStack::new((
                Text::new(name.clone()).style(TextStyle::Headline),
                Text::new(text("subtitle"))
                    .style(TextStyle::Caption)
                    .foreground(Semantic::InkMuted)
                    .truncate(),
            ))
            .spacing(2.0)
            .align(Align::Stretch)
            .grow(1.0),
            badge,
            menu,
        ))
        .spacing(12.0)
        .align(Align::Center),
    )];
    if let (Some(title), Some(said)) = (card["notice"][0].as_str(), card["notice"][1].as_str()) {
        let alert = Alert::new(title, said).tone(Tone::Warning);
        let action = &card["notice"][2];
        parts.push(if action.is_null() || !s.sees(action) {
            Box::new(alert)
        } else {
            let (s, action) = (s.clone(), action.clone());
            Box::new(
                alert.action(action["label"].as_str().unwrap_or_default().to_owned(), move || s.act(&action)),
            )
        });
    }
    let lines: Vec<AnyView> =
        card["lines"].as_array().into_iter().flatten().map(|line| line_view(s, line)).collect();
    if !lines.is_empty() {
        parts.push(Box::new(VStack::new(lines).spacing(6.0).align(Align::Stretch)));
    }
    let meters: Vec<AnyView> = card["meters"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|meter| -> AnyView {
            let label = meter["label"].as_str().unwrap_or_default().to_owned();
            let value = meter["value"].as_str().unwrap_or_default().to_owned();
            let caption = HStack::new((
                Text::new(label).style(TextStyle::Caption).foreground(Semantic::InkMuted),
                Spacer::new(),
                Text::new(value).style(TextStyle::Caption),
            ));
            let bar: AnyView = match meter["part"].as_f64() {
                Some(part) => {
                    let tone = match tone_named(&meter["tone"]) {
                        Tone::Neutral => Tone::Accent,
                        tone => tone,
                    };
                    Box::new(ProgressBar::new(part as f32).tone(tone).height(6.0))
                }
                None => nada(),
            };
            Box::new(VStack::new((caption, bar)).spacing(4.0).align(Align::Stretch))
        })
        .collect();
    if !meters.is_empty() {
        parts.push(Box::new(Grid::new(2, meters).spacing(12.0)));
    }
    let points: Vec<f64> =
        card["trend"]["points"].as_array().into_iter().flatten().filter_map(Json::as_f64).collect();
    if points.len() > 1 {
        let label = card["trend"]["label"].as_str().unwrap_or_default().to_owned();
        parts.push(Box::new(
            VStack::new((
                Chart::new(ChartKind::Sparkline)
                    .series(label.clone(), points)
                    .height(36.0)
                    .hide_legend()
                    .alt(format!("{label} de {name}")),
                Text::new(label).style(TextStyle::Caption).foreground(Semantic::InkMuted),
            ))
            .spacing(4.0)
            .align(Align::Stretch),
        ));
    }
    let foot: Vec<&str> = card["foot"].as_array().into_iter().flatten().filter_map(Json::as_str).collect();
    if !foot.is_empty() {
        parts.push(Box::new(
            Text::new(foot.join(" · ")).style(TextStyle::Caption).foreground(Semantic::InkMuted),
        ));
    }
    Box::new(Card::new(VStack::new(parts).spacing(12.0).align(Align::Stretch)).padding(16.0))
}

/// The page `name` a plugin put in the menu.
pub(super) fn page(s: &Rc<S>, name: &str) -> AnyView {
    let screens = s.screens.get();
    let Some(screen) = screens.as_array().into_iter().flatten().find(|sc| sc["name"] == name).cloned() else {
        return Box::new(
            VStack::new((
                PageHeader::new("Página de plugin"),
                Alert::new("Esta página saiu", "O plugin que a punha foi desligado.").tone(Tone::Warning),
            ))
            .spacing(16.0)
            .padding(super::PAGE_PADDING)
            .align(Align::Stretch),
        );
    };
    let plugin = screen["plugin"].as_str().unwrap_or_default();
    // A page of cards says how they are; another one, whose it is.
    let data = s.plugin_data.get();
    let summary = sources(&screen, None).iter().find_map(|src| data.get(src)?["summary"].as_str());
    let mut header = PageHeader::new(screen["caption"].as_str().unwrap_or(name));
    header = match summary {
        Some(summary) => header.description(summary),
        None => header
            .description(format!("Página do plugin {plugin}. Desligado, ele sai do menu."))
            .badge(Badge::new(plugin.to_owned()).outline()),
    };
    let actions: Vec<&Json> = screen["actions"].as_array().into_iter().flatten().collect();
    for (n, action) in actions.iter().enumerate() {
        if let Some(button) = action_button(s, action, n + 1 == actions.len()) {
            header = header.action(button);
        }
    }
    Box::new(
        VStack::new((header, screen_view(s, &screen, None)))
            .spacing(24.0)
            .padding(super::PAGE_PADDING)
            .align(Align::Stretch)
            .grow(1.0),
    )
}

/// The pieces of `screen`, each with its caption over what its route answered.
pub(super) fn screen_view(s: &Rc<S>, screen: &Json, build: Option<(&str, u64)>) -> AnyView {
    let data = s.plugin_data.get();
    let items = screen["items"].as_array().map_or(0, Vec::len);
    // One piece named as its screen needs no name of its own: the page or the tab says it (#1230).
    // Alone, in the window, it fills the room.
    let alone = items == 1;
    let fill = alone && !s.phone();
    let pieces: Vec<AnyView> = screen["items"]
        .as_array()
        .into_iter()
        .flatten()
        .zip(sources(screen, build).into_iter().map(Some).chain(std::iter::repeat(None)))
        .map(|(item, source)| -> AnyView {
            let caption = item["caption"].as_str().unwrap_or_default().to_owned();
            let caption =
                (!alone || caption != screen["caption"].as_str().unwrap_or_default()).then_some(caption);
            let shown: AnyView = match source.as_deref().map(|src| (src, data.get(src))) {
                None => {
                    Box::new(Text::new("Esta parte não tem rota de dados.").foreground(Semantic::InkMuted))
                }
                Some((src, None)) => {
                    s.load_source(src);
                    Box::new(Text::new("Lendo…").foreground(Semantic::InkMuted))
                }
                Some((_, Some(Json::Null))) => Box::new(Text::new("Lendo…").foreground(Semantic::InkMuted)),
                Some((_, Some(deck))) if item["show"] == "cards" => {
                    let cards = ScrollView::new((deck_view(s, deck),));
                    if fill { Box::new(cards.grow(1.0)) } else { Box::new(cards) }
                }
                Some((_, Some(value))) => json_view(value, fill),
            };
            let title: AnyView =
                caption.map_or_else(nada, |c| Box::new(Text::new(c).style(TextStyle::Headline)));
            let piece = VStack::new((title, shown)).spacing(8.0).align(Align::Stretch);
            Box::new(if fill { piece.grow(1.0) } else { piece })
        })
        .collect();
    if pieces.is_empty() {
        return nada();
    }
    let all = VStack::new(pieces).spacing(16.0).align(Align::Stretch);
    Box::new(if fill { all.grow(1.0) } else { all })
}

/// JSON as the panel shows it: records in a grid, one record in rows, anything else as text. The
/// grid fills its parent when `fill`, else it is 320 tall.
pub(super) fn json_view(value: &Json, fill: bool) -> AnyView {
    match value {
        Json::Array(items) if items.iter().all(Json::is_object) && !items.is_empty() => {
            let mut columns: Vec<String> = Vec::new();
            for item in items {
                for key in item.as_object().into_iter().flatten().map(|(k, _)| k) {
                    if !columns.contains(key) {
                        columns.push(key.clone());
                    }
                }
            }
            let rows: Vec<Vec<ravenrs::prelude::Value>> =
                items.iter().map(|item| columns.iter().map(|c| text_of(&item[c]).into()).collect()).collect();
            // Its keys are the titles, first letter up; the last column takes what is left.
            let last = columns.len() - 1;
            let grid_columns: Vec<GridColumn> = columns
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let column = GridColumn::text(capitalized(c));
                    if i == last { column.fill() } else { column.width(180.0) }
                })
                .collect();
            let grid = DataGrid::new(GridData::new(rows), grid_columns).striped(true);
            if fill { Box::new(grid) } else { Box::new(grid.height(320.0)) }
        }
        Json::Object(fields) => Box::new(
            VStack::new(
                fields.iter().map(|(k, v)| PropertyRow::new(k.clone(), text_of(v))).collect::<Vec<_>>(),
            )
            .spacing(4.0)
            .align(Align::Stretch),
        ),
        Json::Array(items) if items.is_empty() => {
            Box::new(Text::new("Nada por aqui ainda.").foreground(Semantic::InkMuted))
        }
        other => Box::new(Text::new(text_of(other))),
    }
}

/// `word` with its first letter up, as a title of a column.
fn capitalized(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// A value of JSON in one line.
fn text_of(value: &Json) -> String {
    match value {
        Json::String(s) => s.clone(),
        Json::Null => String::new(),
        Json::Bool(true) => "sim".to_owned(),
        Json::Bool(false) => "não".to_owned(),
        other => other.to_string(),
    }
}
