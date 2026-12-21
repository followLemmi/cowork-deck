//! A chat that ends in a plan, and the goal and tasks the person makes of it in one
//! action (ADR-0029). Nothing starts by being planned: each task begins when the
//! person, or later its goal's queue, says so, from its issue and a short summary of
//! the discussion rather than the whole of it.

use super::tasks::{issue_name, issue_of, issue_told};
use super::{failed, lock, Beginning, Conversations, Listed, Work};
use crate::tasks::board::KindId;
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
        let core = &self.shared.core;

        // The tracker first: what it holds is the work, and the tasks are named after it.
        let (mut cards, mut note) = (Vec::new(), None);
        for step in &plan.tasks {
            let draft = crate::core::tracker::TaskDraftInput { title: step.title.clone(), kind: KindId("task".into()), body: step.brief.clone() };
            match core.tasks_create(workspace_id.clone(), draft) {
                Ok(card) => cards.push(Some(card)),
                Err(why) => {
                    // The rest go without; those made are kept, since they are made.
                    if why != "not-configured" {
                        let left = plan.tasks.len() - cards.len();
                        note = Some(format!("{left} of the tasks have no issue: the tracker said {why}"));
                    }
                    break;
                }
            }
        }
        // GitHub's answer names no issue; the newest of each title is the one just made.
        if cards.iter().flatten().any(|c| c.id.is_empty()) {
            let listed = core.tasks_list(workspace_id.clone(), Some(100)).unwrap_or_default();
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

        let mut tasks: Vec<Task> = Vec::new();
        let from = Some(chat.session());
        for (i, step) in plan.tasks.iter().enumerate() {
            let task = match self.shared.tasks.add(step.title.clone(), workspace_id.clone(), Path::new(&project), from.clone()) {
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
            self.shared.tasks.plan(id, &goal.id, Planned { brief: step.brief.clone(), after }).map_err(failed)?;
        }
        let tasks = ids.iter().filter_map(|id| self.shared.tasks.get(id).ok()).collect();
        self.summarise(&goal.id, chat.told());
        (self.shared.listed)();
        Ok(Made { goal, tasks, note })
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
    /// discussion settled. `text` is what the person adds, the brief if nothing.
    /// Runs git, and asks the tracker.
    pub fn start_planned(&self, id: &str, text: Option<String>) -> Result<Listed, WireError> {
        let task = self.shared.tasks.get(id).map_err(failed)?;
        self.shared.open_for_work()?;
        let planned = self.shared.tasks.begin(id).map_err(failed)?;
        let goal = task.goal.as_deref().and_then(|g| self.shared.goals.get(g));
        let mut told = Vec::new();
        if let Some(goal) = &goal {
            let all = self.shared.tasks.list();
            let steps = goal.tasks.iter().enumerate().filter_map(|(n, t)| {
                let title = &all.iter().find(|a| &a.id == t)?.title;
                Some(if t == id { format!("{}. {title} (this one)", n + 1) } else { format!("{}. {title}", n + 1) })
            });
            told.push(format!("{OF_GOAL} The goal: {}. Its tasks, in order:\n{}", goal.title, steps.collect::<Vec<_>>().join("\n")));
            if let Some(summary) = &goal.summary {
                told.push(format!("What the discussion settled:\n\n<summary>\n{summary}\n</summary>"));
            }
        }
        // Read again, since it may have been changed since; the brief stands in for it.
        let card = task.issue.as_ref().and_then(|i| self.shared.core.tasks_resolve(task.workspace_id.clone(), i.id.clone()).ok());
        if let Some(card) = &card {
            told.push(issue_told(card));
        }
        let text = text.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| planned.brief.clone());
        let note = match &task.issue {
            Some(issue) => format!("The work of issue {}, planned in the goal “{}”.", issue_name(&issue.id, issue.url.as_deref().unwrap_or_default()), goal.as_ref().map_or("", |g| g.title.as_str())),
            None => format!("Planned in the goal “{}”.", goal.as_ref().map_or("", |g| g.title.as_str())),
        };
        let begun = self.begin(Beginning {
            note: Some(note),
            told: told.join("\n\n"),
            title: task.title.clone(),
            workspace_id: Some(task.workspace_id.clone()),
            cwd: task.copy.folder(),
            work: Some(Work { task: task.id.clone(), copy: task.copy.path.clone(), agent: None }),
            text,
        });
        if begun.is_err() {
            // As it was, to be begun again.
            if let Some(goal) = &task.goal {
                let _ = self.shared.tasks.plan(id, goal, planned);
            }
        }
        (self.shared.listed)();
        begun
    }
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
