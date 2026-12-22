//! A project's reviews, and how they went for a task (ADR-0027): what an agent with one
//! aim looks for in the changes before a pull request is offered. Who runs them is
//! `conversation::reviews`.
//!
//! Like the recipe they are the person's own, and never read from the repository.

use crate::store::Store;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

/// How many a project may have. Each reads the changes anew and costs as much.
const MOST: usize = 6;
/// How many findings of one review are kept, and how much of each is said.
const FINDINGS: usize = 40;
const SAID: usize = 2000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub name: String,
    /// The one thing it looks for.
    pub aim: String,
    /// The agent profile it runs with, which says the model. The project's usual one if
    /// there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

/// One preparation of a pull request: the checks, then each review in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Round {
    pub at_ms: i64,
    pub phase: Phase,
    /// Why it is held. Nothing if the person stopped it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    pub passes: Vec<Pass>,
    /// Who drives it. Another number means that somebody else took over.
    #[serde(default)]
    pub run: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Checking,
    Reviewing,
    /// It waits for the person, and can go on from where it is.
    Held,
    /// All is through, and the pull request was offered.
    Ready,
}

/// One review of a round.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pass {
    #[serde(flatten)]
    pub review: Review,
    pub state: State,
    /// The conversation it was done in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default)]
    pub findings: Vec<Finding>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Waiting,
    Reading,
    /// The task's agent sees to what is serious.
    Fixing,
    Done,
    Skipped,
    /// It said nothing that can be used.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub id: String,
    /// From the root of the repository.
    pub path: String,
    #[serde(default)]
    pub line: Option<u32>,
    /// That line as it was then, by which it is found again.
    #[serde(default)]
    pub code: String,
    pub text: String,
    #[serde(default)]
    pub serious: bool,
    /// The task's agent was asked to fix it, so it is not the person's to look at.
    #[serde(default)]
    pub asked: bool,
}

impl Round {
    pub fn going(&self) -> bool {
        matches!(self.phase, Phase::Checking | Phase::Reviewing)
    }
}

/// What a reviewer found, read from the last fenced block of `findings` in what it
/// said. `None` if there is none that can be read, which is not the same as nothing.
pub fn found(said: &str, copy: &Path) -> Option<Vec<Finding>> {
    #[derive(Deserialize)]
    struct Raw {
        #[serde(default)]
        path: String,
        #[serde(default)]
        line: Option<u32>,
        #[serde(default)]
        serious: bool,
        text: String,
    }
    let block = said.rsplit_once("```findings")?.1.split("```").next()?;
    let raw: Vec<Raw> = serde_json::from_str(block.trim()).ok()?;
    let root = copy.to_string_lossy();
    let one = |r: Raw| {
        let path = r.path.trim().strip_prefix(&*root).unwrap_or(r.path.trim()).trim_start_matches('/').trim_start_matches("./").to_string();
        let inside = !Path::new(&path).components().any(|c| c == Component::ParentDir);
        let line = r.line.filter(|&n| n > 0 && inside);
        let code = line.and_then(|n| std::fs::read_to_string(copy.join(&path)).ok()?.lines().nth(n as usize - 1).map(str::to_string));
        Finding {
            id: ulid::Ulid::generate().to_string(),
            path,
            // One that is not there is said of the file.
            line: line.filter(|_| code.is_some()),
            code: code.unwrap_or_default().chars().take(400).collect(),
            text: r.text.trim().chars().take(SAID).collect(),
            serious: r.serious,
            asked: false,
        }
    };
    Some(raw.into_iter().filter(|r| !r.text.trim().is_empty()).take(FINDINGS).map(one).collect())
}

pub struct AllReviews {
    dir: PathBuf,
}

impl AllReviews {
    pub fn open(dir: PathBuf) -> AllReviews {
        AllReviews { dir }
    }

    fn path(&self, workspace_id: &str) -> Result<PathBuf, String> {
        // It names a file.
        if workspace_id.is_empty() || !workspace_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err("there is no such workspace".into());
        }
        Ok(self.dir.join(format!("{workspace_id}.json")))
    }

    pub fn get(&self, workspace_id: &str) -> Vec<Review> {
        let read = |path: PathBuf| std::fs::read_to_string(path).ok();
        let Some(text) = self.path(workspace_id).ok().and_then(read) else { return Vec::new() };
        serde_json::from_str(&text)
            .inspect_err(|e| eprintln!("warning: could not read the reviews of {workspace_id} ({e})"))
            .unwrap_or_default()
    }

    pub fn save(&self, workspace_id: &str, reviews: Vec<Review>) -> Result<Vec<Review>, String> {
        let path = self.path(workspace_id)?;
        let tidy = |r: Review| Review {
            name: r.name.trim().chars().take(60).collect(),
            aim: r.aim.trim().to_string(),
            profile: r.profile.filter(|p| !p.is_empty()),
        };
        let reviews: Vec<Review> = reviews.into_iter().map(tidy).collect();
        if reviews.len() > MOST {
            return Err(format!("A project can have {MOST} reviews. Each reads all the changes anew."));
        }
        if reviews.iter().any(|r| r.name.is_empty() || r.aim.is_empty()) {
            return Err("Each review needs a name and one thing to look for.".into());
        }
        std::fs::create_dir_all(&self.dir)
            .and_then(|()| Store::write_atomic(&path, &serde_json::to_string_pretty(&reviews)?))
            .map_err(|e| format!("could not write the reviews down ({e})"))?;
        Ok(reviews)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_reviewer_found_is_read_with_the_line_it_is_about() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.rs"), "one\ntwo\n").unwrap();
        let said = format!("First:\n```findings\n[]\n```\nThen:\n```findings\n[{{\"path\":\"{}/a.rs\",\"line\":2,\"serious\":true,\"text\":\" Wrong. \"}},\
            {{\"path\":\"a.rs\",\"line\":9,\"text\":\"Late\"}},{{\"path\":\"../b\",\"line\":1,\"text\":\"Out\"}},{{\"text\":\" \"}}]\n```\n", dir.path().display());
        let all = found(&said, dir.path()).unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!((&*all[0].path, all[0].line, &*all[0].code, &*all[0].text, all[0].serious), ("a.rs", Some(2), "two", "Wrong.", true));
        assert_eq!((all[1].line, all[2].line), (None, None), "no such line, and nothing outside is read");
        assert_eq!(found("```findings\n[]\n```", dir.path()), Some(vec![]));
        assert_eq!(found("Nothing to say.", dir.path()), None);
        assert_eq!(found("```findings\nnone\n```", dir.path()), None);
    }

    #[test]
    fn reviews_are_kept_in_their_order_and_each_has_an_aim() {
        let dir = tempfile::tempdir().unwrap();
        let all = AllReviews::open(dir.path().join("reviews"));
        let one = |name: &str, aim: &str| Review { name: name.into(), aim: aim.into(), profile: Some(String::new()) };
        assert!(all.get("w").is_empty());
        all.save("w", vec![one(" B ", "b"), one("A", "a")]).unwrap();
        assert_eq!(all.get("w").iter().map(|r| (&*r.name, r.profile.clone())).collect::<Vec<_>>(), [("B", None), ("A", None)]);
        assert!(all.save("w", vec![one("A", " ")]).is_err());
        assert!(all.save("w", vec![one("A", "a"); MOST + 1]).is_err());
        assert!(all.save("../w", vec![]).is_err());
        all.save("w", vec![]).unwrap();
        assert!(all.get("w").is_empty());
    }
}
