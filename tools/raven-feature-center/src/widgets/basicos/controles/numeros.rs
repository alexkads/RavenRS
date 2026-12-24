//! `Stepper`, `ZoomControl` and `Pagination`, every feature: seats on a booking, the zoom of a
//! picture and of its thumbnails, and the pages of a list. A line sums up every value.

use ravenrs::prelude::*;

/// The control's name, as the session knows it.
pub const ID: &str = "NumbersDemo";
/// The page's name, as the navigation shows it.
pub const PAGE: &str = "Números e páginas";

/// How many pages the list has.
pub const PAGES_IN_LIST: usize = 12;

fn heading(text: &str) -> Text {
    Text::new(text.to_owned()).style(TextStyle::Headline)
}

/// The page: steppers, the zoom and the pages, and a line with every value.
#[derive(Debug, Default)]
pub struct NumbersPage;

impl View for NumbersPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let narrow = cx.viewport().width < 720.0;
        let seats = cx.use_state(|| 2_i32);
        let fixed = cx.use_state(|| 4_i32);
        let zoom = cx.use_state(|| ZoomView::at(1.0));
        let cells = cx.use_state(|| ZoomView::at(1.0));
        let page = cx.use_state(|| 0_usize);
        let other = cx.use_state(|| 3_usize);

        let steppers = HStack::new((
            Stepper::new(seats.binding()).range(1, 9).label("Lugares"),
            Stepper::new(fixed.binding()).label("Lugares do plano (só leitura)").read_only(true),
            Stepper::new(fixed.binding()).label("Mesas extras (desligado)").disabled(true),
        ))
        .spacing(16.0)
        .wrap()
        .align(Align::Center);

        let zooms = HStack::new((
            ZoomControl::new(zoom.binding()).range(0.25, 4.0).label("Zoom da foto"),
            ZoomControl::new(zoom.binding())
                .range(0.25, 4.0)
                .size(ButtonSize::Medium)
                .label("Zoom da foto, maior"),
        ))
        .spacing(16.0)
        .wrap();
        let scale = zoom.get();
        let zoom_line = if scale.fit {
            "Zoom: cabe na tela".to_string()
        } else {
            format!("Zoom: {:.0}%", scale.scale * 100.0)
        };
        // Thumbnails have nothing to fit in the window: only their size changes.
        let thumbnails = HStack::new((
            ZoomControl::new(cells.binding())
                .range(0.5, 2.0)
                .fit_buttons(false)
                .label("Tamanho das miniaturas"),
            Text::new(format!("Miniaturas: {:.0}%", cells.get().scale * 100.0)),
        ))
        .spacing(16.0)
        .align(Align::Center);

        let pages = VStack::new((
            Pagination::new(page.binding(), PAGES_IN_LIST),
            Pagination::new(other.binding(), PAGES_IN_LIST).compact().labels("Voltar", "Avançar", "Folha"),
        ))
        .spacing(8.0)
        .align(Align::Start);

        let summary = format!(
            "{} lugares · página {} de {PAGES_IN_LIST} · folha {}",
            seats.get(),
            page.get() + 1,
            other.get() + 1,
        );

        cx.child(
            &VStack::new((
                VStack::new((heading("Quantidades"), steppers)).spacing(8.0),
                VStack::new((heading("Zoom"), zooms, Text::new(zoom_line), thumbnails)).spacing(8.0),
                VStack::new((heading("Páginas"), pages)).spacing(8.0),
                Text::new(summary),
            ))
            .spacing(16.0)
            .padding(if narrow { 0.0 } else { 16.0 })
            .align(Align::Stretch),
        )
    }
}
