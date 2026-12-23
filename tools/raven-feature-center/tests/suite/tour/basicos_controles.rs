//! The steps of the pages in src/widgets/basicos/controles/.

use super::*;
use raven_feature_center::widgets::basicos::controles::{campos_texto, grupos_de_botoes, ligacoes, numeros};

#[test]
fn the_colors_pick_swap_and_switch_the_theme() {
    let mut c = Center::memory("ana");
    c.press("Cores e temas");
    assert!(c.says("Frente #111827 sobre fundo #FFFFFF"), "{:?}", c.texts());
    c.activate("Verde");
    assert!(c.says("Frente #16A34A sobre fundo #FFFFFF"), "the grid picks the front: {:?}", c.texts());
    c.activate("Floresta");
    assert!(c.says("Destaque: Floresta"), "a swatch: {:?}", c.texts());
    c.activate("Sem destaque");
    assert!(c.says("Destaque: nenhum"), "the none swatch: {:?}", c.texts());
    c.press("Trocar frente e fundo");
    assert!(c.says("Frente #FFFFFF sobre fundo #16A34A"), "the pair swaps: {:?}", c.texts());
    c.press("Cores padrão");
    assert!(c.says("Frente #111827 sobre fundo #FFFFFF"), "defaults: {:?}", c.texts());
    c.press("Frente");
    assert!(c.says("Escolher a cor da frente"), "on_foreground: {:?}", c.texts());
    c.press("Fundo");
    assert!(c.says("Escolher a cor do fundo"), "on_background: {:?}", c.texts());
    c.activate("Claro");
    assert!(c.says("Tema: Raven Light"), "the switcher: {:?}", c.texts());
    c.last_called("Vidro");
    assert!(c.says("Tema da loja: Vitrine da loja"), "the app's own themes: {:?}", c.texts());
}

#[test]
fn the_links_jump_and_the_nine_points_choose() {
    let mut c = Center::memory("ana");
    c.press("Ligações e posição");
    assert!(c.says("a partir do ponto no centro"), "{:?}", c.texts());
    c.activate("Documentação dos componentes");
    assert_eq!(c.ui.links().opened(), [ligacoes::DOCS], "a link leaves the app");
    c.activate("Ir para o resumo");
    assert!(c.ui.links().opened().len() == 1, "a link with # stays in the app");
    assert!(c.has_name("Arquivos"), "the turned name still reads the same");
    c.activate("Superior direito");
    assert!(c.says("a partir do ponto acima à direita"), "the nine points: {:?}", c.texts());
}

#[test]
fn the_icons_the_groups_and_the_chips_toggle() {
    let mut c = Center::memory("ana");
    c.press("Ícones e grupos");
    c.press("Fixar o painel");
    assert!(c.says("Painel fixado"), "an icon button that stays on: {:?}", c.texts());
    assert!(c.says("Procura no documento"), "description: {:?}", c.texts());
    c.press("Excluir a linha");
    assert!(c.says("Linha excluída"));
    c.press(grupos_de_botoes::PERIODS[2]);
    assert!(c.says("Período: Mês"), "the group keeps each button whole: {:?}", c.texts());
    c.activate("Abertas");
    assert!(c.says("Filtro abertas: não"), "a toggle button flips: {:?}", c.texts());
    c.activate("Ao centro");
    assert!(c.says("alinhado ao centro"), "single: {:?}", c.texts());
    c.activate("Itálico");
    c.activate("Sublinhado");
    assert!(c.says("2 marcas"), "multiple: {:?}", c.texts());
    assert!(c.says("⌘K"), "the key caps");
}

#[test]
fn the_hearts_and_the_stars_mark_what_is_a_favorite() {
    let mut c = Center::memory("ana");
    c.press("Favoritos");
    assert!(c.says("Favorito: não · estrela: sim"), "{:?}", c.texts());
    c.activate("Retrato quente");
    assert!(c.says("Favorito: sim"), "the heart: {:?}", c.texts());
    c.activate("Projeto principal");
    assert!(c.says("estrela: não"), "the star: {:?}", c.texts());
}

#[test]
fn the_combobox_filters_as_it_is_typed_and_picks_a_city() {
    let mut c = Center::memory("ana");
    c.press("Lista com busca");
    assert!(c.says("Cidade: não escolhida · vizinha: São Paulo"), "{:?}", c.texts());
    c.activate("Cidade");
    assert!(c.has_name("Recife"), "a click opens the whole list: {:?}", c.texts());
    for letter in ["C", "u", "r"] {
        c.key(ravenrs_core::Key::Character(letter.to_string()));
    }
    assert!(c.has_name("Curitiba") && !c.has_name("Recife"), "the list is filtered: {:?}", c.texts());
    c.key(ravenrs_core::Key::ArrowDown);
    c.key(ravenrs_core::Key::Enter);
    assert!(c.says("Cidade: Curitiba"), "Enter picks it: {:?}", c.texts());
}

#[test]
fn the_text_fields_submit_recall_and_validate() {
    let mut c = Center::memory("ana");
    c.press("Campos de texto");
    c.type_into("Procurar clientes", "Bia");
    c.key(ravenrs_core::Key::Enter);
    assert!(c.says("Procurou: Bia"), "on_submit: {:?}", c.texts());
    c.key(ravenrs_core::Key::Escape);
    assert!(c.says("Busca cancelada"), "on_cancel: {:?}", c.texts());
    c.type_into("Comando do console", "status");
    c.key(ravenrs_core::Key::Enter);
    assert!(c.says("Rodou: status"), "{:?}", c.texts());
    assert!(c.says("1 comandos enviados"), "recall keeps what was sent: {:?}", c.texts());
    c.key(ravenrs_core::Key::PageUp);
    assert!(c.says("Ajuda do console pedida"), "intercept_keys: {:?}", c.texts());
    c.type_into("Celular", "119876");
    assert!(!c.says("Termine de preencher este campo."), "not while it is typed: {:?}", c.texts());
    c.press("Criar conta");
    assert!(c.says("Recusado"), "an empty required field refuses: {:?}", c.texts());
    assert!(c.says("Termine de preencher este campo."), "FormField::complete: {:?}", c.texts());
    c.type_into("E-mail", "ana@");
    assert!(c.says("Escreva um e-mail como nome@exemplo.com"), "validate: {:?}", c.texts());
    c.type_into("E-mail", "raven.dev");
    c.press("Criar conta");
    assert!(c.says("Recusado: falta terminar o celular"), "FormField::problem: {:?}", c.texts());
    c.type_into("Celular", "54321");
    assert!(!c.says("Termine de preencher este campo."), "finished: {:?}", c.texts());
    c.type_into("Usuário", campos_texto::TAKEN);
    assert!(c.says("já está em uso"), "error_text: {:?}", c.texts());
    assert!(c.says("Vale 10% na primeira compra"), "note_text");
    assert!(c.says("O rótulo diz: Telefone"), "Label::text");
}

#[test]
fn the_numbers_step_zoom_and_turn_pages() {
    let mut c = Center::memory("ana");
    c.press("Números e páginas");
    assert!(c.says("2 lugares"));
    assert!(c.says("Zoom: 100%"), "{:?}", c.texts());
    assert!(c.says(&format!("página 1 de {}", numeros::PAGES_IN_LIST)));
    c.press("Aumentar");
    assert!(c.says("3 lugares"), "the stepper: {:?}", c.texts());
    c.press("Aproximar");
    assert!(!c.says("Zoom: 100%"), "the zoom buttons move the view: {:?}", c.texts());
    c.press("Encaixar");
    assert!(c.says("Zoom: cabe na tela"), "fit: {:?}", c.texts());
    // fit_buttons(false): the zoom of the thumbnails only steps, and inside its own range.
    let tree = c.ui.access_tree();
    let called = |name: &str| tree.nodes.iter().filter(|n| n.name.as_deref() == Some(name)).count();
    assert_eq!(["Aproximar", "Encaixar", "Tamanho real"].map(called), [3, 2, 2], "two of the three fit");
    for size in ["150%", "200%", "200%"] {
        c.last_called("Aproximar");
        assert!(c.says(&format!("Miniaturas: {size}")), "{:?}", c.texts());
    }
    c.last_called("Afastar");
    assert!(c.says("Miniaturas: 150%") && c.says("Zoom: cabe na tela"), "one alone: {:?}", c.texts());
    c.press("Página 3");
    assert!(c.says("página 3 de 12"), "a page number: {:?}", c.texts());
    c.press("Avançar");
    assert!(c.says("folha 5"), "the pagination with its own labels: {:?}", c.texts());
}

impl Center {
    /// Clicks the last of the things with this name, as the second of two switchers.
    fn last_called(&mut self, name: &str) {
        self.settle();
        let tree = self.ui.access_tree();
        let found =
            tree.nodes.iter().rev().find(|n| n.name.as_deref() == Some(name) && n.role != Role::Group);
        let id = found.unwrap_or_else(|| panic!("nothing called {name}: {:?}", self.texts())).id;
        self.ui.perform_action(id, AccessAction::Click);
        self.settle();
    }
}
