//! The tasks conversations work on: begun, finished and removed, with whoever is at
//! work in their copies. The copies are [`crate::work`]'s.

use super::model::Body;
use super::{failed, lock, process, Conversation, Conversations};
use crate::gh_pr::ChecksSummary;
use crate::model::SessionState;
use crate::wire::message::WireError;
use crate::work::copy::Standing;
use crate::work::actions;
use crate::work::recipe::Recipe;
use crate::work::{files, look, watch, Issue, Task};
use std::path::Path;
use std::sync::Arc;

/// Whose files are meant: a task's copy, or the folder of a project.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(untagged)]
pub enum Whose {
    Task { task: String },
    #[serde(rename_all = "camelCase")]
    Project { workspace_id: String },
}

impl Conversations {
    pub fn tasks(&self) -> Vec<Task> {
        self.shared.tasks.list()
    }

    /// The open issues in a workspace's tracker, which a task can be begun from.
    /// Asks the tracker, `gh` for one on GitHub.
    pub fn issues(&self, workspace_id: &str) -> Result<Vec<Issue>, WireError> {
        let cards = self.shared.core.tasks_list(workspace_id.to_string(), None).map_err(failed)?;
        Ok(cards.into_iter().filter(|c| c.resolved.is_none()).map(|c| issue_of(&c)).collect())
    }

    pub fn look_at_task(&self, id: &str) -> Result<Standing, WireError> {
        self.shared.tasks.look(id).map_err(failed)
    }

    pub fn changes_of(&self, id: &str) -> Result<crate::work::changes::Changes, WireError> {
        self.shared.tasks.changes(id).map_err(failed)
    }

    pub fn patch_of(&self, id: &str, path: &str, was: Option<&str>) -> Result<crate::work::changes::Patch, WireError> {
        self.shared.tasks.patch(id, path, was).map_err(failed)
    }

    /// The folder that is looked through: a project's or a task's.
    fn root_of(&self, of: &Whose) -> Result<std::path::PathBuf, WireError> {
        match of {
            Whose::Task { task } => self.shared.tasks.root(task).map_err(failed),
            Whose::Project { workspace_id } => Ok(self.folder(workspace_id)?.into()),
        }
    }

    pub fn read_file(&self, of: &Whose, path: &str, was: Option<&str>) -> Result<files::Opened, WireError> {
        files::read(&self.root_of(of)?, path, was).map_err(failed)
    }

    pub fn write_file(&self, of: &Whose, path: &str, text: &str, from: &str) -> Result<files::Written, WireError> {
        match of {
            Whose::Task { task } => self.shared.tasks.write_file(task, path, text, from),
            Whose::Project { .. } => files::write(&self.root_of(of)?, path, text, from),
        }.map_err(failed)
    }

    pub fn list_folder(&self, of: &Whose, path: &str) -> Result<look::Listing, WireError> {
        look::list(&self.root_of(of)?, path).map_err(failed)
    }

    pub fn find_files(&self, of: &Whose, sought: &str) -> Result<look::Names, WireError> {
        look::find(&self.root_of(of)?, sought).map_err(failed)
    }

    pub fn search_files(&self, of: &Whose, sought: &str, word: bool) -> Result<look::Places, WireError> {
        look::search(&self.root_of(of)?, sought, word).map_err(failed)
    }

    pub fn find_definition(&self, of: &Whose, path: &str, name: &str) -> Result<look::Declared, WireError> {
        look::declared(&self.root_of(of)?, path, name).map_err(failed)
    }

    /// Set a task down as done and delete its copy, or leave the copy if it holds what
    /// is not committed. The next message takes the task up again.
    pub fn finish_task(&self, id: &str) -> Result<Standing, WireError> {
        let folders = self.shared.tasks.get(id).map(|t| vec![t.copy.path]).unwrap_or_default();
        let done = self.shared.tasks.finish(id, || self.put_away(id, false)).map_err(failed);
        if done.as_ref().is_ok_and(|left| !left.here) {
            // They ran on what is gone. Docker's, and nothing waits for it.
            let task = id.to_string();
            std::thread::spawn(move || super::containers::remove(&task, &folders));
        }
        (self.shared.listed)();
        if done.is_ok() {
            self.note_when_done(id);
        }
        done
    }

    /// Forget a task with its conversations and its copy. See [`crate::work::Tasks::remove`].
    pub fn remove_task(&self, id: &str, meant: bool) -> Result<(), WireError> {
        let folders: Vec<String> = self.on_task(id).iter().map(|c| lock(&c.state).meta.cwd.clone()).collect();
        self.shared.tasks.remove(id, meant, || self.put_away(id, true)).map_err(failed)?;
        // Docker's, and nothing waits for it.
        let task = id.to_string();
        std::thread::spawn(move || super::containers::remove(&task, &folders));
        for c in self.on_task(id) {
            self.forget(&c.session())?;
        }
        Ok(())
    }

    /// The recipe a person saved for a workspace, or one drafted from its folder for
    /// them to correct, which is not run until they save it.
    pub fn recipe(&self, workspace_id: &str) -> Result<Saved, WireError> {
        if let Some(recipe) = self.shared.recipes.get(workspace_id) {
            return Ok(Saved { recipe, saved: true });
        }
        let folder = self.folder(workspace_id)?;
        Ok(Saved { recipe: crate::work::recipe::draft(Path::new(&folder)), saved: false })
    }

    /// A workspace's rules, the strict ones if none were saved.
    pub fn rules(&self, workspace_id: &str) -> Result<crate::work::rules::Read, WireError> {
        self.folder(workspace_id)?;
        Ok(self.shared.rules.read(workspace_id, &self.shared.profiles.book().profiles))
    }

    /// Save a workspace's rules. They hold from the next thing an agent does, and what
    /// was asked about under the old ones and is not under these goes ahead.
    pub fn save_rules(&self, workspace_id: &str, rules: crate::work::rules::Rules) -> Result<crate::work::rules::Read, WireError> {
        self.folder(workspace_id)?;
        // Not those the runtime asks though we do not: the rules are not what those are about.
        let asked: Vec<_> = self.each().into_iter().flat_map(|c| {
            let ids = c.asked(false);
            ids.into_iter().map(move |id| (c.clone(), id))
        }).collect();
        self.shared.rules.save(workspace_id, rules).map_err(failed)?;
        for (c, id) in asked {
            if c.asked(true).contains(&id) {
                // It may have been answered meanwhile, which is as good.
                let _ = c.answer(&id, super::Reply { allow: true, ..Default::default() });
            }
        }
        Ok(self.shared.rules.read(workspace_id, &self.shared.profiles.book().profiles))
    }

    /// Save a workspace's recipe as the person has it, or forget it with `None`.
    pub fn save_recipe(&self, workspace_id: &str, recipe: Option<Recipe>) -> Result<(), WireError> {
        self.folder(workspace_id)?;
        self.shared.recipes.save(workspace_id, recipe).map_err(failed)
    }

    /// Every project's actions, with the last time each ran. One that cannot be read is
    /// told of on its own page.
    pub fn actions(&self) -> Vec<actions::Of> {
        let ids: Vec<String> = self.shared.core.store().workspaces().into_iter().map(|w| w.id).collect();
        ids.into_iter().filter_map(|id| Some(actions::Of { book: self.shared.actions.of(&id).ok()?, workspace_id: id })).collect()
    }

    /// Where an action of a project runs: its folder and each copy of it.
    pub fn places(&self, workspace_id: &str) -> Result<Vec<actions::Place>, WireError> {
        self.shared.actions.of(workspace_id).map_err(failed)?;
        let folder = self.folder(workspace_id)?;
        Ok(actions::places(Path::new(&folder), &self.shared.tasks.list()))
    }

    pub fn save_actions(&self, workspace_id: &str, all: Vec<actions::Action>) -> Result<(), WireError> {
        self.folder(workspace_id)?;
        self.shared.actions.save(workspace_id, all).map(drop).map_err(failed)
    }

    /// Run one everywhere, or in those `folders` of it.
    pub fn run_action(&self, workspace_id: &str, id: &str, folders: Option<Vec<String>>, tell: impl Fn() + Send + Sync + 'static) -> Result<(), WireError> {
        let mut places = self.places(workspace_id)?;
        if let Some(folders) = folders {
            places.retain(|p| folders.contains(&p.folder));
        }
        let (core, secrets, ws) = (self.shared.core.clone(), self.shared.secrets.clone(), workspace_id.to_string());
        let given = move || actions::Given { env: core.agent_env(Some(&ws)), secrets: Box::new(move |folder| secrets.values(&ws, folder)) };
        self.shared.actions.start(workspace_id, id, places, chrono::Utc::now().timestamp_millis(), given, tell).map_err(failed)
    }

    pub fn forget_actions(&self, workspace_id: &str) {
        self.shared.actions.forget(workspace_id);
    }

    pub fn stop_action(&self, workspace_id: &str, id: &str) {
        self.shared.actions.stop(workspace_id, id);
    }

    /// Look at the pull request of each task at work, or with one open, and say in
    /// it what changed. Merged is done. `fetch` is `gh pr list` for a task's branch.
    /// Calls no model, and what cannot be looked at now is looked at next time.
    pub fn watch_pulls(&self, fetch: &dyn Fn(&Task, &str) -> Result<String, String>) {
        let open = |t: &Task| t.pull.as_ref().is_some_and(|p| p.state == "OPEN");
        for task in self.tasks().into_iter().filter(|t| t.copy.base.is_some() && (t.done_ms.is_none() || open(t))) {
            // The agent names the branch, and may rename it.
            let branch = crate::work::copy::look(&task.copy).map_or_else(|_| task.copy.branch.clone(), |s| s.branch);
            let Ok(Some(pull)) = fetch(&task, &branch).and_then(|json| watch::read(&json)) else { continue };
            let over = match (task.pull.as_ref().map(|p| &p.checks), &pull.checks) {
                (Some(ChecksSummary::Running { .. }), ChecksSummary::Passed { .. }) if pull.state == "OPEN" => Some((pull.number, "passed")),
                (Some(ChecksSummary::Running { .. }), ChecksSummary::Failed { .. }) if pull.state == "OPEN" => Some((pull.number, "failed")),
                _ => None,
            };
            let mut waiting = None;
            for change in watch::compare(task.pull.as_ref(), &pull) {
                let (note, wants) = watch::about(&pull, &change);
                self.note(&task.id, note);
                waiting = wants.or(waiting);
            }
            let merged = pull.state == "MERGED";
            if self.shared.tasks.seen(&task.id, pull, waiting).is_err() {
                continue;
            }
            if let Some((number, how)) = over {
                self.checks_over(&task.id, number, how);
            }
            // One of a pool is put away with the pool's others, below.
            if merged && !self.task_merged(&task.id) && task.done_ms.is_none() {
                // Not while its agent is at work; then the next look tries again.
                let _ = self.finish_task(&task.id);
            }
            (self.shared.listed)();
        }
        self.move_issues();
        self.tidy_pools();
    }

    /// Say something in the conversation of a task.
    pub(super) fn note(&self, id: &str, text: String) {
        if let Some(c) = self.on_task(id).first() {
            c.with(|st| c.log(st).push(None, Body::Note { text }));
        }
    }

    pub(super) fn on_task(&self, id: &str) -> Vec<Arc<Conversation>> {
        let on = |c: &Arc<Conversation>| lock(&c.state).meta.work.as_ref().is_some_and(|w| w.task == id);
        self.each().into_iter().filter(on).collect()
    }

    /// End the processes of a task's conversations, so that nothing uses its copy. One
    /// at work is only stopped if `at_work` says so. Blocks until they are gone.
    pub(super) fn put_away(&self, id: &str, at_work: bool) -> Result<(), String> {
        let all = self.on_task(id);
        let busy = |c: &Arc<Conversation>| matches!(lock(&c.state).shown(), SessionState::Working | SessionState::WaitingInput);
        if !at_work && all.iter().any(busy) {
            return Err("The agent is still at work. Stop it first.".into());
        }
        let pids = all.iter().filter_map(|c| c.with(|st| {
            let pid = st.child.take().and_then(|c| c.pid);
            if st.turn {
                c.over(st, true, None);
            }
            c.log(st).cut_off(false);
            pid
        }));
        process::end(pids.collect());
        Ok(())
    }
}

/// A card as a task names it: its web address only if it has one.
pub(super) fn issue_of(card: &crate::tasks::model::Task) -> Issue {
    let url = card.path.starts_with("https://").then(|| card.path.clone());
    Issue { id: card.id.clone(), title: card.title.clone(), url }
}

/// Its pull request is merged, or it was set down as done.
pub(super) fn through(task: &Task) -> bool {
    task.done_ms.is_some() || task.pull.as_ref().is_some_and(|p| p.state == "MERGED")
}

/// How an issue is called: `#12` where it has a number, else as it is.
pub(super) fn issue_name(id: &str, path: &str) -> String {
    if path.starts_with("https://") && id.chars().all(|c| c.is_ascii_digit()) { format!("#{id}") } else { id.to_string() }
}

/// A recipe, and whether a person saved it or it is only a draft.
#[derive(Debug, serde::Serialize)]
pub struct Saved {
    pub recipe: Recipe,
    pub saved: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str, path: &str) -> crate::tasks::model::Task {
        serde_json::from_value(serde_json::json!({
            "id": id, "title": "Coupon", "kind": "task", "status": "todo", "project": "Shop",
            "created": "2026-12-21", "resolved": null, "origin": "human", "session": null,
            "body": "It drops.\n", "path": path, "damaged": null,
        }))
        .unwrap()
    }

    #[test]
    fn an_issue_is_called_by_its_number_where_it_has_one() {
        let gh = card("12", "https://github.com/o/r/issues/12");
        assert_eq!(issue_name(&gh.id, &gh.path), "#12");
        let jira = card("SHOP-7", "https://acme.atlassian.net/browse/SHOP-7");
        assert_eq!(issue_name(&jira.id, &jira.path), "SHOP-7");
        let file = card("coupon", "/home/me/cards/coupon.md");
        assert_eq!(issue_name(&file.id, &file.path), "coupon");
    }
}
