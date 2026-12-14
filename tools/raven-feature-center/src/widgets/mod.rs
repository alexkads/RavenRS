//! The components of the widget families, one page each, every public feature shown.
//!
//! [`PAGES`] is the one list: the center puts each page in its navigation as a dashboard, and the
//! mode `componentes` (#587) shows the same pages with no application framework around them.

pub mod agenda;
pub mod atualizacao;
pub mod basicos;
pub mod conversa;
pub mod doca;
pub mod grade;
pub mod graficos;
pub mod imagem;
pub mod kit;
pub mod listas;

use ravenrs::prelude::{AnyView, IconName};

/// A page of a component.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    /// Its name for the session and for `pagina`.
    pub id: &'static str,
    /// Its name in the navigation.
    pub caption: &'static str,
    /// The group of the navigation, one per family (skill ravenrs-feature-center).
    pub group: &'static str,
    /// Its icon.
    pub icon: IconName,
    /// What it shows.
    pub make: fn() -> AnyView,
}

/// Every page of a component, in the order of the navigation.
pub const PAGES: &[Page] = &[
    Page {
        id: basicos::barra_de_titulo::ID,
        caption: basicos::barra_de_titulo::PAGE,
        group: "Básicos",
        icon: IconName::PanelLeft,
        make: || Box::new(basicos::barra_de_titulo::TitleBarPage),
    },
    Page {
        id: basicos::botoes::ID,
        caption: basicos::botoes::PAGE,
        group: "Básicos",
        icon: IconName::MousePointer,
        make: || Box::new(basicos::botoes::ButtonsPage),
    },
    Page {
        id: basicos::avatares::ID,
        caption: basicos::avatares::PAGE,
        group: "Básicos",
        icon: IconName::Users,
        make: || Box::new(basicos::avatares::AvatarsPage),
    },
    Page {
        id: basicos::caixas::ID,
        caption: basicos::caixas::PAGE,
        group: "Básicos",
        icon: IconName::CircleCheck,
        make: || Box::new(basicos::caixas::CheckboxesPage),
    },
    Page {
        id: basicos::cartoes::ID,
        caption: basicos::cartoes::PAGE,
        group: "Básicos",
        icon: IconName::Layers,
        make: || Box::new(basicos::cartoes::CardsPage),
    },
    Page {
        id: basicos::chaves::ID,
        caption: basicos::chaves::PAGE,
        group: "Básicos",
        icon: IconName::Settings,
        make: || Box::new(basicos::chaves::TogglesPage),
    },
    Page {
        id: basicos::codigo::ID,
        caption: basicos::codigo::PAGE,
        group: "Básicos",
        icon: IconName::Key,
        make: || Box::new(basicos::codigo::InputOtpPage),
    },
    Page {
        id: basicos::datas::ID,
        caption: basicos::datas::PAGE,
        group: "Básicos",
        icon: IconName::Calendar,
        make: || Box::new(basicos::datas::DatesPage),
    },
    Page {
        id: basicos::mascaras::ID,
        caption: basicos::mascaras::PAGE,
        group: "Básicos",
        icon: IconName::Keyboard,
        make: || Box::new(basicos::mascaras::MasksPage),
    },
    Page {
        id: basicos::dicas::ID,
        caption: basicos::dicas::PAGE,
        group: "Básicos",
        icon: IconName::Info,
        make: || Box::new(basicos::dicas::TooltipsPage),
    },
    Page {
        id: basicos::escolhas::ID,
        caption: basicos::escolhas::PAGE,
        group: "Básicos",
        icon: IconName::SlidersHorizontal,
        make: || Box::new(basicos::escolhas::ChoicesPage),
    },
    Page {
        id: basicos::indicadores::ID,
        caption: basicos::indicadores::PAGE,
        group: "Básicos",
        icon: IconName::TrendingUp,
        make: || Box::new(basicos::indicadores::StatPage),
    },
    Page {
        id: basicos::listas_de_escolha::ID,
        caption: basicos::listas_de_escolha::PAGE,
        group: "Básicos",
        icon: IconName::ChevronsUpDown,
        make: || Box::new(basicos::listas_de_escolha::SelectsPage),
    },
    Page {
        id: basicos::menus::ID,
        caption: basicos::menus::PAGE,
        group: "Básicos",
        icon: IconName::Menu,
        make: || Box::new(basicos::menus::MenusPage),
    },
    Page {
        id: basicos::paleta::ID,
        caption: basicos::paleta::PAGE,
        group: "Básicos",
        icon: IconName::Command,
        make: || Box::new(basicos::paleta::PaletaPage),
    },
    Page {
        id: basicos::paineis::ID,
        caption: basicos::paineis::PAGE,
        group: "Básicos",
        icon: IconName::Columns3,
        make: || Box::new(basicos::paineis::SplitPanesPage),
    },
    Page {
        id: basicos::progresso::ID,
        caption: basicos::progresso::PAGE,
        group: "Básicos",
        icon: IconName::Activity,
        make: || Box::new(basicos::progresso::ProgressPage),
    },
    Page {
        id: basicos::tela_de_desenho::ID,
        caption: basicos::tela_de_desenho::PAGE,
        group: "Básicos",
        icon: IconName::Palette,
        make: || Box::new(basicos::tela_de_desenho::CanvasPage),
    },
    Page {
        id: basicos::texto::ID,
        caption: basicos::texto::PAGE,
        group: "Básicos",
        icon: IconName::FileText,
        make: || Box::new(basicos::texto::TextPage),
    },
    Page {
        id: kit::abas::ID,
        caption: kit::abas::PAGE,
        group: "Kit",
        icon: IconName::Layers,
        make: || Box::new(kit::abas::TabsPage),
    },
    Page {
        id: kit::cupom::ID,
        caption: kit::cupom::PAGE,
        group: "Kit",
        icon: IconName::Store,
        make: || Box::new(kit::cupom::ReceiptPage),
    },
    Page {
        id: kit::expressoes::ID,
        caption: kit::expressoes::PAGE,
        group: "Kit",
        icon: IconName::Sigma,
        make: || Box::new(kit::expressoes::ExpressionsPage),
    },
    Page {
        id: kit::lista::ID,
        caption: kit::lista::PAGE,
        group: "Kit",
        icon: IconName::List,
        make: || Box::new(kit::lista::ListPage),
    },
    Page {
        id: kit::parametros::ID,
        caption: kit::parametros::PAGE,
        group: "Kit",
        icon: IconName::FileText,
        make: || Box::new(kit::parametros::ParametersPage),
    },
    Page {
        id: listas::cronologia::ID,
        caption: listas::cronologia::PAGE,
        group: "Listas e árvores",
        icon: IconName::History,
        make: || Box::new(listas::cronologia::ChronologyPage),
    },
    Page {
        id: listas::tira_de_filme::ID,
        caption: listas::tira_de_filme::PAGE,
        group: "Listas e árvores",
        icon: IconName::Image,
        make: || Box::new(listas::tira_de_filme::FilmstripPage),
    },
    Page {
        id: listas::inspetor::ID,
        caption: listas::inspetor::PAGE,
        group: "Listas e árvores",
        icon: IconName::Search,
        make: || Box::new(listas::inspetor::InspectorPage),
    },
    Page {
        id: listas::log::ID,
        caption: listas::log::PAGE,
        group: "Listas e árvores",
        icon: IconName::FileText,
        make: || Box::new(listas::log::LogPage),
    },
    Page {
        id: agenda::ano::ID,
        caption: agenda::ano::PAGE,
        group: "Listas e árvores",
        icon: IconName::CalendarCheck,
        make: || Box::new(agenda::ano::YearViewPage),
    },
    Page {
        id: agenda::calendario::ID,
        caption: agenda::calendario::PAGE,
        group: "Listas e árvores",
        icon: IconName::Calendar,
        make: || Box::new(agenda::calendario::EventCalendarPage),
    },
    Page {
        id: agenda::linha_do_tempo::ID,
        caption: agenda::linha_do_tempo::PAGE,
        group: "Listas e árvores",
        icon: IconName::Clock,
        make: || Box::new(agenda::linha_do_tempo::TimelinePage),
    },
    Page {
        id: agenda::scheduler::ID,
        caption: agenda::scheduler::PAGE,
        group: "Listas e árvores",
        icon: IconName::Calendar,
        make: || Box::new(agenda::scheduler::SchedulerPage),
    },
    Page {
        id: imagem::previa_de_video::ID,
        caption: imagem::previa_de_video::PAGE,
        group: "Imagem e animação",
        icon: IconName::Video,
        make: || Box::new(imagem::previa_de_video::VideoPreviewPage),
    },
    Page {
        id: conversa::chat::ID,
        caption: conversa::chat::PAGE,
        group: "Conversa e código",
        icon: IconName::MessageCircle,
        make: || Box::new(conversa::chat::ChatPage),
    },
    Page {
        id: conversa::editor::ID,
        caption: conversa::editor::PAGE,
        group: "Conversa e código",
        icon: IconName::Code,
        make: || Box::new(conversa::editor::CodeEditorPage),
    },
    Page {
        id: graficos::fluxo::ID,
        caption: graficos::fluxo::PAGE,
        group: "Gráficos e fluxos",
        icon: IconName::GitBranch,
        make: || Box::new(graficos::fluxo::FlowPage),
    },
    Page {
        id: graficos::biblioteca::ID,
        caption: graficos::biblioteca::PAGE,
        group: "Gráficos e fluxos",
        icon: IconName::FolderOpen,
        make: || Box::new(graficos::biblioteca::FlowLibraryPage),
    },
    Page {
        id: graficos::cabos::ID,
        caption: graficos::cabos::PAGE,
        group: "Gráficos e fluxos",
        icon: IconName::Plug,
        make: || Box::new(graficos::cabos::CablesPage),
    },
    Page {
        id: graficos::painel::ID,
        caption: graficos::painel::PAGE,
        group: "Gráficos e fluxos",
        icon: IconName::Server,
        make: || Box::new(graficos::painel::PatchPanelPage),
    },
    Page {
        id: graficos::zoom::ID,
        caption: graficos::zoom::PAGE,
        group: "Gráficos e fluxos",
        icon: IconName::ZoomIn,
        make: || Box::new(graficos::zoom::ZoomPanPage),
    },
    Page {
        id: doca::area::ID,
        caption: doca::area::PAGE,
        group: "Doca e faixa",
        icon: IconName::LayoutDashboard,
        make: || Box::new(doca::area::DockAreaPage),
    },
    Page {
        id: doca::faixa::ID,
        caption: doca::faixa::PAGE,
        group: "Doca e faixa",
        icon: IconName::Rows3,
        make: || Box::new(doca::faixa::RibbonDemoPage),
    },
    Page {
        id: atualizacao::novidades::ID,
        caption: atualizacao::novidades::PAGE,
        group: "Atualização",
        icon: IconName::Download,
        make: || Box::new(atualizacao::novidades::NewsPage),
    },
    Page {
        id: atualizacao::servico::ID,
        caption: atualizacao::servico::PAGE,
        group: "Atualização",
        icon: IconName::Server,
        make: || Box::new(atualizacao::servico::ServicePage),
    },
    Page {
        id: imagem::animacao::ID,
        caption: imagem::animacao::PAGE,
        group: "Imagem e animação",
        icon: IconName::Play,
        make: || Box::new(imagem::animacao::AnimationPage),
    },
    Page {
        id: imagem::recorte::ID,
        caption: imagem::recorte::PAGE,
        group: "Imagem e animação",
        icon: IconName::Scissors,
        make: || Box::new(imagem::recorte::CropPage),
    },
    Page {
        id: imagem::selecao::ID,
        caption: imagem::selecao::PAGE,
        group: "Imagem e animação",
        icon: IconName::Ruler,
        make: || Box::new(imagem::selecao::SelectionPage),
    },
    Page {
        id: imagem::tons::ID,
        caption: imagem::tons::PAGE,
        group: "Imagem e animação",
        icon: IconName::Palette,
        make: || Box::new(imagem::tons::TonesPage),
    },
    Page {
        id: grade::dados::ID,
        caption: grade::dados::PAGE,
        group: "Grade",
        icon: IconName::Table2,
        make: || Box::new(grade::dados::DataGridPage),
    },
    Page {
        id: graficos::sankey::ID,
        caption: graficos::sankey::PAGE,
        group: "Gráficos e fluxos",
        icon: IconName::Shapes,
        make: || Box::new(graficos::sankey::SankeyPage),
    },
    Page {
        id: graficos::barras::ID,
        caption: graficos::barras::PAGE,
        group: "Gráficos e fluxos",
        icon: IconName::Rows3,
        make: || Box::new(graficos::barras::BarcodePage),
    },
    Page {
        id: graficos::tipos::ID,
        caption: graficos::tipos::PAGE,
        group: "Gráficos e fluxos",
        icon: IconName::ChartColumn,
        make: || Box::new(graficos::tipos::ChartsPage),
    },
    Page {
        id: listas::arvore::ID,
        caption: listas::arvore::PAGE,
        group: "Listas e árvores",
        icon: IconName::FolderOpen,
        make: || Box::new(listas::arvore::TreeViewPage),
    },
    Page {
        id: listas::longas::ID,
        caption: listas::longas::PAGE,
        group: "Listas e árvores",
        icon: IconName::List,
        make: || Box::new(listas::longas::VirtualListPage),
    },
    Page {
        id: conversa::texto::ID,
        caption: conversa::texto::PAGE,
        group: "Conversa e código",
        icon: IconName::Type,
        make: || Box::new(conversa::texto::RichTextPage),
    },
    Page {
        id: kit::campos::arquivos::ID,
        caption: kit::campos::arquivos::PAGE,
        group: "Kit",
        icon: IconName::Upload,
        make: || Box::new(kit::campos::arquivos::FilesPage),
    },
    Page {
        id: kit::campos::busca::ID,
        caption: kit::campos::busca::PAGE,
        group: "Kit",
        icon: IconName::Search,
        make: || Box::new(kit::campos::busca::SearchPage),
    },
    Page {
        id: kit::campos::filtro::ID,
        caption: kit::campos::filtro::PAGE,
        group: "Kit",
        icon: IconName::Filter,
        make: || Box::new(kit::campos::filtro::FilterPage),
    },
    Page {
        id: kit::campos::passos::ID,
        caption: kit::campos::passos::PAGE,
        group: "Kit",
        icon: IconName::ListOrdered,
        make: || Box::new(kit::campos::passos::StepsPage),
    },
    Page {
        id: kit::campos::temas::ID,
        caption: kit::campos::temas::PAGE,
        group: "Kit",
        icon: IconName::Palette,
        make: || Box::new(kit::campos::temas::ThemesPage),
    },
    Page {
        id: kit::navegacao::barras::ID,
        caption: kit::navegacao::barras::PAGE,
        group: "Kit",
        icon: IconName::Keyboard,
        make: || Box::new(kit::navegacao::barras::ToolbarsPage),
    },
    Page {
        id: kit::navegacao::destaques::ID,
        caption: kit::navegacao::destaques::PAGE,
        group: "Kit",
        icon: IconName::Sparkles,
        make: || Box::new(kit::navegacao::destaques::HighlightsPage),
    },
    Page {
        id: kit::navegacao::etapas::ID,
        caption: kit::navegacao::etapas::PAGE,
        group: "Kit",
        icon: IconName::Flag,
        make: || Box::new(kit::navegacao::etapas::StepsAndMetersPage),
    },
    Page {
        id: kit::navegacao::novidades::ID,
        caption: kit::navegacao::novidades::PAGE,
        group: "Kit",
        icon: IconName::Gift,
        make: || Box::new(kit::navegacao::novidades::ReleaseNotesPage),
    },
    Page {
        id: basicos::controles::cores::ID,
        caption: basicos::controles::cores::PAGE,
        group: "Básicos",
        icon: IconName::Palette,
        make: || Box::new(basicos::controles::cores::ColorsPage),
    },
    Page {
        id: basicos::controles::ligacoes::ID,
        caption: basicos::controles::ligacoes::PAGE,
        group: "Básicos",
        icon: IconName::Link,
        make: || Box::new(basicos::controles::ligacoes::LinksPage),
    },
    Page {
        id: basicos::estrutura::rolagem::ID,
        caption: basicos::estrutura::rolagem::PAGE,
        group: "Básicos",
        icon: IconName::ArrowUpDown,
        make: || Box::new(basicos::estrutura::rolagem::ScrollingPage),
    },
];

/// The page with this id.
pub fn page(id: &str) -> Option<&'static Page> {
    PAGES.iter().find(|page| page.id == id)
}

/// Registers the control of every component page with the session.
#[cfg(feature = "app")]
pub fn register(session: &ravenrs_app_ui::Session) {
    for page in PAGES {
        session.register_control(page.id, page.make);
    }
}
