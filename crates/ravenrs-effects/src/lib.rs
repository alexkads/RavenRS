//! Headless motion-graphics engine for RavenRS: what an After Effects-class compositor does,
//! with no window.
//!
//! The layers, from the bottom up:
//!
//! - [`time`], [`geom`], [`color`] and [`raster`]: frame times, transforms, colour and pixel buffers.
//! - [`keyframe`], [`path`], [`text`] and [`model`]: animated values with easing, vector paths,
//!   shaped text and 3D models.
//! - [`project`]: the project: compositions, layers, footage, masks and effects.
//! - [`effects`]: the effect catalogue (300+), with [`track`], [`segment`] and [`sam2`] for the
//!   ones that follow or cut out what is in the picture.
//! - [`render`]: a composition at a time drawn to pixels on the CPU.
//! - [`media`] and [`export`]: footage read and the render queue written (H.264, ProRes, HEVC,
//!   AV1, VP9, GIF, image sequences), with [`lottie`], [`svg`], [`pdf`], [`psd`], [`aep`] and
//!   [`interchange`] for the other formats.
//! - [`expr`] and [`script`]: expressions and scripts, run on boa; [`plugin`] and
//!   [`helper_host`]: effect plug-ins in a sandbox.
//! - [`engine`]: the commands (768), selection and undo history an editor or an agent drives;
//!   [`host`] wires the services into a session.
//! - [`automation`]: the MCP server over a session, confined to the folders it is given.
//! - [`craft`], [`film`] and [`vector`]: the craft-libs, FilmCraft and VectorCraft crates the
//!   engine is built on (codecs, containers, formats, geometry).
//!
//! ```rust
//! use ravenrs_effects::{automation, host};
//! use serde_json::json;
//!
//! // A session with no window, driven as an agent drives it: a composition and a frame of it.
//! let mut server = automation::McpServer::new(automation::Backend::headless(host::headless_session()));
//! let call = |server: &mut automation::McpServer, name: &str, args: serde_json::Value| {
//!     let msg = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } });
//!     server.handle(&msg).unwrap()
//! };
//! call(&mut server, "command_run", json!({ "id": "comp.new", "params": { "name": "Olá", "width": 320, "height": 180, "duration": 1.0 } }));
//! let frame = call(&mut server, "render_frame", json!({ "time": 0.5, "max_side": 160 }));
//! assert_eq!(frame["result"]["isError"], json!(false));
//! ```
//!
//! Nothing here opens a window. The engine comes from EffectCraft (MIT OR Apache-2.0), with the
//! craft-libs, FilmCraft and VectorCraft crates it uses copied in as modules; see `NOTICE`.
#![allow(missing_docs)]
// RavenRS: the script module's `json!` tables need the limit its crate root set.
#![recursion_limit = "256"]
// The engine's docs point at private helpers to explain how things fit together.
#![allow(rustdoc::private_intra_doc_links)]
// RavenRS: the comments of the sources come as they are, and some name what was in scope only in the
// crate they were in, or write `[0,0,0]` and `<id>` outside code. Fixed upstream, not here, where the
// next conversion would undo it.
#![allow(rustdoc::bare_urls, rustdoc::broken_intra_doc_links, rustdoc::invalid_html_tags, rustdoc::redundant_explicit_links)]
// RavenRS: the sources match on the `#[non_exhaustive]` enums of other sources with a `_` arm, which
// is unreachable now that they are one crate.
#![allow(unreachable_patterns)]

// RavenRS: the no_std crates among the sources (hayro-syntax, linesweeper…) name `alloc`, which
// their crate roots brought in.
extern crate alloc;
// RavenRS: the test helpers the sources share name the crate from outside (`ravenrs_effects::aep`),
// and the engine's unit tests include them too.
extern crate self as ravenrs_effects;

/// This crate's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The EffectCraft release the engine was converted from (see `NOTICE` for the commit).
pub const UPSTREAM_VERSION: &str = "0.26.0";

pub mod aep;
// RavenRS: as in EffectCraft, where only the native apps build the MCP server and its folder
// handshake; the browser has no stdio, no control server and no agent launcher.
#[cfg(not(target_arch = "wasm32"))]
pub mod automation;
pub mod color;
pub mod effects;
pub mod engine;
pub mod export;
pub mod expr;
pub mod geom;
// RavenRS: the GPU compositor (wgpu: Metal, Vulkan, Direct3D 12) on the native targets, where
// wgpu is a dependency; EffectCraft's browser build drives WebGPU from its window, not from here.
#[cfg(not(target_arch = "wasm32"))]
pub mod gpu;
pub mod helper_host;
pub mod host;
pub mod interchange;
pub mod keyframe;
pub mod lottie;
pub mod media;
pub mod model;
pub mod path;
pub mod pdf;
pub mod plugin;
pub mod project;
pub mod psd;
pub mod raster;
pub mod render;
pub mod sam2;
pub mod script;
pub mod segment;
pub mod svg;
pub mod text;
pub mod time;
pub mod track;

/// The craft-libs crates the engine uses, copied in as modules.
pub mod craft {
    // RavenRS: the helpers of the features EffectCraft leaves off are compiled but not called.
    #![allow(dead_code)]
    pub mod aaf;
    pub mod aep;
    pub mod ai_agents;
    pub mod atomic;
    pub mod audio;
    // RavenRS: only `automation` above uses it, on native targets.
    #[cfg(not(target_arch = "wasm32"))]
    pub mod automation;
    pub mod cfb;
    pub mod cms;
    pub mod codepage;
    pub mod color;
    pub mod control;
    pub mod doc;
    pub mod docpath;
    pub mod dpx;
    pub mod ecproj_format;
    pub mod eps;
    pub mod exr;
    pub mod flags;
    pub mod frame;
    pub mod gif;
    pub mod hdr;
    pub mod jpeg;
    pub mod jsonrpc;
    pub mod lottie;
    pub mod media;
    pub mod media_source;
    pub mod mesh;
    pub mod mime;
    pub mod pcraft_format;
    pub mod pdf;
    pub mod platform;
    pub mod ps;
    pub mod psd;
    pub mod raw;
    pub mod sniff;
    pub mod svg;
    pub mod texture;
    pub mod tga;
    pub mod tiff;
    pub mod time;
    pub mod timeline;
    pub mod vectorcraft_format;
    pub mod video;
    pub mod webp;
    pub mod xml;
    pub mod y4m;
    pub mod zip;
}

/// The FilmCraft crates the engine reads footage and timelines with, copied in as modules.
pub mod film {
    pub mod bitstream;
    pub mod cfb;
    pub mod codecs;
    pub mod color;
    pub mod dng;
    pub mod frame;
    pub mod geom;
    pub mod interchange;
    pub mod isobmff;
    pub mod matroska;
    pub mod media;
    pub mod project;
    pub mod time;
}

/// The VectorCraft geometry crates behind [`craft::svg`], copied in as modules.
pub mod vector {
    pub mod geom;
    pub mod pathops;
}

/// Third-party code the engine carries patched: hayro-syntax 0.7.2 (the PDF parser behind
/// [`craft::pdf`]) and linesweeper 0.5 (the path booleans behind [`path`]), as craft-libs patches
/// them. It is here for the engine and is not an API of this crate.
pub mod third_party {
    // Their own lints, not EffectCraft's: the vendored crates never went through its clippy settings.
    #![allow(
        missing_docs,
        clippy::all,
        clippy::pedantic,
        clippy::cognitive_complexity,
        clippy::todo,
        unused_qualifications,
        unused_imports,
        dead_code,
        unused_variables
    )]
    /// hayro-syntax 0.7.2, the PDF object parser, as craft-libs patches it.
    pub mod hayro_syntax;
    /// linesweeper 0.5, boolean operations on paths, as craft-libs patches it.
    pub mod linesweeper;
}
