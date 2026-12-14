//! The steps of the pages in src/widgets/basicos/controles/.

use super::*;
use raven_feature_center::widgets::basicos::controles::ligacoes;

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
