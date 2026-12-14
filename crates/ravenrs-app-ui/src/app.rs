//! The short way to an application.

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs_app::{
    Application, ApplicationBuilder, AttachmentStore, BusinessObject, MemoryDatabase, ModelError, ModelStore,
    Module, ObjectSpace,
};
use ravenrs_app_i18n::{Catalog, Language, Texts};
use ravenrs_widgets::{Alert, AnyView, Labels, Localized, Tone};

use crate::session::EditorRegistry;
use crate::session::{SpaceFactory, Words};
use crate::{AppShell, SystemModule};

/// Texts given as JSON, by the code of their language, to put over the ones that come with it.
pub(crate) type TextPacks = Vec<(String, String)>;

/// The texts that come with the framework with these over them, in this language.
pub(crate) fn texts_of(language: Language, packs: &[(String, String)]) -> Result<Texts, ModelError> {
    let mut catalog = Catalog::builtin();
    for (code, json) in packs {
        catalog.merge_json(code, json).map_err(|error| ModelError(error.0))?;
    }
    Ok(catalog.texts(language))
}

type Seed = Box<dyn FnOnce(&mut dyn ObjectSpace) -> Result<(), String>>;
type Storage = Box<dyn FnOnce(&Application) -> SpaceFactory>;
type SessionStep = Box<dyn FnOnce(&crate::Session)>;

/// An application from its records: the module with the actions every application needs,
/// the screens, and records in memory unless told otherwise.
///
/// ```
/// use ravenrs_app::{BusinessObject, ObjectSpaceExt};
/// use ravenrs_app_ui::{App, Language};
///
/// #[derive(BusinessObject)]
/// #[object(caption = "Contas", navigation = "Cadastros")]
/// struct Account {
///     #[field(key)]
///     id: i64,
///     #[field(caption = "Nome")]
///     name: String,
/// }
///
/// let window = App::new("Raven Contas")
///     .language(Language::BrazilianPortuguese)
///     .entity::<Account>()
///     .seed(|space| {
///         space.add(&Account { id: 0, name: "Carteira".into() }).map_err(|e| e.to_string())
///     })
///     .build()?;
/// # let _ = window;
/// # Ok::<(), ravenrs_app::ModelError>(())
/// ```
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct App {
    builder: ApplicationBuilder,
    language: Language,
    texts: TextPacks,
    modules: Vec<Box<dyn FnOnce(ApplicationBuilder) -> ApplicationBuilder>>,
    editors: EditorRegistry,
    seed: Option<Seed>,
    storage: Option<Storage>,
    kept: Option<Rc<dyn ravenrs_app::Storage>>,
    list_editors: Vec<(String, crate::session::list_types::ListEditorFactory)>,
    attachment_store: Option<Rc<dyn AttachmentStore>>,
    model_store: Option<Rc<dyn ModelStore>>,
    steps: Vec<SessionStep>,
    due_notice: bool,
    administrator: Option<String>,
    security: Option<(Rc<ravenrs_app::SecurityContext>, ravenrs_app::SpaceMaker)>,
    theme: Option<ravenrs_style::Theme>,
    themes: Vec<ravenrs_style::Theme>,
    brand: Option<Rc<ravenrs_widgets::AnyView>>,
    brand_subtitle: Option<String>,
    counts: std::collections::HashMap<String, crate::navigation::CountOf>,
    counter: bool,
    menu: (bool, bool, bool, bool),
    sections: std::collections::HashMap<String, String>,
    actions: Vec<ActionMaker>,
}

type ActionMaker = Rc<dyn Fn() -> ravenrs_app::Action>;

/// The actions an application declared one by one, as a module.
struct OwnActions(Vec<ActionMaker>);

impl Module for OwnActions {
    fn name(&self) -> &str {
        "OwnActions"
    }

    fn view_controllers(&self) -> Vec<Box<dyn ravenrs_app::ViewController>> {
        vec![Box::new(OwnActionsController(self.0.iter().map(|make| make()).collect()))]
    }
}

struct OwnActionsController(Vec<ravenrs_app::Action>);

impl ravenrs_app::ViewController for OwnActionsController {
    fn id(&self) -> &str {
        "OwnActions"
    }

    fn actions(&self) -> Vec<ravenrs_app::Action> {
        self.0.clone()
    }
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App").field("language", &self.language).finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl App {
    /// An application with this title, and nothing in it yet.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            builder: Application::builder(title),
            language: Language::default(),
            texts: Vec::new(),
            modules: Vec::new(),
            editors: EditorRegistry::default(),
            seed: None,
            storage: None,
            kept: None,
            list_editors: Vec::new(),
            attachment_store: None,
            model_store: None,
            steps: Vec::new(),
            due_notice: true,
            administrator: None,
            security: None,
            theme: None,
            themes: Vec::new(),
            brand: None,
            brand_subtitle: None,
            counts: std::collections::HashMap::new(),
            counter: false,
            menu: (false, false, false, false),
            sections: std::collections::HashMap::new(),
            actions: Vec::new(),
        }
    }

    /// What the administrator of an installation set in the model, as a difference in JSON. Fields
    /// it adds to an entity reach storage too.
    pub fn administrator_settings(mut self, difference: impl Into<String>) -> Self {
        self.administrator = Some(difference.into());
        self
    }

    /// The records of an entity no storage keeps, for its list and its forms.
    pub fn records_of(
        mut self,
        entity: impl Into<String>,
        source: impl Fn() -> Vec<ravenrs_app::Object> + 'static,
    ) -> Self {
        let entity = entity.into();
        self.steps.push(Box::new(move |session| session.use_records(entity, source)));
        self
    }

    /// The records of a list no storage keeps, inside a form of this entity.
    pub fn collection_of(
        mut self,
        entity: impl Into<String>,
        field: impl Into<String>,
        source: impl Fn(&ravenrs_app::Object) -> Vec<ravenrs_app::Object> + 'static,
    ) -> Self {
        let (entity, field) = (entity.into(), field.into());
        self.steps.push(Box::new(move |session| session.use_collection(entity, field, source)));
        self
    }

    /// The language of its screens.
    pub fn language(mut self, language: Language) -> Self {
        self.language = language;
        self
    }

    /// Adds or replaces words of its screens, and of any component in them, as a flat JSON of keys
    /// in the language of this code: `{ "ui.save": "Gravar" }`. The keys that come with it are in
    /// `ravenrs-app-i18n`; keys of its own, for its modules, go here too, and screens read them with
    /// [`Session::texts`](crate::Session::texts). Given more than once, the last one wins.
    pub fn texts(mut self, language: impl Into<String>, json: impl Into<String>) -> Self {
        self.texts.push((language.into(), json.into()));
        self
    }

    /// Adds a record declared as a struct.
    pub fn entity<T: BusinessObject>(mut self) -> Self {
        self.builder = self.builder.entity_of::<T>();
        self
    }

    /// Adds a record declared at run time.
    pub fn entity_info(mut self, entity: ravenrs_app::EntityInfo) -> Self {
        self.builder = self.builder.entity(entity);
        self
    }

    /// Adds an action of its own, with no module to write. It is made again for each window, so
    /// each one turns it on and off by itself; its target entity or view says where it shows.
    ///
    /// ```
    /// use ravenrs_app::{Action, BusinessObject, Selection};
    /// use ravenrs_app_ui::App;
    ///
    /// #[derive(BusinessObject)]
    /// struct Bill {
    ///     #[field(key)]
    ///     id: i64,
    ///     paid: bool,
    /// }
    ///
    /// let app = App::new("Contas").entity::<Bill>().action(|| {
    ///     Action::background("Pay", "Pagar", |job| {
    ///         for bill in job.selected() {
    ///             let mut bill = bill.clone();
    ///             bill.set("paid", true);
    ///             job.save(bill);
    ///         }
    ///         Ok(())
    ///     })
    ///     .target_entity("Bill")
    ///     .selection(Selection::RequireMultiple)
    /// });
    /// # let _ = app;
    /// ```
    pub fn action(mut self, make: impl Fn() -> ravenrs_app::Action + 'static) -> Self {
        self.actions.push(Rc::new(make));
        self
    }

    /// Adds a module of its own, over the one with the actions every application needs.
    pub fn module(mut self, module: impl Module + 'static) -> Self {
        self.modules.push(Box::new(move |builder| builder.module(module)));
        self
    }

    /// Controls of its own for fields.
    pub fn editors(mut self, editors: EditorRegistry) -> Self {
        self.editors = editors;
        self
    }

    /// The model in another language, as a difference in JSON. The one for its
    /// [`language`](Self::language), `en` or `pt-BR`, is the one used. Words of the screens, not of
    /// the model, go to [`texts`](Self::texts).
    pub fn translation(mut self, language: impl Into<String>, difference: impl Into<String>) -> Self {
        self.builder = self.builder.translation(language, difference);
        self
    }

    /// Gives actions and controllers something the application has.
    pub fn service<T: 'static>(mut self, service: T) -> Self {
        self.builder = self.builder.service(service);
        self
    }

    /// Adds a view of other views together.
    pub fn dashboard(mut self, dashboard: ravenrs_app::DashboardInfo) -> Self {
        self.builder = self.builder.dashboard(dashboard);
        self
    }

    /// A way to show a list, for the model to pick by name.
    pub fn list_editor(
        mut self,
        name: impl Into<String>,
        editor: impl Fn(&crate::ListEditorRequest) -> AnyView + 'static,
    ) -> Self {
        self.list_editors.push((name.into(), Rc::new(editor)));
        self
    }

    /// Keeps the content of attached files there, apart from the records.
    pub fn attachment_store(mut self, store: impl AttachmentStore + 'static) -> Self {
        self.attachment_store = Some(Rc::new(store));
        self
    }

    /// Keeps the person's own settings there.
    pub fn model_store(mut self, store: impl ModelStore + 'static) -> Self {
        self.model_store = Some(Rc::new(store));
        self
    }

    /// What is in its records when it opens, kept with a commit once this is done.
    pub fn seed(mut self, seed: impl FnOnce(&mut dyn ObjectSpace) -> Result<(), String> + 'static) -> Self {
        self.seed = Some(Box::new(seed));
        self
    }

    /// Keeps the records and the person's own settings in `storage` between runs: a
    /// [`FileStorage`](ravenrs_app::FileStorage) folder on the desktop, the browser's IndexedDB
    /// on the web. The records stay in memory while the app runs and are written after every
    /// commit, under `records`; the settings go under `settings`. The [`seed`](Self::seed) runs
    /// only the first time, while nothing was kept yet.
    pub fn keep_in(mut self, storage: impl ravenrs_app::Storage + 'static) -> Self {
        let storage: Rc<dyn ravenrs_app::Storage> = Rc::new(storage);
        self.model_store = Some(Rc::new(ravenrs_app::StoredModel::new(storage.clone(), "settings")));
        self.kept = Some(storage);
        self
    }

    /// Keeps records elsewhere than in memory: this makes the unit of work of each view.
    pub fn storage<S: ObjectSpace + 'static>(mut self, space: impl Fn() -> S + 'static) -> Self {
        self.storage = Some(Box::new(move |_| {
            Rc::new(move || Rc::new(RefCell::new(space())) as Rc<RefCell<dyn ObjectSpace>>)
        }));
        self
    }

    /// Keeps records elsewhere than in memory, in something made from the entities as the model
    /// has them, with the fields its layers added: this makes what makes the unit of work of each view.
    pub fn storage_for<S, F>(mut self, make: impl FnOnce(&[ravenrs_app::EntityInfo]) -> F + 'static) -> Self
    where
        S: ObjectSpace + 'static,
        F: Fn() -> S + 'static,
    {
        self.storage = Some(Box::new(move |application| {
            let space = make(application.entities());
            Rc::new(move || Rc::new(RefCell::new(space())) as Rc<RefCell<dyn ObjectSpace>>)
        }));
        self
    }

    /// For this person: every frame goes by what they can do, and what the application itself
    /// needs in its records is put there through `unsecured`.
    pub(crate) fn secured(
        mut self,
        context: Rc<ravenrs_app::SecurityContext>,
        unsecured: ravenrs_app::SpaceMaker,
    ) -> Self {
        self.seed = None;
        self.security = Some((context, unsecured));
        self
    }

    /// Says who is signed in on the window, and how they leave.
    pub(crate) fn signed_in(mut self, name: String, sign_out: impl Fn() + 'static) -> Self {
        let sign_out: Rc<dyn Fn()> = Rc::new(sign_out);
        self.steps.push(Box::new(move |session| {
            session.use_account(crate::session::Account { name, sign_out });
            session.register_control(
                crate::model_editor::MODEL_EDITOR,
                crate::model_editor::model_editor(session),
            );
        }));
        self
    }

    /// Says who is signed in somewhere else, on a server, and how they leave.
    pub fn signed_in_remotely(self, name: String, sign_out: impl Fn() + 'static) -> Self {
        self.signed_in(name, sign_out)
    }

    /// Keeps what people choose for themselves, as the theme, here.
    pub fn settings(self, store: impl ravenrs_app::SettingsStore + 'static) -> Self {
        let store: Rc<dyn ravenrs_app::SettingsStore> = Rc::new(store);
        self.with_session(move |session| session.use_settings(store))
    }

    /// Keeps them in storage, if storage knows where.
    pub(crate) fn settings_over(
        self,
        space: ravenrs_app::SpaceMaker,
        known: &[ravenrs_app::EntityInfo],
    ) -> Self {
        if known.iter().any(|entity| entity.name == ravenrs_app::APP_SETTING) {
            self.settings(ravenrs_app::RecordSettings::new(space))
        } else {
            self
        }
    }

    /// Whether the session opens with a message per entity with a `DueDigest`, what is overdue
    /// and what falls due as each person chose; on unless turned off, for an application that
    /// shows the summary elsewhere with [`show_due_digests`](crate::show_due_digests).
    pub fn due_digest_notice(mut self, on: bool) -> Self {
        self.due_notice = on;
        self
    }

    /// Runs this with its session, once it is put together, for what needs a session from outside.
    pub fn with_session(mut self, then: impl FnOnce(&crate::Session) + 'static) -> Self {
        self.steps.push(Box::new(then));
        self
    }

    /// Starts on this theme, the look of an application with a look of its own.
    pub fn theme(mut self, theme: ravenrs_style::Theme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Shows `mark`, such as an `IconTile` or an `Image`, beside the title at the top of the
    /// navigation; see [`AppShell::brand`](crate::AppShell::brand).
    pub fn brand(mut self, mark: impl ravenrs_widgets::View + 'static) -> Self {
        self.brand = Some(Rc::new(Box::new(mark)));
        self
    }

    /// A line under the title of the brand, such as the organization this is.
    pub fn brand_subtitle(mut self, text: impl Into<String>) -> Self {
        self.brand_subtitle = Some(text.into());
        self
    }

    /// A count beside the navigation item `item`, such as the lessons waiting for attendance,
    /// worked out again whenever records change; see
    /// [`AppShell::navigation_count`](crate::AppShell::navigation_count).
    pub fn navigation_count(
        mut self,
        item: impl Into<String>,
        count: impl Fn(&crate::Session) -> Option<crate::NavigationCount> + 'static,
    ) -> Self {
        self.counts.insert(item.into(), Rc::new(count));
        self
    }

    /// Offers only these themes in the menu, such as the application's own light and dark, instead
    /// of the three of RavenRS; see [`AppShell::themes`](crate::AppShell::themes).
    pub fn themes(mut self, themes: impl IntoIterator<Item = ravenrs_style::Theme>) -> Self {
        self.themes = themes.into_iter().collect();
        self
    }

    /// Draws the navigation tighter, each item in one short row, as [`AppShell::compact_navigation`](crate::AppShell::compact_navigation).
    pub fn compact_navigation(mut self, on: bool) -> Self {
        self.menu.0 = on;
        self
    }

    /// Puts first in the navigation an item that opens the commands (⌘K), as
    /// [`AppShell::navigation_search`](crate::AppShell::navigation_search).
    pub fn navigation_search(mut self, on: bool) -> Self {
        self.menu.1 = on;
        self
    }

    /// Puts at the foot of the navigation an item, and ⌘B, that folds it to its icons, as
    /// [`AppShell::navigation_collapse`](crate::AppShell::navigation_collapse).
    pub fn navigation_collapse(mut self, on: bool) -> Self {
        self.menu.2 = on;
        self
    }

    /// Shows the application inside another's window, as a page of it, as
    /// [`AppShell::inside_another`](crate::AppShell::inside_another): ⌘K, ⌘B and the theme stay the
    /// outer one's.
    pub fn inside_another(mut self, on: bool) -> Self {
        self.menu.3 = on;
        self
    }

    /// Gathers the navigation group `group` under the title `section`. The group then shows as one
    /// item, with its own items in a submenu that is open while the screen is one of them, and
    /// groups that follow each other in the same section share the title, as "Cadastros" over
    /// "Pessoas" and "Turmas". A group in no section keeps its own title.
    pub fn navigation_section(mut self, group: impl Into<String>, section: impl Into<String>) -> Self {
        self.sections.insert(group.into(), section.into());
        self
    }

    /// Arranges the window for use at a counter: see [`CounterTemplate`](crate::CounterTemplate).
    pub fn counter(mut self) -> Self {
        self.counter = true;
        self
    }

    /// Puts it together, or says what is wrong with how it was declared.
    pub fn build(self) -> Result<AnyView, ModelError> {
        let texts = texts_of(self.language, &self.texts)?;
        let words = Words::from_texts(&texts);
        let mut builder = self.builder.module(SystemModule::with_words(words.clone()));
        for add in self.modules {
            builder = add(builder);
        }
        if !self.actions.is_empty() {
            builder = builder.module(OwnActions(self.actions));
        }
        let mut application = builder.build()?;
        if let Some(text) = &self.administrator {
            let difference = ravenrs_app::Diff::parse(text)?;
            application.layers_mut().put(&ravenrs_app::ModelLayer::Administrator, difference);
        }
        // Before storage is made, for it to know the fields the layers add.
        if let Some(store) = &self.model_store {
            application.layers_mut().load(&ravenrs_app::ModelLayer::User, &**store)?;
        }
        application.set_language(self.language.code())?;
        let unsecured = self.security.as_ref().map(|(_, unsecured)| unsecured.clone());
        if let Some((context, _)) = &self.security {
            application.set_security(context.clone());
        }
        let mut restored = false;
        let factory: SpaceFactory = match (self.storage, self.kept) {
            (Some(storage), _) => storage(&application),
            (None, Some(kept)) => {
                let database = MemoryDatabase::new(application.entities().to_vec())?
                    .stored_in(kept, "records")
                    .map_err(|e| ModelError(e.to_string()))?;
                restored = database.was_restored();
                Rc::new(move || Rc::new(RefCell::new(database.space())) as Rc<RefCell<dyn ObjectSpace>>)
            }
            (None, None) => {
                let database = MemoryDatabase::new(application.entities().to_vec())?;
                Rc::new(move || Rc::new(RefCell::new(database.space())) as Rc<RefCell<dyn ObjectSpace>>)
            }
        };
        match unsecured {
            Some(unsecured) => {
                let mut space = unsecured();
                application.run_initial_records(&mut *space).map_err(ModelError)?;
            }
            None => {
                let space = factory();
                let mut space = space.borrow_mut();
                application.run_initial_records(&mut *space).map_err(ModelError)?;
            }
        }
        if let Some(seed) = self.seed.filter(|_| !restored) {
            let space = factory();
            let mut space = space.borrow_mut();
            seed(&mut *space).map_err(ModelError)?;
            space.commit().map_err(|e| ModelError(e.to_string()))?;
        }
        let mut shell = AppShell::from_factory(application, factory, words, self.editors);
        if let Some(theme) = self.theme {
            shell = shell.theme(theme);
        }
        if !self.themes.is_empty() {
            shell = shell.themes(self.themes);
        }
        if let Some(mark) = self.brand {
            shell = shell.brand(SharedMark(mark));
            if let Some(subtitle) = self.brand_subtitle {
                shell = shell.brand_subtitle(subtitle);
            }
        }
        shell = shell.counts(Rc::new(self.counts)).sections(self.sections);
        let (compact, search, collapse, inside) = self.menu;
        shell = shell
            .compact_navigation(compact)
            .navigation_search(search)
            .navigation_collapse(collapse)
            .inside_another(inside);
        if self.counter {
            shell = shell.template(crate::CounterTemplate);
        }
        let session = shell.session();
        session.use_texts(texts.clone());
        session.set_access_words(ravenrs_app_a11y::AccessWords::for_language(self.language.code()));
        for (name, editor) in self.list_editors {
            session.register_list_editor(name, move |request| editor(request));
        }
        if let Some(store) = self.attachment_store {
            session.use_attachment_store(store);
        }
        for step in self.steps {
            step(&session);
        }
        if self.due_notice {
            crate::due::show_due_digests(&session);
        }
        if let Some(store) = self.model_store {
            session.use_model_store(store).map_err(ModelError)?;
        }
        Ok(Box::new(Localized::new(Labels::from_texts(&texts), shell)))
    }

    /// Puts it together, showing on the screen what is wrong with how it was declared.
    pub fn into_view(self) -> AnyView {
        self.build().unwrap_or_else(|error| Box::new(Alert::new("RavenRS", error.0).tone(Tone::Danger)))
    }
}

/// A mark given to [`App::brand`], kept for the shell to draw at each build.
struct SharedMark(Rc<ravenrs_widgets::AnyView>);

impl ravenrs_widgets::View for SharedMark {
    fn build(&self, cx: &mut ravenrs_widgets::BuildCx<'_>) -> ravenrs_widgets::NodeId {
        cx.child(&**self.0)
    }
}
