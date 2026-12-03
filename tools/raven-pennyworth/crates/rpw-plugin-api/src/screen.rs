//! The screens a plugin puts in the panel: pages of the menu and tabs of a build, with what they read,
//! the buttons that act and what makes them read again.
//!
//! # Its role
//!
//! A plugin has no code in the panel, which is compiled for the browser. It says what a screen is in its
//! model ([`Screen::put`], from [`Module::extend_model`](ravenrs_app::Module::extend_model)) and answers
//! JSON on its routes, and the panel draws both with its own components.
//!
//! # How it works
//!
//! - **Pieces.** Each [`piece`](Screen::piece) shows the JSON of a route: a list of records in a grid, one
//!   record as rows. A piece of [`cards`](Screen::cards) shows a [`Deck`]: a card for each thing (a
//!   machine, an environment), with its state, its numbers and its own actions.
//! - **Actions** ([`Action`], #1217). A button that calls a route: at once, after a question
//!   ([`ask`](Action::ask)) or with a short form ([`field`](Action::field)). What the person fills goes in
//!   the body, over what the action already sends. Only who [`need`](Action::need) says sees it, and the
//!   route still has to check: a button that is not there stops nobody.
//! - **Live** ([`Screen::live`]). The screen reads its routes again, with no reload, when one of these
//!   events comes by the live channel: `machine`, `build`, or one the plugin publishes.

use ravenrs_app::ModelNode;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Who sees an action.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Need {
    /// Whoever administers the server.
    #[default]
    Admin,
    /// Whoever runs builds.
    Run,
    /// Whoever signed in.
    Read,
}

/// The meaning of a color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    /// None.
    #[default]
    Neutral,
    /// Something going on.
    Accent,
    /// Well.
    Success,
    /// Something to see.
    Warning,
    /// Wrong.
    Danger,
}

/// What a field of a form holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum FieldKind {
    /// A line of text.
    Text,
    /// Yes or no. Turned on, it may change the button of the form.
    Flag {
        /// What the button says then, in the color of what cannot be taken back.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        button: Option<String>,
    },
    /// One of these: the value and the words.
    Choice {
        /// The options.
        options: Vec<(String, String)>,
    },
    /// Until when: one of these numbers of minutes, sent as `minutes`, or a time of the day, sent as
    /// `until` (`15:30`). The button of the form may say it, where it has `{until}`.
    Until {
        /// The numbers of minutes to choose from.
        minutes: Vec<u32>,
    },
}

/// A field of the form of an action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    /// Its key in the body.
    pub name: String,
    /// What people read.
    pub label: String,
    /// What it holds.
    #[serde(flatten)]
    pub kind: FieldKind,
    /// A line under it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl Field {
    /// The field `name`, called `label`.
    pub fn new(name: impl Into<String>, label: impl Into<String>, kind: FieldKind) -> Self {
        Self { name: name.into(), label: label.into(), kind, hint: None }
    }

    /// A line under it.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

/// A question before an action, or the top of its form.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// Its title: "Desligar a máquina mesa-2 do servidor?".
    pub title: String,
    /// What happens, in a sentence.
    pub text: String,
    /// What the button that does it says: the verb, never "OK".
    pub button: String,
    /// It stops something.
    #[serde(default)]
    pub danger: bool,
    /// What else there is to know before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

/// A button that calls a route of the server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    /// What it says.
    pub label: String,
    /// The name of its icon, as `pause`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The route: `/api/ci/agents/casa/pause`.
    pub route: String,
    /// `POST` unless said.
    pub method: String,
    /// What it sends, before what the form adds.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub body: Map<String, Value>,
    /// Who sees it.
    #[serde(default)]
    pub need: Need,
    /// The question before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<Question>,
    /// What it asks for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub form: Vec<Field>,
    /// What the panel says when it was done; what the route answered in `words` unless said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<String>,
    /// What takes it back, offered for some seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<Box<Action>>,
    /// A dialog of the panel it opens, in place of calling a route: [`ADD_MACHINE`], [`SCHEDULE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens: Option<String>,
}

impl Action {
    /// The button `label`, that posts to `route`.
    pub fn new(label: impl Into<String>, route: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            route: route.into(),
            method: "POST".to_owned(),
            body: Map::new(),
            need: Need::Admin,
            ask: None,
            form: Vec::new(),
            done: None,
            undo: None,
            opens: None,
        }
    }

    /// The button `label`, that opens the dialog of the panel `dialog`: [`ADD_MACHINE`], [`SCHEDULE`].
    pub fn opening(label: impl Into<String>, dialog: impl Into<String>) -> Self {
        Self { opens: Some(dialog.into()), ..Self::new(label, "") }
    }

    /// Its icon, by name.
    #[must_use]
    pub fn icon(mut self, name: impl Into<String>) -> Self {
        self.icon = Some(name.into());
        self
    }

    /// It sends `value` as `key`.
    #[must_use]
    pub fn with(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.body.insert(key.into(), value.into());
        self
    }

    /// Who sees it, administrators unless said.
    #[must_use]
    pub fn need(mut self, need: Need) -> Self {
        self.need = need;
        self
    }

    /// Asks before doing it, or heads its form.
    #[must_use]
    pub fn ask(mut self, question: Question) -> Self {
        self.ask = Some(question);
        self
    }

    /// Asks for `field`.
    #[must_use]
    pub fn field(mut self, field: Field) -> Self {
        self.form.push(field);
        self
    }

    /// What the panel says when it was done.
    #[must_use]
    pub fn done(mut self, words: impl Into<String>) -> Self {
        self.done = Some(words.into());
        self
    }

    /// What takes it back.
    #[must_use]
    pub fn undo(mut self, action: Action) -> Self {
        self.undo = Some(Box::new(action));
        self
    }
}

/// A state in a word.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    /// The word.
    pub text: String,
    /// Its color.
    pub tone: Tone,
    /// Its icon, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// A line of a card.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// What it says.
    pub text: String,
    /// Its icon, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The build it is about, its job and number: its name comes first, and opens it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<(String, u64)>,
    /// It is the output of a program.
    #[serde(default)]
    pub mono: bool,
    /// It is the first thing to read.
    #[serde(default)]
    pub strong: bool,
}

impl Line {
    /// A quiet line.
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    /// Its icon, by name.
    #[must_use]
    pub fn icon(mut self, name: impl Into<String>) -> Self {
        self.icon = Some(name.into());
        self
    }

    /// It starts with the build `number` of `job`, which opens.
    #[must_use]
    pub fn build(mut self, job: impl Into<String>, number: u64) -> Self {
        self.build = Some((job.into(), number));
        self
    }

    /// It is the output of a program.
    #[must_use]
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    /// It is the first thing to read.
    #[must_use]
    pub fn strong(mut self) -> Self {
        self.strong = true;
        self
    }
}

/// A number of a card, with how full it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Meter {
    /// What it measures.
    pub label: String,
    /// The number as people read it.
    pub value: String,
    /// How full, from 0 to 1; none draws no bar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<f64>,
    /// Its color.
    #[serde(default)]
    pub tone: Tone,
}

/// How something went in the last hour.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Trend {
    /// What it is of.
    pub label: String,
    /// The points, from 0 to 1, the oldest first.
    pub points: Vec<f64>,
}

/// A card of a [`Deck`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    /// What it is known by.
    pub name: String,
    /// What it is, in a line.
    pub subtitle: String,
    /// Its icon, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// How it is.
    pub mark: Mark,
    /// Its filter ([`Filter::key`]).
    pub group: String,
    /// What a search finds it by, besides its name.
    #[serde(default)]
    pub tags: Vec<String>,
    /// What stands out of it: a title, a text and what to do about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<(String, String, Option<Action>)>,
    /// What it says.
    #[serde(default)]
    pub lines: Vec<Line>,
    /// Its numbers.
    #[serde(default)]
    pub meters: Vec<Meter>,
    /// How it went.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trend: Option<Trend>,
    /// Its foot, the pieces of it side by side.
    #[serde(default)]
    pub foot: Vec<String>,
    /// What can be done with it, in its menu.
    #[serde(default)]
    pub actions: Vec<Action>,
}

/// A way to see some of the cards.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filter {
    /// The [`Card::group`] it shows.
    pub key: String,
    /// What it says: "Pausadas".
    pub label: String,
}

/// What a piece of [`cards`](Screen::cards) reads from its route.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Deck {
    /// How it all is, in a sentence, under the title of the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The filters, "Todas" aside.
    #[serde(default)]
    pub filters: Vec<Filter>,
    /// The cards, in their order.
    pub cards: Vec<Card>,
    /// With no card: a title and what to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty: Option<(String, String)>,
}

/// The dialog of the panel that adds a machine: by the tailnet, with a token, by a template.
pub const ADD_MACHINE: &str = "add-machine";
/// The dialog of the panel with the pauses of the plugin `fleet`.
pub const SCHEDULE: &str = "schedule";

/// The group of the menu with the jobs, the history and the queue.
pub const BUILDS_GROUP: &str = "Builds";

/// A page of the menu a plugin puts in the panel.
///
/// ```
/// use ravenrs_app::ModelNode;
/// use rpw_plugin_api::screen::{Action, Screen};
///
/// let mut root = ModelNode::new("Application")
///     .child(ModelNode::new("Views"))
///     .child(ModelNode::new("NavigationItems"));
/// Screen::new("ambientes", "Ambientes")
///     .live("environment")
///     .action(Action::new("Novo ambiente", "/api/ci/environments").icon("plus"))
///     .cards("/api/ci/environments")
///     .put(&mut root);
/// assert!(root.get("Views").and_then(|views| views.get("ambientes_DashboardView")).is_some());
/// ```
#[derive(Clone, Debug, Default)]
pub struct Screen {
    name: String,
    caption: String,
    group: String,
    icon: Option<String>,
    live: Vec<String>,
    actions: Vec<Action>,
    pieces: Vec<(String, String, bool)>,
}

impl Screen {
    /// The page `name`, that people see as `caption`, in the group of the server.
    pub fn new(name: impl Into<String>, caption: impl Into<String>) -> Self {
        Self { name: name.into(), caption: caption.into(), group: "Servidor".to_owned(), ..Self::default() }
    }

    /// The group of the menu it goes in: [`BUILDS_GROUP`], or one of its own.
    #[must_use]
    pub fn group(mut self, group: impl Into<String>) -> Self {
        self.group = group.into();
        self
    }

    /// Its icon in the menu, by name.
    #[must_use]
    pub fn icon(mut self, name: impl Into<String>) -> Self {
        self.icon = Some(name.into());
        self
    }

    /// It reads again when the event `kind` comes by the live channel.
    #[must_use]
    pub fn live(mut self, kind: impl Into<String>) -> Self {
        self.live.push(kind.into());
        self
    }

    /// A button at its top.
    #[must_use]
    pub fn action(mut self, action: Action) -> Self {
        self.actions.push(action);
        self
    }

    /// A piece `caption` with the JSON of `route`.
    #[must_use]
    pub fn piece(mut self, caption: impl Into<String>, route: impl Into<String>) -> Self {
        self.pieces.push((caption.into(), route.into(), false));
        self
    }

    /// The cards of `route`, which answers a [`Deck`].
    #[must_use]
    pub fn cards(mut self, route: impl Into<String>) -> Self {
        self.pieces.push((self.caption.clone(), route.into(), true));
        self
    }

    /// Puts it in the model of the application, where the panel reads it from.
    pub fn put(self, root: &mut ModelNode) {
        let id = format!("{}_DashboardView", self.name);
        let mut items = ModelNode::new("Items");
        for (n, (caption, route, cards)) in self.pieces.into_iter().enumerate() {
            let mut item = ModelNode::new(format!("{}_{n}", self.name))
                .with("Caption", caption.as_str())
                .with("Control", route.as_str())
                .with("Index", i64::try_from(n).unwrap_or(i64::MAX));
            if cards {
                item = item.with("Show", "cards");
            }
            items = items.child(item);
        }
        let mut view = ModelNode::new(&id)
            .with("Kind", "DashboardView")
            .with("Caption", self.caption.as_str())
            .with("Live", self.live.join(" ").as_str())
            .child(items);
        if let Ok(actions) = serde_json::to_string(&self.actions)
            && !self.actions.is_empty()
        {
            view = view.with("Actions", actions.as_str());
        }
        let mut entry =
            ModelNode::new(&self.name).with("Caption", self.caption.as_str()).with("View", id.as_str());
        if let Some(icon) = &self.icon {
            entry = entry.with("Icon", icon.as_str());
        }
        if let Some(views) = root.children.iter_mut().find(|node| node.id == "Views") {
            views.children.push(view);
        }
        let Some(menu) = root.children.iter_mut().find(|node| node.id == "NavigationItems") else { return };
        match menu.children.iter_mut().find(|node| node.id == self.group) {
            Some(group) => group.children.push(entry),
            None => menu
                .children
                .push(ModelNode::new(&self.group).with("Caption", self.group.as_str()).child(entry)),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_action_is_the_json_the_panel_reads() {
        let pause = Action::new("Pausar…", "/api/ci/agents/casa/pause")
            .icon("pause")
            .with("state", "paused")
            .field(Field::new("until", "Por quanto tempo", FieldKind::Until { minutes: vec![15, 30] }))
            .field(Field::new("reason", "Motivo", FieldKind::Text).hint("Aparece na fila."));
        let said = serde_json::to_value(&pause).unwrap();
        assert_eq!(said["method"], "POST");
        assert_eq!(said["need"], "admin");
        assert_eq!(
            said["form"][0],
            json!({ "name": "until", "label": "Por quanto tempo", "kind": "until", "minutes": [15, 30] })
        );
        assert_eq!(said["form"][1]["hint"], "Aparece na fila.");
        assert!(said.get("ask").is_none() && said.get("undo").is_none());
        assert_eq!(serde_json::from_value::<Action>(said).unwrap(), pause);
    }

    #[test]
    fn two_screens_of_one_group_share_it() {
        let mut root = ModelNode::new("Application")
            .child(ModelNode::new("Views"))
            .child(ModelNode::new("NavigationItems"));
        for name in ["um", "dois"] {
            Screen::new(name, name).group(BUILDS_GROUP).piece("Dados", "/api/ci/x").put(&mut root);
        }
        let menu = root.get("NavigationItems").unwrap();
        assert_eq!(menu.children.len(), 1);
        assert_eq!(menu.children[0].children.len(), 2);
    }
}
