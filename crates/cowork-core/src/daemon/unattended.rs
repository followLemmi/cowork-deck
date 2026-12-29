//! The runs of automations: those a schedule starts with nobody there, and those a
//! person starts.
//!
//! The scheduler decides when. Here the automation and its workspace are found, the
//! prompt is filled in, the session begins, and what came of it is said.

use super::Daemon;
use crate::conversation::model::Listed;
use crate::core::schedule::{FAILED_TO_START, LOW};
use crate::events::FirePayload;
use crate::model::Skill;
use crate::run_journal::{self, ScenarioLaunch};
use crate::runs::{RunRecord, RunTrigger};
use crate::scheduler::{next_occurrence, overdue, to_epoch_ms};
use crate::wire::message::{Code, WireError};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{mpsc, Arc};

/// An automation, as a client lists it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Automation {
    #[serde(flatten)]
    skill: Skill,
    /// When its schedule starts it next, by this machine's clock.
    next_ms: Option<i64>,
    /// Its newest run.
    last: Option<RunRecord>,
}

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
        if self.conversations.at_run(&skill.id) {
            return "skipped-overlap";
        }
        if self.conversations.low() {
            return LOW;
        }
        if ws.path.trim().is_empty() {
            return "no-local-path";
        }
        let due = overdue(fire.occurrence_ms, chrono::Utc::now().timestamp_millis());
        match self.begin_run(skill, Some(ws.id), schedule.defaults, RunTrigger::Schedule, due) {
            Ok(_) => "launched",
            Err(e) => {
                eprintln!("warning: a scheduled session did not start: {}", e.message);
                FAILED_TO_START
            }
        }
    }

    fn begin_run(&self, skill: Skill, workspace: Option<String>, values: HashMap<String, String>, trigger: RunTrigger, due: Option<i64>) -> Result<Listed, WireError> {
        self.conversations.clear_runs(&skill.id);
        let session = ulid::Ulid::generate().to_string();
        let prompt = fill(&skill.prompt, &values);
        let cwd = self.core.workspaces().unwrap_or_default().into_iter()
            .find(|w| Some(&w.id) == workspace.as_ref()).map(|w| w.path).unwrap_or_default();
        let launch = ScenarioLaunch {
            run_id: ulid::Ulid::generate().to_string(),
            skill_id: skill.id.clone(),
            trigger,
            params: values,
            continues_run_id: None,
        };
        let note = match (trigger, due) {
            (RunTrigger::Schedule, None) => "Started by its schedule.".to_string(),
            (RunTrigger::Schedule, Some(due)) => format!("Started by its schedule, {} late.", length(chrono::Utc::now().timestamp_millis() - due)),
            _ => "An automation, started by hand.".to_string(),
        };
        // Before it begins, or a run that is over at once would be over before that.
        run_journal::open_in(&session, &launch, &cwd, workspace.as_deref(), Some(&prompt), self.conversations.runs_in(workspace.as_deref()), due);
        let begun = self.conversations.begin_run(&skill, workspace, prompt, note, session.clone());
        if let Err(why) = &begun {
            run_journal::failed_to_start(&session, &why.message);
        }
        begun
    }

    /// Run one because a person says so. `workspace` is for one that belongs to none.
    pub fn run_automation(&self, id: &str, workspace: Option<String>, values: HashMap<String, String>) -> Result<Listed, WireError> {
        let skill = self.core.skills().into_iter().find(|s| s.id == id)
            .ok_or_else(|| WireError::new(Code::Failed, "there is no such automation"))?;
        let workspace = skill.workspace_id.clone().or(workspace);
        self.begin_run(skill, workspace, values, RunTrigger::Manual, None)
    }

    pub fn automations(&self) -> Vec<Automation> {
        let now = chrono::Local::now().naive_local();
        let mut last: HashMap<String, RunRecord> = HashMap::new();
        for run in self.core.list_runs(None, None).unwrap_or_default() {
            last.entry(run.skill_id.clone()).or_insert(run);
        }
        self.core.skills().into_iter().map(|skill| Automation {
            next_ms: skill.schedule.as_ref().filter(|s| s.enabled).map(|s| to_epoch_ms(next_occurrence(&s.preset, now))),
            last: last.remove(&skill.id),
            skill,
        }).collect()
    }
}

/// A length of time as a person says it.
fn length(ms: i64) -> String {
    let minutes = (ms / 60_000).max(1);
    let (n, what) = if minutes < 60 { (minutes, "minute") } else { ((minutes + 30) / 60, "hour") };
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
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
