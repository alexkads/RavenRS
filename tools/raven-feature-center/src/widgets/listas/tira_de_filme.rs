//! Filmstrip: a strip of thumbnails as long as it needs to be, every public feature on one page.
//! The slides of a slideshow in an order people change, by dragging one (a line shows where it
//! lands; letting go away from the strip calls it off) or with Alt and the arrows; how cells are
//! chosen, one, several or none; the size of the cells, of the strip and of the gap; what screen
//! readers call the strip and each cell; what identifies each one; and the opening of a cell. Each
//! event writes what happened on a line.
use std::collections::BTreeSet;

use ravenrs::prelude::*;

/// The control registered in the center.
pub const ID: &str = "FilmstripDemo";
/// The page's navigation caption.
pub const PAGE: &str = "Tira de filme";

/// How many slides the slideshow has.
const SLIDES: u64 = 12;

/// Every public feature of Filmstrip on one page.
#[derive(Debug, Default)]
pub struct FilmstripPage;

/// A slide as the app keeps it: its number, which stays with it when it moves.
fn thumbnail(number: u64, cell: FilmstripCell) -> impl View {
    let shade = (number % 6) as f32 / 6.0;
    let picture = ImageData::from_fn(48, 32, move |x, y| {
        Color::rgb(0.25 + shade * 0.5, 0.3 + y as f32 / 120.0, 0.65 - x as f32 / 160.0)
    });
    let picture: AnyView = match picture {
        Some(picture) => Box::new(Image::new(picture).height(44.0).stretch()),
        None => Box::new(Spacer::new()),
    };
    let tone = if cell.selected { Semantic::Accent } else { Semantic::InkMuted };
    VStack::new((picture, Text::new(format!("{number}")).style(TextStyle::Caption).foreground(tone)))
        .spacing(2.0)
        .align(Align::Center)
}

impl View for FilmstripPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let order = cx.use_state(|| (1..=SLIDES).collect::<Vec<u64>>());
        let chosen = cx.use_state(|| BTreeSet::from([0_usize]));
        let several = cx.use_state(BTreeSet::<usize>::new);
        let said = cx.use_state(|| "Nada aconteceu ainda.".to_owned());
        let shown = order.get();
        let (cells, names, keys) = (shown.clone(), shown.clone(), shown.clone());
        let (moved, opened) = (order.clone(), said.clone());
        let told = said.clone();
        let slideshow =
            Filmstrip::new(shown.len(), move |cell: FilmstripCell| thumbnail(cells[cell.index], cell))
                .key(move |index| keys[index])
                .cell_name(move |index| format!("Slide {}", names[index]))
                .selection(chosen.binding())
                .mode(SelectionMode::Single)
                .cell_width(72.0)
                .height(84.0)
                .spacing(6.0)
                .label("Slides do diaporama")
                .fade(Semantic::Canvas)
                .reorderable(true)
                .on_reorder(move |from, to| {
                    moved.update(|slides| {
                        let slide = slides.remove(from);
                        slides.insert(to, slide);
                    });
                    told.set(format!("on_reorder({from}, {to})"));
                })
                .on_activate(move |index| opened.set(format!("Aberto o slide na posição {}", index + 1)));
        let contact = Filmstrip::new(200, |cell: FilmstripCell| thumbnail(cell.index as u64 + 1, cell))
            .cell_name(|index| format!("Foto {}", index + 1))
            .selection(several.binding())
            .mode(SelectionMode::Multiple)
            .cell_width(56.0)
            .height(68.0)
            .spacing(4.0)
            .label("Fotos do rolo");
        let preview = Filmstrip::new(8, |cell: FilmstripCell| thumbnail(cell.index as u64 + 1, cell))
            .mode(SelectionMode::None)
            .label("Só para ver");
        let order_text: Vec<String> = shown.iter().map(u64::to_string).collect();
        cx.child(
            &VStack::new((
                Text::new(PAGE).style(TextStyle::Title),
                Text::new("Miniaturas numa tira, só as que aparecem são montadas. Arraste um slide para mudar a ordem, ou use Alt e as setas; soltar fora da tira cancela.")
                    .foreground(Semantic::InkMuted),
                Text::new("Diaporama que muda de ordem").style(TextStyle::Headline),
                slideshow,
                Text::new(format!("Ordem: {}", order_text.join(" "))),
                Text::new(said.get()),
                Text::new("Várias escolhas").style(TextStyle::Headline),
                contact,
                Text::new(format!("Escolhidas: {}", several.get().len())),
                Text::new("Sem escolha").style(TextStyle::Headline),
                preview,
            ))
            .spacing(12.0)
            .padding(16.0)
            .align(Align::Stretch),
        )
    }
}
