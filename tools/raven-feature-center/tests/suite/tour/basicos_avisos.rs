//! The steps of the pages in src/widgets/basicos/avisos/.

use super::*;
use raven_feature_center::widgets::basicos::avisos::{alertas, espera, menu_de_contexto};
use ravenrs_core::{Color, Event, Key, Point, PointerButton};

impl Center {
    /// The middle of what is called exactly this.
    fn middle_of(&mut self, name: &str) -> Point {
        self.settle();
        let tree = self.ui.access_tree();
        let node = tree.nodes.iter().find(|n| n.name.as_deref() == Some(name) && n.role != Role::Group);
        let b = node.unwrap_or_else(|| panic!("nothing called {name}: {:?}", self.texts())).bounds;
        Point::new(b.x() + b.width() / 2.0, b.y() + b.height() / 2.0)
    }

    /// Rests the pointer over what is called this.
    fn hover_on(&mut self, name: &str) {
        let at = self.middle_of(name);
        self.ui.handle_event(&Event::PointerMove { position: at });
        self.settle();
    }

    /// Clicks what is called this with the right button.
    fn right_click_on(&mut self, name: &str) {
        let at = self.middle_of(name);
        self.ui.handle_event(&Event::PointerMove { position: at });
        self.ui.handle_event(&Event::PointerDown { position: at, button: PointerButton::Secondary });
        self.ui.handle_event(&Event::PointerUp { position: at, button: PointerButton::Secondary });
        self.settle();
    }
}

/// The pill painted under the words of a badge, and the colors of what is written on it.
fn painted_badge(c: &mut Center, words: &str) -> (Quad, Vec<Color>) {
    let at = c.middle_of(words);
    let painted = c.ui.scene().primitives();
    let pill = painted
        .iter()
        .filter_map(|p| match p {
            Primitive::Quad(q) if q.rect.contains(at) => Some(*q),
            _ => None,
        })
        .min_by(|a, b| a.rect.width().total_cmp(&b.rect.width()))
        .unwrap_or_else(|| panic!("nothing painted under {words}"));
    let inks = painted.iter().filter_map(|p| match p {
        Primitive::Glyphs(run) => {
            let first = run.glyphs.first()?;
            pill.rect.contains(Point::new(first.x, first.y)).then_some(run.color)
        }
        _ => None,
    });
    (pill, inks.collect())
}

#[test]
fn the_alerts_answer_the_toasts_come_with_actions() {
    let mut c = Center::memory("ana");
    c.press("Avisos");
    assert!(c.says("As 32 notas foram enviadas"), "a toned alert: {:?}", c.texts());
    assert!(c.says("Só a mensagem, quando um título repetiria o lugar."), "Alert::message");
    c.press("Tentar de novo");
    assert!(c.says("Sincronização refeita"), "the alert's action: {:?}", c.texts());
    c.press("Revisar");
    assert!(c.says("Revisão pedida pela faixa"), "the compact strip keeps its action: {:?}", c.texts());

    c.activate(alertas::CORNERS[1]);
    c.activate("Acima da barra de status");
    c.press("Mostrar aviso de sucesso");
    assert!(c.says("Avisos na tela: 1"), "show: {:?}", c.texts());
    assert!(c.says("Suas alterações estão guardadas."), "the toaster shows it: {:?}", c.texts());
    c.press("Aviso de 10 segundos");
    c.press("Aviso fixo");
    assert!(c.says("Avisos na tela: 3"), "{:?}", c.texts());
    assert!(c.says("Faltam três arquivos."));
    c.press("Aviso com ação");
    assert!(c.says("Uma fatura foi para a lixeira."), "{:?}", c.texts());
    c.press("Desfazer");
    assert!(
        c.says("Exclusão desfeita") || c.says("O aviso da exclusão saiu"),
        "the toast's button runs and closes it: {:?}",
        c.texts()
    );
    assert!(!c.says("Uma fatura foi para a lixeira."), "closed by its button");

    assert!(c.says("A etiqueta diz: Fatura paga"), "Badge::text: {:?}", c.texts());
    assert!(c.has_name("Atrasada") && c.has_name("Mercado"), "badges by tone and color");
    // solid: over a photo, the whole color with no edge, and what is written on it reads. The photos
    // are at the end of the page: a tall window paints them.
    c.ui.set_viewport(Size::new(1600.0, 3200.0), 1.0);
    let theme = Theme::raven_dark();
    for (words, color) in [
        ("Aprovada", theme.color(Semantic::Success)),
        ("Rejeitada", theme.color(Semantic::Danger)),
        ("Capa do álbum", Color::hex(0xF5C518)),
    ] {
        let (pill, inks) = painted_badge(&mut c, words);
        assert_eq!(pill.fill, color.into(), "{words}: nothing of the photo shows through");
        assert_eq!(pill.border, None, "{words}");
        assert!(!inks.is_empty() && inks.iter().all(|i| i.contrast_ratio(color) >= 4.5), "{words}: {inks:?}");
        let middle = pill.rect.center();
        let photo = |p: &Primitive| matches!(p, Primitive::Image(image) if image.rect.contains(middle));
        assert!(c.ui.scene().primitives().iter().any(photo), "{words}: over a photo");
    }
    let (tinted, _) = painted_badge(&mut c, "Atrasada");
    let tint = theme.color(Semantic::Danger).with_alpha(0.14);
    assert_eq!(tinted.fill, tint.into(), "a badge that is not solid keeps its tint");
}

#[test]
fn the_layers_open_close_their_own_way_and_explain() {
    let mut c = Center::memory("ana");
    c.press("Camadas por cima");

    c.press("Renomear o projeto");
    assert!(c.says("O nome aparece no topo de cada relatório."), "description: {:?}", c.texts());
    c.type_into("Nome do projeto", " 2");
    c.press("Salvar o nome");
    assert!(c.says("Projeto renomeado para Raven Finanças 2"), "content and action: {:?}", c.texts());
    c.press("Renomear o projeto");
    c.press("Fechar sem renomear");
    assert!(!c.has_name("Salvar o nome"), "close_label names the X, which closes it");
    c.press("Renomear o projeto");
    c.key(Key::Escape);
    assert!(!c.has_name("Salvar o nome"), "Escape closes it");

    c.press("Descartar as alterações");
    c.key(Key::Escape);
    assert!(c.has_name("Continuar editando"), "close_on_escape(false) keeps it open");
    assert!(!c.has_name("Fechar sem renomear"), "no X: close_button(false)");
    c.press("Descartar");
    assert!(c.says("Alterações descartadas"), "{:?}", c.texts());

    c.press("Abrir os filtros à esquerda");
    assert!(c.says("O que entra na lista de faturas."), "the sheet: {:?}", c.texts());
    c.press("Aplicar os filtros");
    assert!(c.says("Filtros aplicados"), "{:?}", c.texts());
    c.press("Abrir os detalhes à direita");
    assert!(c.says("Vence em 20/11"), "the right sheet: {:?}", c.texts());
    c.key(Key::Escape);

    c.press("Opções da exportação");
    c.press("Exportar agora");
    assert!(c.says("Exportação começou"), "the popover's content: {:?}", c.texts());
    c.press("Ver a recusa");
    assert!(c.says("Dois arquivos foram recusados"), "a bare popover above: {:?}", c.texts());
    c.key(Key::Escape);

    assert!(c.says("Veja o valor na lei do município"), "HelpTip::how: {:?}", c.texts());
    assert!(!c.says("desde 2021"), "the card waits for the pointer");
    c.hover_on("@ana.souza");
    assert!(c.says("Contas a receber · desde 2021"), "the hover card: {:?}", c.texts());
}

#[test]
fn the_context_menu_opens_on_a_right_click_and_runs_its_items() {
    let mut c = Center::memory("ana");
    c.press("Menu de contexto");
    assert!(!c.has_name("Marcar como paga"), "the context menu waits for a right click");
    c.right_click_on(menu_de_contexto::ROW);
    assert!(c.has_name("Copiar o número") && c.has_name("Excluir a fatura"), "every item: {:?}", c.texts());
    c.activate("Marcar como paga");
    assert!(c.says("Fatura marcada como paga"), "the context menu: {:?}", c.texts());
}

#[test]
fn the_card_loads_and_the_opening_screen_goes_through_its_steps() {
    let mut c = Center::memory("ana");
    c.press("Espera e abertura");
    assert!(!c.has_name("Ana Souza"), "the placeholder while it loads");
    c.activate("Cartão carregando");
    assert!(c.has_name("Ana Souza"), "the card comes in: {:?}", c.texts());

    c.ui.set_time(10.0);
    c.activate("Com o logotipo do app");
    c.press("Mostrar a abertura");
    assert!(c.has_name("Raven Finanças"), "the opening screen: {:?}", c.texts());
    // It covers the page: only what it says can be read.
    assert!(c.says(espera::STEPS[0]) && c.says("0%"), "the status and the bar: {:?}", c.texts());
    assert!(!c.has_name("Mostrar a abertura"), "the page is out of reach under it");
    c.ui.set_time(10.0 + espera::SPLASH_SECONDS / 2.0);
    assert!(c.says(espera::STEPS[1]) && c.says("50%"), "the status follows: {:?}", c.texts());
    c.ui.set_time(10.0 + espera::SPLASH_SECONDS + 1.0);
    assert!(c.says("A abertura terminou e o app ficou à mão"), "{:?}", c.texts());
}

#[test]
fn the_live_numbers_follow_the_period() {
    let mut c = Center::memory("ana");
    c.press("Números ao vivo");
    assert!(c.says("Período: Mês · receita R$ 48.200"), "{:?}", c.texts());
    c.activate("Semana");
    assert!(c.says("Período: Semana · receita R$ 12.400 · 18 clientes novos"), "{:?}", c.texts());
    assert!(c.has_name("Banco do Norte") && c.has_name("USD 5,12 ▲"), "both strips: {:?}", c.texts());
}
