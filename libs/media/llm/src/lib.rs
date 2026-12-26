//! The language model: llama.cpp's `llama-server` as a child process on a loopback port, and a
//! small HTTP client for its OpenAI-style streaming chat endpoint.
//!
//! The server runs only while its owner runs (Chat, or the voice daemon while it answers) and dies
//! with it (PR_SET_PDEATHSIG), so the model's RAM is free again afterwards. It keeps the processed
//! prompt between requests, so a new message only costs its own tokens, not the whole conversation
//! again.
mod chat;
mod download;
mod http;
mod models;
mod prompt;
mod server;
pub mod text;
mod tools;

pub use download::download;
pub use models::{installed, models_dir, prefetch, Model, MODELS};
pub use prompt::system_prompt;
pub use server::{slot_dir, start_ready, Server, CONTEXT};
