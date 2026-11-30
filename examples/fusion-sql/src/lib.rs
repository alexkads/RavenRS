//! Raven Fusion SQL: run SQL against Oracle Fusion Cloud from a native RavenRS window,
//! through BI Publisher, with no extension and no account.

mod app;
mod dialogs;
mod model;
mod oracle;
mod schema;
mod sql;
mod store;
mod tasks;
mod text;

pub use app::App;

/// The window's root view.
pub fn app() -> App {
    App::new()
}
