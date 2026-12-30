//! Having another agent read what a task changed (ADR-0035). It reads and changes
//! nothing. When that is asked for is [`super::pool`]'s to say.

use super::model::Body;
use super::tree::Origin;
use super::{failed, lock, Beginning, Conversation, Conversations};
use crate::wire::message::WireError;
use crate::work::Task;
use std::sync::Arc;

pub(super) const READS: &str = "You review the changes of a task before its pull request. They are in this folder, on a branch of its \
    own, and may not all be committed. See them with `git diff {base}`, and files git does not know yet with `git status \
    --short`. Read as much of the code around them as you need. The project's checks were run already, so do not run them.\n\n\
    Report what the changes cause and not what was there \
    before, and only what you have confirmed in the code. Few and right is better than many. Do not start other sessions.";

impl Conversations {
    /// Have another agent read what a task changed, in its copy. It changes nothing.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn read_by_another(
        &self, task: &Task, title: String, how: &str, aim: &str, origin: (Origin, super::Sender), runs: Option<(Arc<dyn super::Runtime>, Option<String>)>,
        role: Option<crate::work::roles::Role>,
    ) -> Result<Arc<Conversation>, WireError> {
        let base = self.shared.tasks.changes(&task.id).map_err(failed)?.base;
        let about = task.issue.as_ref().map(|i| format!(", the work of the issue “{}”", i.title)).unwrap_or_default();
        let listed = self.begin(Beginning {
            pool: false, after: None, chosen: None,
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

}
