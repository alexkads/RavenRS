//! The application: state, background task plumbing and the main window layout.

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs::prelude::*;

use crate::dialogs;
use crate::model::{Binds, Hub, Output, Tab, run_here};
use crate::schema;
use crate::sql;
use crate::store::{HistoryEntry, Store, now_utc};
use crate::tasks::Outcome;
use crate::text::{completions_for, export_grid, hover_text};

pub struct App {
    pub hub: Hub,
    pub connections_open: State<bool>,
    pub form_open: State<bool>,
    pub form_name: State<String>,
    pub form_url: State<String>,
    pub form_user: State<String>,
    pub form_sso: State<bool>,
    pub form_secret: State<String>,
    pub form_note: State<String>,
    pub form_editing: Rc<RefCell<Option<String>>>,
    pub history_open: State<bool>,
    pub favorites_open: State<bool>,
    pub objects_open: State<bool>,
    pub object_filter: State<String>,
    pub favorite_name_open: State<bool>,
    pub favorite_name: State<String>,
    pub binds: Rc<RefCell<Option<Binds>>>,
    pub binds_open: State<bool>,
}

impl std::fmt::Debug for App {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("App").finish_non_exhaustive()
    }
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        let store = Rc::new(RefCell::new(Store::load()));
        let hub = Hub::new(store);
        hub.open_query(None);
        // The schema index is ~28k objects: load it off the UI thread so completion is instant later.
        std::thread::spawn(|| {
            let _ = schema::schema().len();
        });
        Self {
            hub,
            connections_open: State::new(false),
            form_open: State::new(false),
            form_name: State::new(String::new()),
            form_url: State::new(String::new()),
            form_user: State::new(String::new()),
            form_sso: State::new(false),
            form_secret: State::new(String::new()),
            form_note: State::new(String::new()),
            form_editing: Rc::new(RefCell::new(None)),
            history_open: State::new(false),
            favorites_open: State::new(false),
            objects_open: State::new(false),
            object_filter: State::new(String::new()),
            favorite_name_open: State::new(false),
            favorite_name: State::new(String::new()),
            binds: Rc::new(RefCell::new(None)),
            binds_open: State::new(false),
        }
    }

    fn poll(&self) {
        for outcome in self.hub.tasks.poll() {
            match outcome {
                Outcome::Queried { tab, result } => self.finish_query(tab, result),
                Outcome::Tested { name, result } => match result {
                    Ok(true) => self.form_note.set(format!("{name}: login accepted")),
                    Ok(false) => self.form_note.set(format!("{name}: login rejected")),
                    Err(reason) => self.form_note.set(format!("{name}: {reason}")),
                },
                Outcome::Installed { name, result } => match result {
                    Ok(()) => self.form_note.set(format!("{name}: SQL runner installed")),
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
                let columns: Vec<GridColumn> =
                    result.columns.iter().map(|name| GridColumn::text(name.clone()).width(170.0)).collect();
                let rows: Vec<Vec<Value>> = result
                    .rows
                    .iter()
                    .map(|row| row.iter().map(|cell| Value::Text(cell.clone())).collect())
                    .collect();
                *tab.output.borrow_mut() =
                    Some(Output { data: GridData::new(rows), columns, rows: count, millis });
                let note = format!("{count} rows in {millis} ms");
                tab.note.set(note.clone());
                self.hub.status.set(note.clone());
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
            .unwrap_or_else(|| "(none)".to_owned());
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

    fn toolbar(&self) -> AnyView {
        let hub = self.hub.clone();
        let open_connections = self.connections_open.clone();
        let open_history = self.history_open.clone();
        let open_favorites = self.favorites_open.clone();
        let open_objects = self.objects_open.clone();
        let open_favorite_name = self.favorite_name_open.clone();
        let new_hub = hub.clone();
        let run_hub = hub.clone();
        let binds = self.binds.clone();
        let binds_open = self.binds_open.clone();
        let format_hub = hub.clone();
        let save_hub = self.hub.clone();

        Box::new(
            HStack::new((
                Text::new("Raven Fusion SQL").style(TextStyle::Headline),
                Spacer::new(),
                Button::new("New query").style(ButtonStyle::Ghost).on_click(move || {
                    new_hub.open_query(None);
                }),
                Button::new("Run query").on_click(move || run_here(&run_hub, &binds, &binds_open)),
                Button::new("Format SQL").style(ButtonStyle::Ghost).on_click(move || {
                    if let Some(tab) = format_hub.active_tab() {
                        let text = tab.sql.get();
                        if !text.trim().is_empty() {
                            tab.sql.set(sql::format_sql(&text));
                        }
                    }
                }),
                Button::new("Save favorite").style(ButtonStyle::Ghost).on_click(move || {
                    if let Some(tab) = save_hub.active_tab() {
                        if tab.sql.get().trim().is_empty() {
                            save_hub.error.set(Some("Write a query before saving a favorite.".to_owned()));
                        } else {
                            open_favorite_name.set(true);
                        }
                    }
                }),
                Button::new("Manage connections")
                    .style(ButtonStyle::Ghost)
                    .on_click(move || open_connections.set(true)),
                Button::new("Show history")
                    .style(ButtonStyle::Ghost)
                    .on_click(move || open_history.set(true)),
                Button::new("Show favorites")
                    .style(ButtonStyle::Ghost)
                    .on_click(move || open_favorites.set(true)),
                Button::new("Browse objects")
                    .style(ButtonStyle::Ghost)
                    .on_click(move || open_objects.set(true)),
            ))
            .spacing(8.0)
            .padding((12.0, 16.0))
            .align(Align::Center),
        )
    }

    fn tab_strip(&self) -> AnyView {
        let documents: Vec<DocumentTab> =
            self.hub.tabs.borrow().iter().map(|tab| DocumentTab::new(tab.id, tab.title.get())).collect();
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

    fn workspace(&self) -> AnyView {
        let Some(tab) = self.hub.active_tab() else {
            return Box::new(Text::new("No query tab").padding(24.0));
        };
        Box::new(Splitter::vertical(self.editor_area(&tab), self.results_area(&tab)).ratio(0.42).grow(1.0))
    }

    fn editor_area(&self, tab: &Rc<Tab>) -> AnyView {
        let names: Vec<String> = self
            .hub
            .store
            .borrow()
            .data
            .connections
            .iter()
            .map(|connection| connection.name.clone())
            .collect();
        let mut options = vec!["Window default".to_owned()];
        options.extend(names.iter().cloned());

        let current = tab
            .connection
            .get()
            .and_then(|name| names.iter().position(|candidate| candidate == &name))
            .map(|index| index + 1)
            .unwrap_or(0);
        let connection_state = tab.connection.clone();
        let names_for_set = names.clone();
        let connection_binding = Binding::new(
            move || current,
            move |value: usize| {
                let chosen =
                    if value == 0 { None } else { names_for_set.get(value.saturating_sub(1)).cloned() };
                connection_state.set(chosen);
            },
        );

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

        let note = tab.note.get();
        let running = tab.running.get();
        let hub = self.hub.clone();
        let binds = self.binds.clone();
        let binds_open = self.binds_open.clone();
        let connection_hub = self.hub.clone();
        let connection_names = names.clone();
        let use_connection = tab.connection.clone();

        Box::new(
            VStack::new((
                HStack::new((
                    Text::new("Connection").style(TextStyle::Caption).foreground(Semantic::InkMuted),
                    Select::new(connection_binding, options).width(280.0).label("Connection"),
                    Button::new("Run query")
                        .icon(IconName::Play)
                        .disabled(running)
                        .on_click(move || run_here(&hub, &binds, &binds_open)),
                    if running {
                        Text::new("Running…").style(TextStyle::Callout).foreground(Semantic::InkMuted)
                    } else {
                        Text::new(note.clone()).style(TextStyle::Callout).foreground(Semantic::InkMuted)
                    },
                    Spacer::new(),
                    Button::new("Use connection").style(ButtonStyle::Ghost).on_click(move || {
                        if let Some(name) =
                            use_connection.get().or_else(|| connection_hub.store.borrow().data.active.clone())
                        {
                            connection_hub.set_active(&name);
                        } else if let Some(first) = connection_names.first() {
                            connection_hub.set_active(first);
                        }
                    }),
                ))
                .spacing(8.0)
                .align(Align::Center)
                .padding((8.0, 16.0)),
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
                    .fill(),
            ))
            .spacing(0.0)
            .grow(1.0),
        )
    }

    fn results_area(&self, tab: &Rc<Tab>) -> AnyView {
        let output = tab.output.borrow();
        match output.as_ref() {
            Some(output) => {
                let rows = output.rows;
                let millis = output.millis;
                let grid = DataGrid::new(output.data.clone(), output.columns.clone())
                    .filter_row(true)
                    .search_panel(true)
                    .on_export_file(export_grid);
                Box::new(
                    VStack::new((
                        HStack::new((
                            Text::new(format!("{rows} rows · {millis} ms"))
                                .style(TextStyle::Caption)
                                .foreground(Semantic::InkMuted),
                            Spacer::new(),
                            Text::new("Sort, filter and export with the grid toolbar")
                                .style(TextStyle::Caption)
                                .foreground(Semantic::InkMuted),
                        ))
                        .padding((4.0, 16.0)),
                        grid,
                    ))
                    .spacing(0.0)
                    .grow(1.0),
                )
            }
            None => {
                let message = if tab.running.get() {
                    "Running…".to_owned()
                } else if tab.note.get().is_empty() {
                    "Run a query to see rows here.".to_owned()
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

    fn status_bar(&self) -> AnyView {
        let error = self.hub.error.get();
        let connection = self
            .hub
            .active_tab()
            .and_then(|tab| self.hub.connection_for(&tab))
            .map(|connection| connection.name)
            .unwrap_or_else(|| "no connection".to_owned());
        let status = self.hub.status.get();
        let center = error.unwrap_or(status);
        Box::new(
            StatusBar::new()
                .left((StatusBar::text("Raven Fusion SQL"),))
                .center((StatusBar::text(center),))
                .right((StatusBar::text(connection),)),
        )
    }
}

impl View for App {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        self.hub.tasks.attach(cx.ui_waker());
        self.poll();
        let mut children: Vec<AnyView> =
            vec![self.toolbar(), self.tab_strip(), self.workspace(), self.status_bar()];
        children.extend(dialogs::overlays(self));
        let root = VStack::new(children).spacing(0.0).grow(1.0);
        cx.child(&root)
    }
}
