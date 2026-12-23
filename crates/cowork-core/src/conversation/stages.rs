//! An issue in Jira follows the work on it by itself, where a person said for its
//! project which states that means (#586). GitHub needs none of this: there an issue
//! is open until the pull request that names it is merged.

use super::plan::through;
use super::{lock, Conversations};
use crate::core::Core;
use crate::jira::ways::{Stage, Went};
use crate::work::Task;

/// How far the work is, or `None` before it begins.
fn stage_of(task: &Task) -> Option<Stage> {
    if task.planned.is_some() {
        return None;
    }
    Some(match task.pull.as_ref().map(|p| p.state.as_str()) {
        Some("MERGED") => Stage::Done,
        Some("OPEN") => Stage::Review,
        // One that was closed unmerged is worked on again.
        _ => Stage::Started,
    })
}

/// The site and the key of the issue it is the work of, if that is in Jira.
fn in_jira(task: &Task) -> Option<(String, String)> {
    Core::issue_at(task.issue.as_ref()?.url.as_deref()?).filter(|(_, key)| !key.contains('/'))
}

/// How a branch says whose work it is: by the key of its issue, or by its number.
pub(super) fn mark_of(url: &str) -> Option<String> {
    let (_, key) = Core::issue_at(url)?;
    match key.split_once('#') {
        Some((_, number)) => Some(number.to_string()),
        None => (!key.contains('/')).then_some(key),
    }
}

impl Conversations {
    /// What an agent is told of the key and the state of its issue. Nothing on GitHub.
    pub(super) fn told_of_state(&self, url: &str) -> Option<String> {
        let (site, key) = Core::issue_at(url).filter(|(_, key)| !key.contains('/'))?;
        let mut told = format!("Keep {key} in the branch's name whatever you call it, and in the title of the pull request: Jira links them to the issue by it.");
        if self.shared.core.jira.ways_at(&site, project(&key)).is_some() {
            told.push_str(&format!(" cowork-deck moves {key} to its next state as the work moves, so do not move it yourself."));
        }
        Some(told)
    }

    /// Move the issues of the tasks that got further, without waiting for it.
    pub fn move_issues_soon(&self) {
        let Some(all) = self.shared.all.get().and_then(std::sync::Weak::upgrade) else { return };
        std::thread::spawn(move || all.move_issues());
    }

    /// Put the issue of each task where its project says, once for each stage. What a
    /// person does to it after that is left alone. Asks Jira, and only about those that
    /// got further; where it does not answer they are asked about the next time.
    pub(super) fn move_issues(&self) {
        // Two at once would move one twice.
        let _one = lock(&self.shared.moving);
        let tasks = self.shared.tasks.list();
        for task in &tasks {
            let (Some(stage), Some((site, key))) = (stage_of(task), in_jira(task)) else { continue };
            // One that was over before anybody asked for this stays as it is.
            if task.stage == Some(stage) || (task.done_ms.is_some() && task.stage.is_none()) {
                continue;
            }
            let Some(ways) = self.shared.core.jira.ways_at(&site, project(&key)) else { continue };
            // Not done while another task is still at it.
            let same = |t: &&Task| t.id != task.id && in_jira(t).is_some_and(|(s, k)| s == site && k == key);
            if stage == Stage::Done && tasks.iter().filter(same).any(|t| !through(t)) {
                continue;
            }
            if let Some(to) = ways.at(stage) {
                let Some(account) = self.shared.core.account_at(&site, &key) else { continue };
                match self.shared.core.jira.go_to(&account, &key, to, stage) {
                    Ok(Went::To(state)) => self.note(&task.id, format!("{key} is now {state} in Jira.")),
                    Ok(Went::Was) => {}
                    Ok(Went::Not(why)) => self.note(&task.id, format!("{key} was not moved to {to}: {}.", why.trim_end_matches('.'))),
                    Err(_) => continue,
                }
            }
            if let Err(e) = self.shared.tasks.at_stage(&task.id, stage) {
                eprintln!("warning: how far task {} is could not be written down ({e})", task.id);
            }
        }
    }
}

/// The project a key is of.
fn project(key: &str) -> &str {
    key.rsplit_once('-').map_or("", |(p, _)| p)
}
