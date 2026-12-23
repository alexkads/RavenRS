//! What administrators see (P-05, #889; page T4 and interaction I4): the plugins, each with its
//! `Toggle` and a sheet with what it depends on, what it asked for and its configuration; the
//! credentials; people and their roles; and the audit of each.

use std::rc::Rc;

use ravenrs::prelude::*;
use serde_json::{Value as Json, json};

use super::{Pagina, S, escaped, nada};
use crate::texto;

/// The roles a new person can get, in the order the form offers them.
const ROLES: [&str; 3] = ["Administradores", "Executores", "Leitores"];

/// A cell of a grid.
type Cell = ravenrs::prelude::Value;

/// The plugins (T4): a search, the filter and the count on one line, the grid with their toggles
/// ("Recusado" in place of the toggle of one that did not load), the refusals with their reason,
/// "Adicionar plugin", and the sheet of the one open.
pub(super) fn plugins(s: &Rc<S>) -> AnyView {
    let all: Vec<Json> = s.plugins.get().as_array().cloned().unwrap_or_default();
    let on = all.iter().filter(|p| p["state"]["state"] == "on").count();
    let filter = s.plugin_filter.get();
    let query = s.plugin_query.get().trim().to_lowercase();
    let shown: Vec<&Json> = all
        .iter()
        .filter(|p| match filter {
            1 => p["enabled"] == true,
            2 => p["enabled"] != true,
            _ => true,
        })
        .filter(|p| query.is_empty() || p.to_string().to_lowercase().contains(&query))
        .collect();
    let rows: Vec<Vec<Cell>> = shown
        .iter()
        .map(|p| {
            let name = p["name"].as_str().unwrap_or_default().to_owned();
            let points: Vec<&str> =
                p["points"].as_array().into_iter().flatten().filter_map(Json::as_str).collect();
            let refused = p["state"]["state"] == "refused";
            vec![
                name.clone().into(),
                texto::origin_words(&p["origin"]).into(),
                points.join(", ").into(),
                p["version"].as_str().unwrap_or("—").to_owned().into(),
                texto::memory_words(&p["memory"]).into(),
                format!("{name}|{}|{refused}", p["enabled"] == true).into(),
            ]
        })
        .collect();
    let toggle = {
        let s = s.clone();
        move |value: &Cell| -> AnyView {
            let text = value.key_text();
            let mut parts = text.rsplitn(3, '|');
            let (refused, enabled, name) = (
                parts.next() == Some("true"),
                parts.next() == Some("true"),
                parts.next().unwrap_or_default().to_owned(),
            );
            if refused {
                return Box::new(Badge::new("Recusado").tone(Tone::Danger));
            }
            let s = s.clone();
            let label = format!("Ligar {name}");
            let binding = Binding::new(move || enabled, move |want: bool| switch(&s, &name, want));
            Box::new(Toggle::new(binding).small().accessible_name(label))
        }
    };
    let row_count = rows.len();
    let open = {
        let s = s.clone();
        move |row: &Vec<Cell>| open_sheet(&s, &row[0].key_text())
    };
    let grid = DataGrid::new(
        GridData::new(rows),
        [
            GridColumn::text("Plugin").width(170.0).template(|value| -> AnyView {
                Box::new(Text::new(value.key_text()).font_weight(Weight::SEMIBOLD))
            }),
            GridColumn::text("Forma").width(140.0).template(|value| -> AnyView {
                let words = value.key_text();
                if words.starts_with("Externo") {
                    Box::new(Badge::new(words).outline())
                } else {
                    Box::new(Text::new(words))
                }
            }),
            GridColumn::text("Oferece").fill(),
            GridColumn::text("Versão").width(80.0),
            GridColumn::text("Memória").width(110.0).align(CellAlign::End),
            GridColumn::text("Ligado")
                .width(100.0)
                // The cell says the state; the switch in it is the one called "Ligar …".
                .format(|value| {
                    let text = value.key_text();
                    if text.ends_with("|true") {
                        "recusado".to_owned()
                    } else if text.ends_with("|true|false") {
                        "ligado".to_owned()
                    } else {
                        "desligado".to_owned()
                    }
                })
                .template(toggle),
        ],
    )
    .key_column(0)
    .name_column(0)
    .striped(true)
    .toolbar(false)
    .filter_row(false)
    // A double click or Enter on the row opens its sheet (I4).
    .on_row_open(open)
    .empty_text("Nenhum plugin neste filtro.");
    // The rest of the page in the window (#1230); on a phone, as tall as its rows, up to twelve.
    let grid = if s.phone() { grid.height(38.0 + 36.0 * row_count.clamp(1, 12) as f32 + 1.0) } else { grid };
    let refused: Vec<AnyView> = all
        .iter()
        .filter(|p| p["state"]["state"] == "refused")
        .map(|p| -> AnyView {
            Box::new(
                Alert::new(
                    format!(
                        "{} {} não foi carregado",
                        p["name"].as_str().unwrap_or_default(),
                        p["version"].as_str().unwrap_or("")
                    ),
                    p["state"]["reason"].as_str().unwrap_or("sem motivo"),
                )
                .tone(Tone::Danger),
            )
        })
        .collect();
    let add = s.clone();
    let off = all.len() - on;
    let count = format!(
        "{on} {} · {off} {}",
        if on == 1 { "ligado" } else { "ligados" },
        if off == 1 { "desligado ou recusado" } else { "desligados ou recusados" }
    );
    let bar = HStack::new((
        TextField::new(s.plugin_query.binding())
            .placeholder("Buscar plugins")
            .icon(IconName::Search)
            .width(240.0),
        SegmentedControl::new(s.plugin_filter.binding(), ["Todos", "Ligados", "Desligados"]).label("Mostrar"),
        Spacer::new(),
        Text::new(count).foreground(Semantic::InkMuted),
    ))
    .spacing(12.0)
    .align(Align::Center);
    // The grid takes what is left of the window (#1230): the refusals come under it only when
    // there are any, and the closed sheet and dialog stay out of the stack, where their spacing
    // would leave a band empty under the last row.
    let mut main: Vec<AnyView> = vec![Box::new(bar), Box::new(grid)];
    if !refused.is_empty() {
        main.push(Box::new(VStack::new(refused).spacing(8.0).align(Align::Stretch)));
    }
    let page = VStack::new((
        PageHeader::new("Plugins")
            .description("Tudo o que o servidor faz vem de um plugin. Desligado, ele não ocupa memória nem aparece nas telas.")
            .badge(Badge::new(all.len().to_string()))
            .action(Button::new("Adicionar plugin").icon(IconName::Plus).on_click(move || add.add_plugin_open.set(true))),
        VStack::new(main).spacing(16.0).align(Align::Stretch).grow(1.0),
    ))
    .spacing(24.0)
    .align(Align::Stretch)
    .grow(1.0);
    Box::new(
        VStack::new((page, sheet(s, &all), add_plugin_dialog(s)))
            .spacing(0.0)
            .padding(super::PAGE_PADDING)
            .align(Align::Stretch)
            .grow(1.0),
    )
}

/// Opens the sheet of the plugin `name`, with its audit and its settings to edit.
fn open_sheet(s: &Rc<S>, name: &str) {
    let settings = s
        .plugins
        .get()
        .as_array()
        .and_then(|all| all.iter().find(|p| p["name"] == name).map(|p| p["settings"].clone()))
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    s.plugin_settings.set(ParamValues(settings));
    s.plugin_open.set(Some(name.to_owned()));
    s.sheet_open.set(true);
    s.read(&format!("/api/ci/audit?plugin={name}&limit=20"), |s, body| s.audit.set(body));
}

/// "Adicionar plugin": how an external plugin comes in.
fn add_plugin_dialog(s: &Rc<S>) -> AnyView {
    if !s.add_plugin_open.get() {
        return nada();
    }
    let close = {
        let s = s.clone();
        move || s.add_plugin_open.set(false)
    };
    Box::new(
        Dialog::new(s.add_plugin_open.binding(), "Adicionar plugin")
            .description("Um plugin externo é um programa que fala com o servidor pela entrada e pela saída (stdio).")
            .width(520.0)
            .content(
                VStack::new((
                    Text::new("1. Ponha a pasta do plugin, com o plugin.toml, em plugins/ na pasta de dados do servidor."),
                    Text::new("2. Reinicie o servidor: ele lê a pasta, confere a versão da API e as dependências, e o plugin aparece aqui, desligado."),
                    Text::new("3. Ligue-o nesta lista. Um plugin que não serve aparece como Recusado, com o motivo."),
                    CodeBlock::new("rpw plugins listar\nrpw plugins ligar NOME"),
                ))
                .spacing(10.0)
                .align(Align::Stretch),
            )
            .action(Button::new("Fechar").style(ButtonStyle::Secondary).on_click(close)),
    )
}

/// Switches the plugin `name` on or off; the toggle goes back if the server refuses (I4).
fn switch(s: &Rc<S>, name: &str, on: bool) {
    let path = if on { "/api/ci/plugins/enable" } else { "/api/ci/plugins/disable" };
    let name = name.to_owned();
    s.send(path, &json!({ "name": name }), move |s, status, body| {
        if status == 200 {
            let words = if on { "ligado" } else { "desligado" };
            s.message.set(format!("Plugin {name} {words}."));
        } else {
            s.message.set(body["message"].as_str().unwrap_or("o servidor recusou").to_owned());
        }
        s.load_shell();
        s.go(Pagina::Plugins);
    });
}

/// The icon of a permission a plugin declares.
fn permission_icon(permission: &str) -> IconName {
    match permission {
        p if p.contains("process") || p.contains("processo") => IconName::Terminal,
        p if p.contains("net") || p.contains("rede") => IconName::Globe,
        p if p.contains("secret") || p.contains("segredo") => IconName::Key,
        p if p.contains("file") || p.contains("arquivo") || p.contains("fs") => IconName::Folder,
        _ => IconName::Shield,
    }
}

/// The fields of a plugin's settings, one per key it has, typed by its value.
fn setting_fields(settings: &Json) -> Vec<ParamField> {
    settings
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, value)| {
            let kind = match value {
                Json::Bool(_) => ParamKind::Boolean,
                Json::Number(_) => ParamKind::Number,
                _ => ParamKind::Text,
            };
            ParamField::new(key.clone(), key.clone(), kind)
        })
        .collect()
}

/// The sheet of the plugin open: what it is for, what it depends on with the version found, the
/// permissions it declared, its settings to edit, its audit, and Desligar and Aplicar.
fn sheet(s: &Rc<S>, all: &[Json]) -> AnyView {
    let Some(name) = s.plugin_open.get() else { return nada() };
    let Some(p) = all.iter().find(|p| p["name"] == name.as_str()) else { return nada() };
    let version_of = |plugin: &str| {
        all.iter().find(|q| q["name"] == plugin).and_then(|q| q["version"].as_str().map(str::to_owned))
    };
    let requires: Vec<PropertyRow> = p["requires"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            let plugin = r["plugin"].as_str().unwrap_or_default();
            let found = version_of(plugin).map_or_else(|| "falta".to_owned(), |v| format!("{v} · ok"));
            PropertyRow::new(format!("{plugin} {}", r["accepts"].as_str().unwrap_or_default()), found)
        })
        .collect();
    let requires: AnyView = if requires.is_empty() {
        Box::new(Text::new("De nenhum outro plugin.").foreground(Semantic::InkMuted))
    } else {
        Box::new(VStack::new(requires).spacing(4.0).align(Align::Stretch))
    };
    let declared: Vec<Badge> = p["declared"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .map(|t| Badge::new(t.to_owned()).icon(permission_icon(t)))
        .collect();
    let declared: AnyView = if declared.is_empty() {
        Box::new(Text::new("nenhuma").foreground(Semantic::InkMuted))
    } else {
        Box::new(HStack::new(declared).spacing(8.0).wrap())
    };
    let fields = setting_fields(&p["settings"]);
    let settings: AnyView = if fields.is_empty() {
        Box::new(Text::new("Este plugin não tem configuração.").foreground(Semantic::InkMuted))
    } else {
        Box::new(ParameterForm::new(fields, s.plugin_settings.binding()).live(true))
    };
    let caption = |t: &str| Text::new(t.to_owned()).style(TextStyle::Caption).foreground(Semantic::InkMuted);
    let off = {
        let (s, name) = (s.clone(), name.clone());
        move || {
            s.sheet_open.set(false);
            switch(&s, &name, false);
        }
    };
    let apply = {
        let (s, name) = (s.clone(), name.clone());
        move || {
            let settings = Json::Object(s.plugin_settings.get().0);
            let name = name.clone();
            s.send(
                "/api/ci/plugins/settings",
                &json!({ "name": name, "settings": settings }),
                move |s, status, body| {
                    if status == 200 {
                        s.message.set(format!("Configuração de {name} aplicada."));
                        s.go(Pagina::Plugins);
                    } else {
                        s.message.set(body["message"].as_str().unwrap_or("não aplicou").to_owned());
                    }
                },
            );
        }
    };
    let content = VStack::new((
        Text::new(p["summary"].as_str().unwrap_or_default().to_owned()).foreground(Semantic::InkMuted),
        caption("DEPENDE DE"),
        requires,
        caption("PERMISSÕES DECLARADAS"),
        declared,
        caption("CONFIGURAÇÃO"),
        settings,
        HStack::new((
            Spacer::new(),
            Button::new("Desligar").style(ButtonStyle::Ghost).on_click(off),
            Button::new("Aplicar").icon(IconName::Check).style(ButtonStyle::Secondary).on_click(apply),
        ))
        .spacing(8.0),
        caption("AUDITORIA DESTE PLUGIN"),
        audit_grid(&s.audit.get(), Some(220.0), true),
    ))
    .spacing(12.0)
    .align(Align::Stretch);
    Box::new(Sheet::new(s.sheet_open.binding(), name).content(content).width(400.0))
}

/// The audit, the newest first.
///
/// `height` fixes it; without one it fills its parent. In the sheet of one plugin (`of_plugin`)
/// "Quem" is that plugin on every line, so it goes, and the rest fits the sheet.
fn audit_grid(audit: &Json, height: Option<f32>, of_plugin: bool) -> AnyView {
    let rows: Vec<Vec<Cell>> = audit
        .as_array()
        .into_iter()
        .flatten()
        .map(|line| {
            let mut row: Vec<Cell> = vec![texto::clock(line["at_ms"].as_i64().unwrap_or(0)).into()];
            if !of_plugin {
                row.push(line["who"].as_str().unwrap_or_default().to_owned().into());
            }
            row.extend([
                line["permission"].as_str().unwrap_or_default().to_owned().into(),
                line["what"].as_str().unwrap_or_default().to_owned().into(),
                (if line["granted"] == true { "sim" } else { "não" }).to_owned().into(),
            ]);
            row
        })
        .collect();
    let mut columns = vec![GridColumn::text("Hora (UTC)").width(if of_plugin { 70.0 } else { 100.0 })];
    if !of_plugin {
        columns.push(GridColumn::text("Quem").width(140.0));
    }
    columns.extend([
        GridColumn::text("Permissão").width(if of_plugin { 90.0 } else { 120.0 }),
        GridColumn::text("O quê").fill(),
        GridColumn::text("Aceito").width(if of_plugin { 64.0 } else { 80.0 }),
    ]);
    let grid =
        DataGrid::new(GridData::new(rows), columns).toolbar(false).empty_text("Nada na auditoria ainda.");
    let grid = if of_plugin { grid.filter_row(false) } else { grid };
    match height {
        Some(height) => Box::new(grid.height(height)),
        None => Box::new(grid),
    }
}

/// The kinds of credential the form offers, in its order: the id, what people read, and the
/// fields of the kind with whether each is secret and long.
/// A field of a kind of credential: its name, what people read, whether it is secret and long.
type KindField = (&'static str, &'static str, bool, bool);

const KINDS: [(&str, &str, &[KindField]); 4] = [
    ("token", "Token", &[("token", "Valor do token", true, false)]),
    (
        "user-password",
        "Usuário e senha",
        &[("user", "Usuário", false, false), ("password", "Senha", true, false)],
    ),
    (
        "ssh-key",
        "Chave SSH",
        &[("private_key", "Chave privada", true, true), ("passphrase", "Frase da chave", true, false)],
    ),
    ("arquivo", "Arquivo secreto", &[("content", "Conteúdo do arquivo", true, true)]),
];

/// The credentials (#922): the grid with what each is for and who uses it, with no value, and the
/// form that makes one, rotates one (the same name again) or revokes one.
pub(super) fn credentials(s: &Rc<S>) -> AnyView {
    let list = s.credentials.get();
    let now = s.server.get()["now_ms"].as_i64().unwrap_or(0);
    let rows: Vec<Vec<Cell>> = list
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| {
            let used: Vec<&str> =
                c["used_by"].as_array().into_iter().flatten().filter_map(Json::as_str).collect();
            vec![
                c["name"].as_str().unwrap_or_default().to_owned().into(),
                c["kind"].as_str().unwrap_or_default().to_owned().into(),
                c["description"].as_str().unwrap_or("—").to_owned().into(),
                if used.is_empty() { "—".to_owned() } else { used.join(", ") }.into(),
                c["updated_ms"].as_i64().map(|t| texto::ago(t, now)).unwrap_or_default().into(),
            ]
        })
        .collect();
    let count = rows.len();
    let grid = DataGrid::new(
        GridData::new(rows),
        [
            GridColumn::text("Nome").width(180.0),
            GridColumn::text("Tipo").width(130.0),
            GridColumn::text("Para quê").fill(),
            GridColumn::text("Usada por").width(200.0),
            GridColumn::text("Mudou").width(110.0),
        ],
    )
    .empty_text("Nenhuma credencial. Crie ao lado, ou com rpw credencial criar.");
    let grid = if s.phone() { grid.height(360.0) } else { grid };
    let kind = KINDS[s.cred_kind.get().min(KINDS.len() - 1)];
    let mut fields: Vec<AnyView> = Vec::new();
    for (n, (_, label, secret, long)) in kind.2.iter().enumerate() {
        let binding = if n == 0 { s.cred_first.binding() } else { s.cred_second.binding() };
        if *long {
            fields.push(Box::new(TextArea::new(binding).placeholder(*label).rows(5)));
        } else if *secret {
            fields.push(Box::new(TextField::new(binding).placeholder(*label).secure()));
        } else {
            fields.push(Box::new(TextField::new(binding).placeholder(*label)));
        }
    }
    let save = {
        let s = s.clone();
        move || {
            let kind = KINDS[s.cred_kind.get().min(KINDS.len() - 1)];
            let mut values = serde_json::Map::new();
            for (n, (field, _, _, _)) in kind.2.iter().enumerate() {
                let value = if n == 0 { s.cred_first.get() } else { s.cred_second.get() };
                if !value.is_empty() {
                    values.insert((*field).to_owned(), json!(value));
                }
            }
            let description = s.cred_description.get();
            let body = json!({
                "name": s.cred_name.get().trim(),
                "kind": kind.0,
                "description": if description.trim().is_empty() { Json::Null } else { json!(description.trim()) },
                "fields": values,
            });
            s.send("/api/ci/credentials", &body, move |s, status, body| {
                if status == 200 {
                    s.cred_first.set(String::new());
                    s.cred_second.set(String::new());
                    s.cred_description.set(String::new());
                    let name = body["name"].as_str().unwrap_or_default();
                    let what = if body["created"] == true { "guardada no cofre" } else { "girada" };
                    s.message.set(format!("Credencial {name} {what}."));
                    s.go(Pagina::Credenciais);
                } else {
                    s.message.set(body["message"].as_str().unwrap_or("não guardou").to_owned());
                }
            });
        }
    };
    let delete = {
        let s = s.clone();
        move || {
            let name = s.cred_name.get().trim().to_owned();
            if name.is_empty() {
                s.message.set("Diga o nome da credencial a apagar.".to_owned());
                return;
            }
            let asked = s.clone();
            s.confirm.ask(
                format!("Apagar a credencial {name}?"),
                "O valor é revogado no cofre e não volta. Os jobs que a usam passam a falhar até ela ser criada de novo.",
                "Apagar credencial",
                move || {
                    let path = format!("/api/ci/credentials?name={}", escaped(&name));
                    let name = name.clone();
                    asked.ask("DELETE", &path, move |s, status, body| {
                        if status == 200 {
                            s.cred_name.set(String::new());
                            s.message.set(format!("Credencial {name} revogada e apagada."));
                            s.go(Pagina::Credenciais);
                        } else {
                            s.message.set(body["message"].as_str().unwrap_or("não apagou").to_owned());
                        }
                    });
                },
            );
        }
    };
    let captions: Vec<&str> = KINDS.iter().map(|k| k.1).collect();
    let typed = s.cred_name.get();
    let exists =
        list.as_array().into_iter().flatten().any(|c| c["name"] == typed.trim() && !typed.trim().is_empty());
    let form = Card::new(
        VStack::new((
            Text::new("Nova credencial").style(TextStyle::Headline),
            Text::new("Um nome que já existe tem o valor girado.")
                .style(TextStyle::Caption)
                .foreground(Semantic::InkMuted),
            TextField::new(s.cred_name.binding()).placeholder("Nome da credencial"),
            Select::new(s.cred_kind.binding(), captions).label("Tipo"),
            TextField::new(s.cred_description.binding()).placeholder("Para quê (opcional)"),
            VStack::new(fields).spacing(12.0).align(Align::Stretch),
            // Apagar only for a credential that is there: with the form empty it would be the
            // red button beside the one people came for (#1230).
            HStack::new((
                Button::new(if exists { "Girar o valor" } else { "Guardar no cofre" })
                    .icon(IconName::Key)
                    .on_click(save),
                if exists {
                    Box::new(
                        Button::new("Apagar")
                            .icon(IconName::Trash2)
                            .style(ButtonStyle::Danger)
                            .on_click(delete),
                    ) as AnyView
                } else {
                    nada()
                },
            ))
            .spacing(8.0)
            .wrap(),
        ))
        .spacing(12.0)
        .align(Align::Stretch),
    )
    .padding(16.0);
    Box::new(
        VStack::new((
            PageHeader::new("Credenciais")
                .description("Os segredos que os jobs usam, cifrados no cofre do servidor. O valor nunca sai do servidor: um passo o recebe com credentials, e o log o esconde.")
                .badge(Badge::new(count.to_string())),
            beside(s, grid, form, 340.0),
        ))
        .spacing(24.0)
        .padding(super::PAGE_PADDING)
        .align(Align::Stretch)
        .grow(1.0),
    )
}

/// People and their roles, the form of a new person, and the audit of what people did.
pub(super) fn users(s: &Rc<S>) -> AnyView {
    let rows: Vec<Vec<Cell>> = s
        .users
        .get()
        .as_array()
        .into_iter()
        .flatten()
        .map(|u| {
            let roles: Vec<&str> =
                u["roles"].as_array().into_iter().flatten().filter_map(Json::as_str).collect();
            let name = u["name"].as_str().unwrap_or_default().to_owned();
            vec![name.clone().into(), roles.join(", ").into(), name.into()]
        })
        .collect();
    let create = {
        let s = s.clone();
        move || {
            let name = s.new_user.get();
            let role = ROLES[s.new_role.get().min(ROLES.len() - 1)];
            let body = json!({ "name": name.trim(), "password": s.new_password.get(), "role": role });
            s.send("/api/ci/users", &body, move |s, status, body| {
                if status == 200 {
                    s.new_user.set(String::new());
                    s.new_password.set(String::new());
                    let name = body["name"].as_str().unwrap_or_default();
                    // The provisional one shows only here, once (#1173).
                    s.message.set(match body["password"].as_str() {
                        Some(password) => format!(
                            "Usuário {name} criado. Senha provisória: {password}. Entregue agora: ela não aparece de novo."
                        ),
                        None => format!("Usuário {name} criado. Ele escolhe outra senha ao entrar."),
                    });
                    s.go(Pagina::Usuarios);
                } else {
                    s.message.set(body["message"].as_str().unwrap_or("não criou").to_owned());
                }
            });
        }
    };
    let keys = {
        let s = s.clone();
        move |value: &Cell| -> AnyView {
            let (s, name) = (s.clone(), value.key_text());
            Box::new(
                Button::new("Chaves")
                    .accessible_name(format!("Chaves de {name}"))
                    .icon(IconName::Key)
                    .style(ButtonStyle::Ghost)
                    .size(ButtonSize::Small)
                    .on_click(move || s.open_keys(&name)),
            )
        }
    };
    let people = DataGrid::new(
        GridData::new(rows),
        [
            GridColumn::text("Usuário").width(220.0),
            GridColumn::text("Papéis").fill(),
            GridColumn::text("Chaves")
                .width(120.0)
                .sortable(false)
                .filterable(false)
                .groupable(false)
                // The button in the cell is the one called "Chaves de …".
                .format(|_| "chaves de programa".to_owned())
                .template(keys),
        ],
    )
    .empty_text("Ninguém ainda.");
    let people = if s.phone() { people.height(38.0 + 50.0 + 38.0 + 36.0 * 6.0) } else { people };
    let form = Card::new(
        VStack::new((
            Text::new("Novo usuário").style(TextStyle::Headline),
            TextField::new(s.new_user.binding()).placeholder("Nome"),
            TextField::new(s.new_password.binding())
                .placeholder("Senha (vazia: sai uma provisória)")
                .secure(),
            Select::new(s.new_role.binding(), ROLES).label("Papel"),
            Button::new("Criar usuário").icon(IconName::Plus).on_click(create),
        ))
        .spacing(12.0)
        .align(Align::Stretch),
    )
    .padding(16.0);
    // The tabs are the bar alone and the page shows the one chosen below it, so the grid takes
    // the rest of the window (#1230).
    let tabs = Tabs::new(s.admin_tab.binding()).item("Usuários").item("Auditoria");
    let shown: AnyView = if s.admin_tab.get() == 1 {
        audit_grid(&s.audit.get(), s.phone().then_some(360.0), false)
    } else {
        beside(s, people, form, 320.0)
    };
    Box::new(
        VStack::new((
            PageHeader::new("Usuários e papéis").description(
                "Administradores cuidam do servidor; Executores disparam, repetem e cancelam; Leitores só leem.",
            ),
            tabs,
            VStack::new((shown,)).align(Align::Stretch).grow(1.0),
        ))
        .spacing(16.0)
        .padding(super::PAGE_PADDING)
        .align(Align::Stretch)
        .grow(1.0),
    )
}

/// A grid with its form at the right, the grid taking the rest of the page and the form at the
/// top; on a phone the form goes under the grid.
fn beside(s: &Rc<S>, grid: impl View + 'static, form: impl View + 'static, form_width: f32) -> AnyView {
    if s.phone() {
        return Box::new(VStack::new((grid, form)).spacing(16.0).align(Align::Stretch));
    }
    Box::new(
        HStack::new((
            VStack::new((grid,)).align(Align::Stretch).grow(1.0),
            VStack::new((form, Spacer::new())).width(form_width),
        ))
        .spacing(16.0)
        .align(Align::Stretch)
        .grow(1.0),
    )
}
