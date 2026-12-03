//! Gives the agent the version of Raven Pennyworth, the one in the `Cargo.toml` above this crate: it
//! is what the server compares to say which machine has another version of the agent.

fn main() {
    let manifest = "../../Cargo.toml";
    println!("cargo:rerun-if-changed={manifest}");
    println!("cargo:rerun-if-changed=build.rs");
    let text = std::fs::read_to_string(manifest).unwrap_or_default();
    let version = text
        .lines()
        .find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
        .map(str::to_owned)
        .or_else(|| std::env::var("CARGO_PKG_VERSION").ok())
        .unwrap_or_default();
    println!("cargo:rustc-env=RPW_VERSION={version}");
}
