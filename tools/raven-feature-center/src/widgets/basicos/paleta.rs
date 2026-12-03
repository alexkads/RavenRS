//! CommandPalette: every command of an app in one searchable list, by group, with an icon and a key;
//! a list longer than the window, which scrolls under the search; its own words in the search; a key of
//! its own; and a wider one with no strip of keys, which only the app opens.
use ravenrs::prelude::*;

/// The control registered in the center.
pub const ID: &str = "CommandPaletteDemo";
/// The page's navigation caption.
pub const PAGE: &str = "Paleta de comandos";

/// How many sessions the long palette opens.
const SESSOES: usize = 30;

/// Every public feature of CommandPalette on one page.
#[derive(Debug, Default)]
pub struct PaletaPage;

impl View for PaletaPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let escolha = cx.use_state(|| String::from("nada"));
        let completa = cx.use_state(|| false);
        let larga = cx.use_state(|| false);
        let agora = escolha.get();
        let comando = |nome: &str| {
            let (escolha, nome) = (escolha.clone(), nome.to_owned());
            Command::new(nome.clone(), move || escolha.set(nome.clone()))
        };
        let mut paleta = CommandPalette::new(completa.binding())
            .placeholder("Buscar páginas, ações e sessões")
            // The center has its own palette in ⌘K.
            .hotkey(Hotkey::command("j"))
            .command(comando("Agenda").group("Ir para").icon(IconName::Calendar).shortcut("G A"))
            .command(comando("Clientes").group("Ir para").icon(IconName::Users).shortcut("G C"))
            .command(comando("Nova sessão").group("Ações").icon(IconName::Plus).shortcut("⌘N"))
            .command(comando("Exportar o mês").group("Ações").icon(IconName::Download));
        for n in 1..=SESSOES {
            paleta = paleta
                .command(comando(&format!("Abrir a sessão {n}")).group("Sessões").icon(IconName::Image));
        }
        let enxuta = CommandPalette::new(larga.binding())
            .hotkey(None)
            .key_hints(false)
            .width(760.0)
            .command(comando("Tema claro").group("Aparência"))
            .command(comando("Tema escuro").group("Aparência"));
        let (abrir_completa, abrir_larga) = (completa, larga);
        cx.child(
            &VStack::new((
                Text::new(PAGE).style(TextStyle::Title),
                Text::new("Tudo o que o app faz numa lista só, com busca. As setas escolhem, Enter executa e Esc fecha.")
                    .foreground(Semantic::InkMuted),
                VStack::new((
                    Text::new("Grupos, ícones, teclas e uma lista que rola").style(TextStyle::Headline),
                    Button::new("Abrir a paleta")
                        .icon(IconName::Command)
                        .shortcut(Hotkey::command("j").label())
                        .on_click(move || abrir_completa.set(true)),
                    paleta,
                ))
                .spacing(8.0)
                .align(Align::Start),
                VStack::new((
                    Text::new("Mais larga, sem a faixa das teclas e aberta só pelo app").style(TextStyle::Headline),
                    Button::new("Abrir a paleta larga")
                        .style(ButtonStyle::Secondary)
                        .on_click(move || abrir_larga.set(true)),
                    enxuta,
                ))
                .spacing(8.0)
                .align(Align::Start),
                Text::new(format!("Último comando: {agora}")),
            ))
            .spacing(16.0)
            .padding(16.0)
            .max_width(960.0)
            .align(Align::Start),
        )
    }
}
