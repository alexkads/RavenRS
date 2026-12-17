//! Raven Pennyworth: a small CI/CD server whose core holds only the queue, the model of jobs and builds
//! and the register of plugins. Everything else is a plugin.
//!
//! ```text
//! rpw plugins listar [--format json]
//! rpw plugins info NOME [--format json]
//! rpw plugins ligar NOME
//! rpw plugins desligar NOME
//! rpw plugins compilar PASTA
//! rpw servir [--endereco HOST:PORTA] [--executores N]
//! echo SENHA | rpw usuario criar NOME [--papel PAPEL]
//! rpw rodar JOB [--param NOME=VALOR]... [--esperar]
//! rpw status JOB [NUMERO] | log JOB NUMERO [--seguir] | resumo | evidencia JOB NUMERO PASTA
//! rpw aplicar ARQUIVO [--remover] [--servidor URL]
//! rpw servico instalar|remover|estado [--memoria 1G] [--endereco HOST:PORTA]
//! rpw agentes listar|token NOME|remover NOME|modelos|modelo NOME …
//! rpw atualizar [--ver] [--esperar] [--servidor URL]
//! rpw machines [check] [--json] [--servidor URL]
//! rpw <comando de um plugin> ...
//! rpw --self-test
//! rpw --versao
//! ```
//!
//! The data is in `--dados PASTA`, `RPW_HOME` or `~/.rpw`; external plugins are found in
//! its `plugins/` folder and in each `--plugins PASTA`.
#![allow(clippy::print_stdout, clippy::print_stderr, reason = "a tool run from the terminal")]

mod agentes;
mod app;
mod apply;
mod avisos;
mod backup;
mod chave;
mod cli;
mod cliente;
mod compilar;
mod drenar;
mod ia;
mod machines;
mod mcp;
mod no_servidor;
mod plugins;
mod rede;
mod remote;
mod saida;
mod self_test;
mod server;
mod service;
mod update;
mod versao;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The installer proves a new binary opens with this.
    if args.iter().any(|a| a == "--versao") {
        println!("{}", versao::VERSION);
        return;
    }
    if args.iter().any(|a| a == "--self-test") {
        match self_test::run() {
            Ok(said) => println!("{said}"),
            Err(why) => {
                eprintln!("o autoteste falhou: {why}");
                std::process::exit(1);
            }
        }
        return;
    }
    // Opened by a click on the app (#1176): the panel of this computer's server.
    if app::opened_as_app(&args) {
        std::process::exit(app::open());
    }
    let mut out = std::io::stdout();
    let code = match cli::Invocation::parse(&args) {
        Ok(invocation) => invocation.run(&mut out).unwrap_or_else(|why| {
            eprintln!("{why}");
            1
        }),
        Err(why) => {
            eprintln!("{why}");
            eprintln!("{}", cli::USAGE);
            2
        }
    };
    std::process::exit(code);
}
