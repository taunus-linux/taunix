//! The assistant's online parts: Home Assistant (REST API with a long-lived token) and Claude
//! (Messages API, raw HTTP: there is no official Rust SDK). With a Claude account, a question runs
//! through Claude with tools for the calendar, the clock (timers, alarms), the smart home and web
//! search. Without one, home commands go to Home Assistant's own conversation agent (Assist).

mod claude;
mod home_assistant;
mod toolbox;

use serde_json::Value;

pub use claude::{ask, claude_check};
pub use home_assistant::{ha_check, ha_conversation, ha_devices, ha_service};
pub(crate) use toolbox::run_tool;
pub use toolbox::{system_prompt, tools, Tools};

pub const DEFAULT_MODEL: &str = "claude-haiku-5-5";

/// Skill calls per question: a skill's answer cannot make the model run in circles.
pub(crate) const MAX_SKILL_CALLS: usize = 6;

/// The answer to a question nobody waits for any more.
pub(crate) const CANCELLED: &str = "Cancelled.";

/// What an assistant is doing while it answers, for showing it (Chat).
pub enum Step<'a> {
    /// a piece of the answer
    Text(&'a str),
    /// a piece of its reasoning
    Thinking(&'a str),
    /// it uses a tool: the name and the input
    Tool(&'a str, &'a Value),
    /// the tool's result (or error) as the model gets it
    ToolDone(&'a str, bool),
}
