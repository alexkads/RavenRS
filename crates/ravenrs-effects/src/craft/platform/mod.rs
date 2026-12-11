//! The two parts of craft-platform the engine uses: a monotonic clock and owner-only files.
// RavenRS: the rest of craft-platform is the desktop shell's (appearance, clipboard, dialogs) and
// pulls the UI crates in; the engine uses just these two files of it.
pub mod clock;
#[cfg(not(target_arch = "wasm32"))]
pub mod owner_only;
