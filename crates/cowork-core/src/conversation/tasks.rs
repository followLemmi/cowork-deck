//! The tasks conversations work on: begun, finished and removed, with whoever is at
//! work in their copies. The copies are [`crate::work`]'s.

use super::model::Body;
use super::{failed, lock, process, Beginning, Conversation, Conversations, Listed, Work, Words};
use crate::model::SessionState;
use crate::wire::message::WireError;
use crate::work::copy::Standing;
use crate::work::recipe::Recipe;
use crate::work::{files, look, watch, Checked, Issue, Joined, Task};
use std::path::Path;
use std::sync::Arc;

/// How much of a chat a task is told, from its end. Some ten thousand tokens.
const CARRIED: usize = 32 * 1024;

const FROM_ISSUE: &str = "This task is the work of an issue in the project's tracker. What it says:";

const ABOUT_ISSUE: &str = "The person wants to talk about an issue in their tracker. What it says:";

const FROM_CHAT: &str = "This task comes out of a chat the person had with an agent. That agent could change \
    nothing; you can. What was said in it, oldest first:";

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

    /// Begin a task in a workspace, or out of a chat and then in the chat's. The chat
    /// stays as it is. With `issue`, the work of that issue in the workspace's
    /// tracker, which the task is named after and the agent is told. Runs git.
    pub fn start_task(&self, workspace_id: Option<String>, chat: Option<String>, issue: Option<String>, words: Words) -> Result<Listed, WireError> {
        self.start_task_from(workspace_id, chat, issue, None, words)
    }

    /// The same, where `jira` may name the account an issue is read by, of GitHub as
    /// well. A person picked it on the Work page, so it need not be of the workspace's tracker, and which
    /// workspace its project's code is in is remembered.
    pub fn start_task_from(
        &self, workspace_id: Option<String>, chat: Option<String>, issue: Option<String>, jira: Option<String>, words: Words,
    ) -> Result<Listed, WireError> {
        let words = self.shared.something(words, None)?;
        let chat = chat.map(|c| self.get(&c)).transpose()?;
        let (title, workspace_id) = match &chat {
            None => (self.shared.title_of(&words), workspace_id),
            Some(c) => {
                let meta = &lock(&c.state).meta;
                if meta.work.is_some() {
                    return Err(failed("this is a task already"));
                }
                (meta.title.clone(), meta.workspace_id.clone())
            }
        };
        let workspace_id = workspace_id.ok_or_else(|| failed("a task needs a workspace to change"))?;
        let project = self.folder(&workspace_id)?;
        self.shared.open_for_work()?;
        self.shared.may_run(Some(&workspace_id))?;
        // Read before anything is made: an issue that cannot be read leaves nothing behind.
        let core = &self.shared.core;
        let named = issue.clone();
        let card = issue.map(|id| match &jira {
            Some(account) => core.work_of(account, &id),
            None => core.tasks_read(&workspace_id, &id),
        }).transpose().map_err(failed)?;
        let title = card.as_ref().map_or(title, |c| c.title.clone());
        let mut told = Vec::new();
        if let Some(card) = &card {
            told.push(issue_told(card, true));
            told.extend(self.told_of_state(&card.path));
        }
        if let Some(c) = &chat {
            told.push(format!("{FROM_CHAT}\n\n<chat>\n{}\n</chat>", c.told()));
        }
        let from = chat.as_ref().map(|c| c.session());
        let task = self.shared.tasks.add(title.clone(), workspace_id.clone(), Path::new(&project), from, card.as_ref().and_then(|c| super::stages::mark_of(&c.path)).as_deref()).map_err(failed)?;
        if let Some(card) = &card {
            self.shared.tasks.link_issue(&task.id, issue_of(card)).map_err(failed)?;
            let goal = self.put_under(&task.id, &workspace_id, self.goal_item(&card.path));
            told.extend(goal.and_then(|g| self.told_of_goal(&g, &card.path)));
        }
        let note = match &card {
            Some(card) => Some(format!("The work of issue {}.", issue_name(&card.id, &card.path))),
            None => chat.as_ref().map(|_| format!("Goes on from the chat “{title}”.")),
        };
        let code = workspace_id.clone();
        let begun = self.begin(Beginning {
            pool: false, after: None,
            note,
            told: told.join("\n\n"),
            title,
            workspace_id: Some(workspace_id),
            cwd: task.copy.folder(),
            work: Some(Work { task: task.id.clone(), copy: task.copy.path, agent: None }),
            words,
            origin: None,
            session: None,
            runs: None,
            review: false,
            automation: None, role: None,
        });
        if let (Ok(_), Some(account), Some(issue)) = (&begun, &jira, &named) {
            // Only a convenience: without it the person is asked again.
            let _ = core.remember_code(account, issue, &code);
        }
        if begun.is_err() {
            // Nothing was made yet but the note that it is to be.
            let _ = self.shared.tasks.remove(&task.id, false, || Ok(()));
            self.shared.goals.forget_task(&task.id);
        } else {
            self.move_issues_soon();
        }
        begun
    }

    /// What an issue is a part of is a goal once work on the part begins (ADR-0030).
    /// An item that is one already has its own work with it, and what is a part of
    /// nothing is on its own.
    pub(super) fn put_under(&self, task: &str, workspace_id: &str, item: Option<crate::work::goals::Item>) -> Option<crate::work::goals::Goal> {
        let item = item?;
        // Work that was begun on the whole of it before it was a goal.
        let whole = self.shared.tasks.list().into_iter().filter(|t| t.goal.is_none() && t.issue.as_ref().is_some_and(|i| i.url.as_deref() == Some(&item.url)));
        let mut tasks: Vec<String> = whole.map(|t| t.id).collect();
        if !tasks.iter().any(|t| t == task) {
            tasks.push(task.to_string());
        }
        let kept = self.shared.goals.gather(item, workspace_id.to_string(), tasks.clone())
            .and_then(|goal| tasks.iter().try_for_each(|t| self.shared.tasks.put_under(t, &goal.id)).map(|()| goal));
        kept.inspect_err(|why| eprintln!("warning: the task {task} is under no goal ({why})")).ok()
    }

    /// The open issues in a workspace's tracker, which a task can be begun from.
    /// Asks the tracker, `gh` for one on GitHub.
    pub fn issues(&self, workspace_id: &str) -> Result<Vec<Issue>, WireError> {
        let cards = self.shared.core.tasks_list(workspace_id.to_string(), None).map_err(failed)?;
        Ok(cards.into_iter().filter(|c| c.resolved.is_none()).map(|c| issue_of(&c)).collect())
    }

    /// Set another agent to work on a task, in a copy of its own. Its commits are
    /// brought into the task's branch each time an agent on the task stops.
    pub fn add_agent(&self, id: &str, words: Words) -> Result<Listed, WireError> {
        let words = self.shared.something(words, None)?;
        let task = self.shared.tasks.get(id).map_err(failed)?;
        self.shared.open_for_work()?;
        self.shared.may_run(Some(&task.workspace_id))?;
        let helper = self.shared.tasks.add_helper(id).map_err(failed)?;
        let n = helper.agent;
        self.begin(Beginning {
            pool: false, after: None,
            note: Some(format!("Agent {n} on “{}”, in a copy of its own.", task.title)),
            told: String::new(),
            title: self.shared.title_of(&words),
            workspace_id: Some(task.workspace_id),
            cwd: helper.copy.folder(),
            work: Some(Work { task: id.to_string(), copy: helper.copy.path, agent: Some(n) }),
            words,
            origin: None,
            session: None,
            runs: None,
            review: false,
            automation: None, role: None,
        })
    }

    /// Bring what a task's other agents committed into its branch, and say how it went
    /// in the first agent's conversation. Not while that agent is at work: it stops
    /// some time, and this is tried again then. A conflict is put to the agent whose
    /// work it is, which is the only time a model is called for it.
    pub(super) fn bring_in(&self, id: &str) {
        let Ok(task) = self.shared.tasks.get(id) else { return };
        if task.helpers.is_empty() {
            return;
        }
        let all = self.on_task(id);
        let agent = |n: Option<u32>| all.iter().find(|c| lock(&c.state).meta.work.as_ref().is_some_and(|w| w.agent == n)).cloned();
        let Some(main) = agent(None) else { return };
        if matches!(lock(&main.state).shown(), SessionState::Working | SessionState::WaitingInput) {
            return;
        }
        let brought = match self.shared.tasks.bring_in(id) {
            Ok(brought) => brought,
            Err(why) => {
                main.with(|st| main.log(st).push(None, Body::Note { text: format!("The other agents' work could not be brought in: {why}") }));
                return;
            }
        };
        for into in brought {
            match into {
                Joined::Merged { agent: n, commit, files, settled } => {
                    main.with(|st| main.log(st).push(None, Body::Merge { agent: n, files, commit: Some(commit), conflict: None, settled }));
                    if let Some(c) = agent(Some(n)) {
                        c.with(|st| c.log(st).push(None, Body::Note { text: "Brought into the task's branch.".into() }));
                    }
                }
                Joined::Conflict { agent: n, files, shown } => {
                    let list = files.join(", ");
                    main.with(|st| main.log(st).push(None, Body::Merge { agent: n, files, commit: None, conflict: Some(shown), settled: None }));
                    if let Some(c) = agent(Some(n)) {
                        let ours = crate::work::copy::look(&task.copy).map_or_else(|_| task.copy.branch.clone(), |s| s.branch);
                        let _ = c.send(format!("cowork-deck: your commits conflict with the task's branch in {list}. Merge \
                            `{ours}` into your branch, settle the conflict so that both sides' intent survives, and commit. \
                            Your work is brought in when you stop.").into(), false);
                    }
                }
            }
        }
        (self.shared.listed)();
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
        if self.shared.tasks.get(id).is_ok_and(|t| t.round.is_some_and(|r| r.going())) {
            return Err(failed("Its pull request is being prepared. Stop that first."));
        }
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
            self.advance_goals();
        }
        done
    }

    /// Forget a task with its conversations and its copy. See [`crate::work::Tasks::remove`].
    pub fn remove_task(&self, id: &str, meant: bool) -> Result<(), WireError> {
        let reviewers = self.shared.tasks.get(id).ok().and_then(|t| t.round).into_iter().flat_map(|r| r.passes).filter_map(|p| p.session);
        let reviewers: Vec<String> = reviewers.collect();
        let folders: Vec<String> = self.on_task(id).iter().map(|c| lock(&c.state).meta.cwd.clone()).collect();
        self.shared.tasks.remove(id, meant, || self.put_away(id, true)).map_err(failed)?;
        self.shared.goals.forget_task(id);
        self.shared.queues.forget_task(id);
        for session in reviewers {
            let _ = self.forget(&session);
        }
        // Docker's, and nothing waits for it.
        let task = id.to_string();
        std::thread::spawn(move || super::containers::remove(&task, &folders));
        for c in self.on_task(id) {
            self.forget(&c.session())?;
        }
        Ok(())
    }

    /// Run the checks of the task's project in its copy. Blocks for as long as they take.
    pub fn check_task(&self, id: &str) -> Result<Checked, WireError> {
        let task = self.shared.tasks.get(id).map_err(failed)?;
        let recipe = self.shared.recipes.get(&task.workspace_id).unwrap_or_default();
        let (_, env) = self.shared.agent(Some(&task.workspace_id), &*self.shared.runtime_for(Some(&task.workspace_id))?);
        let checked = self.shared.tasks.check(id, &recipe, &env).map_err(failed);
        (self.shared.listed)();
        checked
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

    /// Save a workspace's rules. They hold from the next thing an agent does.
    pub fn save_rules(&self, workspace_id: &str, rules: crate::work::rules::Rules) -> Result<crate::work::rules::Read, WireError> {
        self.folder(workspace_id)?;
        self.shared.rules.save(workspace_id, rules).map_err(failed)?;
        Ok(self.shared.rules.read(workspace_id, &self.shared.profiles.book().profiles))
    }

    /// Save a workspace's recipe as the person has it, or forget it with `None`.
    pub fn save_recipe(&self, workspace_id: &str, recipe: Option<Recipe>) -> Result<(), WireError> {
        self.folder(workspace_id)?;
        self.shared.recipes.save(workspace_id, recipe).map_err(failed)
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
            // One of a pool is put away with the pool's others, below.
            if merged && !self.task_merged(&task.id) && task.done_ms.is_none() {
                // Not while its agent is at work; then the next look tries again.
                let _ = self.finish_task(&task.id);
            }
            (self.shared.listed)();
        }
        self.move_issues();
        self.tidy_pools();
        // A pull request that was opened or merged may let a goal go on.
        self.advance_goals();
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

/// What an agent is told of the issue its task is the work of. A GitHub issue is
/// closed by the pull request that names it, so the agent is asked to. It names the
/// repository too, which need not be the one the pull request is in. Without `work`
/// it is only to be talked about.
pub(super) fn issue_told(card: &crate::tasks::model::Task, work: bool) -> String {
    let of = work.then_some(&card.path).and_then(|p| p.strip_prefix("https://github.com/")).and_then(|p| p.split_once("/issues/"));
    let closes = of.map_or(String::new(), |(repo, _)| {
        format!("\n\nWhen you open a pull request for it, write `Closes {repo}#{}` in its description.", card.id)
    });
    format!("{}\n\n<issue id=\"{}\">\n{}\n\n{}\n</issue>{closes}", if work { FROM_ISSUE } else { ABOUT_ISSUE }, card.id, card.title, card.body.trim())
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

impl Conversation {
    /// What was said in it, without what was done, from as far back as [`CARRIED`] goes.
    pub(super) fn told(&self) -> String {
        let mut st = lock(&self.state);
        let (mut said, mut left) = (Vec::new(), CARRIED);
        for item in self.log(&mut st).all().rev().filter(|i| i.parent.is_none()) {
            let part = match &item.body {
                Body::Person { text, files, from } => {
                    let who = if from.is_some() { "Another session" } else { "The person" };
                    format!("{who}: {}", super::files::told(text, files))
                }
                Body::Text { text } => format!("The agent: {text}"),
                Body::Tool { tool, input, .. } if tool == "AskUserQuestion" && !input["answers"].is_null() => {
                    format!("The person answered: {}", input["answers"])
                }
                _ => continue,
            };
            if part.len() > left {
                said.push("(What came before is left out.)".into());
                break;
            }
            left -= part.len();
            said.push(part);
        }
        said.reverse();
        said.join("\n\n")
    }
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
    fn a_github_issue_is_closed_by_the_pull_request_and_called_by_its_number() {
        let gh = card("12", "https://github.com/o/r/issues/12");
        assert!(issue_told(&gh, true).ends_with("<issue id=\"12\">\nCoupon\n\nIt drops.\n</issue>\n\nWhen you open a pull request for it, write `Closes o/r#12` in its description."));
        assert_eq!(issue_name(&gh.id, &gh.path), "#12");
        let jira = card("SHOP-7", "https://acme.atlassian.net/browse/SHOP-7");
        assert!(!issue_told(&jira, true).contains("Closes") && !issue_told(&gh, false).contains("Closes"));
        assert_eq!(issue_name(&jira.id, &jira.path), "SHOP-7");
        let file = card("coupon", "/home/me/cards/coupon.md");
        assert_eq!(issue_name(&file.id, &file.path), "coupon");
    }
}
