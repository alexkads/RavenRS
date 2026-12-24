//! Every demonstration of the center reaches screen readers and the keyboard, as the one who signs
//! in sees it, with nothing written for them.
#![allow(clippy::expect_used)]

use ravenrs_app::ObjectSpace;
use ravenrs_app_a11y::Audit;
use ravenrs_core::{AccessAction, Event, Key, Modifiers, Role, Size};
use ravenrs_style::Theme;
use ravenrs_widgets::Ui;

use raven_feature_center::seed::PASSWORD;
use raven_feature_center::{memory_database, watched};

fn settle(ui: &mut Ui) {
    for _ in 0..4 {
        ui.update();
    }
}

fn type_into(ui: &mut Ui, field: &str, text: &str) {
    settle(ui);
    let tree = ui.access_tree();
    let id = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::TextInput && n.name.as_deref().is_some_and(|t| t.starts_with(field)))
        .expect("the field")
        .id;
    ui.perform_action(id, AccessAction::Focus);
    for character in text.chars() {
        ui.handle_event(&Event::KeyDown {
            key: Key::Character(character.to_string()),
            modifiers: Modifiers::default(),
        });
    }
    settle(ui);
}

/// The center with nobody signed in yet.
fn opened() -> Ui {
    let database = memory_database().expect("the database");
    let app = watched(move || Box::new(database.space()) as Box<dyn ObjectSpace>, |_| {});
    let mut ui = Ui::new(app.build().expect("it puts together"), Theme::raven_dark());
    ui.set_viewport(Size::new(1600.0, 1200.0), 1.0);
    settle(&mut ui);
    ui
}

/// The center as `ana` sees it once she signs in.
fn signed_in() -> Ui {
    let mut ui = opened();
    type_into(&mut ui, "Nome", "ana");
    type_into(&mut ui, "Senha", PASSWORD);
    let tree = ui.access_tree();
    let enter = tree.find(Role::Button, "Entrar").expect("the button");
    ui.perform_action(enter.id, AccessAction::Click);
    settle(&mut ui);
    ui
}

/// What every screen is audited for: the themes the center offers, and the form behind `Novo`.
fn audit() -> Audit {
    Audit::new()
        .theme(Theme::raven_light())
        .theme(Theme::raven_glass())
        .theme(Theme::raven_darkroom())
        .open("Novo")
        .skip("Sair")
        // Items of the navigation that open no screen: the search and what folds it.
        .skip("Procurar comando")
        .skip("Recolher menu")
}

#[test]
fn the_sign_in_passes_the_audit() {
    audit().screen(&mut opened(), "entrar").assert_clean();
}

#[test]
fn the_start_screen_and_the_themes_pass_the_audit() {
    audit().screen(&mut signed_in(), "start").assert_clean();
}

/// One test per demonstration, so they run in parallel: walked one after another in a single test,
/// they took 30 s, and the quick check waited for that test alone (#347).
macro_rules! demonstrations {
    ($($test:ident => $name:literal,)*) => {
        /// Every demonstration that has a test of its own, as the navigation calls it.
        const DEMONSTRATIONS: &[&str] = &[$($name),*];

        $(
            #[test]
            fn $test() {
                audit().item(&mut signed_in(), $name).assert_clean();
            }
        )*
    };
}

demonstrations! {
    botoes => "Botões",
    chaves => "Chaves",
    texto => "Texto",
    novidades_da_versao => "Novidades da versão",
    servico_do_sistema => "Serviço do sistema",
    conversa => "Conversa",
    codigo_fonte => "Código-fonte",
    diagrama_de_fluxo => "Diagrama de fluxo",
    biblioteca_de_fluxos => "Biblioteca de fluxos",
    cabos => "Cabos",
    painel_de_tomadas => "Painel de tomadas",
    zoom_e_panoramica => "Zoom e panorâmica",
    doca => "Doca",
    faixa_de_opcoes => "Faixa de opções",
    formulario_de_parametros => "Formulário de parâmetros",
    editor_de_expressoes => "Editor de expressões",
    cronologia => "Cronologia",
    tira_de_filme => "Tira de filme",
    grade_de_miniaturas => "Grade de miniaturas",
    previa_de_video => "Prévia de vídeo",
    inspetor_de_dados => "Inspetor de dados",
    log_de_build => "Log de build",
    regras => "Regras",
    avisos_e_informacoes => "Avisos e informações",
    ao_sair_do_campo => "Ao sair do campo",
    regras_de_aparencia => "Regras de aparência",
    textos_por_chave => "Textos por chave",
    tipos_de_action => "Tipos de Action",
    todos_os_tipos => "Todos os tipos",
    campos_personalizados => "Campos personalizados",
    uma_lista_cinco_visoes => "Uma lista, cinco visões",
    painel_em_codigo => "Painel em código",
    variantes_e_filtros => "Variantes e filtros",
    edicao_na_lista => "Edição na lista",
    muitas_linhas => "Muitas linhas",
    colecoes_e_vinculos => "Coleções e vínculos",
    maquina_de_estados => "Máquina de estados",
    lembretes => "Lembretes",
    documentos_por_papel => "Documentos por papel",
    completa => "Completa",
    leve => "Leve",
    so_criacao => "Só criação",
    campos_de_fora => "Campos de fora",
    colecoes => "Coleções",
    dados_da_loja => "Dados da loja",
    caixa_de_exemplo => "Caixa de exemplo",
    api_web => "API web",
    registro => "Registro",
    versao_do_registro => "Versão do registro",
    selo_e_linha_de_apoio => "Selo e linha de apoio",
    fechamento => "Fechamento de período",
    acesso_temporario => "Acesso temporário",
    mover_para_outro_banco => "Mover para outro banco",
    entrada_segura => "Entrada segura",
    semestres_aprovados => "Semestres aprovados",
    aulas_do_semestre => "Aulas do semestre",
    aulas_encerradas => "Aulas encerradas",
    correcoes_de_aula => "Correções de aula",
    resumo_de_vencimentos => "Resumo de vencimentos",
    menu_com_secoes => "Menu com seções",
    contas_a_pagar_e_receber => "Contas a pagar e receber",
    painel_com_niveis => "Painel com níveis",
    api_service => "Serviço da API",
    leitores_de_tela_e_teclado => "Leitores de tela e teclado",
    pessoas => "Pessoas",
    eventos => "Eventos",
    paises => "Países",
    enderecos => "Endereços",
    relatorios => "Relatórios",
    paineis => "Painéis",
    usuarios => "Usuários",
    papeis => "Papéis",
    trilha_de_auditoria => "Trilha de auditoria",
    acessos_temporarios => "Acessos temporários",
    modelo_da_aplicacao => "Modelo da aplicação",
    editor_de_tokens => "Editor de tokens",
    simulacao_de_parcelas => "Simulação de parcelas",
    trocar_senha => "Trocar senha",
    barra_de_titulo => "Barra de título",
    indicadores => "Indicadores",
    progresso => "Progresso",
    codigo_de_verificacao => "Código de verificação",
    datas_e_horas => "Datas e horas",
    dicas => "Dicas",
    mascaras => "Máscaras",
    escolhas => "Escolhas",
    caixas_de_selecao => "Caixas de seleção",
    avatares => "Avatar",
    cartoes => "Cartões",
    telas_e_janelas => "Telas e janelas",
    tela_de_desenho => "Tela de desenho",
    listas_de_escolha => "Listas de escolha",
    menus => "Menus",
    paleta_de_comandos => "Paleta de comandos",
    paineis_divididos => "Painéis divididos",
    lista => "Lista",
    cupom => "Cupom",
    abas => "Abas",
    agenda_por_recurso => "Agenda por recurso",
    ano => "Ano",
    calendario_de_eventos => "Calendário de eventos",
    linha_do_tempo => "Linha do tempo",
    animacao => "Animação",
    arquivos_e_imagens => "Arquivos e imagens",
    barras_de_ferramentas => "Barras de ferramentas",
    busca_e_etiquetas => "Busca e etiquetas",
    construtor_de_filtros => "Construtor de filtros",
    cor_e_tons => "Cor e tons",
    cores_e_temas => "Cores e temas",
    codigo_de_barras => "Código de barras",
    destaques => "Destaques",
    diagrama_de_sankey => "Diagrama de Sankey",
    etapas_e_medidores => "Etapas e medidores",
    grade_de_dados => "Grade de dados",
    graficos => "Gráficos",
    ligacoes_e_posicao => "Ligações e posição",
    listas_longas => "Listas longas",
    notas_da_versao => "Notas da versão",
    passo_a_passo_e_confirmacao => "Passo a passo e confirmação",
    recortar_e_girar => "Recortar e girar",
    rolagem => "Rolagem",
    selecao_e_medida => "Seleção e medida",
    temas_e_aparencia => "Temas e aparência",
    texto_rico => "Texto rico",
    arvores_e_arquivos => "Árvores e arquivos",
    catalogo_de_textos => "Catálogo de textos",
    vendas_por_mes => "Vendas por mês",
    vendas_da_loja => "Vendas da loja",
    solicitacoes => "Solicitações",
    banco_em_memoria => "Banco em memória",
    copias_de_seguranca => "Cópias de segurança",
    mapeamento_sql => "Mapeamento SQL",
    postgres_e_postgrest => "Postgres e PostgREST",
    integracoes => "Integrações",
    pdv_de_exemplo => "PDV de exemplo",
    auditoria_de_acessibilidade => "Auditoria de acessibilidade",
    organizacoes => "Organizações",
    tarefas => "Tarefas",
    anotacoes => "Anotações",
    arquivos => "Arquivos",
    modulos_e_manifestos => "Módulos e manifestos",
    onde_cada_campo_aparece => "Onde cada campo aparece",
    o_modelo_por_dentro => "O modelo por dentro",
    entrada_pela_empresa => "Entrada pela empresa",
    aplicacao_em_codigo => "Aplicação em código",
    janela_montada_a_mao => "Janela montada à mão",
    pecas_de_uma_tela => "Peças de uma tela",
    velocimetro_e_luzes => "Velocímetro e luzes",
    pista => "Pista",
    particulas => "Partículas",
    avisos => "Avisos",
    camadas_por_cima => "Camadas por cima",
    menu_de_contexto => "Menu de contexto",
    numeros_ao_vivo => "Números ao vivo",
    espera_e_abertura => "Espera e abertura",
    icones_e_grupos => "Ícones e grupos",
    campos_de_texto => "Campos de texto",
    favoritos => "Favoritos",
    lista_com_busca => "Lista com busca",
    numeros_e_paginas => "Números e páginas",
    grade_e_camadas => "Grade e camadas",
    secoes_e_cabecalhos => "Seções e cabeçalhos",
    dividir_e_recolher => "Dividir e recolher",
    barras_da_janela => "Barras da janela",
    icones_e_fotos => "Ícones e fotos",
    campos_de_formulario => "Campos de formulário",
    menu_lateral_e_caminho => "Menu lateral e caminho",
    tabelas_e_cartoes => "Tabelas e cartões",
    repeticao => "Repetição",
    anexos_e_audios => "Anexos e áudios",
    codigo_que_executa => "Código que executa",
    documentos_abertos => "Documentos abertos",
    paineis_do_fluxo => "Painéis do fluxo",
    ver_imagens => "Ver imagens",
}

#[test]
fn every_demonstration_has_its_audit_test() {
    let items = audit().items(&mut signed_in());
    let missing: Vec<&String> =
        items.iter().filter(|item| !DEMONSTRATIONS.contains(&item.as_str())).collect();
    assert!(
        missing.is_empty(),
        "no audit test for {missing:?}: add each one to demonstrations! in this file"
    );
    let gone: Vec<&&str> =
        DEMONSTRATIONS.iter().filter(|name| !items.iter().any(|item| item == *name)).collect();
    assert!(gone.is_empty(), "the navigation no longer has {gone:?}: take them out of demonstrations!");
}

/// Every demonstration is also a step of tests/suite/tour.rs or of its folder, which proves it works and not only that it
/// reads well: a new one comes with its step (skill ravenrs-feature-center).
#[test]
fn every_demonstration_has_a_step_in_the_tour() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/suite/tour");
    let mut tour = include_str!("tour.rs").to_owned();
    for part in std::fs::read_dir(folder).expect("the steps of the families") {
        tour += &std::fs::read_to_string(part.expect("a file").path()).expect("its text");
    }
    let visited = |name: &str| tour.contains(&format!("\"{name}\""));
    let missing: Vec<&&str> = DEMONSTRATIONS.iter().filter(|name| !visited(name)).collect();
    assert!(missing.is_empty(), "no step in tests/suite/tour.rs for {missing:?}: visit each one there");
}
