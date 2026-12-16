//! RavenRS conversation and text: `Chat` and `FloatingPanel`, `AttachmentStrip`,
//! `AudioPlayerButton` and `SelectionBar`, `RichText`, and `CodeEditor` and `Playground` (feature
//! `code`).
//!
//! Applications depend on `ravenrs-widgets` (or `ravenrs`), which re-exports all of this by the
//! same names.

// The base and the kit, by the names the components use: `crate::Button`, `crate::Tabs`,
// `crate::context::BuildCx`.
/// The stories of the components of this crate (feature `book`).
#[cfg(feature = "book")]
pub mod book;

#[allow(unused_imports)]
use ravenrs_widgets_base::*;
#[allow(unused_imports)]
use ravenrs_widgets_kit::*;

#[doc(hidden)]
pub mod chat;
#[cfg(feature = "code")]
#[doc(hidden)]
pub mod code_editor;
#[doc(hidden)]
pub mod conversation;
#[cfg(feature = "code")]
#[doc(hidden)]
pub mod playground;
#[doc(hidden)]
pub mod rich_text;

pub use chat::{Chat, ChatAuthor, ChatMedia, ChatMessage, ChatParticipant, ChatReceipt, FloatingPanel};
#[cfg(feature = "code")]
pub use code_editor::{
    CodeCompletion, CodeDiagnostic, CodeEditor, CodeLanguage, CompletionMatch, find_all, highlight_rust,
    line_and_column, offset_of,
};
pub use conversation::{Attachment, AttachmentStrip, AudioPlayerButton, SelectionBar};
#[cfg(feature = "code")]
pub use playground::{Playground, RunOutput, Runner};
pub use rich_text::RichText;
