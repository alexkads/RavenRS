//! Title bar, activity rail and status bar, with the file actions they share.

use ravenrs::native::SaveDialog;
use ravenrs::prelude::*;
use ravenrs::widgets::grid::{GridQuery, to_table};

use crate::model::Hub;
use crate::sql;
use crate::state::App;
use crate::text::line_and_column;

impl App {
    pub(crate) fn title_bar(&self) -> AnyView {
        let rail = self.rail.clone();
        let hub = self.hub.clone();
        let (save_rail, run_rail) = (rail.clone(), rail.clone());
        let (save_hub, export_hub) = (self.hub.clone(), self.hub.clone());
        let menus = Menubar::new()
            .menu("Arquivo")
            .item(MenuItem::new("Salvar consulta").shortcut("⌘S").on_select({
                let hub = save_hub.clone();
                move || save_query(&hub)
            }))
            .item(MenuItem::new("Exportar CSV").on_select({
                let hub = export_hub.clone();
                move || export_results(&hub)
            }))
            .separator()
            .item(MenuItem::new("Formatar SQL").shortcut("⇧⌘F").on_select({
                let hub = hub.clone();
                move || format_active(&hub)
            }))
            .menu("Editar")
            .item(MenuItem::new("Formatar SQL").shortcut("⇧⌘F").on_select({
                let hub = hub.clone();
                move || format_active(&hub)
            }))
            .menu("Exibir")
            .item(MenuItem::new("Conexões").on_select({
                let rail = save_rail.clone();
                move || rail.set(0)
            }))
            .item(MenuItem::new("Favoritos").on_select({
                let rail = save_rail.clone();
                move || rail.set(1)
            }))
            .item(MenuItem::new("Histórico").on_select({
                let rail = save_rail.clone();
                move || rail.set(2)
            }))
            .item(MenuItem::new("Configurações").on_select(move || run_rail.set(3)))
            .menu("Conexão")
            .item(MenuItem::new("Gerenciar conexões").on_select({
                let open = self.connections_open.clone();
                move || open.set(true)
            }))
            .menu("Ajuda")
            .item(MenuItem::new("Sobre o Raven SQL").on_select({
                let hub = hub.clone();
                move || hub.status.set("Raven SQL — RavenRS · sem conta, sem extensão".to_owned())
            }));
        let menus: AnyView = Box::new(menus);
        Box::new(
            HStack::new((
                Badge::new("R").tone(Tone::Accent),
                menus,
                Spacer::new(),
                Text::new(self.window_title()).style(TextStyle::Caption).foreground(Semantic::InkMuted),
                Spacer::new(),
            ))
            .spacing(12.0)
            .padding((0.0, 12.0))
            .height(36.0)
            .background(Semantic::Surface),
        )
    }

    pub(crate) fn rail(&self) -> AnyView {
        let items: Vec<AnyView> = vec![
            rail_button(&self.rail, 0, IconName::Database, "Conexões"),
            rail_button(&self.rail, 1, IconName::Star, "Favoritos"),
            rail_button(&self.rail, 2, IconName::History, "Histórico"),
            Box::new(Spacer::new()),
            rail_button(&self.rail, 3, IconName::Settings, "Configurações"),
        ];
        Box::new(
            VStack::new(items)
                .spacing(4.0)
                .padding((8.0, 4.0))
                .width(48.0)
                .grow(1.0)
                .background(Semantic::Surface),
        )
    }

    pub(crate) fn status_bar(&self) -> AnyView {
        let tab = self.hub.active_tab();
        let connection = self
            .hub
            .store
            .borrow()
            .active_connection()
            .map(|connection| connection.name.clone())
            .unwrap_or_else(|| "sem conexão".to_owned());
        let (rows, millis) = tab
            .as_ref()
            .and_then(|tab| tab.output.borrow().as_ref().map(|output| (output.rows, output.millis)))
            .unwrap_or((0, 0));
        let (line, column) =
            tab.as_ref().map(|tab| line_and_column(&tab.sql.get(), tab.cursor.get().caret)).unwrap_or((1, 1));
        let seconds = format!("{:.3}", millis as f64 / 1000.0).replace('.', ",");
        let hub = self.hub.clone();
        let env = HStack::new((
            Text::new("●").style(TextStyle::Caption).foreground(Semantic::OnAccent),
            Text::new(connection).style(TextStyle::Caption).foreground(Semantic::OnAccent),
        ))
        .spacing(8.0)
        .padding((0.0, 12.0))
        .frame(Some(300.0), Some(28.0))
        .background(Semantic::Accent);
        Box::new(
            HStack::new((
                env,
                Text::new("Resultado 1").padding((4.0, 8.0)).background(Semantic::Control),
                Text::new(format!("{rows} linhas")).style(TextStyle::Caption).foreground(Semantic::InkMuted),
                Text::new(format!("{seconds} s")).style(TextStyle::Caption).foreground(Semantic::InkMuted),
                Text::new(format!("Ln {line}, Col {column}"))
                    .style(TextStyle::Caption)
                    .foreground(Semantic::InkMuted),
                Spacer::new(),
                Button::new("Exportar")
                    .style(ButtonStyle::Ghost)
                    .size(ButtonSize::Mini)
                    .icon(IconName::Download)
                    .on_click(move || export_results(&hub)),
            ))
            .spacing(16.0)
            .height(28.0)
            .padding((0.0, 12.0))
            .background(Semantic::Surface),
        )
    }
}

fn rail_button(rail: &State<usize>, index: usize, icon: IconName, label: &'static str) -> AnyView {
    let state = rail.clone();
    let selected = rail.get() == index;
    let button = IconButton::new(icon).label(label).on_click(move || state.set(index));
    if selected {
        Box::new(button.frame(Some(36.0), Some(36.0)).background(Semantic::Control))
    } else {
        Box::new(button.frame(Some(36.0), Some(36.0)))
    }
}

pub(crate) fn format_active(hub: &Hub) {
    if let Some(tab) = hub.active_tab() {
        let text = tab.sql.get();
        if !text.trim().is_empty() {
            tab.sql.set(sql::format_sql(&text));
        }
    }
}

pub(crate) fn save_query(hub: &Hub) {
    let Some(tab) = hub.active_tab() else {
        return;
    };
    let name = tab.title.get();
    let Some(path) = SaveDialog::new(&name).title("Salvar consulta").filter("SQL", &["sql"]).ask() else {
        return;
    };
    if let Err(error) = std::fs::write(&path, tab.sql.get()) {
        hub.error.set(Some(format!("Não foi possível salvar: {error}")));
        return;
    }
    hub.status.set(format!("Consulta salva em {}", path.display()));
}

fn export_results(hub: &Hub) {
    let Some(tab) = hub.active_tab() else {
        return;
    };
    let output = tab.output.borrow();
    let Some(output) = output.as_ref() else {
        hub.error.set(Some("Nada para exportar: execute uma consulta.".to_owned()));
        return;
    };
    let rows = output.data.rows();
    let table = to_table("Resultado", "pt-BR", &output.columns, &rows, &GridQuery::default(), &[]);
    let Ok(file) = ravenrs_grid_export::export(&table, GridExportFormat::Csv, None) else {
        hub.error.set(Some("Não foi possível gerar o CSV.".to_owned()));
        return;
    };
    let Some(path) = SaveDialog::new(&file.name).title("Exportar resultado").filter("CSV", &["csv"]).ask()
    else {
        return;
    };
    if let Err(error) = std::fs::write(&path, file.bytes) {
        hub.error.set(Some(format!("Não foi possível gravar: {error}")));
        return;
    }
    hub.status.set(format!("Exportado para {}", path.display()));
}
