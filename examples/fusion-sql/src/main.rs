//! Native entry point: `cargo run --manifest-path examples/fusion-sql/Cargo.toml`.

fn main() -> Result<(), ravenrs::native::PlatformError> {
    let demo = std::env::args().skip(1).any(|arg| arg == "--demo");
    let app = if demo { fusion_sql::demo() } else { fusion_sql::app() };
    ravenrs::native::run(app, ravenrs::native::WindowOptions::new("Raven Fusion SQL").size(1280.0, 880.0))
}
