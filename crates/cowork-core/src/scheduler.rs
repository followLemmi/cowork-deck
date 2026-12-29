use crate::events::{Events, FirePayload};
use crate::model::{Clock, ScheduleRun, SchedulePreset, Skill, Workspace, SCHEDULE_STATE_VERSION};
use crate::store::Store;
use chrono::{Datelike, Duration, NaiveDateTime, Timelike};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Notify;

/// Wall-clock `h:m` on the day of `base`. Hour/minute are clamped into range:
/// the form validates them, but a hand-edited `skills.json` must degrade
/// rather than panic inside the scheduler loop.
fn at(base: NaiveDateTime, h: u32, m: u32) -> NaiveDateTime {
    base.date()
        .and_hms_opt(h.min(23), m.min(59), 0)
        .unwrap_or_else(|| base.date().and_hms_opt(0, 0, 0).unwrap())
}

/// The firing times of a rule that fires often, of the day `now` is in and the ones beside it.
fn often(minutes: u32, from: Option<Clock>, to: Option<Clock>, now: NaiveDateTime) -> impl DoubleEndedIterator<Item = NaiveDateTime> {
    let step = Duration::minutes(minutes.clamp(1, 24 * 60) as i64);
    [-1, 0, 1].into_iter().flat_map(move |day| {
        let day = now + Duration::days(day);
        let begin = from.map_or(at(day, 0, 0), |c| at(day, c.hour, c.minute));
        let end = to.map_or(at(day, 23, 59), |c| at(day, c.hour, c.minute));
        // From its beginning to the end of the day, where no end is said.
        let end = if end <= begin && to.is_some() { end + Duration::days(1) } else { end };
        let times = (end - begin).num_minutes().max(0) / step.num_minutes();
        (0..=times).map(move |n| begin + step * n as i32)
    })
}

/// Nearest firing time strictly after `now` (local wall clock).
pub fn next_occurrence(preset: &SchedulePreset, now: NaiveDateTime) -> NaiveDateTime {
    match preset {
        SchedulePreset::Often { minutes, from, to } => often(*minutes, *from, *to, now).find(|t| *t > now).expect("there is one tomorrow"),
        SchedulePreset::Hourly { minute } => {
            let base = at(now, now.hour(), *minute);
            if base > now { base } else { base + Duration::hours(1) }
        }
        SchedulePreset::Daily { hour, minute } => {
            let base = at(now, *hour, *minute);
            if base > now { base } else { base + Duration::days(1) }
        }
        SchedulePreset::Weekly { weekday, hour, minute } => {
            let cur = now.weekday().num_days_from_sunday() as i64; // 0=Sun..6=Sat
            let delta = (*weekday).min(6) as i64 - cur;
            let mut b = at(now + Duration::days(delta), *hour, *minute);
            if b <= now { b += Duration::days(7); }
            b
        }
    }
}

/// Most recent firing time at or before `now` (local wall clock).
pub fn prev_occurrence(preset: &SchedulePreset, now: NaiveDateTime) -> NaiveDateTime {
    match preset {
        SchedulePreset::Often { minutes, from, to } => often(*minutes, *from, *to, now).rev().find(|t| *t <= now).expect("there was one yesterday"),
        SchedulePreset::Hourly { minute } => {
            let base = at(now, now.hour(), *minute);
            if base <= now { base } else { base - Duration::hours(1) }
        }
        SchedulePreset::Daily { hour, minute } => {
            let base = at(now, *hour, *minute);
            if base <= now { base } else { base - Duration::days(1) }
        }
        SchedulePreset::Weekly { weekday, hour, minute } => {
            let cur = now.weekday().num_days_from_sunday() as i64;
            let delta = (*weekday).min(6) as i64 - cur;
            let mut b = at(now + Duration::days(delta), *hour, *minute);
            if b > now { b -= Duration::days(7); }
            b
        }
    }
}

/// What one tick owes a single scenario.
#[derive(Debug, PartialEq, Eq)]
pub enum TickAction {
    /// First sighting: record the occurrence without running anything.
    Arm(NaiveDateTime),
    /// Emit a fire for this occurrence.
    Fire(NaiveDateTime),
    /// It was missed, too long ago to be made up for. That is written down.
    Skip(NaiveDateTime),
    /// Nothing owed.
    Idle,
}

/// Which workspace a scheduled fire runs in: the one the scenario is pinned to,
/// and nothing else.
///
/// The absence of a fallback is the point (#249). An unpinned scenario used to
/// run in whichever workspace happened to be selected when the schedule fired,
/// which is a coin flip deciding which repository an unattended `claude` running
/// `git` and `gh` works in — and it guessed silently. A pin that no longer names
/// a workspace resolves to nothing for the same reason: refusing is cheap, and
/// running the prompt in the wrong folder is not.
pub fn resolve_workspace(pin: Option<&str>, workspaces: &[Workspace]) -> Option<String> {
    let id = pin?;
    workspaces.iter().find(|w| w.id == id).map(|w| w.id.clone())
}

/// The one-time migration that goes with the pin requirement above.
///
/// A schedule saved before #249 may carry no pin at all. Under the old rule it
/// ran in whatever workspace was active, so `ui_state.activeWorkspaceId` is
/// precisely the workspace this machine would have chosen — stamping it is what
/// keeps every existing schedule behaving exactly as it did on upgrade.
///
/// Returns the rewritten list, or `None` when there is nothing to do. Stamping
/// happens once because a stamped scenario is no longer unpinned. A scenario is
/// left alone when there is no stored active workspace to stamp: it then refuses
/// visibly (`no-workspace`, in the row and in the journal), which is the whole
/// improvement, rather than being pinned to a guess.
///
/// Two things it deliberately does not do.
///
/// It does not touch a schedule that is switched **off**. A pin is not only
/// where a scenario runs, it is also where it is *visible*: `visibleSkills`
/// exempts an enabled schedule from workspace scoping and nothing else, so
/// stamping a paused one would delete it from every other workspace's sidebar
/// and put it out of reach by hand. Nothing fires while it is off, so there is
/// no behaviour to preserve and no reason to pay that price.
///
/// And it marks what it stamped (`pinned_by_migration`), because the answer it
/// writes is only true on this machine — see the field's own comment.
pub fn pin_scheduled(skills: &[Skill], active: Option<&str>) -> Option<Vec<Skill>> {
    let active = active?;
    let needs_pin = |sk: &Skill| {
        sk.workspace_id.is_none() && sk.schedule.as_ref().is_some_and(|s| s.enabled)
    };
    if !skills.iter().any(needs_pin) { return None }
    Some(skills.iter().cloned().map(|mut sk| {
        if needs_pin(&sk) {
            sk.workspace_id = Some(active.to_string());
            sk.pinned_by_migration = true;
        }
        sk
    }).collect())
}

/// Run `pin_scheduled` against what is on disk, once, at startup.
///
/// The stored active workspace is only used if it still exists: a pin to a
/// deleted workspace would make the scenario an orphan, which is a different
/// wrong answer, not a migration.
pub fn migrate_pins(store: &Store) {
    let skills = store.skills();
    let workspaces = store.workspaces();
    let active = store.ui_state().active_workspace_id
        .filter(|id| workspaces.iter().any(|w| &w.id == id));
    let Some(pinned) = pin_scheduled(&skills, active.as_deref()) else { return };
    if let Err(e) = store.save_skills(&pinned) {
        // Nothing else to do about it: the schedules that would have been
        // stamped stay unpinned, and refuse rather than run in the wrong place.
        eprintln!("error: failed to pin scheduled scenarios to a workspace ({e})");
    }
}

/// Identity of a firing rule. Compared, never parsed — two schedules are "the
/// same rule" when this matches.
pub fn fingerprint(preset: &SchedulePreset) -> String {
    match preset {
        SchedulePreset::Often { minutes, from, to } => {
            let said = |c: &Option<Clock>| c.map_or(String::new(), |c| format!("{}:{}", c.hour, c.minute));
            format!("often:{minutes}:{}-{}", said(from), said(to))
        }
        SchedulePreset::Hourly { minute } => format!("hourly:{minute}"),
        SchedulePreset::Daily { hour, minute } => format!("daily:{hour}:{minute}"),
        SchedulePreset::Weekly { weekday, hour, minute } => format!("weekly:{weekday}:{hour}:{minute}"),
    }
}

/// Local wall clock -> true epoch millis. Version 1 used
/// `naive.and_utc().timestamp_millis()`, which labelled a local time as UTC:
/// self-consistent in one timezone, wrong by the offset after travel or a DST
/// change, and meaningless to anything else that reads the file.
pub fn to_epoch_ms(t: NaiveDateTime) -> i64 {
    t.and_local_timezone(chrono::Local)
        .earliest()
        // A wall clock inside a DST spring-forward gap does not exist; the
        // occurrence it stands for is the following instant.
        .map(|dt| dt.timestamp_millis())
        .unwrap_or_else(|| t.and_utc().timestamp_millis())
}

/// Inverse of `to_epoch_ms`, plus the version-1 reading for records written
/// before the format was fixed.
pub fn from_epoch_ms(ms: i64, version: u8) -> Option<NaiveDateTime> {
    let dt = chrono::DateTime::from_timestamp_millis(ms)?;
    Some(if version >= 2 {
        dt.with_timezone(&chrono::Local).naive_local()
    } else {
        dt.naive_utc()
    })
}

/// Whether a fire is making up for a missed occurrence rather than running on
/// time. The loop ticks every 30 s, so an on-time fire is always close to its
/// occurrence; anything further behind was owed from a period when the app was
/// closed or parked.
pub fn is_catch_up(occurrence: NaiveDateTime, now: NaiveDateTime) -> bool {
    (now - occurrence).num_seconds() > LATE_S
}

const LATE_S: i64 = 120;

/// How late a run may still be made up for. A review of last night's work is wanted in
/// the morning; one of last week's on a machine that was off since is not.
const TOO_LATE: Duration = Duration::hours(12);

/// How late one of this rule may be. One that runs often is not made up for once the next
/// is due: outside its hours it would run when it is not wanted.
fn too_late(preset: &SchedulePreset) -> Duration {
    match preset {
        SchedulePreset::Often { minutes, .. } => TOO_LATE.min(Duration::minutes((*minutes).max(1) as i64)),
        _ => TOO_LATE,
    }
}

/// The outcome of an occurrence that was missed and not made up for.
pub const MISSED: &str = "missed";

/// When a run was due, if that is long enough ago to be worth saying.
pub fn overdue(occurrence_ms: i64, now_ms: i64) -> Option<i64> {
    (now_ms - occurrence_ms > LATE_S * 1000).then_some(occurrence_ms)
}

/// Decide what to do with one scenario this tick.
///
/// The gate is `last_attempt`, not `last_run`: an occurrence is attempted at
/// most once. Keying off success instead would retry a permanently broken
/// scenario on every tick, which is a worse failure than skipping it — the
/// failure is surfaced through `last_outcome` instead.
pub fn decide(
    preset: &SchedulePreset,
    entry: Option<&ScheduleRun>,
    now: NaiveDateTime,
) -> TickAction {
    let occ = prev_occurrence(preset, now);
    let Some(run) = entry else { return TickAction::Arm(occ) };
    // The attempt only means anything under the rule it was made for. A
    // changed or resumed rule owes nothing yet.
    if run.preset.as_deref() != Some(fingerprint(preset).as_str()) {
        return TickAction::Arm(occ);
    }
    match from_epoch_ms(run.last_attempt, run.version) {
        Some(dt) if dt >= occ => TickAction::Idle,
        _ if now - occ >= too_late(preset) => TickAction::Skip(occ),
        _ => TickAction::Fire(occ),
    }
}

/// Fold the frontend's report of one fire into that scenario's record.
///
/// Returns `None` when the ack does not match the attempt we are waiting on —
/// an unknown scenario, or an occurrence already superseded. Dropping those
/// keeps a replayed or late message from stamping a run that never happened.
pub fn apply_ack(
    entry: Option<&ScheduleRun>,
    occurrence_ms: i64,
    outcome: &str,
) -> Option<ScheduleRun> {
    let cur = entry?;
    if cur.last_attempt != occurrence_ms { return None }
    Some(ScheduleRun {
        last_attempt: cur.last_attempt,
        last_run: if outcome == "launched" { Some(occurrence_ms) } else { cur.last_run },
        last_outcome: Some(outcome.to_string()),
        preset: cur.preset.clone(),
        version: cur.version,
    })
}

/// Ceiling on one tick's sleep. Even when the next occurrence is far away we
/// wake up this often so system sleep, a clock change or DST is picked up.
const TICK_CAP: std::time::Duration = std::time::Duration::from_secs(30);

/// Backend scheduler loop. Waits for somebody to signal readiness (so a
/// `schedule_fire` has a listener and startup catch-up isn't lost),
/// then re-evaluates all enabled schedules each tick. Reads skills fresh every
/// tick from disk so user edits are picked up. Writes only `schedule_state.json`.
pub async fn run(events: Events, dir: PathBuf, ready: Arc<Notify>) {
    ready.notified().await;
    loop {
        let now = chrono::Local::now().naive_local();
        let store = Store::new(dir.clone());
        // `try_*`, not the best-effort readers: both files are read here to act
        // on what is *absent* from them, which is the one thing `read_vec`
        // cannot report honestly. An unreadable `workspaces.json` read as "there
        // are no workspaces" would refuse every scheduled run — and an
        // occurrence is attempted at most once, so that refusal is not retried.
        // An unreadable `skills.json` read as "there are no scenarios" would
        // prune `schedule_state.json` down to nothing further below, losing
        // every rule's `lastRun` and re-arming all of them. Skipping the tick
        // stamps nothing, and the next tick 30 s later resolves it.
        let skills = match store.try_skills() {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: failed to read skills.json ({e}); schedules wait for the next tick");
                tokio::time::sleep(TICK_CAP).await;
                continue;
            }
        };
        let workspaces = match store.try_workspaces() {
            Ok(w) => w,
            Err(e) => {
                eprintln!("error: failed to read workspaces.json ({e}); schedules wait for the next tick");
                tokio::time::sleep(TICK_CAP).await;
                continue;
            }
        };
        let mut state = store.schedule_state();
        let mut soonest: Option<NaiveDateTime> = None;
        let mut changed = false;
        let mut due = Vec::new();
        let mut missed = Vec::new();

        for sk in &skills {
            // Not scheduled right now — off, or the schedule was removed. Clear
            // the rule the last attempt belonged to, so switching it back on
            // arms afresh instead of looking like a run that is owed. The rest
            // of the record survives, so "last ran on Tuesday" is not lost.
            let active = sk.schedule.as_ref().filter(|s| s.enabled);
            let Some(sched) = active else {
                if let Some(run) = state.get(&sk.id) {
                    if run.preset.is_some() {
                        let mut cleared = run.clone();
                        cleared.preset = None;
                        state.insert(sk.id.clone(), cleared);
                        changed = true;
                    }
                }
                continue;
            };
            // Stamp the occurrence, not `now` — otherwise repeated fires drift
            // later and later. For a catch-up this is the missed time; for an
            // on-time run it is ≈ `now`.
            match decide(&sched.preset, state.get(&sk.id), now) {
                TickAction::Arm(occ) => {
                    // Keep whatever history the entry already had: an armed
                    // rule is a new rule, not a new scenario.
                    let prev = state.get(&sk.id);
                    state.insert(sk.id.clone(), ScheduleRun {
                        last_attempt: to_epoch_ms(occ),
                        last_run: prev.and_then(|r| r.last_run),
                        last_outcome: prev.and_then(|r| r.last_outcome.clone()),
                        preset: Some(fingerprint(&sched.preset)), version: SCHEDULE_STATE_VERSION });
                    changed = true;
                }
                TickAction::Fire(occ) => {
                    let occurrence_ms = to_epoch_ms(occ);
                    due.push(FirePayload {
                        skill_id: sk.id.clone(),
                        workspace_id: resolve_workspace(sk.workspace_id.as_deref(), &workspaces),
                        occurrence_ms,
                        catch_up: is_catch_up(occ, now),
                    });
                    // Record the attempt only. Whether a session actually
                    // started is the frontend's to report, via `schedule_ack`.
                    let prev_run = state.get(&sk.id).and_then(|r| r.last_run);
                    state.insert(sk.id.clone(), ScheduleRun {
                        last_attempt: occurrence_ms,
                        last_run: prev_run,
                        last_outcome: None,
                        preset: Some(fingerprint(&sched.preset)), version: SCHEDULE_STATE_VERSION });
                    changed = true;
                }
                TickAction::Skip(occ) => {
                    let occurrence_ms = to_epoch_ms(occ);
                    // Of those that run often nobody wants to read each.
                    if !matches!(sched.preset, SchedulePreset::Often { .. }) {
                        missed.push((sk.id.clone(), occurrence_ms));
                    }
                    let prev_run = state.get(&sk.id).and_then(|r| r.last_run);
                    state.insert(sk.id.clone(), ScheduleRun {
                        last_attempt: occurrence_ms,
                        last_run: prev_run,
                        last_outcome: Some(MISSED.to_string()),
                        preset: Some(fingerprint(&sched.preset)), version: SCHEDULE_STATE_VERSION });
                    changed = true;
                }
                TickAction::Idle => {}
            }
            let nxt = next_occurrence(&sched.preset, now);
            soonest = Some(soonest.map_or(nxt, |s| s.min(nxt)));
        }

        // Drop state for scenarios that no longer exist so the file can't grow
        // without bound. Disabled schedules keep their entry: re-enabling one
        // should not look like a never-seen schedule.
        let known: std::collections::HashSet<&str> = skills.iter().map(|s| s.id.as_str()).collect();
        let before = state.len();
        state.retain(|id, _| known.contains(id.as_str()));
        if state.len() != before { changed = true; }

        // Written down first, said second. An answer is matched against the attempt
        // in the file (`apply_ack`), and the daemon answers fast enough to arrive
        // before it. And an attempt that could not be written down is not made:
        // the next tick would owe it again, and a full disk would start an agent
        // every thirty seconds.
        if changed {
            if let Err(e) = store.save_schedule_state(&state) {
                // Not a warning: the map is re-read from disk every tick, so a
                // failing write means every schedule is re-armed forever and
                // nothing ever fires. That is the feature being down, and it
                // has to reach the user rather than stderr nobody reads.
                eprintln!("error: failed to save schedule_state.json ({e})");
                events.schedule_broken(format!(
                    "Could not save schedule state ({e}). \
                     Until this is fixed, scheduled scenarios will not fire."));
                due.clear();
                missed.clear();
            }
        }

        for (skill, occurrence_ms) in missed {
            crate::run_journal::failed_to_launch(&skill, None, MISSED, Some(occurrence_ms));
        }
        for fire in due {
            events.schedule_fire(fire);
        }

        // Sleep until the soonest upcoming occurrence, capped so we re-evaluate
        // after system sleep / clock or DST changes.
        let dur = match soonest {
            Some(s) => {
                let ms = (s - now).num_milliseconds().max(0) as u64;
                std::time::Duration::from_millis(ms).min(TICK_CAP)
            }
            None => TICK_CAP,
        };
        tokio::time::sleep(dur).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Schedule, UiStatePatch};
    use chrono::NaiveDate;

    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, mo, d).unwrap().and_hms_opt(h, mi, 0).unwrap()
    }

    fn ws(id: &str) -> Workspace {
        Workspace {
            id: id.into(), name: id.into(), path: format!("/tmp/{id}"), color: "#61afef".into(),
            github: None, tracker: None, repo: None,
        }
    }

    /// A scenario, scheduled or not, pinned or not.
    fn skill(id: &str, pin: Option<&str>, scheduled: bool) -> Skill {
        Skill {
            id: id.into(), name: id.into(), icon: "play".into(), prompt: "go".into(),
            workspace_id: pin.map(str::to_string),
            schedule: scheduled.then(|| Schedule {
                preset: SchedulePreset::Daily { hour: 9, minute: 0 },
                defaults: Default::default(),
                enabled: true,
            }),
            works: false,
            pinned_by_migration: false,
        }
    }

    /// A fresh store directory, unique per call.
    fn tmp() -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let mut d = std::env::temp_dir();
        d.push(format!("coworkdeck-sched-test-{}", std::process::id()));
        d.push(format!("{:?}-{}", std::time::SystemTime::now(), SEQ.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A scenario whose last occurrence was half an hour ago, whatever the time is: one of a
    /// fixed hour is too late to be made up for during half of the day.
    fn due_lately() -> Skill {
        let mut sk = skill("s", Some("a"), true);
        let minute = (chrono::Timelike::minute(&chrono::Local::now()) + 30) % 60;
        sk.schedule.as_mut().unwrap().preset = SchedulePreset::Hourly { minute };
        sk
    }

    /// The readiness handshake, driven with no window in sight. A scenario is
    /// owed a run from before launch; until somebody says they are listening
    /// nothing may be said, and after that the owed run must still be there. It
    /// is attempted once, so an event into the void is a run lost for good.
    #[tokio::test]
    async fn an_owed_run_waits_for_a_listener_and_is_then_fired_once() {
        use crate::events::recording::{Heard, Recorder};
        let dir = tmp();
        let store = Store::new(dir.clone());
        store.save_workspaces(&[ws("a")]).unwrap();
        let sk = due_lately();
        let preset = sk.schedule.as_ref().unwrap().preset.clone();
        let owed = prev_occurrence(&preset, chrono::Local::now().naive_local());
        store.save_skills(&[sk]).unwrap();
        store.save_schedule_state(&std::collections::HashMap::from([("s".to_string(), ScheduleRun {
            last_attempt: to_epoch_ms(owed - Duration::days(1)),
            last_run: None,
            last_outcome: None,
            preset: Some(fingerprint(&preset)),
            version: SCHEDULE_STATE_VERSION,
        })])).unwrap();

        let recorder = Arc::new(Recorder::default());
        let ready = Arc::new(Notify::new());
        let task = tokio::spawn(run(recorder.clone(), dir.clone(), ready.clone()));
        let pause = std::time::Duration::from_millis(50);
        tokio::time::sleep(pause).await;
        assert_eq!(recorder.heard(), vec![], "spoken before anybody was listening");

        ready.notify_one();
        for _ in 0..100 {
            if !recorder.heard().is_empty() { break }
            tokio::time::sleep(pause).await;
        }
        task.abort();
        match recorder.heard().as_slice() {
            [Heard::ScheduleFire(f)] => {
                assert_eq!(f.skill_id, "s");
                assert_eq!(f.workspace_id.as_deref(), Some("a"));
                assert_eq!(f.occurrence_ms, to_epoch_ms(owed));
            }
            other => panic!("expected one fire, heard {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The attempt is what stops an occurrence from being made twice. With a full
    /// disk it cannot be written down, and an agent started on every tick would
    /// cost a good deal more than a missed run.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_run_that_cannot_be_written_down_is_not_made() {
        use crate::events::recording::{Heard, Recorder};
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp();
        let store = Store::new(dir.clone());
        store.save_workspaces(&[ws("a")]).unwrap();
        let sk = due_lately();
        let rule = fingerprint(&sk.schedule.as_ref().unwrap().preset);
        store.save_skills(&[sk]).unwrap();
        store.save_schedule_state(&std::collections::HashMap::from([("s".to_string(), ScheduleRun {
            last_attempt: 1_700_000_000_000,
            last_run: None,
            last_outcome: None,
            preset: Some(rule),
            version: SCHEDULE_STATE_VERSION,
        })])).unwrap();
        let mode = |m| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o500);

        let recorder = Arc::new(Recorder::default());
        let ready = Arc::new(Notify::new());
        ready.notify_one();
        let task = tokio::spawn(run(recorder.clone(), dir.clone(), ready));
        for _ in 0..100 {
            if !recorder.heard().is_empty() { break }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        task.abort();
        mode(0o700);
        let heard = recorder.heard();
        assert!(matches!(heard.as_slice(), [Heard::ScheduleBroken(_)]), "heard {heard:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The pin, and only the pin. Under the old rule this returned the active
    /// workspace when there was no pin, which is what #249 is about.
    #[test]
    fn a_fire_resolves_to_the_workspace_the_scenario_is_pinned_to() {
        let all = [ws("a"), ws("b")];
        assert_eq!(resolve_workspace(Some("b"), &all).as_deref(), Some("b"));
    }

    /// No fallback, so an unpinned scenario resolves to nothing and the fire is
    /// refused rather than landing in whichever workspace was on screen.
    #[test]
    fn an_unpinned_scenario_resolves_to_nothing() {
        assert_eq!(resolve_workspace(None, &[ws("a")]), None);
    }

    /// A pin to a workspace that has since been deleted is not a licence to pick
    /// another one.
    #[test]
    fn a_pin_to_a_deleted_workspace_resolves_to_nothing() {
        assert_eq!(resolve_workspace(Some("gone"), &[ws("a"), ws("b")]), None);
    }

    /// The migration proper: what the old fallback would have chosen on this
    /// machine becomes the pin, so no existing schedule changes behaviour.
    #[test]
    fn an_unpinned_scheduled_scenario_acquires_the_stored_active_workspace() {
        let skills = [skill("s1", None, true), skill("s2", Some("b"), true), skill("s3", None, false)];
        let out = pin_scheduled(&skills, Some("a")).expect("something to migrate");
        assert_eq!(out[0].workspace_id.as_deref(), Some("a"));
        assert_eq!(out[1].workspace_id.as_deref(), Some("b"), "an existing pin is not overwritten");
        assert_eq!(out[2].workspace_id, None, "a scenario with no schedule needs no pin");
        assert!(out[0].pinned_by_migration, "the stamp is marked as inferred");
        assert!(!out[1].pinned_by_migration, "somebody's own pin is not");
    }

    /// A paused schedule is not stamped. A pin decides visibility as well as
    /// where a run lands — `visibleSkills` exempts an *enabled* schedule from
    /// workspace scoping and nothing else — so stamping one that fires nowhere
    /// would delete it from every other workspace's sidebar to preserve a
    /// behaviour it does not have.
    #[test]
    fn a_paused_schedule_keeps_its_run_of_every_workspace() {
        let mut paused = skill("s1", None, true);
        paused.schedule.as_mut().unwrap().enabled = false;
        assert!(pin_scheduled(&[paused], Some("a")).is_none());
    }

    /// Nothing to stamp with: the scenario stays unpinned and refuses visibly,
    /// which beats pinning it to a guess.
    #[test]
    fn nothing_is_stamped_when_no_workspace_was_ever_active() {
        assert!(pin_scheduled(&[skill("s1", None, true)], None).is_none());
    }

    /// Exactly once, and through the store: after the first pass every scheduled
    /// scenario is pinned, so the second pass has nothing to do and rewrites
    /// nothing — the person's own repin cannot be undone by the next launch.
    #[test]
    fn the_migration_stamps_a_scenario_once_and_then_finds_nothing_to_do() {
        let s = Store::new(tmp());
        s.save_workspaces(&[ws("a"), ws("b")]).unwrap();
        s.save_ui_state(&UiStatePatch { active_workspace_id: Some("a".into()), ..Default::default() }).unwrap();
        s.save_skills(&[skill("s1", None, true)]).unwrap();

        migrate_pins(&s);
        assert_eq!(s.skills()[0].workspace_id.as_deref(), Some("a"));

        // Repinned by hand, then another launch: the migration is done with this
        // scenario and must not drag it back to the active workspace.
        let mut repinned = s.skills();
        repinned[0].workspace_id = Some("b".into());
        s.save_skills(&repinned).unwrap();
        migrate_pins(&s);
        assert_eq!(s.skills()[0].workspace_id.as_deref(), Some("b"));
    }

    /// The mark is the person's to clear, and saving the scenario is how. Until
    /// then the pin is this machine's guess and stays off the wire
    /// (`sync::projection`).
    #[test]
    fn saving_a_migrated_scenario_makes_its_pin_the_persons_own() {
        let s = Store::new(tmp());
        s.save_workspaces(&[ws("a")]).unwrap();
        s.save_ui_state(&UiStatePatch { active_workspace_id: Some("a".into()), ..Default::default() }).unwrap();
        s.save_skills(&[skill("s1", None, true)]).unwrap();
        migrate_pins(&s);
        assert!(s.skills()[0].pinned_by_migration);

        s.upsert_skill(s.skills().remove(0)).unwrap();
        assert!(!s.skills()[0].pinned_by_migration);
        assert_eq!(s.skills()[0].workspace_id.as_deref(), Some("a"), "the pin itself is kept");
    }

    /// A stored active workspace that no longer exists is not a pin: stamping it
    /// would turn every migrated schedule into an orphan.
    #[test]
    fn the_migration_ignores_a_stored_active_workspace_that_is_gone() {
        let s = Store::new(tmp());
        s.save_workspaces(&[ws("a")]).unwrap();
        s.save_ui_state(&UiStatePatch { active_workspace_id: Some("deleted".into()), ..Default::default() }).unwrap();
        s.save_skills(&[skill("s1", None, true)]).unwrap();

        migrate_pins(&s);
        assert_eq!(s.skills()[0].workspace_id, None);
    }

    #[test]
    fn daily_next_and_prev_roll_over_midnight() {
        let p = SchedulePreset::Daily { hour: 9, minute: 0 };
        // before today's 09:00
        let now = dt(2026, 7, 24, 8, 0);
        assert_eq!(next_occurrence(&p, now), dt(2026, 7, 24, 9, 0));
        assert_eq!(prev_occurrence(&p, now), dt(2026, 7, 23, 9, 0));
        // after today's 09:00
        let now = dt(2026, 7, 24, 10, 0);
        assert_eq!(next_occurrence(&p, now), dt(2026, 7, 25, 9, 0));
        assert_eq!(prev_occurrence(&p, now), dt(2026, 7, 24, 9, 0));
        // exactly at 09:00 -> prev is now, next is tomorrow
        let now = dt(2026, 7, 24, 9, 0);
        assert_eq!(prev_occurrence(&p, now), dt(2026, 7, 24, 9, 0));
        assert_eq!(next_occurrence(&p, now), dt(2026, 7, 25, 9, 0));
    }

    #[test]
    fn hourly_next_and_prev() {
        let p = SchedulePreset::Hourly { minute: 30 };
        let now = dt(2026, 7, 24, 10, 15);
        assert_eq!(next_occurrence(&p, now), dt(2026, 7, 24, 10, 30));
        assert_eq!(prev_occurrence(&p, now), dt(2026, 7, 24, 9, 30));
        let now = dt(2026, 7, 24, 10, 45);
        assert_eq!(next_occurrence(&p, now), dt(2026, 7, 24, 11, 30));
        assert_eq!(prev_occurrence(&p, now), dt(2026, 7, 24, 10, 30));
    }

    #[test]
    fn often_goes_by_the_minutes_and_only_within_its_hours() {
        let clock = |hour, minute| Some(Clock { hour, minute });
        let of = |minutes, from, to| SchedulePreset::Often { minutes, from, to };
        let around = |p: &SchedulePreset, now| (prev_occurrence(p, now), next_occurrence(p, now));
        let all_day = of(15, None, None);
        assert_eq!(around(&all_day, dt(2026, 7, 24, 10, 20)), (dt(2026, 7, 24, 10, 15), dt(2026, 7, 24, 10, 30)));
        assert_eq!(next_occurrence(&all_day, dt(2026, 7, 24, 23, 50)), dt(2026, 7, 25, 0, 0));
        let day = of(20, clock(9, 30), clock(18, 0));
        assert_eq!(around(&day, dt(2026, 7, 24, 9, 50)), (dt(2026, 7, 24, 9, 50), dt(2026, 7, 24, 10, 10)));
        assert_eq!(around(&day, dt(2026, 7, 24, 20, 0)), (dt(2026, 7, 24, 17, 50), dt(2026, 7, 25, 9, 30)));
        let night = of(60, clock(22, 0), clock(6, 0));
        assert_eq!(around(&night, dt(2026, 7, 24, 3, 10)), (dt(2026, 7, 24, 3, 0), dt(2026, 7, 24, 4, 0)));
        assert_eq!(around(&night, dt(2026, 7, 24, 12, 0)), (dt(2026, 7, 24, 6, 0), dt(2026, 7, 24, 22, 0)));
        // Whatever somebody wrote by hand, it goes on.
        assert_eq!(next_occurrence(&of(0, None, None), dt(2026, 7, 24, 10, 20)), dt(2026, 7, 24, 10, 21));
        assert_eq!(next_occurrence(&of(99_999, clock(9, 0), clock(9, 0)), dt(2026, 7, 24, 10, 20)), dt(2026, 7, 25, 9, 0));

        // What was missed is made up for until the next is due, and not outside its hours.
        let ran = |at| ScheduleRun { last_attempt: to_epoch_ms(at), last_run: None, last_outcome: None, preset: Some(fingerprint(&day)), version: SCHEDULE_STATE_VERSION };
        let before = ran(dt(2026, 7, 24, 12, 10));
        assert_eq!(decide(&day, Some(&before), dt(2026, 7, 24, 15, 5)), TickAction::Fire(dt(2026, 7, 24, 14, 50)));
        assert_eq!(decide(&day, Some(&before), dt(2026, 7, 24, 21, 0)), TickAction::Skip(dt(2026, 7, 24, 17, 50)));
        assert_ne!(fingerprint(&day), fingerprint(&of(20, clock(9, 30), None)));
        assert_eq!(serde_json::to_value(&day).unwrap(), serde_json::json!({ "kind": "often", "minutes": 20, "from": { "hour": 9, "minute": 30 }, "to": { "hour": 18, "minute": 0 } }));
    }

    #[test]
    fn weekly_next_and_prev_across_week() {
        // 2026-07-24 is a Friday (weekday: Sun=0..Sat=6 -> Fri=5).
        let p = SchedulePreset::Weekly { weekday: 1, hour: 8, minute: 0 }; // Monday 08:00
        let now = dt(2026, 7, 24, 12, 0); // Friday
        assert_eq!(next_occurrence(&p, now), dt(2026, 7, 27, 8, 0)); // next Monday
        assert_eq!(prev_occurrence(&p, now), dt(2026, 7, 20, 8, 0)); // last Monday
    }

    /// A record left by a successful run of `preset` at `attempt`.
    fn run_at(preset: &SchedulePreset, attempt: NaiveDateTime) -> ScheduleRun {
        ScheduleRun {
            last_attempt: to_epoch_ms(attempt),
            last_run: Some(to_epoch_ms(attempt)),
            last_outcome: Some("launched".into()),
            preset: Some(fingerprint(preset)), version: SCHEDULE_STATE_VERSION }
    }

    /// Version-1 files hold a local wall clock labelled as UTC. Reading one
    /// back with the version-1 rule has to yield the wall clock it meant, or
    /// every schedule shifts by the machine's UTC offset on upgrade.
    #[test]
    fn a_version_1_timestamp_reads_back_as_the_wall_clock_it_meant() {
        let wall = dt(2026, 7, 24, 9, 0);
        let v1_ms = wall.and_utc().timestamp_millis();
        assert_eq!(from_epoch_ms(v1_ms, 1), Some(wall));
    }

    #[test]
    fn a_version_2_timestamp_round_trips_through_a_real_epoch() {
        let wall = dt(2026, 7, 24, 9, 0);
        assert_eq!(from_epoch_ms(to_epoch_ms(wall), 2), Some(wall));
    }

    /// A tile that appears at 14:20 for a 09:00 schedule looks like a fault
    /// unless it says it is catching up. The tick runs every 30 s, so an
    /// on-time fire is always within a couple of minutes of its occurrence.
    #[test]
    fn a_fire_long_after_its_occurrence_is_a_catch_up() {
        let occ = dt(2026, 7, 24, 9, 0);
        assert!(!is_catch_up(occ, dt(2026, 7, 24, 9, 0)));
        assert!(!is_catch_up(occ, dt(2026, 7, 24, 9, 1)));
        assert!(is_catch_up(occ, dt(2026, 7, 24, 14, 20)));
        assert!(is_catch_up(occ, dt(2026, 7, 26, 9, 0)));
    }

    /// A launch is the only thing that advances `last_run` — that field is
    /// what "when did this scenario last actually run" is read from.
    #[test]
    fn a_launched_ack_records_the_run() {
        let occ = to_epoch_ms(dt(2026, 7, 24, 9, 0));
        let attempted = ScheduleRun { last_attempt: occ, last_run: None, last_outcome: None, preset: None, version: SCHEDULE_STATE_VERSION };

        let updated = apply_ack(Some(&attempted), occ, "launched").expect("ack applies");
        assert_eq!(updated.last_run, Some(occ));
        assert_eq!(updated.last_outcome.as_deref(), Some("launched"));
    }

    /// A refusal is recorded, not hidden: `last_run` stays where it was, so the
    /// scenario can honestly report "last ran three days ago" while the reason
    /// for today's silence is right there next to it.
    #[test]
    fn a_failed_ack_records_the_reason_without_claiming_a_run() {
        let yesterday = to_epoch_ms(dt(2026, 7, 23, 9, 0));
        let occ = to_epoch_ms(dt(2026, 7, 24, 9, 0));
        let attempted = ScheduleRun {
            last_attempt: occ,
            last_run: Some(yesterday),
            last_outcome: Some("launched".into()), preset: None, version: SCHEDULE_STATE_VERSION };

        let updated = apply_ack(Some(&attempted), occ, "no-workspace").expect("ack applies");
        assert_eq!(updated.last_run, Some(yesterday));
        assert_eq!(updated.last_outcome.as_deref(), Some("no-workspace"));
    }

    /// An ack for an occurrence we are no longer waiting on is dropped, so a
    /// late or replayed message cannot stamp a run that never happened.
    #[test]
    fn a_stale_ack_is_ignored() {
        let occ = to_epoch_ms(dt(2026, 7, 24, 9, 0));
        let older = to_epoch_ms(dt(2026, 7, 23, 9, 0));
        let current = ScheduleRun { last_attempt: occ, last_run: None, last_outcome: None, preset: None, version: SCHEDULE_STATE_VERSION };

        assert_eq!(apply_ack(Some(&current), older, "launched"), None);
        assert_eq!(apply_ack(None, occ, "launched"), None);
    }

    /// Moving a daily run from 18:00 to 09:00 at 10:00 must not fire on the
    /// spot. The old attempt belongs to the old rule and owes nothing under
    /// the new one.
    #[test]
    fn changing_the_rule_re_arms_instead_of_firing() {
        let old = SchedulePreset::Daily { hour: 18, minute: 0 };
        let new = SchedulePreset::Daily { hour: 9, minute: 0 };
        let now = dt(2026, 7, 24, 10, 0);
        let entry = ScheduleRun {
            last_attempt: to_epoch_ms(dt(2026, 7, 23, 18, 0)),
            last_run: Some(to_epoch_ms(dt(2026, 7, 23, 18, 0))),
            last_outcome: Some("launched".into()),
            preset: Some(fingerprint(&old)), version: SCHEDULE_STATE_VERSION };

        assert_eq!(decide(&new, Some(&entry), now), TickAction::Arm(dt(2026, 7, 24, 9, 0)));
    }

    /// Same story for a schedule switched off and back on a week later: the
    /// loop clears the fingerprint while it is paused, so resuming arms rather
    /// than firing a week's worth of "owed" run.
    #[test]
    fn resuming_a_paused_schedule_re_arms() {
        let p = SchedulePreset::Daily { hour: 9, minute: 0 };
        let now = dt(2026, 7, 24, 10, 0);
        let paused = ScheduleRun {
            last_attempt: to_epoch_ms(dt(2026, 7, 17, 9, 0)),
            last_run: Some(to_epoch_ms(dt(2026, 7, 17, 9, 0))),
            last_outcome: Some("launched".into()),
            preset: None, version: SCHEDULE_STATE_VERSION };

        assert_eq!(decide(&p, Some(&paused), now), TickAction::Arm(dt(2026, 7, 24, 9, 0)));
    }

    /// A schedule the loop has never seen is armed, not fired: the user just
    /// saved it and owes no catch-up.
    #[test]
    fn unseen_schedule_is_armed_without_firing() {
        let p = SchedulePreset::Daily { hour: 9, minute: 0 };
        let now = dt(2026, 7, 24, 10, 0);
        assert_eq!(decide(&p, None, now), TickAction::Arm(dt(2026, 7, 24, 9, 0)));
    }

    /// The gate is the attempt, not the success. Without this a scenario that
    /// fails every time — no workspace, `claude` missing — would be retried on
    /// every 30-second tick forever.
    #[test]
    fn an_occurrence_is_attempted_at_most_once() {
        let p = SchedulePreset::Daily { hour: 9, minute: 0 };
        let now = dt(2026, 7, 24, 10, 0);
        let failed = ScheduleRun {
            last_attempt: to_epoch_ms(dt(2026, 7, 24, 9, 0)),
            last_run: Some(to_epoch_ms(dt(2026, 7, 23, 9, 0))),
            last_outcome: Some("no-workspace".into()),
            preset: Some(fingerprint(&p)), version: SCHEDULE_STATE_VERSION };
        assert_eq!(decide(&p, Some(&failed), now), TickAction::Idle);
    }

    /// Missed while the app was closed: one catch-up fire, for the occurrence
    /// that was missed rather than for `now`.
    #[test]
    fn a_missed_occurrence_fires_once() {
        let p = SchedulePreset::Daily { hour: 9, minute: 0 };
        let now = dt(2026, 7, 24, 10, 0);
        let stale = run_at(&p, dt(2026, 7, 21, 9, 0));
        assert_eq!(
            decide(&p, Some(&stale), now),
            TickAction::Fire(dt(2026, 7, 24, 9, 0))
        );
    }

    /// Already handled this occurrence, next one is in the future.
    /// Off over a weekend, a daily run is worth nothing by Monday noon. One is written
    /// down as missed, and the next is on time.
    #[test]
    fn a_run_missed_by_twelve_hours_is_skipped_and_said() {
        let p = SchedulePreset::Daily { hour: 9, minute: 0 };
        let friday = run_at(&p, dt(2026, 7, 24, 9, 0));
        let at = |h, m| decide(&p, Some(&friday), dt(2026, 7, 27, h, m));
        assert_eq!(at(20, 59), TickAction::Fire(dt(2026, 7, 27, 9, 0)));
        assert_eq!(at(21, 0), TickAction::Skip(dt(2026, 7, 27, 9, 0)));
        assert_eq!(at(8, 0), TickAction::Skip(dt(2026, 7, 26, 9, 0)));
        let now = 1_700_000_000_000;
        assert_eq!(overdue(now - 60_000, now), None);
        assert_eq!(overdue(now - 3_600_000, now), Some(now - 3_600_000));
    }

    #[test]
    fn an_up_to_date_schedule_stays_idle() {
        let p = SchedulePreset::Daily { hour: 9, minute: 0 };
        let now = dt(2026, 7, 24, 10, 0);
        assert_eq!(decide(&p, Some(&run_at(&p, dt(2026, 7, 24, 9, 0))), now), TickAction::Idle);
    }

}
