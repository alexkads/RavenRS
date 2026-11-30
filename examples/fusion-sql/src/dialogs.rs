//! Dialogs: connections, the connection form, history, favorites, object search and binds.

use ravenrs::prelude::*;

use crate::app::App;
use crate::model::run_binds;
use crate::schema;
use crate::store::Connection;

/// Every dialog the window can show.
pub fn overlays(app: &App) -> Vec<AnyView> {
    vec![
        connections(app),
        connection_form(app),
        history(app),
        favorites(app),
        objects(app),
        favorite_name(app),
        binds(app),
    ]
}

fn short(sql: &str, limit: usize) -> String {
    let line = sql.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > limit {
        let cut: String = line.chars().take(limit.saturating_sub(1)).collect();
        format!("{cut}…")
    } else {
        line
    }
}

fn connections(app: &App) -> AnyView {
    let hub = app.hub.clone();
    let open = app.connections_open.clone();
    let form_open = app.form_open.clone();
    let form_name = app.form_name.clone();
    let form_url = app.form_url.clone();
    let form_user = app.form_user.clone();
    let form_sso = app.form_sso.clone();
    let form_secret = app.form_secret.clone();
    let form_note = app.form_note.clone();
    let editing = app.form_editing.clone();
    let list = hub.store.borrow().data.connections.clone();

    let mut rows: Vec<AnyView> = Vec::new();
    for connection in list {
        let use_hub = hub.clone();
        let use_name = connection.name.clone();
        let query_hub = hub.clone();
        let query_name = connection.name.clone();
        let remove_hub = hub.clone();
        let remove_name = connection.name.clone();
        let edit_connection = connection.clone();
        let (e_name, e_url, e_user, e_sso, e_secret) =
            (form_name.clone(), form_url.clone(), form_user.clone(), form_sso.clone(), form_secret.clone());
        let (e_note, e_open, e_editing) = (form_note.clone(), form_open.clone(), editing.clone());
        rows.push(Box::new(
            HStack::new((
                VStack::new((
                    Text::new(connection.name.clone()).style(TextStyle::Body),
                    Text::new(format!("{} · {}", connection.url, connection.username))
                        .style(TextStyle::Caption)
                        .foreground(Semantic::InkMuted),
                ))
                .spacing(0.0),
                Spacer::new(),
                Button::new("Use")
                    .style(ButtonStyle::Ghost)
                    .size(ButtonSize::Mini)
                    .on_click(move || use_hub.set_active(&use_name)),
                Button::new("New query").style(ButtonStyle::Ghost).size(ButtonSize::Mini).on_click(
                    move || {
                        query_hub.open_query(Some(query_name.clone()));
                    },
                ),
                Button::new("Edit").style(ButtonStyle::Ghost).size(ButtonSize::Mini).on_click(move || {
                    e_name.set(edit_connection.name.clone());
                    e_url.set(edit_connection.url.clone());
                    e_user.set(edit_connection.username.clone());
                    e_sso.set(edit_connection.sso);
                    e_secret.set(String::new());
                    e_note.set(String::new());
                    *e_editing.borrow_mut() = Some(edit_connection.name.clone());
                    e_open.set(true);
                }),
                Button::new("Remove")
                    .style(ButtonStyle::Danger)
                    .size(ButtonSize::Mini)
                    .on_click(move || remove_hub.remove_connection(&remove_name)),
            ))
            .spacing(8.0)
            .align(Align::Center)
            .padding((8.0, 0.0)),
        ));
    }

    let add = {
        let (a_name, a_url, a_user, a_sso, a_secret, a_note) = (
            form_name.clone(),
            form_url.clone(),
            form_user.clone(),
            form_sso.clone(),
            form_secret.clone(),
            form_note.clone(),
        );
        let (a_open, a_editing) = (form_open.clone(), editing.clone());
        Button::new("Add connection").on_click(move || {
            a_name.set(String::new());
            a_url.set("https://".to_owned());
            a_user.set(String::new());
            a_sso.set(false);
            a_secret.set(String::new());
            a_note.set(String::new());
            *a_editing.borrow_mut() = None;
            a_open.set(true);
        })
    };
    let close = open.clone();
    Box::new(
        Dialog::new(open.binding(), "Connections")
            .width(860.0)
            .description("One connection per Oracle Fusion environment. Each query tab remembers its own.")
            .content(ScrollView::new(rows).height(380.0))
            .action(add)
            .action(Button::new("Close").style(ButtonStyle::Secondary).on_click(move || close.set(false))),
    )
}

fn draft(
    name: &State<String>,
    url: &State<String>,
    user: &State<String>,
    sso: &State<bool>,
    secret: &State<String>,
    existing: Option<&Connection>,
) -> Connection {
    let typed = secret.get();
    let sso = sso.get();
    Connection {
        name: name.get().trim().to_owned(),
        url: url.get().trim().trim_end_matches('/').to_owned(),
        username: user.get().trim().to_owned(),
        sso,
        password: if sso {
            existing.and_then(|connection| connection.password.clone())
        } else if typed.is_empty() {
            existing.and_then(|connection| connection.password.clone())
        } else {
            Some(typed.clone())
        },
        token: if sso {
            if typed.is_empty() {
                existing.and_then(|connection| connection.token.clone())
            } else {
                Some(typed.clone())
            }
        } else {
            existing.and_then(|connection| connection.token.clone())
        },
    }
}

fn connection_form(app: &App) -> AnyView {
    let open = app.form_open.clone();
    let name = app.form_name.clone();
    let url = app.form_url.clone();
    let user = app.form_user.clone();
    let sso = app.form_sso.clone();
    let secret = app.form_secret.clone();
    let note = app.form_note.clone();
    let hub = app.hub.clone();
    let editing = app.form_editing.clone();
    let existing =
        editing.borrow().as_ref().and_then(|current| hub.store.borrow().connection(current).cloned());

    let test = {
        let (n, u, us, s, se) = (name.clone(), url.clone(), user.clone(), sso.clone(), secret.clone());
        let (note, tasks, existing) = (note.clone(), hub.tasks.clone(), existing.clone());
        Button::new("Test connection").style(ButtonStyle::Secondary).on_click(move || {
            let connection = draft(&n, &u, &us, &s, &se, existing.as_ref());
            if connection.url.is_empty() || connection.username.is_empty() {
                note.set("URL and user are required to test.".to_owned());
                return;
            }
            note.set("Testing…".to_owned());
            tasks.test_connection(&connection);
        })
    };
    let install = {
        let (n, u, us, s, se) = (name.clone(), url.clone(), user.clone(), sso.clone(), secret.clone());
        let (note, tasks, existing) = (note.clone(), hub.tasks.clone(), existing.clone());
        Button::new("Install runner").style(ButtonStyle::Secondary).on_click(move || {
            let connection = draft(&n, &u, &us, &s, &se, existing.as_ref());
            if connection.url.is_empty() || connection.username.is_empty() {
                note.set("URL and user are required to install.".to_owned());
                return;
            }
            note.set("Installing the BI Publisher runner…".to_owned());
            tasks.install_runner(&connection);
        })
    };
    let save = {
        let (n, u, us, s, se) = (name.clone(), url.clone(), user.clone(), sso.clone(), secret.clone());
        let (note, hub, editing, open) = (note.clone(), hub.clone(), editing.clone(), open.clone());
        let existing = existing.clone();
        Button::new("Save connection").on_click(move || {
            let connection = draft(&n, &u, &us, &s, &se, existing.as_ref());
            if connection.name.is_empty() || connection.url.is_empty() || connection.username.is_empty() {
                note.set("Name, URL and user are required.".to_owned());
                return;
            }
            let previous = editing.borrow().clone();
            hub.save_connection(connection, previous);
            note.set(String::new());
            open.set(false);
        })
    };
    let cancel = open.clone();
    Box::new(
        Dialog::new(open.binding(), "Connection")
            .width(620.0)
            .description("The query runs with the user's BI Publisher permissions; installing the runner needs the BI Administrator role.")
            .content(
                VStack::new((
                    FormField::new("Name", TextField::new(name.binding()).placeholder("DEV")),
                    FormField::new(
                        "Oracle Cloud URL",
                        TextField::new(url.binding()).placeholder("https://tenant.fa.us2.oraclecloud.com"),
                    ),
                    FormField::new(
                        "User",
                        TextField::new(user.binding()).placeholder("you@example.com"),
                    ),
                    FormField::new(
                        "SSO",
                        Toggle::new(sso.binding()).label("Use an SSO bearer token instead of a password"),
                    ),
                    FormField::new(
                        "Secret",
                        TextField::new(secret.binding())
                            .secure()
                            .placeholder("Password or token; empty keeps the stored one"),
                    ),
                    Text::new(note.get())
                        .style(TextStyle::Caption)
                        .foreground(Semantic::InkMuted),
                ))
                .spacing(12.0),
            )
            .action(test)
            .action(install)
            .action(save)
            .action(
                Button::new("Cancel")
                    .style(ButtonStyle::Ghost)
                    .on_click(move || cancel.set(false)),
            ),
    )
}

fn history(app: &App) -> AnyView {
    let open = app.history_open.clone();
    let hub = app.hub.clone();
    let entries = hub.store.borrow().data.history.clone();
    let mut rows: Vec<AnyView> = Vec::new();
    for entry in entries {
        let open_hub = hub.clone();
        let open_sql = entry.sql.clone();
        let close = open.clone();
        let run_hub = hub.clone();
        let run_sql = entry.sql.clone();
        let close_run = open.clone();
        rows.push(Box::new(
            HStack::new((
                VStack::new((
                    Text::new(short(&entry.sql, 90)).style(TextStyle::Body),
                    Text::new(format!(
                        "{} · {} rows · {:.1}s · {}",
                        entry.connection, entry.rows, entry.seconds, entry.date
                    ))
                    .style(TextStyle::Caption)
                    .foreground(Semantic::InkMuted),
                ))
                .spacing(0.0),
                Spacer::new(),
                Button::new("Open").style(ButtonStyle::Ghost).size(ButtonSize::Mini).on_click(move || {
                    if let Some(tab) = open_hub.active_tab() {
                        tab.sql.set(open_sql.clone());
                    }
                    close.set(false);
                }),
                Button::new("Run query").style(ButtonStyle::Ghost).size(ButtonSize::Mini).on_click(
                    move || {
                        if let Some(tab) = run_hub.active_tab() {
                            let text = run_sql.clone();
                            tab.sql.set(text.clone());
                            run_hub.execute(&tab, text);
                        }
                        close_run.set(false);
                    },
                ),
            ))
            .spacing(8.0)
            .align(Align::Center)
            .padding((8.0, 0.0)),
        ));
    }
    let close = open.clone();
    Box::new(
        Dialog::new(open.binding(), "SQL history")
            .width(880.0)
            .content(ScrollView::new(rows).height(420.0))
            .action(Button::new("Close").style(ButtonStyle::Secondary).on_click(move || close.set(false))),
    )
}

fn favorites(app: &App) -> AnyView {
    let open = app.favorites_open.clone();
    let hub = app.hub.clone();
    let entries = hub.store.borrow().data.favorites.clone();
    let mut rows: Vec<AnyView> = Vec::new();
    for favorite in entries {
        let open_hub = hub.clone();
        let sql = favorite.sql.clone();
        let close = open.clone();
        let remove_hub = hub.clone();
        let remove_name = favorite.name.clone();
        rows.push(Box::new(
            HStack::new((
                VStack::new((
                    Text::new(favorite.name.clone()).style(TextStyle::Body),
                    Text::new(short(&favorite.sql, 90))
                        .style(TextStyle::Caption)
                        .foreground(Semantic::InkMuted),
                ))
                .spacing(0.0),
                Spacer::new(),
                Button::new("Open").style(ButtonStyle::Ghost).size(ButtonSize::Mini).on_click(move || {
                    if let Some(tab) = open_hub.active_tab() {
                        tab.sql.set(sql.clone());
                    }
                    close.set(false);
                }),
                Button::new("Remove")
                    .style(ButtonStyle::Danger)
                    .size(ButtonSize::Mini)
                    .on_click(move || remove_hub.remove_favorite(&remove_name)),
            ))
            .spacing(8.0)
            .align(Align::Center)
            .padding((8.0, 0.0)),
        ));
    }
    let close = open.clone();
    Box::new(
        Dialog::new(open.binding(), "Favorites")
            .width(780.0)
            .content(ScrollView::new(rows).height(380.0))
            .action(Button::new("Close").style(ButtonStyle::Secondary).on_click(move || close.set(false))),
    )
}

fn objects(app: &App) -> AnyView {
    let open = app.objects_open.clone();
    let filter = app.object_filter.clone();
    let hub = app.hub.clone();
    let query = filter.get();
    let names = schema::schema().suggest(&query, 120);
    let mut rows: Vec<AnyView> = Vec::new();
    for name in names {
        let insert_hub = hub.clone();
        let table = name.to_owned();
        let columns = schema::schema().columns_of(&table).len();
        rows.push(Box::new(
            HStack::new((
                Text::new(table.clone()).style(TextStyle::Body),
                Spacer::new(),
                Text::new(format!("{columns} columns"))
                    .style(TextStyle::Caption)
                    .foreground(Semantic::InkMuted),
                Button::new("Insert").style(ButtonStyle::Ghost).size(ButtonSize::Mini).on_click(move || {
                    if let Some(tab) = insert_hub.active_tab() {
                        let mut text = tab.sql.get();
                        if !text.trim().is_empty() && !text.chars().last().is_some_and(|c| c.is_whitespace())
                        {
                            text.push(' ');
                        }
                        text.push_str(&table);
                        tab.sql.set(text);
                    }
                }),
            ))
            .spacing(8.0)
            .align(Align::Center)
            .padding((4.0, 0.0)),
        ));
    }
    let close = open.clone();
    Box::new(
        Dialog::new(open.binding(), "Oracle Fusion objects")
            .width(760.0)
            .description("Search the bundled index (27k tables and views) and insert a name.")
            .content(
                VStack::new((
                    TextField::new(filter.binding()).placeholder("PER_ALL_PEOPLE").autofocus(),
                    ScrollView::new(rows).height(400.0),
                ))
                .spacing(8.0),
            )
            .action(Button::new("Close").style(ButtonStyle::Secondary).on_click(move || close.set(false))),
    )
}

fn favorite_name(app: &App) -> AnyView {
    let open = app.favorite_name_open.clone();
    let name = app.favorite_name.clone();
    let hub = app.hub.clone();
    let save = {
        let (name, hub, open) = (name.clone(), hub.clone(), open.clone());
        Button::new("Save favorite").on_click(move || {
            let typed = name.get().trim().to_owned();
            if typed.is_empty() {
                return;
            }
            if let Some(tab) = hub.active_tab() {
                let sql = tab.sql.get();
                hub.add_favorite(&typed, &sql);
            }
            name.set(String::new());
            open.set(false);
        })
    };
    let cancel = open.clone();
    Box::new(
        Dialog::new(open.binding(), "Save favorite")
            .width(480.0)
            .content(FormField::new(
                "Name",
                TextField::new(name.binding()).placeholder("People by name").autofocus(),
            ))
            .action(save)
            .action(Button::new("Cancel").style(ButtonStyle::Ghost).on_click(move || cancel.set(false))),
    )
}

fn binds(app: &App) -> AnyView {
    let open = app.binds_open.clone();
    let binds = app.binds.clone();
    let hub = app.hub.clone();
    let fields: Vec<AnyView> = {
        let prompt = binds.borrow();
        match prompt.as_ref() {
            Some(prompt) => prompt
                .fields
                .iter()
                .map(|(name, state)| {
                    Box::new(FormField::new(name.clone(), TextField::new(state.binding()).autofocus()))
                        as AnyView
                })
                .collect(),
            None => Vec::new(),
        }
    };
    let run = {
        let (hub, binds, open) = (hub.clone(), binds.clone(), open.clone());
        Button::new("Run query").on_click(move || {
            run_binds(&hub, &binds);
            open.set(false);
        })
    };
    let cancel = {
        let (binds, open) = (binds.clone(), open.clone());
        Button::new("Cancel").style(ButtonStyle::Ghost).on_click(move || {
            *binds.borrow_mut() = None;
            open.set(false);
        })
    };
    Box::new(
        Dialog::new(open.binding(), "Bind values")
            .width(520.0)
            .description("Each :bind is replaced by a quoted value before the query runs.")
            .content(VStack::new(fields).spacing(8.0))
            .action(run)
            .action(cancel),
    )
}
