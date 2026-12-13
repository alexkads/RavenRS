//! The challenge handshake of craft-automation's control server, which the MCP server needs to
//! reach the open window: only `args` and `security` of that crate.
// RavenRS: the rest of craft-automation is the window's own (the Agents page, the dock, the
// screen tools) and pulls the UI crates in; the engine uses just these two files of it.
pub mod args;
pub mod security;
