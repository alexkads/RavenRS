//! Where actions show.

use ravenrs_app::{
    Action, ActionCategory, ActionInput, ActionKind, ChoiceItem, FieldKind, FrameContext, Value,
};
use ravenrs_app_a11y::AccessibleText;
use ravenrs_reactive::{Binding, State};
use ravenrs_widgets::{
    BuildCx, Button, ButtonSize, ButtonStyle, DropdownMenu, IconName, MenuItem, NodeId, TextField, Toolbar,
    ToolbarAction, View,
};

use crate::hotkeys::hotkey_of;
use crate::session::Session;

/// An icon by the name an action gives it.
pub(crate) fn icon_named(name: &str) -> Option<IconName> {
    IconName::ALL.iter().copied().find(|icon| icon.name() == name)
}

/// What was typed, as what the action asks for, or the words of a person who cannot read it. Money
/// is read as the application's culture reads it, and what is wrong with it is said in its words.
fn parameter_of(kind: &FieldKind, text: &str, culture: &ravenrs_criteria::Culture) -> Result<Value, String> {
    let typed = text.trim();
    let bad = || format!("\u{201c}{typed}\u{201d}?");
    // Both ways of writing a number people use: 1.234,56 and 1234.56.
    let number = || {
        let plain =
            if typed.contains(',') { typed.replace('.', "").replace(',', ".") } else { typed.to_owned() };
        plain.parse::<f64>().map_err(|_| bad())
    };
    match kind {
        _ if typed.is_empty() => Ok(Value::Null),
        FieldKind::Integer => number().map(|n| Value::Number(n.trunc())),
        FieldKind::Decimal(_) => number().map(Value::Number),
        // The framework's reading of money, so "1.000" is a thousand here as in a form's field.
        #[allow(clippy::cast_precision_loss)]
        FieldKind::Money => culture
            .parse_signed_cents(typed)
            .map(|cents| Value::Number(cents as f64))
            .map_err(|error| error.message(culture)),
        FieldKind::Date | FieldKind::DateTime => {
            ravenrs_criteria::DateTime::parse(typed).map(Value::Date).ok_or_else(bad)
        }
        FieldKind::Boolean => match typed.to_lowercase().as_str() {
            "true" | "yes" | "sim" | "1" => Ok(Value::Bool(true)),
            "false" | "no" | "não" | "nao" | "0" => Ok(Value::Bool(false)),
            _ => Err(bad()),
        },
        FieldKind::Enum(options) => options
            .iter()
            .find(|option| option.code == typed || option.caption.eq_ignore_ascii_case(typed))
            .map(|option| Value::Text(option.code.clone()))
            .ok_or_else(bad),
        _ => Ok(Value::Text(typed.to_owned())),
    }
}

fn add_choice(
    menu: DropdownMenu,
    session: &Session,
    action: &Action,
    items: &[ChoiceItem],
    prefix: &str,
) -> DropdownMenu {
    items.iter().fold(menu, |menu, item| {
        let caption = format!("{prefix}{}", item.caption);
        if item.items.is_empty() {
            let (session, action, id) = (session.clone(), action.clone(), item.id.clone());
            menu.item(MenuItem::new(caption).on_select(move || {
                session.run_action(&action, ActionInput::Choice(id.clone()));
            }))
        } else {
            add_choice(menu, session, action, &item.items, &format!("{caption} / "))
        }
    })
}

/// A place on the screen for actions of some categories: what is in place shows, what is
/// off shows faded, and what does not fit folds into a menu. Keys work while it shows.
#[derive(Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ActionContainer {
    session: Session,
    categories: Vec<ActionCategory>,
    keys_elsewhere: bool,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ActionContainer {
    /// A place for these categories, in the order the actions came; for all of them, with none.
    pub fn new(session: Session, categories: impl IntoIterator<Item = ActionCategory>) -> Self {
        Self { session, categories: categories.into_iter().collect(), keys_elsewhere: false }
    }

    /// The keys of these actions work from a bar of their own, as a counter's window has: the
    /// buttons here leave them to it, so no key answers twice.
    pub fn keys_elsewhere(mut self, elsewhere: bool) -> Self {
        self.keys_elsewhere = elsewhere;
        self
    }

    fn entry(
        &self,
        toolbar: Toolbar,
        action: &Action,
        primary: bool,
        drafts: &State<std::collections::BTreeMap<String, String>>,
    ) -> Toolbar {
        let session = self.session.clone();
        match action.kind() {
            ActionKind::SingleChoice(items) => {
                if !action.is_enabled() {
                    return toolbar.action(ToolbarAction::new(action.caption().to_owned()).disabled(true));
                }
                let menu = DropdownMenu::new(action.caption().to_owned()).size(ButtonSize::Small);
                // Declared with no options, it offers what the model has for the view it is on.
                let part = if action.id() == crate::ids::FILTERS { "Filters" } else { "Variants" };
                let found: Vec<ChoiceItem> = if items.is_empty() {
                    self.session
                        .frame()
                        .view()
                        .map(|view| self.session.choices(&view.id, part))
                        .unwrap_or_default()
                        .into_iter()
                        .map(|(id, caption)| ChoiceItem::new(id, caption))
                        .collect()
                } else {
                    items.clone()
                };
                toolbar.view(120.0, add_choice(menu, &session, action, &found, ""))
            }
            ActionKind::Parametrized(kind) => {
                let id = action.id().to_owned();
                let (read, write) = (drafts.clone(), drafts.clone());
                let (read_id, write_id) = (id.clone(), id);
                let draft = Binding::new(
                    move || read.with(|all| all.get(&read_id).cloned().unwrap_or_default()),
                    move |text: String| {
                        write.update(|all| {
                            all.insert(write_id.clone(), text);
                        })
                    },
                );
                let (run, kind) = (action.clone(), kind.clone());
                let culture = if session.words().decimal == ',' {
                    ravenrs_criteria::Culture::pt_br()
                } else {
                    ravenrs_criteria::Culture::en_us()
                };
                let field = TextField::new(draft)
                    .placeholder(action.caption().to_owned())
                    .compact()
                    .disabled(!action.is_enabled())
                    .on_submit(move |text| match parameter_of(&kind, &text, &culture) {
                        Ok(value) => session.run_action(&run, ActionInput::Parameter(value)),
                        Err(problem) => session.set_error(Some(problem)),
                    });
                toolbar.view(200.0, field)
            }
            _ => {
                let mut entry =
                    ToolbarAction::new(action.caption().to_owned()).disabled(!action.is_enabled());
                let spoken = AccessibleText::of_action(action);
                if spoken.renamed {
                    entry = entry.accessible_name(spoken.name);
                }
                if let Some(description) = spoken.description {
                    entry = entry.accessible_description(description);
                }
                if primary {
                    entry = entry.style(ButtonStyle::Primary);
                }
                if let Some(icon) = action.icon_name().and_then(icon_named) {
                    entry = entry.icon(icon);
                    // Moving around is known by its arrows, and leaves room for the rest.
                    if *action.action_category() == ActionCategory::Navigation {
                        entry = entry.icon_only();
                    }
                }
                if let Some(hotkey) =
                    action.hotkey_text().and_then(hotkey_of).filter(|_| !self.keys_elsewhere)
                {
                    entry = entry.hotkey(hotkey);
                }
                let run = action.clone();
                toolbar.action(entry.on_click(move || session.run_action(&run, ActionInput::None)))
            }
        }
    }
}

impl View for ActionContainer {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let drafts = cx.use_state(Default::default);
        let actions = self.session.frame().actions();
        let shown = actions.iter().filter(|action| {
            // What goes inside a form's layout does not show above it as well.
            // Nor what goes on each row of a list.
            let in_form =
                matches!(action.action_category(), ActionCategory::InForm(_) | ActionCategory::InRow);
            action.is_active()
                && (if self.categories.is_empty() {
                    !in_form
                } else {
                    self.categories.contains(action.action_category())
                })
        });
        let shown: Vec<&Action> = shown.collect();
        // A window has one action that matters most: saving what is open, or else adding a record.
        let primary = (self.session.frame().context() == FrameContext::Main)
            .then(|| {
                [crate::ids::SAVE, crate::ids::NEW]
                    .into_iter()
                    .find(|id| shown.iter().any(|action| action.id() == *id && action.is_enabled()))
            })
            .flatten();
        let mut toolbar = Toolbar::new();
        let mut last: Option<&ActionCategory> = None;
        for action in shown {
            if last.is_some_and(|category| category != action.action_category()) {
                toolbar = toolbar.separator();
            }
            last = Some(action.action_category());
            toolbar = self.entry(toolbar, action, primary == Some(action.id()), &drafts);
        }
        cx.child(&toolbar)
    }
}

/// One action as a button of its own, for a screen that places its commands itself.
#[derive(Debug)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ActionButton {
    session: Session,
    id: String,
    style: ButtonStyle,
    size: ButtonSize,
    hide_when_off: bool,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ActionButton {
    /// The button of the action with this id.
    pub fn new(session: Session, id: impl Into<String>) -> Self {
        Self {
            session,
            id: id.into(),
            style: ButtonStyle::Primary,
            size: ButtonSize::Small,
            hide_when_off: false,
        }
    }

    /// How it looks.
    pub fn style(mut self, style: ButtonStyle) -> Self {
        self.style = style;
        self
    }

    /// How big it is. Small by default.
    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// Takes it away while it cannot be used, instead of fading it. Only for a button at the end
    /// of a row of them, so nothing moves under the pointer.
    pub fn hide_when_off(mut self) -> Self {
        self.hide_when_off = true;
        self
    }
}

impl View for ActionButton {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let Some(action) = self.session.frame().action(&self.id) else { return cx.empty() };
        if !action.is_active() || (self.hide_when_off && !action.is_enabled()) {
            return cx.empty();
        }
        let mut button = Button::new(action.caption().to_owned())
            .size(self.size)
            .style(self.style)
            .disabled(!action.is_enabled());
        if let Some(icon) = action.icon_name().and_then(icon_named) {
            button = button.icon(icon);
        }
        let session = self.session.clone();
        let node = cx.child(&button.on_click(move || session.run_action(&action, ActionInput::None)));
        // Found by the id of its action, whatever its caption says in the language on screen.
        cx.test_id(node, &format!("action:{}", self.id));
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_becomes_what_the_action_asks_for() {
        let pt = ravenrs_criteria::Culture::pt_br();
        let read = |kind: &FieldKind, text: &str| parameter_of(kind, text, &pt);
        assert_eq!(read(&FieldKind::Money, "1.234,56"), Ok(Value::Number(123_456.0)));
        assert_eq!(
            read(&FieldKind::Money, "1.000"),
            Ok(Value::Number(100_000.0)),
            "a thousand, as in a form"
        );
        assert_eq!(read(&FieldKind::Money, "-R$ 1,50"), Ok(Value::Number(-150.0)));
        assert!(read(&FieldKind::Money, "99999999999999999999").is_err(), "too large, not saturated");
        assert_eq!(read(&FieldKind::Integer, "12"), Ok(Value::Number(12.0)));
        assert_eq!(read(&FieldKind::Boolean, "sim"), Ok(Value::Bool(true)));
        assert_eq!(read(&FieldKind::Text, "  a "), Ok(Value::Text("a".into())));
        assert_eq!(read(&FieldKind::Integer, ""), Ok(Value::Null));
        assert!(read(&FieldKind::Integer, "doze").is_err());
        assert!(read(&FieldKind::Date, "ontem").is_err());
        let kinds = FieldKind::Enum(vec![ravenrs_app::EnumOption::new("o", "Open")]);
        assert_eq!(read(&kinds, "open"), Ok(Value::Text("o".into())));
    }

    #[test]
    fn money_is_read_and_refused_in_the_words_of_the_culture() {
        let (pt, en) = (ravenrs_criteria::Culture::pt_br(), ravenrs_criteria::Culture::en_us());
        assert_eq!(parameter_of(&FieldKind::Money, "1,234.56", &en), Ok(Value::Number(123_456.0)));
        let refused = parameter_of(&FieldKind::Money, "abc", &pt).expect_err("not an amount");
        assert!(
            refused.contains("\"abc\"") && refused.contains("1.234,56"),
            "names it and gives an example: {refused}"
        );
        let refused = parameter_of(&FieldKind::Money, "abc", &en).expect_err("not an amount");
        assert!(refused.contains("1,234.56"), "the example of the culture: {refused}");
        let refused = parameter_of(&FieldKind::Money, "99999999999999999999", &pt).expect_err("too large");
        assert!(!refused.contains('\u{201c}'), "the reason, not a question mark: {refused}");
    }

    #[test]
    fn icons_are_found_by_their_name() {
        assert_eq!(icon_named("trash-2"), Some(IconName::Trash2));
        assert_eq!(icon_named("no such thing"), None);
    }
}
