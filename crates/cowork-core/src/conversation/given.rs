//! Issues that a person gives to a session, as files that say what they say.

use super::{failed, Conversations};
use crate::wire::message::WireError;
use serde::{Deserialize, Serialize};

/// How many issues go with one message.
const MOST: usize = 20;

/// An issue, by the account it is read by.
#[derive(Debug, Clone, Deserialize)]
pub struct About {
    pub account: String,
    pub issue: String,
}

impl Conversations {
    /// What issues say, as files for the message they go to a session with. With a
    /// workspace, that is where their projects have their code.
    pub fn attach_issues(&self, issues: Vec<About>, workspace_id: Option<&str>) -> Result<Vec<super::model::Attached>, WireError> {
        let told = self.tell_issues(&issues)?;
        for (i, ws) in issues.iter().zip(workspace_id.into_iter().cycle()) {
            // Only a convenience: without it the person chooses again.
            let _ = self.shared.core.remember_code(&i.account, &i.issue, ws);
        }
        told.iter().map(|t| self.shared.disk.1.add(None, &t.name, 0, t.text.as_bytes()).map_err(failed)).collect()
    }

    /// The same files as they are to be, for a session on another machine: that one need not
    /// know the tracker, nor who is signed in to it here.
    pub fn tell_issues(&self, issues: &[About]) -> Result<Vec<Told>, WireError> {
        if issues.is_empty() || issues.len() > MOST {
            return Err(failed(format!("from one to {MOST} can be given at once")));
        }
        let core = &self.shared.core;
        std::thread::scope(|s| {
            let asked: Vec<_> = issues.iter().map(|i| s.spawn(|| core.work_of(&i.account, &i.issue))).collect();
            asked.into_iter().map(|a| a.join().unwrap_or_else(|_| Err("it could not be read".into())))
                .map(|card| card.map(|c| Told { name: file_of(&c), text: told_in_file(&c) })).collect::<Result<Vec<_>, String>>()
        }).map_err(failed)
    }
}

/// What an issue says, as the file it goes to a session in.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Told {
    pub name: String,
    pub text: String,
}

/// What the file of an issue is called, which a person sees in the message.
fn file_of(card: &crate::tasks::model::Task) -> String {
    format!("{} {}.md", super::tasks::issue_name(&card.id, &card.path), card.title)
}

fn told_in_file(card: &crate::tasks::model::Task) -> String {
    let labels = if card.labels.is_empty() { String::new() } else { format!("\nLabels: {}", card.labels.join(", ")) };
    format!("{}\n\n# {}\n\nState: {}{labels}\n\n{}\n", card.path, card.title, card.status.as_str(), card.body.trim())
}
