//! Canvas: a box the application draws by hand, once or as time passes, with a size of its own or
//! what is left of its row.
use ravenrs::prelude::*;

/// The control registered in the center.
pub const ID: &str = "CanvasDemo";
/// The page's navigation caption.
pub const PAGE: &str = "Tela de desenho";

/// The heights of the bars, as parts of the canvas.
const BARS: [f32; 5] = [0.35, 0.6, 0.45, 0.9, 0.7];

fn bars(color: Color) -> Canvas {
    Canvas::new(move |frame, scene| {
        let step = frame.width() / BARS.len() as f32;
        for (i, part) in BARS.iter().enumerate() {
            let height = frame.height() * part;
            let bar = Rect::new(frame.x() + step * i as f32, frame.max_y() - height, step * 0.7, height);
            scene.push_quad(Quad::new(bar, color).radius(3.0));
        }
    })
}

/// Every public feature of Canvas on one page.
#[derive(Debug, Default)]
pub struct CanvasPage;

impl View for CanvasPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let (first, second) = (cx.theme().color(Semantic::Chart2), cx.theme().color(Semantic::Chart3));
        let running = Canvas::live(|frame, time, theme, scene| {
            let radius = frame.height() / 2.0;
            scene.push_quad(Quad::new(frame, theme.color(Semantic::Track)).radius(radius));
            let at = frame.x() + (time / 2.0).fract() as f32 * (frame.width() - 48.0);
            let light = Rect::new(at, frame.y(), 48.0, frame.height());
            scene.push_quad(Quad::new(light, theme.color(Semantic::Highlight)).radius(radius));
        })
        .size(240.0, 8.0);
        cx.child(
            &VStack::new((
                Text::new(PAGE).style(TextStyle::Title),
                Text::new("Uma caixa que a aplicação desenha à mão, para o que ainda não tem componente.")
                    .foreground(Semantic::InkMuted),
                Text::new("Ao vivo").style(TextStyle::Headline),
                Text::new(
                    "Redesenha com o relógio, sem montar a tela de novo, e recebe o tema: troca de cor com ele.",
                )
                .foreground(Semantic::InkMuted),
                running,
                Text::new("Parada").style(TextStyle::Headline),
                Text::new("À esquerda com tamanho fixo; à direita com o que sobra da linha.")
                    .foreground(Semantic::InkMuted),
                HStack::new((bars(first).size(120.0, 80.0), bars(second).grow(1.0)))
                    .spacing(24.0)
                    .height(80.0)
                    .align(Align::Stretch),
            ))
            .spacing(12.0)
            .padding(16.0)
            .max_width(720.0)
            .align(Align::Stretch),
        )
    }
}
