//! VideoPreview: plays the frames the app makes, every public feature on one page. A slideshow of
//! 48 numbered frames at 24 a second, each a shade and a bar, played and paused from outside and
//! with Space, taken to a frame by dragging the position or with the arrows, looping; a source
//! that takes its time, whose last frame stays on the stage; and a preview with nothing to play.
//! Each event writes what happened on a line.
use std::cell::Cell;
use std::rc::Rc;

use ravenrs::prelude::*;

/// The control registered in the center.
pub const ID: &str = "VideoPreviewDemo";
/// The page's navigation caption.
pub const PAGE: &str = "Prévia de vídeo";

/// How long the slideshow lasts: 48 frames at 24 a second.
const LENGTH: u64 = 2_000;

/// The frame of `ms`: its number in the width of the bar, its shade in the sky.
fn numbered(ms: u64) -> Option<ImageData> {
    let number = ((ms * 24 + 500) / 1_000).min(47) as f32;
    ImageData::from_fn(96, 54, move |x, y| {
        let shade = 0.2 + 0.6 * number / 47.0;
        if y > 46 && (x as f32) < 2.0 * (number + 1.0) {
            Color::WHITE
        } else {
            Color::rgb(shade, 0.35, 0.8 - shade * 0.5)
        }
    })
}

/// Every public feature of VideoPreview on one page.
#[derive(Debug, Default)]
pub struct VideoPreviewPage;

impl View for VideoPreviewPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let playing = cx.use_state(|| false);
        let position = cx.use_state(|| 0_u64);
        let said = cx.use_state(|| "Nada aconteceu ainda.".to_owned());
        // A source that has a frame only every other time it is asked: the one before stays.
        let asked = cx.use_state(|| Rc::new(Cell::new(0_u32))).peek().clone();
        let told = said.clone();
        let slideshow = VideoPreview::new(LENGTH, numbered)
            .frame_rate(24.0)
            .playing(playing.binding())
            .position_ms(position.binding())
            .looping(true)
            .height(220.0)
            .label("Diaporama")
            .on_seek(move |ms| told.set(format!("on_seek({ms}) · quadro {}", (ms * 24 + 500) / 1_000)));
        let slow = VideoPreview::new(LENGTH, move |ms| {
            asked.set(asked.get() + 1);
            asked.get().is_multiple_of(2).then(|| numbered(ms)).flatten()
        })
        .height(120.0)
        .label("Fonte que demora");
        let on = playing.get();
        cx.child(
            &VStack::new((
                Text::new(PAGE).style(TextStyle::Title),
                Text::new("Toca os quadros que o app faz, numa textura só. Espaço toca e pausa, as setas vão ao quadro anterior e ao seguinte, e a posição se arrasta.")
                    .foreground(Semantic::InkMuted),
                Text::new("Diaporama de 48 quadros").style(TextStyle::Headline),
                slideshow,
                HStack::new((
                    Button::new(if on { "Pausar de fora" } else { "Tocar de fora" }).on_click({
                        let playing = playing.clone();
                        move || playing.set(!playing.get())
                    }),
                    Button::new("Ir à metade").on_click({
                        let position = position.clone();
                        move || position.set(LENGTH / 2)
                    }),
                ))
                .spacing(8.0),
                Text::new(format!("Tocando: {} · posição {} ms", if on { "sim" } else { "não" }, position.get())),
                Text::new(said.get()),
                Text::new("Fonte que demora").style(TextStyle::Headline),
                slow,
                Text::new("Sem nada para tocar").style(TextStyle::Headline),
                VideoPreview::empty().height(120.0),
            ))
            .spacing(12.0)
            .padding(16.0)
            .max_width(720.0)
            .align(Align::Stretch),
        )
    }
}
