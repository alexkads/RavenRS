//! `rpw-agent`: see the [crate](rpw_agent).

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--versao" || a == "--version") {
        println!("rpw-agent {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.is_empty() || args.iter().any(|a| a == "--ajuda" || a == "--help") {
        println!(
            "rpw-agent --servidor URL --nome NOME [--token T] [--pasta DIR] [--rotulos a,b] [--executores N]\n\
             [--nucleos N] [--memoria 4G] [--disco 20G] [--disco-livre 5G] [--vigia-ms 2000]\n\n\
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
    if let Err(e) = rpw_agent::run(config, Arc::new(AtomicBool::new(false))) {
        eprintln!("rpw-agent: {e}");
        std::process::exit(1);
    }
}
