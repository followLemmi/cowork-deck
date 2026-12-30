//! Where a secret is kept, which is a token of an account or a value a project's commands
//! need: the system's keychain, or, where there is none, a file only its owner can read
//! (ADR-0001). Which of the two it is, is said and not hidden.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

const SERVICE: &str = "cowork-deck";
/// As long as a person might need to unlock a keyring.
const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Held {
    Keychain,
    File,
}

/// A secret, which prints as nothing.
#[derive(Clone, PartialEq, Deserialize)]
pub struct Token(String);

impl Token {
    pub fn new(text: &str) -> Token {
        Token(text.trim().to_string())
    }

    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }

    pub(crate) fn reveal(&self) -> &str {
        self.0.trim()
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a token")
    }
}

/// The system's own keychain, or in a test whatever takes its place.
pub trait Keychain: Send + Sync {
    fn put(&self, id: &str, token: &Token) -> Result<(), String>;
    fn get(&self, id: &str) -> Result<Token, String>;
    fn forget(&self, id: &str) -> Result<(), String>;
}

pub struct System;

/// On a thread of its own: the keychain may ask the person something first, and its
/// client may not be run on a thread that already runs async work.
fn aside<T: Send + 'static>(f: impl FnOnce() -> keyring::Result<T> + Send + 'static) -> Result<T, String> {
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || _ = tell.send(f()));
    match told.recv_timeout(PATIENCE) {
        Ok(result) => result.map_err(|e| match e {
            keyring::Error::NoEntry => "it is not there any more".to_string(),
            // Whatever it is, without what was to be kept.
            keyring::Error::BadEncoding(_) => "what is there is no text".to_string(),
            e => e.to_string(),
        }),
        Err(_) => Err(format!("it did not answer within {} seconds; it may be locked", PATIENCE.as_secs())),
    }
}

impl Keychain for System {
    fn put(&self, id: &str, token: &Token) -> Result<(), String> {
        let (id, token) = (id.to_string(), token.clone());
        aside(move || keyring::Entry::new(SERVICE, &id)?.set_password(token.reveal()))
    }

    fn get(&self, id: &str) -> Result<Token, String> {
        let id = id.to_string();
        aside(move || keyring::Entry::new(SERVICE, &id)?.get_password()).map(|t| Token::new(&t))
    }

    fn forget(&self, id: &str) -> Result<(), String> {
        let id = id.to_string();
        aside(move || match keyring::Entry::new(SERVICE, &id)?.delete_credential() {
            Err(keyring::Error::NoEntry) => Ok(()),
            done => done,
        })
    }
}

pub struct Keep {
    keychain: Box<dyn Keychain>,
    /// The files for where there is no keychain.
    dir: PathBuf,
    /// What is kept here, to a person.
    what: &'static str,
}

impl Keep {
    pub fn new(keychain: Box<dyn Keychain>, dir: PathBuf, what: &'static str) -> Keep {
        Keep { keychain, dir, what }
    }

    /// Ids are made here, of letters and digits, so one names a file and no path.
    fn file(&self, id: &str) -> PathBuf {
        self.dir.join(id)
    }

    pub fn put(&self, id: &str, token: &Token) -> Result<Held, String> {
        if self.keychain.put(id, token).is_ok() {
            let _ = std::fs::remove_file(self.file(id));
            return Ok(Held::Keychain);
        }
        write_private(&self.dir, &self.file(id), token.reveal()).map_err(|e| format!("The {} could not be kept: {e}.", self.what))?;
        Ok(Held::File)
    }

    pub fn get(&self, id: &str, held: Held) -> Result<Token, String> {
        match held {
            Held::Keychain => self.keychain.get(id),
            Held::File => std::fs::read_to_string(self.file(id)).map(|t| Token::new(&t)).map_err(|e| e.to_string()),
        }
        .map_err(|why| format!("The {} could not be read from {}: {why}.", self.what, held.place()))
    }

    pub fn forget(&self, id: &str, held: Held) -> Result<(), String> {
        match held {
            Held::Keychain => self.keychain.forget(id),
            Held::File => match std::fs::remove_file(self.file(id)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            },
        }
        .map_err(|why| format!("The {} could not be removed from {}: {why}.", self.what, held.place()))
    }
}

impl Held {
    fn place(self) -> &'static str {
        match self {
            Held::Keychain => "the system's keychain",
            Held::File => "its file",
        }
    }
}

/// Private from the moment it exists, and whole or not there at all.
fn write_private(dir: &Path, path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let new = path.with_extension("new");
    let _ = std::fs::remove_file(&new);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&new, path)
}
