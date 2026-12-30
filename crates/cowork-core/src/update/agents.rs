//! The agents on this machine: which version of each, and bringing it up to date. Each
//! knows how it was installed and has a command for this, which is all that is used.

use super::release::newer;
use crate::which::{self, Resolution};
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

/// How long one may take: it may be downloading a few hundred megabytes.
const LONG: Duration = Duration::from_secs(600);

pub struct Program {
    pub id: &'static str,
    pub name: &'static str,
    /// Its package, where its newest version is written down.
    package: &'static str,
    find: fn() -> Option<Resolution>,
}

pub const ALL: [Program; 2] = [
    Program { id: "claude", name: "Claude Code", package: "@anthropic-ai/claude-code", find: crate::core::launch::which_claude },
    Program { id: "codex", name: "Codex", package: "@openai/codex", find: crate::core::launch::which_codex },
];

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Has {
    pub id: &'static str,
    pub name: &'static str,
    /// None where it is not installed.
    pub version: Option<String>,
    /// The newest one, if there is a newer one.
    pub latest: Option<String>,
    pub busy: bool,
    pub problem: Option<String>,
}

/// The first `1.2.3` in what a program says of itself.
fn version_in(said: &str) -> Option<String> {
    said.split(|c: char| c.is_whitespace() || c == '(' || c == ')')
        .map(|w| w.trim_start_matches('v'))
        .find(|w| newer(w, "0.0.0"))
        .map(String::from)
}

impl Program {
    pub fn version(&self) -> Option<String> {
        let mut asked = (self.find)()?.command();
        asked.arg("--version");
        version_in(&String::from_utf8_lossy(&which::output_with_deadline(asked, Duration::from_secs(10))?.stdout))
    }

    /// The newest there is. Being offline is no news, and then there is none.
    pub fn newest(&self) -> Option<String> {
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build().into();
        let said = agent.get(format!("https://registry.npmjs.org/-/package/{}/dist-tags", self.package)).call().ok()?.body_mut().read_to_string().ok()?;
        let tags: Value = serde_json::from_str(&said).ok()?;
        let of = |tag: &str| tags[tag].as_str().map(String::from);
        if self.id == "claude" && slow_channel() { of("stable").or_else(|| of("latest")) } else { of("latest") }
    }

    /// Have it update itself. What runs goes on with the version it began with.
    pub fn update(&self) -> Result<(), String> {
        let found = (self.find)().ok_or_else(|| format!("{} is not installed here.", self.name))?;
        let mut command = found.command();
        // It may call npm, which is where the person's own shell finds it.
        if let Some(path) = found.path_env.is_none().then(which::login_path).flatten() {
            command.env("PATH", path);
        }
        command.arg("update").current_dir(std::env::temp_dir());
        let before = self.version();
        let said = which::output_with_stdin_and_deadline(command, "", LONG).map_err(|e| format!("{} could not be updated: {e}", self.name))?;
        // It may end well and have done nothing, as when a package manager is behind.
        let newest = self.newest();
        match (self.version(), newest) {
            (Some(now), Some(newest)) if Some(&now) == before.as_ref() && newer(&newest, &now) => {
                let last = said.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("nothing");
                Err(format!("{} is still {now}. It said: {last}", self.name))
            }
            _ => Ok(()),
        }
    }
}

/// Whether the person has Claude Code follow its slower channel.
fn slow_channel() -> bool {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(std::path::PathBuf::from)
        .or_else(|| Some(std::path::PathBuf::from(std::env::var_os("HOME")?).join(".claude")));
    let settings = dir.and_then(|d| std::fs::read_to_string(d.join("settings.json")).ok());
    settings.and_then(|s| serde_json::from_str::<Value>(&s).ok()).is_some_and(|s| s["autoUpdatesChannel"] == "stable")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_found_in_what_each_says() {
        assert_eq!(version_in("2.1.354 (Claude Code)\n").as_deref(), Some("2.1.354"));
        assert_eq!(version_in("codex-cli 0.158.1").as_deref(), Some("0.158.1"));
        assert_eq!(version_in("v1.2.3").as_deref(), Some("1.2.3"));
        assert_eq!(version_in("command not found"), None);
    }
}
