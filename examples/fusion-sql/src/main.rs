//! Native entry point: `cargo run --manifest-path examples/fusion-sql/Cargo.toml`.

fn main() -> Result<(), ravenrs::native::PlatformError> {
    ravenrs::native::run(
        fusion_sql::app(),
        ravenrs::native::WindowOptions::new("Raven Fusion SQL").size(1280.0, 880.0),
    )
}
