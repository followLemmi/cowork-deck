//! The relay a machine goes through where it cannot reach another directly (#575).
//!
//! Ours by default: a Cloudflare Durable Object that speaks iroh's relay protocol,
//! in `relay/` of the repository (ADR-0023). Where it is and the token it asks for
//! are given when the app is built, as `COWORK_RELAY_URL` and `COWORK_RELAY_TOKEN`,
//! so neither is in the source; a build without them goes through iroh's public
//! relays. `relay.json` in the config directory sets another relay, or the public
//! ones, over either.
//!
//! A relay of our own has no UDP side, so it cannot tell a machine its public
//! address, and without that address there is no direct path. [`learn_address`]
//! asks one of iroh's public relays for it, briefly: left in the list, iroh would
//! move its traffic there, as the prototype found.

use iroh::{Endpoint, RelayConfig, RelayUrl};
use serde::{Deserialize, Serialize};
use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// A relay that asks for a token, which a device must present with proof of its key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relay {
    pub url: String,
    pub token: String,
}

/// The relays a machine goes through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Relays {
    /// iroh's public ones: rate-limited, with no promise of uptime.
    Public,
    Ours(Relay),
}

/// What `relay.json` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// No file: the relay this build was given, or the public ones.
    BuiltIn,
    Public,
    Ours(Relay),
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Setting {
    Ours(Relay),
    Public { public: bool },
}

const FILE: &str = "relay.json";

/// How often the public address is asked for again. A network change in between
/// leaves the machine on the relay until then, not without a way.
const ASK_EVERY: Duration = Duration::from_secs(5 * 60);

impl Relay {
    /// Checked, so that a relay set by hand fails when it is set and not when a
    /// machine is next reached.
    pub fn new(url: &str, token: &str) -> Result<Relay, String> {
        let url = url.trim();
        let parsed: RelayUrl = url.parse().map_err(|_| format!("`{url}` is not a relay's address"))?;
        if !matches!(parsed.scheme(), "https" | "http") {
            return Err(format!("`{url}` is not a relay's address: it starts with https://"));
        }
        let token = token.trim();
        // It travels in a pairing ticket, after a colon and before an @.
        if token.is_empty() || !token.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err("a relay's token is letters, digits, - and _".into());
        }
        Ok(Relay { url: url.to_string(), token: token.to_string() })
    }

    pub fn url(&self) -> Result<RelayUrl, String> {
        self.url.parse().map_err(|_| format!("`{}` is not a relay's address", self.url))
    }

    /// How iroh is to use it: with the token, and with no UDP side to ask.
    pub fn config(&self) -> Result<RelayConfig, String> {
        Ok(RelayConfig::new(self.url()?, None).with_auth_token(self.token.clone()))
    }
}

/// The relay this build was given, if any.
pub fn built_in() -> Option<Relay> {
    let url = option_env!("COWORK_RELAY_URL")?;
    let token = option_env!("COWORK_RELAY_TOKEN")?;
    Relay::new(url, token).ok()
}

/// What `dir` says to use.
pub fn choice(dir: &Path) -> io::Result<Choice> {
    match std::fs::read(dir.join(FILE)) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(Setting::Ours(relay)) => Ok(Choice::Ours(relay)),
            Ok(Setting::Public { .. }) => Ok(Choice::Public),
            Err(e) => Err(io::Error::new(io::ErrorKind::InvalidData, format!("{FILE} says neither a relay nor public ({e})"))),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Choice::BuiltIn),
        Err(e) => Err(e),
    }
}

/// The relays of `dir`, with the build's own where nothing is set.
pub fn chosen(dir: &Path) -> io::Result<Relays> {
    Ok(match choice(dir)? {
        Choice::Ours(relay) => Relays::Ours(relay),
        Choice::Public => Relays::Public,
        Choice::BuiltIn => built_in().map_or(Relays::Public, Relays::Ours),
    })
}

/// Set what `dir` uses, from the next start of the daemon and the window.
pub fn choose(dir: &Path, choice: &Choice) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(FILE);
    let setting = match choice {
        Choice::BuiltIn => {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        Choice::Public => Setting::Public { public: true },
        Choice::Ours(relay) => Setting::Ours(relay.clone()),
    };
    std::fs::create_dir_all(dir)?;
    let text = serde_json::to_string_pretty(&setting).map_err(io::Error::other)?;
    crate::store::Store::write_atomic(&path, &text)?;
    // The token lets a device use the relay.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
}

/// Ask one of iroh's public relays for this machine's public address now and every
/// [`ASK_EVERY`] after, until the endpoint closes.
pub fn learn_address(ep: Endpoint) {
    tokio::spawn(async move {
        let mut known: Vec<SocketAddr> = vec![];
        while !ep.is_closed() {
            match ask_address(&ep).await {
                Ok(found) if !found.is_empty() => {
                    for gone in known.iter().filter(|a| !found.contains(a)) {
                        ep.remove_external_addr(gone).await;
                    }
                    for a in &found {
                        ep.add_external_addr(*a).await;
                    }
                    known = found;
                }
                // Kept as it was: an address that went stale costs a failed try, and
                // one that is still right is a direct path kept.
                Ok(_) => {}
                Err(e) => eprintln!("warning: could not learn this machine's public address ({e})"),
            }
            tokio::time::sleep(ASK_EVERY).await;
        }
    });
}

async fn ask_address(ep: &Endpoint) -> Result<Vec<SocketAddr>, String> {
    // Our relay first, so it is the home iroh keeps once the public one is gone.
    tokio::time::timeout(Duration::from_secs(20), ep.online()).await.map_err(|_| "our relay did not answer")?;
    let public = iroh::defaults::prod::default_eu_relay();
    let url = public.url.clone();
    let before: Vec<SocketAddr> = ep.addr().ip_addrs().copied().collect();
    ep.insert_relay(url.clone(), Arc::new(public)).await;
    ep.network_change().await; // asks at once instead of at the next check
    let mut found = vec![];
    let start = tokio::time::Instant::now();
    while found.is_empty() && start.elapsed() < Duration::from_secs(10) {
        tokio::time::sleep(Duration::from_millis(50)).await;
        found = ep.addr().ip_addrs().copied().filter(|a| !before.contains(a) && is_public(a)).collect();
    }
    ep.remove_relay(&url).await;
    Ok(found)
}

fn is_public(addr: &SocketAddr) -> bool {
    match addr.ip() {
        std::net::IpAddr::V4(ip) => !(ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified()),
        std::net::IpAddr::V6(ip) => !(ip.is_loopback() || ip.is_unspecified() || (ip.segments()[0] & 0xfe00) == 0xfc00 || (ip.segments()[0] & 0xffc0) == 0xfe80),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relay_is_checked_when_it_is_set() {
        assert!(Relay::new("https://relay.example.com", "abc_12-3").is_ok());
        assert!(Relay::new("relay.example.com", "abc").is_err());
        assert!(Relay::new("ftp://relay.example.com", "abc").is_err());
        assert!(Relay::new("https://relay.example.com", "").is_err());
        assert!(Relay::new("https://relay.example.com", "a:b@c").is_err());
    }

    #[test]
    fn the_file_overrides_the_build_and_its_absence_restores_it() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(choice(dir.path()).unwrap(), Choice::BuiltIn);
        assert_eq!(chosen(dir.path()).unwrap(), built_in().map_or(Relays::Public, Relays::Ours));

        let ours = Relay::new("https://relay.example.com", "t0ken").unwrap();
        choose(dir.path(), &Choice::Ours(ours.clone())).unwrap();
        assert_eq!(chosen(dir.path()).unwrap(), Relays::Ours(ours));
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.path().join(FILE)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        choose(dir.path(), &Choice::Public).unwrap();
        assert_eq!(chosen(dir.path()).unwrap(), Relays::Public);

        choose(dir.path(), &Choice::BuiltIn).unwrap();
        choose(dir.path(), &Choice::BuiltIn).unwrap();
        assert_eq!(choice(dir.path()).unwrap(), Choice::BuiltIn);
    }

    #[test]
    fn only_an_address_others_can_reach_is_offered() {
        let public = |s: &str| is_public(&s.parse().unwrap());
        assert!(public("203.0.113.7:5000") && public("[2001:db8::1]:5000"));
        assert!(!public("192.168.1.2:5000") && !public("10.0.0.1:1") && !public("127.0.0.1:1"));
        assert!(!public("[fe80::1]:1") && !public("[fd00::1]:1") && !public("[::1]:1"));
    }
}
