//! Which tracker a workspace has, and everything done to its cards. Resolves a
//! workspace id to a provider and keeps every path and config decision on this
//! side, so no client ever learns that cards are files.
//!
//! Nothing here is quick. A GitHub board's `tasks_list` is a repository lookup
//! plus a page per state, and a file board's is a directory that may be on a
//! network mount, so a caller must not be a thread anybody is waiting on.

use super::Core;
use crate::model::{RepoName, Tracked, TrackerConfig,
        TrackerProvider, TrackerRoot, Workspace, TRACKER_CONFIG_VERSION,
};
use crate::tasks::frontmatter::slugify;
use crate::tasks::fs::{FsTaskProvider, RootCreation};
use crate::tasks::board::{BoardConfig, KindId, StepId};
use crate::tasks::model::{Task, TaskDraft, TaskError, TaskOrigin};
use crate::tasks::provider::{TaskPatch, TaskProvider};
use std::path::PathBuf;

/// The one folder cowork-deck creates inside a picked tracker path. Every
/// project's cards live in a subfolder of it, so pointing three workspaces at
/// one vault grows one directory there instead of three interleaved with
/// whatever the person keeps in it.
pub const TRACKER_CONTAINER: &str = "cowork-deck-tasks";

/// Where the cards go inside the folder the human picked, and the folder that
/// has to exist for the rest of it to be ours.
struct RootLayout {
    /// The effective root: where the cards live.
    root: PathBuf,
    /// An ancestor of `root` that must already exist. Everything below it is
    /// ours to create, so it is what a typo'd path is caught by.
    base: PathBuf,
}

/// Where the cards go inside the folder the human picked.
///
/// Returns the base as well as the root because they are one decision: which
/// recognition case applies fixes both, and the root is only *below* the picked
/// folder in the ordinary case. Whenever the pick is already part of our layout
/// the base is the container, since that is the ancestor the root actually
/// hangs off — pairing the root with the picked folder instead made the
/// creation of a sibling depend on a folder with no authority over it.
///
/// Recognition is name-based on purpose. `resolve_root` runs on every list,
/// count and watcher sync, and asking the filesystem "does this folder look
/// like one of ours" would make all of them depend on a directory read that can
/// fail. A folder the person happens to have named `cowork-deck-tasks` is
/// treated as ours, which is the answer we would want anyway.
fn append_layout(picked: &std::path::Path, slug: &str) -> RootLayout {
    // The container, or anything in it: only this project's folder there will do.
    // Asked of every level above the pick, because a workspace can be renamed, so its
    // folder in the container is not known by its name, and because a folder further
    // down would otherwise get a container of its own inside ours (#86).
    if let Some(ours) = picked.ancestors().find(|a| a.file_name().is_some_and(|n| n == TRACKER_CONTAINER)) {
        return RootLayout { root: ours.join(slug), base: ours.to_path_buf() };
    }
    RootLayout {
        root: picked.join(TRACKER_CONTAINER).join(slug),
        base: picked.to_path_buf(),
    }
}

/// What a workspace's tracker *is*, as opposed to where its files are.
///
/// `resolve_root` answers one question — where do the card files live — and
/// `None` from it means "there are none", which is the right answer both for an
/// unconfigured workspace and for a GitHub-backed one. Seven of its eight
/// callers want precisely that (decision 2); this enum is for the two places
/// that need to tell those two cases apart: the provider choice and the session
/// environment.
pub enum TrackerKind {
    Fs { root: PathBuf, creation: RootCreation },
    /// `repo` only where it is another than the workspace's own folder is of, which
    /// `gh` resolves once per app run (decision 11). See [`issue_repo_for`].
    GitHub { repo: Option<RepoName> },
    Jira(crate::jira::Scope),
}

pub fn tracker_kind(ws: &Workspace) -> Option<TrackerKind> {
    let cfg = ws.tracker.as_ref()?;
    match cfg.one()? {
        TrackerProvider::Fs { .. } => {
            let (root, creation) = resolve_root(ws)?;
            Some(TrackerKind::Fs { root, creation })
        }
        TrackerProvider::GitHub { repo } => Some(TrackerKind::GitHub { repo: repo.clone() }),
        TrackerProvider::Jira(scope) => Some(TrackerKind::Jira(scope.clone())),
        // A source a newer build wrote (Task 2). There is nothing here to list
        // from, and resolving it as anything else would act on a folder nobody
        // named. The board says so in words — see Task 8's capabilities branch.
        TrackerProvider::Unknown(_) => None,
    }
}

/// The provider root for a workspace, plus how much of it we may create.
/// `None` means "no tracker configured" — a legal, non-error state.
pub fn resolve_root(ws: &Workspace) -> Option<(PathBuf, RootCreation)> {
    let cfg = ws.tracker.as_ref()?;
    match cfg.one()? {
        TrackerProvider::Fs { root: TrackerRoot::Project } => Some((
            PathBuf::from(&ws.path).join(".cowork").join("tasks"),
            RootCreation::Always,
        )),
        TrackerProvider::Fs { root: TrackerRoot::Path { path } } => {
            // Slugified, not joined verbatim: a workspace name is free text,
            // and `join("../..")` would put the cards outside the picked
            // folder entirely. `slugify` yields exactly one component and never
            // returns empty.
            //
            // The base comes from the same call as the root, so the two cannot
            // disagree about which folder the root hangs off.
            let layout = append_layout(std::path::Path::new(path), &slugify(&ws.name));
            Some((layout.root, RootCreation::InsideExisting { base: layout.base }))
        }
        // Not a path-shaped tracker at all. `None` is the same answer as "no
        // tracker configured", and it is correct for every path-shaped caller: no
        // watcher and no step rewrite. A caller that needs to know which tracker it
        // is asks `tracker_kind`.
        TrackerProvider::GitHub { .. } | TrackerProvider::Jira(_) => None,
        // A source this build cannot read has no root here — same answer as no
        // tracker at all, and the board says which of the two it is (#117).
        TrackerProvider::Unknown(_) => None,
    }
}

fn workspace(state: &Core, id: &str) -> Result<Workspace, String> {
    state.store().workspaces()
        .into_iter()
        .find(|w| w.id == id)
        .ok_or_else(|| format!("workspace not found: {id}"))
}

/// `owner/name` of the repository whose issues are a workspace's tracker: the one
/// it names, or the one its folder is of. Only issues are read there. Branches and
/// pull requests are the folder's repository's, whatever the tracker is.
pub(crate) fn issue_repo_for(state: &Core, workspace_id: &str, named: Option<&RepoName>) -> Result<String, String> {
    match named {
        Some(repo) => Ok(repo.as_str().to_string()),
        None => super::github::repo_facts_for(state, workspace_id).map(|f| f.repo),
    }
}

/// Why a tracker that is on record cannot be used. `None` where it can, or where
/// there is none.
fn unusable(ws: &Workspace) -> Option<&'static str> {
    match &ws.tracker.as_ref()?.tracker {
        Tracked::Several(_) => Some(
            "this workspace has several trackers on record and works with one. Choose which to \
             keep in its settings. Nothing has been changed.",
        ),
        // Both possibilities, because nothing here can tell them apart.
        Tracked::One(TrackerProvider::Unknown(_)) => Some(
            "this workspace's task source was saved by a newer version of the app, or \
             is damaged, and cannot be read here. Nothing has been changed.",
        ),
        Tracked::None | Tracked::One(_) => None,
    }
}

/// What the six file-backed commands say to a workspace whose board is GitHub
/// issues. One message, in one place: six variations on it would drift.
const FILE_ONLY: &str =
    "this needs a folder-backed tracker — this workspace's issues are on GitHub or in Jira";

/// The concrete provider, for the callers that need more than the trait: the
/// migration (`offer_for`), the step rewrite and the ⚙ editor. Each of those is
/// meaningless without a folder, and each refuses rather than pretending.
fn fs_provider_for(ws: &Workspace) -> Result<FsTaskProvider, String> {
    match tracker_kind(ws) {
        Some(TrackerKind::Fs { root, creation }) => {
            // Handed the board `board_for` decided rather than reading it again:
            // one decision, one configuration (decision 1).
            Ok(FsTaskProvider::with_board(root, creation, board_for(ws)))
        }
        Some(TrackerKind::GitHub { .. } | TrackerKind::Jira(_)) => Err(FILE_ONLY.to_string()),
        None => Err(unusable(ws).unwrap_or("not-configured").to_string()),
    }
}

/// The provider for everything that only needs the port.
///
/// `Box<dyn TaskProvider>` rather than an enum: an enum would make each
/// file-only command a compiler-checked `match`, which is attractive — but the
/// trait already exists, and one boxed value plus one narrowing function is less
/// machinery than an enum whose every arm has to be visited when Jira lands.
fn provider_for<'a>(
    state: &'a Core,
    ws: &Workspace,
) -> Result<Box<dyn TaskProvider + 'a>, String> {
    match tracker_kind(ws) {
        Some(TrackerKind::Fs { .. }) => Ok(Box::new(fs_provider_for(ws)?)),
        Some(TrackerKind::GitHub { repo }) => {
            // **No I/O here.** Both closures borrow the state and run only when
            // the provider is actually used, so building a provider for a
            // workspace whose `gh` is missing succeeds — and the failure lands on
            // the list call, where the frontend can turn it into "Set up gh"
            // rather than "no tracker is configured". Resolving the repository
            // here instead is the single change that would make all three of
            // decision 9's unavailable states unreachable.
            let id = ws.id.clone();
            let repo_id = id.clone();
            Ok(Box::new(crate::tasks::gh_issues::GhIssueProvider::new(
                Box::new(move || issue_repo_for(state, &repo_id, repo.as_ref())),
                Box::new(move |argv, stdin| match stdin {
                    Some(body) => super::github::run_gh_with_stdin(state, &id, argv, body),
                    None => super::github::run_gh_for_workspace(state, &id, argv),
                }),
            )))
        }
        Some(TrackerKind::Jira(scope)) => Ok(Box::new(crate::jira::JiraProvider::new(&state.jira, scope))),
        None => Err(unusable(ws).unwrap_or("not-configured").to_string()),
    }
}

/// The board a GitHub workspace has: two steps, synthesized, not editable.
///
/// One terminal step and no working step. The consequences fall out of code that
/// already exists: `workingStep(cfg)` returns null, so the launch button's
/// pre-launch move is skipped (`sessions.ts:241`) and `isStale` is always false
/// (`tasks.ts:131`) — while `derivedStatus` still reports "working" from a live
/// session, so the "in progress" chip keeps working. "In progress" was never
/// stored, so there is nothing to store here.
///
/// `kinds` is non-empty only because `BoardConfig::validate` rejects `NoKinds`;
/// nothing reads it, because no issue carries a kind.
pub fn github_board() -> BoardConfig {
    BoardConfig {
        v: 1,
        steps: vec![
            crate::tasks::board::Step {
                id: StepId("open".into()),
                label: "Open".into(),
                terminal: false,
                working: false,
            },
            crate::tasks::board::Step {
                id: StepId("closed".into()),
                label: "Closed".into(),
                terminal: true,
                working: false,
            },
        ],
        kinds: vec![crate::tasks::board::Kind {
            id: KindId("issue".into()),
            label: "Issue".into(),
        }],
    }
}

/// Which board a workspace has, decided in one place.
pub fn board_for(ws: &Workspace) -> BoardConfig {
    match tracker_kind(ws) {
        // Jira's states are the project's own and asked for where they are needed, by
        // `Core::tasks_steps`: this only tells open from done.
        Some(TrackerKind::GitHub { .. } | TrackerKind::Jira(_)) => github_board(),
        Some(TrackerKind::Fs { root, .. }) => crate::tasks::board::load_or_create(&root),
        // Unconfigured: the caller has already decided there is no provider.
        None => BoardConfig::default_config(),
    }
}

/// The largest page the board may ask for, per state.
///
/// Not a limit on how many issues exist — a limit on how much one poll may cost.
/// The board grows its page 50 at a time from a button press, so reaching this
/// takes ten deliberate clicks; past it the answer is a search, not a longer
/// list. Named so the frontend's own ceiling (`issues.ts`) has something to
/// agree with.
pub const MAX_PAGE_LIMIT: usize = 500;

impl Core {
    /// Every card the workspace's source will give up, one page at a time.
    ///
    /// `limit` is how many rows per state to ask a paging source for, or `None` for
    /// its own default. It is clamped rather than trusted: it arrives from the
    /// frontend and reaches `gh issue list -L`, where an accidental six-figure page
    /// would paginate GitHub until it timed out — on a poll that repeats every 30 s.
    pub fn tasks_list(&self, workspace_id: String, limit: Option<usize>) -> Result<Vec<Task>, String> {
        let ws = workspace(self, &workspace_id)?;
        let p = provider_for(self, &ws)?;
        let cards = p
            .list_page(&ws.name, limit.map(|n| n.clamp(1, MAX_PAGE_LIMIT)))
            .map_err(|e| e.to_string())?;
        Ok(cards)
    }

    /// One card of this workspace's own. Another project's in the same folder is not
    /// found, nor is anything of another tracker.
    pub fn tasks_read(&self, workspace_id: &str, id: &str) -> Result<Task, String> {
        let ws = workspace(self, workspace_id)?;
        provider_for(self, &ws)?.read(&ws.name, id).map_err(|e| match e {
            TaskError::NotFound(id) => format!("There is no issue {id} in this project's tracker."),
            e => e.to_string(),
        })
    }

    /// File a card for a session, which it is marked with where the tracker can.
    pub fn tasks_file(&self, workspace_id: &str, title: &str, body: &str, session: &str) -> Result<Task, String> {
        let ws = workspace(self, workspace_id)?;
        let kinds = board_for(&ws).kinds;
        // The kind that says the least, where the board has it.
        let kind = kinds.iter().find(|k| k.id.as_str() == "task").or(kinds.first()).map(|k| k.id.clone());
        let draft = TaskDraft {
            title: title.to_string(),
            kind: kind.unwrap_or(KindId(String::new())),
            body: body.to_string(),
            project: ws.name.clone(),
            origin: TaskOrigin::Session,
            session: Some(session.to_string()),
        };
        provider_for(self, &ws)?.create(draft).map_err(|e| e.to_string())
    }

    /// Put a card of this workspace's own into another step.
    pub fn tasks_move(&self, workspace_id: &str, id: &str, to: &str) -> Result<Task, String> {
        let step = self.tasks_step(workspace_id, to)?.id;
        let card = self.tasks_read(workspace_id, id)?;
        if card.status == step {
            return Ok(card);
        }
        self.tasks_update(workspace_id.to_string(), id.to_string(), TaskPatch { status: Some(step), ..TaskPatch::default() })
    }

    /// The names of the steps a card can be in.
    pub fn tasks_steps(&self, workspace_id: &str) -> Result<Vec<String>, String> {
        let ws = workspace(self, workspace_id)?;
        match tracker_kind(&ws) {
            Some(TrackerKind::Jira(scope)) => self.jira.states(&scope),
            _ => Ok(board_for(&ws).step_ids()),
        }
    }

    /// The step called `name`, by its id or as a person sees it. Asks nobody: where a
    /// tracker has not said yet which it has, the name is taken as it is, and the move
    /// itself finds out.
    pub fn tasks_step(&self, workspace_id: &str, name: &str) -> Result<crate::tasks::board::Step, String> {
        let ws = workspace(self, workspace_id)?;
        if let Some(TrackerKind::Jira(scope)) = tracker_kind(&ws) {
            let step = |s: &str| crate::tasks::board::Step { id: StepId(s.into()), label: s.into(), terminal: false, working: false };
            let Some(known) = self.jira.known_states(&scope) else { return Ok(step(name)) };
            return known.iter().find(|s| s.eq_ignore_ascii_case(name)).map(|s| step(s)).ok_or_else(|| {
                format!("There is no state {name} in this project's tracker. There are {}.", known.join(", "))
            });
        }
        let board = board_for(&ws);
        let is = |s: &&crate::tasks::board::Step| s.id.as_str() == name || s.label.eq_ignore_ascii_case(name);
        board.steps.iter().find(is).cloned().ok_or_else(|| {
            format!("There is no state {name} in this project's tracker. There are {}.", board.step_ids().join(", "))
        })
    }

    /// Whether its tracker is on GitHub or in files, and not one a whole company reads.
    pub fn tracker_is_own(&self, workspace_id: &str) -> bool {
        workspace(self, workspace_id).ok().and_then(|ws| tracker_kind(&ws)).is_some_and(|k| !matches!(k, TrackerKind::Jira(_)))
    }

    /// What this workspace's tracker is, in words, if it has one that can be used.
    /// Asks nobody: the workspace's own repository is not named.
    pub fn tracker_name(&self, workspace_id: &str) -> Option<String> {
        let ws = workspace(self, workspace_id).ok()?;
        Some(match tracker_kind(&ws)? {
            TrackerKind::Fs { creation: RootCreation::Always, .. } => "the cards in this project's folder".to_string(),
            TrackerKind::Fs { root, .. } => {
                let home = std::env::var_os("HOME").and_then(|h| Some(format!("~/{}", root.strip_prefix(h).ok()?.display())));
                format!("the cards in {}", home.unwrap_or_else(|| root.display().to_string()))
            }
            TrackerKind::GitHub { repo: Some(repo) } => format!("the GitHub issues of {}", repo.as_str()),
            TrackerKind::Jira(scope) => scope.name(),
            TrackerKind::GitHub { repo: None } => "the GitHub issues of this repository".to_string(),
        })
    }

    /// Writes only the fields the caller names — see `TaskPatch`'s doc comment for why every field is
    /// optional.
    pub fn tasks_update(
        &self,
        workspace_id: String,
        id: String,
        patch: TaskPatch,
    ) -> Result<Task, String> {
        let ws = workspace(self, &workspace_id)?;
        let p = provider_for(self, &ws)?;
        p.update(&id, patch).map_err(|e| e.to_string())
    }
}

impl Core {
    /// Set a workspace's one tracker, or none. Moves nothing: cards and issues stay
    /// where they are, and what a task is linked to stays linked.
    pub fn save_tracker(&self, workspace_id: &str, tracker: Option<TrackerProvider>) -> Result<Workspace, String> {
        let mut ws = workspace(self, workspace_id)?;
        let had: Vec<TrackerProvider> = ws.tracker.take().map(|c| c.tracker.into()).unwrap_or_default();
        match &tracker {
            Some(TrackerProvider::Unknown(v)) => {
                // Kept where it is one of those on record, and never put there.
                if !had.iter().any(|t| matches!(t, TrackerProvider::Unknown(k) if k == v)) {
                    let repo = v.get("repo").and_then(|r| r.as_str()).unwrap_or_default();
                    return Err(match RepoName::try_from(repo.to_string()) {
                        Err(why) if v["type"] == "github-repo" => why,
                        _ => "this version of Cowork does not know that tracker".into(),
                    });
                }
            }
            Some(TrackerProvider::Fs { root: TrackerRoot::Path { path } }) => {
                let path = std::path::Path::new(path);
                if !path.is_absolute() || !path.is_dir() {
                    return Err(format!("there is no folder {}", path.display()));
                }
            }
            _ => {}
        }
        // As it was checked, so that what is on record is what works.
        let tracker = match tracker {
            Some(TrackerProvider::Jira(scope)) => Some(TrackerProvider::Jira(self.jira.check(&scope)?.scope)),
            tracker => tracker,
        };
        ws.tracker = tracker.map(|t| TrackerConfig {
            tracker: Tracked::One(t),
            version: TRACKER_CONFIG_VERSION,
        });
        self.save_workspace(ws)?;
        workspace(self, workspace_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::fs::{FsTaskProvider, RootCreation};

    fn ws(tracker: Option<TrackerConfig>) -> Workspace {
        Workspace {
            id: "w1".into(),
            name: "cowork-deck".into(),
            path: "/home/u/proj".into(),
            color: "#61afef".into(),
            github: None,
            tracker,
            repo: None,
        }
    }

    fn tracker(root: TrackerRoot) -> TrackerConfig {
        TrackerConfig {
            tracker: Tracked::One(TrackerProvider::Fs { root }),
            version: crate::model::TRACKER_CONFIG_VERSION,
        }
    }

    fn github_tracker() -> TrackerConfig {
        TrackerConfig {
            tracker: Tracked::One(TrackerProvider::GitHub { repo: None }),
            version: crate::model::TRACKER_CONFIG_VERSION,
        }
    }

    #[test]
    fn tracker_kind_tells_the_three_configurations_apart() {
        assert!(tracker_kind(&ws(None)).is_none());
        assert!(matches!(
            tracker_kind(&ws(Some(tracker(TrackerRoot::Project)))),
            Some(TrackerKind::Fs { .. })
        ));
        assert!(matches!(
            tracker_kind(&ws(Some(github_tracker()))),
            Some(TrackerKind::GitHub { repo: None })
        ));
    }

    /// A fourth configuration, from Task 2: a source written by a newer build.
    /// `None`, like an unconfigured workspace — there is nothing here that can
    /// list, create or resolve anything. What it must *not* do is resolve as
    /// `Fs` and start reading a folder that was never named.
    #[test]
    fn a_source_this_build_cannot_read_yields_no_provider() {
        let w = ws(Some(TrackerConfig {
            tracker: Tracked::One(TrackerProvider::Unknown(serde_json::json!({"type": "jira"}))),
            version: crate::model::TRACKER_CONFIG_VERSION,
        }));
        assert!(tracker_kind(&w).is_none());
        assert!(resolve_root(&w).is_none());
    }

    #[test]
    fn resolve_root_is_none_for_a_github_workspace() {
        assert!(resolve_root(&ws(Some(github_tracker()))).is_none());
    }

    /// It has to pass the same validation a hand-written board.json does, or the
    /// board would be drawn from a configuration the editor would refuse.
    #[test]
    fn the_synthesized_board_is_two_steps_and_valid() {
        let b = github_board();
        b.validate().expect("a synthesized board must be a legal one");
        assert_eq!(b.step_ids(), vec!["open".to_string(), "closed".to_string()]);
        assert!(b.is_terminal(&StepId("closed".into())));
        // No working step: an issue has no "in progress" state to write, and
        // `working: true` would make the launch button try to write one.
        // Non-empty only because `validate` rejects `NoKinds`; nothing reads it.
        assert_eq!(b.kinds.len(), 1);
    }

    #[test]
    fn board_for_synthesizes_the_github_board_and_can_never_fail_to_load_it() {
        let loaded = board_for(&ws(Some(github_tracker())));
        assert_eq!(loaded.step_ids(), vec!["open".to_string(), "closed".to_string()]);
    }

    #[test]
    fn board_for_reads_board_json_for_a_file_workspace() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(crate::tasks::board::BOARD_FILE),
            r#"{"steps":[{"id":"todo","label":"To do"},{"id":"done","label":"Done","terminal":true}],
                "kinds":[{"id":"task","label":"Task"}]}"#,
        )
        .unwrap();
        let w = ws(Some(tracker(TrackerRoot::Path {
            path: dir.path().to_string_lossy().to_string(),
        })));
        // The root resolves *below* the picked folder, so seed the file there too.
        let (root, _) = resolve_root(&w).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::copy(
            dir.path().join(crate::tasks::board::BOARD_FILE),
            root.join(crate::tasks::board::BOARD_FILE),
        )
        .unwrap();
        assert_eq!(board_for(&w).step_ids(), vec!["todo".to_string(), "done".to_string()]);
    }

    #[test]
    fn a_tracker_may_be_the_issues_of_another_repository() {
        let (core, _, _dir) = crate::core::tests::bare();
        core.save_workspace(ws(None)).unwrap();
        let read = |json| serde_json::from_value::<TrackerProvider>(json).unwrap();
        let w = core.save_tracker("w1", Some(read(serde_json::json!({"type": "github-repo", "repo": "acme/plans"})))).unwrap();
        let Some(TrackerKind::GitHub { repo }) = tracker_kind(&w) else { panic!("{:?}", w.tracker) };
        // Without `gh`, since nothing has to be looked up.
        assert_eq!(issue_repo_for(&core, "w1", repo.as_ref()).unwrap(), "acme/plans");

        let why = core.save_tracker("w1", Some(read(serde_json::json!({"type": "github-repo", "repo": "plans"})))).unwrap_err();
        assert!(why.contains("owner/name"), "{why}");
        let gone = TrackerProvider::Fs { root: TrackerRoot::Path { path: "/no/such/folder".into() } };
        assert!(core.save_tracker("w1", Some(gone)).unwrap_err().contains("no folder"));
        assert!(matches!(tracker_kind(&workspace(&core, "w1").unwrap()), Some(TrackerKind::GitHub { repo: Some(_) })));
    }

    #[test]
    fn project_root_lives_inside_the_workspace_and_is_ours_to_create() {
        let w = ws(Some(tracker(TrackerRoot::Project)));
        let (root, creation) = resolve_root(&w).expect("configured");
        assert_eq!(root, std::path::Path::new("/home/u/proj/.cowork/tasks"));
        assert_eq!(creation, RootCreation::Always);
    }

    #[test]
    fn an_external_root_gets_a_container_and_a_project_folder() {
        let w = ws(Some(tracker(TrackerRoot::Path { path: "/home/u/vault".into() })));
        let (root, creation) = resolve_root(&w).expect("configured");
        // One folder of ours in the person's space, not one per project.
        assert_eq!(root, std::path::Path::new("/home/u/vault/cowork-deck-tasks/cowork-deck"));
        assert_eq!(creation, RootCreation::InsideExisting { base: "/home/u/vault".into() });
    }

    #[test]
    fn picking_the_container_itself_does_not_nest_a_second_one() {
        // The case that matters in practice: after the first migration the
        // container exists, so it is what the picker shows and what a person
        // naturally chooses. A rule that only appended would hand them
        // cowork-deck-tasks/cowork-deck-tasks/cowork-deck.
        let w = ws(Some(tracker(TrackerRoot::Path {
            path: "/home/u/vault/cowork-deck-tasks".into(),
        })));
        let (root, creation) = resolve_root(&w).expect("configured");
        assert_eq!(root, std::path::Path::new("/home/u/vault/cowork-deck-tasks/cowork-deck"));
        // The base is still the picked folder, so only the project level is ours.
        assert_eq!(
            creation,
            RootCreation::InsideExisting { base: "/home/u/vault/cowork-deck-tasks".into() },
        );
    }

    #[test]
    fn picking_the_project_folder_itself_resolves_to_it_unchanged() {
        // Re-pointing the tracker at the folder the board already reads must be
        // a no-op, not another doubling.
        let w = ws(Some(tracker(TrackerRoot::Path {
            path: "/home/u/vault/cowork-deck-tasks/cowork-deck".into(),
        })));
        let (root, _) = resolve_root(&w).expect("configured");
        assert_eq!(root, std::path::Path::new("/home/u/vault/cowork-deck-tasks/cowork-deck"));
    }

    #[test]
    fn renaming_a_workspace_keeps_its_folder_beside_the_others_in_the_container() {
        // The pick is a project folder of ours, but the name has changed since,
        // so the slug no longer matches the folder it was named after. The root
        // must move to the renamed sibling inside the same container. Recognising
        // the leaf instead would give
        // `<container>/deck/cowork-deck-tasks/board` — a container nested in a
        // project folder, which is what this layout exists to prevent.
        let mut w = ws(Some(tracker(TrackerRoot::Path {
            path: "/home/u/vault/cowork-deck-tasks/deck".into(),
        })));
        w.name = "board".into();
        let (root, creation) = resolve_root(&w).expect("configured");
        assert_eq!(root, std::path::Path::new("/home/u/vault/cowork-deck-tasks/board"));
        // The base is the container, not the picked folder: the root is a sibling
        // of the pick, so the pick has no authority over it, and gating creation
        // on it would refuse a path inside a container that is entirely ours. A
        // vanished *container* still surfaces as RootMissing.
        assert_eq!(
            creation,
            RootCreation::InsideExisting { base: "/home/u/vault/cowork-deck-tasks".into() },
        );
    }

    #[test]
    fn a_folder_deeper_in_the_container_does_not_get_one_of_its_own() {
        let w = ws(Some(tracker(TrackerRoot::Path { path: "/home/u/vault/cowork-deck-tasks/deck/old".into() })));
        let (root, creation) = resolve_root(&w).expect("configured");
        assert_eq!(root, std::path::Path::new("/home/u/vault/cowork-deck-tasks/cowork-deck"));
        assert_eq!(creation, RootCreation::InsideExisting { base: "/home/u/vault/cowork-deck-tasks".into() });
    }

    #[test]
    fn a_folder_merely_sharing_the_project_name_is_an_ordinary_pick() {
        // Only a folder whose parent is the container counts as already ours.
        // Without the parent check, any folder named after the project would be
        // mistaken for one of ours and never get a container.
        let w = ws(Some(tracker(TrackerRoot::Path { path: "/home/u/cowork-deck".into() })));
        let (root, _) = resolve_root(&w).expect("configured");
        assert_eq!(
            root,
            std::path::Path::new("/home/u/cowork-deck/cowork-deck-tasks/cowork-deck"),
        );
    }

    #[test]
    fn the_subfolder_is_a_slug_so_a_workspace_name_cannot_escape_the_picked_folder() {
        // A workspace name is free text from a form. Joined verbatim, "../.."
        // would put the cards outside the folder the person picked.
        let mut w = ws(Some(tracker(TrackerRoot::Path { path: "/home/u/vault".into() })));
        w.name = "../../etc".into();
        let (root, _) = resolve_root(&w).expect("configured");
        assert_eq!(root, std::path::Path::new("/home/u/vault/cowork-deck-tasks/etc"));

        w.name = "My Project".into();
        let (root, _) = resolve_root(&w).expect("configured");
        assert_eq!(root, std::path::Path::new("/home/u/vault/cowork-deck-tasks/my-project"));
    }

    #[test]
    fn no_tracker_is_a_legal_state_not_an_error() {
        assert!(resolve_root(&ws(None)).is_none());
        assert!(resolve_root(&ws(Some(TrackerConfig {
            tracker: Tracked::None,
            version: crate::model::TRACKER_CONFIG_VERSION,
        })))
        .is_none());
    }

    #[test]
    fn a_provider_refuses_to_read_a_root_whose_base_is_missing() {
        // ensure_root_if_ours is best-effort and silent; FsTaskProvider is the
        // half that has to be loud, and it is what the board surfaces.
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("vualt");
        let root = base.join("deck");
        let p = FsTaskProvider::new(root, RootCreation::InsideExisting { base });
        let err = p.scan().expect_err("a missing base is not an empty list");
        // The kind, not merely the failure: `RootMissing` is what the board turns
        // into "that folder is gone", where an `Io` would read as a bug in us.
        assert!(
            matches!(err, crate::tasks::model::TaskError::RootMissing(_)),
            "a missing base is RootMissing, got {err:?}",
        );
    }

    #[test]
    fn a_root_inside_our_container_survives_the_loss_of_the_configured_folder() {
        // Four ordinary steps get here: point a workspace at `<container>/deck`,
        // rename it to "board" so the banner moves the cards to
        // `<container>/board`, delete the emptied `<container>/deck` that `apply`
        // leaves behind, then rename again to "chart". The path in the config now
        // names a folder that is gone, but the root is its sibling inside a
        // container that is entirely ours — so the base has to be the container,
        // and the board has to open. Pairing the root with the picked folder made
        // this `RootMissing` on a path we had every right to create.
        let dir = tempfile::tempdir().unwrap();
        let container = dir.path().join(TRACKER_CONTAINER);
        std::fs::create_dir(&container).unwrap();
        let configured = container.join("deck");
        assert!(!configured.exists(), "the folder the config still names is gone");

        let mut w = ws(Some(tracker(TrackerRoot::Path {
            path: configured.to_string_lossy().to_string(),
        })));
        w.name = "chart".into();
        let (root, creation) = resolve_root(&w).expect("configured");
        assert_eq!(root, container.join("chart"));
        assert_eq!(creation, RootCreation::InsideExisting { base: container.clone() });

        // The loud half, because `RootMissing` is what the board showed: reading
        // this root creates it and yields an empty list.
        let p = FsTaskProvider::new(root.clone(), creation);
        let cards = p.scan().expect("a sibling inside our own container is readable");
        assert!(cards.is_empty());
        assert!(root.is_dir(), "and it is ours to bring into existence");
    }

    /// Each of the six refuses with one message, and the message says what is
    /// wrong rather than "not-configured" — which would be a lie: a tracker *is*
    /// configured, it just has no folder.
    #[test]
    fn the_six_file_only_commands_refuse_a_github_workspace() {
        let w = ws(Some(github_tracker()));
        // `map(|_| ())` because `FsTaskProvider` is not `Debug` and `expect_err`
        // wants to print the `Ok` side; the refusal is what is under test.
        let err = fs_provider_for(&w).map(|_| ()).expect_err("a github workspace has no folder");
        assert!(err.contains("folder"), "{err}");
        assert_ne!(err, "not-configured", "a github tracker is configured");
    }

    #[test]
    fn an_unconfigured_workspace_is_still_not_configured() {
        assert_eq!(fs_provider_for(&ws(None)).map(|_| ()).unwrap_err(), "not-configured");
    }

    #[test]
    fn fs_provider_for_still_serves_a_file_workspace() {
        assert!(fs_provider_for(&ws(Some(tracker(TrackerRoot::Project)))).is_ok());
    }

    /// The ⚙ editor writes `board.json`, and there is none. `board_editable`
    /// lives on `BoardCapabilities` rather than `ProviderCapabilities` because it
    /// is the *board* that is not editable — and the serde flatten means the
    /// frontend sees one object either way.
    /// Several on record are not a tracker until one is chosen, and choosing drops
    /// the others and nothing else.
    #[test]
    fn several_trackers_wait_for_one_to_be_chosen() {
        let (core, _, dir) = crate::core::tests::bare();
        let jira = serde_json::json!({"type": "jira", "site": "acme"});
        let mut w = ws(Some(TrackerConfig {
            tracker: Tracked::Several(vec![
                TrackerProvider::GitHub { repo: None },
                TrackerProvider::Fs { root: TrackerRoot::Project },
                TrackerProvider::Unknown(jira.clone()),
            ]),
            version: crate::model::TRACKER_CONFIG_VERSION,
        }));
        w.path = dir.path().to_string_lossy().into();
        core.save_workspace(w.clone()).unwrap();

        assert!(tracker_kind(&w).is_none() && resolve_root(&w).is_none());
        let why = core.tasks_list("w1".into(), None).unwrap_err();
        assert!(why.contains("several trackers"), "{why}");
        let read = |w: &Workspace| serde_json::to_value(&w.tracker.as_ref().unwrap().tracker).unwrap();
        let kept = core.save_tracker("w1", Some(TrackerProvider::Unknown(jira.clone()))).unwrap();
        assert_eq!(read(&kept), serde_json::json!([jira]));
        let other = TrackerProvider::Unknown(serde_json::json!({"type": "linear"}));
        assert!(core.save_tracker("w1", Some(other)).is_err(), "only one on record is kept unread");
        let cards = core.save_tracker("w1", Some(TrackerProvider::Fs { root: TrackerRoot::Project })).unwrap();
        assert!(matches!(tracker_kind(&cards), Some(TrackerKind::Fs { .. })));
        assert_eq!(cards.path, w.path);
        assert!(core.save_tracker("w1", None).unwrap().tracker.is_none());
    }
}
