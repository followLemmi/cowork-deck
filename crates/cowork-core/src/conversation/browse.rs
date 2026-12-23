//! An agent's way into its project's browser. What it may do there is
//! [`crate::browser`]'s to say; this asks the person where that says so, and only gives
//! the tools to those whose project lets its agents have them.

use super::model::Ask;
use super::{lock, Conversation, State};
use crate::browser::May;
use serde_json::{json, Value};

const PREFIX: &str = "mcp__cowork__";
const ACT: &str = "browser_act";

/// Why a person is asked. What they are shown says what for.
pub const ASK: &str = "This uses the project's browser.";
pub const NOT: &str = "This may not use the project's browser.";
const READS: &str = "This is a chat: it reads pages and does nothing on them. Tell the person that this needs a task.";

/// A tool of the browser's, by what it is called on our server.
fn own(tool: &str) -> Option<&str> {
    tool.strip_prefix(PREFIX).filter(|t| t.starts_with("browser_"))
}

pub fn is(tool: &str) -> bool {
    own(tool).is_some()
}

impl Conversation {
    fn may_use(&self, st: &State, tool: &str, input: &Value) -> May {
        let Some(workspace) = st.meta.workspace_id.as_deref() else { return May::No("This chat belongs to no project, so it has no browser.".into()) };
        if st.meta.work.is_none() && tool == ACT {
            return May::No(READS.into());
        }
        self.shared.browsers.may(&st.meta.session, workspace, self.rules(st).browser && !st.meta.review, tool, input)
    }

    /// `None` if it is no tool of the browser's.
    pub(super) fn may_browse(&self, st: &State, tool: &str, input: &Value) -> Option<May> {
        own(tool).map(|tool| self.may_use(st, tool, input))
    }

    pub(super) fn let_browse(&self, st: &State, tool: &str, input: &Value) {
        if let (Some(tool), Some(workspace)) = (own(tool), st.meta.workspace_id.as_deref()) {
            self.shared.browsers.allow(&st.meta.session, workspace, tool, input);
        }
    }

    pub(super) fn explain_browse(&self, st: &State, ask: &mut Ask) {
        ask.can_always = false;
        if let Some(May::Ask { why, url }) = self.may_browse(st, &ask.tool, &ask.whole) {
            (ask.reason, ask.input) = (Some(why), json!({ "url": url }));
        }
    }

    /// Whether its agent is given the tools. A review has its own work to do.
    pub(super) fn browses(&self) -> bool {
        let st = lock(&self.state);
        st.meta.workspace_id.is_some() && !st.meta.review && self.rules(&st).browser
    }

    pub(super) fn browser_tools(&self) -> Vec<Value> {
        let chat = lock(&self.state).meta.work.is_none();
        let mut all = crate::browser::agent_tools().as_array().cloned().unwrap_or_default();
        all.retain(|t| !chat || t["name"] != ACT);
        all
    }

    /// Do it, and answer as a tool does.
    pub(super) fn browse(&self, tool: &str, input: &Value) -> Value {
        let (may, session, workspace) = {
            let st = lock(&self.state);
            (self.may_use(&st, tool, input), st.meta.session.clone(), st.meta.workspace_id.clone().unwrap_or_default())
        };
        let did = match may {
            May::No(why) => Err(why),
            _ => self.shared.browsers.does(&session, &workspace, true, tool, input),
        };
        let bad = did.is_err();
        let did = did.unwrap_or_else(|why| crate::browser::Did { text: why, picture: None });
        let mut content = vec![json!({ "type": "text", "text": did.text })];
        content.extend(did.picture.map(|p| json!({ "type": "image", "data": p, "mimeType": "image/jpeg" })));
        json!({ "content": content, "isError": bad })
    }
}
