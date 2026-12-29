//! A project's secrets: variables for the commands the deck runs itself, which no session is
//! given (ADR-0036). The names and where each applies are in a file, the values in
//! [`crate::keep`].
//!
//! # Which one applies
//!
//! A project's own, or in its place the one of the working copy the command runs in. A copy is
//! known by its folder: a branch may be renamed under it, and a folder that is gone is a copy
//! that is gone. What was for that one stays listed until a person removes it.
//!
//! # What travels
//!
//! Nothing. The sync sends only what it names, and [`DIR`] and [`VALUES`] are not among it.

use crate::keep::{Held, Keep, Keychain, Token};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Under the config directory: what is known of each, and the values where there is no keychain.
pub const DIR: &str = "secrets";
pub const VALUES: &str = "secret-values";

/// A shorter one cannot be hidden in what a command prints without hiding much else.
const SHORTEST: usize = 4;
const LONGEST: usize = 16 * 1024;

/// What stands in the place of a value.
const DOTS: &str = "•••";

/// Variables with their values, for one command. Not to be printed.
pub type Values = Vec<(String, String)>;

/// Looks up what applies in a folder, or says why it cannot be read.
pub type Read<'a> = dyn Fn(&Path) -> Result<Values, String> + Send + Sync + 'a;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Secret {
    pub id: String,
    /// The variable.
    pub name: String,
    /// The copy it is for, by its folder. `None` for the whole project.
    #[serde(default)]
    pub folder: Option<String>,
    /// What that copy was called when this was written.
    #[serde(default)]
    pub copy: Option<String>,
    pub held: Held,
}

/// One, as the page is given it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    #[serde(flatten)]
    pub secret: Secret,
    /// The copy it is for is not there any more.
    pub gone: bool,
}

pub struct Secrets {
    dir: PathBuf,
    keep: Keep,
    changing: Mutex<()>,
    /// Values that were read, so that a keychain that asks does so once.
    read: Mutex<HashMap<String, Token>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Secrets {
    /// Those on record in the config directory `dir`.
    pub fn open(dir: &Path, keychain: Box<dyn Keychain>) -> Secrets {
        Secrets { dir: dir.join(DIR), keep: Keep::new(keychain, dir.join(VALUES), "secret"), changing: Mutex::default(), read: Mutex::default() }
    }

    fn path(&self, workspace: &str) -> Result<PathBuf, String> {
        // It names a file.
        if workspace.is_empty() || !workspace.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err("There is no such project.".into());
        }
        Ok(self.dir.join(format!("{workspace}.json")))
    }

    fn all(&self, workspace: &str) -> Result<Vec<Secret>, String> {
        match std::fs::read_to_string(self.path(workspace)?) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            read => read.map_err(|e| e.to_string()).and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
                .map_err(|e| format!("The project's secrets on record cannot be read: {e}.")),
        }
    }

    fn write(&self, workspace: &str, all: &[Secret]) -> Result<(), String> {
        let path = self.path(workspace)?;
        std::fs::create_dir_all(&self.dir)
            .and_then(|()| crate::store::Store::write_atomic(&path, &serde_json::to_string_pretty(all)?))
            .map_err(|e| format!("The secret could not be put on record: {e}."))
    }

    /// What there is, by name, and never a value.
    pub fn list(&self, workspace: &str) -> Result<Vec<Seen>, String> {
        let mut all = self.all(workspace)?;
        all.sort_by(|a, b| (&a.name, &a.folder).cmp(&(&b.name, &b.folder)));
        Ok(all.into_iter().map(|s| Seen { gone: s.folder.as_deref().is_some_and(|f| !Path::new(f).is_dir()), secret: s }).collect())
    }

    /// The names of what applies in `folder`.
    pub fn names(&self, workspace: &str, folder: &Path) -> Vec<String> {
        self.applying(workspace, folder).map(|all| all.into_keys().collect()).unwrap_or_default()
    }

    fn applying(&self, workspace: &str, folder: &Path) -> Result<BTreeMap<String, Secret>, String> {
        let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let here = real(folder);
        let mut found = BTreeMap::new();
        for s in self.all(workspace)? {
            let own = s.folder.as_deref().map(|f| real(f.as_ref()) == here);
            if own == Some(true) || (own.is_none() && !found.contains_key(&s.name)) {
                found.insert(s.name.clone(), s);
            }
        }
        Ok(found)
    }

    /// Have `name` be `value` in the project, or in one copy of it: its folder and what it is called.
    pub fn set(&self, workspace: &str, name: &str, copy: Option<(String, String)>, value: &Token) -> Result<(), String> {
        let name = name.trim();
        let good = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if name.is_empty() || !name.chars().all(good) || name.starts_with(|c: char| c.is_ascii_digit()) {
            return Err("The name of a variable has only letters, digits and _, and does not begin with a digit.".into());
        }
        let len = value.reveal().len();
        if value.reveal().chars().count() < SHORTEST {
            return Err(format!("A secret has at least {SHORTEST} characters. A shorter one cannot be hidden in what a command prints."));
        }
        if len > LONGEST || value.reveal().contains('\0') {
            return Err("This is not a value a variable can have.".into());
        }
        let _one = lock(&self.changing);
        let mut all = self.all(workspace)?;
        let folder = copy.as_ref().map(|(folder, _)| folder.clone());
        let had = all.iter().position(|s| s.name == name && s.folder == folder);
        let id = had.map_or_else(|| ulid::Ulid::generate().to_string(), |n| all[n].id.clone());
        let secret = Secret { held: self.keep.put(&id, value)?, id: id.clone(), name: name.into(), folder, copy: copy.map(|(_, name)| name) };
        match had {
            Some(n) => all[n] = secret.clone(),
            None => all.push(secret.clone()),
        }
        lock(&self.read).remove(&id);
        self.write(workspace, &all).inspect_err(|_| if had.is_none() { _ = self.keep.forget(&id, secret.held) })
    }

    pub fn remove(&self, workspace: &str, id: &str) -> Result<(), String> {
        let _one = lock(&self.changing);
        let mut all = self.all(workspace)?;
        let Some(at) = all.iter().position(|s| s.id == id) else { return Ok(()) };
        // The value first: one nobody can see is worse than a line that names nothing.
        self.keep.forget(id, all[at].held)?;
        lock(&self.read).remove(id);
        all.remove(at);
        self.write(workspace, &all)
    }

    /// Forget a project's.
    pub fn forget(&self, workspace: &str) {
        for s in self.all(workspace).unwrap_or_default() {
            if let Err(why) = self.remove(workspace, &s.id) {
                eprintln!("warning: a secret of a project that was removed is still there: {why}");
                return;
            }
        }
        _ = self.path(workspace).map(std::fs::remove_file);
    }

    /// What a command in `folder` is given. Blocks for as long as a keychain asks.
    pub fn values(&self, workspace: &str, folder: &Path) -> Result<Values, String> {
        self.applying(workspace, folder)?.into_values().map(|s| {
            let known = lock(&self.read).get(&s.id).cloned();
            let value = match known {
                Some(value) => value,
                None => {
                    let value = self.keep.get(&s.id, s.held).map_err(|why| format!("{}: {why}", s.name))?;
                    lock(&self.read).insert(s.id, value.clone());
                    value
                }
            };
            Ok((s.name, value.reveal().to_string()))
        }).collect()
    }
}

/// `text` with each value replaced, and each long enough line of one that has several.
pub fn hide(text: &str, values: &[(String, String)]) -> String {
    let lines = |v: &str| v.lines().map(str::trim).filter(|l| l.chars().count() >= 2 * SHORTEST).map(String::from).collect::<Vec<_>>();
    let mut all: Vec<String> = values.iter().flat_map(|(_, v)| std::iter::once(v.clone()).chain(lines(v))).filter(|v| !v.is_empty()).collect();
    // The longest first, or one that holds another would be left in part.
    all.sort_by_key(|v| std::cmp::Reverse(v.len()));
    all.dedup();
    all.iter().fold(text.to_string(), |text, v| if text.contains(v.as_str()) { text.replace(v.as_str(), DOTS) } else { text })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jira::tests::Pocket;
    use std::os::unix::fs::PermissionsExt;

    fn some(dir: &Path) -> Secrets {
        Secrets::open(dir, Box::new(Pocket::default()))
    }

    fn token(text: &str) -> Token {
        Token::new(text)
    }

    /// Every file under `dir` with what is in it.
    fn written(dir: &Path) -> Vec<(PathBuf, String)> {
        let mut all = Vec::new();
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().is_dir() { all.extend(written(&e.path())) } else { all.push((e.path(), std::fs::read_to_string(e.path()).unwrap())) }
        }
        all
    }

    #[test]
    fn a_copy_has_the_projects_unless_it_has_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("copy");
        std::fs::create_dir(&copy).unwrap();
        let all = some(dir.path());
        let at = Some((copy.to_string_lossy().into_owned(), "Guest checkout".to_string()));
        all.set("w", "DB_URL", at, &token("postgres://copy")).unwrap();
        all.set("w", "DB_URL", None, &token("postgres://project")).unwrap();
        all.set("w", "API_KEY", None, &token("key-of-all")).unwrap();
        let v = |folder: &Path| all.values("w", folder).unwrap();
        let is = |k: &str, v: &str| (k.to_string(), v.to_string());
        assert_eq!(v(&copy), [is("API_KEY", "key-of-all"), is("DB_URL", "postgres://copy")]);
        assert_eq!(v(dir.path()), [is("API_KEY", "key-of-all"), is("DB_URL", "postgres://project")]);
        assert!(all.values("other", &copy).unwrap().is_empty());

        // Its copy is gone, and it is still to be seen.
        std::fs::remove_dir(&copy).unwrap();
        let seen = all.list("w").unwrap();
        assert_eq!(seen.iter().map(|s| (s.secret.name.as_str(), s.gone)).collect::<Vec<_>>(), [("API_KEY", false), ("DB_URL", false), ("DB_URL", true)]);
        assert_eq!(seen[2].secret.copy.as_deref(), Some("Guest checkout"));
        all.remove("w", &seen[2].secret.id).unwrap();
        assert_eq!(all.list("w").unwrap().len(), 2);
    }

    #[test]
    fn a_new_value_takes_the_place_of_the_old() {
        let dir = tempfile::tempdir().unwrap();
        let all = some(dir.path());
        all.set("w", "KEY", None, &token("first")).unwrap();
        assert_eq!(all.values("w", dir.path()).unwrap()[0].1, "first");
        all.set("w", " KEY ", None, &token("second")).unwrap();
        assert_eq!(all.values("w", dir.path()).unwrap(), [("KEY".to_string(), "second".to_string())]);
        all.forget("w");
        assert!(all.list("w").unwrap().is_empty() && written(dir.path()).is_empty());
    }

    #[test]
    fn no_value_is_on_record_or_said() {
        let dir = tempfile::tempdir().unwrap();
        let all = some(dir.path());
        all.set("w", "KEY", None, &token("sesame-open")).unwrap();
        assert!(!written(dir.path()).is_empty() && written(dir.path()).iter().all(|(_, text)| !text.contains("sesame")));
        assert!(!serde_json::to_string(&all.list("w").unwrap()).unwrap().contains("sesame"));
        for (name, value) in [("KEY", "abc"), ("1KEY", "sesame-open"), ("A B", "sesame-open"), ("", "sesame-open"), ("KEY", "sesame\0open")] {
            let why = all.set("w", name, None, &token(value)).unwrap_err();
            assert!(!why.contains("sesame"), "{why}");
        }
    }

    #[test]
    fn without_a_keychain_only_its_owner_reads_it() {
        let dir = tempfile::tempdir().unwrap();
        let all = Secrets::open(dir.path(), Box::new(Pocket::absent()));
        all.set("w", "KEY", None, &token("sesame-open")).unwrap();
        assert_eq!(all.list("w").unwrap()[0].secret.held, Held::File);
        let file = std::fs::read_dir(dir.path().join(VALUES)).unwrap().next().unwrap().unwrap().path();
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(all.values("w", dir.path()).unwrap()[0].1, "sesame-open");
        // Neither of them is a file the sync sends.
        for (path, _) in written(dir.path()) {
            let path = path.strip_prefix(dir.path()).unwrap().to_str().unwrap().to_string();
            assert_eq!(crate::sync::cloud::files::kind(&path), None, "{path}");
        }
        std::fs::remove_file(file).unwrap();
        assert!(some(dir.path()).values("w", dir.path()).unwrap_err().starts_with("KEY: "));
    }

    #[test]
    fn values_are_hidden_in_what_is_printed() {
        let values = [("A".to_string(), "secret".to_string()), ("B".to_string(), "secret-longer".to_string()), ("C".to_string(), "-----BEGIN-----\nMIIabcdef\nok\n-----END-----".to_string())];
        assert_eq!(hide("x secret-longer, secret. MIIabcdef ok", &values), "x •••, •••. ••• ok");
        assert_eq!(hide("nothing here", &[]), "nothing here");
    }
}
