//! What the schedules owe, what their runs left behind, and who may be told.

use super::Core;
use serde::Serialize;

/// The outcome of a fire whose session was launched and did not start.
/// The outcome of one that was held back because little is left of the model's limits.
pub const LOW: &str = "low";
/// The outcome of one whose session did not begin.
pub const FAILED_TO_START: &str = "failed-to-start";

/// Runtime schedule state for the UI. The backend owns this file; without a
/// way to read it the frontend could only guess whether a schedule had ever
/// run, and "last run" had nowhere to come from.
#[derive(Serialize)]
pub struct ScheduleView {
    #[serde(flatten)]
    run: crate::model::ScheduleRun,
    /// Next firing time, computed by the side that actually fires. The
    /// frontend had its own copy of this arithmetic; two implementations of
    /// the same rule drift apart silently, with nothing to compare them by.
    #[serde(rename = "nextRunMs")]
    next_run_ms: Option<i64>,
}

impl Core {
    pub fn load_schedule_state(&self) -> std::collections::HashMap<String, ScheduleView> {
        let store = self.store();
        let runs = store.schedule_state();
        let skills = store.skills();
        let now = chrono::Local::now().naive_local();
        runs.into_iter()
            .map(|(id, run)| {
                let next = skills
                    .iter()
                    .find(|s| s.id == id)
                    .and_then(|s| s.schedule.as_ref())
                    .filter(|sch| sch.enabled)
                    .map(|sch| crate::scheduler::to_epoch_ms(
                        crate::scheduler::next_occurrence(&sch.preset, now),
                    ));
                (id, ScheduleView { run, next_run_ms: next })
            })
            .collect()
    }

    /// Report what a `schedule://fire` actually produced. The loop records only
    /// that it made an attempt; this is what lets `lastRun` mean "a session really
    /// started" instead of "an event was emitted into the void".
    ///
    /// An ack that no longer matches the pending attempt is dropped silently —
    /// see `scheduler::apply_ack`.
    ///
    /// The workspace the fire resolved to, when it resolved to one. A
    /// `skipped-overlap` happened somewhere, and the history screen is
    /// workspace-scoped; `no-workspace` has none by definition and says so.
    pub fn schedule_ack(
        &self,
        skill_id: String,
        occurrence_ms: i64,
        outcome: String,
        workspace_id: Option<String>,
    ) -> Result<(), String> {
        // The gate here is `schedule_state.json`, which stays what it always was — a
        // gate, not a log: it is read and written every tick and must remember
        // attempts that launched nothing, and deriving "did we already fire" by
        // scanning the journal would be both slower and semantically wrong.
        {
            let store = self.store();
            let mut st = store.schedule_state();
            let Some(updated) = crate::scheduler::apply_ack(st.get(&skill_id), occurrence_ms, &outcome)
            else {
                return Ok(());
            };
            st.insert(skill_id.clone(), updated);
            store.save_schedule_state(&st).map_err(|e| e.to_string())?;
        }
        // A fire that launched nothing gets a record of its own — but only once the
        // ack has been accepted. An ack `apply_ack` drops as stale or replayed is not
        // an event that happened twice, and a journal that disagreed with the gate
        // would report the same failed occurrence again on every retry.
        // Nor does one that failed while starting: that run was opened and closed in
        // the journal by the launch itself, with the reason.
        // And one that runs every few minutes passes over the run before it all the time.
        let often = |id: &str| self.store().skills().iter().any(|s| s.id == id
            && s.schedule.as_ref().is_some_and(|s| matches!(s.preset, crate::model::SchedulePreset::Often { .. })));
        let usual = matches!(outcome.as_str(), "skipped-overlap" | LOW) && often(&skill_id);
        if outcome != "launched" && outcome != FAILED_TO_START && !usual {
            crate::run_journal::failed_to_launch(
                &skill_id, workspace_id.as_deref(), &outcome,
                crate::scheduler::overdue(occurrence_ms, chrono::Utc::now().timestamp_millis()),
            );
        }
        Ok(())
    }

    /// The run journal, newest first, optionally narrowed.
    ///
    /// Both filters are applied here rather than in the frontend so that the screen
    /// and the sidebar's state dot ask the same question of the same code. Records
    /// with **no** `workspaceId` pass every workspace filter: an unpinned scenario
    /// whose scheduled fire never resolved a folder belongs to no workspace, and
    /// hiding it everywhere would hide precisely the failure worth seeing — the same
    /// rule the deck already applies to orphaned tiles.
    pub fn list_runs(
        &self,
        workspace_id: Option<String>,
        skill_id: Option<String>,
    ) -> Vec<crate::runs::RunRecord> {
        let runs = { self.store().runs() };
        crate::runs::scoped(runs, workspace_id.as_deref(), skill_id.as_deref())
    }

    /// Erase one scenario's history, within the workspace scope the screen was
    /// showing. The only erasure there is — see `Store::delete_skill_history`, which
    /// also refuses while one of those runs is still open.
    pub fn delete_skill_history(
        &self,
        skill_id: String,
        workspace_id: Option<String>,
    ) -> Result<(), String> {
        let store = self.store();
        store
            .delete_skill_history(&skill_id, workspace_id.as_deref())
            .map_err(|e| e.to_string())
    }
}

impl Core {
    /// The frontend calls this once, after its `schedule://fire` listener is
    /// attached, to release the scheduler loop's first tick.
    pub fn scheduler_ready(&self) {
        self.scheduler_ready.notify_one();
    }
}
