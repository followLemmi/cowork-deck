//! The runs of automations. See `daemon/unattended.rs`, which says when.

use super::*;
use crate::model::Skill;
use crate::runs::RunStatus;

/// How many of an automation's runs keep their session. The journal has what the
/// others came to.
const KEPT: usize = 10;

impl Conversations {
    /// Begin a run of an automation: a task where it may change code, else a chat.
    /// `prompt` has its values in it, and `session` is what the run is to be called.
    pub fn begin_run(&self, sk: &Skill, workspace_id: Option<String>, prompt: String, note: String, session: String) -> Result<Listed, WireError> {
        let words = self.shared.something(prompt.into(), None)?;
        self.shared.open_for_work()?;
        let cwd = match &workspace_id {
            Some(id) => self.folder(id)?,
            None => self.shared.disk.nowhere().to_string_lossy().into_owned(),
        };
        let runs = match &sk.profile {
            None => { self.shared.may_run(workspace_id.as_deref())?; None }
            Some(id) => {
                let profile = self.shared.profiles.book().profiles.into_iter().find(|p| p.id == *id)
                    .ok_or_else(|| failed("The agent this automation runs with was removed. Choose another on its page."))?;
                let runtime = self.shared.runtime(&profile.runtime).ok_or_else(|| failed(format!("Nothing here runs {}.", profile.runtime)))?;
                self.shared.let_in(workspace_id.as_deref(), &*runtime, Some(id))?;
                Some((runtime, Some(profile.id)))
            }
        };
        let task = match (&workspace_id, sk.works) {
            (_, false) => None,
            (None, true) => return Err(failed("a task needs a workspace to change")),
            (Some(id), true) => Some(self.shared.tasks.add(sk.name.clone(), id.clone(), Path::new(&cwd)).map_err(failed)?),
        };
        let begun = self.begin(Beginning {
            pool: false, after: None, chosen: None,
            note: Some(note),
            told: String::new(),
            title: sk.name.clone(),
            workspace_id,
            cwd: task.as_ref().map_or(cwd, |t| t.copy.folder()),
            work: task.as_ref().map(|t| Work { task: t.id.clone(), copy: t.copy.path.clone() }),
            words,
            origin: None,
            session: Some(session),
            runs,
            review: false,
            automation: Some(sk.id.clone()),
            role: None,
        });
        if let (Err(_), Some(task)) = (&begun, &task) {
            let _ = self.shared.tasks.remove(&task.id, false, || Ok(()));
        }
        begun
    }

    /// The runs of an automation that have a session, the newest first.
    fn runs_of(&self, automation: &str) -> Vec<Arc<Conversation>> {
        let mut runs: Vec<_> = self.each().into_iter().filter(|c| lock(&c.state).meta.automation.as_deref() == Some(automation)).collect();
        runs.sort_by_key(|c| std::cmp::Reverse(lock(&c.state).meta.started_ms));
        runs
    }

    /// What a session in this workspace runs in, for the record.
    pub fn runs_in(&self, workspace_id: Option<&str>) -> Option<&'static str> {
        self.shared.runtime_for(workspace_id).ok().map(|r| r.id())
    }

    /// Whether too little is left of the model's limits to begin anything unasked.
    pub fn low(&self) -> bool {
        self.shared.budget.hold(chrono::Utc::now().timestamp_millis()).is_some()
    }

    /// Whether one of its runs is at work or waits for an answer.
    pub fn at_run(&self, automation: &str) -> bool {
        self.runs_of(automation).iter().any(|c| !c.settled())
    }

    /// Make room for another run. An hourly one would leave twenty-four sessions a day,
    /// and as many copies of the project. The copy of a run that changed nothing goes at
    /// once, and the session with it when it is an old one. What a run changed, and a
    /// session that a person went on with, stay until the person is done with them.
    pub fn clear_runs(&self, automation: &str) {
        for (i, c) in self.runs_of(automation).into_iter().enumerate() {
            let old = i + 1 >= KEPT;
            if !c.settled() || c.taken_over() {
                continue;
            }
            let work = lock(&c.state).meta.work.clone();
            let gone = match work {
                None if old => self.remove(&c.session()),
                None => Ok(()),
                Some(work) => {
                    let Ok(task) = self.shared.tasks.get(&work.task) else { continue };
                    let empty = task.done_ms.is_some()
                        || task.pull.is_none() && self.shared.tasks.look(&work.task).is_ok_and(|s| s.here && s.commits == 0 && s.uncommitted == 0);
                    match (empty, old) {
                        (false, _) => Ok(()),
                        (true, true) => self.remove_task(&work.task, false),
                        (true, false) if task.done_ms.is_some() => Ok(()),
                        (true, false) => self.finish_task(&work.task).map(|_| ()),
                    }
                }
            };
            if let Err(why) = gone {
                eprintln!("warning: a run of {automation} could not be put away ({})", why.message);
            }
        }
    }
}

impl Conversation {
    /// Nothing goes on in it, and nobody is needed.
    fn settled(&self) -> bool {
        let st = lock(&self.state);
        st.waiting.is_none() && !matches!(st.shown(), SessionState::Working | SessionState::WaitingInput)
    }

    /// A person said more in it than the automation did.
    fn taken_over(&self) -> bool {
        let mut st = lock(&self.state);
        let said = self.log(&mut st).all().filter(|i| i.parent.is_none() && matches!(i.body, Body::Person { from: None, .. })).count();
        said > 1
    }

    /// Write down what its run came to, once its agent has stopped. What a person says
    /// in it afterwards is a talk of theirs and no longer the run.
    pub(super) fn note_run(&self) {
        let session = self.session();
        if lock(&self.state).meta.automation.is_none() || !crate::run_journal::is_open(&session) || !self.settled() {
            return;
        }
        let said = self.last_words();
        let (status, reason) = {
            let mut st = lock(&self.state);
            match st.meta.state {
                SessionState::Done => (RunStatus::Ended, None),
                SessionState::Error => (RunStatus::Error, self.log(&mut st).all().rev().find_map(|i| match &i.body {
                    Body::Failure { text } => Some(text.clone()),
                    _ => None,
                })),
                _ => (RunStatus::Interrupted, Some("stopped".to_string())),
            }
        };
        crate::run_journal::finish(&session, status, Some(said).filter(|s| !s.trim().is_empty()), reason);
    }
}
