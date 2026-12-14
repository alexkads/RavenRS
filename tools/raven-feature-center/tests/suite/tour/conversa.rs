//! The steps of the family `ravenrs-widgets-chat`: the pages Anexos e áudios, Código que executa and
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

#[test]
fn the_files_come_out_the_late_audio_plays_and_the_bar_acts_on_a_selection() {
    use raven_feature_center::widgets::conversa::anexos::{ORDERS, TRANSCRIPT};
    let mut c = Center::memory("ana");
    c.press("Anexos e áudios");
    // A file taken out, and the photo sent as a document.
    c.press("Tirar nota-fiscal.pdf");
    assert!(c.says("Tirou nota-fiscal.pdf"), "{:?}", c.texts());
    c.activate("Enviar como foto");
    c.activate("documento");
    assert!(c.says("A foto vai como: documento"), "{:?}", c.texts());
    // A recording asked for when played, and a transcript asked for and delivered.
    c.press("Tocar o áudio");
    assert!(c.says("Pediu o áudio"), "{:?}", c.texts());
    c.press("Transcrever");
    assert!(c.says("Pediu a transcrição"));
    assert!(c.says("Transcrevendo…"), "the button holds: {:?}", c.texts());
    c.press("Entregar a transcrição");
    assert!(c.says(TRANSCRIPT), "{:?}", c.texts());
    // The bar counts what is picked and leaves the selection.
    assert!(c.says("Marque pedidos para agir sobre eles"));
    c.activate(ORDERS[0]);
    c.activate(ORDERS[2]);
    assert!(c.says("2 selecionados"), "{:?}", c.texts());
    c.press("Arquivar");
    assert!(c.says("Arquivou 2 pedidos"), "{:?}", c.texts());
    c.press("Sair da seleção");
    assert!(c.says("Saiu da seleção") && c.says("Marque pedidos"), "{:?}", c.texts());
}

#[test]
fn the_playground_runs_its_examples_and_lists_a_problem() {
    use raven_feature_center::widgets::conversa::playground::EXAMPLES;
    let mut c = Center::memory("ana");
    c.press("Código que executa");
    // The playground runs its first example, then the one with a problem.
    assert!(c.says("Exemplo escolhido: Saudação"));
    c.press("Executar");
    assert!(c.says("Olá, Raven"), "{:?}", c.texts());
    c.press("Contar as linhas");
    assert!(c.says("O roteiro tem 2 linhas"), "{:?}", c.texts());
    c.activate("Exemplo");
    c.activate(EXAMPLES[1].0);
    assert!(c.says("Exemplo escolhido: Com erro"), "{:?}", c.texts());
    c.press("Executar");
    assert!(c.says("Comando desconhecido"), "the problem is listed: {:?}", c.texts());
}
