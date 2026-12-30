//! What a control frame says, and the error a client can branch on.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A call into the core.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// The client's own number for it, which the answer carries back.
    pub id: u64,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

/// Everything the core sends as control.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Message {
    Ok { id: u64, ok: Value },
    Error { id: u64, error: WireError },
    /// Something happened, under the names in `events::names`.
    Event { event: String, data: Value },
    /// A frame that could not be read well enough to know whom to answer.
    Refused { refused: String },
}

/// Why a call did not do what it was asked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WireError {
    pub code: Code,
    /// For a person. Never to be matched on: that is what `code` is for.
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Code {
    /// Somebody else holds this session now. The caller is stale, not wrong.
    NotOwner,
    /// No such session, which is ordinary for a keystroke just after a close.
    NoSession,
    UnknownMethod,
    /// The method exists and the parameters do not fit it.
    BadParams,
    /// The answer, or the request, is longer than a frame may be.
    TooLarge,
    /// The core tried and it did not work. `message` is what went wrong.
    Failed,
    /// The connection closed before an answer came. The request may or may not
    /// have been carried out. Made by the client; never sent.
    Closed,
}

impl WireError {
    pub fn new(code: Code, message: impl Into<String>) -> WireError {
        WireError { code, message: message.into() }
    }
}

impl std::fmt::Display for WireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for WireError {}

/// What the core's own methods return. The two refusals it names as strings
/// become codes here, and anything else is a sentence for a person.
impl From<String> for WireError {
    fn from(message: String) -> WireError {
        let code = match message.as_str() {
            crate::ownership::NOT_OWNER => Code::NotOwner,
            crate::ownership::NO_SESSION => Code::NoSession,
            _ => Code::Failed,
        };
        WireError { code, message }
    }
}
