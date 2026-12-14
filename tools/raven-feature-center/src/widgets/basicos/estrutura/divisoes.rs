//! `Splitter` and `Collapse`, every feature: two panes side by side or stacked, with a share for the
//! first and limits, and content that opens and closes. A line says what was opened.

use ravenrs::prelude::*;

/// The control's name, as the session knows it.
pub const ID: &str = "SplitsDemo";
/// The page's name, as the navigation shows it.
pub const PAGE: &str = "Dividir e recolher";

fn heading(text: &str) -> Text {
    Text::new(text.to_owned()).style(TextStyle::Headline)
}

fn pane(title: &str, text: &str) -> VStack<(Text, Text)> {
    VStack::new((
        Text::new(title.to_owned()).style(TextStyle::Headline),
        Text::new(text.to_owned()).style(TextStyle::Caption).foreground(Semantic::InkMuted),
    ))
    .spacing(4.0)
    .padding(12.0)
    .align(Align::Start)
}

/// The page: the splitter and what collapses.
#[derive(Debug, Default)]
pub struct SplitsPage;

impl View for SplitsPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let narrow = cx.viewport().width < 720.0;
        let details = cx.use_state(|| false);
        let notes = cx.use_state(|| false);
        let event = cx.use_state(|| String::from("Nada aberto ainda"));

        // Two panes: a share for the first, kept between limits.
        let splitters = Grid::new(
            if narrow { 1 } else { 2 },
            (
                Splitter::horizontal(pane("Explorador", "32% no início"), pane("Editor", "O resto"))
                    .ratio(0.32)
                    .limits(0.2, 0.6)
                    .height(150.0),
                Splitter::vertical(pane("Código", "Em cima"), pane("Terminal", "Embaixo"))
                    .ratio(0.6)
                    .height(150.0),
            ),
        )
        .spacing(12.0);

        // What opens and closes, from a view and from one already boxed.
        let (open_details, said_details) = (details.clone(), event.clone());
        let (open_notes, said_notes) = (notes.clone(), event.clone());
        let opened = details.get();
        let collapse = VStack::new((
            Button::new(if opened { "Esconder os detalhes" } else { "Mostrar os detalhes" })
                .style(ButtonStyle::Secondary)
                .on_click(move || {
                    open_details.update(|open| *open = !*open);
                    said_details.set(String::from(if opened {
                        "Detalhes fechados"
                    } else {
                        "Detalhes abertos"
                    }));
                }),
            Collapse::new(
                opened,
                Card::new(Text::new("Entrega em 3 dias úteis, frete grátis acima de R$ 200.")).no_shadow(),
            ),
            Button::new("O que mudou").style(ButtonStyle::Ghost).on_click(move || {
                open_notes.update(|open| *open = !*open);
                said_notes.set(String::from("Notas alternadas"));
            }),
            Collapse::boxed(
                notes.get(),
                Box::new(
                    Text::new("Versão 0.1: primeira página das divisões.").foreground(Semantic::InkMuted),
                ),
            ),
        ))
        .spacing(8.0)
        .align(Align::Start);

        cx.child(
            &VStack::new((
                VStack::new((heading("Duas partes"), splitters)).spacing(8.0),
                VStack::new((heading("Abrir e fechar"), collapse)).spacing(8.0),
                Text::bound(&event, |said| format!("Evento: {said}")),
            ))
            .spacing(20.0)
            .padding(if narrow { 0.0 } else { 16.0 })
            .align(Align::Stretch),
        )
    }
}
