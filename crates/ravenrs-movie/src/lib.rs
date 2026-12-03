#![doc = include_str!("../README.md")]

mod assistant;
/// The stories of its components, for RavenComponentBook (feature `book`).
#[cfg(feature = "book")]
pub mod book;
mod chat;
mod composition;
mod editor;
mod errors;
mod flight;
#[cfg(feature = "live")]
mod live_list;
mod movie;
mod narration;
mod player;
mod project;
mod record;
mod search;
mod session_film;
mod social;
mod soundtrack;
mod spoken;
// What the generated registrations name views as.
#[cfg(feature = "live")]
#[allow(unused_imports)]
use ravenrs_widgets::AnyView;

pub use assistant::{AssistantLabels, MovieAssistant};
pub use chat::{MovieAnswers, MovieChat, MovieChatLabels, MovieWriter};
pub use composition::Composition;
pub use editor::{EditorLabels, EditorState, MovieEditor};
pub use errors::RecentErrors;
pub use flight::{BugLabels, BugReport, BugReporter, FlightRecorder};
pub use movie::{Chapter, FilmBuilder, Hotspot, HotspotKind, Movie, MovieError, PointerKey};
pub use narration::{Narration, NarrationError};
pub use player::{MovieCue, MovieFrame, MovieLabels, MoviePlayer};
pub use project::{
    CalloutStyle, CardLook, Clip, ClipKind, Marker, Overlay, OverlayKind, Place, Project, Region,
};
pub use record::{RecordError, Recorder};
pub use search::{Answer, Moment, MomentKind, MovieLibrary};
pub use session_film::{ChannelFilm, Pace, SessionFilm};
pub use social::SocialFrame;
pub use soundtrack::Soundtrack;
pub use spoken::SpokenLine;

/// Registers this crate's types with a playground's interpreter (feature `live`).
#[cfg(feature = "live")]
pub fn live_expose(registry: &mut ravenrs_live::Registry) {
    live_list::expose_all(registry);
}
