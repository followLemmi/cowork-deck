//! An issue in Jira follows the work on it by itself, where a person said for its
//! project which states that means (#586). GitHub needs little of this: there an issue
//! is open until the pull request that names it is merged. Only one of a session's
//! task is closed here where that did not do it: GitHub does so for the default branch
//! alone, and an agent may forget to name it (#741).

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

/// The issue on GitHub to close, if the task is merged and nobody was at it since.
fn to_close(task: &Task, all: &[Task]) -> Option<(String, String)> {
    let hub = |t: &Task| Core::issue_at(t.issue.as_ref()?.url.as_deref()?).filter(|(_, key)| key.contains('#'));
    let own = hub(task).filter(|_| stage_of(task) == Some(Stage::Done) && task.stage != Some(Stage::Done))?;
    let more = all.iter().any(|t| t.id != task.id && !through(t) && hub(t).as_ref() == Some(&own));
    (!more).then_some(own)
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
        let pooled: std::collections::HashSet<String> = self.shared.pools.all().into_iter().flat_map(|(_, p)| p.tasks).filter_map(|t| t.task).collect();
        for task in tasks.iter().filter(|t| pooled.contains(&t.id)) {
            let Some((site, key)) = to_close(task, &tasks) else { continue };
            let core = &self.shared.core;
            // Without an account that reaches it, it is asked about the next time.
            let Some(account) = core.account_at(&site, &key) else { continue };
            if !core.is_done(&site, &key) && core.hub(&account).and_then(|h| h.move_issue(&key, "completed")).is_err() {
                continue;
            }
            let _ = self.shared.tasks.at_stage(&task.id, Stage::Done);
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn task(id: &str, url: &str, state: &str) -> Task {
        serde_json::from_value(json!({
            "id": id, "title": id, "workspaceId": "a", "startedMs": 1, "doneMs": null, "chat": null,
            "copy": { "path": "/x", "inside": "", "branch": "b", "base": "main", "project": "/p", "checks": [] },
            "issue": { "id": "12", "title": "Coupon", "url": url },
            "pull": { "number": 1, "url": "u", "state": state, "head": "h", "checks": { "kind": "none" }, "conflicts": false, "heard": 0 },
        })).unwrap()
    }

    #[test]
    fn an_issue_on_github_is_closed_once_nobody_is_at_it_any_more() {
        let url = "https://github.com/o/r/issues/12";
        let (merged, open) = (task("1", url, "MERGED"), task("2", url, "OPEN"));
        let one = Some(("github.com".to_string(), "o/r#12".to_string()));
        assert_eq!(to_close(&merged, std::slice::from_ref(&merged)), one);
        assert_eq!(to_close(&merged, &[merged.clone(), task("3", url, "MERGED")]), one);
        assert_eq!(to_close(&merged, &[merged.clone(), open.clone()]), None, "another is at it");
        assert_eq!(to_close(&open, std::slice::from_ref(&open)), None);
        assert_eq!(to_close(&Task { stage: Some(Stage::Done), ..merged.clone() }, &[]), None, "it was done once, and a person may have opened it again");
        assert_eq!(to_close(&task("4", "https://acme.atlassian.net/browse/SHOP-7", "MERGED"), &[]), None);
    }
}
