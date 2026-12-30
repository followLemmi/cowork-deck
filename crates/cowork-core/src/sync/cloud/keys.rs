//! The keys of a vault and what is done with them. ADR-0032 says what each is for;
//! this is the one place that encrypts and decrypts.

use base64::{prelude::BASE64_STANDARD, Engine};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use crypto_box::aead::OsRng;
use crypto_box::{PublicKey, SecretKey};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::io::{Read, Write};

/// Records are padded to a multiple of this, so a size says little.
const PAD: usize = 512;
const NONCE: usize = 24;

pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the system gives random bytes");
    bytes
}

pub fn hex(bytes: &[u8]) -> String {
    data_encoding::HEXLOWER.encode(bytes)
}

/// 32 bytes nobody else is to have. Written to the state file, and never by `{:?}`.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(pub [u8; 32]);

impl Key {
    pub fn fresh() -> Key {
        Key(random())
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(..)")
    }
}

impl Serialize for Key {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&BASE64_STANDARD.encode(self.0))
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Key, D::Error> {
        let bytes = BASE64_STANDARD.decode(String::deserialize(d)?).map_err(serde::de::Error::custom)?;
        bytes.try_into().map(Key).map_err(|_| serde::de::Error::custom("a key is 32 bytes"))
    }
}

/// Everything it takes to read and write a vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vault {
    pub id: String,
    names: Key,
    /// The key of each epoch, the first being epoch 1.
    epochs: Vec<Key>,
}

/// What a record says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    File(String),
    /// It was deleted, and is to go everywhere.
    Deleted,
    /// Its project does not travel any more. Every machine keeps what it has.
    Withdrawn,
}

/// A text longer than this is made smaller first.
const WORTH_PACKING: usize = 1024;
/// As much as a packed text may come to. More than any file that travels.
const UNPACKED: u64 = 8_000_000;

fn pack(text: &str) -> Vec<u8> {
    let mut out = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    out.write_all(text.as_bytes()).and_then(|()| out.finish()).expect("memory takes it")
}

fn unpack(bytes: &[u8]) -> Option<String> {
    let mut text = String::new();
    let read = flate2::read::DeflateDecoder::new(bytes).take(UNPACKED + 1).read_to_string(&mut text).ok()?;
    (read as u64 <= UNPACKED).then_some(text)
}

impl Vault {
    pub fn fresh() -> Vault {
        Vault { id: hex(&random::<16>()), names: Key::fresh(), epochs: vec![Key::fresh()] }
    }

    pub fn epoch(&self) -> u32 {
        self.epochs.len() as u32
    }

    /// The same vault with a key for the next epoch.
    pub fn next_epoch(&self) -> Vault {
        let mut next = self.clone();
        next.epochs.push(Key::fresh());
        next
    }

    /// Whether `next` is this vault some epochs later.
    pub fn becomes(&self, next: &Vault) -> bool {
        next.id == self.id && next.names == self.names && next.epochs.starts_with(&self.epochs)
    }

    pub fn record(&self, path: &str) -> String {
        hex(&blake3::keyed_hash(&self.names.0, path.as_bytes()).as_bytes()[..16])
    }

    /// What is authenticated beside the content. Each part has one length or an end.
    fn beside(&self, record: &str, version: u64, epoch: u32) -> Vec<u8> {
        format!("cowork-deck sync record 1\n{}\n{record}\n{version}\n{epoch}", self.id).into_bytes()
    }

    /// Seal what `path` says as `version` of its record, under the newest key.
    pub fn seal(&self, path: &str, said: &Said, version: u64) -> String {
        let small = match said {
            Said::File(text) if text.len() > WORTH_PACKING => Some(pack(text)),
            _ => None,
        };
        let (tag, text) = match (said, &small) {
            (Said::File(_), Some(small)) => (3, small.as_slice()),
            (Said::File(text), None) => (0, text.as_bytes()),
            (Said::Deleted, _) => (1, &[][..]),
            (Said::Withdrawn, _) => (2, &[][..]),
        };
        let mut plain = vec![tag];
        plain.extend((path.len() as u16).to_be_bytes());
        plain.extend(path.as_bytes());
        plain.extend(text);
        plain.push(0x80);
        plain.resize(plain.len().next_multiple_of(PAD), 0);

        let nonce = random::<NONCE>();
        let aad = self.beside(&self.record(path), version, self.epoch());
        let key = self.epochs.last().expect("a vault has a key");
        let sealed = XChaCha20Poly1305::new(&key.0.into())
            .encrypt(XNonce::from_slice(&nonce), Payload { msg: &plain, aad: &aad })
            .expect("a record fits in memory");
        BASE64_STANDARD.encode([nonce.as_slice(), &sealed].concat())
    }

    /// The path of a record and what it says, or nothing if it is not what this vault
    /// wrote as that record, version and epoch.
    pub fn open(&self, record: &str, version: u64, epoch: u32, sealed: &str) -> Option<(String, Said)> {
        let key = self.epochs.get(epoch.checked_sub(1)? as usize)?;
        let bytes = BASE64_STANDARD.decode(sealed).ok()?;
        let (nonce, sealed) = bytes.split_at_checked(NONCE)?;
        let aad = self.beside(record, version, epoch);
        let mut plain = XChaCha20Poly1305::new(&key.0.into())
            .decrypt(XNonce::from_slice(nonce), Payload { msg: sealed, aad: &aad })
            .ok()?;
        plain.truncate(plain.iter().rposition(|b| *b != 0)?);
        let (head, rest) = plain.split_at_checked(3)?;
        let (path, text) = rest.split_at_checked(u16::from_be_bytes([head[1], head[2]]) as usize)?;
        let path = String::from_utf8(path.to_vec()).ok()?;
        if self.record(&path) != record {
            return None;
        }
        let said = match head[0] {
            0 => Said::File(String::from_utf8(text.to_vec()).ok()?),
            1 => Said::Deleted,
            2 => Said::Withdrawn,
            3 => Said::File(unpack(text)?),
            _ => return None,
        };
        Some((path, said))
    }
}

/// The secret of a door into a vault: a code for one machine, or the recovery key.
#[derive(Clone, PartialEq, Eq)]
pub struct Door([u8; 16]);

impl Door {
    pub fn fresh() -> Door {
        Door(random())
    }

    /// What the server finds it by.
    pub fn name(&self) -> String {
        hex(&blake3::derive_key("cowork-deck sync door name 1", &self.0)[..16])
    }

    pub fn key(&self) -> SecretKey {
        SecretKey::from(blake3::derive_key("cowork-deck sync door key 1", &self.0))
    }

    fn check(&self) -> u8 {
        blake3::derive_key("cowork-deck sync door check 1", &self.0)[0]
    }

    /// As a person reads it, or nothing if it is mistyped.
    pub fn read(typed: &str) -> Option<Door> {
        let kept: String = typed.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| match c.to_ascii_uppercase() {
            // Not letters it is written with.
            '0' => 'O',
            '1' => 'I',
            '8' => 'B',
            c => c,
        }).collect();
        let bytes = data_encoding::BASE32_NOPAD.decode(kept.as_bytes()).ok()?;
        let (secret, check) = bytes.split_at_checked(16)?;
        let door = Door(secret.try_into().ok()?);
        (check == [door.check()]).then_some(door)
    }
}

impl fmt::Display for Door {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = data_encoding::BASE32_NOPAD.encode(&[self.0.as_slice(), &[self.check()]].concat());
        for (i, c) in text.chars().enumerate() {
            if i > 0 && i % 4 == 0 {
                f.write_str("-")?;
            }
            write!(f, "{c}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Door {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Door(..)")
    }
}

/// A key pair to have things sealed to.
pub fn box_of(key: &Key) -> SecretKey {
    SecretKey::from(key.0)
}

pub fn public(key: &SecretKey) -> String {
    BASE64_STANDARD.encode(key.public_key().as_bytes())
}

/// Seal `what` so that only the holder of `to`'s secret half can read it.
pub fn seal_to<T: Serialize>(to: &str, what: &T) -> Result<String, String> {
    let bad = || "a machine's key is damaged".to_string();
    let key: [u8; 32] = BASE64_STANDARD.decode(to).map_err(|_| bad())?.try_into().map_err(|_| bad())?;
    let plain = serde_json::to_vec(what).map_err(|e| e.to_string())?;
    let sealed = PublicKey::from(key).seal(&mut OsRng, &plain).map_err(|_| bad())?;
    Ok(BASE64_STANDARD.encode(sealed))
}

pub fn unseal<T: for<'de> Deserialize<'de>>(key: &SecretKey, sealed: &str) -> Option<T> {
    let plain = key.unseal(&BASE64_STANDARD.decode(sealed).ok()?).ok()?;
    serde_json::from_slice(&plain).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(text: &str) -> Said {
        Said::File(text.into())
    }

    #[test]
    fn what_is_sealed_opens_and_says_nothing_of_itself() {
        let vault = Vault::fresh();
        let path = "ws/Sessions/2026-12/имя.md";
        for said in [file("a note\0\n\u{80}"), file(""), file(&"слово\n".repeat(5000)), Said::Deleted, Said::Withdrawn] {
            let sealed = vault.seal(path, &said, 3);
            assert_eq!(vault.open(&vault.record(path), 3, 1, &sealed), Some((path.into(), said)));
        }
        let (a, b) = (vault.seal(path, &file("short"), 1), vault.seal(path, &file(&"long ".repeat(60)), 1));
        assert_eq!(a.len(), b.len(), "a size says little");
        assert!(vault.seal(path, &file(&"word ".repeat(100_000)), 1).len() < 10_000, "a long text is packed");
        assert_ne!(a, vault.seal(path, &file("short"), 1), "nor does the same text twice");
        let shown = format!("{vault:?}");
        assert!(!shown.contains(&BASE64_STANDARD.encode(vault.names.0)), "{shown}");
    }

    #[test]
    fn a_record_cannot_be_passed_off_as_another() {
        let vault = Vault::fresh();
        let (id, sealed) = (vault.record("a/Facts.md"), vault.seal("a/Facts.md", &file("x"), 2));
        assert_eq!(vault.open(&vault.record("b/Facts.md"), 2, 1, &sealed), None, "under another id");
        assert_eq!(vault.open(&id, 3, 1, &sealed), None, "as another version");
        assert_eq!(vault.next_epoch().open(&id, 2, 2, &sealed), None, "of another epoch");
        assert_eq!(vault.open(&id, 2, 0, &sealed), None);
        assert_eq!(Vault::fresh().open(&id, 2, 1, &sealed), None, "in another vault");
        let mut bytes = BASE64_STANDARD.decode(&sealed).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        assert_eq!(vault.open(&id, 2, 1, &BASE64_STANDARD.encode(bytes)), None, "changed");
        assert_eq!(vault.open(&id, 2, 1, "AAAA"), None, "cut short");
    }

    #[test]
    fn a_later_epoch_reads_what_came_before_and_not_the_other_way() {
        let old = Vault::fresh();
        let new = old.next_epoch();
        assert!(old.becomes(&new) && !new.becomes(&old) && !old.becomes(&Vault::fresh()));
        let id = old.record("plans.json");
        assert!(new.open(&id, 1, 1, &old.seal("plans.json", &file("x"), 1)).is_some());
        assert!(old.open(&id, 2, 2, &new.seal("plans.json", &file("x"), 2)).is_none());
    }

    #[test]
    fn a_code_is_read_as_people_type_it() {
        let door = Door::fresh();
        let shown = door.to_string();
        assert_eq!(shown.len(), 34, "{shown}");
        for typed in [shown.clone(), shown.to_lowercase(), shown.replace('-', " "), shown.replace('-', "").replace('O', "0").replace('I', "1").replace('B', "8")] {
            assert_eq!(Door::read(&typed), Some(door.clone()), "{typed}");
        }
        let other = if shown.starts_with('A') { "C" } else { "A" };
        assert_eq!(Door::read(&format!("{other}{}", &shown[1..])), None, "a letter is wrong");
        assert_eq!(Door::read(&shown[..30]), None);
        assert_eq!(Door::read(""), None);
        assert_ne!(door.name(), Door::fresh().name());
    }

    #[test]
    fn a_vault_is_handed_over_to_one_key() {
        let (door, vault) = (Door::fresh(), Vault::fresh());
        let sealed = seal_to(&public(&door.key()), &vault).unwrap();
        assert_eq!(unseal::<Vault>(&door.key(), &sealed), Some(vault));
        assert_eq!(unseal::<Vault>(&Door::fresh().key(), &sealed), None);
        assert!(seal_to("nonsense", &1).is_err());
    }
}
