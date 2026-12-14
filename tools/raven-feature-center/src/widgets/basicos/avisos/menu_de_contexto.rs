//! `ContextMenu`, every feature: the menu a right click opens over a row, with icons, a line between
//! groups and an item that destroys. A line says what was chosen.

use ravenrs::prelude::*;

/// The control's name, as the session knows it.
pub const ID: &str = "ContextMenuDemo";
/// The page's name, as the navigation shows it.
pub const PAGE: &str = "Menu de contexto";

/// The row the context menu is over.
pub const ROW: &str = "Fatura 1042 · Ana Souza · R$ 1.280,00";

fn heading(text: &str) -> Text {
    Text::new(text.to_owned()).style(TextStyle::Headline)
}

/// An item that writes `what` in the line when it is chosen.
fn item(line: &State<String>, label: &str, what: &str) -> MenuItem {
    let (line, what) = (line.clone(), what.to_owned());
    MenuItem::new(label).on_select(move || line.set(what.clone()))
}

/// The page: a row with its menu, and a line with the last choice.
#[derive(Debug, Default)]
pub struct ContextMenuPage;

impl View for ContextMenuPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let narrow = cx.viewport().width < 720.0;
        let said = cx.use_state(|| "Nada escolhido ainda.".to_string());
        let row = ContextMenu::new(
            HStack::new((Avatar::new("Ana Souza").size(28.0), Text::new(ROW)))
                .spacing(8.0)
                .align(Align::Center)
                .padding(8.0),
        )
        .item(item(&said, "Copiar o número", "Número copiado").icon(IconName::Copy))
        .item(item(&said, "Marcar como paga", "Fatura marcada como paga").icon(IconName::CircleCheck))
        .separator()
        .item(item(&said, "Excluir a fatura", "Fatura excluída").destructive());

        cx.child(
            &VStack::new((
                VStack::new((
                    heading("Menu de contexto"),
                    Text::new("Clique com o botão direito na linha.").foreground(Semantic::InkMuted),
                    row,
                ))
                .spacing(8.0)
                .align(Align::Stretch),
                Text::new(said.get()),
            ))
            .spacing(16.0)
            .padding(if narrow { 0.0 } else { 16.0 })
            .align(Align::Stretch),
        )
    }
}
