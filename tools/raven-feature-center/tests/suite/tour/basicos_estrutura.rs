//! The steps of the pages in src/widgets/basicos/estrutura/.

use super::*;
use raven_feature_center::widgets::basicos::estrutura::{icones, janela, rolagem};
use ravenrs_core::{Key, Modifiers};

#[test]
fn the_strip_picks_a_category_and_the_carousel_turns() {
    let mut c = Center::memory("ana");
    c.press("Rolagem");
    assert!(c.says("Linha 30") && c.says("Coluna 16"), "both scroll views: {:?}", c.texts());
    assert!(c.says("Cada cartão aparece") && c.says("2. Layout"), "linked and the scene: {:?}", c.texts());
    c.press(rolagem::CATEGORIES[3]);
    assert!(c.says("Categoria: Hortifrúti"), "{:?}", c.texts());
    assert!(c.says("Mensagem 12") && c.says("Sala 1"), "the vertical strip and the sticky column");
    assert!(c.says(rolagem::SLIDES[0]), "{:?}", c.texts());
    c.press("Próximo slide");
    assert!(c.says(rolagem::SLIDES[1]), "the arrow turns the slide: {:?}", c.texts());
    c.press("Slide 3 de 3");
    assert!(c.says(rolagem::SLIDES[2]), "a dot goes straight there: {:?}", c.texts());
    c.press("Slide anterior");
    assert!(c.says(rolagem::SLIDES[1]));
}

#[test]
fn the_images_fade_and_bad_bytes_are_refused() {
    let mut c = Center::memory("ana");
    c.press("Ícones e fotos");
    assert!(c.has_name("Gradiente em Cobrir") && c.has_name("Gradiente em Caber"), "alt names the images");
    assert!(c.says("PNG lido dos bytes"), "from_bytes decodes a PNG: {:?}", c.texts());
    assert!(c.says("recusados com erro"), "from_bytes refuses what is not an image: {:?}", c.texts());
    assert!(c.has_name(&format!("Foto: {}", icones::PICTURES[0])));
    c.press("Trocar a foto");
    assert!(c.has_name(&format!("Foto: {}", icones::PICTURES[1])), "the crossfade changes the picture");
    assert!(c.says("Foto trocada com dissolução"));
    assert!(c.says("16:9") && c.says("1:1"), "the proportions: {:?}", c.texts());
}

#[test]
fn a_picture_in_bgra_shows_the_colors_of_the_rgba_one() {
    use ravenrs::prelude::PixelFormat;
    let mut c = Center::memory("ana");
    c.press("Ícones e fotos");
    assert!(c.has_name("Foto em RGBA") && c.has_name("Foto em BGRA"), "{:?}", c.texts());
    assert!(c.says("BGRA, como o motor entrega"), "{:?}", c.texts());
    let (rgba, bgra) = (icones::picture_in(PixelFormat::Rgba8), icones::picture_in(PixelFormat::Bgra8));
    assert_eq!(bgra.format(), PixelFormat::Bgra8);
    assert_eq!(rgba.rgba8(), bgra.rgba8(), "the same colors, whatever the order of the bytes");
}

#[test]
fn the_header_acts_and_the_footer_links_answer() {
    let mut c = Center::memory("ana");
    c.press("Seções e cabeçalhos");
    assert!(c.says("Translúcido") && c.says("Vidro justo"), "the glass: {:?}", c.texts());
    c.press("Novo pedido");
    assert!(c.says("Novo pedido aberto"), "the action of the header: {:?}", c.texts());
    assert!(c.says("12 novos") && c.says("3 em falta"), "the badges of both headers");
    c.press("Editar");
    assert!(c.says("Editar a conta"), "the action of the section: {:?}", c.texts());
    assert!(c.says("ana@exemplo.com.br") && c.says("Em dia"), "label and value rows");
    c.press("Privacidade");
    assert!(c.says("Link do rodapé: Privacidade"), "{:?}", c.texts());
    c.press("Termos");
    assert!(c.says("Link do rodapé: Termos"));
    assert!(c.says("© 2026 Raven") && c.says("Painel estreito"), "both footers");
}

#[test]
fn the_grid_changes_its_columns_and_the_layers_align() {
    let mut c = Center::memory("ana");
    c.press("Grade e camadas");
    assert!(c.says("Item 8"), "the cells: {:?}", c.texts());
    c.press("4 colunas");
    assert!(c.says("Grade com 4 colunas"), "{:?}", c.texts());
    assert!(c.says("Início") && c.says("Centro") && c.says("Fim"), "layers aligned each way");
    assert!(c.has_name("Exportar") && c.has_name("Imprimir"), "the spacer keeps the buttons in the row");
}

#[test]
fn a_place_with_nothing_to_show_leaves_no_space_behind() {
    let mut c = Center::memory("ana");
    c.press("Grade e camadas");
    // How far the price stands below the name of the coffee.
    let gap = |c: &mut Center| {
        c.settle();
        let tree = c.ui.access_tree();
        let at = |text: &str| tree.nodes.iter().find(|n| n.name.as_deref() == Some(text)).expect(text).bounds;
        at("R$ 39,90").y() - at("Café em grão").max_y()
    };
    assert!(c.says("Estoque baixo"), "the stock is low at first: {:?}", c.texts());
    assert!(gap(&mut c) > 24.0, "the warning, with a spacing on each side: {}", gap(&mut c));
    c.press("Repor o café");
    assert!(c.says("Café reposto") && !c.says("Estoque baixo"), "{:?}", c.texts());
    assert!((gap(&mut c) - 12.0).abs() < 0.5, "only the spacing of the column: {}", gap(&mut c));
    c.press("Vender o café");
    assert!(c.says("Café vendido") && c.says("Estoque baixo"), "the warning is back: {:?}", c.texts());
}

#[test]
fn the_splitter_moves_by_key_and_the_details_open() {
    let mut c = Center::memory("ana");
    c.press("Dividir e recolher");
    assert!(c.says("Explorador") && c.says("Terminal"), "both splits: {:?}", c.texts());
    let bar = |c: &mut Center| {
        c.settle();
        let tree = c.ui.access_tree();
        let bar = tree.nodes.iter().find(|n| n.role == Role::Slider).expect("the bar of the split");
        (bar.id, bar.numeric.map(|n| n.value))
    };
    let (id, before) = bar(&mut c);
    c.ui.perform_action(id, AccessAction::Focus);
    c.key(ravenrs_core::Key::ArrowRight);
    assert_ne!(bar(&mut c).1, before, "the arrow moves the bar");
    assert!(!c.says("frete grátis acima"), "closed at first");
    c.press("Mostrar os detalhes");
    assert!(c.says("frete grátis acima de R$ 200"), "Collapse::new opens: {:?}", c.texts());
    c.press("O que mudou");
    assert!(c.says("primeira página das divisões"), "Collapse::boxed opens: {:?}", c.texts());
}

#[test]
fn the_menus_run_the_rail_picks_and_the_status_bar_saves() {
    let mut c = Center::memory("ana");
    c.press("Barras da janela");
    c.activate("Arquivo");
    c.activate("Salvar");
    assert!(c.says("Menu: Salvar"), "an item of the menubar: {:?}", c.texts());
    assert!(c.says("Ferramenta: Selecionar"), "{:?}", c.texts());
    c.activate(janela::TOOLS[4]);
    assert!(c.says("Ferramenta: Régua"), "the rail picks a tool: {:?}", c.texts());
    // The letter of a place opens its tool, and Shift with it goes through the group.
    c.ui.handle_event(&Event::KeyDown { key: Key::Character("r".into()), modifiers: Modifiers::default() });
    c.settle();
    assert!(c.says("Ferramenta: Retângulo"), "{:?}", c.texts());
    c.ui.handle_event(&Event::KeyDown {
        key: Key::Character("R".into()),
        modifiers: Modifiers { shift: true, ..Modifiers::default() },
    });
    c.settle();
    assert!(c.says("Ferramenta: Elipse"), "Shift+R goes to the next of the group: {:?}", c.texts());
    assert!(c.says("Tudo salvo"), "{:?}", c.texts());
    c.press("Marcar como alterado");
    assert!(c.says("Há mudanças não salvas") && c.says("Arquivo alterado"), "{:?}", c.texts());
    c.press("Salvar agora");
    assert!(c.says("Tudo salvo") && c.says("Arquivo salvo"));
}
