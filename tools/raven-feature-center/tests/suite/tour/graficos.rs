//! The steps of the family `ravenrs-widgets-charts`: the pages Gráficos, Diagrama de Sankey,
//! Código de barras and Painéis do fluxo.

use super::*;

#[test]
fn the_charts_show_every_kind_and_the_card_follows_its_tabs_and_its_period() {
    use raven_feature_center::widgets::graficos::tipos::{CURVES, STACKS, USES};
    let mut c = Center::memory("ana");
    c.press("Gráficos");
    // Each kind of chart is named by its title, and a screen reader hears its values.
    for (tab, title) in USES.iter().zip([
        "Vendas por mês",
        "Receita acumulada",
        "Vendas por canal",
        "Avaliação da equipe",
        "Cotação da semana",
        "Loja central",
    ]) {
        c.activate(tab);
        assert!(c.says(title), "{tab}: {:?}", c.texts());
    }
    c.activate(USES[0]);
    assert!(c.says("Produtos mais vendidos") && c.says("Estoque por depósito"));
    assert!(c.says("Pão de queijo"), "the categories are read: {:?}", c.texts());
    for stack in STACKS {
        c.activate(stack);
        assert!(c.says("Vendas por mês"), "{stack} keeps the chart");
    }
    c.press("Destacar o próximo mês");
    // A period swaps the areas' data, and the line under the switch says which.
    c.activate(USES[1]);
    for curve in CURVES {
        c.activate(curve);
        assert!(c.says("Visitas"), "{curve}");
    }
    assert!(c.says("Período: 1º semestre"));
    c.press("Trocar o semestre");
    assert!(c.says("Período: 2º semestre"), "{:?}", c.texts());
    c.activate(USES[3]);
    assert!(c.says("Metas do trimestre") && c.says("Só os contornos"));
    c.activate(USES[4]);
    assert!(c.says("Entrega por distância"));
    // The card: its tabs choose what it shows, and its action changes the period.
    c.activate(USES[5]);
    assert!(c.says("O cartão mostra: Receita"));
    assert!(c.says("Subiu 12% no mês") && c.says("Valores em milhares de reais"), "trend and note");
    c.activate("Pedidos: 1.240");
    assert!(c.says("O cartão mostra: Pedidos"), "{:?}", c.texts());
    c.press("Trocar período");
    assert!(c.says("Período: 1º semestre"), "back from the second half: {:?}", c.texts());
    assert!(c.says("Visitas da semana, subindo"), "a sparkline's alt");
}

#[test]
fn the_sankey_follows_the_money_in_each_column_and_month() {
    use raven_feature_center::widgets::graficos::sankey::{ALIGNS, MONTHS};
    let mut c = Center::memory("ana");
    c.press("Diagrama de Sankey");
    assert!(c.says("Para onde foi o dinheiro em Outubro"), "{:?}", c.texts());
    assert!(c.says("R$ 2400"), "the flows are read in its format: {:?}", c.texts());
    for align in ALIGNS {
        c.activate(align);
        assert!(c.says(&format!("Colunas: {align}")));
    }
    c.activate(MONTHS[1]);
    assert!(c.says("Para onde foi o dinheiro em Novembro"));
    assert!(c.says("R$ 1600"), "November saved more: {:?}", c.texts());
    c.activate("Fitas em degradê");
    assert!(c.says("Energia: da usina às casas e às fábricas"), "the quiet one is named by its alt");
}

#[test]
fn the_barcodes_show_every_format_and_the_qr_code_holds_what_is_typed() {
    use raven_feature_center::widgets::graficos::barras::FORMATS;
    let mut c = Center::memory("ana");
    c.press("Código de barras");
    for (name, _, _) in FORMATS {
        assert!(c.says(name), "{name}: {:?}", c.texts());
    }
    assert!(c.says("QR Code do Pix da loja"), "the alt replaces the data");
    c.activate("Texto sob as barras");
    c.activate("Maiores");
    assert!(c.says("EAN-13"));
    c.type_into("Endereço do QR Code", "/loja");
    let held = c.texts().into_iter().find(|t| t.starts_with("O QR Code guarda:")).expect("the line");
    assert!(held.contains("/loja") && held.contains("ravenrs.dev"), "{held}");
}

#[test]
fn the_flow_panels_drop_a_model_pick_a_layer_change_it_and_hide_it() {
    let mut c = Center::memory("ana");
    c.press("Painéis do fluxo");
    assert!(c.says("Peças do pedido"), "{:?}", c.texts());
    assert!(c.says("Nós no diagrama: 3"));
    assert!(c.says("Selecione um nó ou uma ligação"), "nothing picked: {:?}", c.texts());
    // A group of models opens, and a model, with Enter, lands in the middle of the canvas.
    assert!(!c.has_name("Embalagem"), "only the first group starts open");
    c.activate("Atalhos");
    let tile =
        c.ui.access_tree()
            .nodes
            .iter()
            .find(|n| n.role == Role::Button && n.name.as_deref() == Some("Embalagem"))
            .map(|n| n.id)
            .unwrap_or_else(|| panic!("the model Embalagem: {:?}", c.texts()));
    c.ui.perform_action(tile, AccessAction::Focus);
    c.key(ravenrs_core::Key::Enter);
    assert!(c.says("Nós no diagrama: 4"), "{:?}", c.texts());
    // The layers hide a node and show it again.
    c.press("Ocultar Conferir estoque");
    assert!(c.says("Ocultos: 1"), "{:?}", c.texts());
    c.press("Mostrar Conferir estoque");
    assert!(c.says("Ocultos: 0"));
    c.press("Trazer Entregar para frente");
    // The node that arrived is the one selected, and the inspector changes its title.
    assert!(c.says("Selecionados: 1"), "{:?}", c.texts());
    assert!(!c.says("Selecione um nó ou uma ligação"), "a node picked");
    c.type_into("Título", " hoje");
    c.key(ravenrs_core::Key::Enter);
    assert!(c.says("Propriedades:"), "the inspector asks on_change: {:?}", c.texts());
    assert!(c.has_name("Ocultar Embalar hoje"), "the layers follow the new title: {:?}", c.texts());
    // Picked in the layers, which list it after the canvas, another node shows there.
    let row =
        c.ui.access_tree()
            .nodes
            .iter()
            .rev()
            .find(|n| n.name.as_deref() == Some("Pedido chegou"))
            .map(|n| n.id);
    c.ui.perform_action(row.expect("the layer"), AccessAction::Click);
    c.settle();
    let title =
        c.ui.access_tree()
            .nodes
            .iter()
            .find(|n| n.role == Role::TextInput && n.name.as_deref() == Some("Título"))
            .and_then(|n| n.value.clone());
    assert_eq!(title.as_deref(), Some("Pedido chegou"), "the inspector shows the node picked");
    c.activate("Painéis só de leitura");
    assert!(c.says("Edição travada: só leitura"), "{:?}", c.texts());
    c.activate("Painéis só de leitura");
    c.activate("Busca nas peças");
    assert!(c.says("Peças do pedido"));
}

#[test]
fn the_track_goes_stretch_by_stretch_and_says_what_closes_and_what_is_raised() {
    let mut c = Center::memory("ana");
    c.press("Pista");
    assert!(c.has_name("Versão 2.0") && c.has_name("Câmera no carro") && c.has_name("Rota de entrega"));
    assert!(c.says("Etapa: Construir"), "{:?}", c.texts());
    assert!(c.says("Construir: 6 h"), "the stretch now, for screen readers: {:?}", c.texts());
    c.press("Avançar uma etapa");
    assert!(c.says("Etapa concluída: Construir"), "on_sector_closed: {:?}", c.texts());
    assert!(c.says("Etapa: Testar"));

    // The arrows walk the stretches and Enter picks the one they are on.
    let tree = c.ui.access_tree();
    let track = tree.nodes.iter().find(|n| n.name.as_deref() == Some("Versão 2.0")).expect("the track");
    let (id, middle) = (track.id, track.bounds.center());
    c.ui.perform_action(id, AccessAction::Focus);
    c.key(ravenrs_core::Key::End);
    c.key(ravenrs_core::Key::Enter);
    assert!(c.says("Trecho escolhido: Publicar"), "on_segment_click: {:?}", c.texts());
    for x in 0..40 {
        let at = Point::new(middle.x - 300.0 + x as f32 * 15.0, middle.y);
        c.ui.handle_event(&Event::PointerMove { position: at });
        c.settle();
        if !c.says("sob o ponteiro: nenhum trecho") {
            break;
        }
    }
    assert!(!c.says("sob o ponteiro: nenhum trecho"), "on_segment_hover: {:?}", c.texts());

    c.activate("Amarela");
    assert!(c.says("Bandeira: Amarela"), "on_flag: {:?}", c.texts());
    c.activate("Chuva");
    for option in [
        "Em perspectiva",
        "Parar no box",
        "Carro de segurança",
        "Zonas de DRS",
        "Zebras, linhas e área de escape",
        "Animada",
    ] {
        c.activate(option);
        assert!(c.has_name("Versão 2.0"), "{option}");
    }
    for _ in 0..3 {
        c.press("Avançar uma etapa");
    }
    assert!(c.says("Etapa: volta completa"), "{:?}", c.texts());
    assert!(c.says("Bandeira: Quadriculada"), "celebrate raises the checkered flag: {:?}", c.texts());
    c.press("Voltar à largada");
    assert!(c.says("Etapa: Planejar"), "{:?}", c.texts());
    // The route reads where it is from the clock.
    assert!(c.says("Centro"), "20 minutes in, it is downtown: {:?}", c.texts());
}

/// How many round points the screen draws.
fn points_drawn(c: &mut Center) -> usize {
    c.settle();
    c.ui.scene().primitives().len()
}

#[test]
fn the_points_take_each_shape_color_and_solid_and_the_snow_stays_silent() {
    let mut c = Center::memory("ana");
    c.press("Partículas");
    assert!(c.has_name("Pontos de luz: Nome"), "label: {:?}", c.texts());
    assert!(c.says("1500 pontos · cores: Degradê · ponteiro: Viva"), "{:?}", c.texts());
    let before = points_drawn(&mut c);
    c.activate("Mais pontos");
    assert!(c.says("4000 pontos"));
    assert!(points_drawn(&mut c) != before, "count changes what is drawn");
    for shape in ["Círculo", "Grade", "Onda", "Nuvem"] {
        c.activate(shape);
        assert!(c.has_name(&format!("Pontos de luz: {shape}")), "{:?}", c.texts());
    }
    c.activate("Várias");
    c.activate("Água");
    assert!(c.says("cores: Várias · ponteiro: Água"), "{:?}", c.texts());
    c.activate("Halo");
    c.activate("Espalhar");
    assert!(c.has_name("Do círculo à grade") && c.has_name("Circuito de pontos"));
    assert!(c.has_name("Sólido: Esfera"));
    c.activate("Terreno");
    assert!(c.has_name("Sólido: Terreno"), "{:?}", c.texts());
    c.activate("Hipercubo");
    assert!(c.has_name("Sólido: Hipercubo"));
    let images = c.ui.access_tree().nodes.iter().filter(|n| n.role == Role::Image).count();
    assert_eq!(images, 4, "the snow has no name, and no screen reader hears it");
}
