//! The steps of the pages in src/widgets/basicos/estrutura/.

use super::*;
use raven_feature_center::widgets::basicos::estrutura::rolagem;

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
