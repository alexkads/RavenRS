//! O cockpit: `cargo run --manifest-path examples/lista-fixa-cockpit/Cargo.toml` lê a pasta do mod e
//! mostra a sessão viva mais recente; com `--sessao <id>`, aquela sessão; com `--demo`, uma sessão de
//! exemplo; `--versao` responde a versão. Instalado, abre com `open -a "Lista Fixa Cockpit"`. A
//! página do navegador não precisa deste binário: qualquer servidor estático a serve (README).

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), ravenrs::native::PlatformError> {
    use lista_fixa_cockpit::{Fonte, app, app_demo, app_demo_em, argumentos, foto};
    let args: Vec<String> = std::env::args().skip(1).collect();
    // O instalador confere o binário novo pela versão, antes de pô-lo no lugar do velho.
    if argumentos::ler(&args).versao {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    // Raven Test Studio abre o app sem janela (`--e2e-serve`), com a sessão de exemplo.
    if args.iter().any(|arg| arg == ravenrs_e2e_wire::SERVE_FLAG) {
        let session = ravenrs_e2e::E2e::new(app_demo(), ravenrs::prelude::Theme::raven_dark())
            .viewport(ravenrs::prelude::Size::new(400.0, 880.0), 1.0);
        let hello =
            ravenrs_e2e_wire::Hello::of("Cockpit lista-fixa").scenarios(lista_fixa_cockpit::SCENARIOS);
        if let Err(error) =
            ravenrs_e2e_wire::serve_filmed(hello, session, ravenrs::movie::ChannelFilm::default())
        {
            eprintln!("o canal de teste parou: {error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,wgpu=warn,naga=warn".into()),
        )
        .init();
    // Uma janela de companhia: estreita, por cima das outras e encostada à direita da tela, ao
    // lado do terminal ou do editor. O botão de fixar na barra solta e prende de novo.
    let options = ravenrs::native::WindowOptions::new("lista-fixa · cockpit")
        .size(400.0, 880.0)
        .always_on_top(true)
        .anchor(ravenrs::native::ScreenEdge::Right)
        .theme(ravenrs::prelude::Theme::raven_dark());
    let pedido = argumentos::ler(&args);
    if pedido.demo {
        return match pedido.layout {
            Some(n) => ravenrs::native::run(app_demo_em(n.saturating_sub(1)), options),
            None => ravenrs::native::run(app_demo(), options),
        };
    }
    let pasta = pedido.pasta.or_else(foto::pasta_padrao).unwrap_or_else(|| std::path::PathBuf::from("."));
    // `--sessao <id>`: a sessão que o mod pediu (`open -a "Lista Fixa Cockpit" --args --sessao <id>`).
    let fonte = match pedido.sessao {
        Some(id) => Fonte::Sessao { pasta, id },
        None => Fonte::Pasta(pasta),
    };
    ravenrs::native::run(app(fonte), options)
}

#[cfg(target_arch = "wasm32")]
fn main() {}
