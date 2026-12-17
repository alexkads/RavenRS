//! Screens and windows: the screens of the desktop by name, the one the app is on, and a window of
//! its own that fills the screen picked, as a projector or a screen turned to a client asks for
//! (#1369). The id of the screen is kept, so the window finds it again after it is unplugged and
//! plugged back in.
use ravenrs::prelude::*;

/// The control registered in the center.
pub const ID: &str = "ScreensDemo";
/// The page's navigation caption.
pub const PAGE: &str = "Telas e janelas";

/// What the open window shows: one slide, large, as on a projector.
struct Slide;

impl View for Slide {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        cx.child(
            &VStack::new((
                Text::new("Slide 1").style(TextStyle::Display),
                Text::new("Aberto pelo Raven Feature Center").foreground(Semantic::InkMuted),
            ))
            .spacing(12.0)
            .padding(48.0),
        )
    }
}

/// Every public feature of the screens and of a window that fills one.
#[derive(Debug, Default)]
pub struct ScreensPage;

impl View for ScreensPage {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let picked = cx.use_state(|| None::<ScreenId>);
        let filling = cx.use_state(|| true);
        let open = cx.use_state(|| false);
        let windows = cx.windows();
        let screens = windows.screen_info();
        let here = windows.screen_of(windows.current()).map(|screen| screen.id);
        let chosen = picked.get().and_then(|id| windows.screen(&id));

        if windows.supported() && open.get() {
            let at = windows
                .place()
                .map_or(Point::new(80.0, 80.0), |place| place.to_desktop(Point::new(40.0, 40.0)));
            let closed = open.clone();
            let screen = if filling.get() { picked.get() } else { None };
            cx.window(
                ChildWindow::new(1, "Apresentação", Rect::new(at.x, at.y, 640.0, 360.0), Slide)
                    .full_screen(screen)
                    .on_close(move || closed.set(false)),
            );
        }

        let cards: Vec<AnyView> = screens
            .iter()
            .map(|screen| {
                let mut badges: Vec<AnyView> = Vec::new();
                if screen.main {
                    badges.push(Box::new(Badge::new("Principal").tone(Tone::Accent)));
                }
                if here.as_ref() == Some(&screen.id) {
                    badges.push(Box::new(Badge::new("Onde está o app").tone(Tone::Neutral)));
                }
                let on = open.get() && picked.get().as_ref() == Some(&screen.id);
                let (picked, open, filling, id) =
                    (picked.clone(), open.clone(), filling.clone(), screen.id.clone());
                Box::new(
                    Card::new(
                        VStack::new((
                            Text::new(screen.label()).style(TextStyle::Headline),
                            Text::new(format!(
                                "Escala {}× · {} × {} pixels",
                                screen.scale, screen.pixels.0, screen.pixels.1
                            ))
                            .foreground(Semantic::InkMuted),
                            HStack::new(badges).spacing(6.0),
                            Button::new(format!("Abrir em {}", screen.label()))
                                .icon(IconName::Monitor)
                                .on_click(move || {
                                    picked.set(Some(id.clone()));
                                    filling.set(true);
                                    open.set(true);
                                }),
                        ))
                        .spacing(8.0)
                        .align(Align::Start),
                    )
                    .selected(on),
                ) as AnyView
            })
            .collect();

        let state = match (open.get(), &chosen) {
            (false, _) => "Nenhuma janela aberta".to_owned(),
            (true, Some(screen)) if filling.get() => format!("Tela cheia em {}", screen.label()),
            (true, None) if filling.get() && picked.get().is_some() => {
                "A tela guardada não está ligada: a janela fica no retângulo".to_owned()
            }
            (true, _) => "Janela no retângulo".to_owned(),
        };
        let kept = picked.get().map_or_else(|| "nenhum".to_owned(), |id| id.as_str().to_owned());
        let (to_window, to_full, close) = (filling.clone(), filling.clone(), open.clone());

        let body: AnyView = if windows.supported() {
            Box::new(
                VStack::new((
                    Text::new("Telas do sistema").style(TextStyle::Headline),
                    HStack::new(cards).spacing(16.0).wrap(),
                    HStack::new((
                        Button::new("Janela")
                            .selected(open.get() && !filling.get())
                            .disabled(!open.get())
                            .on_click(move || to_window.set(false)),
                        Button::new("Tela cheia")
                            .selected(open.get() && filling.get())
                            .disabled(!open.get() || picked.get().is_none())
                            .on_click(move || to_full.set(true)),
                        Button::new("Fechar a janela")
                            .disabled(!open.get())
                            .on_click(move || close.set(false)),
                    ))
                    .spacing(8.0),
                    Text::new(state),
                    Text::new(format!("Id guardado: {kept}")).foreground(Semantic::InkMuted),
                ))
                .spacing(12.0)
                .align(Align::Start),
            )
        } else {
            Box::new(Alert::new(
                "Sem outras janelas",
                "Aqui o sistema não abre outras janelas (navegador ou teste): a lista de telas fica vazia e a janela não abre.",
            ))
        };

        cx.child(
            &VStack::new((
                Text::new(PAGE).style(TextStyle::Title),
                Text::new("As telas do computador pelo nome, a tela em que o app está e uma janela própria que ocupa a tela escolhida: um projetor ou uma tela virada para o cliente, com o app seguindo na principal. O id da tela é guardado e volta a achar a mesma tela depois de desligada e religada.")
                    .foreground(Semantic::InkMuted),
                body,
            ))
            .spacing(12.0)
            .padding(16.0)
            .max_width(960.0)
            .align(Align::Start),
        )
    }
}
