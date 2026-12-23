//! Agent profiles: which runtime a project's agents run in, against which endpoint
//! and model, how freely they edit, and where their key is read from (ADR-0020).
//!
//! A profile holds no secret, and cannot be made to. Its key is a reference, either
//! a variable of the daemon's environment or a command that prints it, the way a
//! password manager or `secret-tool` does (ADR-0001: the deck does not keep what
//! another credential manager can hold for it). The key is read when an agent is
//! started, handed to that process alone, and never written down or said.
//!
//! The profiles belong to this machine and do not travel with sync: a command that
//! reads a key here may read nothing on the next machine.

use crate::store::Store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a command that prints a key may take, as long as one that asks the
/// person to unlock a keyring might.
const READING: Duration = Duration::from_secs(30);

/// How freely an agent works in its task's own copy. The deck's hook keeps to it, so it
/// is the same whatever the runtime, and what reaches beyond the copy is asked about
/// either way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Permissions {
    /// It asks before every edit, and every command not known to only read.
    Ask,
    /// It does what it needs there.
    #[default]
    Edits,
}

/// Where a key is read from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Source {
    /// A variable of the daemon's own environment.
    Variable { name: String },
    /// A command whose output is the key, run with `sh`.
    Command { line: String },
}

/// A key, by reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credential {
    /// The variable the agent finds it in.
    pub variable: String,
    pub from: Source,
}

/// A variable an agent is started with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Var {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Profile {
    /// Empty for one not saved yet.
    pub id: String,
    pub name: String,
    pub runtime: String,
    /// Where its model is served, when it is not the runtime's own.
    pub endpoint: Option<String>,
    /// The runtime's own choice when there is none.
    pub model: Option<String>,
    pub permissions: Permissions,
    pub env: Vec<Var>,
    /// The runtime's own login when there is none.
    pub credential: Option<Credential>,
}

impl Default for Profile {
    fn default() -> Profile {
        Profile {
            id: String::new(),
            name: String::new(),
            runtime: "claude".into(),
            endpoint: None,
            model: None,
            permissions: Permissions::Edits,
            env: Vec::new(),
            credential: None,
        }
    }
}

/// What is written down.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Book {
    pub profiles: Vec<Profile>,
    /// A workspace's profile, by its id.
    pub defaults: BTreeMap<String, String>,
}

/// Whether a value looks like a key someone meant to keep: one of the shapes the
/// providers issue. A profile with one in it is refused, so that a key pasted into
/// the wrong field is never written down.
fn secret(value: &str) -> bool {
    const SHAPES: &[&str] = &["sk-", "sk_", "ghp_", "gho_", "ghs_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "AKIA", "AIza", "eyJ"];
    value
        .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '=' | ':' | '/' | '?' | '&' | ','))
        .any(|word| word.len() >= 20 && SHAPES.iter().any(|s| word.starts_with(s)))
}

/// Whether a variable's name says it holds a key, so that its value belongs in the
/// profile's credential instead.
fn secret_name(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL"].iter().any(|w| name.contains(w))
}

fn variable(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Empty or blank as none.
fn some(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

const KEPT: &str = "It looks like a key, and a profile does not keep keys. Give it as the profile's key instead, which says where the key is read from.";

impl Profile {
    /// Where it sends a project's code to besides its runtime's own servers, in the words
    /// of a project's rules.
    pub fn sends_to(&self) -> Vec<String> {
        const CLOUDS: &[(&str, &str)] = &[("CLAUDE_CODE_USE_BEDROCK", "Amazon Bedrock"), ("CLAUDE_CODE_USE_VERTEX", "Google Vertex AI"), ("CLAUDE_CODE_USE_FOUNDRY", "Microsoft Foundry")];
        let host = |address: &str| {
            let rest = address.trim().split_once("://").map_or(address.trim(), |(_, rest)| rest);
            let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
            host.rsplit('@').next().unwrap_or_default().to_ascii_lowercase()
        };
        let set = |v: &&Var| !matches!(v.value.trim().to_ascii_lowercase().as_str(), "" | "0" | "false" | "no" | "off");
        let vars = self.env.iter().filter(set).filter_map(|v| {
            CLOUDS.iter().find(|(name, _)| *name == v.name).map(|(_, cloud)| cloud.to_string()).or_else(|| v.name.ends_with("_BASE_URL").then(|| host(&v.value)))
        });
        let mut all: Vec<String> = self.endpoint.iter().map(|e| host(e)).chain(vars).filter(|a| !a.is_empty()).collect();
        all.sort();
        all.dedup();
        all
    }

    /// Tidied, or why it cannot be kept.
    fn checked(mut self, runtimes: &[&str]) -> Result<Profile, String> {
        self.name = self.name.trim().to_string();
        self.endpoint = some(self.endpoint);
        self.model = some(self.model);
        if self.name.is_empty() {
            return Err("A profile needs a name.".into());
        }
        if !runtimes.contains(&self.runtime.as_str()) {
            return Err(format!("There is no runtime called {}.", self.runtime));
        }
        if let Some(endpoint) = &self.endpoint {
            let rest = endpoint.strip_prefix("https://").or_else(|| endpoint.strip_prefix("http://"));
            let Some(rest) = rest.filter(|r| !r.is_empty()) else {
                return Err("The endpoint is an address that starts with https://.".into());
            };
            if rest.split('/').next().is_some_and(|host| host.contains('@')) || rest.contains('?') {
                return Err("The endpoint is an address with no login or query in it. Give the key as the profile's key.".into());
            }
        }
        self.env.retain(|v| !v.name.trim().is_empty() || !v.value.is_empty());
        for var in &mut self.env {
            var.name = var.name.trim().to_string();
            if !variable(&var.name) {
                return Err(format!("{} is not the name of a variable.", var.name));
            }
            if secret_name(&var.name) {
                return Err(format!("{} sounds like it holds a key, and a profile does not keep keys. Give it as the profile's key instead.", var.name));
            }
        }
        if let Some(credential) = &mut self.credential {
            credential.variable = credential.variable.trim().to_string();
            if !variable(&credential.variable) {
                return Err(format!("{} is not the name of a variable.", credential.variable));
            }
            match &mut credential.from {
                Source::Variable { name } => {
                    *name = name.trim().to_string();
                    if !variable(name) {
                        return Err(format!("{name} is not the name of a variable."));
                    }
                }
                Source::Command { line } => {
                    *line = line.trim().to_string();
                    if line.is_empty() {
                        return Err("Say which command prints the key.".into());
                    }
                }
            }
        }
        let said = serde_json::to_string(&self).unwrap_or_default();
        if secret(&said) {
            return Err(KEPT.into());
        }
        Ok(self)
    }
}

/// Read a key where its reference says. Never says the key, even in why it failed.
pub fn read_key(credential: &Credential, path: Option<&str>) -> Result<String, String> {
    let key = match &credential.from {
        Source::Variable { name } => std::env::var(name)
            .map_err(|_| format!("there is no {name} in the background service's environment"))?,
        Source::Command { line } => run(line, path)?,
    };
    let key = key.trim().to_string();
    if key.is_empty() {
        return Err("it was empty".into());
    }
    Ok(key)
}

/// What a command prints on its standard output, with no word of what it said on
/// the other, which is how such commands tell what went wrong.
fn run(line: &str, path: Option<&str>) -> Result<String, String> {
    let mut sh = Command::new("sh");
    sh.args(["-c", line]).current_dir(std::env::temp_dir());
    if let Some(path) = path {
        sh.env("PATH", path);
    }
    sh.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = sh.spawn().map_err(|e| format!("its command could not be started ({e})"))?;
    let mut out = child.stdout.take().expect("it is a pipe");
    let mut err = child.stderr.take().expect("it is a pipe");
    let reading = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = out.read_to_string(&mut text);
        text
    });
    let complaining = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = err.read_to_string(&mut text);
        text
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() >= READING => break None,
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => break None,
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    let text = reading.join().unwrap_or_default();
    let complaint = complaining.join().unwrap_or_default();
    let said = complaint.lines().map(str::trim).find(|l| !l.is_empty() && !secret(l)).map(|l| l.chars().take(200).collect::<String>());
    match status {
        Some(status) if status.success() => Ok(text),
        Some(status) => Err(match said {
            Some(said) => format!("its command failed: {said}"),
            None => format!("its command ended with {}", status.code().unwrap_or(-1)),
        }),
        None => Err(format!("its command took longer than {} seconds", READING.as_secs())),
    }
}

pub struct Profiles {
    path: PathBuf,
    /// One change at a time, from reading the file to writing it.
    changing: Mutex<()>,
}

impl Profiles {
    pub fn open(path: PathBuf) -> Profiles {
        Profiles { path, changing: Mutex::new(()) }
    }

    pub fn book(&self) -> Book {
        let Ok(text) = std::fs::read_to_string(&self.path) else { return Book::default() };
        serde_json::from_str(&text)
            .inspect_err(|e| eprintln!("warning: could not read the agent profiles ({e})"))
            .unwrap_or_default()
    }

    fn write(&self, book: &Book) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("could not write the profiles down ({e})"))?;
        }
        let text = serde_json::to_string_pretty(book).map_err(|e| e.to_string())?;
        Store::write_atomic(&self.path, &text).map_err(|e| format!("could not write the profiles down ({e})"))
    }

    fn change<T>(&self, how: impl FnOnce(&mut Book) -> Result<T, String>) -> Result<T, String> {
        let _changing = self.changing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut book = self.book();
        let done = how(&mut book)?;
        self.write(&book)?;
        Ok(done)
    }

    /// The workspace's profile, if it has one that is still there.
    pub fn of(&self, workspace_id: &str) -> Option<Profile> {
        let book = self.book();
        let id = book.defaults.get(workspace_id)?;
        book.profiles.into_iter().find(|p| &p.id == id)
    }

    /// A new one when it has no id, or the one with its id, changed.
    pub fn save(&self, profile: Profile, runtimes: &[&str]) -> Result<Profile, String> {
        let mut profile = profile.checked(runtimes)?;
        self.change(|book| {
            if profile.id.is_empty() {
                profile.id = ulid::Ulid::generate().to_string();
                book.profiles.push(profile.clone());
            } else {
                let Some(at) = book.profiles.iter_mut().find(|p| p.id == profile.id) else {
                    return Err("There is no such profile any more.".into());
                };
                *at = profile.clone();
            }
            Ok(profile)
        })
    }

    /// And every workspace that used it goes back to the runtime's own settings.
    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.change(|book| {
            book.profiles.retain(|p| p.id != id);
            book.defaults.retain(|_, p| p != id);
            Ok(())
        })
    }

    /// `None` for the runtime's own settings.
    pub fn set_default(&self, workspace_id: &str, id: Option<&str>) -> Result<(), String> {
        self.change(|book| {
            match id {
                Some(id) if !book.profiles.iter().any(|p| p.id == id) => return Err("There is no such profile any more.".into()),
                Some(id) => book.defaults.insert(workspace_id.to_string(), id.to_string()),
                None => book.defaults.remove(workspace_id),
            };
            Ok(())
        })
    }
}

/// Where the profiles are kept, under the config directory.
pub fn path(dir: &Path) -> PathBuf {
    dir.join("profiles.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_says_where_it_sends_the_code_however_it_is_told_to() {
        let var = |name: &str, value: &str| Var { name: name.into(), value: value.into() };
        let own = Profile { env: vec![var("CLAUDE_CODE_USE_BEDROCK", "0"), var("HTTP_TIMEOUT", "5")], ..Profile::default() };
        assert!(own.sends_to().is_empty());
        let env = vec![var("ANTHROPIC_BASE_URL", "http://me@LAN:8080/v1"), var("CLAUDE_CODE_USE_VERTEX", "1")];
        let far = Profile { endpoint: Some("https://OpenRouter.ai/api".into()), env, ..Profile::default() };
        assert_eq!(far.sends_to(), ["Google Vertex AI", "lan:8080", "openrouter.ai"]);
    }

    const KEY: &str = "sk-ant-api03-Zx8vQ2mN7pL4kR9tY6wE1uI3oP5aS0dF";

    fn profiles() -> (tempfile::TempDir, Profiles) {
        let dir = tempfile::tempdir().unwrap();
        let profiles = Profiles::open(path(dir.path()));
        (dir, profiles)
    }

    fn keyed(from: Source) -> Profile {
        Profile {
            name: "Work".into(),
            endpoint: Some("https://llm.example.com/v1".into()),
            model: Some("claude-sonnet-5-5".into()),
            permissions: Permissions::Edits,
            env: vec![Var { name: "HTTPS_PROXY".into(), value: "http://proxy:3128".into() }],
            credential: Some(Credential { variable: "ANTHROPIC_API_KEY".into(), from }),
            ..Profile::default()
        }
    }

    #[test]
    fn profiles_are_made_changed_chosen_and_removed() {
        let (_dir, all) = profiles();
        let made = all.save(keyed(Source::Variable { name: "WORK_KEY".into() }), &["claude"]).unwrap();
        assert!(!made.id.is_empty());
        assert_eq!(all.of("w"), None);
        all.set_default("w", Some(&made.id)).unwrap();
        assert_eq!(all.of("w").unwrap().name, "Work");

        let changed = all.save(Profile { name: "  Home ".into(), model: Some(" ".into()), ..made.clone() }, &["claude"]).unwrap();
        assert_eq!((changed.name.as_str(), changed.model), ("Home", None));
        assert_eq!(all.book().profiles.len(), 1);
        assert_eq!(all.of("w").unwrap().name, "Home");

        assert!(all.set_default("w", Some("nothing")).is_err());
        all.remove(&made.id).unwrap();
        assert_eq!(all.of("w"), None);
        assert!(all.book().defaults.is_empty());
        assert!(all.save(Profile { id: made.id, ..keyed(Source::Variable { name: "K".into() }) }, &["claude"]).is_err());
    }

    #[test]
    fn a_profile_that_cannot_be_used_is_not_kept() {
        let (_dir, all) = profiles();
        let refused = |profile: Profile| all.save(profile, &["claude"]).unwrap_err();
        assert!(refused(Profile::default()).contains("needs a name"));
        assert!(refused(Profile { name: "x".into(), runtime: "nothing".into(), ..Profile::default() }).contains("no runtime"));
        for endpoint in ["llm.example.com", "https://", "https://me:pw@llm.example.com", "https://llm.example.com/?key=1"] {
            refused(Profile { name: "x".into(), endpoint: Some(endpoint.into()), ..Profile::default() });
        }
        refused(Profile { name: "x".into(), env: vec![Var { name: "1X".into(), value: "y".into() }], ..Profile::default() });
        refused(keyed(Source::Command { line: " ".into() }));
        assert!(all.book().profiles.is_empty());
    }

    /// The point of the whole module: wherever a key is put, it is not written down,
    /// and the file it would be written to does not travel.
    #[test]
    fn no_key_reaches_the_file_or_sync() {
        let (dir, all) = profiles();
        let pasted = [
            Profile { model: Some(KEY.into()), ..keyed(Source::Variable { name: "K".into() }) },
            Profile { endpoint: Some(format!("https://llm.example.com/{KEY}")), ..keyed(Source::Variable { name: "K".into() }) },
            Profile { env: vec![Var { name: "ANTHROPIC_API_KEY".into(), value: "anything".into() }], ..keyed(Source::Variable { name: "K".into() }) },
            Profile { env: vec![Var { name: "EXTRA".into(), value: KEY.into() }], ..keyed(Source::Variable { name: "K".into() }) },
            keyed(Source::Command { line: format!("echo {KEY}") }),
            keyed(Source::Variable { name: KEY.replace('-', "_") }),
            Profile { name: format!("Mine {KEY}"), ..keyed(Source::Variable { name: "K".into() }) },
        ];
        for profile in pasted {
            let why = all.save(profile.clone(), &["claude"]).unwrap_err();
            assert!(!why.contains(KEY), "{why}");
        }

        // A reference that reads the key keeps only the reference.
        let kept = all.save(keyed(Source::Command { line: "secret-tool lookup service llm".into() }), &["claude"]).unwrap();
        all.set_default("w", Some(&kept.id)).unwrap();
        let written = std::fs::read_to_string(path(dir.path())).unwrap();
        assert!(!written.contains("sk-"), "{written}");
        assert!(written.contains("secret-tool lookup service llm"));

        let ignore = crate::sync::manifest::gitignore();
        let travels = ignore.lines().filter_map(|l| l.strip_prefix('!')).any(|p| p.contains("profiles"));
        assert!(!travels, "the profiles are this machine's own:\n{ignore}");
        assert!(ignore.lines().any(|l| l == "*"), "and the sync ignores what it does not name");
    }

    #[test]
    fn a_key_is_read_where_it_says_and_never_said() {
        let echo = Credential { variable: "K".into(), from: Source::Command { line: format!("printf ' {KEY}\\n'") } };
        assert_eq!(read_key(&echo, None).unwrap(), KEY);

        let failing = Credential { variable: "K".into(), from: Source::Command { line: format!("echo {KEY}; echo {KEY} >&2; echo locked >&2; exit 3") } };
        let why = read_key(&failing, None).unwrap_err();
        assert!(!why.contains(KEY), "{why}");
        assert!(why.contains("locked"), "{why}");

        let empty = Credential { variable: "K".into(), from: Source::Command { line: "true".into() } };
        assert_eq!(read_key(&empty, None).unwrap_err(), "it was empty");

        let missing = Credential { variable: "K".into(), from: Source::Variable { name: "COWORK_NO_SUCH_KEY_HERE".into() } };
        assert!(read_key(&missing, None).unwrap_err().contains("COWORK_NO_SUCH_KEY_HERE"));
    }
}
