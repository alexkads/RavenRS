//! The window: title bar, activity rail, explorer, tabs, editor, results and status bar.

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs::prelude::*;

use crate::dialogs;
use crate::model::{Hub, Output, Tab, run_here};
use crate::schema;
use crate::shell::save_query;
use crate::store::{HistoryEntry, Store, now_utc};
use crate::tasks::Outcome;
use crate::text::{build_grid, completions_for, hover_text};

pub use crate::state::App;

impl App {
    pub fn new() -> Self {
        Self::from_store(Store::load())
    }

    /// Builds the window over an existing store, which is also how `--demo` seeds data.
    pub fn from_store(store: Store) -> Self {
        let store = Rc::new(RefCell::new(store));
        let settings = store.borrow().data.settings.clone();
        let hub = Hub::new(store);
        hub.open_query(None);
        // The object index is ~28k rows: load it off the UI thread.
        std::thread::spawn(|| {
            let _ = schema::schema().len();
        });
        Self {
            hub,
            rail: State::new(0),
            filter: State::new(String::new()),
            pinned: State::new(Vec::new()),
            expanded: State::new(Vec::new()),
            connections_open: State::new(false),
            form_open: State::new(false),
            form_name: State::new(String::new()),
            form_url: State::new(String::new()),
            form_user: State::new(String::new()),
            form_sso: State::new(false),
            form_secret: State::new(String::new()),
            form_note: State::new(String::new()),
            form_editing: Rc::new(RefCell::new(None)),
            favorite_name_open: State::new(false),
            favorite_name: State::new(String::new()),
            binds: Rc::new(RefCell::new(None)),
            binds_open: State::new(false),
            settings_max_rows: State::new(settings.max_rows.to_string()),
            settings_delimiter: State::new(settings.delimiter.clone()),
            settings_note: State::new(String::new()),
        }
    }

    fn poll(&self) {
        for outcome in self.hub.tasks.poll() {
            match outcome {
                Outcome::Queried { tab, result } => self.finish_query(tab, result),
                Outcome::Tested { name, result } => match result {
                    Ok(true) => self.form_note.set(format!("{name}: login aceito")),
                    Ok(false) => self.form_note.set(format!("{name}: login recusado")),
                    Err(reason) => self.form_note.set(format!("{name}: {reason}")),
                },
                Outcome::Installed { name, result } => match result {
                    Ok(()) => self.form_note.set(format!("{name}: runner instalado")),
                    Err(reason) => self.form_note.set(format!("{name}: {reason}")),
                },
            }
        }
    }

    fn finish_query(&self, id: u64, result: Result<crate::oracle::SqlResult, String>) {
        let Some(tab) = self.hub.tab(id) else {
            return;
        };
        tab.running.set(false);
        match result {
            Ok(result) => {
                let count = result.rows.len();
                let millis = result.elapsed.as_millis();
                let (columns, rows) = build_grid(&result);
                *tab.output.borrow_mut() =
                    Some(Output { data: GridData::new(rows), columns, rows: count, millis });
                let note = format!("{count} linhas em {millis} ms");
                tab.note.set(note.clone());
                self.hub.status.set(note);
                self.hub.error.set(None);
                self.record(&tab, count, millis as f64 / 1000.0, "success", None);
            }
            Err(message) => {
                tab.note.set(message.clone());
                self.hub.error.set(Some(message.clone()));
                self.record(&tab, 0, 0.0, "error", Some(message));
            }
        }
        self.hub.persist_async();
    }

    fn record(&self, tab: &Tab, rows: usize, seconds: f64, status: &str, error: Option<String>) {
        let connection = self
            .hub
            .connection_for(tab)
            .map(|connection| connection.name)
            .unwrap_or_else(|| "(nenhuma)".to_owned());
        let entry = HistoryEntry {
            sql: tab.executed.borrow().clone(),
            connection,
            rows,
            seconds,
            date: now_utc(),
            status: status.to_owned(),
            error,
        };
        self.hub.store.borrow_mut().add_history(entry);
    }

    pub(crate) fn window_title(&self) -> String {
        match self.hub.store.borrow().active_connection().cloned() {
            Some(connection) => format!("Raven SQL — {} ({})", connection.name, connection.username),
            None => "Raven SQL — sem conexão".to_owned(),
        }
    }

    fn sidebar(&self) -> AnyView {
        let body = match self.rail.get() {
            0 => self.explorer(),
            1 => self.favorites(),
            2 => self.history(),
            _ => self.settings(),
        };
        Box::new(VStack::new((body,)).spacing(0.0).width(260.0).grow(1.0).background(Semantic::Surface))
    }

    fn workspace(&self) -> AnyView {
        let Some(tab) = self.hub.active_tab() else {
            return Box::new(Text::new("Nenhuma aba aberta").padding(24.0));
        };
        Box::new(
            VStack::new((
                self.tab_strip(),
                Divider::horizontal(),
                Splitter::vertical(self.editor_pane(&tab), self.results_pane(&tab)).ratio(0.40).grow(1.0),
            ))
            .spacing(0.0)
            .grow(1.0),
        )
    }

    fn tab_strip(&self) -> AnyView {
        let documents: Vec<DocumentTab> = self
            .hub
            .tabs
            .borrow()
            .iter()
            .map(|tab| DocumentTab::new(tab.id, tab.title.get()).icon(tab.icon))
            .collect();
        let close_hub = self.hub.clone();
        let new_hub = self.hub.clone();
        Box::new(
            DocumentTabs::new(documents, self.hub.active.binding())
                .on_close(move |id| close_hub.close(id))
                .on_new(move || {
                    new_hub.open_query(None);
                }),
        )
    }

    fn editor_pane(&self, tab: &Rc<Tab>) -> AnyView {
        let sql_state = tab.sql.clone();
        let sql_binding = Binding::new(
            {
                let sql_state = tab.sql.clone();
                move || sql_state.get()
            },
            move |value: String| sql_state.set(value),
        );
        let completion_sql = tab.sql.clone();
        let completion_state = tab.completions.clone();
        let hover_sql = tab.sql.clone();
        let hover_state = tab.hover.clone();
        let hub = self.hub.clone();
        let binds = self.binds.clone();
        let binds_open = self.binds_open.clone();
        let save_hub = self.hub.clone();
        Box::new(
            VStack::new((
                CodeEditor::new(sql_binding)
                    .language(CodeLanguage::Plain)
                    .line_numbers(true)
                    .caret(tab.cursor.clone())
                    .completions(tab.completions.get())
                    .on_complete(move |index| {
                        let text = completion_sql.get();
                        completion_state.set(completions_for(&text, index));
                    })
                    .on_hover(move |index| {
                        let text = hover_sql.get();
                        hover_state.set(hover_text(&text, index));
                    })
                    .hover(tab.hover.get())
                    .indent(2)
                    .fill(),
                HStack::new((
                    Spacer::new(),
                    Button::new("Salvar")
                        .style(ButtonStyle::Secondary)
                        .on_click(move || save_query(&save_hub)),
                    Button::new("Executar")
                        .icon(IconName::Play)
                        .shortcut("⌘↵")
                        .disabled(tab.running.get())
                        .on_click(move || run_here(&hub, &binds, &binds_open)),
                ))
                .spacing(8.0)
                .padding((8.0, 12.0))
                .background(Semantic::Canvas),
            ))
            .spacing(0.0)
            .grow(1.0),
        )
    }

    fn results_pane(&self, tab: &Rc<Tab>) -> AnyView {
        let output = tab.output.borrow();
        match output.as_ref() {
            Some(output) => Box::new(
                VStack::new((DataGrid::new(output.data.clone(), output.columns.clone())
                    .toolbar(false)
                    .footer(false)
                    .filter_row(false)
                    .search_panel(false)
                    .row_height(30.0),))
                .spacing(0.0)
                .grow(1.0),
            ),
            None => {
                let message = if tab.running.get() {
                    "Executando…".to_owned()
                } else if tab.note.get().is_empty() {
                    "Execute uma consulta para ver as linhas aqui.".to_owned()
                } else {
                    tab.note.get()
                };
                Box::new(
                    VStack::new((Text::new(message)
                        .style(TextStyle::Callout)
                        .foreground(Semantic::InkMuted),))
                    .padding(24.0)
                    .grow(1.0),
                )
            }
        }
    }
}

impl View for App {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        self.hub.tasks.attach(cx.ui_waker());
        self.poll();
        let content: AnyView = Box::new(
            VStack::new((
                self.title_bar(),
                HStack::new((self.rail(), self.sidebar(), self.workspace()))
                    .spacing(0.0)
                    .align(Align::Stretch)
                    .grow(1.0),
                self.status_bar(),
            ))
            .spacing(0.0)
            .grow(1.0),
        );
        let mut layers: Vec<AnyView> = vec![content];
        layers.extend(dialogs::overlays(self));
        cx.child(&ZStack::new(layers))
    }
}
