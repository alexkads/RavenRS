//! `rpw-agent`: see the [crate](rpw_agent).

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--versao" || a == "--version") {
        println!("rpw-agent {}", rpw_agent::VERSION);
        return;
    }
    if let [flag, server] = args.as_slice()
        && flag == "--check-server"
    {
        match rpw_agent::link::answers(server) {
            Ok(()) => println!("ok"),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return;
    }
    if args.first().is_some_and(|word| word == "servico") {
        let env = |name: &str| rpw_plugin_api::legado::var(name).ok();
        std::process::exit(rpw_agent::service::run(&args[1..], env, &mut std::io::stdout()));
    }
    if args.is_empty() || args.iter().any(|a| a == "--ajuda" || a == "--help") {
        println!(
            "rpw-agent --servidor URL --nome NOME [--token T] [--pasta DIR] [--rotulos a,b] [--executores N]\n\
             [--nucleos N] [--memoria 4G] [--disco 20G] [--disco-livre 5G] [--vigia-ms 2000]\n\
             [--max-load 0.7] [--min-free-memory 15%] [--machine NOME]\n\
             rpw-agent servico instalar <as mesmas opções>: fica como serviço deste usuário e sobe sozinho\n\
             rpw-agent servico ver|remover --nome NOME\n\n\
             Com a carga por CPU em --max-load ou mais, ou com --min-free-memory da memória livre ou menos,\n\
             o agente fica conectado e não pega build novo. off desliga o limite.\n\
             --check-server URL só diz se daqui se chega ao servidor, e sai.\n\
             O token de uso único também vem em {}.",
            rpw_agent::TOKEN_VARIABLE
        );
        return;
    }
    let config = match rpw_agent::Config::from_args(&args, |name| rpw_plugin_api::legado::var(name).ok()) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("rpw-agent: {e}");
            std::process::exit(2);
        }
    };
    // The token used once does not reach the steps: `ravenrs-process` gives a program only the
    // basic variables and the build's own.
    let stopping = Arc::new(AtomicBool::new(false));
    let finishing = Arc::new(AtomicBool::new(false));
    on_terms(stopping.clone(), finishing.clone());
    if let Err(e) = rpw_agent::run_finishing(config, stopping, finishing) {
        eprintln!("rpw-agent: {e}");
        std::process::exit(1);
    }
}

/// The first `SIGTERM` (or Ctrl+C) lets the builds running end and send their result (#1153); a
/// second one stops the agent at once.
fn on_terms(stopping: Arc<AtomicBool>, finishing: Arc<AtomicBool>) {
    use std::sync::atomic::Ordering;
    let _ = std::thread::Builder::new().name("sinais".to_owned()).spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        runtime.block_on(async move {
            #[cfg(unix)]
            {
                use tokio::signal::unix::{SignalKind, signal};
                let (Ok(mut term), Ok(mut interrupt)) =
                    (signal(SignalKind::terminate()), signal(SignalKind::interrupt()))
                else {
                    return;
                };
                for _ in 0..2 {
                    tokio::select! {
                        _ = term.recv() => {}
                        _ = interrupt.recv() => {}
                    }
                    if finishing.swap(true, Ordering::SeqCst) {
                        stopping.store(true, Ordering::SeqCst);
                    }
                }
            }
            #[cfg(not(unix))]
            for _ in 0..2 {
                let _ = tokio::signal::ctrl_c().await;
                if finishing.swap(true, Ordering::SeqCst) {
                    stopping.store(true, Ordering::SeqCst);
                }
            }
        });
    });
}
