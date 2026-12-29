//! What comes before a task's pull request (ADR-0027): the project's checks, then its
//! reviews in order, each by an agent of its own that reads and changes nothing. What
//! one finds serious the task's agent fixes, once; the rest is left on its line for the
//! person. Then the pull request is offered.
//!
//! One thread drives a round and looks at how those it waits for stand. What it knows
//! is on disk with the task, so a person can stop it, skip a review, or have it go on
//! after the daemon was restarted.

use super::model::Body;
use super::tree::Origin;
use super::{failed, lock, Beginning, Conversation, Conversations};
use crate::model::SessionState;
use crate::wire::message::WireError;
use crate::work::reviews::{found, Finding, Pass, Phase, Review, Round, State};
use crate::work::{watch::Waiting, Task};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::Duration;

const LOOK: Duration = Duration::from_millis(300);

pub(super) const READS: &str = "You review the changes of a task before its pull request. They are in this folder, on a branch of its \
    own, and may not all be committed. See them with `git diff {base}`, and files git does not know yet with `git status \
    --short`. Read as much of the code around them as you need. The project's checks were run already, so do not run them.\n\n\
    Report what the changes cause and not what was there \
    before, and only what you have confirmed in the code. Few and right is better than many. Do not start other sessions.";

const FINDINGS: &str = " You look for one \
    thing only; other reviews look for the rest.\n\n\
    End with what you found in a fenced code block whose language is `findings`, holding a JSON array of {\"path\": \
    from the root of the repository, \"line\": its number in the file as it is now, \"serious\": true if it would be wrong \
    to merge with it, \"text\": what is wrong, when it shows, and what to do instead}, or [] if there is nothing. \
    An agent is sent to fix what is serious. A person reads the rest.";

/// How a wait ended.
enum Went {
    /// They came to rest by themselves.
    Done,
    /// They were stopped, or failed.
    Not(String),
    /// The person skipped what was waited for.
    Skipped,
    /// The round is somebody else's now, or gone.
    Left,
}

fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

impl Conversations {
    pub fn reviews(&self, workspace_id: &str) -> Result<Vec<Review>, WireError> {
        self.folder(workspace_id)?;
        Ok(self.shared.reviews.get(workspace_id))
    }

    pub fn save_reviews(&self, workspace_id: &str, reviews: Vec<Review>) -> Result<Vec<Review>, WireError> {
        self.folder(workspace_id)?;
        self.shared.reviews.save(workspace_id, reviews).map_err(failed)
    }

    /// Prepare a task's pull request, or go on with what was held. Returns at once.
    pub fn prepare_pull(self: &Arc<Self>, id: &str) -> Result<(), WireError> {
        self.shared.open_for_work()?;
        let task = self.shared.tasks.get(id).map_err(failed)?;
        self.shared.may_run(Some(&task.workspace_id))?;
        if self.main_of(id).is_none() {
            return Err(failed("nobody has begun this task"));
        }
        if self.on_task(id).iter().any(|c| c.at_work()) {
            return Err(failed("The agent is still at work."));
        }
        if self.shared.tasks.changes(id).map_err(failed)?.files.is_empty() {
            return Err(failed("Nothing is changed, so there is nothing to make a pull request of."));
        }
        let mut old = Vec::new();
        let mut run = None;
        self.shared.tasks.round(id, |round| {
            if round.as_ref().is_some_and(Round::going) {
                return;
            }
            let number = round.as_ref().map_or(1, |r| r.run + 1);
            match round.as_mut().filter(|r| r.phase == Phase::Held) {
                Some(round) => {
                    // What failed is tried again. A fix had its one try.
                    for p in &mut round.passes {
                        match p.state {
                            State::Failed | State::Reading => (p.state, p.findings) = (State::Waiting, Vec::new()),
                            State::Fixing => p.state = State::Done,
                            _ => {}
                        }
                    }
                }
                None => {
                    old = round.take().into_iter().flat_map(|r| r.passes).filter_map(|p| p.session).collect::<Vec<_>>();
                    let pass = |review| Pass { review, state: State::Waiting, session: None, findings: Vec::new() };
                    let passes = self.shared.reviews.get(&task.workspace_id).into_iter().map(pass).collect();
                    *round = Some(Round { at_ms: chrono::Utc::now().timestamp_millis(), phase: Phase::Checking, why: None, passes, run: 0 });
                }
            }
            if let Some(round) = round {
                (round.phase, round.why, round.run) = (Phase::Checking, None, number);
                run = Some(number);
            }
        }).map_err(failed)?;
        let run = run.ok_or_else(|| failed("It is being prepared already."))?;
        for session in old {
            let _ = self.forget(&session);
        }
        (self.shared.listed)();
        let (all, id) = (Arc::downgrade(self), id.to_string());
        std::thread::Builder::new().name("reviews".into()).spawn(move || go(&all, &id, run)).map_err(|e| failed(e.to_string()))?;
        Ok(())
    }

    /// Hold it, where it is. Whoever reads for it is stopped.
    pub fn hold_reviews(&self, id: &str) -> Result<(), WireError> {
        self.hold(id, None, None);
        Ok(())
    }

    /// Leave out one review of the round, by its place. Not while its findings are fixed.
    pub fn skip_review(&self, id: &str, at: usize) -> Result<(), WireError> {
        self.shared.tasks.round(id, |round| {
            if let Some(p) = round.as_mut().and_then(|r| r.passes.get_mut(at)).filter(|p| matches!(p.state, State::Waiting | State::Reading | State::Failed)) {
                (p.state, p.findings) = (State::Skipped, Vec::new());
            }
        }).map_err(failed)?;
        (self.shared.listed)();
        Ok(())
    }

    /// The person has seen one of the findings and wants it no longer.
    pub fn dismiss_finding(&self, id: &str, finding: &str) -> Result<(), WireError> {
        self.shared.tasks.round(id, |round| {
            for p in round.iter_mut().flat_map(|r| &mut r.passes) {
                p.findings.retain(|f| f.id != finding);
            }
        }).map_err(failed)?;
        (self.shared.listed)();
        Ok(())
    }

    /// `run`: only if it is still that one's.
    fn hold(&self, id: &str, run: Option<u32>, why: impl Into<Option<String>>) {
        let _ = self.shared.tasks.round(id, |round| {
            if let Some(r) = round.as_mut().filter(|r| r.going() && run.is_none_or(|n| n == r.run)) {
                (r.phase, r.why) = (Phase::Held, why.into());
            }
        });
        (self.shared.listed)();
    }

    /// Those that were going when the daemon stopped wait for the person.
    pub(super) fn hold_all_reviews(&self) {
        for t in self.shared.tasks.list() {
            if t.round.as_ref().is_some_and(Round::going) {
                self.hold(&t.id, None, "It was cut off when cowork-deck stopped.".to_string());
            }
        }
    }

    fn main_of(&self, id: &str) -> Option<Arc<Conversation>> {
        self.on_task(id).into_iter().find(|c| lock(&c.state).meta.work.as_ref().is_some_and(|w| w.agent.is_none()))
    }

    /// Change the round if it is still `run`'s, and say whether it is.
    fn step(&self, id: &str, run: u32, how: impl FnOnce(&mut Round)) -> bool {
        let mut mine = false;
        let _ = self.shared.tasks.round(id, |round| {
            if let Some(r) = round.as_mut().filter(|r| r.going() && r.run == run) {
                mine = true;
                how(r);
            }
        });
        (self.shared.listed)();
        mine
    }

    /// Have one review begin, in the task's copy.
    fn begin_review(self: &Arc<Self>, task: &Task, review: &Review) -> Result<Arc<Conversation>, WireError> {
        let main = self.main_of(&task.id).ok_or_else(super::gone)?;
        let (origin, sender) = {
            let st = lock(&main.state);
            let meta = &st.meta;
            let (root, depth) = meta.origin.as_ref().map_or((meta.session.clone(), 1), |o| (o.root.clone(), o.depth + 1));
            (Origin { parent: meta.session.clone(), root, depth, above: st.above(), machine: None }, st.sender())
        };
        self.shared.trees.begin(&origin.root, &self.shared.limits.get());
        let runs = match &review.profile {
            None => None,
            Some(id) => {
                let profile = self.shared.profiles.book().profiles.into_iter().find(|p| p.id == *id)
                    .ok_or_else(|| failed(format!("The profile of the review “{}” is gone. Choose another on the project's page.", review.name)))?;
                let runtime = self.shared.runtime(&profile.runtime).ok_or_else(|| failed(format!("Nothing here runs {}.", profile.runtime)))?;
                Some((runtime, Some(profile.id)))
            }
        };
        let runtime = match &runs {
            Some((r, _)) => r.clone(),
            None => self.shared.runtime_for(Some(&task.workspace_id))?,
        };
        self.shared.let_in(Some(&task.workspace_id), &*runtime, runs.as_ref().and_then(|(_, p)| p.as_deref()))?;
        self.read_by_another(task, format!("Review: {}", review.name), &format!("{READS}{FINDINGS}"), &review.aim, (origin, sender), runs, None)
    }

    /// Have another agent read what a task changed, in its copy. It changes nothing.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn read_by_another(
        &self, task: &Task, title: String, how: &str, aim: &str, origin: (Origin, super::Sender), runs: Option<(Arc<dyn super::Runtime>, Option<String>)>,
        role: Option<crate::work::roles::Role>,
    ) -> Result<Arc<Conversation>, WireError> {
        let base = self.shared.tasks.changes(&task.id).map_err(failed)?.base;
        let about = task.issue.as_ref().map(|i| format!(", the work of the issue “{}”", i.title)).unwrap_or_default();
        let listed = self.begin(Beginning {
            pool: false, after: None,
            title,
            workspace_id: Some(task.workspace_id.clone()),
            cwd: task.copy.folder(),
            work: None,
            note: None,
            told: format!("{}\n\nThe task is “{}”{about}. What you look for:", how.replace("{base}", &base), task.title),
            words: aim.to_string().into(),
            origin: Some(origin),
            session: None,
            runs,
            review: true,
            automation: None, role,
        })?;
        self.get(&listed.session)
    }
}

/// Wait until `c` has come to rest.
fn wait(all: &Weak<Conversations>, id: &str, run: u32, at: usize, c: &Weak<Conversation>) -> Went {
    loop {
        std::thread::sleep(LOOK);
        let Some(all) = all.upgrade() else { return Went::Left };
        if all.shared.closed.load(Ordering::SeqCst) {
            return Went::Left;
        }
        let round = all.shared.tasks.get(id).ok().and_then(|t| t.round);
        let Some(pass) = round.filter(|r| r.going() && r.run == run).and_then(|r| r.passes.get(at).cloned()) else { return Went::Left };
        if pass.state == State::Skipped {
            return Went::Skipped;
        }
        let Some(c) = c.upgrade() else { return Went::Not("It was removed.".into()) };
        if c.at_work() {
            continue;
        }
        let st = lock(&c.state);
        return match st.shown() {
            _ if st.removed => Went::Not("It was removed.".into()),
            SessionState::Done => Went::Done,
            SessionState::Error => Went::Not("It failed. Its conversation says why.".into()),
            _ => Went::Not("It was stopped.".into()),
        };
    }
}

/// Drive a round to its end, or until it has to wait for the person.
fn go(all: &Weak<Conversations>, id: &str, run: u32) {
    let deck = || all.upgrade().filter(|a| !a.shared.closed.load(Ordering::SeqCst));
    let head = |a: &Conversations| a.shared.tasks.get(id).ok().and_then(|t| crate::work::copy::head(Path::new(&t.copy.path)));
    // `true` if they passed, or there are none.
    let checks = |a: &Conversations| {
        let Ok(task) = a.shared.tasks.get(id) else { return false };
        if a.shared.recipes.get(&task.workspace_id).is_none_or(|r| r.checks.is_empty()) {
            return true;
        }
        let bad = match a.check_task(id) {
            Ok(c) => c.ran.into_iter().filter(|r| !r.ok).map(|r| r.command).collect::<Vec<_>>(),
            Err(e) => {
                a.hold(id, Some(run), e.message);
                return false;
            }
        };
        if bad.is_empty() {
            return true;
        }
        let names = bad.iter().map(|c| format!("`{c}`")).collect::<Vec<_>>().join(", ");
        let _ = a.shared.tasks.rest_round(id, run, Phase::Held, Some("The checks failed.".into()), Waiting {
            text: "The project's checks failed, so its pull request is held.".into(),
            action: "Fix it".into(),
            ask: format!("These checks of the project fail in this copy: {names}. Find out why, fix it, run them again, and commit."),
        });
        (a.shared.listed)();
        false
    };

    let Some(a) = deck() else { return };
    if !checks(&a) || !a.step(id, run, |r| r.phase = Phase::Reviewing) {
        return;
    }
    let checked = head(&a);
    let mut fixed = false;
    drop(a);

    for at in 0.. {
        let Some(a) = deck() else { return };
        let Ok(task) = a.shared.tasks.get(id) else { return };
        let Some(pass) = task.round.as_ref().and_then(|r| r.passes.get(at)).cloned() else { break };
        if pass.state != State::Waiting {
            continue;
        }
        let name = pass.review.name.clone();
        let reader = match a.begin_review(&task, &pass.review) {
            Ok(c) => c,
            Err(e) => {
                a.step(id, run, |r| r.passes[at].state = State::Failed);
                return a.hold(id, Some(run), e.message);
            }
        };
        let session = reader.session();
        // Skipped or stopped while it began.
        let mine = a.step(id, run, |r| {
            let p = &mut r.passes[at];
            p.session = Some(session);
            if p.state == State::Waiting {
                p.state = State::Reading;
            }
        });
        let weak = Arc::downgrade(&reader);
        drop((a, reader));
        let went = if mine { wait(all, id, run, at, &weak) } else { Went::Left };
        let (Some(a), Some(reader)) = (all.upgrade(), weak.upgrade()) else { return };
        let said = reader.last_words();
        if !matches!(went, Went::Done | Went::Not(_)) {
            reader.stop();
        }
        // It has said all it will, and its process would sit in the task's copy.
        if !reader.at_work() {
            reader.with(|st| reader.end_child(st));
        }
        match went {
            Went::Left => return,
            Went::Skipped => continue,
            Went::Not(why) => {
                a.step(id, run, |r| r.passes[at].state = State::Failed);
                return a.hold(id, Some(run), format!("“{name}”: {why}"));
            }
            Went::Done => {}
        }
        let Some(findings) = found(&said, Path::new(&task.copy.path)) else {
            a.step(id, run, |r| r.passes[at].state = State::Failed);
            return a.hold(id, Some(run), format!("“{name}” did not say what it found in the way it was asked to."));
        };
        let serious: Vec<Finding> = findings.iter().filter(|f| f.serious).cloned().collect();
        let rest = findings.len() - serious.len();
        let Some(main) = a.main_of(id) else { return };
        main.with(|st| main.log(st).push(None, Body::Note { text: match (serious.len(), rest) {
            (0, 0) => format!("The review “{name}” found nothing."),
            (0, n) => format!("The review “{name}” left {} for you, on the lines in Changes.", count(n, "note")),
            (n, 0) => format!("The review “{name}” found {} that should not be merged.", count(n, "thing")),
            (n, m) => format!("The review “{name}” found {} that should not be merged, and left {} for you.", count(n, "thing"), count(m, "note")),
        } }));
        let next = if serious.is_empty() { State::Done } else { State::Fixing };
        if !a.step(id, run, |r| (r.passes[at].state, r.passes[at].findings) = (next, findings)) {
            return;
        }
        if serious.is_empty() {
            continue;
        }
        if let Err(e) = main.fix(&name, &reader, &serious) {
            return a.hold(id, Some(run), e.message);
        }
        a.step(id, run, |r| r.passes[at].findings.iter_mut().filter(|f| f.serious).for_each(|f| f.asked = true));
        fixed = true;
        let weak = Arc::downgrade(&main);
        drop((a, main, reader));
        match wait(all, id, run, at, &weak) {
            Went::Left => return,
            Went::Not(why) => {
                if let Some(a) = all.upgrade() {
                    a.hold(id, Some(run), format!("The task's agent was to fix what “{name}” found. {why}"));
                }
                return;
            }
            Went::Done | Went::Skipped => {}
        }
        let Some(a) = deck() else { return };
        if !a.step(id, run, |r| r.passes[at].state = State::Done) {
            return;
        }
    }

    let Some(a) = deck() else { return };
    let changed = fixed || head(&a) != checked;
    if changed && (!a.step(id, run, |r| r.phase = Phase::Checking) || !checks(&a)) {
        return;
    }
    let Ok(task) = a.shared.tasks.get(id) else { return };
    let _ = a.shared.tasks.rest_round(id, run, Phase::Ready, None, offer(&task));
    (a.shared.listed)();
}

/// The pull request, or the push to the one there is.
fn offer(task: &Task) -> Waiting {
    let left = task.round.iter().flat_map(|r| &r.passes).flat_map(|p| &p.findings).filter(|f| !f.asked).count();
    let notes = if left == 0 { String::new() } else { format!(" The reviews left {} for you in Changes.", count(left, "note")) };
    match task.pull.as_ref().filter(|p| p.state == "OPEN") {
        Some(p) => Waiting {
            text: format!("Ready to go to #{}.{notes}", p.number),
            action: "Push it".into(),
            ask: format!("Commit what is not committed yet, and push. Bring the description of pull request #{} up to date if it no longer says what this does.", p.number),
        },
        None => Waiting {
            text: format!("Ready for a pull request.{notes}"),
            action: "Open it".into(),
            ask: "Commit what is not committed yet, push the branch, and open a pull request the way this project does. Say in it what \
                changed and why, and how it was checked.".into(),
        },
    }
}

impl Conversation {
    /// What its agent said since it was last spoken to, all of it.
    pub(super) fn last_words(&self) -> String {
        let mut st = lock(&self.state);
        let mut said: Vec<String> = self.log(&mut st).all().rev().filter(|i| i.parent.is_none())
            .take_while(|i| !matches!(i.body, Body::Person { .. }))
            .filter_map(|i| if let Body::Text { text } = &i.body { Some(text.clone()) } else { None }).collect();
        said.reverse();
        said.join("\n\n")
    }

    /// Have the task's agent fix what a review found serious. The person asked for the
    /// round, so an agent they had stopped goes on.
    fn fix(self: &Arc<Self>, name: &str, reader: &Conversation, serious: &[Finding]) -> Result<(), WireError> {
        let from = lock(&reader.state).sender();
        let list = serious.iter().enumerate().map(|(i, f)| {
            let at = match f.line {
                Some(n) => format!("{}, line {n}", f.path),
                None => f.path.clone(),
            };
            format!("{}. {}{}", i + 1, if at.is_empty() { String::new() } else { format!("{at}: ") }, f.text)
        }).collect::<Vec<_>>().join("\n\n");
        let whole = format!("cowork-deck ran the review “{name}” of your changes, as the person asked, and it found what should be fixed \
            before they are merged:\n\n{list}\n\nFix each, run the project's checks, and commit. If you find that one is wrong, leave it and \
            say why. There is no second round of this review. Do not push, and do not open a pull request: that is offered to the person \
            afterwards.");
        self.with(|st| {
            self.may_work(st)?;
            if st.turn {
                return Err(failed("The task's agent went to work on something else meanwhile."));
            }
            self.begin(st, whole, Body::Person { text: list, files: Vec::new(), from: Some(from) });
            Ok(())
        })
    }
}
