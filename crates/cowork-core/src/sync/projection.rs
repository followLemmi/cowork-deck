//! The runtime store on one side, the repository on the other, and the
//! translation between them.
//!
//! # Why a projection at all
//!
//! `workspaces.json` is one array, and one array is one conflict surface. Two
//! machines each adding a different workspace touch the same file on the same
//! lines, and a bad resolution there is #117 again: one unreadable record, and
//! the next save makes the emptiness permanent. Split into a file per workspace,
//! those two machines touch different files and git has nothing to resolve.
//!
//! # Why hand-written wire types
//!
//! Serialising the model directly would be less code and exactly wrong: a field
//! added to `Workspace` later would travel by default, which is the same failure
//! the ignore file is written inside out to avoid (`manifest`).
//!
//! Every `project_*` below destructures its input exhaustively — no `..` — so a
//! new field on the model does not compile until somebody decides whether it
//! travels. That decision is the whole point, and a compiler error is a better
//! place to be asked for it than a code review.

use crate::model::{
    RepoName, Schedule, Skill, Tracked, TrackerConfig, TrackerProvider, TrackerRoot, Workspace, WorkspaceGithub,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- paths

/// `{workspace_id}/workspace.json` — beside the memory it describes, not above
/// it. The sidecar reads the first path segment as a scope, so a `workspaces/`
/// prefix would collapse every workspace into one (ADR-0004); and the walk
/// indexes only `.md`, so this file is invisible to it.
pub fn workspace_path(root: &Path, id: &str) -> PathBuf {
    root.join(id).join("workspace.json")
}

pub fn scenario_path(root: &Path, id: &str) -> PathBuf {
    root.join("scenarios").join(format!("{id}.json"))
}

/// The journal is append-only, so each machine gets its own file. Two machines
/// appending to one would conflict on every single sync.
pub fn runs_shard(root: &Path, machine_id: &str) -> PathBuf {
    root.join("runs").join(machine_id).join("runs.jsonl")
}

/// The label beside the shard it names.
///
/// This is the answer to the question `machine.rs` deliberately left open: with
/// the label local-only, the repository could not say which shard was the
/// laptop, and a history screen reduced to "another machine" is no use to
/// someone with three.
///
/// It does mean the host's name reaches the repository. That is a small
/// disclosure into a private, single-owner store that already holds the person's
/// session history — and it does *not* undo the reason the id is random. That
/// reason is stability: a machine gets renamed, and an id derived from the
/// hostname would split its journal in two at the moment it happened.
pub fn machine_label_path(root: &Path, machine_id: &str) -> PathBuf {
    root.join("runs").join(machine_id).join("machine.json")
}

// ---------------------------------------------------------------- workspaces

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WireGithub {
    pub host: String,
    pub login: String,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "gitName")]
    pub git_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "gitEmail")]
    pub git_email: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WireWorkspace {
    pub id: String,
    pub name: String,
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github: Option<WireGithub>,
    /// Board providers that mean the same thing on any machine: the GitHub
    /// issues of the workspace's own repository, or `.cowork/tasks` inside its
    /// folder. Both are relative to a path that is resolved locally.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracker: Vec<WireTracker>,
    /// The other repository whose GitHub issues are the tracker. Beside `tracker`
    /// and not in it: a build that does not know a kind there cannot read the whole
    /// workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracker_repo: Option<String>,
    /// The remote this workspace's folder points at.
    ///
    /// It travels because it is the only thing that can carry identity between
    /// machines: the id is generated locally, and the path is one machine's
    /// disk. A machine that has never seen this project has nothing else to
    /// recognise it by, and without this field two records for one project stay
    /// two records forever (#348).
    ///
    /// Absent when the folder has no remote, and when the record has never been
    /// resolved on the machine that wrote it. Both mean the same thing to a
    /// reader — this record offers no identity — which is why they are one
    /// value here and two on the local side (`model::WorkspaceRepo`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// A folder-based board pointed somewhere only this machine knows about.
    ///
    /// The path itself cannot travel, so what travels is the fact that there was
    /// one — otherwise the configuration vanishes silently and the person is
    /// left to work out that their board used to exist. #316 is what asks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tracker_needs_path: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WireTracker {
    Github,
    ProjectFolder,
}

/// Everything a workspace record loses on the way out.
///
/// `path` is this machine's disk. `ssh_key` is a path to a private key, and a
/// path to a key on a machine that does not have it is worse than nothing: it
/// makes `GIT_SSH_COMMAND` name a file that is not there. `previous_location`
/// records where cards used to be *here*, which is meaningless anywhere else.
///
/// `repo` is the one field that is half local and half not: the cached answer
/// records the folder it was read in, which is this machine's disk, and the URL
/// inside it is the same string everywhere. So the URL travels and the rest of
/// the record does not.
pub fn project_workspace(ws: &Workspace) -> WireWorkspace {
    // Exhaustive on purpose. A new field must not compile until it is decided.
    let Workspace { id, name, path: _this_machines_disk, color, github, tracker, repo } = ws;
    let repo = repo.as_ref().and_then(|r| r.url.as_deref());

    let github = github.as_ref().map(|g| {
        let WorkspaceGithub { host, login, git_name, git_email, ssh_key: _a_local_key } = g;
        WireGithub {
            host: host.clone(),
            login: login.clone(),
            git_name: git_name.clone(),
            git_email: git_email.clone(),
        }
    });

    let (mut wire_tracker, mut tracker_repo, mut needs_path) = (Vec::new(), None, false);
    if let Some(t) = tracker {
        let TrackerConfig { tracker, previous_location: _local_history, version: _local_format } = t;
        let all = match tracker {
            Tracked::None => &[][..],
            Tracked::One(t) => std::slice::from_ref(t),
            Tracked::Several(all) => all,
        };
        for p in all {
            match p {
                TrackerProvider::GitHub { repo: None } => wire_tracker.push(WireTracker::Github),
                TrackerProvider::GitHub { repo: Some(r) } => tracker_repo = Some(r.as_str().to_string()),
                TrackerProvider::Fs { root: TrackerRoot::Project } => {
                    wire_tracker.push(WireTracker::ProjectFolder)
                }
                TrackerProvider::Fs { root: TrackerRoot::Path { .. } } => needs_path = true,
                // Its account is this machine's alone, so another could do nothing
                // with it. That one is connected and bound there.
                TrackerProvider::Jira(_) => {}
                // Written by a newer build. It round-trips verbatim in the local
                // store (#117) but must not be re-published from here: this build
                // cannot tell whether it names a path, an account or a secret.
                TrackerProvider::Unknown(_) => {}
            }
        }
    }

    WireWorkspace {
        id: id.clone(),
        name: name.clone(),
        color: color.clone(),
        github,
        repo: repo.map(str::to_string),
        tracker: wire_tracker,
        tracker_repo,
        tracker_needs_path: needs_path,
    }
}

/// Whether every build says this tracker on the wire, so that a record without it
/// means there is none.
fn travels(t: &Tracked) -> bool {
    use TrackerProvider::{Fs, GitHub};
    matches!(t, Tracked::None | Tracked::One(GitHub { repo: None } | Fs { root: TrackerRoot::Project }))
}

/// A wire record back into a local one.
///
/// `local` is the record already here under this id, when there is one. Its
/// machine-local fields survive: the arriving record has nothing to say about
/// this machine's disk, and letting it blank a working path would break a
/// workspace on every pull.
pub fn merge_workspace(wire: &WireWorkspace, local: Option<&Workspace>) -> Workspace {
    let repo = wire.tracker_repo.clone().and_then(|r| RepoName::try_from(r).ok());
    let arrived: Vec<TrackerProvider> = wire
        .tracker
        .iter()
        .map(|t| match t {
            WireTracker::Github => TrackerProvider::GitHub { repo: None },
            WireTracker::ProjectFolder => TrackerProvider::Fs { root: TrackerRoot::Project },
        })
        .chain(repo.map(|r| TrackerProvider::GitHub { repo: Some(r) }))
        .collect();
    let arrived = Tracked::from(arrived);

    let tracker = match (local.and_then(|l| l.tracker.as_ref()), &arrived) {
        // What this machine has and the record does not speak of is kept: a folder
        // of its own, a tracker this build or the other one cannot read, and which
        // of several was chosen here.
        (Some(l), Tracked::None) if !travels(&l.tracker) => Some(l.clone()),
        (Some(l), Tracked::Several(_)) if matches!(l.tracker, Tracked::One(_)) => Some(l.clone()),
        // Nothing arrived and nothing is here: no tracker, rather than an empty
        // one, which reads as "configured, with no sources".
        (None, Tracked::None) => None,
        (None, _) => Some(TrackerConfig {
            tracker: arrived,
            previous_location: None,
            version: crate::model::TRACKER_CONFIG_VERSION,
        }),
        // Keep this machine's `previous_location` and format version: both
        // describe cards on this disk, and the arriving record never saw them.
        (Some(l), _) => Some(TrackerConfig {
            tracker: arrived,
            previous_location: l.previous_location.clone(),
            version: l.version,
        }),
    };

    Workspace {
        id: wire.id.clone(),
        name: wire.name.clone(),
        color: wire.color.clone(),
        // Empty means "not resolved on this machine yet" — #316 asks, and until
        // it does the record is still worth having, because its memory is
        // searchable without the folder existing.
        path: local.map(|l| l.path.clone()).unwrap_or_default(),
        github: wire.github.as_ref().map(|g| WorkspaceGithub {
            host: g.host.clone(),
            login: g.login.clone(),
            git_name: g.git_name.clone(),
            git_email: g.git_email.clone(),
            ssh_key: local.and_then(|l| l.github.as_ref()).and_then(|g| g.ssh_key.clone()),
        }),
        tracker,
        // Local, like the path it was read beside — and re-derived rather than
        // carried, because the arriving record's answer describes the *other*
        // machine's checkout of the project. Blanking it here would only mean
        // asking git again on the next cycle, which is what the cache exists to
        // avoid.
        repo: local.and_then(|l| l.repo.clone()),
    }
}

// ---------------------------------------------------------------- scenarios

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WireSchedule {
    pub preset: crate::model::SchedulePreset,
    #[serde(default)]
    pub defaults: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WireSkill {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub prompt: String,
    #[serde(rename = "workspaceId", default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<WireSchedule>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub works: bool,
}

/// A scenario travels; whether it *fires* does not.
///
/// `enabled` is left behind deliberately, and not merely defaulted to false on
/// arrival. Projected at all, the sequence is: machine B pulls the scenario
/// disabled, the person enables it there, the next pull from A sets it back, and
/// a scheduled scenario silently stops running. The codebase already draws this
/// line once — the schedule *definition* lives on the `Skill` and the runtime
/// `lastRun` lives in `schedule_state.json` "so editing a scenario cannot
/// clobber it" (`model.rs`). `enabled` belongs on the same side of it.
///
/// Without that, a scenario firing at 03:00 fires at 03:00 on both machines: two
/// commits, two pull requests, or two digests.
///
/// A **migrated** pin stays behind for the same reason. `pinned_by_migration`
/// marks a `workspace_id` the #249 migration read off this machine's
/// `ui_state.activeWorkspaceId`, which is a statement about this machine and not
/// about the scenario. Published, it would arrive on a machine that never chose
/// that workspace and move an unattended nightly job into it — the very thing
/// #249 is about, taking the long way round. A pin somebody ticked carries no
/// mark and travels normally.
pub fn project_skill(sk: &Skill) -> WireSkill {
    let Skill { id, name, icon, prompt, workspace_id, schedule, works, pinned_by_migration } = sk;
    WireSkill {
        works: *works,
        id: id.clone(),
        name: name.clone(),
        icon: icon.clone(),
        prompt: prompt.clone(),
        workspace_id: if *pinned_by_migration { None } else { workspace_id.clone() },
        schedule: schedule.as_ref().map(|s| {
            let Schedule { preset, defaults, enabled: _this_machines_choice } = s;
            WireSchedule {
                preset: preset.clone(),
                defaults: defaults.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            }
        }),
    }
}

/// Arriving scenario into a local one. A schedule that is already enabled here
/// stays enabled; one arriving for the first time is off until someone says
/// otherwise on this machine.
///
/// A migrated pin survives an arrival that carries none, which is the other half
/// of leaving it behind in `project_skill`: the publisher's copy is unpinned
/// precisely *because* this machine's answer was never sent, so taking its
/// `None` would erase the pin here and leave an enabled schedule refusing with
/// `no-workspace`. A pin somebody ticked is unmarked and still yields to the
/// wire — unpinning a scenario on one machine has to reach the others.
pub fn merge_skill(wire: &WireSkill, local: Option<&Skill>) -> Skill {
    let was_enabled = local
        .and_then(|l| l.schedule.as_ref())
        .map(|s| s.enabled)
        .unwrap_or(false);
    let migrated_pin = local
        .filter(|l| l.pinned_by_migration && wire.workspace_id.is_none())
        .and_then(|l| l.workspace_id.clone());

    Skill {
        works: wire.works,
        id: wire.id.clone(),
        name: wire.name.clone(),
        icon: wire.icon.clone(),
        prompt: wire.prompt.clone(),
        pinned_by_migration: migrated_pin.is_some(),
        workspace_id: migrated_pin.or_else(|| wire.workspace_id.clone()),
        schedule: wire.schedule.as_ref().map(|s| Schedule {
            preset: s.preset.clone(),
            defaults: s.defaults.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            enabled: was_enabled,
        }),
    }
}

// ---------------------------------------------------------------- run journal

/// Every shard's lines, oldest first, for a history screen that wants the whole
/// story rather than this machine's half of it.
///
/// Shards are read in id order and concatenated, not interleaved by timestamp:
/// the journal's own folding already keys on run id, and two machines' clocks
/// are not comparable closely enough to justify pretending otherwise.
#[allow(dead_code)] // Read by the history screen once it shows every machine's runs, not only this one's.
pub fn read_run_shards(root: &Path) -> Vec<String> {
    let dir = root.join("runs");
    let mut shards: Vec<PathBuf> = match std::fs::read_dir(&dir) {
        Ok(entries) => entries
            .flatten()
            .map(|e| e.path().join("runs.jsonl"))
            .filter(|p| p.is_file())
            .collect(),
        Err(_) => return Vec::new(),
    };
    shards.sort();

    let mut out = Vec::new();
    for p in shards {
        if let Ok(s) = std::fs::read_to_string(&p) {
            out.extend(s.lines().filter(|l| !l.trim().is_empty()).map(|l| l.to_string()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PreviousLocation, SchedulePreset};

    fn ws() -> Workspace {
        Workspace {
            id: "ws-1".into(),
            name: "cowork-deck".into(),
            path: "/Users/someone/code/cowork-deck".into(),
            color: "#8ab4f8".into(),
            github: Some(WorkspaceGithub {
                host: "github.com".into(),
                login: "followLemmi".into(),
                git_name: Some("Someone".into()),
                git_email: Some("someone@example.com".into()),
                ssh_key: Some("/Users/someone/.ssh/id_ed25519".into()),
            }),
            tracker: Some(TrackerConfig {
                tracker: Tracked::Several(vec![
                    TrackerProvider::GitHub { repo: None },
                    TrackerProvider::Fs { root: TrackerRoot::Project },
                ]),
                previous_location: Some(PreviousLocation {
                    root: "/Users/someone/old".into(),
                    project: "cowork-deck".into(),
                    was_project_root: true,
                }),
                version: 3,
            }),
            repo: Some(crate::model::WorkspaceRepo {
                url: Some("https://github.com/followLemmi/cowork-deck".into()),
                from: "/Users/someone/code/cowork-deck".into(),
                resolver: crate::sync::identity::RESOLVER,
            }),
        }
    }

    fn sk() -> Skill {
        Skill {
            works: false,
            id: "sk-1".into(),
            name: "Nightly digest".into(),
            icon: "📰".into(),
            prompt: "Summarise {{branch}}".into(),
            workspace_id: Some("ws-1".into()),
            schedule: Some(Schedule {
                preset: SchedulePreset::Daily { hour: 3, minute: 0 },
                defaults: [("branch".to_string(), "dev".to_string())].into_iter().collect(),
                enabled: true,
            }),
            pinned_by_migration: false,
        }
    }

    #[test]
    fn no_absolute_path_survives_the_projection() {
        let json = serde_json::to_string(&project_workspace(&ws())).unwrap();
        for leak in [
            "/Users/someone/code/cowork-deck",
            "/Users/someone/.ssh/id_ed25519",
            "/Users/someone/old",
        ] {
            assert!(!json.contains(leak), "{leak} reached the wire format: {json}");
        }
        // And nothing that merely looks like one, either.
        assert!(!json.contains("/Users/"), "a path leaked: {json}");
    }

    #[test]
    fn a_workspace_round_trips_apart_from_what_is_local() {
        let original = ws();
        let back = merge_workspace(&project_workspace(&original), Some(&original));
        assert_eq!(back.id, original.id);
        assert_eq!(back.name, original.name);
        assert_eq!(back.color, original.color);
        assert_eq!(back.path, original.path, "the local path is kept, not carried");
        let (a, b) = (back.github.unwrap(), original.github.unwrap());
        assert_eq!(a.login, b.login);
        assert_eq!(a.git_email, b.git_email);
        assert_eq!(a.ssh_key, b.ssh_key, "the local key path is kept, not carried");
        let t = back.tracker.unwrap();
        assert!(matches!(t.tracker, Tracked::Several(ref all) if all.len() == 2));
        assert!(t.previous_location.is_some(), "local card history survives a pull");
    }

    #[test]
    fn a_workspace_arriving_for_the_first_time_has_no_path() {
        let arrived = merge_workspace(&project_workspace(&ws()), None);
        assert!(arrived.path.is_empty(), "there is no local path to invent");
        assert!(arrived.github.unwrap().ssh_key.is_none(), "nor a local key");
        assert!(arrived.tracker.unwrap().previous_location.is_none());
        assert!(arrived.repo.is_none(), "nor an answer about a folder that is not here");
    }

    /// The one field that is half local and half not. Recognising a duplicate
    /// needs the URL on the wire; nothing needs the folder it was read in.
    #[test]
    fn the_repository_travels_and_the_folder_it_was_read_in_does_not() {
        let wire = project_workspace(&ws());
        assert_eq!(wire.repo.as_deref(), Some("https://github.com/followLemmi/cowork-deck"));
        assert!(!serde_json::to_string(&wire).unwrap().contains("/Users/"));

        let no_remote = {
            let mut w = ws();
            w.repo = Some(crate::model::WorkspaceRepo {
                url: None,
                from: "/Users/someone/code/cowork-deck".into(),
                resolver: crate::sync::identity::RESOLVER,
            });
            project_workspace(&w)
        };
        assert_eq!(no_remote.repo, None, "a folder with no remote offers no identity");
    }

    /// The arriving record's answer describes the *other* machine's checkout.
    /// Keeping this machine's own is what stops the next cycle asking git again.
    #[test]
    fn a_pull_keeps_this_machines_answer_about_its_own_folder() {
        let local = ws();
        let mut wire = project_workspace(&local);
        wire.repo = Some("https://github.com/someone-else/fork".into());
        let merged = merge_workspace(&wire, Some(&local));
        assert_eq!(merged.repo, local.repo);
    }

    /// The failure this guards is quiet: a pull blanking a path that works,
    /// leaving a workspace that cannot start a session.
    #[test]
    fn a_pull_never_blanks_a_resolved_path() {
        let local = ws();
        let mut wire = project_workspace(&local);
        wire.name = "renamed elsewhere".into();
        let merged = merge_workspace(&wire, Some(&local));
        assert_eq!(merged.name, "renamed elsewhere", "shared fields do arrive");
        assert_eq!(merged.path, local.path, "local ones do not");
    }

    #[test]
    fn a_folder_board_becomes_a_question_rather_than_vanishing() {
        let mut w = ws();
        w.tracker.as_mut().unwrap().tracker =
            Tracked::One(TrackerProvider::Fs { root: TrackerRoot::Path { path: "/Users/someone/vault".into() } });
        let wire = project_workspace(&w);
        assert!(wire.tracker.is_empty(), "the path cannot travel");
        assert!(wire.tracker_needs_path, "but the fact that there was one must");
        assert!(!serde_json::to_string(&wire).unwrap().contains("/Users/"));
    }

    /// A provider written by a newer build round-trips in the local store (#117)
    /// but must not be re-published: this build cannot tell whether it names a
    /// path, an account or a secret.
    #[test]
    fn an_unreadable_provider_is_not_republished() {
        let mut w = ws();
        w.tracker.as_mut().unwrap().tracker = Tracked::One(TrackerProvider::Unknown(
            serde_json::json!({"type": "jira", "token": "s3cret", "root": "/Users/someone/x"}),
        ));
        let json = serde_json::to_string(&project_workspace(&w)).unwrap();
        assert!(!json.contains("s3cret"), "a secret in a provider we cannot read: {json}");
        assert!(!json.contains("jira"), "{json}");
    }

    #[test]
    fn a_pull_keeps_the_tracker_the_record_cannot_speak_of() {
        let with = |t: Tracked| {
            let mut w = ws();
            w.tracker.as_mut().unwrap().tracker = t;
            w
        };
        let read = |w: &Workspace| serde_json::to_value(&w.tracker.as_ref().unwrap().tracker).unwrap();
        let named = TrackerProvider::GitHub { repo: Some(RepoName::try_from("acme/plans".to_string()).unwrap()) };
        let off = { let mut w = ws(); w.tracker = None; project_workspace(&w) };

        for kept in [
            TrackerProvider::Fs { root: TrackerRoot::Path { path: "/Users/someone/vault".into() } },
            TrackerProvider::Unknown(serde_json::json!({"type": "jira"})),
            named.clone(),
        ] {
            let here = with(Tracked::One(kept));
            assert_eq!(read(&merge_workspace(&project_workspace(&here), Some(&here))), read(&here));
            assert_eq!(read(&merge_workspace(&off, Some(&here))), read(&here), "an older build says nothing of it");
        }

        // Another repository arrives where there is none, and one chosen here is not
        // undone by a machine that has not chosen.
        let there = with(Tracked::One(named));
        assert_eq!(read(&merge_workspace(&project_workspace(&there), None)), read(&there));
        assert_eq!(read(&merge_workspace(&project_workspace(&ws()), Some(&there))), read(&there));

        let github = with(Tracked::One(TrackerProvider::GitHub { repo: None }));
        assert_eq!(read(&merge_workspace(&off, Some(&github))), serde_json::json!([]), "turned off there is off here");
    }

    #[test]
    fn a_scenario_travels_but_its_schedule_does_not_start_firing() {
        let wire = project_skill(&sk());
        assert!(
            !serde_json::to_string(&wire).unwrap().contains("enabled"),
            "enabled must not be on the wire at all"
        );
        let arrived = merge_skill(&wire, None);
        assert_eq!(arrived.prompt, sk().prompt);
        let s = arrived.schedule.expect("the schedule itself travels");
        assert!(!s.enabled, "off until this machine says otherwise");
        assert_eq!(s.preset, sk().schedule.unwrap().preset, "and arrives intact");
    }

    /// The regression that "arrives disabled" would not have caught: enable it
    /// here, pull again, and it must not switch itself back off.
    #[test]
    fn a_later_pull_does_not_disable_what_this_machine_enabled() {
        let wire = project_skill(&sk());
        let here = merge_skill(&wire, None);
        let mut here = here;
        here.schedule.as_mut().unwrap().enabled = true;

        let again = merge_skill(&wire, Some(&here));
        assert!(
            again.schedule.unwrap().enabled,
            "a pull must not clobber this machine's choice"
        );
    }

    /// The migration's pin is this machine's answer, and #249 is exactly about
    /// an unattended session landing in a workspace nobody chose — publishing it
    /// would hand every other machine that same coin flip, one pull later.
    #[test]
    fn a_migrated_pin_does_not_travel() {
        let mut local = sk();
        local.pinned_by_migration = true;
        let wire = project_skill(&local);
        assert_eq!(wire.workspace_id, None, "the inferred pin stays on this machine");
        assert!(
            !serde_json::to_string(&wire).unwrap().contains("workspaceId"),
            "and is not on the wire at all"
        );
        assert_eq!(project_skill(&sk()).workspace_id.as_deref(), Some("ws-1"), "a real pin still travels");
    }

    /// The other half of leaving it behind: the publisher's copy is unpinned
    /// *because* we never sent ours, so a pull must not read its `None` as
    /// "somebody unpinned this" and strand an enabled schedule with no
    /// workspace to run in.
    #[test]
    fn a_pull_does_not_erase_a_migrated_pin() {
        let mut here = sk();
        here.pinned_by_migration = true;
        let elsewhere = WireSkill { workspace_id: None, ..project_skill(&sk()) };

        let back = merge_skill(&elsewhere, Some(&here));
        assert_eq!(back.workspace_id.as_deref(), Some("ws-1"));
        assert!(back.pinned_by_migration, "still this machine's guess, still off the wire");
    }

    /// And unpinning by hand still reaches the other machines: only the mark
    /// buys the exemption above.
    #[test]
    fn a_pull_does_erase_a_pin_somebody_chose() {
        let here = sk();
        let elsewhere = WireSkill { workspace_id: None, ..project_skill(&sk()) };
        assert_eq!(merge_skill(&elsewhere, Some(&here)).workspace_id, None);
    }

    /// A repin made anywhere wins over the guess — the arriving answer is
    /// somebody's, and this machine's was not.
    #[test]
    fn an_arriving_pin_replaces_a_migrated_one() {
        let mut here = sk();
        here.pinned_by_migration = true;
        let elsewhere = WireSkill { workspace_id: Some("ws-2".into()), ..project_skill(&sk()) };

        let back = merge_skill(&elsewhere, Some(&here));
        assert_eq!(back.workspace_id.as_deref(), Some("ws-2"));
        assert!(!back.pinned_by_migration);
    }

    #[test]
    fn two_machines_write_different_files() {
        let root = Path::new("/tmp/root");
        assert_ne!(runs_shard(root, "m-1"), runs_shard(root, "m-2"));
        assert_eq!(workspace_path(root, "ws-1"), root.join("ws-1/workspace.json"));
        assert_eq!(scenario_path(root, "sk-1"), root.join("scenarios/sk-1.json"));
    }

    #[test]
    fn the_journal_is_read_across_every_shard() {
        let root = std::env::temp_dir().join(format!("cd-shards-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (m, lines) in [("m-1", "a\nb\n"), ("m-2", "c\n")] {
            let p = runs_shard(&root, m);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, lines).unwrap();
        }
        // A shard directory with no journal yet, and a blank line in one.
        std::fs::create_dir_all(root.join("runs/m-3")).unwrap();

        assert_eq!(read_run_shards(&root), vec!["a", "b", "c"]);
        assert!(read_run_shards(Path::new("/nonexistent")).is_empty());

        std::fs::remove_dir_all(&root).unwrap();
    }
}
