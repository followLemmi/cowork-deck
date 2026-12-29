//! Which model does what in a session (ADR-0035): a strong one leads, reviews and takes
//! what is hard, a middling one writes code, and a cheap one runs tests and looks things
//! up. The table is this machine's and the person can change it.
//!
//! It is for Claude, where a model has a name that stays the same. A project whose
//! profile names a model or another server keeps to that, for all of its agents.

use super::changes::Changes;
use super::profiles::Profile;
use crate::store::Store;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    /// Talks to the person, splits the work and sees it through.
    Lead,
    /// Reads what another one changed, and changes nothing.
    Review,
    /// Code that is hard, or that did not work out before.
    Hard,
    #[default]
    Code,
    /// Runs tests, measures and looks things up.
    Gather,
}

/// The model of each, by the name its command line takes. An empty one is whatever
/// Claude Code is set to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Table {
    pub lead: String,
    pub review: String,
    pub hard: String,
    pub code: String,
    pub gather: String,
}

impl Default for Table {
    fn default() -> Table {
        let [strong, middling, cheap] = ["opus", "sonnet", "haiku"].map(String::from);
        Table { lead: strong.clone(), review: strong.clone(), hard: strong, code: middling, gather: cheap }
    }
}

impl Table {
    pub fn of(&self, role: Role) -> &str {
        match role {
            Role::Lead => &self.lead,
            Role::Review => &self.review,
            Role::Hard => &self.hard,
            Role::Code => &self.code,
            Role::Gather => &self.gather,
        }
    }

    /// The profile an agent in this role is started with. What the person `chose` for it
    /// comes before the table and before the model its project has.
    pub fn apply(&self, role: Option<Role>, chosen: Option<&str>, runtime: &str, profile: Option<Profile>) -> Option<Profile> {
        if let Some(model) = chosen.filter(|_| choosable(runtime, profile.as_ref())) {
            return Some(Profile { model: Some(model.to_string()).filter(|m| !m.is_empty()), ..profile.unwrap_or_default() });
        }
        let Some(role) = role else { return profile };
        let model = self.of(role);
        let own = profile.as_ref().is_some_and(|p| p.model.is_some() || !p.sends_to().is_empty());
        if runtime != "claude" || own || model.is_empty() {
            return profile;
        }
        Some(Profile { model: Some(model.into()), ..profile.unwrap_or_default() })
    }
}

/// Whether an agent there can be given another of the models the person knows by name.
/// Another server than the provider's own has names of its own.
pub fn choosable(runtime: &str, profile: Option<&Profile>) -> bool {
    runtime == "claude" && profile.is_none_or(|p| p.sends_to().is_empty())
}

/// The name of a model as a person gave it. It is an argument of a command, and is not
/// to be read as another one.
pub fn named(model: &str) -> Result<String, String> {
    let model = model.trim().to_string();
    let good = model.chars().all(|c| c.is_ascii_alphanumeric() || "-._[]".contains(c)) && !model.starts_with('-');
    if good { Ok(model) } else { Err(format!("“{model}” is not the name of a model.")) }
}

pub struct Roles {
    path: PathBuf,
    table: Mutex<Table>,
}

impl Roles {
    pub fn open(path: PathBuf) -> Roles {
        let read = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok());
        Roles { path, table: Mutex::new(read.unwrap_or_default()) }
    }

    pub fn get(&self) -> Table {
        self.table.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn save(&self, table: Table) -> Result<Table, String> {
        let table = Table { lead: named(&table.lead)?, review: named(&table.review)?, hard: named(&table.hard)?, code: named(&table.code)?, gather: named(&table.gather)? };
        let body = serde_json::to_string_pretty(&table).map_err(|e| e.to_string())?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        Store::write_atomic(&self.path, &body).map_err(|e| e.to_string())?;
        *self.table.lock().unwrap_or_else(PoisonError::into_inner) = table.clone();
        Ok(table)
    }
}

/// How many changed lines make a change large.
const LARGE: u32 = 400;

/// Why a change is to be read by another agent before it is merged, if it is: by where it
/// is and how large. Tests, documents and what a tool wrote do not count.
pub fn risk(changes: &Changes) -> Option<String> {
    const KINDS: &[(&str, &[&str])] = &[
        ("money", &["payment", "payments", "pay", "billing", "invoice", "invoices", "checkout", "payout", "refund", "refunds", "subscription", "subscriptions", "stripe", "wallet"]),
        ("sign-in", &["auth", "authentication", "authorization", "oauth", "login", "signin", "signup", "password", "passwords", "permission", "permissions", "token", "tokens", "jwt", "secret", "secrets", "credential", "credentials", "crypto", "acl", "rbac"]),
        ("stored data", &["migration", "migrations", "migrate", "schema", "prisma"]),
    ];
    let minor = |words: &[String], path: &str| {
        let last = path.rsplit('/').next().unwrap_or(path);
        words.iter().any(|w| matches!(w.as_str(), "test" | "tests" | "spec" | "specs" | "fixtures" | "docs" | "snapshots" | "snap"))
            || last.ends_with(".md") || last.ends_with(".lock") || last.contains("-lock.") || last == "go.sum"
    };
    let mut lines = 0;
    for f in &changes.files {
        let words = words(&f.path);
        if minor(&words, &f.path) {
            continue;
        }
        let kind = KINDS.iter().find(|(_, of)| words.iter().any(|w| of.contains(&w.as_str())));
        let kind = kind.map(|(name, _)| *name).or_else(|| f.path.ends_with(".sql").then_some("stored data"));
        if let Some(kind) = kind {
            return Some(format!("it touches {kind} ({})", f.path));
        }
        lines += f.added + f.removed;
    }
    (lines > LARGE || changes.more > 0).then(|| format!("it is large ({lines} lines)"))
}

/// The words of a path, also those written together in `camelCase`.
fn words(path: &str) -> Vec<String> {
    let mut all = vec![String::new()];
    let mut before = ' ';
    for c in path.chars() {
        if !c.is_alphanumeric() || (c.is_uppercase() && before.is_lowercase()) {
            all.push(String::new());
        }
        if c.is_alphanumeric() {
            all.last_mut().expect("it has one").extend(c.to_lowercase());
        }
        before = c;
    }
    all.retain(|w| !w.is_empty());
    all
}

#[cfg(test)]
mod tests {
    use super::super::changes::{Changed, How};
    use super::*;

    fn changed(files: &[(&str, u32)]) -> Changes {
        let file = |(path, added): &(&str, u32)| Changed { path: path.to_string(), was: None, how: How::Changed, added: *added, removed: 0, binary: false, stamp: 0 };
        Changes { base: "b".into(), files: files.iter().map(file).collect(), more: 0 }
    }

    #[test]
    fn what_is_risky_is_told_by_where_it_is_and_how_large() {
        for (path, kind) in [("src/auth/form.ts", "sign-in"), ("src/LoginForm.tsx", "sign-in"), ("db/migrations/7.sql", "stored data"), ("api/refund_order.py", "money"), ("a/b.sql", "stored data")] {
            assert!(risk(&changed(&[("a.rs", 1), (path, 1)])).unwrap().contains(kind), "{path}");
        }
        for path in ["src/author.ts", "tests/auth/login.test.ts", "docs/auth.md", "src/payload.rs"] {
            assert_eq!(risk(&changed(&[(path, 5)])), None, "{path}");
        }
        assert!(risk(&changed(&[("a.rs", 300), ("b.rs", 101)])).unwrap().contains("401 lines"));
        assert_eq!(risk(&changed(&[("a.rs", 300), ("package-lock.json", 9000)])), None);
    }

    #[test]
    fn a_role_has_its_model_unless_the_project_has_one() {
        let table = Table::default();
        let model = |role, runtime, profile| table.apply(Some(role), None, runtime, profile).and_then(|p| p.model);
        assert_eq!(model(Role::Lead, "claude", None).as_deref(), Some("opus"));
        assert_eq!(model(Role::Code, "claude", Some(Profile::default())).as_deref(), Some("sonnet"));
        assert_eq!(model(Role::Gather, "claude", Some(Profile { model: Some("mine".into()), ..Profile::default() })).as_deref(), Some("mine"));
        assert_eq!(model(Role::Code, "claude", Some(Profile { endpoint: Some("https://else.where".into()), ..Profile::default() })), None);
        assert_eq!(model(Role::Code, "codex", None), None);
        assert_eq!(Table { code: String::new(), ..table.clone() }.apply(Some(Role::Code), None, "claude", None), None);
        // And what was chosen for the one session comes before both.
        let mine = Profile { model: Some("mine".into()), ..Profile::default() };
        let chose = |model, runtime, profile| table.apply(Some(Role::Lead), Some(model), runtime, profile).and_then(|p| p.model);
        assert_eq!(chose("sonnet", "claude", Some(mine.clone())).as_deref(), Some("sonnet"));
        assert_eq!(chose("", "claude", Some(mine)), None);
        assert_eq!(chose("sonnet", "codex", None), None);
        assert_eq!(chose("sonnet", "claude", Some(Profile { endpoint: Some("https://else.where".into()), ..Profile::default() })), None);
    }

    #[test]
    fn the_table_is_kept_and_takes_only_names() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in/roles.json");
        let roles = Roles::open(path.clone());
        assert!(roles.save(Table { code: "--dangerous".into(), ..Table::default() }).is_err());
        roles.save(Table { code: " fable ".into(), ..Table::default() }).unwrap();
        assert_eq!(Roles::open(path).get().code, "fable");
    }
}
