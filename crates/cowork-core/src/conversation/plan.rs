//! A chat that ends in a plan, and the goal and tasks the person makes of it in one
//! action (ADR-0029). Nothing starts by being planned: each task begins when the
//! person, or later its goal's queue, says so, from its issue and a short summary of
//! the discussion rather than the whole of it.

use super::tasks::{issue_name, issue_of, issue_told};
use super::{failed, lock, Beginning, Conversations, Listed, Work};
use crate::tasks::board::KindId;
use crate::tasks::model::Task as Card;
use crate::wire::message::WireError;
use crate::work::goals::Goal;
use crate::work::{Planned, Task};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;

/// How many tasks one plan may make. More is a plan nobody has read.
pub const MOST: usize = 20;

/// What a chat's agent drafted and the person may have changed.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub title: String,
    pub tasks: Vec<Step>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub title: String,
    /// What to build and how to tell it is done.
    pub brief: String,
    /// The steps before it whose pull requests are to be merged first, by place.
    #[serde(default)]
    pub after: Vec<usize>,
}

/// What [`Conversations::create_plan`] made.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Made {
    pub goal: Goal,
    pub tasks: Vec<Task>,
    /// For the person, when the tracker could not be written to.
    pub note: Option<String>,
}

/// What [`Conversations::plan_task`] made.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Noted {
    pub task: Task,
    /// For the person, when the tracker could not be written to.
    pub note: Option<String>,
}

/// What the cheap model is asked of a chat a plan came out of.
const SUMMARY: &str = "You condense a discussion between a person and an agent into what an engineer starting on \
    one of the tasks it planned needs to know: the decisions made and why, constraints, and what was ruled out. \
    Write plain prose or a short list, at most 250 words, in the language the discussion was in. No preamble.";

const OF_GOAL: &str = "This task is one of those of a goal the person planned in a chat with an agent.";

impl Conversations {
    pub fn goals(&self) -> Vec<Goal> {
        self.shared.goals.list()
    }

    /// Make a goal of a chat's plan, a task for each of its steps, and an issue for
    /// each in the workspace's tracker if it has one. None of them starts. Asks the
    /// tracker, and the cheap model afterwards for a summary of the chat.
    pub fn create_plan(&self, chat: &str, plan: Plan) -> Result<Made, WireError> {
        let plan = checked(plan)?;
        let chat = self.get(chat)?;
        let workspace_id = {
            let meta = &lock(&chat.state).meta;
            if meta.work.is_some() {
                return Err(failed("only a chat is planned in; this is a task"));
            }
            meta.workspace_id.clone().ok_or_else(|| failed("a plan needs a workspace to change"))?
        };
        let project = self.folder(&workspace_id)?;
        let (cards, note) = self.file_issues(&workspace_id, &plan.tasks);

        let mut tasks: Vec<Task> = Vec::new();
        let from = Some(chat.session());
        for (i, step) in plan.tasks.iter().enumerate() {
            let task = match self.shared.tasks.add(step.title.clone(), workspace_id.clone(), Path::new(&project), from.clone(), None) {
                Ok(task) => task,
                Err(why) => {
                    // Nothing but notes was made: take them back.
                    for t in &tasks {
                        let _ = self.shared.tasks.remove(&t.id, false, || Ok(()));
                    }
                    return Err(failed(why));
                }
            };
            if let Some(Some(card)) = cards.get(i) {
                self.shared.tasks.link_issue(&task.id, issue_of(card)).map_err(failed)?;
            }
            tasks.push(task);
        }
        let ids: Vec<String> = tasks.iter().map(|t| t.id.clone()).collect();
        let goal = self.shared.goals.add(plan.title.clone(), workspace_id, from, ids.clone()).map_err(failed)?;
        for (step, id) in plan.tasks.iter().zip(&ids) {
            let after = step.after.iter().map(|&n| ids[n].clone()).collect();
            self.shared.tasks.plan(id, Some(&goal.id), Planned { brief: step.brief.clone(), after, account: None, blockers: Vec::new() }).map_err(failed)?;
        }
        let tasks = ids.iter().filter_map(|id| self.shared.tasks.get(id).ok()).collect();
        self.summarise(&goal.id, chat.told());
        (self.shared.listed)();
        Ok(Made { goal, tasks, note })
    }

    /// File an issue for each step in the workspace's tracker, where it has one, and
    /// say why some have none. The tracker is asked once for each, and GitHub once more.
    fn file_issues(&self, workspace_id: &str, steps: &[Step]) -> (Vec<Option<Card>>, Option<String>) {
        let core = &self.shared.core;
        let (mut cards, mut note) = (Vec::new(), None);
        for step in steps {
            let draft = crate::core::tracker::TaskDraftInput { title: step.title.clone(), kind: KindId("task".into()), body: step.brief.clone() };
            match core.tasks_create(workspace_id.to_string(), draft) {
                Ok(card) => cards.push(Some(card)),
                Err(why) => {
                    // The rest go without; those made are kept, since they are made.
                    if why != "not-configured" {
                        note = Some(match steps.len() - cards.len() {
                            1 if steps.len() == 1 => format!("It has no issue: the tracker said {why}"),
                            left => format!("{left} of the tasks have no issue: the tracker said {why}"),
                        });
                    }
                    break;
                }
            }
        }
        // GitHub's answer names no issue; the newest of each title is the one just made.
        if cards.iter().flatten().any(|c| c.id.is_empty()) {
            let listed = core.tasks_list(workspace_id.to_string(), Some(100)).unwrap_or_default();
            for card in cards.iter_mut() {
                let made = card.take().and_then(|c| {
                    if !c.id.is_empty() {
                        return Some(c);
                    }
                    let same = listed.iter().filter(|l| l.title == c.title);
                    same.max_by_key(|l| l.id.parse::<u64>().unwrap_or(0)).cloned()
                });
                *card = made;
            }
        }
        (cards, note)
    }

    /// Make one planned task that a conversation noticed, in its workspace, and add it
    /// to the goal it is part of: its task's, or the newest made of the chat's plans.
    /// Nothing starts and the conversation goes on. Asks the tracker.
    pub fn plan_task(&self, session: &str, step: Step) -> Result<Noted, WireError> {
        let step = checked(Plan { title: "-".into(), tasks: vec![Step { after: Vec::new(), ..step }] })?.tasks.remove(0);
        let from = self.get(session)?;
        let (workspace_id, work) = {
            let meta = &lock(&from.state).meta;
            (meta.workspace_id.clone(), meta.work.clone())
        };
        let workspace_id = workspace_id.ok_or_else(|| failed("a task needs a workspace to change"))?;
        let project = self.folder(&workspace_id)?;
        let goal = match &work {
            Some(w) => self.shared.tasks.get(&w.task).ok().and_then(|t| t.goal),
            None => self.shared.goals.list().into_iter().rev().find(|g| g.chat.as_deref() == Some(session)).map(|g| g.id),
        };
        let (cards, note) = self.file_issues(&workspace_id, std::slice::from_ref(&step));
        let task = self.shared.tasks.add(step.title.clone(), workspace_id, Path::new(&project), Some(session.to_string()), None).map_err(failed)?;
        if let Some(Some(card)) = cards.first() {
            self.shared.tasks.link_issue(&task.id, issue_of(card)).map_err(failed)?;
        }
        self.shared.tasks.plan(&task.id, goal.as_deref(), Planned { brief: step.brief, after: Vec::new(), account: None, blockers: Vec::new() }).map_err(failed)?;
        if let Some(goal) = &goal {
            self.shared.goals.join(goal, &task.id).map_err(failed)?;
        }
        let task = self.shared.tasks.get(&task.id).map_err(failed)?;
        (self.shared.listed)();
        Ok(Noted { task, note })
    }

    /// Have the cheap model put down what the discussion settled, in the background.
    /// Without it each task still has its brief and its issue.
    fn summarise(&self, goal: &str, told: String) {
        #[cfg(test)]
        if self.shared.program.is_some() {
            return;
        }
        let (shared, of) = (Arc::clone(&self.shared), goal.to_string());
        let asked = std::thread::Builder::new().name("goal summary".into()).spawn(move || {
            match crate::memory::capture::ask_cheaply(SUMMARY, &told) {
                Ok(summary) if !summary.trim().is_empty() => {
                    let _ = shared.goals.summarised(&of, summary.trim().to_string());
                    (shared.listed)();
                }
                Ok(_) => {}
                Err(why) => eprintln!("warning: the goal {of} has no summary ({why})"),
            }
        });
        if let Err(e) = asked {
            eprintln!("warning: the goal {goal} has no summary ({e})");
        }
    }

    /// Begin a planned task: its agent is told its issue, its brief, and what the
    /// discussion settled. `text` is what the person adds, the brief or the title if nothing.
    /// Runs git, and asks the tracker.
    pub fn start_planned(&self, id: &str, text: Option<String>) -> Result<Listed, WireError> {
        self.begin_planned(id, text, None)
    }

    /// Pause a goal, so that its next task waits for the person, or let it go on.
    pub fn hold_goal(&self, id: &str, held: bool) -> Result<(), WireError> {
        self.shared.goals.hold(id, held).map_err(failed)?;
        (self.shared.listed)();
        if !held {
            self.advance_goals();
        }
        Ok(())
    }

    /// Start the next task of each goal that is under way and has none at work: the
    /// first planned one, once what it waits for is merged. A goal is under way once
    /// the person has begun one of its tasks, and never runs two by itself. Runs git.
    /// What a queue holds begins in its turn there, and not by its goal.
    pub(super) fn advance_goals(&self) {
        let queued: Vec<String> = self.shared.queues.list().into_iter().flat_map(|q| q.tasks).collect();
        for goal in self.shared.goals.list().into_iter().filter(|g| !g.held) {
            let tasks: Vec<Task> = goal.tasks.iter().filter_map(|t| self.shared.tasks.get(t).ok()).collect();
            let begun: Vec<&Task> = tasks.iter().filter(|t| t.planned.is_none()).collect();
            if begun.is_empty() || begun.iter().any(|t| at_work(t)) {
                continue;
            }
            let Some(next) = tasks.iter().find(|t| t.planned.is_some() && !queued.contains(&t.id)) else { continue };
            let waits = &next.planned.as_ref().expect("found as planned").after;
            // One that is gone holds nothing up.
            if !waits.iter().all(|a| tasks.iter().find(|t| &t.id == a).is_none_or(through)) {
                continue;
            }
            let last = begun.iter().max_by_key(|t| t.started_ms).expect("not empty");
            let why = if through(last) { "was merged" } else { "is in review" };
            let note = format!("Started by the goal “{}”, because “{}” {why}.", goal.title, last.title);
            if let Err(e) = self.begin_planned(&next.id, None, Some(note)) {
                eprintln!("warning: the goal {} could not start its next task ({})", goal.id, e.message);
            }
        }
        self.advance_queues();
    }

    pub(super) fn begin_planned(&self, id: &str, text: Option<String>, by: Option<String>) -> Result<Listed, WireError> {
        let task = self.shared.tasks.get(id).map_err(failed)?;
        self.shared.open_for_work()?;
        self.shared.may_run(Some(&task.workspace_id))?;
        let planned = self.shared.tasks.begin(id).map_err(failed)?;
        let goal = task.goal.as_deref().and_then(|g| self.shared.goals.get(g));
        let mut told = Vec::new();
        let own = task.issue.as_ref().and_then(|i| i.url.clone()).unwrap_or_default();
        let whole = goal.as_ref().and_then(|g| self.told_of_goal(g, &own));
        if let Some(goal) = goal.as_ref().filter(|g| g.item.is_none()) {
            let all = self.shared.tasks.list();
            let steps = goal.tasks.iter().enumerate().filter_map(|(n, t)| {
                let title = &all.iter().find(|a| &a.id == t)?.title;
                Some(if t == id { format!("{}. {title} (this one)", n + 1) } else { format!("{}. {title}", n + 1) })
            });
            told.push(format!("{} The goal: {}. Its tasks, in order:\n{}", OF_GOAL, goal.title, steps.collect::<Vec<_>>().join("\n")));
            if let Some(summary) = &goal.summary {
                told.push(format!("What the discussion settled:\n\n<summary>\n{summary}\n</summary>"));
            }
        }
        // Read again, since it may have been changed since; the brief stands in for it.
        // Also where the project has another tracker now, whose issue of that number
        // is not this one.
        let card = task.issue.as_ref().and_then(|i| {
            let core = &self.shared.core;
            let card = match (&planned.account, crate::core::Core::issue_at(i.url.as_deref().unwrap_or_default())) {
                (Some(account), Some((_, key))) => core.work_of(account, &key).ok()?,
                _ => core.tasks_read(&task.workspace_id, &i.id).ok()?,
            };
            (issue_of(&card).url == i.url).then_some(card)
        });
        if let Some(card) = &card {
            told.push(issue_told(card, true));
            told.extend(self.told_of_state(&card.path));
        }
        told.extend(whole);
        // The brief, or its title where the plan said nothing more.
        let text = [text.unwrap_or_default(), planned.brief.clone(), task.title.clone()].into_iter().find(|t| !t.trim().is_empty()).unwrap_or_default();
        let issue = task.issue.as_ref().map(|i| format!("The work of issue {}", issue_name(&i.id, i.url.as_deref().unwrap_or_default())));
        let note = match (issue, &goal) {
            (Some(issue), Some(goal)) if goal.item.is_some() => format!("{issue}, a part of “{}”.", goal.title),
            (Some(issue), Some(goal)) => format!("{issue}, planned in the goal “{}”.", goal.title),
            (Some(issue), None) => format!("{issue}."),
            (None, Some(goal)) => format!("Planned in the goal “{}”.", goal.title),
            (None, None) => "Planned along the way.".to_string(),
        };
        let note = match by { Some(by) => format!("{by} {note}"), None => note };
        let begun = self.begin(Beginning {
            pool: false, after: None,
            note: Some(note),
            told: told.join("\n\n"),
            title: task.title.clone(),
            workspace_id: Some(task.workspace_id.clone()),
            cwd: task.copy.folder(),
            work: Some(Work { task: task.id.clone(), copy: task.copy.path.clone(), agent: None }),
            words: text.into(),
            origin: None,
            session: None,
            runs: None,
            review: false,
            automation: None, role: None,
        });
        if begun.is_err() {
            // As it was, to be begun again.
            let _ = self.shared.tasks.plan(id, task.goal.as_deref(), planned);
        } else {
            self.move_issues_soon();
        }
        (self.shared.listed)();
        begun
    }
}

/// Its pull request is merged, or it was set down as done.
pub(super) fn through(task: &Task) -> bool {
    task.done_ms.is_some() || task.pull.as_ref().is_some_and(|p| p.state == "MERGED")
}

/// Begun, and neither through nor waiting for a review.
pub(super) fn at_work(task: &Task) -> bool {
    !through(task) && !task.pull.as_ref().is_some_and(|p| p.state == "OPEN")
}

/// A plan as it may be made: named, with a few steps, each of which waits only for
/// one before it.
fn checked(mut plan: Plan) -> Result<Plan, WireError> {
    plan.title = plan.title.trim().to_string();
    if plan.title.is_empty() {
        return Err(failed("a goal needs a name"));
    }
    if plan.tasks.is_empty() || plan.tasks.len() > MOST {
        return Err(failed(format!("a plan has from one to {MOST} tasks")));
    }
    for (i, step) in plan.tasks.iter_mut().enumerate() {
        step.title = step.title.trim().to_string();
        step.brief = step.brief.trim().to_string();
        if step.title.is_empty() {
            return Err(failed(format!("task {} has no title", i + 1)));
        }
        if step.after.iter().any(|&n| n >= i) {
            return Err(failed(format!("task {} can only wait for one before it", i + 1)));
        }
        step.after.sort_unstable();
        step.after.dedup();
    }
    Ok(plan)
}
