//! A person's own relay and sync server, which one line sets up on a machine.
//!
//! A release is built with neither (`relay/README.md`): what everyone downloads would
//! lead everyone to one person's servers. `npm run servers` puts both on a Cloudflare
//! account and prints the line. It holds the tokens, so it is passed on like a password
//! and is never read back out of a machine.

use crate::peer::relay::{self, Choice, Relay};
use crate::sync::cloud::{http, Member};
use base64::{prelude::BASE64_URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use std::path::Path;

const HEAD: &str = "cowork-servers:";

/// What the line says. Either may be missing, and then stays as it is.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Servers {
    pub relay: Option<Relay>,
    pub sync: Option<http::Where>,
}

impl Servers {
    pub fn read(line: &str) -> Result<Servers, String> {
        let not = || "This is not a line of `npm run servers`. It begins with cowork-servers:".to_string();
        let packed = line.trim().strip_prefix(HEAD).ok_or_else(not)?;
        let bytes = BASE64_URL_SAFE_NO_PAD.decode(packed).map_err(|_| "A part of the line is missing. Copy it whole.")?;
        let said: Servers = serde_json::from_slice(&bytes).map_err(|_| "A part of the line is missing. Copy it whole.")?;
        let relay = said.relay.map(|r| Relay::new(&r.url, &r.token)).transpose()?;
        let sync = said.sync.map(http::Where::checked).transpose()?;
        if relay.is_none() && sync.is_none() { Err(not()) } else { Ok(Servers { relay, sync }) }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum At {
    /// Of the person who set it here.
    Own,
    /// Given to this build.
    Built,
    /// iroh's public relays, and no sync server.
    Default,
}

/// Where one is, without its token.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct One {
    at: At,
    url: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Shown {
    relay: One,
    sync: One,
}

pub fn shown(dir: &Path) -> Result<Shown, String> {
    let built = |url: Option<String>| One { at: if url.is_some() { At::Built } else { At::Default }, url };
    Ok(Shown {
        relay: match relay::choice(dir).map_err(|e| e.to_string())? {
            Choice::Ours(r) => One { at: At::Own, url: Some(r.url) },
            Choice::Public => One { at: At::Default, url: None },
            Choice::BuiltIn => built(relay::built_in().map(|r| r.url)),
        },
        sync: match http::set(dir)? {
            Some(w) => One { at: At::Own, url: Some(w.url) },
            None => built(http::chosen(dir)?.map(|w| w.url)),
        },
    })
}

/// Use those of `line`, or with none what the build has. Whether the relay is another
/// one now, which counts from the next start.
pub fn save(dir: &Path, line: Option<&str>) -> Result<bool, String> {
    let said = line.map(Servers::read).transpose()?;
    let was = relay::chosen(dir).map_err(|e| e.to_string())?;
    let before = http::chosen(dir)?;
    let sync = match &said {
        Some(Servers { sync: None, .. }) => before.clone(),
        Some(Servers { sync, .. }) => sync.clone(),
        None => http::built_in(),
    };
    // What is synced lives on the server it was begun on.
    if sync != before && Member::load(dir)?.is_some() {
        return Err("The sync is on, and what it holds is on the server of now. Turn it off on the Sync page first.".into());
    }
    let failed = |e: std::io::Error| format!("It could not be saved: {e}.");
    match said {
        Some(Servers { relay, sync }) => {
            if let Some(relay) = relay { relay::choose(dir, &Choice::Ours(relay)).map_err(failed)?; }
            if sync.is_some() { http::choose(dir, sync.as_ref()).map_err(failed)?; }
        }
        None => {
            relay::choose(dir, &Choice::BuiltIn).map_err(failed)?;
            http::choose(dir, None).map_err(failed)?;
        }
    }
    Ok(relay::chosen(dir).map_err(|e| e.to_string())? != was)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(json: &str) -> String {
        format!("{HEAD}{}", BASE64_URL_SAFE_NO_PAD.encode(json))
    }
    const BOTH: &str = r#"{"relay":{"url":"https://r.example","token":"one"},"sync":{"url":"https://s.example","token":"two"}}"#;

    #[test]
    fn one_line_sets_both_and_can_be_taken_back() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert!(save(dir, Some(&format!(" {}\n", line(BOTH)))).unwrap(), "the relay is another one");
        let now = shown(dir).unwrap();
        assert_eq!((now.relay, now.sync), (One { at: At::Own, url: Some("https://r.example".into()) }, One { at: At::Own, url: Some("https://s.example".into()) }));
        assert!(!serde_json::to_string(&shown(dir).unwrap()).unwrap().contains("two"), "a token is not told");
        assert!(!save(dir, Some(&line(BOTH))).unwrap(), "it is the same relay");
        // One of them alone leaves the other.
        assert!(save(dir, Some(&line(r#"{"relay":{"url":"https://q.example","token":"one"}}"#))).unwrap());
        assert_eq!(http::chosen(dir).unwrap().unwrap().url, "https://s.example");
        save(dir, None).unwrap();
        assert_ne!(shown(dir).unwrap().relay.at, At::Own);
        assert_ne!(shown(dir).unwrap().sync.at, At::Own);
    }

    #[cfg(unix)]
    #[test]
    fn only_its_owner_reads_the_tokens() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        save(tmp.path(), Some(&line(BOTH))).unwrap();
        for file in ["relay.json", "sync-server.json"] {
            assert_eq!(std::fs::metadata(tmp.path().join(file)).unwrap().permissions().mode() & 0o777, 0o600, "{file}");
        }
    }

    #[test]
    fn a_line_that_is_not_one_changes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let cut = &line(BOTH)[..60];
        for bad in ["", "https://r.example", cut, &line("{}"), &line(r#"{"sync":{"url":"http://s.example","token":"t"}}"#), &line(r#"{"relay":{"url":"https://r.example","token":"a b"}}"#)] {
            assert!(save(tmp.path(), Some(bad)).is_err(), "{bad}");
        }
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    }
}
