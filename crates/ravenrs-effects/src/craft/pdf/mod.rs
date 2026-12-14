//! Shared optional PDF reading, rendering and writing for Craft applications.
//!
//! Applications retain document models, layout, shaping, font policy and scheduling.
//! Advanced backend re-exports are coupled to the pinned backend, not a universal document model.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

#[cfg(any())]
pub mod cos;
#[cfg(any())]
pub mod crypt;
#[cfg(any())]
pub mod filters;
#[cfg(any())]
pub use hayro_interpret as interpret;
mod link;
pub mod settings;
pub use crate::third_party::hayro_syntax as syntax;
pub use link::safe_url;

mod read;
pub use read::*;
#[cfg(any())]
pub mod paths;
#[cfg(any())]
pub mod raster;
#[cfg(any())]
pub mod testing;
#[cfg(any())]
pub mod write;
#[cfg(any())]
#[path = "write/raster.rs"]
pub mod write_raster;

/// Low-level, direct-to-output framing of new classic-xref PDF files.
pub mod classic;
/// PDF single-byte encodings (ISO 32000-2 Annex D), WinAnsi/Unicode CMap helpers, and Standard-14 metrics.
pub mod fonts;
