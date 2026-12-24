//! What the screens of a running application share.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use ravenrs_app::{
    Action, ActionContext, ActionInput, ActionResult, Application, AttachmentStore, CONTEXT_DELETE,
    CONTEXT_SAVE, Criteria, EntityInfo, FieldInfo, FieldKind, Frame, FrameContext, Message, MessageKind,
    ModelLayer, ModelNode, ModelStore, Object, ObjectSpace, Operation, Query, Severity, SpaceError, Value,
    ViewInfo, ViewKind, Violation, merge_changes, validate,
};
use ravenrs_app_a11y::{AccessWords, Announcer};
use ravenrs_app_i18n::Texts;
use ravenrs_reactive::State;
use ravenrs_widgets::{ConfirmDialog, Date, FilePicker, ToastExtras, Toaster, Toasts, Tone};

use crate::values::{display as shown, key_text};

// What the session keeps that carries the session itself: the jobs running for it, the field and
// list editors' registries and requests. They live here so no screen sits under the session.
pub(crate) mod background;
mod editor_types;
pub(crate) mod list_types;

pub use crate::words::Words;
pub use background::{JobInfo, JobProgress};
pub use editor_types::{EditorRegistry, EditorRequest};
pub use list_types::{ListEditorRequest, ListSource, OpenHandler};

/// What the form says when someone else kept its record, in the same fields, after it opened.
#[derive(Debug)]
pub(crate) struct Conflict {
    pub entity: String,
    pub key: Value,
    /// Each field, with both values.
    pub message: String,
    /// The record as it is kept now, for reloading.
    pub stored: Object,
}

/// The record a form is editing: what it was, and one state per field.
#[derive(Debug)]
pub(crate) struct FormState {
    pub entity: EntityInfo,
    pub original: Object,
    pub is_new: bool,
    pub fields: BTreeMap<String, State<Value>>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl FormState {
    fn new(entity: EntityInfo, original: Object, is_new: bool) -> Self {
        let fields = entity
            .fields
            .iter()
            .filter(|f| f.calculated.is_none())
            .map(|f| (f.name.clone(), State::new(original.get(&f.name))))
            .collect();
        Self { entity, original, is_new, fields }
    }

    /// The record with what the fields hold now, without reading them for the build.
    pub fn current(&self) -> Object {
        let mut object = self.original.clone();
        for (name, value) in &self.fields {
            object.set(name, value.peek().clone());
        }
        object
    }

    /// The same, reading the fields for the build, so what depends on them follows.
    pub fn watched(&self) -> Object {
        let mut object = self.original.clone();
        for (name, value) in &self.fields {
            object.set(name, value.get());
        }
        object
    }

    pub fn is_dirty(&self) -> bool {
        self.fields.iter().any(|(name, value)| *value.peek() != self.original.get(name))
    }
}

/// Takes a file, by its name and bytes.
pub(crate) type FileHandler = Rc<dyn Fn(String, Vec<u8>)>;

/// Takes an address to open.
pub(crate) type UrlHandler = Rc<dyn Fn(String)>;

/// Makes a unit of work.
pub(crate) type SpaceFactory = Rc<dyn Fn() -> Rc<RefCell<dyn ObjectSpace>>>;

/// Says what a field of a form is called, for a field and the record as it stands, when that
/// depends on the record; nothing means the usual.
pub type FormCaption = Rc<dyn Fn(&str, &Object) -> Option<String>>;

/// Gives the records of a collection with no storage, from the record that has it.
pub type CollectionSource = Rc<dyn Fn(&Object) -> Vec<Object>>;

/// Makes a control an application registered.
pub(crate) type ControlFactory = Rc<dyn Fn() -> ravenrs_widgets::AnyView>;

/// Something shown in a window over the screens, with its title.
pub(crate) type Presented = (String, ControlFactory);

/// What it takes to get back to a locked window.
#[derive(Clone)]
pub(crate) struct Lock {
    pub(crate) title: String,
    pub(crate) check: Rc<dyn Fn(&str) -> bool>,
}

struct SessionInner {
    application: Rc<RefCell<Application>>,
    new_space: SpaceFactory,
    frame: Frame,
    words: Words,
    editors: EditorRegistry,
    /// Goes up whenever records may have changed, so lists read again.
    revision: State<u64>,
    form: State<Option<Rc<FormState>>>,
    /// A save failed its rules, so the form says what is wrong as people fix it.
    checking: State<bool>,
    /// A list opened for some of its records, with the filter that picks them.
    narrowed: State<Option<(String, Criteria)>>,
    /// A save went through with notes from its rules, which the form keeps showing.
    noting: State<bool>,
    toasts: Toasts,
    /// Where entities no storage keeps get their records.
    record_sources: Rc<RefCell<BTreeMap<String, crate::session::list_types::ListSource>>>,
    /// What each list on screen shows now, by view, for a report to take the same rows.
    shown_lists: RefCell<BTreeMap<String, crate::session::list_types::ShownList>>,
    /// Where lists no storage keeps get theirs, by entity and field.
    collection_sources: Rc<RefCell<BTreeMap<(String, String), CollectionSource>>>,
    /// Where it came from, for going back.
    history: State<Vec<String>>,
    error: State<Option<String>>,
    /// Someone else kept the record of the form after it opened, in the same fields.
    conflict: State<Option<Rc<Conflict>>>,
    /// A save is being tried again after someone else kept the record in between.
    retrying: Cell<bool>,
    confirm: ConfirmDialog,
    on_file: Rc<RefCell<Option<FileHandler>>>,
    on_url: Rc<RefCell<Option<UrlHandler>>>,
    controls: Rc<RefCell<BTreeMap<String, ControlFactory>>>,
    settings: RefCell<Option<Rc<dyn ravenrs_app::SettingsStore>>>,
    presented: State<Option<Presented>>,
    jobs: crate::session::background::SharedJobs,
    locked: State<Option<Lock>>,
    /// Something that takes the place of the view, as an editor of its own does.
    full: State<Option<ControlFactory>>,
    /// Whether people may switch the theme, which the shell says and editors of their own follow.
    theme_menu: Rc<std::cell::Cell<bool>>,
    /// The theme on screen, which the shell says at each build, for what leaves the screen.
    theme: Rc<std::cell::Cell<Option<ravenrs_style::Theme>>>,
    /// How many reminders are due, and whether they are showing.
    reminders: State<(usize, bool)>,
    form_caption: RefCell<Option<FormCaption>>,
    /// Whether the form repeats, above it, what it says on each field.
    lists_field_errors: Cell<bool>,
    list_editors: Rc<RefCell<BTreeMap<String, crate::session::list_types::ListEditorFactory>>>,
    attachment_store: Rc<RefCell<Option<Rc<dyn AttachmentStore>>>>,
    texts: Rc<RefCell<Texts>>,
    model_store: Rc<RefCell<Option<Rc<dyn ModelStore>>>>,
    /// What the list of the popup about to open has to meet.
    popup_filter: RefCell<Option<Criteria>>,
    /// Records that come with the one on the form, kept when it is, each with its field that points to
    /// that one. What belongs to another of them has none, as it points to it already.
    pending: RefCell<Vec<(Object, Option<String>)>>,
    /// The fields the keyboard has left, whose errors a form that checks on leaving shows.
    left: State<BTreeSet<String>>,
    /// The day fixed for tests and demonstrations; none follows the clock.
    today: Rc<Cell<Option<Date>>>,
    /// The keys of the list a form came from, for moving between records.
    siblings: RefCell<Vec<Value>>,
    /// Who is signed in and how they leave.
    account: RefCell<Option<Account>>,
    /// Where screen readers hear what changed, and in which words.
    announcer: Announcer,
    access_words: Rc<RefCell<AccessWords>>,
}

/// Who is signed in, for the window to show.
#[derive(Clone)]
pub(crate) struct Account {
    pub(crate) name: String,
    pub(crate) sign_out: Rc<dyn Fn()>,
}

/// What the screens of a running application share: the frame, the current form, and what
/// has to happen next. A handle.
#[derive(Clone)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Session(Rc<SessionInner>);

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session").field("frame", &self.0.frame).finish_non_exhaustive()
    }
}

/// How a frame finds its session.
struct SessionLink(std::rc::Weak<SessionInner>);

#[cfg_attr(feature = "live", ravenrs_live::expose(part = "part2"))]
impl Session {
    pub(crate) fn new(
        application: Application,
        new_space: SpaceFactory,
        words: Words,
        editors: EditorRegistry,
        today: Option<Date>,
    ) -> Self {
        // What it announces speaks the language of its words.
        let access_words = Rc::new(RefCell::new(words.access.clone()));
        let frame = application.new_frame(FrameContext::Main, new_space());
        Self::linked(SessionInner {
            application: Rc::new(RefCell::new(application)),
            new_space,
            frame,
            words,
            editors,
            revision: State::new(0),
            form: State::new(None),
            checking: State::new(false),
            narrowed: State::new(None),
            noting: State::new(false),
            toasts: Toasts::new(),
            record_sources: Rc::default(),
            shown_lists: RefCell::default(),
            collection_sources: Rc::default(),
            history: State::new(Vec::new()),
            error: State::new(None),
            conflict: State::new(None),
            retrying: Cell::new(false),
            confirm: ConfirmDialog::new(),
            on_file: Rc::default(),
            on_url: Rc::default(),
            controls: Rc::default(),
            settings: RefCell::new(None),
            presented: State::new(None),
            jobs: Rc::new(crate::session::background::Jobs::default()),
            locked: State::new(None),
            full: State::new(None),
            theme_menu: Rc::new(std::cell::Cell::new(true)),
            theme: Rc::new(std::cell::Cell::new(None)),
            reminders: State::new((0, false)),
            form_caption: RefCell::default(),
            lists_field_errors: Cell::new(true),
            list_editors: Rc::default(),
            attachment_store: Rc::default(),
            texts: Rc::default(),
            model_store: Rc::default(),
            popup_filter: RefCell::default(),
            pending: RefCell::default(),
            left: State::new(BTreeSet::new()),
            today: Rc::new(Cell::new(today)),
            siblings: RefCell::default(),
            account: RefCell::default(),
            announcer: Announcer::new(),
            access_words,
        })
    }

    fn linked(inner: SessionInner) -> Self {
        let inner = Rc::new(inner);
        let frame = inner.frame.clone();
        frame.set_extension(Rc::new(SessionLink(Rc::downgrade(&inner))));
        // Declared actions say what is wrong in the application's words.
        frame.set_extension(Rc::new(inner.words.rules.clone()));
        let telling = Rc::downgrade(&inner);
        frame.set_messenger(move |message| {
            if let Some(inner) = telling.upgrade() {
                Session(inner).show_message(message);
            }
        });
        frame.set_validator(|contexts, cx| {
            let Some(session) = Session::of(cx) else { return Ok(()) };
            let form = session.form();
            let records = match (&form, cx.selected.is_empty()) {
                (Some(form), true) => vec![form.current()],
                _ => cx.selected.clone(),
            };
            let mut messages = Vec::new();
            for record in &records {
                for context in contexts {
                    let found = session.violations_of(record, context);
                    messages.extend(found.into_iter().filter(Violation::is_error).map(|v| v.message));
                }
            }
            if messages.is_empty() { Ok(()) } else { Err(messages.join("; ")) }
        });
        Self(inner)
    }

    /// A session of its own for a frame inside this one or over it: its own form and unit of
    /// work, the same application, and lists that follow what the others change.
    pub(crate) fn child(&self, context: FrameContext) -> Self {
        let parent = &self.0;
        Self::linked(SessionInner {
            application: parent.application.clone(),
            new_space: parent.new_space.clone(),
            frame: self.new_frame(context),
            words: parent.words.clone(),
            editors: parent.editors.clone(),
            revision: parent.revision.clone(),
            form: State::new(None),
            checking: State::new(false),
            narrowed: State::new(None),
            noting: State::new(false),
            toasts: parent.toasts.clone(),
            record_sources: parent.record_sources.clone(),
            shown_lists: RefCell::default(),
            collection_sources: parent.collection_sources.clone(),
            history: State::new(Vec::new()),
            error: State::new(None),
            conflict: State::new(None),
            retrying: Cell::new(false),
            confirm: ConfirmDialog::new(),
            on_file: parent.on_file.clone(),
            on_url: parent.on_url.clone(),
            controls: parent.controls.clone(),
            settings: RefCell::new(parent.settings.borrow().clone()),
            presented: parent.presented.clone(),
            jobs: parent.jobs.clone(),
            locked: parent.locked.clone(),
            full: parent.full.clone(),
            theme_menu: parent.theme_menu.clone(),
            theme: parent.theme.clone(),
            reminders: parent.reminders.clone(),
            form_caption: RefCell::new(parent.form_caption.borrow().clone()),
            lists_field_errors: Cell::new(parent.lists_field_errors.get()),
            list_editors: parent.list_editors.clone(),
            attachment_store: parent.attachment_store.clone(),
            texts: parent.texts.clone(),
            model_store: parent.model_store.clone(),
            popup_filter: RefCell::default(),
            pending: RefCell::default(),
            left: State::new(BTreeSet::new()),
            // Shared, so a day fixed later reaches the sessions already open inside it.
            today: parent.today.clone(),
            siblings: RefCell::default(),
            account: RefCell::default(),
            announcer: parent.announcer.clone(),
            access_words: parent.access_words.clone(),
        })
    }

    /// A session for lists and actions inside a screen an application made itself, with no window
    /// around them. Showing a view is up to it, with [`show_list`](Self::show_list).
    pub fn embedded<S: ObjectSpace + 'static>(
        application: Application,
        space: impl Fn() -> S + 'static,
        words: Words,
    ) -> Self {
        let factory: SpaceFactory =
            Rc::new(move || Rc::new(RefCell::new(space())) as Rc<RefCell<dyn ObjectSpace>>);
        Self::standalone(application, factory, words)
    }

    /// Shows this view of the model in the frame, without asking anything.
    pub fn show_list(&self, id: &str) {
        self.show_view_now(id);
    }

    /// What asks before actions run, for a screen with no window of the framework around it.
    pub fn confirmations(&self) -> ConfirmDialog {
        self.0.confirm.clone()
    }

    /// What shows messages, for a screen with no window of the framework around it.
    pub fn toaster(&self) -> Toaster {
        Toaster::new(self.0.toasts.clone())
    }

    /// Tells people something, which goes away by itself.
    pub fn show_message(&self, message: Message) {
        let tone = match message.kind {
            MessageKind::Success => Tone::Success,
            MessageKind::Warning => Tone::Warning,
            MessageKind::Error => Tone::Danger,
            _ => Tone::Accent,
        };
        let mut extras = ToastExtras::new();
        if let Some((label, run)) = message.action {
            extras = extras.action(label, move || run());
        }
        if let Some(run) = message.on_close {
            extras = extras.on_close(move || run());
        }
        self.0.toasts.show_with(self.title(), message.text, tone, message.seconds.unwrap_or(4.0), extras);
    }

    /// Gives the records of an entity no storage keeps, for its list and its forms.
    pub fn use_records(&self, entity: impl Into<String>, source: impl Fn() -> Vec<Object> + 'static) {
        self.0.record_sources.borrow_mut().insert(entity.into(), Rc::new(source));
    }

    /// Gives the records of a list no storage keeps, inside a form of this entity.
    pub fn use_collection(
        &self,
        entity: impl Into<String>,
        field: impl Into<String>,
        source: impl Fn(&Object) -> Vec<Object> + 'static,
    ) {
        self.0.collection_sources.borrow_mut().insert((entity.into(), field.into()), Rc::new(source));
    }

    pub(crate) fn keep_shown_list(&self, view: &str, shown: crate::session::list_types::ShownList) {
        self.0.shown_lists.borrow_mut().insert(view.to_owned(), shown);
    }

    pub(crate) fn shown_list(&self, view: &str) -> Option<crate::session::list_types::ShownList> {
        self.0.shown_lists.borrow().get(view).cloned()
    }

    pub(crate) fn record_source(&self, entity: &str) -> Option<crate::session::list_types::ListSource> {
        self.0.record_sources.borrow().get(entity).cloned()
    }

    pub(crate) fn collection_source(&self, entity: &str, field: &str) -> Option<CollectionSource> {
        self.0.collection_sources.borrow().get(&(entity.to_owned(), field.to_owned())).cloned()
    }

    /// What people see in the model, as CSV with an empty column for its translation.
    pub fn export_captions(&self) -> String {
        self.0.application.borrow().export_captions()
    }

    /// Takes the CSV of [`export_captions`](Self::export_captions), filled in, as the model in this
    /// language, which [`set_language`](Self::set_language) picks.
    pub fn import_captions(&self, language: &str, csv: &str) -> Result<(), String> {
        self.0.application.borrow_mut().import_captions(language, csv).map_err(|e| e.0)
    }

    /// Registers a control by name, for a dashboard to show.
    pub fn register_control(
        &self,
        name: impl Into<String>,
        control: impl Fn() -> ravenrs_widgets::AnyView + 'static,
    ) {
        self.0.controls.borrow_mut().insert(name.into(), Rc::new(control));
    }

    pub(crate) fn control(&self, name: &str) -> Option<ControlFactory> {
        self.0.controls.borrow().get(name).cloned()
    }

    pub(crate) fn account(&self) -> Option<Account> {
        self.0.account.borrow().clone()
    }

    pub(crate) fn use_settings(&self, store: Rc<dyn ravenrs_app::SettingsStore>) {
        *self.0.settings.borrow_mut() = Some(store);
    }

    pub(crate) fn settings(&self) -> Option<Rc<dyn ravenrs_app::SettingsStore>> {
        self.0.settings.borrow().clone()
    }

    pub(crate) fn use_account(&self, account: Account) {
        *self.0.account.borrow_mut() = Some(account);
    }

    /// Whether this navigation item leads somewhere this person can go. It only hides: what
    /// protects records is the secured space.
    pub(crate) fn can_open(&self, group: Option<&str>, item: &str, view: &str) -> bool {
        let Some(security) = self.0.frame.security() else { return true };
        let model = self.model();
        let entity = model.at(&["Views", view]).and_then(|node| node.text("Entity"));
        security.with(|permissions| {
            permissions.can_navigate(group, item)
                && entity.is_none_or(|entity| permissions.can(ravenrs_app::Operation::Read, entity, None))
                && (view != MODEL_EDITOR_VIEW || permissions.can_edit_model())
        })
    }

    /// Changes a setting of the model in the person's own layer, if they may, and keeps it.
    pub fn set_model_setting(&self, path: &[&str], name: &str, value: &str) -> Result<(), String> {
        self.check_model_permission()?;
        self.0.application.borrow_mut().set_typed_setting(path, name, value).map_err(|e| e.0)?;
        self.keep_settings()?;
        self.touch();
        Ok(())
    }

    /// Throws away the person's own changes to the model, if they may.
    pub fn restore_model_settings(&self) -> Result<(), String> {
        self.check_model_permission()?;
        self.0.application.borrow_mut().clear_user_settings().map_err(|e| e.0)?;
        self.keep_settings()?;
        self.touch();
        Ok(())
    }

    fn check_model_permission(&self) -> Result<(), String> {
        match self.0.frame.security() {
            Some(security) if !security.with(ravenrs_app::Permissions::can_edit_model) => {
                Err(self.0.words.access_denied.clone())
            }
            _ => Ok(()),
        }
    }

    /// Shows this in place of the view, with the navigation still around it, until
    /// [`close_full`](Self::close_full) or going anywhere else.
    pub fn show_full(&self, content: impl Fn() -> ravenrs_widgets::AnyView + 'static) {
        self.0.full.set(Some(Rc::new(content)));
    }

    /// Goes back to the view from what [`show_full`](Self::show_full) showed.
    pub fn close_full(&self) {
        self.0.full.set(None);
    }

    pub(crate) fn entities_with_reminders(&self) -> Vec<EntityInfo> {
        self.0.application.borrow().entities().iter().filter(|e| e.reminder.is_some()).cloned().collect()
    }

    pub(crate) fn reminders(&self) -> &State<(usize, bool)> {
        &self.0.reminders
    }

    pub(crate) fn full(&self) -> Option<ControlFactory> {
        self.0.full.get()
    }

    pub(crate) fn jobs(&self) -> crate::session::background::SharedJobs {
        self.0.jobs.clone()
    }

    /// Hides everything until what is typed passes `check`. What people were doing stays as it was.
    pub fn lock(&self, title: impl Into<String>, check: impl Fn(&str) -> bool + 'static) {
        self.0.locked.set(Some(Lock { title: title.into(), check: Rc::new(check) }));
    }

    pub(crate) fn locked(&self) -> &State<Option<Lock>> {
        &self.0.locked
    }

    /// What its modules want everyone to know.
    pub fn notices(&self) -> Vec<ravenrs_app::Notice> {
        self.0.application.borrow().notices()
    }

    /// Shows the keys of what can be done here, in a window over the screens.
    pub fn show_shortcuts(&self) {
        let (title, rows): (String, Vec<(String, String)>) = (
            self.words().shortcuts.clone(),
            self.frame()
                .actions()
                .iter()
                .filter(|action| action.is_active())
                .filter_map(|action| {
                    let keys = action.hotkey_text()?;
                    let label =
                        crate::hotkeys::hotkey_of(keys).map_or_else(|| keys.to_owned(), |key| key.label());
                    Some((label, action.caption().to_owned()))
                })
                .collect(),
        );
        self.present(title, move || {
            let lines: Vec<ravenrs_widgets::AnyView> = rows
                .iter()
                .map(|(keys, what)| {
                    Box::new(
                        ravenrs_widgets::HStack::new((
                            ravenrs_widgets::Text::new(keys.clone())
                                .font_weight(ravenrs_style::Weight::SEMIBOLD),
                            ravenrs_widgets::Text::new(what.clone()),
                        ))
                        .spacing(12.0),
                    ) as ravenrs_widgets::AnyView
                })
                .collect();
            Box::new(ravenrs_widgets::VStack::new(lines).spacing(8.0))
        });
    }

    /// Closes what [`present`](Self::present) showed.
    pub fn close_presented(&self) {
        self.0.presented.set(None);
    }

    /// Shows this in a window over the screens, until it is closed.
    pub fn present(
        &self,
        title: impl Into<String>,
        content: impl Fn() -> ravenrs_widgets::AnyView + 'static,
    ) {
        self.0.presented.set(Some((title.into(), Rc::new(content))));
    }

    pub(crate) fn presented(&self) -> &State<Option<Presented>> {
        &self.0.presented
    }

    /// Says what a field of a form is called when that depends on the record.
    pub fn set_form_caption(&self, caption: FormCaption) {
        *self.0.form_caption.borrow_mut() = Some(caption);
    }

    pub(crate) fn form_caption(&self) -> Option<FormCaption> {
        self.0.form_caption.borrow().clone()
    }

    /// Keeps what is wrong with a field on the field alone, for a form short enough to see it.
    pub(crate) fn set_lists_field_errors(&self, lists: bool) {
        self.0.lists_field_errors.set(lists);
    }

    pub(crate) fn lists_field_errors(&self) -> bool {
        self.0.lists_field_errors.get()
    }

    /// The record on the form as it stands, following its fields.
    pub fn form_record(&self) -> Option<Object> {
        self.form().map(|form| form.watched())
    }

    /// What this list offers under `part`, `Variants` or `Filters`, as their id and what people see.
    pub(crate) fn choices(&self, view: &str, part: &str) -> Vec<(String, String)> {
        let model = self.model();
        model.at(&["Views", view, part]).map_or_else(Vec::new, |choices| {
            choices
                .in_order()
                .iter()
                .map(|item| (item.id.clone(), item.text("Caption").unwrap_or(&item.id).to_owned()))
                .collect()
        })
    }

    /// The choice in force under `part`: the one picked or else the first.
    fn chosen(model: &ModelNode, view: &str, part: &str) -> Option<ModelNode> {
        let choices = model.at(&["Views", view, part])?;
        let current = model.at(&["Views", view]).and_then(|node| node.text(&format!("Current{part}")));
        let order = choices.in_order();
        current
            .and_then(|id| order.iter().find(|item| item.id == id))
            .or(order.first())
            .map(|&item| item.clone())
    }

    /// What the model asks of the records of this list: its criteria, and the way to see it and the
    /// filter picked.
    pub(crate) fn model_filter(&self, view: &str) -> Option<Criteria> {
        let model = self.model();
        let own = model.at(&["Views", view]).and_then(|node| node.text("Criteria")).map(str::to_owned);
        let picked = ["Variants", "Filters"].into_iter().map(|part| {
            Self::chosen(&model, view, part).and_then(|item| item.text("Filter").map(str::to_owned))
        });
        let narrowed = self.0.narrowed.peek().clone().filter(|(id, _)| id == view).map(|(_, filter)| filter);
        std::iter::once(own)
            .chain(picked)
            .flatten()
            .filter_map(|text| Criteria::parse(&text).ok())
            .chain(narrowed)
            .reduce(Criteria::and)
    }

    /// The dashboard to show for this one: the one people changed it to, if any.
    pub(crate) fn dashboard_shown(&self, view: &str) -> ViewInfo {
        let model = self.model();
        let id = Self::chosen(&model, view, "Variants")
            .and_then(|item| item.text("View").map(str::to_owned))
            .unwrap_or_else(|| view.to_owned());
        ViewInfo::from_model(&model, &id).unwrap_or_else(|_| ViewInfo::new(view, ViewKind::Dashboard, None))
    }

    /// The list editor the way picked to see this list asks for, if it says.
    pub(crate) fn variant_editor(&self, view: &str) -> Option<String> {
        let model = self.model();
        Self::chosen(&model, view, "Variants").and_then(|item| item.text("EditorType").map(str::to_owned))
    }

    /// The id of the way picked to see this list, or the first there is.
    pub(crate) fn chosen_variant(&self, view: &str) -> Option<String> {
        Self::chosen(&self.model(), view, "Variants").map(|item| item.id)
    }

    /// The fields the way picked to see this list shows, if it says.
    pub(crate) fn variant_columns(&self, view: &str) -> Option<Vec<String>> {
        let item = Self::chosen(&self.model(), view, "Variants")?;
        item.get("Columns").map(|columns| columns.in_order().iter().map(|c| c.id.clone()).collect())
    }

    /// Picks under `part`, which stays in the person's own layer of the model.
    pub(crate) fn choose(&self, view: &str, part: &str, choice: &str) -> Result<(), String> {
        self.0
            .application
            .borrow_mut()
            .set_user_setting(&["Views", view], &format!("Current{part}"), choice)
            .map_err(|e| e.0)?;
        self.keep_settings()?;
        self.touch();
        Ok(())
    }

    /// Keeps the person's own layer of the model there, and reads what is there now.
    pub fn use_model_store(&self, store: Rc<dyn ModelStore>) -> Result<(), String> {
        {
            let mut application = self.0.application.borrow_mut();
            application.layers_mut().load(&ModelLayer::User, &*store).map_err(|e| e.0)?;
            application.refresh_model().map_err(|e| e.0)?;
        }
        *self.0.model_store.borrow_mut() = Some(store);
        self.touch();
        Ok(())
    }

    fn keep_settings(&self) -> Result<(), String> {
        let store = self.0.model_store.borrow().clone();
        let Some(store) = store else { return Ok(()) };
        let mut application = self.0.application.borrow_mut();
        application.layers_mut().save(&ModelLayer::User, &*store).map_err(|e| e.0)
    }

    /// Shows the model in this language, from the translations given.
    pub fn set_language(&self, language: &str) -> Result<(), String> {
        self.0.application.borrow_mut().set_language(language).map_err(|e| e.0)?;
        self.touch();
        Ok(())
    }

    /// Registers how a list can be shown, for a view's `EditorType` in the model to pick by name,
    /// or `DefaultListEditor` on `Views` for all of them.
    pub fn register_list_editor(
        &self,
        name: impl Into<String>,
        editor: impl Fn(&crate::ListEditorRequest) -> ravenrs_widgets::AnyView + 'static,
    ) {
        self.0.list_editors.borrow_mut().insert(name.into(), Rc::new(editor));
    }

    /// Shows this list with the editor of this name, which stays in the person's own layer.
    pub fn choose_list_editor(&self, view: &str, editor: &str) -> Result<(), String> {
        self.0
            .application
            .borrow_mut()
            .set_user_setting(&["Views", view], "EditorType", editor)
            .map_err(|e| e.0)?;
        self.keep_settings()?;
        self.touch();
        Ok(())
    }

    pub(crate) fn list_editor(&self, name: &str) -> Option<crate::session::list_types::ListEditorFactory> {
        self.0.list_editors.borrow().get(name).cloned()
    }

    /// Keeps the content of attached files there, apart from the records. Without it, a file stays
    /// inside its record's field.
    pub fn use_attachment_store(&self, store: Rc<dyn AttachmentStore>) {
        *self.0.attachment_store.borrow_mut() = Some(store);
    }

    pub(crate) fn attachment_store(&self) -> Option<Rc<dyn AttachmentStore>> {
        self.0.attachment_store.borrow().clone()
    }

    pub(crate) fn set_popup_filter(&self, filter: Option<Criteria>) {
        *self.0.popup_filter.borrow_mut() = filter;
    }

    pub(crate) fn popup_filter(&self) -> Option<Criteria> {
        self.0.popup_filter.borrow().clone()
    }

    /// The keyboard left this field, so a form that checks on leaving can say what is wrong with it.
    pub(crate) fn left_field(&self, field: &str) {
        if !self.0.left.peek().contains(field) {
            self.0.left.update(|left| {
                left.insert(field.to_owned());
            });
        }
    }

    /// Opens on a new record with what this one holds, leaving out what its fields say stays
    /// behind. Lists that belong to it come along, and are kept with it.
    pub(crate) fn clone_record(&self, source: &Object) -> Result<(), String> {
        let entity = self.entity(source.entity()).ok_or_else(|| source.entity().to_owned())?;
        let view = self.detail_of(&entity)?;
        if self.0.frame.view().is_some_and(|v| v.kind == ViewKind::List) {
            self.0.history.update(|history| history.push(view.id.clone()));
        }
        self.show(view);
        let mut pending = Vec::new();
        let copy = self.copy_of(&entity, source, &mut pending)?;
        *self.0.pending.borrow_mut() = pending;
        self.0.form.set(Some(Rc::new(FormState::new(entity.clone(), copy, true))));
        self.update_position(&entity);
        Ok(())
    }

    /// A new record with what this one holds; what belongs to it goes in `pending`, pointing to it,
    /// with the field that does.
    fn copy_of(
        &self,
        entity: &EntityInfo,
        source: &Object,
        pending: &mut Vec<(Object, Option<String>)>,
    ) -> Result<Object, String> {
        let space = self.0.frame.space();
        let mut copy = space.borrow_mut().new_object(&entity.name).map_err(|e| e.to_string())?;
        let key_name = entity.key_field().map(|key| key.name.clone()).unwrap_or_default();
        let copied = entity.fields.iter().filter(|field| {
            !field.is_key
                && !field.non_cloneable
                && field.calculated.is_none()
                && !matches!(field.kind, FieldKind::Collection(_))
        });
        for field in copied {
            copy.set(&field.name, source.get(&field.name));
        }
        for field in entity.fields.iter().filter(|field| field.aggregated) {
            let FieldKind::Collection(target) = &field.kind else { continue };
            let Some(child) = self.entity(target) else { continue };
            let named = field.back_reference.as_deref();
            let Some(back) = back_reference(self, entity, target, named) else { continue };
            let filter = Criteria::property(&back).equals(Criteria::value(source.get(&key_name)));
            let found = space.borrow().query(target, &Query::all().filter(filter));
            for record in found.map_err(|e| e.to_string())? {
                let mut inside = Vec::new();
                let mut child_copy = self.copy_of(&child, &record, &mut inside)?;
                child_copy.set(&back, copy.get(&key_name));
                pending.push((child_copy, Some(back.clone())));
                // What is inside it goes after it, and points to it already.
                pending.extend(inside.into_iter().map(|(record, _)| (record, None)));
            }
        }
        Ok(copy)
    }

    /// What the person changed in the model, to keep between runs.
    pub fn user_settings(&self) -> Option<String> {
        let mut application = self.0.application.borrow_mut();
        application.layers_mut().difference(&ModelLayer::User).map(|diff| diff.to_json())
    }

    /// Puts this record on the form, as it is, without looking in storage.
    pub(crate) fn open_object(&self, entity: &EntityInfo, object: Object, is_new: bool) {
        match self.detail_of(entity) {
            Ok(view) => self.show(view),
            Err(error) => return self.0.error.set(Some(error)),
        }
        self.0.form.set(Some(Rc::new(FormState::new(entity.clone(), object, is_new))));
    }

    /// Changes a field of the form, as a screen of its own around the form would.
    pub fn set_form_value(&self, field: &str, value: Value) {
        if let Some(state) = self.0.form.peek().as_ref().and_then(|form| form.fields.get(field).cloned()) {
            state.set(value);
        }
    }

    /// The record on the form, if it meets its rules. If not, the form says what is wrong.
    pub(crate) fn check_form(&self) -> Option<(Object, bool)> {
        let form = self.0.form.peek().clone()?;
        let object = form.current();
        if !self.violations_of(&object, CONTEXT_SAVE).iter().any(Violation::is_error) {
            self.0.checking.set(false);
            Some((object, form.is_new))
        } else {
            self.0.checking.set(true);
            None
        }
    }

    /// The session an action is running in.
    pub fn of(cx: &ActionContext) -> Option<Self> {
        Self::of_frame(&cx.frame)
    }

    /// The session of a frame.
    pub fn of_frame(frame: &Frame) -> Option<Self> {
        frame.extension::<SessionLink>().and_then(|link| link.0.upgrade()).map(Self)
    }

    /// The main frame.
    pub fn frame(&self) -> Frame {
        self.0.frame.clone()
    }

    /// The words of the screens.
    pub fn words(&self) -> &Words {
        &self.0.words
    }

    /// Every text of the application in its language, with what it added over the ones that come
    /// with the framework, for words of its own by key.
    pub fn texts(&self) -> Texts {
        self.0.texts.borrow().clone()
    }

    /// The texts [`texts`](Self::texts) gives, for this session and the ones inside it.
    pub fn use_texts(&self, texts: Texts) {
        *self.0.texts.borrow_mut() = texts;
    }

    pub(crate) fn editors(&self) -> &EditorRegistry {
        &self.0.editors
    }

    /// Today on this machine, read from the clock each time, so a session left open overnight
    /// moves on to the new day; or the day [`Self::set_today`] fixed. Date pickers,
    /// the calendar and the scheduler open on it.
    pub fn today(&self) -> Date {
        self.0.today.get().unwrap_or_else(|| Date::from_days(ravenrs_app::local_today().days))
    }

    /// Fixes the day [`Self::today`] gives, for tests and demonstrations, or lets it follow the
    /// clock again with `None`. The sessions inside this one follow it too. From an
    /// [`App`](crate::App), it goes through [`App::with_session`](crate::App::with_session):
    ///
    /// ```
    /// use ravenrs_app_ui::App;
    /// use ravenrs_widgets::Date;
    ///
    /// let day = Date::new(2030, 3, 1).expect("a day");
    /// let app = App::new("Church").with_session(move |session| session.set_today(Some(day)));
    /// # let _ = app;
    /// ```
    pub fn set_today(&self, day: Option<Date>) {
        self.0.today.set(day);
    }

    /// The model as it stands.
    pub fn model(&self) -> Rc<ModelNode> {
        self.0.application.borrow().model()
    }

    /// A session with no window around it, for a piece of a screen.
    pub(crate) fn standalone(application: Application, new_space: SpaceFactory, words: Words) -> Self {
        Self::with_editors(application, new_space, words, EditorRegistry::default())
    }

    /// The same, with controls of its own.
    pub(crate) fn with_editors(
        application: Application,
        new_space: SpaceFactory,
        words: Words,
        editors: EditorRegistry,
    ) -> Self {
        Self::new(application, new_space, words, editors, None)
    }

    /// Tells lists to read again, after something changed the records from outside.
    pub fn records_changed(&self) {
        self.touch();
    }

    /// A frame of its own for a window over this one, with a unit of work of its own.
    pub(crate) fn new_frame(&self, context: FrameContext) -> Frame {
        self.0.application.borrow().new_frame(context, (self.0.new_space)())
    }

    /// The title of the application.
    pub fn title(&self) -> String {
        self.0.application.borrow().title().to_owned()
    }

    /// Every entity of the application.
    pub(crate) fn every_entity(&self) -> Vec<EntityInfo> {
        self.0.application.borrow().entities().to_vec()
    }

    /// An entity by name.
    pub fn entity(&self, name: &str) -> Option<EntityInfo> {
        self.0.application.borrow().entities().iter().find(|e| e.name == name).cloned()
    }

    /// Where screen readers hear what changed: saving, deleting, the screen that opened. Its
    /// region is in the window; an application says more with it.
    pub fn announcer(&self) -> &Announcer {
        &self.0.announcer
    }

    /// The words of what screen readers hear, from the language of the application unless given.
    pub fn set_access_words(&self, words: AccessWords) {
        *self.0.access_words.borrow_mut() = words;
    }

    /// The words of what screen readers hear.
    pub fn access_words(&self) -> AccessWords {
        self.0.access_words.borrow().clone()
    }

    /// What names a record when it is announced: its default property, or what its entity is called.
    fn spoken_name(entity: &EntityInfo, object: &Object) -> String {
        entity
            .default_property()
            .map(|field| crate::values::display(field, &object.get(&field.name)))
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| entity.caption.clone())
    }

    /// Goes up whenever records may have changed; reading it builds again when they do.
    pub fn revision(&self) -> u64 {
        self.0.revision.get()
    }

    pub(crate) fn touch(&self) {
        self.0.revision.update(|r| *r += 1);
    }

    pub(crate) fn form(&self) -> Option<Rc<FormState>> {
        self.0.form.get()
    }

    /// What this record fails in this context.
    pub fn violations_of(&self, record: &Object, context: &str) -> Vec<Violation> {
        let Some(entity) = self.entity(record.entity()) else { return Vec::new() };
        let space = self.0.frame.space();
        let space = space.borrow();
        validate(&entity, record, context, &*space, &self.words().rules)
    }

    /// What the form fails, once a save has found something. Follows the fields.
    pub(crate) fn form_violations(&self) -> Vec<Violation> {
        let Some(form) = self.form() else { return Vec::new() };
        let found = |record: &Object| self.violations_of(record, CONTEXT_SAVE);
        if self.0.checking.get() || self.0.noting.get() {
            return found(&form.watched());
        }
        if !form.entity.checks_on_leave {
            return Vec::new();
        }
        let left = self.0.left.get();
        if left.is_empty() {
            return Vec::new();
        }
        // Only what the person already went through: what is still ahead is not an error yet.
        let mut all = found(&form.watched());
        all.retain(|violation| violation.field.as_ref().is_some_and(|field| left.contains(field)));
        all
    }

    /// What went wrong last, in words for people.
    pub fn error(&self) -> Option<String> {
        self.0.error.get()
    }

    pub(crate) fn set_error(&self, error: Option<String>) {
        self.0.error.set(error);
    }

    pub(crate) fn confirm(&self) -> &ConfirmDialog {
        &self.0.confirm
    }

    /// Hands exported files over to this, as a name and its bytes.
    /// Whether people may switch the theme. An application that keeps a look of its own says no
    /// through [`AppShell::without_theme_menu`](crate::AppShell::without_theme_menu), and the
    /// screens that take the whole window, as the report designer, leave the choice out too.
    pub fn theme_menu(&self) -> bool {
        self.0.theme_menu.get()
    }

    /// The theme on screen, for what is made in its colors away from the screen, such as a report.
    /// Nothing until the window is drawn.
    pub fn theme(&self) -> Option<ravenrs_style::Theme> {
        self.0.theme.get()
    }

    pub(crate) fn set_theme(&self, theme: ravenrs_style::Theme) {
        self.0.theme.set(Some(theme));
    }

    pub(crate) fn set_theme_menu(&self, offered: bool) {
        self.0.theme_menu.set(offered);
    }

    pub(crate) fn set_on_file(&self, handler: FileHandler) {
        *self.0.on_file.borrow_mut() = Some(handler);
    }

    /// Hands addresses to open over to this.
    pub(crate) fn set_on_url(&self, handler: UrlHandler) {
        *self.0.on_url.borrow_mut() = Some(handler);
    }

    /// Hands a file over to whoever asked for them, or else to the person.
    pub fn hand_file(&self, name: String, bytes: Vec<u8>, picker: &FilePicker) {
        let handler = self.0.on_file.borrow().clone();
        match handler {
            Some(handler) => handler(name, bytes),
            None => picker.save(&name, &bytes),
        }
    }

    /// Whether a save found something on the form.
    pub(crate) fn is_checking(&self) -> bool {
        *self.0.checking.peek()
    }

    /// Whether there is a form with changes that were not kept.
    pub fn has_unsaved_changes(&self) -> bool {
        self.0.form.peek().as_ref().is_some_and(|form| form.is_dirty())
    }

    /// Runs `then`, asking first if it would lose changes.
    pub(crate) fn leaving(&self, then: impl Fn() + 'static) {
        if self.has_unsaved_changes() {
            let words = self.words();
            self.0.confirm.ask(
                words.discard_question.clone(),
                words.discard_detail.clone(),
                words.discard.clone(),
                then,
            );
        } else {
            then();
        }
    }

    fn show(&self, view: ViewInfo) {
        self.0.full.set(None);
        self.0.error.set(None);
        self.0.checking.set(false);
        self.0.noting.set(false);
        self.0.pending.borrow_mut().clear();
        if !self.0.left.peek().is_empty() {
            self.0.left.set(BTreeSet::new());
        }
        self.0.frame.set_view_in(Some(view), (self.0.new_space)());
    }

    /// Shows a list, asking first if that would lose changes.
    pub fn open_view(&self, id: &str) {
        let (session, id) = (self.clone(), id.to_owned());
        self.leaving(move || {
            session.0.narrowed.set(None);
            session.show_view_now(&id);
        });
    }

    /// Opens a list on only the records that meet `filter`, besides what the list filters itself,
    /// as a notice opens the bills it is about. Opening the view again another way shows it all.
    pub fn open_view_filtered(&self, id: &str, filter: Criteria) {
        let (session, id) = (self.clone(), id.to_owned());
        self.leaving(move || {
            session.0.narrowed.set(Some((id.clone(), filter.clone())));
            session.show_view_now(&id);
        });
    }

    /// Goes to where a navigation item points: a list, or a form with no list before it, on the
    /// record with this key or on a new one. Asks first if that would lose changes.
    pub(crate) fn open_navigation(&self, id: &str, key: Option<&str>) {
        let (session, id, key) = (self.clone(), id.to_owned(), key.map(str::to_owned));
        self.leaving(move || {
            session.0.narrowed.set(None);
            let model = session.model();
            let Ok(view) = ViewInfo::from_model(&model, &id) else {
                return session.show_view_now(&id);
            };
            let Some(entity) = view.entity.as_deref().filter(|_| view.kind == ViewKind::Detail) else {
                return session.show_view_now(&id);
            };
            session.0.history.set(vec![id.clone()]);
            match (&key, session.entity(entity)) {
                (Some(key), Some(info)) => {
                    session.open_detail(entity, &crate::values::key_from_text(&info, key));
                }
                _ => session.open_new(entity),
            }
            session.touch();
        });
    }

    pub(crate) fn show_view_now(&self, id: &str) {
        let model = self.model();
        match ViewInfo::from_model(&model, id) {
            Ok(view) if view.kind == ViewKind::Detail => {
                self.0.history.set(vec![id.to_owned()]);
                match view.entity.clone() {
                    Some(entity) => self.open_new(&entity),
                    None => self.show(view),
                }
                self.touch();
            }
            Ok(view) => {
                self.0.form.set(None);
                self.0.history.set(vec![id.to_owned()]);
                if let Some(title) = model.at(&["Views", id]).and_then(|node| node.text("Caption")) {
                    self.0.announcer.polite(self.access_words().showing(title));
                }
                let one_record =
                    view.entity.as_deref().and_then(|entity| self.entity(entity)).filter(|e| e.singleton);
                match one_record {
                    Some(entity) => self.open_the_record(&entity),
                    None => self.show(view),
                }
                self.touch();
            }
            Err(error) => self.0.error.set(Some(error.0)),
        }
    }

    /// The form of the one record of an entity that has only one, or of a new one if it has none.
    fn open_the_record(&self, entity: &EntityInfo) {
        let space = self.0.frame.space();
        let first = space.borrow().query(&entity.name, &Query::all()).ok().and_then(|all| {
            let name = entity.key_field()?.name.clone();
            all.first().map(|record| record.get(&name))
        });
        match first {
            Some(key) => self.open_detail(&entity.name, &key),
            None => self.open_new(&entity.name),
        }
    }

    fn detail_of(&self, entity: &EntityInfo) -> Result<ViewInfo, String> {
        let id = format!("{}_DetailView", entity.name);
        ViewInfo::from_model(&self.model(), &id).map_err(|e| e.0)
    }

    fn remember_siblings(&self, entity: &EntityInfo) {
        let Some(field) = entity.key_field() else { return };
        let space = self.0.frame.space();
        let found = space.borrow().query(&entity.name, &Query::all());
        *self.0.siblings.borrow_mut() =
            found.map_or_else(|_| Vec::new(), |all| all.iter().map(|o| o.get(&field.name)).collect());
    }

    /// A record by its key, in storage or from what gives the records no storage keeps.
    fn find_record(
        &self,
        entity: &EntityInfo,
        key: &Value,
    ) -> Result<Option<Object>, ravenrs_app::SpaceError> {
        if let Some(source) = self.record_source(&entity.name) {
            let name = entity.key_field().map(|field| field.name.clone()).unwrap_or_default();
            return Ok(source().into_iter().find(|object| object.get(&name) == *key));
        }
        self.0.frame.space().borrow().find(&entity.name, key)
    }

    /// Opens the form of a record, in a unit of work of its own.
    pub fn open_detail(&self, entity_name: &str, key: &Value) {
        let Some(entity) = self.entity(entity_name) else { return };
        let view = match self.detail_of(&entity) {
            Ok(view) => view,
            Err(error) => return self.0.error.set(Some(error)),
        };
        if self.0.frame.view().is_some_and(|v| v.kind == ViewKind::List) {
            self.remember_siblings(&entity);
            self.0.history.update(|history| history.push(view.id.clone()));
        }
        self.show(view);
        let found = self.find_record(&entity, key);
        match found {
            Ok(Some(object)) => {
                self.0.frame.set_selected(vec![object.clone()]);
                self.0.form.set(Some(Rc::new(FormState::new(entity.clone(), object, false))));
            }
            Ok(None) => self.0.error.set(Some(format!("{} {}", entity.caption, key_text(&entity, key)))),
            Err(error) => self.0.error.set(Some(error.to_string())),
        }
        self.update_position(&entity);
    }

    /// Opens the form of a new record.
    pub fn open_new(&self, entity_name: &str) {
        let Some(entity) = self.entity(entity_name) else { return };
        let view = match self.detail_of(&entity) {
            Ok(view) => view,
            Err(error) => return self.0.error.set(Some(error)),
        };
        if self.0.frame.view().is_some_and(|v| v.kind == ViewKind::List) {
            self.0.history.update(|history| history.push(view.id.clone()));
        }
        self.show(view);
        // What no storage keeps starts from its declaration.
        let made = if entity.transient {
            Ok(entity.new_object())
        } else {
            self.0.frame.space().borrow_mut().new_object(entity_name)
        };
        match made {
            Ok(object) => self.0.form.set(Some(Rc::new(FormState::new(entity.clone(), object, true)))),
            Err(error) => self.0.error.set(Some(error.to_string())),
        }
        self.update_position(&entity);
    }

    /// Turns moving between records on and off, by where this one is among the others.
    fn update_position(&self, entity: &EntityInfo) {
        let at = self.position(entity);
        let last = self.0.siblings.borrow().len().saturating_sub(1);
        if let Some(action) = self.0.frame.action(crate::ids::PREVIOUS) {
            action.set_enabled("position", at.is_some_and(|at| at > 0));
        }
        if let Some(action) = self.0.frame.action(crate::ids::NEXT) {
            action.set_enabled("position", at.is_some_and(|at| at < last));
        }
    }

    fn position(&self, entity: &EntityInfo) -> Option<usize> {
        let form = self.0.form.peek().clone()?;
        if form.is_new {
            return None;
        }
        let key = entity.key_field().map(|f| form.original.get(&f.name))?;
        self.0.siblings.borrow().iter().position(|k| *k == key)
    }

    /// Moves to the record this far from the current one, asking first if that would lose changes.
    pub(crate) fn step(&self, by: isize) {
        let Some(form) = self.0.form.peek().clone() else { return };
        let Some(at) = self.position(&form.entity) else { return };
        let Some(to) = at.checked_add_signed(by) else { return };
        let Some(key) = self.0.siblings.borrow().get(to).cloned() else { return };
        let (session, name) = (self.clone(), form.entity.name.clone());
        self.leaving(move || session.open_detail(&name, &key));
    }

    /// Keeps what the form holds. Stays where it is; what is wrong goes on the screen.
    pub(crate) fn save(&self) -> Result<(), String> {
        self.save_then(|_| {})
    }

    /// Keeps what the form holds and then runs `then`. What only warns asks first, and so does a
    /// field someone else changed too, so `then` may run later, when the person answers, or never.
    pub(crate) fn save_then(&self, then: impl Fn(&Self) + 'static) -> Result<(), String> {
        let Some(form) = self.0.form.peek().clone() else { return Ok(()) };
        let object = form.current();
        let found = self.violations_of(&object, CONTEXT_SAVE);
        let errors: Vec<String> = found.iter().filter(|v| v.is_error()).map(|v| v.message.clone()).collect();
        if !errors.is_empty() {
            self.0.error.set(None);
            self.0.checking.set(true);
            let why = errors.join("; ");
            self.0.announcer.assertive(self.access_words().not_saved(&why));
            return Err(why);
        }
        self.0.checking.set(false);
        let then: Rc<dyn Fn(&Self)> = Rc::new(then);
        let warnings: Vec<String> =
            found.iter().filter(|v| v.severity == Severity::Warning).map(|v| v.message.clone()).collect();
        if warnings.is_empty() {
            return self.save_merged(&then);
        }
        let session = self.clone();
        let words = self.words();
        self.0.confirm.ask(
            words.warning_question.clone(),
            warnings.join("\n"),
            words.warning_answer.clone(),
            move || {
                // What fails goes on the screen.
                let _ = session.save_merged(&then);
            },
        );
        Ok(())
    }

    /// Puts together what the form changed and what someone else kept since it opened. Different
    /// fields both stand; the same field asks first.
    fn save_merged(&self, then: &Rc<dyn Fn(&Self)>) -> Result<(), String> {
        let Some(form) = self.0.form.peek().clone() else { return Ok(()) };
        let object = form.current();
        if form.is_new || form.entity.transient {
            return self.keep(&form, object, then);
        }
        let key = form.entity.key_field().map_or(Value::Null, |field| object.get(&field.name));
        let stored = self.0.frame.space().borrow().find(&form.entity.name, &key);
        let stored = match stored {
            Ok(stored) => stored,
            Err(error) => {
                let message = error.to_string();
                self.0.error.set(Some(message.clone()));
                return Err(message);
            }
        };
        let Some(stored) = stored else {
            let message = self.words().record_gone.clone();
            self.0.error.set(Some(message.clone()));
            return Err(message);
        };
        let merged = merge_changes(&form.entity, &form.original, &object, &stored);
        if merged.conflicts.is_empty() {
            return self.keep(&form, merged.record, then);
        }
        let fields: Vec<&FieldInfo> =
            merged.conflicts.iter().filter_map(|name| form.entity.field_named(name)).collect();
        let names: Vec<&str> = fields.iter().map(|field| field.caption.as_str()).collect();
        let words = self.words();
        let sides: Vec<String> = fields
            .iter()
            .map(|field| {
                words
                    .conflict_values
                    .replace("{0}", &field.caption)
                    .replace("{1}", &shown(field, &object.get(&field.name)))
                    .replace("{2}", &shown(field, &stored.get(&field.name)))
            })
            .collect();
        // Keeping one's own goes over what is kept now, so it takes being allowed to write that.
        let may_overwrite = self.0.frame.security().is_none_or(|security| {
            security.with(|p| {
                let name = &form.entity.name;
                p.can(Operation::Write, name, Some(&stored))
                    && fields
                        .iter()
                        .all(|field| p.can_field(Operation::Write, name, &field.name, Some(&stored)))
            })
        });
        let mut message = sides.join("\n");
        message.push('\n');
        message.push_str(if may_overwrite { &words.conflict_reload_detail } else { &words.conflict_locked });
        self.0.conflict.set(Some(Rc::new(Conflict {
            entity: form.entity.name.clone(),
            key: key.clone(),
            message: message.clone(),
            stored: stored.clone(),
        })));
        if !may_overwrite {
            self.0.announcer.assertive(format!("{}. {message}", words.conflict_question));
            return Err(words.conflict_locked.clone());
        }
        let (session, then, record, kept_form) = (self.clone(), then.clone(), merged.record, form.clone());
        let detail =
            format!("{}\n{}", words.conflict_detail.replace("{0}", &names.join(", ")), sides.join("\n"));
        self.0.confirm.ask(
            words.conflict_question.clone(),
            detail,
            words.conflict_answer.clone(),
            move || {
                // What fails goes on the screen.
                let _ = session.keep(&kept_form, record.clone(), &then);
            },
        );
        Ok(())
    }

    /// What the form says about someone else keeping its record in between, while it stands.
    pub(crate) fn conflict(&self) -> Option<Rc<Conflict>> {
        let conflict = self.0.conflict.get()?;
        let form = self.0.form.get()?;
        let key = form.entity.key_field().map(|field| form.original.get(&field.name))?;
        (conflict.entity == form.entity.name && conflict.key == key).then_some(conflict)
    }

    /// Drops what the form changed and shows its record as someone else kept it.
    pub(crate) fn reload_form(&self) {
        let Some(conflict) = self.conflict() else { return };
        let Some(form) = self.0.form.peek().clone() else { return };
        self.0.conflict.set(None);
        self.0.error.set(None);
        self.0.form.set(Some(Rc::new(FormState::new(form.entity.clone(), conflict.stored.clone(), false))));
        self.0.frame.set_selected(vec![conflict.stored.clone()]);
        self.touch();
    }

    /// Writes the record, with what comes along with it.
    fn keep(&self, form: &Rc<FormState>, object: Object, then: &Rc<dyn Fn(&Self)>) -> Result<(), String> {
        let has_notes = self.violations_of(&object, CONTEXT_SAVE).iter().any(|v| !v.is_error());
        self.0.noting.set(has_notes);
        if form.entity.transient {
            self.0.error.set(None);
            self.0.form.set(Some(Rc::new(FormState::new(form.entity.clone(), object, false))));
            self.touch();
            then(self);
            return Ok(());
        }
        let space = self.0.frame.space();
        let done = {
            let mut space = space.borrow_mut();
            let mut kept =
                if form.is_new { space.insert(object.clone()) } else { space.save(object.clone()) };
            // After the record, which they point to. They stay here until they are kept, because what
            // is refused is fixed and saved again.
            for (record, owner) in self.0.pending.borrow().iter() {
                let mut record = record.clone();
                // The key may have been typed after the copy was made.
                if let (Some(owner), Some(key)) = (owner, form.entity.key_field()) {
                    record.set(owner, object.get(&key.name));
                }
                kept = kept.and_then(|()| space.insert(record));
            }
            kept.and_then(|()| space.commit())
        };
        match done {
            Ok(()) => {
                self.0.pending.borrow_mut().clear();
                self.0.error.set(None);
                self.0.conflict.set(None);
                self.0.announcer.polite(self.access_words().saved(&Self::spoken_name(&form.entity, &object)));
                let saved = form.entity.key_field().map(|f| object.get(&f.name));
                self.touch();
                if let Some(key) = saved {
                    // The same record, no longer new or changed.
                    self.remember_siblings(&form.entity);
                    let found = space.borrow().find(&form.entity.name, &key).ok().flatten();
                    let fresh = found.unwrap_or(object);
                    self.0.frame.set_selected(vec![fresh.clone()]);
                    self.0.form.set(Some(Rc::new(FormState::new(form.entity.clone(), fresh, false))));
                    self.update_position(&form.entity);
                }
                then(self);
                Ok(())
            }
            Err(error) => {
                // What it could not keep must not stay waiting for the next try.
                space.borrow_mut().rollback();
                // Someone else kept it between reading it and keeping it: put the two together
                // again, once, which asks if they changed the same fields.
                if matches!(error, SpaceError::Outdated { .. })
                    && !form.is_new
                    && !self.0.retrying.replace(true)
                {
                    let again = self.save_merged(then);
                    self.0.retrying.set(false);
                    return again;
                }
                let message = error.to_string();
                self.0.error.set(Some(message.clone()));
                Err(message)
            }
        }
    }

    /// Goes back to where the form came from, without asking.
    pub(crate) fn back_now(&self) {
        self.0.form.set(None);
        let previous = {
            let mut history = self.0.history.get();
            history.pop();
            let previous = history.last().cloned();
            self.0.history.set(history);
            previous
        };
        let target = previous.or_else(|| self.first_view());
        if let Some(id) = target {
            self.show_view_now(&id);
        }
    }

    /// Goes back, asking first if that would lose changes.
    pub(crate) fn back(&self) {
        let session = self.clone();
        self.leaving(move || session.back_now());
    }

    /// Throws away what the form changed, and leaves, which is what was asked.
    pub(crate) fn cancel(&self) {
        self.0.frame.space().borrow_mut().rollback();
        self.back_now();
    }

    /// Takes away these records and keeps that, in the frame's unit of work.
    pub(crate) fn delete(&self, objects: &[Object]) -> Result<(), String> {
        let found: Vec<Violation> =
            objects.iter().flat_map(|object| self.violations_of(object, CONTEXT_DELETE)).collect();
        let refused: Vec<String> = found.iter().filter(|v| v.is_error()).map(|v| v.message.clone()).collect();
        if !refused.is_empty() {
            return Err(refused.join("; "));
        }
        let warnings: Vec<String> =
            found.iter().filter(|v| v.severity == Severity::Warning).map(|v| v.message.clone()).collect();
        if warnings.is_empty() {
            return self.delete_now(objects);
        }
        let (session, objects, words) = (self.clone(), objects.to_vec(), self.words());
        self.0.confirm.ask(
            words.delete_question.clone(),
            warnings.join("\n"),
            words.delete.clone(),
            move || {
                // What fails goes on the screen.
                let _ = session.delete_now(&objects);
            },
        );
        Ok(())
    }

    fn delete_now(&self, objects: &[Object]) -> Result<(), String> {
        let space = self.0.frame.space();
        let done = {
            let mut space = space.borrow_mut();
            let mut result = Ok(());
            for object in objects {
                let Some(entity) = self.entity(object.entity()) else { continue };
                if entity.key_field().is_none() {
                    continue;
                }
                // As it was read: what someone else kept since is not deleted with it.
                result = result.and_then(|()| space.delete_read(object));
            }
            result.and_then(|()| space.commit())
        };
        match done {
            Ok(()) => {
                self.0.announcer.polite(self.access_words().deleted(objects.len()));
                self.touch();
                let leaving_form = self.0.form.peek().is_some();
                if leaving_form {
                    self.back_now();
                } else {
                    self.0.frame.set_selected(Vec::new());
                }
                Ok(())
            }
            Err(error) => {
                space.borrow_mut().rollback();
                // Someone kept it again after it was read: it stays, said in the form's words.
                let message = if matches!(error, SpaceError::Outdated { .. }) {
                    let words = self.words();
                    let message = format!("{}. {}", words.conflict_question, words.conflict_reload_detail);
                    self.0.announcer.assertive(message.clone());
                    message
                } else {
                    error.to_string()
                };
                self.0.error.set(Some(message.clone()));
                Err(message)
            }
        }
    }

    /// Reads again. A form goes back to what is kept, asking first if that would lose changes.
    pub(crate) fn refresh(&self) {
        let session = self.clone();
        self.leaving(move || {
            session.0.frame.space().borrow_mut().refresh();
            session.touch();
            let form = session.0.form.peek().clone();
            if let Some(form) = form {
                if form.is_new {
                    session.back_now();
                } else if let Some(field) = form.entity.key_field() {
                    let key = form.original.get(&field.name);
                    session.open_detail(&form.entity.name, &key);
                }
            }
        });
    }

    /// The first thing in the navigation, where the application opens.
    pub(crate) fn first_view(&self) -> Option<String> {
        let model = self.model();
        model.get("NavigationItems")?.in_order().into_iter().find_map(|group| {
            if let Some(view) = group.text("View") {
                return self.can_open(None, &group.id, view).then(|| view.to_owned());
            }
            group.in_order().into_iter().find_map(|item| {
                let view = item.text("View")?;
                self.can_open(Some(&group.id), &item.id, view).then(|| view.to_owned())
            })
        })
    }

    /// Runs an action from a screen: asks its question first, and does what it asks for next.
    pub fn run_action(&self, action: &Action, input: ActionInput) {
        let Some(question) = action.confirmation_text().map(str::to_owned) else {
            self.execute_after_warnings(action, input);
            return;
        };
        let (session, kept) = (self.clone(), action.clone());
        // Deleting cannot be undone, and says so with the red button; anything else asks plainly.
        let deletes = action.required_operation() == Some(ravenrs_app::Operation::Delete);
        let words = self.words();
        let neutral = if deletes { &words.delete_detail } else { &words.confirm_detail };
        let detail = action.confirmation_detail().unwrap_or(neutral).to_owned();
        let answer = action.confirmation_answer().unwrap_or(action.caption()).to_owned();
        let run = move || session.execute_after_warnings(&kept, input.clone());
        if deletes {
            self.0.confirm.ask(question, detail, answer, run);
        } else {
            self.0.confirm.ask_plainly(question, detail, answer, run);
        }
    }

    /// Runs an action, asking first about what its contexts only warn of.
    fn execute_after_warnings(&self, action: &Action, input: ActionInput) {
        let selected = self.0.frame.selected();
        let records = match (self.form(), selected.is_empty()) {
            (Some(form), true) => vec![form.current()],
            _ => selected,
        };
        let warnings: Vec<String> = records
            .iter()
            .flat_map(|record| {
                action.contexts().iter().flat_map(move |context| self.violations_of(record, context))
            })
            .filter(|violation| violation.severity == Severity::Warning)
            .map(|violation| violation.message)
            .collect();
        if warnings.is_empty() {
            return self.execute(action.id(), input);
        }
        let (session, id, words) = (self.clone(), action.id().to_owned(), self.words());
        self.0.confirm.ask(
            words.warning_question.clone(),
            warnings.join("\n"),
            words.warning_answer.clone(),
            move || session.execute(&id, input.clone()),
        );
    }

    /// An action changed records: what is selected reads again, so actions go by what they are now,
    /// and a form with nothing typed in shows what they are now. What someone typed stays, and
    /// saving puts it together with what changed.
    /// Background work changed records, or ended: what shows records and actions reads again.
    pub(crate) fn after_background_work(&self) {
        self.reread_after_action();
    }

    fn reread_after_action(&self) {
        let frame = &self.0.frame;
        let fresh: Vec<Object> = frame
            .selected()
            .into_iter()
            .filter_map(|record| {
                let entity = self.entity(record.entity())?;
                let key = record.get(&entity.key_field()?.name);
                frame.space().borrow().find(&entity.name, &key).ok().flatten()
            })
            .collect();
        frame.set_selected(fresh);
        self.touch();
        let form = self.0.form.peek().clone();
        if let Some(form) = form.filter(|form| !form.is_new && !form.is_dirty())
            && let Some(field) = form.entity.key_field()
        {
            self.open_detail(&form.entity.name, &form.original.get(&field.name));
        }
    }

    fn execute(&self, id: &str, input: ActionInput) {
        match self.0.frame.execute(id, input) {
            Ok(ActionResult::OpenUrl(address)) => {
                let handler = self.0.on_url.borrow().clone();
                if let Some(handler) = handler {
                    handler(address);
                }
            }
            Ok(ActionResult::RecordsChanged) => self.reread_after_action(),
            Ok(ActionResult::OpenNew { entity, values }) => {
                self.open_new(&entity);
                for (field, value) in values {
                    self.set_form_value(&field, value);
                }
            }
            Ok(_) => {}
            // The form already says what is wrong, on each field.
            Err(_) if *self.0.checking.peek() => {}
            Err(error) => self.0.error.set(Some(error.to_string())),
        }
    }
}

pub(crate) const MODEL_EDITOR_VIEW: &str = "ModelEditor_DashboardView";

/// The field of `target` that points to `owner`: the one named, or the first that does.
pub(crate) fn back_reference(
    session: &Session,
    owner: &EntityInfo,
    target: &str,
    named: Option<&str>,
) -> Option<String> {
    let target = session.entity(target)?;
    let points_back = |kind: &FieldKind| matches!(kind, FieldKind::Reference(to) if *to == owner.name);
    target
        .fields
        .iter()
        .find(|field| named.map_or(points_back(&field.kind), |name| field.name == name))
        .map(|field| field.name.clone())
}
