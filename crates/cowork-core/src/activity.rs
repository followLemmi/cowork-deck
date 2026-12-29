//! Which program a session runs.

use serde::{Deserialize, Serialize};

/// Which CLI a session runs.
///
/// `Claude` is the default everywhere a stored session predates the field, which
/// is all of them before #327: nothing else was ever started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CliKind {
    #[default]
    Claude,
    Copilot,
    Opencode,
    Codex,
}

impl CliKind {
    /// Parse a stored string, tolerantly. **An unrecognised name is `Claude`**,
    /// not a refusal.
    pub fn parse(s: &str) -> CliKind {
        match s.trim().to_ascii_lowercase().as_str() {
            "copilot" => CliKind::Copilot,
            "opencode" => CliKind::Opencode,
            "codex" => CliKind::Codex,
            _ => CliKind::Claude,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            CliKind::Claude => "claude",
            CliKind::Copilot => "copilot",
            CliKind::Opencode => "opencode",
            CliKind::Codex => "codex",
        }
    }
}
