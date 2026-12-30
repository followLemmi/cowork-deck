//! Which other machines may connect, and the one-time code that adds one.
//!
//! The list is the whole of the trust: a key on it may do anything a person at this
//! machine may, a key off it is refused before a byte of the protocol is read. It is
//! only ever added to by a code that a person asked for here, and a code is good
//! once, for ten minutes, and for three wrong guesses.

use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a code is good for.
pub const CODE_LIFE: Duration = Duration::from_secs(10 * 60);
/// Wrong guesses a code survives. Forty bits against three tries is nothing to guess.
const TRIES: u8 = 3;
/// No 0, 1, I or O, so what is read aloud or off a phone is not misread. Thirty-two
/// of them, so a byte of randomness picks one without bias.
const LETTERS: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
/// A device's name is what it says it is called, so it is kept short.
const NAME: usize = 64;

/// A machine that may connect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    /// Its public key, as iroh writes it.
    pub id: String,
    /// What it called itself when it was paired.
    pub name: String,
    pub paired_ms: i64,
}

/// Why a code did not pair a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// None was asked for, or it was used, or too many wrong ones were tried.
    NoCode,
    Expired,
    Wrong,
}

impl Refused {
    pub fn says(self) -> &'static str {
        match self {
            Refused::NoCode => "this machine is not waiting for a device to pair; ask it for a new code",
            Refused::Expired => "the code has expired; ask the machine for a new one",
            Refused::Wrong => "that is not the code this machine showed",
        }
    }
}

struct Code {
    text: String,
    until: Instant,
    tries: u8,
}

pub struct Devices {
    path: PathBuf,
    list: Mutex<Vec<Device>>,
    code: Mutex<Option<Code>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Upper case with nothing but the letters, so `abcd-efgh` and `ABCD EFGH` are one code.
fn plain(code: &str) -> String {
    code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect()
}

/// A name another machine gave itself, fit to be shown.
pub(super) fn plain_name(name: &str) -> String {
    name.trim().chars().filter(|c| !c.is_control()).take(NAME).collect()
}

impl Devices {
    /// The list at `path`. A file that cannot be read is an error and not an empty
    /// list: the next pairing would write over whatever was in it.
    pub fn open(path: &Path) -> io::Result<Devices> {
        Ok(Devices { path: path.to_path_buf(), list: Mutex::new(read_list(path)?), code: Mutex::new(None) })
    }

    pub fn list(&self) -> Vec<Device> {
        lock(&self.list).clone()
    }

    pub fn knows(&self, id: &str) -> bool {
        lock(&self.list).iter().any(|d| d.id == id)
    }

    /// It calls itself `name` now. Whether that is news.
    pub fn rename(&self, id: &str, name: &str) -> io::Result<bool> {
        let name = plain_name(name);
        let mut list = lock(&self.list);
        let mut next = list.clone();
        let Some(device) = next.iter_mut().find(|d| d.id == id && !name.is_empty() && d.name != name) else { return Ok(false) };
        device.name = name;
        self.write(&next)?;
        *list = next;
        Ok(true)
    }

    /// Whether it was there.
    pub fn remove(&self, id: &str) -> io::Result<bool> {
        let mut list = lock(&self.list);
        let before = list.len();
        list.retain(|d| d.id != id);
        if list.len() == before {
            return Ok(false);
        }
        self.write(&list)?;
        Ok(true)
    }

    /// A new code, which replaces any earlier one: only the last one shown is good.
    pub fn new_code(&self, now: Instant) -> Result<String, String> {
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).map_err(|e| format!("no randomness for a code ({e})"))?;
        let text: String = random.iter().map(|b| LETTERS[usize::from(b % 32)] as char).collect();
        *lock(&self.code) = Some(Code { text: text.clone(), until: now + CODE_LIFE, tries: 0 });
        Ok(format!("{}-{}", &text[..4], &text[4..]))
    }

    /// Pair `id` by `code`. The code is used up by doing so.
    pub fn redeem(&self, code: &str, id: &str, name: &str, now: Instant) -> Result<Device, Refused> {
        let mut held = lock(&self.code);
        let Some(c) = held.as_mut() else { return Err(Refused::NoCode) };
        if now >= c.until {
            *held = None;
            return Err(Refused::Expired);
        }
        if plain(code) != c.text {
            c.tries += 1;
            if c.tries >= TRIES {
                *held = None;
            }
            return Err(Refused::Wrong);
        }
        *held = None;
        // A device that is not written down is not paired, whatever it was told.
        self.add(id, name).map_err(|e| {
            eprintln!("warning: could not keep the paired devices ({e})");
            Refused::NoCode
        })
    }

    /// Pair `id` with no code, for someone who is at this machine.
    pub fn add(&self, id: &str, name: &str) -> io::Result<Device> {
        let name = plain_name(name);
        let device = Device {
            id: id.to_string(),
            name: if name.is_empty() { "A device".into() } else { name },
            paired_ms: chrono::Utc::now().timestamp_millis(),
        };
        let mut list = lock(&self.list);
        // Paired again: the newer name, and the one entry.
        list.retain(|d| d.id != id);
        list.push(device.clone());
        if let Err(e) = self.write(&list) {
            list.retain(|d| d.id != id);
            return Err(e);
        }
        Ok(device)
    }

    fn write(&self, list: &[Device]) -> io::Result<()> {
        write_list(&self.path, list)
    }
}

/// A list of machines at `path`. One that cannot be read is an error and not an
/// empty list, or the next change would write over whatever was in it.
pub(super) fn read_list<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<Vec<T>> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

pub(super) fn write_list<T: serde::Serialize>(path: &Path, list: &[T]) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let text = serde_json::to_string_pretty(list).map_err(io::Error::other)?;
    crate::store::Store::write_atomic(&path.to_path_buf(), &text)?;
    // Whoever can write the list of devices can let a machine in.
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn devices() -> (tempfile::TempDir, Devices) {
        let dir = tempfile::tempdir().unwrap();
        let devices = Devices::open(&dir.path().join("devices.json")).unwrap();
        (dir, devices)
    }

    #[test]
    fn a_code_pairs_once_and_the_device_is_written_down() {
        let (dir, devices) = devices();
        let now = Instant::now();
        let code = devices.new_code(now).unwrap();
        assert!(code.len() == 9 && code.as_bytes()[4] == b'-', "{code}");
        assert!(!devices.knows("k1"));
        let said = code.to_lowercase().replace('-', " ");
        assert_eq!(devices.redeem(&said, "k1", " Laptop\n", now).unwrap().name, "Laptop");
        assert!(devices.knows("k1"));
        assert_eq!(devices.redeem(&code, "k2", "Phone", now), Err(Refused::NoCode), "it is used up");
        let again = Devices::open(&dir.path().join("devices.json")).unwrap();
        assert_eq!(again.list().iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["k1"]);
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.path().join("devices.json")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "only its owner may let a machine in");
    }

    #[test]
    fn a_code_expires_and_dies_of_wrong_guesses() {
        let (_dir, devices) = devices();
        let now = Instant::now();
        let code = devices.new_code(now).unwrap();
        assert_eq!(devices.redeem(&code, "k1", "x", now + CODE_LIFE), Err(Refused::Expired));
        assert_eq!(devices.redeem(&code, "k1", "x", now), Err(Refused::NoCode), "an expired one is gone");

        let code = devices.new_code(now).unwrap();
        assert_eq!(devices.redeem("AAAA-AAAA", "k1", "x", now), Err(Refused::Wrong));
        assert_eq!(devices.redeem("AAAA-AAAA", "k1", "x", now), Err(Refused::Wrong));
        assert_eq!(devices.redeem(&code, "k1", "x", now).map(|d| d.id), Ok("k1".into()), "two wrong ones are survived");

        let code = devices.new_code(now).unwrap();
        for _ in 0..3 {
            assert_eq!(devices.redeem("AAAA-AAAA", "k2", "x", now), Err(Refused::Wrong));
        }
        assert_eq!(devices.redeem(&code, "k2", "x", now), Err(Refused::NoCode), "the third wrong one ends it");
        assert!(!devices.knows("k2"));
    }

    #[test]
    fn only_the_last_code_shown_is_good() {
        let (_dir, devices) = devices();
        let now = Instant::now();
        let first = devices.new_code(now).unwrap();
        let second = devices.new_code(now).unwrap();
        assert_eq!(devices.redeem(&first, "k1", "x", now), Err(Refused::Wrong));
        assert!(devices.redeem(&second, "k1", "x", now).is_ok());
    }

    #[test]
    fn removing_one_keeps_the_others() {
        let (dir, devices) = devices();
        let now = Instant::now();
        for id in ["k1", "k2"] {
            let code = devices.new_code(now).unwrap();
            devices.redeem(&code, id, id, now).unwrap();
        }
        assert!(devices.remove("k1").unwrap());
        assert!(!devices.remove("k1").unwrap());
        let again = Devices::open(&dir.path().join("devices.json")).unwrap();
        assert!(!again.knows("k1") && again.knows("k2"));
    }

    #[test]
    fn a_list_that_cannot_be_read_is_not_taken_for_an_empty_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("devices.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert!(Devices::open(&path).is_err());
    }
}
