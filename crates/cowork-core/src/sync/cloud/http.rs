//! The sync server over HTTPS, and which one it is.

use super::wire::{Refusal, Server};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io;
use std::path::Path;
use std::time::Duration;

/// A server, and the word that lets one ask it for anything at all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Where {
    pub url: String,
    pub token: String,
}

/// The one this build was given, as it was given its relay.
pub fn built_in() -> Option<Where> {
    Some(Where { url: option_env!("COWORK_SYNC_URL")?.trim().into(), token: option_env!("COWORK_SYNC_TOKEN")?.trim().into() }).filter(|w| !w.url.is_empty())
}

const FILE: &str = "sync-server.json";

impl Where {
    pub fn checked(self) -> Result<Where, String> {
        let here = ["http://127.0.0.1:", "http://localhost:"].iter().any(|h| self.url.starts_with(h));
        if self.url.starts_with("https://") || here { Ok(self) } else { Err("the address of a sync server begins with https://".into()) }
    }
}

/// Use this one, or the build's own.
pub fn choose(dir: &Path, server: Option<&Where>) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(FILE);
    let Some(server) = server else {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    std::fs::create_dir_all(dir)?;
    crate::store::Store::write_atomic(&path, &serde_json::to_string_pretty(server).map_err(io::Error::other)?)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
}

/// What `sync-server.json` names, or the build's own.
pub fn chosen(dir: &Path) -> Result<Option<Where>, String> {
    Ok(set(dir)?.or_else(built_in))
}

/// What `sync-server.json` names.
pub fn set(dir: &Path) -> Result<Option<Where>, String> {
    let bad = |e: String| format!("sync-server.json does not name a server: {e}.");
    let named: Where = match std::fs::read(dir.join(FILE)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| bad(e.to_string()))?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(bad(e.to_string())),
    };
    named.checked().map(Some).map_err(bad)
}

pub struct Http {
    agent: ureq::Agent,
    at: Where,
}

impl Http {
    pub fn new(at: Where) -> Http {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(60)))
            .timeout_connect(Some(Duration::from_secs(10)))
            .http_status_as_error(false)
            .max_redirects(0)
            .build()
            .new_agent();
        Http { agent, at }
    }
}

impl Server for Http {
    fn call(&self, path: &str, token: Option<&str>, body: Value) -> Result<Value, Refusal> {
        #[derive(Deserialize)]
        struct Refused { error: String, #[serde(default)] why: String }
        let lost = |e: ureq::Error| Refusal::Unreachable(match e {
            ureq::Error::Timeout(_) => "it took too long to answer.".into(),
            ureq::Error::HostNotFound => "there is no network, or no such address.".into(),
            e => format!("{e}."),
        });
        let mut request = self.agent.post(format!("{}/v1/{path}", self.at.url.trim_end_matches('/')))
            .header("X-Cowork-Token", &self.at.token)
            .header("Content-Type", "application/json");
        if let Some(token) = token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        let mut answer = request.send(body.to_string()).map_err(lost)?;
        let status = answer.status().as_u16();
        let text = answer.body_mut().with_config().limit(32 * 1024 * 1024).read_to_string().map_err(lost)?;
        if status == 200 {
            return serde_json::from_str(&text).map_err(|_| Refusal::Unreachable("it answered something else.".into()));
        }
        Err(match serde_json::from_str::<Refused>(&text) {
            Ok(r) => match r.error.as_str() {
                "out" => Refusal::Out,
                "epoch" => Refusal::Epoch,
                "door" => Refusal::NoDoor,
                _ => Refusal::Said(r.why),
            },
            Err(_) => Refusal::Unreachable(format!("it answered {status}.")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_of_ones_own_is_named_in_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let name = |text: &str| { std::fs::write(dir.path().join("sync-server.json"), text).unwrap(); chosen(dir.path()) };
        assert_eq!(name(r#"{"url":"https://a.example","token":"t"}"#), Ok(Some(Where { url: "https://a.example".into(), token: "t".into() })));
        assert!(name(r#"{"url":"http://127.0.0.1:8787","token":"t"}"#).is_ok());
        assert!(name(r#"{"url":"http://a.example","token":"t"}"#).is_err(), "not in the clear");
        assert!(name("nonsense").is_err());
    }
}
