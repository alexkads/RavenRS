//! `IconButton`, `ButtonGroup`, `ToggleButton`, `ToggleGroup` and `Kbd`, every feature: a toolbar of
//! icons, buttons that go together, filter chips and the groups a text editor uses. A line says what
//! the last click did.

use std::collections::BTreeSet;

use ravenrs::prelude::*;

/// The control's name, as the session knows it.
pub const ID: &str = "ButtonGroupsDemo";
/// The page's name, as the navigation shows it.
pub const PAGE: &str = "Ícones e grupos";

/// The periods of the button group, in order.
pub const PERIODS: [&str; 3] = ["Dia", "Semana", "Mês"];

fn heading(text: &str) -> Text {
    Text::new(text.to_owned()).style(TextStyle::Headline)
}

/// The page: icons, groups and key caps, and a line with the last event.
#[derive(Debug, Default)]
pub struct ButtonGroupsPage;

impl View for ButtonGroupsPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let narrow = cx.viewport().width < 720.0;
        let said = cx.use_state(|| "Clique num botão.".to_string());
        let period = cx.use_state(|| 1_usize);
        let open_only = cx.use_state(|| true);
        let pinned = cx.use_state(|| false);
        let align = cx.use_state(|| 0_usize);
        let marks = cx.use_state(BTreeSet::<usize>::new);

        let (search, deleted, pin_line) = (said.clone(), said.clone(), said.clone());
        let pin_state = pinned.clone();
        let toolbar = HStack::new((
            IconButton::new(IconName::Search)
                .label("Procurar")
                .description("Procura no documento")
                .on_click(move || search.set("Procurar aberto".to_string())),
            IconButton::new(IconName::Pin).label("Fixar o painel").selected(pinned.get()).on_click(
                move || {
                    pin_state.update(|p| *p = !*p);
                    pin_line.set(format!("Painel {}", if pin_state.get() { "fixado" } else { "solto" }));
                },
            ),
            IconButton::new(IconName::Trash2)
                .label("Excluir a linha")
                .style(ButtonStyle::Danger)
                .on_click(move || deleted.set("Linha excluída".to_string())),
            IconButton::new(IconName::ZoomIn).label("Aproximar pouco").size(ButtonSize::Small),
            IconButton::new(IconName::Settings).label("Ajustes grandes").size(ButtonSize::Large),
            IconButton::new(IconName::Lock).label("Trancado").disabled(true),
        ))
        .spacing(4.0)
        .wrap()
        .align(Align::Center);

        let pick = |index: usize| {
            let (chosen, line) = (period.clone(), said.clone());
            let style = if period.get() == index { ButtonStyle::Primary } else { ButtonStyle::Secondary };
            Button::new(PERIODS[index]).style(style).on_click(move || {
                chosen.set(index);
                line.set(format!("Período: {}", PERIODS[index]));
            })
        };
        let group = ButtonGroup::new([pick(0), pick(1), pick(2)]).label("Período");

        let chips = HStack::new((
            ToggleButton::new(open_only.binding(), "Abertas").count(12).pill(),
            ToggleButton::new(pinned.binding(), "Fixado").icon(IconName::Pin),
        ))
        .spacing(8.0);

        let alignment = ToggleGroup::single(
            align.binding(),
            [
                (Some(IconName::AlignLeft), "À esquerda"),
                (Some(IconName::AlignCenter), "Ao centro"),
                (Some(IconName::AlignRight), "À direita"),
            ],
        );
        let format_group = ToggleGroup::multiple(
            marks.binding(),
            [(Some(IconName::Bold), "Negrito"), (Some(IconName::Italic), "Itálico"), (None, "Sublinhado")],
        );
        let alignments = ["à esquerda", "ao centro", "à direita"];
        let state = format!(
            "Filtro abertas: {} · alinhado {} · {} marcas",
            if open_only.get() { "sim" } else { "não" },
            alignments[align.get().min(2)],
            marks.get().len()
        );

        let keys = HStack::new((
            Text::new("Abra a paleta com"),
            Kbd::new("⌘K"),
            Text::new("ou pressione"),
            Kbd::new("Enter").inherit_color(),
            Text::new("para enviar"),
        ))
        .spacing(6.0)
        .wrap()
        .align(Align::Center);

        cx.child(
            &VStack::new((
                VStack::new((heading("Barra de ícones"), toolbar)).spacing(8.0),
                VStack::new((heading("Grupos"), group, chips, alignment, format_group, Text::new(state)))
                    .spacing(8.0)
                    .align(Align::Start),
                VStack::new((heading("Teclas"), keys)).spacing(8.0),
                Text::new(said.get()),
            ))
            .spacing(16.0)
            .padding(if narrow { 0.0 } else { 16.0 })
            .align(Align::Stretch),
        )
    }
}
