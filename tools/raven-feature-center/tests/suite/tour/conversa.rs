//! The steps of the family `ravenrs-widgets-chat`: the pages Conversa, Editor e playground and
//! Texto rico.

use super::*;

#[test]
fn the_rich_text_opens_its_links_and_the_panel_opens_and_reduces() {
    use raven_feature_center::widgets::conversa::texto::PANEL;
    let mut c = Center::memory("ana");
    c.press("Texto rico");
    assert!(c.says("Pedido 102 pronto."), "{:?}", c.texts());
    assert!(c.says("Prévia: Pedido 102 pronto."), "plain_text: {:?}", c.texts());
    c.activate("https://ravenrs.dev/pedidos/102");
    assert!(c.says("Abriu https://ravenrs.dev/pedidos/102"), "{:?}", c.texts());
    assert!(c.says("*não*"), "links_only keeps the marks");
    // The panel opens from its sphere, reduces to its summary and closes from inside.
    assert!(c.says("Painel: fechado"));
    c.activate(PANEL);
    assert!(c.says("Painel: aberto"), "{:?}", c.texts());
    assert!(c.says("Posso ajudar"), "{:?}", c.texts());
    c.press("Minimizar");
    assert!(c.says("minimizado") && c.says("2 mensagens novas"), "{:?}", c.texts());
    c.press("Restaurar");
    c.press("Fechar o assistente");
    assert!(c.says("Painel: fechado"));
    // Loose, it has no sphere: the app opens it.
    c.activate("Painel solto");
    c.press("Abrir o assistente");
    assert!(c.says("Painel: aberto") && c.says("Posso ajudar"), "{:?}", c.texts());
}
