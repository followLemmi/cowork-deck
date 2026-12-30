//! A project's rules: what its agents may do without asking, and which runtimes may
//! see its code (ADR-0027, ADR-0028). A project with none written down is strict:
//! everything below is asked about, and only Claude Code works on it.
//!
//! They are kept apart from the recipe because they answer another question. The
//! recipe says how the work is done, the rules say what a person must see first.

use super::profiles::Profile;
use crate::store::Store;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What happens when an agent is about to do one of these things.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Say {
    /// The person is asked first.
    #[default]
    Ask,
    /// It goes ahead.
    Allow,
}

/// The things a person approves in a task, unless the project says otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    Push,
    PullRequest,
    Merge,
    Database,
    Containers,
}

/// The runtimes there are, by the name the rules use and the one a person reads.
pub const RUNTIMES: &[(&str, &str)] = &[("claude", "Claude Code"), ("codex", "Codex")];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Rules {
    /// Its agents work by themselves, and ask only about what is grave
    /// (`conversation::trust`). What is below about pushing and the like is then not read.
    pub trusted: bool,
    /// What is merged goes to real users by itself, so merging is asked about.
    pub merging_releases: bool,
    pub push: Say,
    pub pull_request: Say,
    pub merge: Say,
    /// Migrations, and commands that may change a database.
    pub database: Say,
    pub containers: Say,
    /// Its agents may propose to start other sessions. A person approves each plan
    /// either way; without this they are not given the means.
    pub sessions: bool,
    /// Its agents may use the tabs of its browser. They ask about each site that is not
    /// this machine's own either way (`browser::hands`).
    pub browser: bool,
    /// The runtimes that may work on the project, and so see its code.
    pub runtimes: Vec<String>,
    /// The model servers its code may be sent to besides those runtimes' own, as
    /// [`Profile::sends_to`] names them.
    pub endpoints: Vec<String>,
}

impl Default for Rules {
    fn default() -> Rules {
        Rules {
            trusted: false,
            merging_releases: false,
            push: Say::Ask,
            pull_request: Say::Ask,
            merge: Say::Ask,
            database: Say::Ask,
            containers: Say::Ask,
            sessions: false,
            browser: false,
            runtimes: vec!["claude".into()],
            endpoints: Vec::new(),
        }
    }
}

impl Rules {
    pub fn allows(&self, approval: Approval) -> bool {
        let say = match approval {
            Approval::Push => self.push,
            Approval::PullRequest => self.pull_request,
            Approval::Merge => self.merge,
            Approval::Database => self.database,
            Approval::Containers => self.containers,
        };
        say == Say::Allow
    }

    /// Why a runtime may not start on the project with this profile, naming the rule, if
    /// it may not.
    pub fn refuses(&self, runtime: &str, profile: Option<&Profile>) -> Option<String> {
        if self.runtimes.iter().any(|r| r == runtime) {
            let profile = profile?;
            let to = profile.sends_to().into_iter().find(|to| !self.endpoints.contains(to))?;
            return Some(format!("The rules of this project do not let its code go to {to}, which the profile {} uses. They are on the project's page.", profile.name));
        }
        let name = RUNTIMES.iter().find(|(id, _)| *id == runtime).map_or(runtime, |(_, name)| name);
        Some(format!("The rules of this project do not let {name} work on it. They are on the project's page."))
    }

    /// The same, and nothing let go ahead that `other` asks about: for a session that
    /// one of another project started.
    pub fn within(mut self, other: &Rules) -> Rules {
        let stricter = |a: &mut Say, b: Say| if b == Say::Ask { *a = Say::Ask };
        stricter(&mut self.push, other.push);
        stricter(&mut self.pull_request, other.pull_request);
        stricter(&mut self.merge, other.merge);
        stricter(&mut self.database, other.database);
        stricter(&mut self.containers, other.containers);
        self.browser &= other.browser;
        self.trusted &= other.trusted;
        self.merging_releases |= other.merging_releases;
        self
    }

    /// Only runtimes there are, each once.
    fn tidy(mut self) -> Rules {
        self.runtimes.retain(|r| RUNTIMES.iter().any(|(id, _)| id == r));
        let mut seen = Vec::new();
        self.runtimes.retain(|r| if seen.contains(r) { false } else { seen.push(r.clone()); true });
        self.endpoints.sort();
        self.endpoints.dedup();
        self
    }
}

/// What a client is told: the rules, and whether they were written down.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Read {
    pub rules: Rules,
    pub saved: bool,
    /// Every runtime there is, as `[id, name]`, for the person to choose from.
    pub runtimes: Vec<(String, String)>,
    /// Every model server that a profile here sends code to, with the profiles' names.
    pub endpoints: Vec<(String, Vec<String>)>,
}

pub struct AllRules {
    dir: PathBuf,
}

impl AllRules {
    pub fn open(dir: PathBuf) -> AllRules {
        AllRules { dir }
    }

    fn path(&self, workspace_id: &str) -> Result<PathBuf, String> {
        // It names a file.
        if workspace_id.is_empty() || !workspace_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err("there is no such workspace".into());
        }
        Ok(self.dir.join(format!("{workspace_id}.json")))
    }

    fn saved(&self, workspace_id: &str) -> Option<Rules> {
        let text = std::fs::read_to_string(self.path(workspace_id).ok()?).ok()?;
        serde_json::from_str::<Rules>(&text)
            .inspect_err(|e| eprintln!("warning: could not read the rules of {workspace_id} ({e})"))
            .ok()
            .map(Rules::tidy)
    }

    /// The project's rules, or the strict ones. One that cannot be read is strict too.
    pub fn get(&self, workspace_id: &str) -> Rules {
        self.saved(workspace_id).unwrap_or_default()
    }

    pub fn read(&self, workspace_id: &str, profiles: &[Profile]) -> Read {
        let mut endpoints = std::collections::BTreeMap::<String, Vec<String>>::new();
        for p in profiles {
            p.sends_to().into_iter().for_each(|to| endpoints.entry(to).or_default().push(p.name.clone()));
        }
        let saved = self.saved(workspace_id);
        Read {
            saved: saved.is_some(),
            rules: saved.unwrap_or_default(),
            runtimes: RUNTIMES.iter().map(|(id, name)| (id.to_string(), name.to_string())).collect(),
            endpoints: endpoints.into_iter().collect(),
        }
    }

    pub fn save(&self, workspace_id: &str, rules: Rules) -> Result<Rules, String> {
        let path = self.path(workspace_id)?;
        let rules = rules.tidy();
        std::fs::create_dir_all(&self.dir)
            .and_then(|()| Store::write_atomic(&path, &serde_json::to_string_pretty(&rules)?))
            .map_err(|e| format!("could not write the rules down ({e})"))?;
        Ok(rules)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_with_no_rules_asks_about_everything_and_has_claude_code() {
        let dir = tempfile::tempdir().unwrap();
        let all = AllRules::open(dir.path().to_path_buf());
        let rules = all.get("w");
        for a in [Approval::Push, Approval::PullRequest, Approval::Merge, Approval::Database, Approval::Containers] {
            assert!(!rules.allows(a));
        }
        assert_eq!(rules.refuses("claude", None), None);
        assert!(!all.read("w", &[]).saved);
    }

    #[test]
    fn saved_rules_are_kept_and_name_themselves_when_they_refuse() {
        let dir = tempfile::tempdir().unwrap();
        let all = AllRules::open(dir.path().to_path_buf());
        let rules = Rules { push: Say::Allow, runtimes: vec!["nobody".into(), "claude".into(), "claude".into()], ..Rules::default() };
        assert_eq!(all.save("w", rules).unwrap().runtimes, ["claude"]);
        assert!(all.get("w").allows(Approval::Push));
        assert!(!all.get("w").allows(Approval::Merge));
        all.save("w", Rules { runtimes: vec![], ..Rules::default() }).unwrap();
        let why = all.get("w").refuses("claude", None).unwrap();
        assert!(why.contains("do not let Claude Code work on it"), "{why}");
        let far = Profile { name: "Router".into(), endpoint: Some("https://openrouter.ai/api".into()), ..Profile::default() };
        let why = Rules::default().refuses("claude", Some(&far)).unwrap();
        assert!(why.contains("do not let its code go to openrouter.ai, which the profile Router uses"), "{why}");
        let open = Rules { endpoints: vec!["openrouter.ai".into()], ..Rules::default() };
        assert_eq!(open.refuses("claude", Some(&far)), None);
        assert!(open.refuses("codex", Some(&far)).unwrap().contains("Codex"));
        assert_eq!(all.read("w", &[far]).endpoints, [("openrouter.ai".to_string(), vec!["Router".to_string()])]);
        assert!(all.save("../x", Rules::default()).is_err());
    }

    #[test]
    fn rules_within_others_let_nothing_go_ahead_that_those_ask_about() {
        let free = Rules { push: Say::Allow, merge: Say::Allow, runtimes: vec!["codex".into()], ..Rules::default() };
        let other = Rules { push: Say::Allow, database: Say::Allow, ..Rules::default() };
        let both = free.clone().within(&other);
        assert_eq!((both.push, both.merge, both.database), (Say::Allow, Say::Ask, Say::Ask));
        assert_eq!(both.runtimes, free.runtimes, "who may see the code is its own project's to say");
        assert!(!serde_json::from_str::<Rules>("{}").unwrap().sessions, "written down before there was such a rule");
    }
}
