//! Scheduled scenarios, launched with nobody there.
//!
//! The scheduler decides when, and here is what the app's window does when it hears:
//! find the scenario and its workspace, fill in the prompt, start the session, and
//! say what came of it.

use super::sessions::{Info, Kind};
use super::Daemon;
use crate::core::launch::{which_claude, LaunchRequest};
use crate::core::schedule::FAILED_TO_START;
use crate::events::FirePayload;
use crate::model::SessionState;
use crate::run_journal::ScenarioLaunch;
use crate::runs::RunTrigger;
use std::collections::HashMap;
use std::sync::{mpsc, Arc};

/// The holder of a session nobody has claimed. No client can be called this.
const NOBODY: &str = "schedule";

/// Somewhere for the agent to draw until a client says how large it is.
const SIZE: (u16, u16) = (120, 40);

impl Daemon {
    /// Launch what comes due, one at a time, for as long as there is a scheduler.
    /// Blocks, so it has a thread of its own.
    pub fn launch_due(self: &Arc<Self>, due: mpsc::Receiver<FirePayload>) {
        self.core.scheduler_ready();
        for fire in due {
            // A fault in one launch must not be the end of every schedule.
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.launch(&fire)))
                .unwrap_or(FAILED_TO_START);
            if outcome != "launched" {
                eprintln!("warning: the schedule of {} did not run: {outcome}", fire.skill_id);
            }
            let said = self.core.schedule_ack(
                fire.skill_id, fire.occurrence_ms, outcome.to_string(), fire.workspace_id,
            );
            if let Err(e) = said {
                eprintln!("warning: could not record what came of a schedule ({e})");
            }
        }
    }

    fn launch(self: &Arc<Self>, fire: &FirePayload) -> &'static str {
        let skill = self.core.skills().into_iter().find(|s| s.id == fire.skill_id);
        let Some((skill, schedule)) = skill.and_then(|s| {
            let schedule = s.schedule.clone().filter(|x| x.enabled)?;
            Some((s, schedule))
        }) else {
            return "not-scheduled";
        };
        let workspaces = self.core.workspaces().unwrap_or_default();
        let Some(ws) = workspaces.into_iter().find(|w| Some(&w.id) == fire.workspace_id.as_ref()) else {
            return "no-workspace";
        };
        let earlier: Vec<Info> = self.ear.sessions.list().into_iter()
            .filter(|s| s.scheduled_skill_id.as_ref() == Some(&skill.id))
            .collect();
        if earlier.iter().any(|s| matches!(s.state, SessionState::Working | SessionState::WaitingInput)) {
            return "skipped-overlap";
        }
        if ws.path.trim().is_empty() {
            return "no-local-path";
        }
        if which_claude().is_none() {
            return "claude-not-found";
        }
        // Its previous run is over, and one session per run would be twenty-four a
        // day for an hourly schedule.
        for s in earlier {
            self.close(&s.session, None);
        }
        let session = ulid::Ulid::generate().to_string();
        let mut info = Info::new(&session, Kind::Agent, &ws.path, Some(&ws.id));
        info.scheduled_skill_id = Some(skill.id.clone());
        let request = LaunchRequest {
            session,
            cwd: ws.path,
            workspace_id: Some(ws.id),
            initial_prompt: Some(fill(&skill.prompt, &schedule.defaults)),
            task_id: None,
            cols: SIZE.0,
            rows: SIZE.1,
            resume: false,
            scenario: Some(ScenarioLaunch {
                run_id: ulid::Ulid::generate().to_string(),
                skill_id: skill.id,
                trigger: RunTrigger::Schedule,
                params: schedule.defaults,
                continues_run_id: None,
            }),
            replace: false,
        };
        match self.start(info, false, |sink| self.core.start_session(NOBODY, request, sink)) {
            Ok(_) => "launched",
            Err(e) => {
                eprintln!("warning: a scheduled session did not start: {e}");
                FAILED_TO_START
            }
        }
    }
}

/// `{{name}}` for every name there is a value for. The rule is the one in
/// `src/placeholders.ts`: a name is letters, digits, `_` and `-` of any script, and
/// anything else between the braces is left as it was written.
fn fill(prompt: &str, values: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(prompt.len());
    let mut rest = prompt;
    while let Some(open) = rest.find("{{") {
        let (before, from) = rest.split_at(open);
        out.push_str(before);
        let value = from[2..].find("}}").and_then(|close| {
            let name = from[2..2 + close].trim();
            Some((values.get(name)?, 2 + close + 2))
        });
        match value {
            Some((value, len)) => {
                out.push_str(value);
                rest = &from[len..];
            }
            // One brace on, so that `{{{name}}` is still found.
            None => {
                out.push('{');
                rest = &from[1..];
            }
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names are Cyrillic where that is what is being tested: a name is written
    /// in the language its author thinks in, and an ASCII one would pass under a rule
    /// that only knows ASCII.
    #[test]
    fn a_prompt_is_filled_in_as_the_window_fills_it_in() {
        let values = HashMap::from([("ветка".into(), "dev".into()), ("n-1".into(), "{{ветка}}".into())]);
        for (prompt, want) in [
            ("merge {{ветка}} now", "merge dev now"),
            ("{{ ветка }}{{ветка}}", "devdev"),
            // A value is not a template.
            ("{{n-1}}", "{{ветка}}"),
            ("{{unknown}} and {{ветка}}", "{{unknown}} and dev"),
            ("{{{ветка}}}", "{dev}"),
            ("{{ {{ветка}}", "{{ dev"),
            ("open {{ветка", "open {{ветка"),
            ("plain", "plain"),
        ] {
            assert_eq!(fill(prompt, &values), want, "{prompt}");
        }
    }
}
