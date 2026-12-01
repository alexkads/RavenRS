//! The sidebar panels: the object explorer, favorites, history and settings.

use ravenrs::prelude::*;

use crate::schema;
use crate::state::App;
use crate::text::short;

impl App {
    pub(crate) fn explorer(&self) -> AnyView {
        let names: Vec<String> = self
            .hub
            .store
            .borrow()
            .data
            .connections
            .iter()
            .map(|connection| connection.name.clone())
            .collect();
        let active = self.hub.store.borrow().data.active.clone();
        let current = active
            .and_then(|name| names.iter().position(|candidate| candidate == &name))
            .map(|index| index + 1)
            .unwrap_or(0);
        let mut options = vec!["(padrão)".to_owned()];
        options.extend(names.iter().cloned());
        let hub = self.hub.clone();
        let names_for_set = names.clone();
        let select = Binding::new(
            move || current,
            move |value: usize| {
                if value == 0 {
                    return;
                }
                if let Some(name) = names_for_set.get(value - 1) {
                    hub.set_active(name);
                }
            },
        );

        let add = {
            let (open, name, url, user, sso, secret, note, editing) = (
                self.form_open.clone(),
                self.form_name.clone(),
                self.form_url.clone(),
                self.form_user.clone(),
                self.form_sso.clone(),
                self.form_secret.clone(),
                self.form_note.clone(),
                self.form_editing.clone(),
            );
            IconButton::new(IconName::Plus).label("Adicionar conexão").on_click(move || {
                name.set(String::new());
                url.set("https://".to_owned());
                user.set(String::new());
                sso.set(false);
                secret.set(String::new());
                note.set(String::new());
                *editing.borrow_mut() = None;
                open.set(true);
            })
        };

        let filter = self.filter.clone();
        let filter_value = filter.get();
        let pinned = self.pinned.get();
        let expanded = self.expanded.get();
        let mut rows: Vec<AnyView> = Vec::new();
        rows.push(group("Fixados", pinned.len()));
        for table in &pinned {
            rows.push(self.object_row(table, true));
            if expanded.iter().any(|item| item == table) {
                rows.extend(self.column_rows(table));
            }
        }
        let objects: Vec<String> = schema::schema()
            .suggest(&filter_value, if filter_value.trim().is_empty() { 24 } else { 80 })
            .into_iter()
            .filter(|table| !pinned.iter().any(|item| item == table))
            .map(str::to_owned)
            .collect();
        rows.push(group("Objetos", objects.len()));
        for table in &objects {
            rows.push(self.object_row(table, false));
            if expanded.iter().any(|item| item == table) {
                rows.extend(self.column_rows(table));
            }
        }

        Box::new(
            VStack::new((
                HStack::new((Select::new(select, options).width(190.0), add))
                    .spacing(4.0)
                    .padding((8.0, 8.0)),
                HStack::new((TextField::new(filter.binding())
                    .icon(IconName::Search)
                    .placeholder("Filtrar objetos"),))
                .padding((0.0, 8.0)),
                Divider::horizontal(),
                ScrollView::new(rows).grow(1.0),
            ))
            .spacing(0.0),
        )
    }

    pub(crate) fn object_row(&self, table: &str, is_pinned: bool) -> AnyView {
        let expanded = self.expanded.get().iter().any(|item| item == table);
        let expand_state = self.expanded.clone();
        let expand_table = table.to_owned();
        let pin_state = self.pinned.clone();
        let pin_table = table.to_owned();
        let hub = self.hub.clone();
        let open_table = table.to_owned();
        let icon =
            if table.ends_with("_V") || table.ends_with("_VW") { IconName::Eye } else { IconName::Table };
        let icon_view: AnyView = Box::new(Icon::new(icon).size(14.0).color(Semantic::Accent));
        Box::new(
            HStack::new((
                IconButton::new(if expanded { IconName::ChevronDown } else { IconName::ChevronRight })
                    .label("Expandir colunas")
                    .on_click(move || toggle(&expand_state, &expand_table)),
                icon_view,
                Text::new(table.to_owned()).style(TextStyle::Caption).truncate().grow(1.0),
                IconButton::new(if is_pinned { IconName::PinOff } else { IconName::Pin })
                    .label(if is_pinned { "Desafixar" } else { "Fixar" })
                    .on_click(move || toggle(&pin_state, &pin_table)),
                IconButton::new(IconName::FilePlus)
                    .label("Abrir consulta")
                    .on_click(move || hub.open_table(&open_table)),
            ))
            .spacing(4.0)
            .padding((4.0, 8.0)),
        )
    }

    pub(crate) fn column_rows(&self, table: &str) -> Vec<AnyView> {
        schema::schema()
            .columns_of(table)
            .iter()
            .take(60)
            .map(|column| {
                let lead: AnyView = if column.ends_with("_ID") {
                    Box::new(Icon::new(IconName::Key).size(11.0).color(Semantic::Warning))
                } else {
                    Box::new(Spacer::new().frame(Some(11.0), Some(11.0)))
                };
                Box::new(
                    HStack::new((
                        lead,
                        Text::new(column.clone())
                            .style(TextStyle::Caption)
                            .foreground(Semantic::InkMuted)
                            .truncate()
                            .grow(1.0),
                    ))
                    .spacing(4.0)
                    .padding(Insets { top: 4.0, right: 8.0, bottom: 4.0, left: 32.0 }),
                ) as AnyView
            })
            .collect()
    }

    pub(crate) fn favorites(&self) -> AnyView {
        let entries = self.hub.store.borrow().data.favorites.clone();
        let mut rows: Vec<AnyView> = Vec::new();
        for favorite in entries {
            let open_hub = self.hub.clone();
            let sql = favorite.sql.clone();
            let remove_hub = self.hub.clone();
            let name = favorite.name.clone();
            rows.push(Box::new(
                HStack::new((
                    VStack::new((
                        Text::new(favorite.name.clone()).style(TextStyle::Caption).truncate(),
                        Text::new(short(&favorite.sql, 32))
                            .style(TextStyle::Caption)
                            .foreground(Semantic::InkMuted)
                            .truncate(),
                    ))
                    .spacing(0.0)
                    .grow(1.0),
                    IconButton::new(IconName::FolderOpen).label("Abrir favorito").on_click(move || {
                        if let Some(tab) = open_hub.active_tab() {
                            tab.sql.set(sql.clone());
                        }
                    }),
                    IconButton::new(IconName::Trash2).label("Remover favorito").on_click(move || {
                        remove_hub.remove_favorite(&name);
                    }),
                ))
                .spacing(4.0)
                .padding((4.0, 8.0)),
            ));
        }
        let save = {
            let (open, name) = (self.favorite_name_open.clone(), self.favorite_name.clone());
            IconButton::new(IconName::Star).label("Salvar favorito").on_click(move || {
                name.set(String::new());
                open.set(true);
            })
        };
        Box::new(
            VStack::new((
                HStack::new((Text::new("Favoritos").style(TextStyle::Body), Spacer::new(), save))
                    .padding((12.0, 12.0)),
                Divider::horizontal(),
                ScrollView::new(rows).grow(1.0),
            ))
            .spacing(0.0),
        )
    }

    pub(crate) fn history(&self) -> AnyView {
        let entries = self.hub.store.borrow().data.history.clone();
        let mut rows: Vec<AnyView> = Vec::new();
        for entry in entries {
            let open_hub = self.hub.clone();
            let open_sql = entry.sql.clone();
            let run_hub = self.hub.clone();
            let run_sql = entry.sql.clone();
            rows.push(Box::new(
                HStack::new((
                    VStack::new((
                        Text::new(short(&entry.sql, 34)).style(TextStyle::Caption).truncate(),
                        Text::new(format!(
                            "{} · {} linhas · {:.2}s",
                            entry.connection, entry.rows, entry.seconds
                        ))
                        .style(TextStyle::Caption)
                        .foreground(Semantic::InkMuted)
                        .truncate(),
                    ))
                    .spacing(0.0)
                    .grow(1.0),
                    IconButton::new(IconName::FolderOpen).label("Abrir do histórico").on_click(move || {
                        if let Some(tab) = open_hub.active_tab() {
                            tab.sql.set(open_sql.clone());
                        }
                    }),
                    IconButton::new(IconName::Play).label("Executar do histórico").on_click(move || {
                        if let Some(tab) = run_hub.active_tab() {
                            let text = run_sql.clone();
                            tab.sql.set(text.clone());
                            run_hub.execute(&tab, text);
                        }
                    }),
                ))
                .spacing(4.0)
                .padding((4.0, 8.0)),
            ));
        }
        let clear = {
            let hub = self.hub.clone();
            IconButton::new(IconName::Trash2).label("Limpar histórico").on_click(move || {
                hub.store.borrow_mut().data.history.clear();
                hub.persist_async();
            })
        };
        Box::new(
            VStack::new((
                HStack::new((Text::new("Histórico").style(TextStyle::Body), Spacer::new(), clear))
                    .padding((12.0, 12.0)),
                Divider::horizontal(),
                ScrollView::new(rows).grow(1.0),
            ))
            .spacing(0.0),
        )
    }

    pub(crate) fn settings(&self) -> AnyView {
        let hub = self.hub.clone();
        let max_rows = self.settings_max_rows.clone();
        let delimiter = self.settings_delimiter.clone();
        let note = self.settings_note.clone();
        let saved_note = note.clone();
        let save = Button::new("Salvar configurações").on_click(move || {
            let rows = max_rows.get().trim().parse::<u32>().unwrap_or(1000).max(1);
            let separator = delimiter.get();
            {
                let mut store = hub.store.borrow_mut();
                store.data.settings.max_rows = rows;
                store.data.settings.delimiter = separator;
                let _ = store.save();
            }
            saved_note.set("Configurações salvas".to_owned());
        });
        let manage = {
            let open = self.connections_open.clone();
            Button::new("Gerenciar conexões").style(ButtonStyle::Secondary).on_click(move || open.set(true))
        };
        let path = self.hub.store.borrow().path().display().to_string();
        let panel = VStack::new((
            Text::new("Conexões").style(TextStyle::Body),
            manage,
            Divider::horizontal(),
            FormField::new("Linhas por consulta", TextField::new(self.settings_max_rows.binding())),
            FormField::new("Delimitador do CSV", TextField::new(self.settings_delimiter.binding())),
            save,
            Text::new(note.get()).style(TextStyle::Caption).foreground(Semantic::InkMuted),
            Divider::horizontal(),
            Text::new("Arquivo de dados").style(TextStyle::Caption).foreground(Semantic::InkMuted),
            Text::new(path).style(TextStyle::Caption).foreground(Semantic::InkMuted),
        ))
        .spacing(12.0)
        .padding(12.0);
        let rows: Vec<AnyView> = vec![Box::new(panel)];
        Box::new(ScrollView::new(rows).grow(1.0))
    }
}

fn group(title: &str, count: usize) -> AnyView {
    Box::new(
        HStack::new((
            Text::new(title).style(TextStyle::Caption).foreground(Semantic::InkMuted),
            Badge::new(count.to_string()),
        ))
        .spacing(8.0)
        .padding(Insets { top: 12.0, right: 12.0, bottom: 4.0, left: 12.0 }),
    )
}

fn toggle(state: &State<Vec<String>>, value: &str) {
    let value = value.to_owned();
    state.update(|items| {
        if let Some(position) = items.iter().position(|item| item == &value) {
            items.remove(position);
        } else {
            items.push(value);
        }
    });
}
