//! Shared state: the query tabs, the hub every callback clones, and run planning.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ravenrs::prelude::*;

use crate::sql;
use crate::store::{Connection, Favorite, Store};
use crate::tasks::Tasks;
use crate::text::char_to_byte;

/// What a tab shows after a query.
pub struct Output {
    pub data: GridData,
    pub columns: Vec<GridColumn>,
    pub rows: usize,
    pub millis: u128,
}

/// A query tab: its own SQL, caret, connection and results.
pub struct Tab {
    pub id: u64,
    pub icon: IconName,
    pub title: State<String>,
    pub sql: State<String>,
    pub cursor: State<Cursor>,
    pub connection: State<Option<String>>,
    pub completions: State<Vec<CodeCompletion>>,
    pub hover: State<Option<String>>,
    pub output: RefCell<Option<Output>>,
    pub running: State<bool>,
    pub note: State<String>,
    pub executed: RefCell<String>,
}

impl std::fmt::Debug for Tab {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Tab").field("id", &self.id).finish_non_exhaustive()
    }
}

/// The parts every dialog and toolbar share; cheap to clone into callbacks.
#[derive(Clone)]
pub struct Hub {
    pub store: Rc<RefCell<Store>>,
    pub tasks: Rc<Tasks>,
    pub tabs: Rc<RefCell<Vec<Rc<Tab>>>>,
    pub next: Rc<Cell<u64>>,
    pub active: State<u64>,
    pub status: State<String>,
    pub error: State<Option<String>>,
}

impl Hub {
    pub fn new(store: Rc<RefCell<Store>>) -> Self {
        Self {
            store,
            tasks: Rc::new(Tasks::new()),
            tabs: Rc::new(RefCell::new(Vec::new())),
            next: Rc::new(Cell::new(0)),
            active: State::new(0),
            status: State::new("Ready".to_owned()),
            error: State::new(None),
        }
    }

    pub fn tab(&self, id: u64) -> Option<Rc<Tab>> {
        self.tabs.borrow().iter().find(|tab| tab.id == id).cloned()
    }

    pub fn active_tab(&self) -> Option<Rc<Tab>> {
        self.tab(self.active.get())
    }

    /// A new SQL tab, following the window default unless `connection` pins it.
    pub fn open_query(&self, connection: Option<String>) -> Rc<Tab> {
        self.open_tab(connection, IconName::Code, None, None)
    }

    /// A tab that starts on `SELECT * FROM <table>`, as the explorer opens one.
    pub fn open_table(&self, table: &str) {
        let sql = format!("SELECT *\n  FROM {}\n WHERE ROWNUM <= 100", table.to_ascii_lowercase());
        self.open_tab(None, IconName::Table, Some(format!("{table} [todas]")), Some(sql));
    }

    fn open_tab(
        &self,
        connection: Option<String>,
        icon: IconName,
        title: Option<String>,
        sql: Option<String>,
    ) -> Rc<Tab> {
        let id = self.next.get() + 1;
        self.next.set(id);
        let title = title.unwrap_or_else(|| format!("consulta_{id}.sql"));
        let tab = Rc::new(Tab {
            id,
            icon,
            title: State::new(title),
            sql: State::new(sql.unwrap_or_default()),
            cursor: State::new(Cursor::default()),
            connection: State::new(connection),
            completions: State::new(Vec::new()),
            hover: State::new(None),
            output: RefCell::new(None),
            running: State::new(false),
            note: State::new(String::new()),
            executed: RefCell::new(String::new()),
        });
        self.tabs.borrow_mut().push(tab.clone());
        self.active.set(id);
        self.status.set("Nova consulta".to_owned());
        tab
    }

    pub fn close(&self, id: u64) {
        let mut tabs = self.tabs.borrow_mut();
        tabs.retain(|tab| tab.id != id);
        let remaining = tabs.last().map(|tab| tab.id).unwrap_or(0);
        drop(tabs);
        if remaining == 0 {
            self.open_query(None);
        } else if self.active.get() == id {
            self.active.set(remaining);
        }
    }

    pub fn set_active(&self, name: &str) {
        {
            let mut store = self.store.borrow_mut();
            store.set_active(name);
            let _ = store.save();
        }
        self.status.set(format!("Usando {name}"));
        self.error.set(None);
    }

    pub fn connection_for(&self, tab: &Tab) -> Option<Connection> {
        let store = self.store.borrow();
        tab.connection
            .get()
            .and_then(|name| store.connection(&name).cloned())
            .or_else(|| store.active_connection().cloned())
    }

    pub fn save_connection(&self, connection: Connection, editing: Option<String>) {
        let mut store = self.store.borrow_mut();
        if let Some(previous) = editing.as_deref().filter(|previous| *previous != connection.name) {
            store.remove_connection(previous);
        }
        store.upsert_connection(connection.clone());
        store.set_active(&connection.name);
        let _ = store.save();
        self.status.set(format!("Conexão {} salva", connection.name));
    }

    pub fn remove_connection(&self, name: &str) {
        let mut store = self.store.borrow_mut();
        store.remove_connection(name);
        let _ = store.save();
        self.status.set(format!("Conexão {name} removida"));
    }

    pub fn add_favorite(&self, name: &str, sql: &str) {
        if sql.trim().is_empty() {
            self.error.set(Some("Escreva uma consulta antes de salvar um favorito.".to_owned()));
            return;
        }
        let mut store = self.store.borrow_mut();
        store.add_favorite(Favorite { name: name.trim().to_owned(), sql: sql.to_owned() });
        let _ = store.save();
        self.status.set(format!("Favorito {name} salvo"));
    }

    pub fn remove_favorite(&self, name: &str) {
        let mut store = self.store.borrow_mut();
        store.remove_favorite(name);
        let _ = store.save();
        self.status.set(format!("Favorito {name} removido"));
    }

    /// Executes `text` in the tab, if a connection is available.
    pub fn execute(&self, tab: &Tab, text: String) {
        let pinned = tab.connection.get();
        let connection = match pinned {
            Some(name) => match self.store.borrow().connection(&name).cloned() {
                Some(connection) => connection,
                None => {
                    self.error.set(Some(format!(
                        "Esta aba está fixada em \"{name}\", que não existe mais. Escolha outra conexão na aba."
                    )));
                    return;
                }
            },
            None => match self.store.borrow().active_connection().cloned() {
                Some(connection) => connection,
                None => {
                    self.error.set(Some("Escolha uma conexão antes de executar.".to_owned()));
                    return;
                }
            },
        };
        let cleaned = sql::clean_statement(&text);
        if let Err(reason) = sql::validate_query(&cleaned) {
            self.error.set(Some(reason));
            return;
        }
        if text.trim().is_empty() {
            self.error.set(Some("Não há SQL para executar.".to_owned()));
            return;
        }
        let max_rows = self.store.borrow().data.settings.max_rows.max(1);
        *tab.executed.borrow_mut() = cleaned.clone();
        tab.running.set(true);
        tab.note.set("Executando…".to_owned());
        self.error.set(None);
        self.status.set(format!("Executando em {}", connection.name));
        self.tasks.run_query(tab.id, &connection, &cleaned, max_rows);
    }

    /// Decides what "Run query" runs: the selection, or the statement under the caret.
    pub fn plan_run(&self, tab: &Tab) -> RunPlan {
        let text = tab.sql.get();
        let caret = tab.cursor.get().caret;
        let selection = tab.cursor.get().selection();
        let chosen = match selection {
            Some((start, end)) => {
                let start = char_to_byte(&text, start);
                let end = char_to_byte(&text, end);
                text[start..end].to_owned()
            }
            None => {
                let offset = char_to_byte(&text, caret);
                match sql::statement_at(&text, offset) {
                    Some(statement) => statement.text,
                    None => String::new(),
                }
            }
        };
        let cleaned = sql::clean_statement(&chosen);
        if cleaned.trim().is_empty() {
            return RunPlan::Error("Posicione o cursor em uma instrução, ou selecione uma.".to_owned());
        }
        let binds = sql::extract_binds(&cleaned);
        if binds.is_empty() {
            return RunPlan::Run(cleaned);
        }
        RunPlan::Binds(cleaned, binds)
    }

    pub fn persist_async(&self) {
        let store = self.store.borrow().clone();
        std::thread::spawn(move || {
            let _ = store.save();
        });
    }
}

pub enum RunPlan {
    Run(String),
    Binds(String, Vec<String>),
    Error(String),
}

pub struct Binds {
    pub tab: u64,
    pub sql: String,
    pub fields: Vec<(String, State<String>)>,
}

/// Runs the active tab (or asks for bind values first).
pub fn run_here(hub: &Hub, binds: &Rc<RefCell<Option<Binds>>>, binds_open: &State<bool>) {
    let Some(tab) = hub.active_tab() else {
        return;
    };
    match hub.plan_run(&tab) {
        RunPlan::Run(text) => hub.execute(&tab, text),
        RunPlan::Error(reason) => hub.error.set(Some(reason)),
        RunPlan::Binds(text, names) => {
            let fields = names
                .into_iter()
                .map(|name| {
                    let state = State::new(String::new());
                    (name, state)
                })
                .collect();
            *binds.borrow_mut() = Some(Binds { tab: tab.id, sql: text, fields });
            binds_open.set(true);
        }
    }
}

pub fn run_binds(hub: &Hub, binds: &Rc<RefCell<Option<Binds>>>) {
    let Some(prompt) = binds.borrow_mut().take() else {
        return;
    };
    let mut values = std::collections::HashMap::new();
    for (name, state) in &prompt.fields {
        values.insert(name.clone(), state.get());
    }
    let text = sql::apply_binds(&prompt.sql, &values);
    if let Some(tab) = hub.tab(prompt.tab) {
        hub.execute(&tab, text);
    }
}
