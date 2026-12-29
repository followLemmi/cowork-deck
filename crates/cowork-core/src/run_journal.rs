//! Writing the scenario run journal. The shape of what is written lives in
//! [`crate::runs`]; this is where the calls come from.
//!
//! The state below is a process-wide map rather than a field on `Core`: what a crash
//! left open is closed before there is one.

use crate::events::{Events, RunsChanged};
use crate::runs::{
    ResultSource, RunClosed, RunEvent, RunStarted, RunStatus, RunTrigger,
    RUN_JOURNAL_VERSION,
};
use crate::store::Store;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// What a launch says about the scenario behind it.
///
#[derive(Debug, Clone, Deserialize)]
pub struct ScenarioLaunch {
    #[serde(rename = "runId")]
    pub run_id: String,
    #[serde(rename = "skillId")]
    pub skill_id: String,
    pub trigger: RunTrigger,
    /// The placeholder values this run was launched with, so it can be run
    /// again with them visible.
    #[serde(default)]
    pub params: HashMap<String, String>,
    /// The run this one resumes.
    #[serde(rename = "continuesRunId", default)]
    pub continues_run_id: Option<String>,
}

fn dir() -> &'static OnceLock<PathBuf> {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    &DIR
}

fn events() -> &'static OnceLock<Events> {
    static EVENTS: OnceLock<Events> = OnceLock::new();
    &EVENTS
}

/// The record a live session is currently in.
#[derive(Debug, Clone)]
struct OpenRun {
    run_id: String,
    /// Carried alongside so that closing a run does not have to re-read the
    /// whole journal merely to say which scenario changed.
    skill_id: String,
}

/// session id -> the journal record that session is currently in. Whoever closes it
/// takes the entry away, which is what keeps a run from being closed twice.
fn open_runs() -> &'static Mutex<HashMap<String, OpenRun>> {
    static OPEN: OnceLock<Mutex<HashMap<String, OpenRun>>> = OnceLock::new();
    OPEN.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Wire the journal to the app's directory and to whoever is watching. Called once, from
/// `main`'s setup, before the frontend can launch anything.
pub fn init(app_dir: PathBuf, sink: Events) {
    let _ = dir().set(app_dir);
    let _ = events().set(sink);
}

fn store() -> Option<Store> {
    dir().get().map(|d| Store::new(d.clone()))
}

/// A **true epoch** in millis, which is the whole of the storage format for
/// every `at` in this file. Not `naive_local().and_utc()`: that is the version-1
/// bug `ScheduleRun` had to grow a version field to escape.
fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Whether new records may be opened.
///
/// Read from `ui_state.json` per call rather than cached: a cache would be one
/// more thing that can disagree with the file, and the reads happen a handful of
/// times per run — at launch, at a `/clear`, and at close.
pub fn recording() -> bool {
    store().map(|s| s.ui_state().record_scenario_runs).unwrap_or(false)
}

fn append(ev: RunEvent) {
    let Some(store) = store() else { return };
    if let Err(e) = store.append_run_event(&ev) {
        // Worth a line rather than a discarded `Result`: a journal that stopped
        // recording looks from the outside exactly like a scenario that stopped
        // running.
        eprintln!("warning: could not write to the run journal ({e})");
    }
}

/// Tell the frontend something moved. Emitted on open and on close, following
/// the `tasks://changed` precedent — deliberately not a polling timer.
fn announce(skill_id: &str) {
    if let Some(events) = events().get() {
        events.runs_changed(RunsChanged { skill_id: skill_id.to_string() });
    }
}

/// The branch a run started on, best effort.
///
/// The same `rev-parse` `git_status` runs, and kept to that one call: this is on
/// the session launch path, which stays on the main thread by design (see the
/// module docs of `commands.rs`), so the second call that decides `dirty` is not
/// worth the milliseconds for a field nobody filters on.
fn branch_of(cwd: &str) -> Option<String> {
    std::process::Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty() && s != "HEAD")
}

/// The same for a run in any runtime, by its id. `due` is when it should have run, if
/// it runs late.
pub fn open_in(
    session: &str,
    launch: &ScenarioLaunch,
    cwd: &str,
    workspace_id: Option<&str>,
    prompt: Option<&str>,
    cli_kind: Option<&str>,
    due: Option<i64>,
) {
    if !recording() {
        return;
    }
    // A relaunch under a session id that is still open. The caller normally
    // names its predecessor, but this is the case where it cannot be wrong:
    // whatever is open under this id ends here, because one PTY is one record.
    let predecessor = take_open(session);
    if let Some(prev) = &predecessor {
        close_record(prev, RunStatus::Ended, None, None);
    }
    let continues = predecessor
        .map(|p| p.run_id)
        .or_else(|| launch.continues_run_id.clone());

    let Some(store) = store() else { return };
    let skill = store.skills().into_iter().find(|s| s.id == launch.skill_id);
    // A resume carries no prompt of its own — nothing was sent, the
    // conversation was picked up — so the chain's own text is inherited. The
    // predecessor is also the last place a name survives once the scenario
    // itself has been deleted.
    let previous = continues.as_deref().and_then(|id| store.run(id));
    let (name, icon) = match (&skill, &previous) {
        (Some(sk), _) => (sk.name.clone(), sk.icon.clone()),
        (None, Some(prev)) => (prev.name.clone(), prev.icon.clone()),
        // Nothing left to name it by. The id is a poor label and an honest one;
        // inventing a friendlier string would put a fiction in the record.
        (None, None) => (launch.skill_id.clone(), String::new()),
    };
    let prompt = prompt
        .map(str::to_string)
        .or_else(|| previous.as_ref().and_then(|p| p.prompt.clone()));
    let params = if launch.params.is_empty() {
        previous.as_ref().map(|p| p.params.clone()).unwrap_or_default()
    } else {
        launch.params.clone()
    };

    append(RunEvent::Started(RunStarted {
        version: RUN_JOURNAL_VERSION,
        run_id: launch.run_id.clone(),
        at: now_ms(),
        trigger: launch.trigger,
        skill_id: launch.skill_id.clone(),
        name,
        icon,
        workspace_id: workspace_id.map(str::to_string),
        cwd: cwd.to_string(),
        branch: branch_of(cwd),
        session_id: Some(session.to_string()),
        params,
        prompt,
        continues_run_id: continues,
        // What lets a history read back later say what ran a run rather than only
        // that something did.
        cli_kind: cli_kind.map(str::to_string),
        due,
    }));
    if let Ok(mut m) = open_runs().lock() {
        m.insert(session.to_string(), OpenRun {
            run_id: launch.run_id.clone(),
            skill_id: launch.skill_id.clone(),
        });
    }
    announce(&launch.skill_id);
}

/// It never started, so close the record the launch had just opened. Left `running`,
/// it would be relabelled `interrupted` at the next start — and a launch that failed
/// instantly and a run cut short by a crash are different facts.
pub fn failed_to_start(session: &str, reason: &str) {
    finish(session, RunStatus::Error, None, Some(reason.to_string()));
}

/// Whether a record is open for this session.
pub fn is_open(session: &str) -> bool {
    current_run(session).is_some()
}

/// Close the record this session is in, with the last thing it said. Nothing if it has
/// none open.
pub fn finish(session: &str, status: RunStatus, result: Option<String>, reason: Option<String>) {
    let Some(open) = take_open(session) else { return };
    close_record(&open, status, result, reason);
}

/// The record a live session belongs to.
fn current_run(session: &str) -> Option<String> {
    Some(open_runs().lock().ok()?.get(session)?.run_id.clone())
}

fn take_open(session: &str) -> Option<OpenRun> {
    open_runs().lock().ok()?.remove(session)
}

/// A scheduled occurrence fired and nothing started.
///
/// Started and closed in one go, with no `sessionId`, because there was never a
/// session. "The schedule silently did nothing" is precisely what people open a
/// history to find out, so the reason travels with the record.
///
/// `due` is when it should have, if that is some time ago.
pub fn failed_to_launch(skill_id: &str, workspace_id: Option<&str>, reason: &str, due: Option<i64>) {
    if !recording() {
        return;
    }
    let Some(store) = store() else { return };
    let skill = store.skills().into_iter().find(|s| s.id == skill_id);
    let (name, icon) = match &skill {
        Some(sk) => (sk.name.clone(), sk.icon.clone()),
        None => (skill_id.to_string(), String::new()),
    };
    // The scenario's own pin when it has one. An unpinned scenario that could
    // not resolve a workspace has none, and the record honestly says so rather
    // than filing itself under whichever folder happened to be on screen.
    let workspace_id = workspace_id
        .map(str::to_string)
        .or_else(|| skill.as_ref().and_then(|s| s.workspace_id.clone()));
    let run_id = ulid::Ulid::generate().to_string();
    let at = now_ms();
    append(RunEvent::Started(RunStarted {
        version: RUN_JOURNAL_VERSION,
        run_id: run_id.clone(),
        at,
        trigger: RunTrigger::Schedule,
        skill_id: skill_id.to_string(),
        name,
        icon,
        workspace_id,
        cwd: String::new(),
        branch: None,
        session_id: None,
        params: skill
            .as_ref()
            .and_then(|s| s.schedule.as_ref())
            .map(|s| s.defaults.clone())
            .unwrap_or_default(),
        prompt: None,
        continues_run_id: None,
        // Nothing was launched, so nothing ran this. Naming a CLI here would put
        // a fiction in the record, which is the rule this function already
        // follows for the scenario's own name.
        cli_kind: None,
        due,
    }));
    append(RunEvent::Closed(RunClosed {
        version: RUN_JOURNAL_VERSION,
        run_id,
        at,
        status: RunStatus::FailedToLaunch,
        result: None,
        reason: Some(reason.to_string()),
        tokens: None,
        result_source: ResultSource::None,
    }));
    announce(skill_id);
}

/// Startup: close every record still `running`, and prune.
///
/// Nothing has a live PTY behind it at this point — the app has only just
/// started — so every open record is one a crash, a `kill` or a closed laptop
/// lid left behind. Those are exactly the cases a journal exists for, and a
/// record left open forever would report them as still going.
///
/// Runs whether or not recording is switched on. The switch means "open no new
/// records"; finishing one this app already opened is not a new record, and
/// retention is a storage policy rather than a preference.
pub fn sweep_and_compact() {
    let Some(store) = store() else { return };
    for rec in store.runs() {
        if rec.status == RunStatus::Running {
            let open = OpenRun { run_id: rec.run_id, skill_id: rec.skill_id };
            close_record(&open, RunStatus::Interrupted, None, None);
        }
    }
    match store.compact_runs() {
        Ok(0) => {}
        Ok(n) => eprintln!("run journal: pruned {n} record(s) past the retention limit"),
        Err(e) => eprintln!("warning: could not compact the run journal ({e})"),
    }
}

/// Write the close. No result is `null` with `resultSource: "none"`: the run happening
/// and the run producing nothing are different facts, and an empty string would
/// conflate them.
fn close_record(open: &OpenRun, status: RunStatus, result: Option<String>, reason: Option<String>) {
    let result_source = if result.is_some() { ResultSource::Transcript } else { ResultSource::None };
    append(RunEvent::Closed(RunClosed {
        version: RUN_JOURNAL_VERSION,
        run_id: open.run_id.clone(),
        at: now_ms(),
        status,
        result,
        reason,
        tokens: None,
        result_source,
    }));
    announce(&open.skill_id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::UiStatePatch;

    /// A launch as the tests make one.
    fn open(session: &str, launch: &ScenarioLaunch, cwd: &str, workspace: Option<&str>, prompt: Option<&str>) {
        open_in(session, launch, cwd, workspace, prompt, None, None);
    }

    fn close(session: &str, status: RunStatus) {
        finish(session, status, None, None);
    }

    /// One directory for the whole test binary, because `dir()` is the process-
    /// wide `OnceLock` the module is built around and a test that wanted its own
    /// would be testing a different module. [`fresh`] serialises the tests and
    /// wipes the journal between them, which is what makes that safe.
    fn test_dir() -> PathBuf {
        dir()
            .get_or_init(|| {
                let mut p = std::env::temp_dir();
                p.push(format!("coworkdeck-journal-test-{}", std::process::id()));
                std::fs::create_dir_all(&p).unwrap();
                p
            })
            .clone()
    }

    /// An empty journal, the recording switch where the test wants it, and no
    /// session left open by whatever ran before. The guard is what keeps two
    /// tests from sharing the one directory at the same time; a panicking test
    /// poisons it, and recovering rather than cascading keeps the failure to the
    /// one test that caused it.
    fn fresh(recording: bool) -> std::sync::MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = test_dir();
        let _ = std::fs::remove_file(dir.join("runs.jsonl"));
        Store::new(dir)
            .save_ui_state(&UiStatePatch {
                record_scenario_runs: Some(recording),
                ..Default::default()
            })
            .unwrap();
        open_runs().lock().unwrap_or_else(|e| e.into_inner()).clear();
        guard
    }

    fn store_now() -> Store {
        Store::new(test_dir())
    }

    fn lines() -> Vec<String> {
        std::fs::read_to_string(test_dir().join("runs.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn launch(run_id: &str, continues: Option<&str>) -> ScenarioLaunch {
        ScenarioLaunch {
            run_id: run_id.to_string(),
            skill_id: "s1".to_string(),
            trigger: RunTrigger::Manual,
            params: HashMap::new(),
            continues_run_id: continues.map(str::to_string),
        }
    }

    /// The switch means "open no new records", and that is the whole of what it
    /// means — see the pair below.
    #[test]
    fn recording_off_opens_nothing() {
        let _g = fresh(false);
        open("sess", &launch("r1", None), "/tmp", Some("w"), Some("hello"));
        assert!(lines().is_empty());
        assert_eq!(current_run("sess"), None);
    }

    /// Deliberate, and the reason `close` does not check the switch: a record
    /// this app opened is finished by this app. Leaving it `running` forever
    /// would be a worse answer to "stop recording" than finishing it.
    #[test]
    fn a_run_already_open_is_still_closed_after_recording_stops() {
        let _g = fresh(true);
        open("sess", &launch("r1", None), "/tmp", Some("w"), Some("hello"));
        store_now()
            .save_ui_state(&UiStatePatch { record_scenario_runs: Some(false), ..Default::default() })
            .unwrap();

        close("sess", RunStatus::Ended);

        let runs = store_now().runs();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, RunStatus::Ended);
    }

    /// The record is opened before the spawn, so the spawn failing has to close
    /// it. Left `running`, it would be relabelled `interrupted` at the next
    /// start — reporting a launch that failed instantly as a run cut short.
    #[test]
    fn a_spawn_that_failed_closes_the_record_with_its_reason() {
        let _g = fresh(true);
        open("sess", &launch("r1", None), "/tmp", Some("w"), None);
        failed_to_start("sess", "claude-not-found");

        let runs = store_now().runs();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, RunStatus::Error);
        assert_eq!(runs[0].reason.as_deref(), Some("claude-not-found"));
        // And the session is out of the map, so a late exit cannot reopen it.
        assert_eq!(current_run("sess"), None);
    }

    /// Whichever of the two closes arrives first takes the record; the second
    /// finds nothing.
    #[test]
    fn closing_twice_writes_one_close() {
        let _g = fresh(true);
        open("sess", &launch("r1", None), "/tmp", Some("w"), None);
        close("sess", RunStatus::Ended);
        let after_first = lines().len();
        close("sess", RunStatus::Error);

        assert_eq!(lines().len(), after_first);
        assert_eq!(store_now().runs()[0].status, RunStatus::Ended);
    }

    /// Nothing has a live PTY behind it at startup, so every record still open
    /// is one a crash or a closed lid left behind.
    #[test]
    fn the_startup_sweep_closes_a_running_record_as_interrupted() {
        let _g = fresh(true);
        open("sess", &launch("r1", None), "/tmp", Some("w"), None);
        // The app restarts: the map is gone, the line on disk is not.
        open_runs().lock().unwrap_or_else(|e| e.into_inner()).clear();

        sweep_and_compact();

        let runs = store_now().runs();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, RunStatus::Interrupted);
    }

    /// Retention is storage policy, not a preference — the sweep runs whether or
    /// not recording is on, or a switched-off app would never finish the records
    /// it left open.
    #[test]
    fn the_sweep_runs_with_recording_off() {
        let _g = fresh(true);
        open("sess", &launch("r1", None), "/tmp", Some("w"), None);
        open_runs().lock().unwrap_or_else(|e| e.into_inner()).clear();
        store_now()
            .save_ui_state(&UiStatePatch { record_scenario_runs: Some(false), ..Default::default() })
            .unwrap();

        sweep_and_compact();

        assert_eq!(store_now().runs()[0].status, RunStatus::Interrupted);
    }

    /// A resume carries no prompt of its own — nothing was sent, the
    /// conversation was picked up — so the chain's own text is inherited. This is
    /// the path a resumed automation takes.
    #[test]
    fn a_resume_chains_to_its_predecessor_and_inherits_its_prompt() {
        let _g = fresh(true);
        open("first", &launch("r1", None), "/tmp", Some("w"), Some("review the diff"));
        close("first", RunStatus::Ended);

        open("second", &launch("r2", Some("r1")), "/tmp", Some("w"), None);
        close("second", RunStatus::Ended);

        let runs = store_now().runs();
        let second = runs.iter().find(|r| r.run_id == "r2").unwrap();
        assert_eq!(second.continues_run_id.as_deref(), Some("r1"));
        assert_eq!(second.prompt.as_deref(), Some("review the diff"));
    }

    /// A relaunch under a session id that is still open ends what is open there,
    /// whatever the caller did or did not name: one PTY is one record.
    #[test]
    fn relaunching_a_live_session_closes_what_was_open_under_it() {
        let _g = fresh(true);
        open("sess", &launch("r1", None), "/tmp", Some("w"), Some("first prompt"));
        open("sess", &launch("r2", None), "/tmp", Some("w"), None);

        let runs = store_now().runs();
        let first = runs.iter().find(|r| r.run_id == "r1").unwrap();
        let second = runs.iter().find(|r| r.run_id == "r2").unwrap();
        assert_eq!(first.status, RunStatus::Ended);
        assert_eq!(second.status, RunStatus::Running);
        assert_eq!(second.continues_run_id.as_deref(), Some("r1"));
    }

    /// The schedule fired and nothing started. One record, opened and closed
    /// together, with no `sessionId` because there never was a session.
    #[test]
    fn a_fire_that_launched_nothing_is_one_closed_record() {
        let _g = fresh(true);
        failed_to_launch("s1", Some("w"), "no-workspace", None);

        let runs = store_now().runs();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, RunStatus::FailedToLaunch);
        assert_eq!(runs[0].reason.as_deref(), Some("no-workspace"));
        assert_eq!(runs[0].trigger, RunTrigger::Schedule);
        assert_eq!(runs[0].session_id, None);
    }

    #[test]
    fn recording_off_records_no_failed_fire_either() {
        let _g = fresh(false);
        failed_to_launch("s1", Some("w"), "no-workspace", None);
        assert!(lines().is_empty());
    }
}
