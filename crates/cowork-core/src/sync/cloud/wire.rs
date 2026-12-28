//! What a machine asks of the sync server, and what it answers. `cloud/src` in the
//! repository is the other end, and the tests of [`super::tests`] are run against it
//! as well as against [`super::fake`].
//!
//! Everything is a POST of JSON to `/v1/<what>/<id>/<operation>`.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// As many records as one request writes, and one answer to `changes` holds.
pub const AT_ONCE: usize = 100;
/// As much sealed text as one request writes, unless a single record is larger.
pub const LOAD: usize = 2_000_000;

/// Why it was not done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// It could not be asked, or was not itself.
    Unreachable(String),
    /// This machine is not in the vault any more, or the vault is gone.
    Out,
    /// There is a newer key, to be fetched first.
    Epoch,
    /// There is no such door, or it was closed.
    NoDoor,
    /// It said why, for a person.
    Said(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Unreachable(why) => write!(f, "The sync server could not be reached: {why}"),
            Refusal::Out => f.write_str("This machine is not in the sync any more."),
            Refusal::Epoch => f.write_str("The keys were changed on another machine. Try again."),
            Refusal::NoDoor => f.write_str("This code is not open any more, or was never given. Ask for a new one."),
            Refusal::Said(why) => f.write_str(why),
        }
    }
}

/// A server, over whatever carries the question.
pub trait Server: Send + Sync {
    /// `token` is the machine's own, where the vault is to know who asks.
    fn call(&self, path: &str, token: Option<&str>, body: Value) -> Result<Value, Refusal>;
}

/// One way into a vault, as the server keeps it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoorLeft {
    pub name: String,
    pub sealed: String,
    /// The word that lets a machine in. The server keeps its hash.
    pub admission: String,
    /// How long it is open. One without an end stays.
    pub seconds: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub version: u64,
    pub epoch: u32,
    pub sealed: String,
}

#[derive(Debug, Deserialize)]
pub struct Page {
    pub records: Vec<Record>,
    /// What to ask from next.
    pub cursor: u64,
    pub more: bool,
    pub epoch: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Write {
    pub id: String,
    /// The version it replaces, 0 for a record that is not there yet.
    pub expected: u64,
    pub epoch: u32,
    pub sealed: String,
}

/// A vault as one machine reaches it.
pub struct At<'a> {
    pub server: &'a dyn Server,
    pub vault: &'a str,
    pub token: &'a str,
}

fn read<T: DeserializeOwned>(answer: Value) -> Result<T, Refusal> {
    serde_json::from_value(answer).map_err(|_| Refusal::Unreachable("it answered something else.".into()))
}

impl At<'_> {
    fn ask(&self, what: &str, body: Value) -> Result<Value, Refusal> {
        self.server.call(&format!("vault/{}/{what}", self.vault), Some(self.token), body)
    }

    /// Make the vault, with this machine in it.
    pub fn create(&self, device: &str, door: &DoorLeft) -> Result<(), Refusal> {
        self.ask("create", json!({ "device": device, "door": door })).map(drop)
    }

    pub fn join(&self, device: &str, admission: &str) -> Result<(), Refusal> {
        self.ask("join", json!({ "device": device, "admission": admission })).map(drop)
    }

    pub fn leave_door(&self, door: &DoorLeft) -> Result<(), Refusal> {
        self.ask("door", json!({ "door": door })).map(drop)
    }

    pub fn changes(&self, since: u64) -> Result<Page, Refusal> {
        read(self.ask("changes", json!({ "since": since }))?)
    }

    /// Which of them were written. One that was not had another version by then.
    pub fn write(&self, records: &[Write]) -> Result<Vec<bool>, Refusal> {
        #[derive(Deserialize)]
        struct Written { written: Vec<bool> }
        let Written { written } = read(self.ask("write", json!({ "records": records }))?)?;
        if written.len() == records.len() { Ok(written) } else { Err(Refusal::Unreachable("it answered something else.".into())) }
    }

    /// Begin `epoch` with the machines that `boxes` has keys for, and no others.
    pub fn rotate(&self, epoch: u32, boxes: &std::collections::BTreeMap<String, String>, door: &DoorLeft) -> Result<(), Refusal> {
        self.ask("rotate", json!({ "epoch": epoch, "boxes": boxes, "door": door })).map(drop)
    }

    /// The newest keys, sealed to this machine.
    pub fn keys(&self) -> Result<String, Refusal> {
        #[derive(Deserialize)]
        struct Sealed { sealed: String }
        read::<Sealed>(self.ask("keys", json!({}))?).map(|k| k.sealed)
    }

    pub fn leave(&self) -> Result<(), Refusal> {
        self.ask("leave", json!({})).map(drop)
    }

    /// Delete the vault for every machine.
    pub fn erase(&self) -> Result<(), Refusal> {
        self.ask("erase", json!({})).map(drop)
    }
}

/// What lies at a door.
pub fn knock(server: &dyn Server, door: &str) -> Result<String, Refusal> {
    #[derive(Deserialize)]
    struct Sealed { sealed: String }
    read::<Sealed>(server.call(&format!("door/{door}/knock"), None, json!({}))?).map(|k| k.sealed)
}
