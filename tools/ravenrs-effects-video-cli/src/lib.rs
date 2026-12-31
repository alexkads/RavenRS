//! Videos from a prompt, with the EffectCraft engine (the fork alexkads/effectcraft) driven over
//! MCP, in both directions:
//!
//! - **It takes prompts:** [`Agent::prompt`] runs the loop of an agent (a local model of
//!   `ravenrs-ai` by default, or the Claude CLI by explicit choice) that calls the engine's tools
//!   until the project is done, saying each step, its turn and the cost.
//! - **It offers prompts:** [`server::Server`] is an MCP server that passes every tool of the
//!   engine through and adds the projector, `check_video`, `make_video`, prompts
//!   (`projetor_vintage`, `ajustar_estilo`, `trocar_trilha`) and resources.
//! - **As a library:** the same API the CLI uses, with progress events and [`Cancel`], for an app
//!   that calls the engine without starting another program of its own.
//!
//! | Piece | What it does |
//! |---|---|
//! | [`engine`] | Finds `effectcraft-cli` and drives its MCP session, confined to one folder. |
//! | [`agent`] | [`Agent::prompt`]: the brains, the steps, cancelling. |
//! | [`server`] | The MCP server of `ravenrs-effects-video-cli mcp`. |
//! | [`projector`] | The vintage slide projector, with no AI and the same video for the same photos. |
//! | [`pieces`] | The engine's templates filled in one call (lower third, logo reveal), the brand, the export formats. |
//! | [`pipeline`] | From a request to a rendered video that was looked at. |
//! | [`quality`] | The ruler of a finished video: flashes, loudness, peak, still picture. |
//! | [`sound`] | The clack and the fan, calculated. |
//! | [`storyboard`] | Scenes in order, each a title card over a colour or a photo, joined by a dissolve. |
//! | [`templates`] | Ready pieces (a title card) that spend one turn instead of ten. |
//! | [`video`] | What an MP4 holds, read from its boxes. |

pub mod agent;
pub mod engine;
pub mod gpu;
pub mod pieces;
pub mod pipeline;
pub mod projector;
pub mod quality;
pub mod server;
pub mod sound;
pub mod storyboard;
pub mod templates;
pub mod video;

pub use agent::{Agent, AgentError, Brain, Cancel, Model, Outcome, Progress, Project, Recorded, Step};
