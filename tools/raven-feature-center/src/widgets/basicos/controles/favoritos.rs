//! `FavoriteToggle`, every feature: a heart and a star, the sizes and a color of their own, and a line
//! that says what is marked.

use ravenrs::prelude::*;

/// The control's name, as the session knows it.
pub const ID: &str = "FavoritesDemo";
/// The page's name, as the navigation shows it.
pub const PAGE: &str = "Favoritos";

fn heading(text: &str) -> Text {
    Text::new(text.to_owned()).style(TextStyle::Headline)
}

fn yes(on: bool) -> &'static str {
    if on { "sim" } else { "não" }
}

/// The page: the marks, and a line with what is marked.
#[derive(Debug, Default)]
pub struct FavoritesPage;

impl View for FavoritesPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let narrow = cx.viewport().width < 720.0;
        let liked = cx.use_state(|| false);
        let starred = cx.use_state(|| true);

        let marks = HStack::new((
            FavoriteToggle::new(liked.binding()).label("Retrato quente"),
            FavoriteToggle::new(starred.binding()).label("Projeto principal").star(),
            FavoriteToggle::new(liked.binding()).label("Retrato quente, grande").size(24.0),
            FavoriteToggle::new(starred.binding())
                .label("Projeto principal, em azul")
                .star()
                .color(Color::hex(0x2563EB)),
        ))
        .spacing(8.0)
        .align(Align::Center);

        let summary = format!("Favorito: {} · estrela: {}", yes(liked.get()), yes(starred.get()));

        cx.child(
            &VStack::new((VStack::new((heading("Favoritos"), marks)).spacing(8.0), Text::new(summary)))
                .spacing(16.0)
                .padding(if narrow { 0.0 } else { 16.0 })
                .align(Align::Stretch),
        )
    }
}
