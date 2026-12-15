//! `cargo run --manifest-path examples/bpmn-editor/Cargo.toml` to try it; add `--release` only to talk to the local model at full speed, which is slow in a debug build.
fn main() -> Result<(), ravenrs::native::PlatformError> {
    // A test tool such as Raven Test Studio drives the app with no window (`--e2e-serve`), on
    // data in memory: nothing on disk is opened.
    if std::env::args().skip(1).any(|arg| arg == ravenrs_e2e_wire::SERVE_FLAG) {
        let session = ravenrs_e2e::E2e::new(bpmn_editor::app(), ravenrs::prelude::Theme::raven_dark())
            .viewport(ravenrs::prelude::Size::new(1440.0, 900.0), 1.0);
        let hello = ravenrs_e2e_wire::Hello::of("Editor BPMN").scenarios(bpmn_editor::SCENARIOS);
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
    let options = ravenrs::native::WindowOptions::new("RavenRS · Editor BPMN").size(1440.0, 900.0);
    // Processes and models are kept in a folder of the person's, between runs.
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).unwrap_or_default();
    let folder = std::path::PathBuf::from(home).join(".ravenrs").join("bpmn-editor");
    let storage = std::rc::Rc::new(ravenrs::core::FileStorage::new(folder.join("processos")));
    ravenrs::native::run(bpmn_editor::app_kept_in(storage, Some(folder.join("modelos"))), options)
}
