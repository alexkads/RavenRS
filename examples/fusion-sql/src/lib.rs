//! Raven Fusion SQL: run SQL against Oracle Fusion Cloud from a native RavenRS window,
//! through BI Publisher, with no extension and no account.

mod app;
mod demo;
mod dialogs;
mod model;
mod oracle;
mod schema;
mod shell;
mod sql;
mod state;
mod store;
mod tasks;
mod text;
mod views;

pub use app::App;

/// The window's root view.
pub fn app() -> App {
    App::new()
}

/// The same window with made-up connections and rows, for looking at the interface.
pub fn demo() -> App {
    demo::demo()
}
