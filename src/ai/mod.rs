//! The AI agent of a document: providers and models through rig, MCP servers, secrets in the
//! system credential store, and the tools that edit a working copy of the file.
//! UI-free; the chat panel and the settings dialog live in `app`.

pub mod agent;
pub mod chatgpt;
pub mod config;
pub mod mcp;
pub mod prompt;
pub mod providers;
pub mod runtime;
pub mod secrets;
pub mod tools;
pub mod working_copy;
