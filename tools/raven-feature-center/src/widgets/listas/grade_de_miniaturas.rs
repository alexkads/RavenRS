//! ImageGrid: a grid of thumbnails as long as it needs to be, every public feature on one page.
//! A contact sheet of 5 000 photos that builds only the rows that show, with as many columns as fit
//! the zoom; how cells are chosen, one, several or none; the size, the height and the gap of the
//! cells; what screen readers call the grid and each cell; what identifies each one; and the
//! opening, the right click and the cells in view, each event written on a line.
use std::collections::BTreeSet;

use ravenrs::prelude::*;

/// The control registered in the center.
pub const ID: &str = "ImageGridDemo";
/// The page's navigation caption.
pub const PAGE: &str = "Grade de miniaturas";

/// How many photos the contact sheet has.
const PHOTOS: usize = 5_000;

/// Every public feature of ImageGrid on one page.
#[derive(Debug, Default)]
pub struct ImageGridPage;

/// A photo as the app shows it: its picture, its name and its stars.
fn photo(cell: ImageGridCell) -> impl View {
    let shade = (cell.index % 8) as f32 / 8.0;
    let picture = ImageData::from_fn(48, 36, move |x, y| {
        Color::rgb(0.25 + shade * 0.5, 0.3 + y as f32 / 120.0, 0.65 - x as f32 / 160.0)
    });
    let picture: AnyView = match picture {
        Some(picture) => Box::new(Image::new(picture).stretch()),
        None => Box::new(Spacer::new()),
    };
    let tone = if cell.selected { Semantic::Accent } else { Semantic::InkMuted };
    VStack::new((
        picture,
        Text::new(format!("IMG_{:04}", cell.index + 1)).style(TextStyle::Caption).foreground(tone),
        Rating::read_only((cell.index % 6) as u32).size(10.0),
    ))
    .spacing(2.0)
    .align(Align::Stretch)
}

impl View for ImageGridPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let zoom = cx.use_state(|| 120.0_f32);
        let chosen = cx.use_state(|| BTreeSet::from([0_usize]));
        let single = cx.use_state(BTreeSet::<usize>::new);
        let said = cx.use_state(|| "Nada aconteceu ainda.".to_owned());
        let seen = cx.use_state(|| "À vista: nada".to_owned());
        let (opened, menu, visible) = (said.clone(), said.clone(), seen.clone());
        let size = zoom.get();
        let sheet = ImageGrid::new(PHOTOS, photo)
            .key(|index| 10_000 + index as u64)
            .cell_name(|index| format!("Foto {}", index + 1))
            .selection(chosen.binding())
            .mode(SelectionMode::Multiple)
            .cell_size(size)
            .cell_height(size + 34.0)
            .spacing(6.0)
            .height(360.0)
            .label("Fotos do ensaio")
            .on_activate(move |index| opened.set(format!("Aberta a foto {}", index + 1)))
            .on_context_menu(move |index, _| menu.set(format!("Menu da foto {}", index + 1)))
            .on_visible(move |range| visible.set(format!("À vista: {} a {}", range.start + 1, range.end)));
        let picker = ImageGrid::new(24, photo)
            .cell_name(|index| format!("Capa {}", index + 1))
            .selection(single.binding())
            .mode(SelectionMode::Single)
            .cell_size(80.0)
            .height(220.0)
            .label("Escolha da capa");
        let preview = ImageGrid::new(12, photo)
            .mode(SelectionMode::None)
            .cell_size(64.0)
            .height(160.0)
            .label("Só para ver");
        let (smaller, larger) = (zoom.clone(), zoom.clone());
        cx.child(
            &VStack::new((
                Text::new(PAGE).style(TextStyle::Title),
                Text::new("Uma grade de miniaturas que monta só as linhas que aparecem: 5 000 fotos custam o mesmo que dez. As colunas seguem o zoom; Shift, Ctrl ou Cmd escolhem várias; as setas andam por foto e por linha.")
                    .foreground(Semantic::InkMuted),
                HStack::new((
                    Button::new("Menor").on_click(move || smaller.update(|z| *z = (*z - 40.0).max(80.0))),
                    Button::new("Maior").on_click(move || larger.update(|z| *z = (*z + 40.0).min(280.0))),
                    Text::new(format!("Zoom: {size:.0}")),
                ))
                .spacing(8.0),
                sheet,
                Text::new(format!("Escolhidas: {}", chosen.get().len())),
                Text::new(said.get()),
                Text::new(seen.get()),
                Text::new("Uma escolha").style(TextStyle::Headline),
                picker,
                Text::new(format!("Capa: {}", single.get().iter().next().map_or("nenhuma".to_owned(), |i| (i + 1).to_string()))),
                Text::new("Sem escolha").style(TextStyle::Headline),
                preview,
            ))
            .spacing(12.0)
            .padding(16.0)
            .align(Align::Stretch),
        )
    }
}
