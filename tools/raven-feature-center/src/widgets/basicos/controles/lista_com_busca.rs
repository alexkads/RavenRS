//! `Combobox`, every feature: a city typed to filter the list, one that fills its place, one only to
//! read and one off. A line says what was picked.

use ravenrs::prelude::*;

/// The control's name, as the session knows it.
pub const ID: &str = "ComboboxDemo";
/// The page's name, as the navigation shows it.
pub const PAGE: &str = "Lista com busca";

/// The cities of the combobox.
pub const CITIES: [&str; 5] = ["São Paulo", "Rio de Janeiro", "Belo Horizonte", "Curitiba", "Recife"];

fn heading(text: &str) -> Text {
    Text::new(text.to_owned()).style(TextStyle::Headline)
}

/// The page: the cities and a line with the ones picked.
#[derive(Debug, Default)]
pub struct ComboboxPage;

impl View for ComboboxPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let narrow = cx.viewport().width < 720.0;
        let city = cx.use_state(|| None::<usize>);
        let neighbour = cx.use_state(|| Some(0_usize));
        let width = if narrow { 160.0 } else { 220.0 };

        let cities = VStack::new((
            Combobox::new(city.binding(), CITIES)
                .label("Cidade")
                .placeholder("Digite para filtrar")
                .width(width),
            VStack::new((Combobox::new(neighbour.binding(), CITIES).label("Cidade vizinha").fill(),))
                .width(if narrow { 240.0 } else { 320.0 })
                .align(Align::Stretch),
            Combobox::new(neighbour.binding(), CITIES).label("Cidade da matriz (só leitura)").read_only(true),
            Combobox::new(city.binding(), CITIES).label("Cidade de cobrança (desligada)").disabled(true),
        ))
        .spacing(8.0)
        .align(Align::Start);

        let name = |picked: Option<usize>| picked.and_then(|i| CITIES.get(i).copied());
        let summary = format!(
            "Cidade: {} · vizinha: {}",
            name(city.get()).unwrap_or("não escolhida"),
            name(neighbour.get()).unwrap_or("não escolhida"),
        );

        cx.child(
            &VStack::new((
                VStack::new((heading("Digitar para filtrar"), cities)).spacing(8.0),
                Text::new(summary),
            ))
            .spacing(16.0)
            .padding(if narrow { 0.0 } else { 16.0 })
            .align(Align::Stretch),
        )
    }
}
