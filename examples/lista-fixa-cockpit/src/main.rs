//! O cockpit: `cargo run --manifest-path examples/lista-fixa-cockpit/Cargo.toml` lê a pasta do mod;
//! com `--demo`, mostra uma sessão de exemplo; com `--serve [porta]`, entrega a página web e o
//! retrato em `http://127.0.0.1:4873` (`--web <pasta>` troca a pasta da página).

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), ravenrs::native::PlatformError> {
    use lista_fixa_cockpit::{Fonte, app, app_demo, app_demo_em, foto, servidor};
    let args: Vec<String> = std::env::args().skip(1).collect();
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
    if args.iter().any(|arg| arg == "--demo") {
        let layout = args
            .iter()
            .position(|a| a == "--layout")
            .and_then(|i| args.get(i + 1))
            .and_then(|n| n.parse::<usize>().ok());
        return match layout {
            Some(n) => ravenrs::native::run(app_demo_em(n.saturating_sub(1)), options),
            None => ravenrs::native::run(app_demo(), options),
        };
    }
    // O valor de `--web` não é a pasta dos retratos.
    let valor_de = |opcao: &str| args.iter().position(|a| a == opcao).and_then(|i| args.get(i + 1));
    let web = valor_de("--web");
    let pasta = args
        .iter()
        .find(|a| !a.starts_with("--") && a.parse::<usize>().is_err() && Some(*a) != web)
        .map(std::path::PathBuf::from)
        .or_else(foto::pasta_padrao)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    // `--serve [porta]`: a página e o retrato por HTTP, para o navegador do Claude Desktop.
    if let Some(i) = args.iter().position(|a| a == "--serve") {
        let porta = args.get(i + 1).and_then(|p| p.parse::<u16>().ok()).unwrap_or(servidor::PORTA);
        let web = web.map_or_else(
            || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("web"),
            std::path::PathBuf::from,
        );
        let endereco = std::net::SocketAddr::from(([127, 0, 0, 1], porta));
        let rodou = servidor::Servidor::abrir(endereco, web.clone(), pasta.clone()).and_then(|s| {
            println!(
                "cockpit em http://{} (página de {}, retratos de {})",
                s.endereco()?,
                web.display(),
                pasta.display()
            );
            s.rodar()
        });
        if let Err(erro) = rodou {
            eprintln!("o servidor do cockpit parou: {erro}");
            std::process::exit(1);
        }
        return Ok(());
    }
    ravenrs::native::run(app(Fonte::Pasta(pasta)), options)
}

#[cfg(target_arch = "wasm32")]
fn main() {}
