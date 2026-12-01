//! Dialogs: the connection manager and form, saving a favorite, and bind values.

use ravenrs::prelude::*;

use crate::model::run_binds;
use crate::state::App;
use crate::store::Connection;

/// Every dialog the window can show.
pub fn overlays(app: &App) -> Vec<AnyView> {
    vec![connections(app), connection_form(app), favorite_name(app), binds(app)]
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
                Button::new("Usar")
                    .style(ButtonStyle::Ghost)
                    .size(ButtonSize::Mini)
                    .on_click(move || use_hub.set_active(&use_name)),
                Button::new("Abrir consulta").style(ButtonStyle::Ghost).size(ButtonSize::Mini).on_click(
                    move || {
                        query_hub.open_query(Some(query_name.clone()));
                    },
                ),
                Button::new("Editar").style(ButtonStyle::Ghost).size(ButtonSize::Mini).on_click(move || {
                    e_name.set(edit_connection.name.clone());
                    e_url.set(edit_connection.url.clone());
                    e_user.set(edit_connection.username.clone());
                    e_sso.set(edit_connection.sso);
                    e_secret.set(String::new());
                    e_note.set(String::new());
                    *e_editing.borrow_mut() = Some(edit_connection.name.clone());
                    e_open.set(true);
                }),
                Button::new("Remover")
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
        Button::new("Adicionar conexão").on_click(move || {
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
        Dialog::new(open.binding(), "Conexões")
            .width(860.0)
            .description("Uma conexão por ambiente do Oracle Fusion. Cada aba guarda a sua.")
            .content(ScrollView::new(rows).height(380.0))
            .action(add)
            .action(Button::new("Fechar").style(ButtonStyle::Secondary).on_click(move || close.set(false))),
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
        Button::new("Testar conexão").style(ButtonStyle::Secondary).on_click(move || {
            let connection = draft(&n, &u, &us, &s, &se, existing.as_ref());
            if connection.url.is_empty() || connection.username.is_empty() {
                note.set("URL e usuário são obrigatórios para testar.".to_owned());
                return;
            }
            note.set("Testando…".to_owned());
            tasks.test_connection(&connection);
        })
    };
    let install = {
        let (n, u, us, s, se) = (name.clone(), url.clone(), user.clone(), sso.clone(), secret.clone());
        let (note, tasks, existing) = (note.clone(), hub.tasks.clone(), existing.clone());
        Button::new("Instalar runner").style(ButtonStyle::Secondary).on_click(move || {
            let connection = draft(&n, &u, &us, &s, &se, existing.as_ref());
            if connection.url.is_empty() || connection.username.is_empty() {
                note.set("URL e usuário são obrigatórios para instalar.".to_owned());
                return;
            }
            note.set("Instalando o runner do BI Publisher…".to_owned());
            tasks.install_runner(&connection);
        })
    };
    let save = {
        let (n, u, us, s, se) = (name.clone(), url.clone(), user.clone(), sso.clone(), secret.clone());
        let (note, hub, editing, open) = (note.clone(), hub.clone(), editing.clone(), open.clone());
        let existing = existing.clone();
        Button::new("Salvar conexão").on_click(move || {
            let connection = draft(&n, &u, &us, &s, &se, existing.as_ref());
            if connection.name.is_empty() || connection.url.is_empty() || connection.username.is_empty() {
                note.set("Nome, URL e usuário são obrigatórios.".to_owned());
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
        Dialog::new(open.binding(), "Conexão")
            .width(620.0)
            .description("A consulta roda com as permissões de BI Publisher do usuário; instalar o runner exige o papel de BI Administrator.")
            .content(
                VStack::new((
                    FormField::new("Nome", TextField::new(name.binding()).placeholder("DEV")),
                    FormField::new(
                        "URL do Oracle Cloud",
                        TextField::new(url.binding()).placeholder("https://tenant.fa.us2.oraclecloud.com"),
                    ),
                    FormField::new("Usuário", TextField::new(user.binding()).placeholder("voce@exemplo.com")),
                    FormField::new(
                        "SSO",
                        Toggle::new(sso.binding()).label("Usar um token SSO em vez de senha"),
                    ),
                    FormField::new(
                        "Segredo",
                        TextField::new(secret.binding())
                            .secure()
                            .placeholder("Senha ou token; vazio mantém o guardado"),
                    ),
                    Text::new(note.get()).style(TextStyle::Caption).foreground(Semantic::InkMuted),
                ))
                .spacing(12.0),
            )
            .action(test)
            .action(install)
            .action(save)
            .action(
                Button::new("Cancelar")
                    .style(ButtonStyle::Ghost)
                    .on_click(move || cancel.set(false)),
            ),
    )
}

fn favorite_name(app: &App) -> AnyView {
    let open = app.favorite_name_open.clone();
    let name = app.favorite_name.clone();
    let hub = app.hub.clone();
    let save = {
        let (name, hub, open) = (name.clone(), hub.clone(), open.clone());
        Button::new("Salvar favorito").on_click(move || {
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
        Dialog::new(open.binding(), "Salvar favorito")
            .width(480.0)
            .content(FormField::new(
                "Nome",
                TextField::new(name.binding()).placeholder("Pessoas por nome").autofocus(),
            ))
            .action(save)
            .action(Button::new("Cancelar").style(ButtonStyle::Ghost).on_click(move || cancel.set(false))),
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
        Button::new("Executar consulta").on_click(move || {
            run_binds(&hub, &binds);
            open.set(false);
        })
    };
    let cancel = {
        let (binds, open) = (binds.clone(), open.clone());
        Button::new("Cancelar").style(ButtonStyle::Ghost).on_click(move || {
            *binds.borrow_mut() = None;
            open.set(false);
        })
    };
    Box::new(
        Dialog::new(open.binding(), "Valores dos binds")
            .width(520.0)
            .description("Cada :bind vira um valor entre aspas antes de a consulta rodar.")
            .content(VStack::new(fields).spacing(8.0))
            .action(run)
            .action(cancel),
    )
}
