//! `ZoomPanView`, every feature: a picture that zooms and pans with the wheel, a pinch, a drag
//! and the keyboard, in a range and with or without a throw that coasts; and drawn content, a map
//! with a marker that pulses while the view is animated. The colors come from the theme.

use ravenrs::prelude::*;

/// The control's name, as the session knows it.
pub const ID: &str = "ZoomPanDemo";
/// The page's name, as the navigation shows it.
pub const PAGE: &str = "Zoom e panorâmica";

/// A picture made from the theme's colors: a gradient from the accent to the success color.
fn picture(theme: &Theme) -> ImageData {
    let (a, b) = (theme.color(Semantic::Accent), theme.color(Semantic::Success));
    ImageData::from_fn(320, 200, move |x, y| {
        let u = (x as f32 / 320.0 + y as f32 / 200.0) / 2.0;
        Color::rgb(a.r + (b.r - a.r) * u, a.g + (b.g - a.g) * u, a.b + (b.b - a.b) * u)
    })
    .unwrap_or_else(|| unreachable!("the size is not zero"))
}

/// Every public feature of ZoomPanView on one page.
#[derive(Debug, Default)]
pub struct ZoomPanPage;

impl View for ZoomPanPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let photo = cx.use_state(ZoomView::default);
        let map = cx.use_state(ZoomView::default);
        let moving = cx.use_state(|| true);
        let theme = *cx.theme();
        let (grid, ink, accent) =
            (theme.color(Semantic::Border), theme.color(Semantic::Surface), theme.color(Semantic::Accent));
        // A map of 400 by 300 units: a grid and a marker that pulses with the view's time.
        let draw = move |p: ZoomPanPaint, scene: &mut Scene| {
            scene.push_quad(Quad::new(p.placed, ink));
            for i in 0..=8 {
                let x = p.placed.x() + i as f32 * 50.0 * p.scale;
                scene.push_quad(Quad::new(Rect::new(x, p.placed.y(), 1.0, p.placed.height()), grid));
            }
            for j in 0..=6 {
                let y = p.placed.y() + j as f32 * 50.0 * p.scale;
                scene.push_quad(Quad::new(Rect::new(p.placed.x(), y, p.placed.width(), 1.0), grid));
            }
            let pulse = 6.0 + 3.0 * ((p.time * 3.0).sin() as f32 * 0.5 + 0.5);
            let (cx, cy) = (p.placed.x() + 250.0 * p.scale, p.placed.y() + 120.0 * p.scale);
            let r = pulse * p.scale.max(0.5);
            scene.push_quad(Quad::new(Rect::new(cx - r, cy - r, r * 2.0, r * 2.0), accent).radius(r));
        };
        let toggle = moving.clone();
        cx.child(
            &VStack::new((
                Text::new(PAGE).style(TextStyle::Title),
                Text::new(
                    "Roda do mouse, pinça ou + e − para ampliar; arraste ou as setas para andar. Solto com força, o arrasto continua por inércia.",
                )
                .foreground(Semantic::InkMuted),
                HStack::new((
                    VStack::new((
                        Text::new("Foto").style(TextStyle::Headline),
                        // image, size, range and inertia off: it stops where the drag stops.
                        ZoomPanView::image(photo.binding(), picture(&theme))
                            .size(320.0, 200.0)
                            .range(0.5, 8.0)
                            .inertia(false)
                            .label("Foto ampliável"),
                        Text::new(format!("Foto em {:.0}%", photo.get().scale * 100.0)),
                    ))
                    .spacing(8.0),
                    VStack::new((
                        Text::new("Mapa desenhado").style(TextStyle::Headline),
                        // custom, grow and animated: the marker pulses while it is on.
                        VStack::new((ZoomPanView::custom(map.binding(), Size::new(400.0, 300.0), draw)
                            .grow(1.0)
                            .animated(moving.get())
                            .label("Mapa com marcador"),))
                        .height(240.0)
                        .width(360.0),
                        Toggle::new(moving.binding()).label("Marcador pulsando"),
                        Text::new(if toggle.get() { "O marcador pulsa." } else { "O marcador está parado." }),
                    ))
                    .spacing(8.0),
                ))
                .spacing(24.0)
                .align(Align::Start),
            ))
            .spacing(16.0)
            .padding(48.0)
            .align(Align::Start),
        )
    }
}
