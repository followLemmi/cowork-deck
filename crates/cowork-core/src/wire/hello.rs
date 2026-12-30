//! The greeting, and refusing a far end that speaks something else (#283).
//!
//! # What is promised between versions
//!
//! **Two ends work together when their [`PROTOCOL`] numbers are equal, and never
//! otherwise.** The app's version is not compared: releases that do not change the
//! protocol go on talking to each other. A change that an older end would
//! misread, or a method or an event it would miss, raises the number.
//!
//! There is no range of supported numbers and no negotiation. One person updates
//! both machines, and "update that one" is an answer they can act on, where a
//! half-working pair reads as a bug.
//!
//! The greeting itself is outside that promise, because it is what the promise is
//! checked with. It is always the magic, a length, and a JSON object with
//! `protocol` and `version` in it. Everything else in the object may change.

use crate::core::platform::HostPlatform;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const PROTOCOL: u32 = 1;

/// Sent before anything else, so a far end that is not a deck at all is told apart
/// from one that is out of date. Over `ssh` that is an ordinary mishap: a shell
/// profile that prints a welcome writes it into this stream.
pub(crate) const MAGIC: &[u8; 12] = b"cowork-deck\n";

/// Far more than a greeting needs, and little enough to wait for from a stranger.
const MAX_GREETING: usize = 64 * 1024;

/// How long a far end may take to greet. A connection that never speaks must not
/// be held open for ever by the side that is listening.
const PATIENCE: Duration = Duration::from_secs(10);

/// What one end says about itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    /// The release it is from, to be shown to a person.
    pub version: String,
    /// Where the core runs. A client needs it before it draws anything that names
    /// a key or a path; a client does not say its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<HostPlatform>,
}

impl Hello {
    pub fn client(version: &str) -> Hello {
        Hello { protocol: PROTOCOL, version: version.into(), platform: None }
    }
    pub fn core(version: &str) -> Hello {
        let platform = Some(crate::core::platform::host_platform());
        Hello { protocol: PROTOCOL, version: version.into(), platform }
    }
}

/// Why two ends did not get as far as talking. Each is a different thing to go and
/// fix, which is why it is not one sentence.
#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    /// The far end is something else, or prints something before the greeting.
    NotADeck,
    /// Nothing was said for [`PATIENCE`].
    Silent,
    /// The stream closed or failed during the greeting.
    Gone(String),
    /// Both are decks, of versions that do not work together.
    Version { ours: (u32, String), theirs: (u32, String) },
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::NotADeck => f.write_str(
                "The other side did not answer as cowork-deck. If it is reached over ssh, \
                 check that its shell profile prints nothing.",
            ),
            Refused::Silent => f.write_str("The other side accepted the connection and said nothing."),
            Refused::Gone(why) => write!(f, "The connection closed before it was established: {why}."),
            Refused::Version { ours, theirs } => {
                let older = if ours.0 < theirs.0 { "this side" } else { "the other side" };
                write!(
                    f,
                    "The two sides are of versions that do not work together: {} here \
                     (protocol {}), {} there (protocol {}). Update {older}.",
                    ours.1, ours.0, theirs.1, theirs.0,
                )
            }
        }
    }
}

impl std::error::Error for Refused {}

impl From<std::io::Error> for Refused {
    fn from(e: std::io::Error) -> Refused {
        Refused::Gone(e.to_string())
    }
}

/// Say who we are, hear who they are, and refuse a pair that does not match.
///
/// Both ends run this same function and both reach the same verdict, so the one
/// that refuses does not have to explain itself: the other already has the two
/// numbers. They write before they read, so neither waits for the other to begin.
pub async fn exchange<S>(stream: &mut S, ours: &Hello) -> Result<Hello, Refused>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    tokio::time::timeout(PATIENCE, async {
        let json = json!(ours).to_string();
        stream.write_all(MAGIC).await?;
        stream.write_all(&(json.len() as u32).to_be_bytes()).await?;
        stream.write_all(json.as_bytes()).await?;
        stream.flush().await?;
        read(stream, ours).await
    })
    .await
    .unwrap_or(Err(Refused::Silent))
}

async fn read<S: AsyncRead + Unpin>(stream: &mut S, ours: &Hello) -> Result<Hello, Refused> {
    // Byte by byte, so the first wrong one is the end of it: a stranger that says
    // five bytes and waits is not a deck, and need not be waited for.
    for expected in MAGIC {
        if stream.read_u8().await? != *expected {
            return Err(Refused::NotADeck);
        }
    }
    let len = stream.read_u32().await? as usize;
    if len > MAX_GREETING {
        return Err(Refused::NotADeck);
    }
    let mut json = vec![0; len];
    stream.read_exact(&mut json).await?;

    // The number before the rest. A greeting from another version may carry a
    // `platform` this one cannot read, and that must come out as "update", not as
    // "not a deck".
    let json: Value = serde_json::from_slice(&json).map_err(|_| Refused::NotADeck)?;
    let protocol = json["protocol"].as_u64().ok_or(Refused::NotADeck)? as u32;
    if protocol != ours.protocol {
        let version = json["version"].as_str().unwrap_or("an unknown version").to_string();
        return Err(Refused::Version {
            ours: (ours.protocol, ours.version.clone()),
            theirs: (protocol, version),
        });
    }
    serde_json::from_value(json).map_err(|_| Refused::NotADeck)
}
