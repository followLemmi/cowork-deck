//! Several issues started together, one after another (ADR-0030), and what an agent is
//! told of the item its own is a part of.

use super::plan::{at_work, through, MOST};
use super::tasks::{issue_of, issue_told};
use super::{failed, lock, Conversations, Listed, Words};
use crate::jira::board::{Cards, Opened};
use crate::wire::message::WireError;
use crate::work::goals::{Goal, Item};
use crate::work::queues::{Queue, MOST_AT_ONCE};
use crate::work::{Blocker, Planned, Task};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// How much of the text of a goal its parts are told.
const GOAL_TEXT: usize = 12_000;

/// An issue, by the account it is read by.
#[derive(Debug, Clone, Deserialize)]
pub struct About {
    pub account: String,
    pub issue: String,
}

/// An issue that is to be worked on, and where.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub account: String,
    pub issue: String,
    pub workspace_id: String,
}

/// What [`Conversations::start_parts`] made.
#[derive(Debug, Serialize)]
pub struct Queued {
    pub queue: String,
    pub tasks: Vec<Task>,
}

/// An issue as it was read before anything is made of it.
struct ReadPart {
    card: crate::tasks::model::Task,
    up: Option<Item>,
    blockers: Vec<Blocker>,
}

/// Whether a link says that its other end has to be done first. Its words are the
/// site's own, and these are what trackers come with.
fn waits_for(how: &str) -> bool {
    let how = how.to_lowercase();
    how.contains("blocked by") || how == "depends on"
}

/// What an issue waits for, of what it is linked to.
fn blockers_of(site: &str, opened: &Opened) -> Vec<Blocker> {
    opened.links.iter().filter(|l| waits_for(&l.how) && !l.card.state.done)
        .map(|l| Blocker { site: site.to_string(), key: l.card.key.clone(), title: l.card.title.clone() }).collect()
}

/// The first `most` characters of a text.
fn short(text: &str, most: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// What a part is told of the whole: its text, and of the others only what they are.
pub(super) fn whole_told(item: &Item, opened: &Opened, parts: &Cards, own: &str) -> String {
    let others: Vec<String> = parts.cards.iter().filter(|c| c.url != own).map(|c| format!("- [{}] {} {}", c.state.name, c.key, c.title)).collect();
    let mut told = format!("It is a part of something larger, “{}” ({}). What that says, so that you know what the part is for:\n\n<goal>\n{}\n</goal>",
        opened.card.title, item.key, short(&opened.body, GOAL_TEXT));
    if !others.is_empty() {
        told.push_str(&format!("\n\nIts other parts are not yours to do:\n{}", others.join("\n")));
    }
    told
}

impl Conversations {
    pub fn queues(&self) -> Vec<Queue> {
        self.shared.queues.list()
    }

    /// Start the work of several issues, as many at once as was asked for. The rest
    /// are planned and begin one after another. Nothing is made if one of them cannot
    /// be read. Asks the tracker, and runs git.
    pub fn start_parts(&self, parts: Vec<Part>, at_once: usize, text: Option<String>) -> Result<Queued, WireError> {
        if parts.is_empty() || parts.len() > MOST {
            return Err(failed(format!("from one to {MOST} can be started together")));
        }
        if !(1..=MOST_AT_ONCE).contains(&at_once) {
            return Err(failed(format!("from one to {MOST_AT_ONCE} can be at work at once")));
        }
        self.shared.open_for_work()?;
        let mut folders = Vec::new();
        for part in &parts {
            self.shared.may_run(Some(&part.workspace_id))?;
            folders.push(self.folder(&part.workspace_id)?);
        }
        let read: Vec<Result<ReadPart, String>> = std::thread::scope(|s| {
            let asked: Vec<_> = parts.iter().map(|p| s.spawn(|| self.read_part(&p.account, &p.issue))).collect();
            asked.into_iter().map(|a| a.join().unwrap_or_else(|_| Err("it could not be read".into()))).collect()
        });
        let read = read.into_iter().collect::<Result<Vec<_>, _>>().map_err(failed)?;
        for r in &read {
            let same = |t: &Task| t.done_ms.is_none() && t.issue.as_ref().is_some_and(|i| i.url.as_deref() == Some(&r.card.path));
            if self.shared.tasks.list().iter().any(same) {
                return Err(failed(format!("“{}” is begun or planned already", r.card.title)));
            }
        }

        let brief = text.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Do what the issue asks.".into());
        let mut ids: Vec<String> = Vec::new();
        let made = read.iter().zip(&parts).zip(&folders).try_for_each(|((r, part), folder)| {
            let task = self.shared.tasks.add(r.card.title.clone(), part.workspace_id.clone(), Path::new(folder), None, super::stages::mark_of(&r.card.path).as_deref())?;
            ids.push(task.id.clone());
            self.shared.tasks.link_issue(&task.id, issue_of(&r.card))?;
            // Planned first, so that nobody takes it for one that is at work.
            let planned = Planned { brief: brief.clone(), after: Vec::new(), account: Some(part.account.clone()), blockers: r.blockers.clone() };
            self.shared.tasks.plan(&task.id, None, planned)?;
            self.put_under(&task.id, &part.workspace_id, r.up.clone());
            Ok(())
        }).and_then(|()| self.shared.queues.add(at_once, ids.clone()));
        let queue = match made {
            Ok(queue) => queue,
            Err(why) => {
                // Nothing but notes was made: take them back.
                for id in &ids {
                    let _ = self.shared.tasks.remove(id, false, || Ok(()));
                    self.shared.goals.forget_task(id);
                }
                return Err(failed(why));
            }
        };
        for part in &parts {
            // Only a convenience: without it the person is asked again.
            let _ = self.shared.core.remember_code(&part.account, &part.issue, &part.workspace_id);
        }
        self.advance_queues();
        (self.shared.listed)();
        Ok(Queued { queue: queue.id, tasks: ids.iter().filter_map(|id| self.shared.tasks.get(id).ok()).collect() })
    }

    fn read_part(&self, account: &str, issue: &str) -> Result<ReadPart, String> {
        let core = &self.shared.core;
        let card = core.work_of(account, issue)?;
        let opened = core.opened(account, issue)?;
        let site = crate::core::Core::issue_at(&card.path).map(|(site, _)| site).unwrap_or_default();
        Ok(ReadPart { up: self.goal_item(&card.path), blockers: blockers_of(&site, &opened), card })
    }

    /// Pause a queue or let it go on, or change how many are at work at once.
    pub fn change_queue(&self, id: &str, held: Option<bool>, at_once: Option<usize>) -> Result<(), WireError> {
        if at_once.is_some_and(|n| !(1..=MOST_AT_ONCE).contains(&n)) {
            return Err(failed(format!("from one to {MOST_AT_ONCE} can be at work at once")));
        }
        self.shared.queues.with(id, |q| {
            q.held = held.unwrap_or(q.held);
            q.at_once = at_once.unwrap_or(q.at_once);
            q.why = None;
        }).map_err(failed)?;
        self.advance_queues();
        (self.shared.listed)();
        Ok(())
    }

    /// Begin what may begin in each queue. Asks the tracker what the next one waits for,
    /// and only where there is room for it. Runs git.
    pub(super) fn advance_queues(&self) {
        // Two who look at once would both see the same room.
        let _one = lock(&self.shared.advancing);
        for queue in self.shared.queues.list() {
            let tasks: Vec<Task> = queue.tasks.iter().filter_map(|t| self.shared.tasks.get(t).ok()).collect();
            let waiting: Vec<&Task> = tasks.iter().filter(|t| t.planned.is_some()).collect();
            if waiting.is_empty() {
                let _ = self.shared.queues.over(&queue.id);
                continue;
            }
            let busy = tasks.iter().filter(|t| t.planned.is_none() && at_work(t)).count();
            let mut room = if queue.held { 0 } else { queue.at_once.saturating_sub(busy) };
            let mut why = None;
            for task in waiting {
                if room == 0 {
                    break;
                }
                match self.free_to_begin(task) {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(e) => { why = Some(e); continue; }
                }
                match self.begin_planned(&task.id, None, Some("Started in its turn.".into())) {
                    Ok(_) => room -= 1,
                    // The next would most likely fail as well.
                    Err(e) => { why = Some(e.message); break; }
                }
            }
            if why != queue.why {
                let _ = self.shared.queues.with(&queue.id, |q| q.why = why);
                (self.shared.listed)();
            }
        }
    }

    /// Whether all that an issue waits for is done: merged where it is a task here, and
    /// as its tracker says else. It is asked now, since what was so when it was chosen
    /// may have changed. Where it cannot be asked the answer is an error, and it waits.
    fn free_to_begin(&self, task: &Task) -> Result<bool, String> {
        let Some(planned) = &task.planned else { return Ok(false) };
        let (Some(account), Some((site, key))) = (&planned.account, task.issue.as_ref().and_then(|i| crate::core::Core::issue_at(i.url.as_deref()?))) else { return Ok(true) };
        let opened = self.shared.core.opened(account, &key)?;
        let all = self.shared.tasks.list();
        let of = |b: &Blocker, is: fn(&Task) -> bool| all.iter().any(|t| {
            let at = t.issue.as_ref().and_then(|i| crate::core::Core::issue_at(i.url.as_deref()?));
            at.is_some_and(|(s, k)| s == b.site && k == b.key) && is(t)
        });
        let mut left = blockers_of(&site, &opened);
        // What is merged is done whether or not the tracker was told. A task that was
        // only put away is not: nothing of it may have reached the branch.
        left.retain(|b| !of(b, |t| t.pull.as_ref().is_some_and(|p| p.state == "MERGED")));
        // An issue can be set to done while its pull request is still open.
        for l in opened.links.iter().filter(|l| waits_for(&l.how) && l.card.state.done) {
            let b = Blocker { site: site.clone(), key: l.card.key.clone(), title: l.card.title.clone() };
            if of(&b, |t| t.planned.is_none() && !through(t)) {
                left.push(b);
            }
        }
        let free = left.is_empty();
        if left != planned.blockers {
            self.shared.tasks.plan(&task.id, task.goal.as_deref(), Planned { blockers: left, ..planned.clone() })?;
            (self.shared.listed)();
        }
        Ok(free)
    }

    /// The item that an issue is a part of, or that it is itself where work on its
    /// parts was begun. Asks the tracker.
    pub(super) fn goal_item(&self, url: &str) -> Option<Item> {
        let (site, key) = crate::core::Core::issue_at(url)?;
        match self.shared.goals.of_item(&site, &key) {
            Some(own) => own.item.map(|item| Item { title: own.title, ..item }),
            None => self.shared.core.larger(url),
        }
    }

    /// What the agent of a part is told of the whole. Nothing where it cannot be read:
    /// the issue itself is what the work is.
    pub(super) fn told_of_goal(&self, goal: &Goal, own: &str) -> Option<String> {
        let item = goal.item.as_ref().filter(|i| i.url != own)?;
        let core = &self.shared.core;
        let account = core.account_at(&item.site, &item.key)?;
        let opened = core.opened(&account, &item.key).ok()?;
        let parts = core.parts_of(&account, &item.key).unwrap_or(Cards { cards: Vec::new(), more: false });
        Some(whole_told(item, &opened, &parts, own))
    }

    /// What issues say, as files for the message they go to a session with. With a
    /// workspace, that is where their projects have their code.
    pub fn attach_issues(&self, issues: Vec<About>, workspace_id: Option<&str>) -> Result<Vec<super::model::Attached>, WireError> {
        if issues.is_empty() || issues.len() > MOST {
            return Err(failed(format!("from one to {MOST} can be given at once")));
        }
        let core = &self.shared.core;
        let cards = std::thread::scope(|s| {
            let asked: Vec<_> = issues.iter().map(|i| s.spawn(|| core.work_of(&i.account, &i.issue))).collect();
            asked.into_iter().map(|a| a.join().unwrap_or_else(|_| Err("it could not be read".into()))).collect::<Result<Vec<_>, String>>()
        }).map_err(failed)?;
        for (i, ws) in issues.iter().zip(workspace_id.into_iter().cycle()) {
            // Only a convenience: without it the person chooses again.
            let _ = core.remember_code(&i.account, &i.issue, ws);
        }
        cards.iter().map(|c| self.shared.disk.1.add(None, &file_of(c), 0, told_in_file(c).as_bytes()).map_err(failed)).collect()
    }

    /// Talk about issues before any work on them: a chat that is told what they say.
    pub fn start_about(&self, workspace_id: Option<String>, issues: Vec<About>, words: Words) -> Result<Listed, WireError> {
        if issues.is_empty() || issues.len() > MOST {
            return Err(failed(format!("from one to {MOST} can be talked about at once")));
        }
        let words = self.shared.something(words, None)?;
        let cards = std::thread::scope(|s| {
            let asked: Vec<_> = issues.iter().map(|i| s.spawn(|| self.shared.core.work_of(&i.account, &i.issue))).collect();
            asked.into_iter().map(|a| a.join().unwrap_or_else(|_| Err("it could not be read".into()))).collect::<Result<Vec<_>, String>>()
        }).map_err(failed)?;
        let title = match cards.as_slice() {
            [one] => one.title.clone(),
            [first, rest @ ..] => format!("{} and {} more", first.title, rest.len()),
            [] => unreachable!("checked above"),
        };
        self.start_told(workspace_id, words, title, cards.iter().map(|c| issue_told(c, false)).collect::<Vec<_>>().join("\n\n"))
    }
}

/// What the file of an issue is called, which a person sees in the message.
fn file_of(card: &crate::tasks::model::Task) -> String {
    format!("{} {}.md", super::tasks::issue_name(&card.id, &card.path), card.title)
}

fn told_in_file(card: &crate::tasks::model::Task) -> String {
    let labels = if card.labels.is_empty() { String::new() } else { format!("\nLabels: {}", card.labels.join(", ")) };
    format!("{}\n\n# {}\n\nState: {}{labels}\n\n{}\n", card.path, card.title, card.status.as_str(), card.body.trim())
}
