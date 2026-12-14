//! The steps of the pages in src/widgets/kit/navegacao/.

use super::*;
use raven_feature_center::widgets::kit::navegacao::{destaques, etapas, novidades};
use ravenrs_core::Key;

/// Gives the focus to what is called `name`, as Tab would.
fn focus(c: &mut Center, name: &str) {
    c.settle();
    let tree = c.ui.access_tree();
    let found = tree.nodes.iter().find(|n| n.name.as_deref() == Some(name));
    let id = found.unwrap_or_else(|| panic!("nothing called {name}: {:?}", c.texts())).id;
    c.ui.perform_action(id, AccessAction::Focus);
    c.settle();
}

#[test]
fn the_toolbars_run_commands_move_the_zoom_bar_and_show_the_keys() {
    let mut c = Center::memory("ana");
    c.press("Barras de ferramentas");
    assert!(c.has_name("Ações do pedido"), "label of the toolbar: {:?}", c.texts());
    c.press("Novo");
    assert!(c.says("Novo pedido: agora são 4") && c.says("4 abertos"), "action and view: {:?}", c.texts());
    c.press("Copiar o pedido");
    assert!(c.says("Pedido copiado"), "accessible_name of an icon_only action: {:?}", c.texts());
    c.press("Exportar");
    assert!(c.says("Lista exportada"), "aligned_end bar: {:?}", c.texts());

    c.press("Aumentar");
    c.press("Aumentar");
    assert!(c.says("Vitrine da loja · 150 %"), "the floating bar over the photo: {:?}", c.texts());
    c.press("Ajustar");
    assert!(c.says("Vitrine da loja · 100 %"), "{:?}", c.texts());
    focus(&mut c, "Mover: Zoom");
    c.key(Key::ArrowLeft);
    assert!(c.says("Barra de zoom solta em"), "movable from the keyboard: {:?}", c.texts());

    c.press("Salvar");
    assert!(c.says("Salvo"), "main command of the split button: {:?}", c.texts());
    c.press("Salvar: Mais");
    c.activate("Salvar como modelo");
    assert!(c.says("Salvo como modelo"), "an alternative of the menu: {:?}", c.texts());

    c.key(Key::Function(4));
    assert!(c.says("F4: desconto"), "a key of the KeyBar: {:?}", c.texts());
    c.activate("Pedido em processamento");
    c.key(Key::Function(8));
    assert!(c.says("F4: desconto"), "a disabled key does nothing: {:?}", c.texts());
    c.press("Excluir");
    assert!(!c.says("Pedido excluído"), "a disabled action does nothing: {:?}", c.texts());

    assert!(c.says("Pedido 3 de 4") && c.says("trocar"), "the hint bar: {:?}", c.texts());
    c.press("Ver atalhos");
    assert!(
        c.says("Atalhos do pedido") && c.says("Nova venda") && c.says("Caixa"),
        "the sheet: {:?}",
        c.texts()
    );
    c.key(Key::Escape);
    assert!(!c.says("Atalhos do pedido"), "Escape closes the sheet: {:?}", c.texts());
}

#[test]
fn the_steps_go_back_and_forth_go_wrong_and_the_copy_advances() {
    let mut c = Center::memory("ana");
    c.press("Etapas e medidores");
    assert!(c.has_name("Etapa 3 de 4"), "where the steps stand: {:?}", c.texts());
    c.press(etapas::STEPS[0]);
    assert!(c.says("Etapa atual: Cliente") && c.has_name("Etapa 1 de 4"), "on_select: {:?}", c.texts());
    c.activate("Faltam fotos");
    assert!(c.says("Faltam duas fotos"), "a step with an error and a note: {:?}", c.texts());
    assert!(c.says("Com erro") && c.says("Próxima"), "the marks of every state: {:?}", c.texts());

    assert!(c.says("33%"), "the meters start a third done: {:?}", c.texts());
    c.press("Avançar a cópia");
    assert!(c.says("Cópia local: 60 de 120") && c.says("50%"), "meter and bar: {:?}", c.texts());
}

#[test]
fn the_highlights_change_tone_fill_the_empty_day_and_read_the_badges() {
    let mut c = Center::memory("ana");
    c.press("Destaques");
    assert!(c.says("Pode retirar o cartão") && c.says("Semana do café"), "the banners: {:?}", c.texts());
    c.activate(destaques::TONES[3]);
    assert!(c.says("Pagamento aprovado"), "another tone: {:?}", c.texts());
    assert!(c.has_name("Atenção") && c.has_name("Favorito"), "labelled tiles: {:?}", c.texts());

    c.press("Importar");
    assert!(c.says("Nada para importar"), "a second action of the empty state: {:?}", c.texts());
    c.press("Criar pedido");
    assert!(
        c.says("1 pedido hoje") && !c.says("Nenhum pedido hoje"),
        "the empty state goes: {:?}",
        c.texts()
    );
    c.press("Nova venda");
    assert!(c.says("Nenhum pedido hoje") && c.says("Caixa pronto"), "the banner's action: {:?}", c.texts());

    c.activate("Procurando");
    assert!(c.says("Procurando atualizações"), "the shimmer stops, the text stays: {:?}", c.texts());
    assert!(c.has_name("Não salvo") && c.has_name("Sincronizando"), "labelled dots: {:?}", c.texts());

    assert!(c.has_name("Disponível"), "the badge on the avatar: {:?}", c.texts());
    c.activate("Ana disponível");
    assert!(!c.has_name("Disponível"), "visible(false) hides the badge: {:?}", c.texts());
    c.press("Avisos da loja");
    assert!(c.says("Avisos lidos") && c.says("Avisos não lidos: 0"), "{:?}", c.texts());
}

#[test]
fn the_release_notes_walk_the_versions_and_the_days_have_their_words() {
    let mut c = Center::memory("ana");
    c.press("Notas da versão");
    assert!(c.says("Caixa mais rápido") && c.says("Por que atualizar"), "the newest note: {:?}", c.texts());
    c.press("Pedido #579");
    assert!(c.says("Abriu o pedido #579"), "a link of the note: {:?}", c.texts());
    c.press("Mais antiga");
    assert!(c.says("Versão aberta: Versão 2.3") && c.says("Tema escuro"), "{:?}", c.texts());
    c.press("Versão 2.2");
    assert!(c.says("Versão aberta: Versão 2.2"), "the list of versions: {:?}", c.texts());

    assert!(c.says(novidades::INSTALL), "the code block: {:?}", c.texts());
    c.press("Copiar");
    assert!(c.has_name("Copiado"), "the copy button says so: {:?}", c.texts());
    for day in ["Semana passada", "12/11/2026", "Ontem", "Hoje"] {
        assert!(c.has_name(day), "day separator {day}: {:?}", c.texts());
    }
}
