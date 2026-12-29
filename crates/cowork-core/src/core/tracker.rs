//! Which tracker a workspace has, and everything done to its cards. Resolves a
//! workspace id to a provider and keeps every path and config decision on this
//! side, so no client ever learns that cards are files.
//!
//! Nothing here is quick. A GitHub board's `tasks_list` is a repository lookup
//! plus a page per state, and a file board's is a directory that may be on a
//! network mount, so a caller must not be a thread anybody is waiting on.

use super::Core;
use crate::events::TasksChanged;
use crate::model::{RepoName, Tracked, TrackerConfig,
        PreviousLocation, TrackerProvider, TrackerRoot, Workspace, TRACKER_CONFIG_VERSION,
};
use crate::tasks::frontmatter::slugify;
use crate::tasks::fs::{FsTaskProvider, RootCreation};
use crate::tasks::migrate::{apply, plan, MigrationPlan, MigrationReport};
use crate::tasks::board::{BoardConfig, KindId, StepId};
use crate::tasks::model::{Task, TaskDraft, TaskError, TaskOrigin};
use crate::tasks::provider::{ProviderCapabilities, TaskPatch, TaskProvider};
use serde::Deserialize;
use std::path::PathBuf;

/// What the frontend is allowed to supply when creating a card. Deliberately
/// narrower than `tasks::model::TaskDraft`: `project` is always this
/// workspace's name (the caller does not get to pick it), and `origin`/
/// `session` are set by the backend to `Human`/`None` — every card created
/// through IPC is human-created by definition, so this type has no field
/// through which a caller could claim otherwise. `deny_unknown_fields` turns
/// an attempt to smuggle e.g. `"origin":"session"` into a hard deserialize
/// error instead of a silently ignored key.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskDraftInput {
    pub title: String,
    pub kind: KindId,
    pub body: String,
}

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
    // Already a project folder inside our container: the root is this project's
    // folder beside it, and the container is the base. Keyed on the *parent*
    // rather than on the leaf matching the slug, because the slug follows the
    // workspace name and the name can be renamed. Matching the leaf would
    // resolve a renamed workspace to `<container>/<old>/<container>/<new>` — a
    // container nested inside a project folder, the exact doubling this layout
    // exists to prevent. It subsumes the leaf rule: when the leaf already is
    // the slug, `parent.join(slug)` is the picked folder itself.
    if let Some(parent) = picked.parent() {
        if parent.file_name().and_then(|s| s.to_str()) == Some(TRACKER_CONTAINER) {
            return RootLayout { root: parent.join(slug), base: parent.to_path_buf() };
        }
    }
    // Already the container: only the project folder is missing.
    if picked.file_name().and_then(|s| s.to_str()) == Some(TRACKER_CONTAINER) {
        return RootLayout { root: picked.join(slug), base: picked.to_path_buf() };
    }
    RootLayout {
        root: picked.join(TRACKER_CONTAINER).join(slug),
        base: picked.to_path_buf(),
    }
}

/// What the workspace form shows under the folder picker.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackerRootPreview {
    /// The resolved effective root, in full: the person picked the folder and
    /// needs to recognise where the cards will land.
    pub root: String,
    /// Single folder names, outermost first, that do not exist yet — never full
    /// paths. Empty when `base_missing`, because then nothing is created.
    pub creating: Vec<String>,
    /// The folder the root would be created inside is absent — the picked folder
    /// itself, or the container it already sits in — so nothing will be created.
    /// Either way the picked folder is gone too, which is what the form says.
    pub base_missing: bool,
}

/// Describe what configuring `picked_path` for a workspace called
/// `workspace_name` would resolve to, and which folders that would create.
///
/// Shares `append_layout` and `slugify` with `resolve_root` rather than
/// recomputing them. Two implementations of the layout would agree on the day
/// they were written and disagree after the next change to either — and one of
/// them would be in a language that cannot call the other.
pub fn root_preview(workspace_name: &str, picked_path: &str) -> TrackerRootPreview {
    let layout = append_layout(std::path::Path::new(picked_path), &slugify(workspace_name));
    let root_str = layout.root.to_string_lossy().to_string();

    if !layout.base.is_dir() {
        return TrackerRootPreview { root: root_str, creating: Vec::new(), base_missing: true };
    }

    // Every absent folder on the way to the root, innermost first while walking
    // up and reversed at the end. Not a walk down from the picked folder:
    // recognising the container by its parent means the root can be a *sibling*
    // of the pick (a renamed workspace), and a downward walk would then describe
    // nothing at all. Climbing stops at the first directory that exists, and the
    // base is both an ancestor of the root and known to exist here, so the walk
    // stops at the base at the latest and never names it or anything above it.
    let mut creating = Vec::new();
    let mut walk: &std::path::Path = &layout.root;
    while !walk.is_dir() {
        match (walk.file_name(), walk.parent()) {
            (Some(name), Some(parent)) => {
                creating.push(name.to_string_lossy().to_string());
                walk = parent;
            }
            _ => break,
        }
    }
    creating.reverse();
    TrackerRootPreview { root: root_str, creating, base_missing: false }
}

/// `async` because it stats the filesystem on every keystroke in the form, and
/// the picked path can be an unmounted network volume where a single `is_dir`
/// blocks for seconds. On the main thread that would freeze the modal mid-typing;
/// on the thread pool a slow answer is only a late one, and the frontend's token
/// guard already discards replies that arrive out of order. Safe to move off the
/// main thread because the body touches no `AppState` and returns owned data.
pub fn tracker_root_preview(workspace_name: String, picked_path: String) -> TrackerRootPreview {
    root_preview(&workspace_name, &picked_path)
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
        // watcher, no migration offer, no step rewrite, no board editor. The one
        // caller for which it is *not* enough is `start_session`, which asks
        // `tracker_kind` instead (Tasks 7 and 12).
        TrackerProvider::GitHub { .. } | TrackerProvider::Jira(_) => None,
        // A source this build cannot read has no root here — same answer as no
        // tracker at all, and the board says which of the two it is (#117).
        TrackerProvider::Unknown(_) => None,
    }
}

/// Create as much of `root` as `creation` allows. An `InsideExisting` root whose
/// base is missing is left alone here rather than reported:
/// `FsTaskProvider::ensure_root` surfaces the same `RootMissing` loudly the
/// moment a card is actually read or written, and this function's callers
/// (`tasks_watch_sync`, `start_session`) are best-effort by design.
pub fn ensure_root_if_ours(
    root: &std::path::Path,
    creation: &RootCreation,
) -> std::io::Result<()> {
    // `RootCreation::may_create` is the single statement of the policy; this
    // function is only the silent half of the reaction to it.
    if root.is_dir() || !creation.may_create() {
        return Ok(());
    }
    std::fs::create_dir_all(root)
}

/// A workspace's effective root as a string, or `None` with no tracker.
fn effective_root(ws: &Workspace) -> Option<String> {
    resolve_root(ws).map(|(root, _)| root.to_string_lossy().to_string())
}

/// Whether this workspace's cards live in the in-project root, where every card
/// is ours by construction.
fn is_project_root(ws: &Workspace) -> bool {
    matches!(
        ws.tracker.as_ref().and_then(|c| c.one()),
        Some(TrackerProvider::Fs { root: TrackerRoot::Project })
    )
}

/// Stamp the config version and, when saving `new` moves the effective root,
/// record where the cards were so the board can offer to bring them along.
///
/// Pure: no filesystem and no store access. Whether any cards are actually at
/// the old root is the banner's question — asking it here would make saving a
/// workspace depend on a directory read that can fail.
pub fn with_previous_location(old: Option<&Workspace>, mut new: Workspace) -> Workspace {
    if let Some(cfg) = new.tracker.as_mut() {
        cfg.version = TRACKER_CONFIG_VERSION;
    }

    // Creating a workspace: there is no old root, and seeding one from a
    // freshly picked folder would offer to move cards nobody has filed yet.
    let Some(old) = old else { return new };

    // Turning the tracker off: nowhere to move cards to, so nothing to record.
    let Some(new_root) = effective_root(&new) else { return new };

    // An un-acted-on pointer wins over the old effective root. A seeded v1
    // config, or an earlier move nobody confirmed, still names where the cards
    // physically are; nothing was ever written to a root that was configured
    // and then left behind.
    let previous = match old.tracker.as_ref().and_then(|c| c.previous_location.clone()) {
        Some(pending) => pending,
        None => match effective_root(old) {
            Some(root) => PreviousLocation {
                root,
                project: old.name.clone(),
                was_project_root: is_project_root(old),
            },
            None => return new,
        },
    };

    // Configured back to where the cards already are: nothing to migrate.
    if previous.root == new_root {
        return new;
    }
    if let Some(cfg) = new.tracker.as_mut() {
        cfg.previous_location = Some(previous);
    }
    new
}

/// An older config resolved a picked path to a different folder than this
/// version does, so its cards are not where the board is about to look. Seed
/// that folder as the previous location, or updating the app would empty the
/// board with no explanation.
pub fn seed_previous_location(mut ws: Workspace) -> Workspace {
    let name = ws.name.clone();
    // Computed before the mutable borrow below, and needed for the guard at the
    // end: some picks resolve to the same folder under both layouts.
    let current_root = effective_root(&ws);
    let Some(cfg) = ws.tracker.as_mut() else { return ws };
    if cfg.version >= TRACKER_CONFIG_VERSION || cfg.previous_location.is_some() {
        return ws;
    }
    let picked = match cfg.one() {
        Some(TrackerProvider::Fs { root: TrackerRoot::Path { path } }) => PathBuf::from(path),
        // A project root never moved: `<ws.path>/.cowork/tasks` is what every
        // version resolved to.
        _ => return ws,
    };
    // Where that version's resolution actually put the files.
    let was = if cfg.version <= 1 {
        // Version 1 used the picked folder verbatim.
        picked
    } else {
        // Version 2 appended the project folder and nothing else.
        picked.join(slugify(&name))
    };
    let was = was.to_string_lossy().to_string();
    // Picking the container itself resolves to the same folder under both
    // layouts. Seeding here would offer to move cards from a folder into
    // itself, and the banner could never be satisfied.
    if current_root.as_deref() == Some(was.as_str()) {
        return ws;
    }
    cfg.previous_location = Some(PreviousLocation {
        root: was,
        project: name,
        was_project_root: false,
    });
    ws
}

/// Workspaces as the tracker sees them: a config written before
/// `TRACKER_CONFIG_VERSION` gets its previous location seeded. Normalizing here
/// rather than in `Store` keeps storage free of tracker semantics — and the
/// seed needs `ws.name`, which is not on `TrackerConfig` at all.
fn tracker_workspaces(state: &Core) -> Result<Vec<Workspace>, String> {
    let store = state.store();
    Ok(store.workspaces().into_iter().map(seed_previous_location).collect())
}

fn workspace(state: &Core, id: &str) -> Result<Workspace, String> {
    tracker_workspaces(state)?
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
            Ok(FsTaskProvider::with_board(root, creation, board_for(ws).config))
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
///
/// `FsTaskProvider::new` still reads `board.json` itself (`fs.rs:76`) and cannot
/// stop: `cowork_task` constructs a provider from the environment alone
/// (`cowork_task.rs:102`) with no IPC layer above it. So there are two readers
/// of `board.json` in the codebase and they must not disagree — they will not,
/// because both call `board::load_or_create`, but the duplication is real and is
/// stated here rather than discovered later.
pub fn board_for(ws: &Workspace) -> crate::tasks::board::Loaded {
    match tracker_kind(ws) {
        Some(TrackerKind::GitHub { .. }) => {
            crate::tasks::board::Loaded { config: github_board(), error: None }
        }
        Some(TrackerKind::Fs { root, .. }) => crate::tasks::board::load_or_create(&root),
        // Its states are the project's own and asked for where they are needed, by
        // `Core::tasks_steps`. This is the board of the old window, which only wants
        // to know open from done.
        Some(TrackerKind::Jira(_)) => {
            crate::tasks::board::Loaded { config: github_board(), error: None }
        }
        // Unconfigured: the caller has already decided there is no provider, and
        // the default is what every other unconfigured read gets.
        None => crate::tasks::board::Loaded {
            config: BoardConfig::default_config(),
            error: None,
        },
    }
}

/// Whether the ⚙ editor may be offered.
pub fn board_editable(ws: &Workspace) -> bool {
    matches!(tracker_kind(ws), Some(TrackerKind::Fs { .. }))
}

/// Capabilities plus the board configuration, flattened into one object: the
/// board, the card modal and the ⚙ editor all read the same thing, so there is
/// no second channel to fall out of step with the first.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardCapabilities {
    #[serde(flatten)]
    pub caps: ProviderCapabilities,
    pub board: BoardConfig,
    /// Why `board.json` could not be used, when it could not. The board draws
    /// either way; the person has to be told which they are looking at.
    pub board_error: Option<String>,
    /// Whether ⚙ is offered. False for a synthesized board: there is no
    /// `board.json` to write, and one synthetic kind is not a choice.
    ///
    /// `default` as insurance rather than necessity: this type is built per call
    /// and serialized outward only (the struct is `provider.rs:10-14`, flattened
    /// at `:320`), so it is never deserialized today. None of its other fields
    /// carries one, and if that ever changes a missing flag should read as "not
    /// editable".
    #[serde(default)]
    pub board_editable: bool,
}

/// The board's whole description of itself, from the workspace plus the
/// provider's own answer about what it can do.
///
/// `caps` is handed in rather than resolved here: since Task 10 the provider is
/// built from the app state, which this function has no business holding — and
/// the one case that needs no provider at all, an unreadable source, is decided
/// before `caps` is ever looked at.
fn capabilities_for(
    ws: &Workspace,
    caps: Option<ProviderCapabilities>,
) -> Option<BoardCapabilities> {
    // A source written by a newer build (Task 2). Not `None`: that means "no
    // tracker configured", and this workspace has one — we simply cannot read
    // it. Reported through the channel that already exists for "the board is not
    // what you think it is", so no new state has to be invented for a case only a
    // downgrade can produce.
    // The same for several trackers with none chosen.
    if let Some(why) = unusable(ws) {
        return Some(BoardCapabilities {
            caps: ProviderCapabilities {
                can_create: false,
                can_resolve: false,
                statuses: Vec::new(),
            },
            board: BoardConfig::default_config(),
            board_error: Some(why.to_string()),
            board_editable: false,
        });
    }
    let loaded = board_for(ws);
    // `None` here still means "no tracker configured for this workspace", which
    // is why the caller resolves `caps` with a `provider_for` that does no
    // network I/O: if resolving the repository ever moved inside it, every
    // unavailable state would arrive at the board as "No task tracker is
    // configured for this workspace" — the false claim the branch above exists
    // to prevent.
    Some(BoardCapabilities {
        caps: caps?,
        board: loaded.config,
        board_error: loaded.error,
        board_editable: board_editable(ws),
    })
}

impl Core {
    pub fn tasks_capabilities(
        &self,
        workspace_id: String,
    ) -> Result<Option<BoardCapabilities>, String> {
        let ws = workspace(self, &workspace_id)?;
        // `None` still means "no tracker configured for this workspace" and nothing
        // else — a configured root that cannot be read yields real capabilities plus
        // an error from `tasks_list`. The board treats the two differently.
        let caps = provider_for(self, &ws).ok().map(|p| p.capabilities());
        Ok(capabilities_for(&ws, caps))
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
        // The sidebar badge's only source for this workspace. Recorded here rather
        // than fetched there, because `tasks_open_counts` runs across every
        // workspace after every mutation and must never spend a GraphQL point.
        match tracker_kind(&ws) {
            Some(TrackerKind::GitHub { .. }) => {
                let open = open_count(&cards, &board_for(&ws).config);
                self.issue_open_counts().insert(ws.id.clone(), open);
            }
            // By what Jira counts as done, since its states are not the board's.
            Some(TrackerKind::Jira(_)) => {
                let open = cards.iter().filter(|c| c.resolved.is_none()).count();
                self.issue_open_counts().insert(ws.id.clone(), open);
            }
            _ => {}
        }
        Ok(cards)
    }

    pub fn tasks_create(&self, workspace_id: String, draft: TaskDraftInput) -> Result<Task, String> {
        let ws = workspace(self, &workspace_id)?;
        let p = provider_for(self, &ws)?;
        // project/origin/session are never taken from the caller: project is
        // always this workspace's name, and every card created through IPC is
        // human-created by definition (the `cowork_task` CLI is the only path
        // that produces `origin: Session`, and it writes files directly).
        let draft = TaskDraft {
            title: draft.title,
            kind: draft.kind,
            body: draft.body,
            project: ws.name.clone(),
            origin: TaskOrigin::Human,
            session: None,
        };
        p.create(draft).map_err(|e| e.to_string())
    }

    pub fn tasks_resolve(&self, workspace_id: String, id: String) -> Result<Task, String> {
        let ws = workspace(self, &workspace_id)?;
        let p = provider_for(self, &ws)?;
        p.resolve(&id).map_err(|e| e.to_string())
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
        let kinds = board_for(&ws).config.kinds;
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
            _ => Ok(board_for(&ws).config.step_ids()),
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
        let board = board_for(&ws).config;
        let is = |s: &&crate::tasks::board::Step| s.id.as_str() == name || s.label.eq_ignore_ascii_case(name);
        board.steps.iter().find(is).cloned().ok_or_else(|| {
            format!("There is no state {name} in this project's tracker. There are {}.", board.step_ids().join(", "))
        })
    }

    /// What this workspace's tracker is, in words, if it has one that can be used.
    /// Asks nobody: the workspace's own repository is not named.
    /// Whether its tracker is on GitHub or in files, and not one a whole company reads.
    pub fn tracker_is_own(&self, workspace_id: &str) -> bool {
        workspace(self, workspace_id).ok().and_then(|ws| tracker_kind(&ws)).is_some_and(|k| !matches!(k, TrackerKind::Jira(_)))
    }

    pub fn tracker_name(&self, workspace_id: &str) -> Option<String> {
        let ws = workspace(self, workspace_id).ok()?;
        Some(match tracker_kind(&ws)? {
            TrackerKind::Fs { .. } if is_project_root(&ws) => "the cards in this project's folder".to_string(),
            TrackerKind::Fs { root, .. } => {
                let home = std::env::var_os("HOME").and_then(|h| Some(format!("~/{}", root.strip_prefix(h).ok()?.display())));
                format!("the cards in {}", home.unwrap_or_else(|| root.display().to_string()))
            }
            TrackerKind::GitHub { repo: Some(repo) } => format!("the GitHub issues of {}", repo.as_str()),
            TrackerKind::Jira(scope) => scope.name(),
            TrackerKind::GitHub { repo: None } => "the GitHub issues of this repository".to_string(),
        })
    }

    /// One command for four callers: the card modal's Save, a drag-and-drop, the
    /// `‹`/`›` arrows, and `cowork_task status` all write only the fields the
    /// caller names — see `TaskPatch`'s doc comment for why every field is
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

/// How many of these cards are not in a terminal step. Which steps those are is
/// the board's business, not this function's.
fn open_count(cards: &[Task], board: &BoardConfig) -> usize {
    cards.iter().filter(|c| !board.is_terminal(&c.status)).count()
}

impl Core {
    /// Open-card count per workspace id, for the sidebar badges. One call instead of
    /// one per workspace, and a workspace whose root is broken contributes 0 rather
    /// than failing the whole map.
    pub fn tasks_open_counts(&self) -> Result<std::collections::HashMap<String, usize>, String> {
        let all = tracker_workspaces(self)?;
        let mut out = std::collections::HashMap::new();
        for ws in all {
            match tracker_kind(&ws) {
                // Never a network call. A workspace whose board has not been opened
                // this run is *absent* rather than zero, and `WorkspacesPanel`
                // already draws nothing for an absent count
                // (`workspaces.ts:137-143`). The cost, plainly: a GitHub
                // workspace's badge is as fresh as the last time you looked at that
                // board. The better answer — one batched GraphQL query returning
                // `totalCount` for every GitHub workspace in a single point — is an
                // addition, not a rewrite, if that staleness turns out to matter.
                Some(TrackerKind::GitHub { .. } | TrackerKind::Jira(_)) => {
                    if let Some(n) =
                        self.issue_open_counts().get(&ws.id).copied()
                    {
                        out.insert(ws.id.clone(), n);
                    }
                }
                Some(TrackerKind::Fs { .. }) => {
                    let Ok(p) = fs_provider_for(&ws) else { continue };
                    let Ok(cards) = p.list(&ws.name) else { continue };
                    out.insert(ws.id.clone(), open_count(&cards, p.board()));
                }
                None => continue,
            }
        }
        Ok(out)
    }
}

/// How many open cards are at this workspace's configured root, or `None` when
/// there is no root or it cannot be read. Read-only, and never an error: the
/// workspace form calls it to write one sentence, and a directory read that
/// fails must not block a save.
fn open_count_at_root(ws: &Workspace) -> Option<usize> {
    let p = fs_provider_for(ws).ok()?;
    let cards = p.list(&ws.name).ok()?;
    Some(open_count(&cards, p.board()))
}

impl Core {
    /// How many cards a source switch would stop showing. Asked *before* the save,
    /// because afterwards the deck no longer knows the old root.
    pub fn tracker_open_count(&self, workspace_id: String) -> Result<Option<usize>, String> {
        Ok(open_count_at_root(&workspace(self, &workspace_id)?))
    }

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
            previous_location: None,
            version: TRACKER_CONFIG_VERSION,
        });
        self.save_workspace(ws)?;
        workspace(self, workspace_id)
    }

    /// Point the watcher set at every configured tracker root. Called by the
    /// frontend at boot and after any workspace change, because a root can appear,
    /// move, or disappear at runtime.
    pub fn tasks_watch_sync(&self) -> Result<(), String> {
        let all = tracker_workspaces(self)?;
        let wanted: Vec<(String, PathBuf)> = all
            .iter()
            .filter_map(|ws| {
                let (root, creation) = resolve_root(ws)?;
                // Best-effort: a create failure here does not stop the sync for
                // other workspaces. `FsTaskProvider::ensure_root` surfaces the
                // same failure loudly the moment a card is actually read/written.
                let _ = ensure_root_if_ours(&root, &creation);
                Some((ws.id.clone(), root))
            })
            .collect();

        let events = self.events.clone();
        self.watchers.sync(&wanted, move |workspace_id| {
            events.tasks_changed(TasksChanged { workspace_id });
        });
        Ok(())
    }
}

/// What the board needs to describe a pending move.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationOffer {
    /// Both paths in full: the person picked them and needs to recognise them.
    pub from: String,
    pub to: String,
    pub moving: usize,
    pub leaving_foreign: usize,
    pub leaving_damaged: usize,
    /// Whether `project:` inside the moved cards will be rewritten, which is
    /// true exactly when the workspace has been renamed since the cards were
    /// written.
    pub renaming_project: bool,
}

/// Read the old root and describe what a move would do, or `None` when there is
/// nothing to offer.
///
/// `None` covers three different situations, and only one of them means the
/// pointer can be forgotten — that answer is `may_forget_previous_location`.
pub fn offer_for(ws: &Workspace) -> Result<Option<(MigrationOffer, MigrationPlan)>, String> {
    let Some(previous) = ws.tracker.as_ref().and_then(|c| c.previous_location.clone()) else {
        return Ok(None);
    };
    let Some((to, _)) = resolve_root(ws) else { return Ok(None) };
    let from = PathBuf::from(&previous.root);

    // A missing old root is an unmounted volume as often as a deleted folder,
    // so it is not an error and not a resolved migration either: no offer now,
    // and the caller leaves the pointer alone so the banner returns with the
    // volume.
    if !from.is_dir() {
        return Ok(None);
    }

    // `Never`: reading the old root must not create it, least of all when it is
    // a mount point that happens to be empty right now.
    let old = FsTaskProvider::new(from.clone(), RootCreation::Never);
    let cards = old.scan().map_err(|e| e.to_string())?;
    let p = plan(&cards, &previous.project, previous.was_project_root);
    if p.moves.is_empty() {
        return Ok(None);
    }

    Ok(Some((
        MigrationOffer {
            from: previous.root.clone(),
            to: to.to_string_lossy().to_string(),
            moving: p.moves.len(),
            leaving_foreign: p.left_foreign,
            leaving_damaged: p.left_damaged,
            renaming_project: previous.project != ws.name,
        },
        p,
    )))
}

/// Why a migration question cannot be asked of this workspace, when it cannot.
///
/// Only a board on a server refuses: an unconfigured workspace and a source this
/// build cannot read both have *no offer*, which is `Ok(None)` and not an error —
/// `offer_for` has always answered them that way (`:734` and `:736`). The broader
/// `fs_provider_for` check the other five file-only commands use turned both of
/// those into an error on `tasks_migration_status`, which is the one command of
/// the six that is **polled** — every board tick, with its error discarded into
/// `console.debug` (`main.ts:248`). Nobody could read the refusal there, and the
/// only thing keeping it invisible was that one `catch`.
fn migration_refusal(ws: &Workspace) -> Option<String> {
    matches!(tracker_kind(ws), Some(TrackerKind::GitHub { .. } | TrackerKind::Jira(_))).then(|| FILE_ONLY.to_string())
}

/// Whether the `previousLocation` pointer has done its job and may be forgotten.
/// Asked only once `offer_for` has answered `None`, which covers three
/// situations and means it of one.
///
/// The tracker has to be folder-backed. Forgetting where the cards *were* is
/// only meaningful if we can read where they are now, and for a source only a
/// newer build understands (#117) we cannot — while `clear_previous_location`
/// stamps `cfg.version` on the way out. A polled command silently rewriting a
/// newer build's configuration is #117's own failure mode.
///
/// And the old root has to be readable: a missing one is an unmounted volume as
/// often as a deleted folder, so its pointer survives and the banner returns
/// with the volume. Same reasoning as `offer_for`'s own check.
fn may_forget_previous_location(ws: &Workspace) -> bool {
    if !matches!(tracker_kind(ws), Some(TrackerKind::Fs { .. })) {
        return false;
    }
    ws.tracker
        .as_ref()
        .and_then(|c| c.previous_location.as_ref())
        .map(|p| PathBuf::from(&p.root).is_dir())
        .unwrap_or(false)
}

/// Forget where the cards were. Stamps the version too, or the next read would
/// re-seed a version 1 config and the banner would come back.
fn clear_previous_location(state: &Core, workspace_id: &str) -> Result<(), String> {
    let store = state.store();
    let mut all = store.workspaces();
    let Some(w) = all.iter_mut().find(|w| w.id == workspace_id) else {
        return Ok(());
    };
    if let Some(cfg) = w.tracker.as_mut() {
        cfg.previous_location = None;
        cfg.version = TRACKER_CONFIG_VERSION;
    }
    store.save_workspaces(&all).map_err(|e| e.to_string())
}

impl Core {
    pub fn tasks_migration_status(
        &self,
        workspace_id: String,
    ) -> Result<Option<MigrationOffer>, String> {
        let ws = workspace(self, &workspace_id)?;
        // Narrower than the other five refusals on purpose: see `migration_refusal`.
        if let Some(err) = migration_refusal(&ws) {
            return Err(err);
        }
        let Some((offer, _)) = offer_for(&ws)? else {
            // Nothing of ours is at the old root any more, so the pointer may have
            // done its job — `may_forget_previous_location` decides, because
            // `Ok(None)` covers three situations and only one of them means that.
            if may_forget_previous_location(&ws) {
                clear_previous_location(self, &workspace_id)?;
            }
            return Ok(None);
        };
        Ok(Some(offer))
    }

    pub fn tasks_migrate(&self, workspace_id: String) -> Result<MigrationReport, String> {
        let ws = workspace(self, &workspace_id)?;
        // `resolve_root` below would refuse a GitHub workspace too, but with
        // "not-configured" — the wrong sentence for a workspace that is configured
        // and simply has no folder.
        fs_provider_for(&ws).map(|_| ())?;
        let (root, creation) = resolve_root(&ws).ok_or_else(|| "not-configured".to_string())?;

        // Before planning anything: moving some cards and then discovering there is
        // nowhere to put the rest is worse than refusing up front.
        ensure_root_if_ours(&root, &creation).map_err(|e| e.to_string())?;
        if !root.is_dir() {
            return Err(crate::tasks::model::TaskError::RootMissing(
                root.to_string_lossy().to_string(),
            )
            .to_string());
        }

        let Some((_, p)) = offer_for(&ws)? else {
            return Ok(MigrationReport::default());
        };
        let previous_project = ws
            .tracker
            .as_ref()
            .and_then(|c| c.previous_location.as_ref())
            .map(|prev| prev.project.clone())
            .unwrap_or_default();
        let rename = (previous_project != ws.name).then_some(ws.name.as_str());

        let report = apply(&p, &root, rename);
        if report.is_complete() {
            clear_previous_location(self, &workspace_id)?;
        }
        Ok(report)
    }

    pub fn tasks_migration_dismiss(&self, workspace_id: String) -> Result<(), String> {
        // Keeps the broader `fs_provider_for` check on purpose, where
        // `tasks_migration_status` above narrowed to GitHub only. This command is
        // reached from one place — the migration banner's Dismiss button
        // (`main.ts:365`), and the banner only renders when an offer exists, which
        // needs a folder — so an unconfigured workspace never arrives here and the
        // check costs nothing. The refusal is also *read*: this one reaches a person
        // through `alertModal`, where `status` is polled and its error discarded into
        // `console.debug`. That is the line between the two, not an inconsistency.
        //
        // And there is no offer to dismiss without a folder: clearing a pointer a
        // GitHub workspace cannot have would be a write nobody asked for.
        fs_provider_for(&workspace(self, &workspace_id)?).map(|_| ())?;
        clear_previous_location(self, &workspace_id)
    }
}

/// What a step rename or removal leaves behind: how many cards moved, and which
/// ones could not be. A card is never guessed at silently — the person who
/// asked for the rewrite has to see exactly what happened.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RewriteReport {
    pub rewritten: usize,
    pub skipped: Vec<RewriteSkip>,
}

/// A card that could not be moved, and why: the file name so a person knows
/// which file to open, and the underlying error's own words rather than a
/// generic "failed".
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RewriteSkip {
    pub file_name: String,
    pub reason: String,
}

/// How many of this project's cards currently sit in one step.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepUsage {
    pub step: StepId,
    pub count: usize,
}

/// Whether a scanned card belongs to this project for the ⚙ editor's purposes.
/// Same rule as `FsTaskProvider::list`: a damaged card may be ours with its
/// `project` field missing entirely, and excluding it here would make it
/// disappear from the report instead of being counted or flagged.
fn is_ours(card: &Task, workspace_name: &str) -> bool {
    card.damaged.is_some() || card.project == workspace_name
}

/// The board to validate a rewrite against: the draft the editor is about to
/// save, plus the `from` step exactly as the on-disk configuration still
/// defines it, when the draft no longer lists it.
///
/// `from` is, by the nature of a rename or removal, usually absent from the
/// draft — that is the id being renamed or retired. But `update` asks the
/// board two different questions for one status patch: whether `to` is a
/// legal id to write (correctly the draft — see `rewrite_step`'s docstring),
/// and whether the card's *old* step was terminal, to decide whether
/// `resolved` should stamp, clear, or stay put. A board built from the draft
/// alone answers the second question wrong for every card: an id guaranteed
/// missing from it is never terminal, whatever it actually was, so a rename
/// out of a terminal step always looked non-terminal and restamped or failed
/// to clear regardless of the real transition. Unioning the on-disk
/// definition of `from` back in — its `terminal` flag, not the draft's
/// absence of one — answers both questions from the right configuration. If
/// the on-disk board does not list `from` either (a step already retired, or
/// the unknown-step column), `false` is then the correct answer and falls out
/// naturally: there is nothing to union in.
fn board_for_rewrite(root: &std::path::Path, from: &StepId, draft: &BoardConfig) -> BoardConfig {
    if draft.has_step(from) {
        return draft.clone();
    }
    let mut board = draft.clone();
    if let Some(step) = crate::tasks::board::load_or_create(root)
        .config
        .steps
        .into_iter()
        .find(|s| &s.id == from)
    {
        board.steps.push(step);
    }
    board
}

/// Move every one of this project's cards sitting in `from` to `to`. Called
/// when the ⚙ editor renames or removes a step: the cards already there have
/// to move with the configuration, or they would silently fall into the
/// unknown-step column that used to be their real column.
///
/// Takes `config` — the draft the editor is about to save, not whatever
/// `board.json` currently holds — and builds its provider on `config` plus
/// `from`'s on-disk definition when the draft has dropped it (see
/// `board_for_rewrite`). Rewrites run *before* the save, so a rename's target
/// id is never yet in the on-disk file; validating `to` against it would
/// refuse every card with "no step named `to` in board.json" and still let the
/// save through, parking every one of them on a step the saved configuration
/// no longer lists — exactly the unknown-step column this function exists to
/// prevent.
///
/// A card that cannot be safely rewritten — damaged, or its id conflicts with
/// another file — is skipped and reported rather than written; `update` already
/// refuses both; the refusal is not duplicated here, only reported. Every
/// `skipped` entry therefore means that file's bytes are unchanged: `update`
/// either refuses before touching the file or fails inside `write_atomic`,
/// which never leaves a partial write behind. A rewrite that moves some cards
/// and skips others is consequently a supported, ordinary outcome — not a
/// bug — and the caller can see by name exactly which files still need
/// attention.
fn rewrite_step(
    ws: &Workspace,
    from: &StepId,
    to: &StepId,
    config: &BoardConfig,
) -> Result<RewriteReport, String> {
    // Refused here rather than by `resolve_root`'s `None` below: a GitHub
    // workspace has a configured tracker, so "not-configured" would be false.
    fs_provider_for(ws).map(|_| ())?;
    let (root, creation) = resolve_root(ws).ok_or_else(|| "not-configured".to_string())?;
    let board = board_for_rewrite(&root, from, config);
    let p = FsTaskProvider::with_board(root, creation, board);
    let cards = p.scan().map_err(|e| e.to_string())?;
    let mut rewritten = 0;
    let mut skipped = Vec::new();
    for card in cards {
        if !is_ours(&card, &ws.name) || card.status != *from {
            continue;
        }
        let file_name = crate::tasks::frontmatter::file_name(&card.path);
        match p.update(&card.id, TaskPatch { status: Some(to.clone()), ..Default::default() }) {
            Ok(_) => rewritten += 1,
            Err(e) => skipped.push(RewriteSkip { file_name, reason: e.to_string() }),
        }
    }
    Ok(RewriteReport { rewritten, skipped })
}

/// How many of this project's cards sit in each step, including a step the
/// configuration no longer lists — the editor needs to know a step is occupied
/// precisely when it is about to disappear.
///
/// Returned in the configuration's own step order, with any step it no longer
/// lists trailing in scan order, rather than `HashMap` order — the value
/// crossing IPC should not depend on hashing run to run. A card with no
/// `status:` field at all (damaged) parses to an empty step id, which matches
/// no row the editor can show, so it is dropped rather than counted.
fn step_usage(ws: &Workspace) -> Result<Vec<StepUsage>, String> {
    let p = fs_provider_for(ws)?;
    let cards = p.scan().map_err(|e| e.to_string())?;

    let mut counts: Vec<(StepId, usize)> = Vec::new();
    for card in cards {
        if !is_ours(&card, &ws.name) || card.status.as_str().is_empty() {
            continue;
        }
        match counts.iter_mut().find(|(id, _)| *id == card.status) {
            Some((_, n)) => *n += 1,
            None => counts.push((card.status.clone(), 1)),
        }
    }

    let mut ordered: Vec<StepUsage> = Vec::new();
    for id in p.board().step_ids() {
        if let Some(pos) = counts.iter().position(|(s, _)| s.as_str() == id) {
            let (step, count) = counts.remove(pos);
            ordered.push(StepUsage { step, count });
        }
    }
    // Whatever is left names a step the configuration no longer lists; kept in
    // scan order rather than dropped, since occupancy there is the whole point.
    ordered.extend(counts.into_iter().map(|(step, count)| StepUsage { step, count }));
    Ok(ordered)
}

/// Save a new board configuration, refusing one that would leave `board.json`
/// invalid or would silently replace one the program could not read. Both
/// checks run before anything touches the filesystem, so neither an invalid
/// configuration nor a hand-written file with a typo in it is ever lost — the
/// same guarantee `load_or_create` already gives the read side.
fn save_config(ws: &Workspace, config: BoardConfig) -> Result<(), String> {
    config.validate().map_err(|e| e.to_string())?;
    // Same reason as `rewrite_step`: there is no `board.json` to write, and
    // "not-configured" would describe the wrong problem.
    fs_provider_for(ws).map(|_| ())?;
    let (root, creation) = resolve_root(ws).ok_or_else(|| "not-configured".to_string())?;
    let existing = FsTaskProvider::new(root.clone(), creation);
    if let Some(err) = existing.board_error() {
        return Err(format!(
            "{} could not be read and must be fixed by hand before it can be replaced: {err}",
            crate::tasks::board::BOARD_FILE
        ));
    }
    crate::tasks::board::save(&root, &config).map_err(|e| e.to_string())
}

impl Core {
    pub fn board_config_save(&self, workspace_id: String, config: BoardConfig) -> Result<(), String> {
        let ws = workspace(self, &workspace_id)?;
        save_config(&ws, config)
    }

    pub fn board_step_rewrite(
        &self,
        workspace_id: String,
        from: StepId,
        to: StepId,
        config: BoardConfig,
    ) -> Result<RewriteReport, String> {
        let ws = workspace(self, &workspace_id)?;
        rewrite_step(&ws, &from, &to, &config)
    }

    pub fn board_step_usage(&self, workspace_id: String) -> Result<Vec<StepUsage>, String> {
        let ws = workspace(self, &workspace_id)?;
        step_usage(&ws)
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
            previous_location: None,
            version: crate::model::TRACKER_CONFIG_VERSION,
        }
    }

    fn github_tracker() -> TrackerConfig {
        TrackerConfig {
            tracker: Tracked::One(TrackerProvider::GitHub { repo: None }),
            previous_location: None,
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
            previous_location: None,
            version: crate::model::TRACKER_CONFIG_VERSION,
        }));
        assert!(tracker_kind(&w).is_none());
        assert!(resolve_root(&w).is_none());
        assert!(!is_project_root(&w));
    }

    /// The whole of decision 2 in one assertion: seven of `resolve_root`'s eight
    /// callers want exactly this answer, and the eighth (`start_session`) is the
    /// seam Task 12 fixes.
    #[test]
    fn resolve_root_is_none_for_a_github_workspace() {
        assert!(resolve_root(&ws(Some(github_tracker()))).is_none());
    }

    /// `is_project_root` matches on `Fs { Project }` directly, so a GitHub
    /// workspace is not a project root — and the migration machinery downstream
    /// of it stays quiet.
    #[test]
    fn a_github_workspace_is_not_a_project_root_and_has_no_effective_root() {
        let w = ws(Some(github_tracker()));
        assert!(!is_project_root(&w));
        assert_eq!(effective_root(&w), None);
    }

    /// Switching to GitHub records no pointer, so the migration banner never
    /// appears: its job is to move card *files* to another *folder*, and there is
    /// no folder. Decision 8.
    #[test]
    fn switching_to_github_records_no_previous_location() {
        let old = ws(Some(tracker(TrackerRoot::Path { path: "/home/u/vault".into() })));
        let new = with_previous_location(Some(&old), ws(Some(github_tracker())));
        assert!(new.tracker.unwrap().previous_location.is_none());
    }

    /// And no offer is computed for one, whatever a pointer left over from an
    /// earlier configuration says.
    #[test]
    fn no_migration_is_offered_for_a_github_workspace() {
        let mut w = ws(Some(github_tracker()));
        if let Some(cfg) = w.tracker.as_mut() {
            cfg.previous_location = Some(PreviousLocation {
                root: "/home/u/vault".into(),
                project: "cowork-deck".into(),
                was_project_root: false,
            });
        }
        assert!(offer_for(&w).unwrap().is_none());
    }

    /// `seed_previous_location` only recognises `Fs { Path }`, so an update does
    /// not invent a root for a GitHub workspace.
    #[test]
    fn seeding_leaves_a_github_workspace_alone() {
        let mut w = ws(Some(github_tracker()));
        if let Some(cfg) = w.tracker.as_mut() { cfg.version = 1; }
        let seeded = seed_previous_location(w);
        assert!(seeded.tracker.unwrap().previous_location.is_none());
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
        assert_eq!(b.working_step(), None);
        // Non-empty only because `validate` rejects `NoKinds`; nothing reads it.
        assert_eq!(b.kinds.len(), 1);
    }

    #[test]
    fn board_for_synthesizes_the_github_board_and_can_never_fail_to_load_it() {
        let loaded = board_for(&ws(Some(github_tracker())));
        assert_eq!(loaded.config.step_ids(), vec!["open".to_string(), "closed".to_string()]);
        // Always `None`, which is why `board.ts`'s boardError banner — whose
        // prose names board.json — stays true and simply never draws.
        assert!(loaded.error.is_none());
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
        assert_eq!(board_for(&w).config.step_ids(), vec!["todo".to_string(), "done".to_string()]);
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
            previous_location: None,
            version: crate::model::TRACKER_CONFIG_VERSION,
        }));
        w.path = dir.path().to_string_lossy().into();
        core.save_workspace(w.clone()).unwrap();

        assert!(tracker_kind(&w).is_none() && resolve_root(&w).is_none());
        let why = core.tasks_list("w1".into(), None).unwrap_err();
        assert!(why.contains("several trackers"), "{why}");
        let caps = core.tasks_capabilities("w1".into()).unwrap().expect("it is not unconfigured");
        assert!(caps.board_error.unwrap().contains("several trackers") && !caps.caps.can_create);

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
    fn only_a_file_backed_board_is_editable() {
        assert!(board_editable(&ws(Some(tracker(TrackerRoot::Project)))));
        assert!(!board_editable(&ws(Some(github_tracker()))));
        assert!(!board_editable(&ws(None)));
    }

    /// The other half of Task 2's promise: the workspace is visible, so its board
    /// has to say something true. "No task tracker is configured" would be a
    /// different claim — one is configured, and this build cannot read it.
    #[test]
    fn a_source_this_build_cannot_read_says_so_rather_than_reading_as_unconfigured() {
        let w = ws(Some(TrackerConfig {
            tracker: Tracked::One(TrackerProvider::Unknown(serde_json::json!({"type": "jira"}))),
            previous_location: None,
            version: crate::model::TRACKER_CONFIG_VERSION,
        }));
        // No capabilities to hand in: an unreadable source is decided before
        // they are looked at, which is the whole point of the branch.
        let caps = capabilities_for(&w, None).expect("not None: that would read as unconfigured");
        let err = caps.board_error.expect("an explanation");
        // Both possibilities, because `untagged` cannot tell them apart: a source
        // from the future and a hand-edited `{"type":"fs"}` with no `root` both
        // arrive here, and telling the second person their file "was saved by a
        // newer version" is false and unactionable.
        assert!(err.contains("newer version") && err.contains("damaged"), "{err}");
        // Nothing can be written through a source we cannot read, so no control
        // that writes is offered.
        assert!(!caps.caps.can_create && !caps.caps.can_resolve && !caps.board_editable);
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
            previous_location: None,
            version: crate::model::TRACKER_CONFIG_VERSION,
        })))
        .is_none());
    }

    #[test]
    fn ensure_root_if_ours_creates_a_project_root_and_a_subtree_inside_a_picked_folder() {
        let dir = tempfile::tempdir().unwrap();

        let project_root = dir.path().join("proj").join(".cowork").join("tasks");
        ensure_root_if_ours(&project_root, &RootCreation::Always).unwrap();
        assert!(project_root.is_dir(), "the in-project root is ours to create");

        // The picked folder exists, so everything below it is ours — one level
        // today, two once the container lands, and this must not care which.
        let picked = dir.path().join("vault");
        std::fs::create_dir(&picked).unwrap();
        let deep = picked.join("container").join("deck");
        ensure_root_if_ours(&deep, &RootCreation::InsideExisting { base: picked.clone() }).unwrap();
        assert!(deep.is_dir(), "a subtree inside an existing base is ours to make");
    }

    #[test]
    fn ensure_root_if_ours_creates_nothing_when_the_picked_folder_is_a_typo() {
        let dir = tempfile::tempdir().unwrap();
        // The typo guarantee, now stated once for any depth. If anyone drops the
        // base check and calls create_dir_all unconditionally, this is what
        // fails.
        let base = dir.path().join("vualt");
        let leaf = base.join("cowork-deck-tasks").join("deck");
        ensure_root_if_ours(&leaf, &RootCreation::InsideExisting { base: base.clone() }).unwrap();
        assert!(!leaf.exists(), "a typo'd base must not be created");
        assert!(!base.exists(), "nor the base itself");

        let never = dir.path().join("cli-root");
        ensure_root_if_ours(&never, &RootCreation::Never).unwrap();
        assert!(!never.exists(), "the CLI creates nothing");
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

    #[test]
    fn a_typo_above_the_container_creates_nothing_even_though_the_base_moved_up() {
        // Making the base the container moved it *up* the path in the recognition
        // cases, so the typo guarantee has to be re-earned there. A mistyped vault
        // carrying a correct-looking layout below it now yields the container as
        // the base — and that container is inside the typo, so it is missing too
        // and nothing is created. Same for a mistyped container name, which is not
        // recognised at all and leaves the base at the picked folder.
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("vault");
        std::fs::create_dir(&vault).unwrap();
        let typo = dir.path().join("vualt");

        for picked in [
            // The vault is mistyped and the layout below it looks right, so the
            // base is the container named inside the typo — absent with it.
            typo.join(TRACKER_CONTAINER).join("deck"),
            // The vault is real but the container is mistyped, so nothing is
            // recognised and the base stays at the picked folder.
            vault.join("cowork-deck-taksk").join("deck"),
        ] {
            let w = ws(Some(tracker(TrackerRoot::Path {
                path: picked.to_string_lossy().to_string(),
            })));
            let (root, creation) = resolve_root(&w).expect("configured");
            assert!(!creation.may_create(), "a typo'd path is nobody's to create: {picked:?}");
            ensure_root_if_ours(&root, &creation).unwrap();
            assert!(!root.exists(), "nothing created for {picked:?}");
            assert!(!picked.exists(), "nor the picked folder: {picked:?}");
            assert!(!typo.exists(), "nor the mistyped vault");
            // Not even one level inside the vault that does exist.
            assert_eq!(std::fs::read_dir(&vault).unwrap().count(), 0);
        }
    }

    fn v1_external(path: &str) -> TrackerConfig {
        TrackerConfig {
            tracker: Tracked::One(TrackerProvider::Fs { root: TrackerRoot::Path { path: path.into() } }),
            previous_location: None,
            version: 1,
        }
    }

    #[test]
    fn a_v1_external_config_is_seeded_with_the_picked_folder_itself() {
        // Version 1 resolved the picked folder verbatim, so that is where the
        // cards physically are. Without seeding, the board would silently go
        // empty the first time someone updated the app.
        let out = seed_previous_location(ws(Some(v1_external("/home/u/vault/Tasks"))));
        let prev = out.tracker.unwrap().previous_location.expect("seeded");
        assert_eq!(prev.root, "/home/u/vault/Tasks");
        assert_eq!(prev.project, "cowork-deck");
        assert!(!prev.was_project_root);
    }

    #[test]
    fn a_v1_project_config_is_not_seeded_because_its_path_did_not_move() {
        let mut cfg = tracker(TrackerRoot::Project);
        cfg.version = 1;
        let out = seed_previous_location(ws(Some(cfg)));
        assert!(out.tracker.unwrap().previous_location.is_none());
    }

    fn v2_external(path: &str) -> TrackerConfig {
        TrackerConfig {
            tracker: Tracked::One(TrackerProvider::Fs { root: TrackerRoot::Path { path: path.into() } }),
            previous_location: None,
            version: 2,
        }
    }

    #[test]
    fn a_v2_config_is_seeded_with_the_project_folder_it_used_to_resolve_to() {
        // Version 2 added the project folder but no container, so that is where
        // the cards physically are.
        let out = seed_previous_location(ws(Some(v2_external("/home/u/vault"))));
        let prev = out.tracker.unwrap().previous_location.expect("seeded");
        assert_eq!(prev.root, "/home/u/vault/cowork-deck");
        assert_eq!(prev.project, "cowork-deck");
        assert!(!prev.was_project_root);
    }

    #[test]
    fn a_v2_config_pointing_at_the_container_is_not_seeded() {
        // Its v2 root and its v3 root are the same folder: v2 appended the slug
        // to the container, and v3 recognises the container and does the same.
        // A pointer here would offer to move cards from a folder into itself.
        let out = seed_previous_location(ws(Some(v2_external("/home/u/vault/cowork-deck-tasks"))));
        assert!(out.tracker.unwrap().previous_location.is_none());
    }

    #[test]
    fn a_v3_config_is_left_alone_by_seeding() {
        let out = seed_previous_location(ws(Some(tracker(
            TrackerRoot::Path { path: "/home/u/vault".into() },
        ))));
        assert!(out.tracker.unwrap().previous_location.is_none());
    }

    #[test]
    fn an_unanswered_v1_pointer_survives_the_upgrade_to_v3() {
        // Someone who never answered the v1 banner still has a pointer at the
        // picked folder, which is where the cards are. Recomputing it for v3
        // would send the migration into an empty directory.
        let mut seeded = seed_previous_location(ws(Some(v1_external("/home/u/vault/Tasks"))));
        // Simulate the config being read again by a newer build.
        seeded.tracker.as_mut().unwrap().version = 2;
        let out = seed_previous_location(seeded);
        let prev = out.tracker.unwrap().previous_location.expect("kept");
        assert_eq!(prev.root, "/home/u/vault/Tasks");
    }

    #[test]
    fn moving_the_root_records_where_the_cards_were() {
        let old = ws(Some(tracker(TrackerRoot::Project)));
        let new = ws(Some(tracker(TrackerRoot::Path { path: "/home/u/vault".into() })));
        let out = with_previous_location(Some(&old), new);
        let prev = out.tracker.unwrap().previous_location.expect("recorded");
        assert_eq!(prev.root, "/home/u/proj/.cowork/tasks");
        assert_eq!(prev.project, "cowork-deck");
        assert!(prev.was_project_root, "damaged cards come along from our own folder");
    }

    #[test]
    fn renaming_the_workspace_records_the_old_name_and_the_old_root() {
        let old = ws(Some(tracker(TrackerRoot::Path { path: "/home/u/vault".into() })));
        let mut new = ws(Some(tracker(TrackerRoot::Path { path: "/home/u/vault".into() })));
        new.name = "deck".into();
        let out = with_previous_location(Some(&old), new);
        let prev = out.tracker.unwrap().previous_location.expect("recorded");
        // The folder is named for the project, so a rename moves the root too.
        assert_eq!(prev.root, "/home/u/vault/cowork-deck-tasks/cowork-deck");
        assert_eq!(prev.project, "cowork-deck");
    }

    #[test]
    fn saving_without_moving_the_root_records_nothing() {
        let old = ws(Some(tracker(TrackerRoot::Path { path: "/home/u/vault".into() })));
        let mut new = ws(Some(tracker(TrackerRoot::Path { path: "/home/u/vault".into() })));
        new.color = "#98c379".into();
        let out = with_previous_location(Some(&old), new);
        assert!(out.tracker.unwrap().previous_location.is_none());
    }

    #[test]
    fn creating_a_workspace_records_nothing() {
        let new = ws(Some(tracker(TrackerRoot::Path { path: "/home/u/vault".into() })));
        let out = with_previous_location(None, new);
        assert!(out.tracker.unwrap().previous_location.is_none());
    }

    #[test]
    fn an_unmoved_pending_pointer_wins_over_the_old_effective_root() {
        // The cards are at the seeded location, not at the root the old config
        // resolved to — nothing was ever written to a root that was configured
        // and then left behind. Overwriting the pointer here would send the
        // migration looking in an empty folder.
        let old = seed_previous_location(ws(Some(v1_external("/home/u/vault/Tasks"))));
        let new = ws(Some(tracker(TrackerRoot::Path { path: "/home/u/other".into() })));
        let out = with_previous_location(Some(&old), new);
        let prev = out.tracker.unwrap().previous_location.expect("carried forward");
        assert_eq!(prev.root, "/home/u/vault/Tasks");
    }

    #[test]
    fn moving_back_to_where_the_cards_are_clears_the_pointer() {
        // The cards are at /home/u/vault/cowork-deck-tasks/tasks, and pointing
        // the tracker straight at that folder resolves to it unchanged — the
        // third recognition case. There is nothing to migrate.
        let old = seed_previous_location(ws(Some(v1_external(
            "/home/u/vault/cowork-deck-tasks/tasks",
        ))));
        let mut new = ws(Some(tracker(TrackerRoot::Path {
            path: "/home/u/vault/cowork-deck-tasks/tasks".into(),
        })));
        new.name = "Tasks".into();
        let out = with_previous_location(Some(&old), new);
        assert!(out.tracker.unwrap().previous_location.is_none());
    }

    #[test]
    fn every_save_stamps_the_current_config_version() {
        // A dismissed banner must not come back on the next read, which is only
        // true while every persisting path leaves v at the current value.
        let out = with_previous_location(None, ws(Some(v1_external("/home/u/vault/Tasks"))));
        assert_eq!(out.tracker.unwrap().version, TRACKER_CONFIG_VERSION);
    }

    /// A workspace whose external root is `dir`, with `previous_location`
    /// pointing at `old` as a folder the cards were never moved out of.
    fn ws_with_previous(dir: &std::path::Path, name: &str, old: &std::path::Path) -> Workspace {
        Workspace {
            id: "w1".into(),
            name: name.into(),
            path: "/home/u/proj".into(),
            color: "#61afef".into(),
            github: None,
            tracker: Some(TrackerConfig {
                tracker: Tracked::One(TrackerProvider::Fs {
                    root: TrackerRoot::Path { path: dir.to_string_lossy().to_string() },
                }),
                previous_location: Some(PreviousLocation {
                    root: old.to_string_lossy().to_string(),
                    project: "cowork-deck".into(),
                    was_project_root: false,
                }),
                version: TRACKER_CONFIG_VERSION,
            }),
            repo: None,
        }
    }

    /// Renamed from the original `write_card` to make room for the board-editor
    /// fixture below of the same short name but a different shape (filename and
    /// status are both caller-chosen there); the two are not interchangeable.
    fn write_offer_card(dir: &std::path::Path, id: &str, project: &str) {
        std::fs::write(
            dir.join(format!("{id}-t.md")),
            format!("---\nid: {id}\ntitle: t\nkind: task\nstatus: open\nproject: {project}\ncreated: c\norigin: human\n---\nbody\n"),
        )
        .unwrap();
    }

    #[test]
    fn offer_counts_what_moves_and_what_stays() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("Tasks");
        std::fs::create_dir_all(&old).unwrap();
        write_offer_card(&old, "01A", "cowork-deck");
        write_offer_card(&old, "01B", "cowork-deck");
        write_offer_card(&old, "01C", "other-project");

        let ws = ws_with_previous(dir.path(), "cowork-deck", &old);
        let (offer, _) = offer_for(&ws).expect("readable").expect("an offer");

        assert_eq!(offer.moving, 2);
        assert_eq!(offer.leaving_foreign, 1);
        assert_eq!(offer.from, old.to_string_lossy());
        assert_eq!(
            offer.to,
            dir.path().join("cowork-deck-tasks").join("cowork-deck").to_string_lossy(),
        );
        assert!(!offer.renaming_project);
    }

    #[test]
    fn offer_says_project_gets_rewritten_after_a_rename() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("cowork-deck");
        std::fs::create_dir_all(&old).unwrap();
        write_offer_card(&old, "01A", "cowork-deck");

        // previous_location.project is "cowork-deck", the workspace is now "deck".
        let ws = ws_with_previous(dir.path(), "deck", &old);
        let (offer, _) = offer_for(&ws).expect("readable").expect("an offer");

        assert!(offer.renaming_project, "cards still name the old project");
        assert_eq!(offer.moving, 1);
    }

    #[test]
    fn there_is_no_offer_when_the_old_root_holds_nothing_of_ours() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("Tasks");
        std::fs::create_dir_all(&old).unwrap();
        write_offer_card(&old, "01C", "other-project");

        let ws = ws_with_previous(dir.path(), "cowork-deck", &old);
        assert!(offer_for(&ws).expect("readable").is_none());
    }

    #[test]
    fn a_missing_old_root_yields_no_offer_but_is_not_an_error() {
        // An unmounted volume, not a resolved migration. The caller must not
        // clear the pointer on this — the folder can come back.
        let dir = tempfile::tempdir().unwrap();
        let ws = ws_with_previous(dir.path(), "cowork-deck", &dir.path().join("gone"));
        assert!(offer_for(&ws).expect("not an error").is_none());
    }

    #[test]
    fn there_is_no_offer_without_a_previous_location() {
        let ws = ws(Some(tracker(TrackerRoot::Path { path: "/home/u/vault".into() })));
        assert!(offer_for(&ws).expect("readable").is_none());
    }

    #[test]
    fn turning_the_tracker_off_records_nothing() {
        // There is nowhere to move cards to, so a pointer would describe a
        // migration that can never be offered.
        let old = ws(Some(tracker(TrackerRoot::Path { path: "/home/u/vault".into() })));
        let out = with_previous_location(Some(&old), ws(None));
        assert!(out.tracker.is_none());
    }

    #[test]
    fn a_broken_board_file_yields_the_default_steps_and_an_error_the_board_can_show() {
        // Both halves matter: the board has to draw something, and the person has
        // to be told they are not looking at the workflow they wrote.
        let dir = tempfile::tempdir().unwrap();
        let ws = ws(Some(tracker(TrackerRoot::Path { path: dir.path().to_string_lossy().to_string() })));
        let (root, _) = resolve_root(&ws).expect("configured");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(crate::tasks::board::BOARD_FILE), "{ \"steps\": [ oops").unwrap();

        // Asked of `board_for`, which is what the board itself now reads: since
        // Task 8 the configuration and its error reach the frontend from there,
        // and `fs_provider_for` is handed the result rather than loading again.
        let loaded = board_for(&ws);
        assert_eq!(loaded.config.step_ids(), BoardConfig::default_config().step_ids());
        let err = loaded.error.expect("the reason has to reach the board");
        assert!(err.contains(crate::tasks::board::BOARD_FILE), "{err}");
    }

    #[test]
    fn task_draft_input_deserializes_from_exactly_what_the_frontend_sends() {
        let json = r#"{"title":"Fix the thing","kind":"bug","body":"details here"}"#;
        let draft: TaskDraftInput = serde_json::from_str(json).expect("must deserialize");
        assert_eq!(draft.title, "Fix the thing");
        assert_eq!(draft.kind.as_str(), "bug");
        assert_eq!(draft.body, "details here");
    }

    #[test]
    fn task_draft_input_rejects_a_smuggled_origin_field() {
        // deny_unknown_fields: a payload that tries to claim `origin: session`
        // must fail to deserialize rather than silently drop the key — the
        // guarantee is that IPC cannot forge a card's origin at all.
        let json = r#"{"title":"t","kind":"bug","body":"b","origin":"session"}"#;
        let result: Result<TaskDraftInput, _> = serde_json::from_str(json);
        assert!(result.is_err(), "smuggled `origin` must be rejected, got {result:?}");
    }

    #[test]
    fn preview_names_both_folders_when_neither_exists() {
        let dir = tempfile::tempdir().unwrap();
        let p = root_preview("cowork-deck", &dir.path().to_string_lossy());
        // Outermost first, so the form can read them out in the order they
        // appear in the path.
        assert_eq!(p.creating, vec!["cowork-deck-tasks", "cowork-deck"]);
        assert!(!p.base_missing);
        assert_eq!(
            p.root,
            dir.path().join("cowork-deck-tasks").join("cowork-deck").to_string_lossy(),
        );
    }

    #[test]
    fn preview_names_only_the_project_folder_when_the_container_exists() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("cowork-deck-tasks")).unwrap();
        let p = root_preview("cowork-deck", &dir.path().to_string_lossy());
        assert_eq!(p.creating, vec!["cowork-deck"]);
        assert!(!p.base_missing);
    }

    #[test]
    fn preview_promises_nothing_when_everything_is_already_there() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("cowork-deck-tasks").join("cowork-deck")).unwrap();
        let p = root_preview("cowork-deck", &dir.path().to_string_lossy());
        // Silence means there is nothing to create. An "already exists" line
        // would be noise on every later edit of the same workspace.
        assert!(p.creating.is_empty());
        assert!(!p.base_missing);
    }

    #[test]
    fn preview_promises_nothing_when_the_picked_folder_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let p = root_preview("cowork-deck", &dir.path().join("vualt").to_string_lossy());
        assert!(p.base_missing);
        assert!(p.creating.is_empty(), "nothing is created when the base is absent");
    }

    #[test]
    fn preview_resolves_a_picked_container_the_same_way_resolve_root_does() {
        // Both sides are asked, and their answers compared. Sharing
        // `append_layout` is how they agree, but a second implementation that
        // happened to agree on the day it was written would pass a test that only
        // asserted the preview's own output.
        let dir = tempfile::tempdir().unwrap();
        let container = dir.path().join("cowork-deck-tasks");
        std::fs::create_dir(&container).unwrap();
        let picked = container.to_string_lossy().to_string();

        let w = ws(Some(tracker(TrackerRoot::Path { path: picked.clone() })));
        let (resolved, _) = resolve_root(&w).expect("configured");
        let p = root_preview(&w.name, &picked);

        assert_eq!(p.root, resolved.to_string_lossy());
        assert_eq!(p.root, container.join("cowork-deck").to_string_lossy());
        assert_eq!(p.creating, vec!["cowork-deck"]);
    }

    #[test]
    fn preview_names_the_renamed_sibling_it_would_create_in_the_container() {
        // The resolved root is not below the picked folder here but beside it, so
        // a walk down from the base would describe nothing while a folder was
        // about to be created behind the person's back.
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("cowork-deck-tasks").join("deck");
        std::fs::create_dir_all(&old).unwrap();
        let p = root_preview("board", &old.to_string_lossy());
        assert_eq!(p.root, old.with_file_name("board").to_string_lossy());
        assert_eq!(p.creating, vec!["board"]);
        assert!(!p.base_missing);
    }

    #[test]
    fn preview_promises_nothing_when_the_picked_folder_is_already_the_project_root() {
        // The third recognition case: the picked folder is already
        // `<container>/<slug>`, i.e. already the effective root. The base is the
        // container above it, so the climb has one level to consider and must
        // find it already there.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("cowork-deck-tasks").join("cowork-deck");
        std::fs::create_dir_all(&root).unwrap();
        let p = root_preview("cowork-deck", &root.to_string_lossy());
        assert_eq!(p.root, root.to_string_lossy());
        assert!(p.creating.is_empty());
        assert!(!p.base_missing);
    }

    // --- board editor: rewrite_step / step_usage / save_config ---
    //
    // A shared vault root holds other projects' cards, so every fixture below
    // matches cards against a workspace named "proj" the same way `rewrite_step`
    // and `step_usage` do.
    use crate::tasks::board::{Kind, Step, BOARD_FILE};

    /// The configuration `workspace_with_root` writes to disk: `todo` and `next`
    /// so a rewrite has somewhere to land, `done` so it has a terminal step, and
    /// `task` so a written card's `kind:` is one the configuration recognises.
    /// Shared with `base_config` below rather than duplicated, so a test that
    /// passes "the configuration about to be saved" to `rewrite_step` is
    /// passing the same shape that is actually on disk, by construction.
    const TEST_BOARD_JSON: &str = r#"{"steps":[{"id":"todo","label":"To do"},
                     {"id":"next","label":"Next"},
                     {"id":"done","label":"Done","terminal":true}],
        "kinds":[{"id":"task","label":"Task"}]}"#;

    fn base_config() -> BoardConfig {
        crate::tasks::board::parse(TEST_BOARD_JSON).expect("valid")
    }

    /// A workspace named "proj" whose tracker root actually exists on disk, with
    /// `TEST_BOARD_JSON` already written beside it.
    ///
    /// Returns the `TempDir` guard alongside `root` rather than leaking it with
    /// `TempDir::keep`: every other fixture in this file keeps its own inline
    /// `tempfile::tempdir()` in scope for the whole test body, and a returned
    /// guard does exactly that for its caller — bind it (`let (_dir, root, ws)
    /// = …`) and it cleans up when the test ends, unlike one that is dropped
    /// before the caller ever sees `root`.
    fn workspace_with_root() -> (tempfile::TempDir, PathBuf, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        let mut w = ws(Some(tracker(TrackerRoot::Path {
            path: dir.path().to_string_lossy().to_string(),
        })));
        w.name = "proj".into();
        let (root, _) = resolve_root(&w).expect("configured");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(BOARD_FILE), TEST_BOARD_JSON).unwrap();
        (dir, root, w)
    }

    /// One card as the GitHub provider produces it: an issue number for an id, a
    /// step, and nothing else the count looks at.
    fn issue_card(id: &str, step: &str) -> Task {
        Task {
            id: id.into(),
            title: "t".into(),
            kind: KindId(String::new()),
            status: StepId(step.into()),
            project: "cowork-deck".into(),
            created: String::new(),
            resolved: None,
            origin: TaskOrigin::Human,
            session: None,
            body: String::new(),
            path: String::new(),
            damaged: None,
            conflict: false,
            labels: Vec::new(),
        }
    }

    fn write_card(dir: &std::path::Path, filename: &str, id: &str, project: &str, status: &str) {
        std::fs::write(
            dir.join(filename),
            format!(
                "---\nid: {id}\ntitle: t\nkind: task\nstatus: {status}\nproject: {project}\ncreated: c\norigin: human\n---\nbody\n"
            ),
        )
        .unwrap();
    }

    fn write_card_with_extra(
        dir: &std::path::Path,
        filename: &str,
        id: &str,
        project: &str,
        status: &str,
        extra: &str,
    ) {
        std::fs::write(
            dir.join(filename),
            format!(
                "---\nid: {id}\ntitle: t\nkind: task\nstatus: {status}\nproject: {project}\ncreated: c\norigin: human\n{extra}\n---\nbody\n"
            ),
        )
        .unwrap();
    }

    #[test]
    fn rewriting_a_step_touches_only_this_project_s_cards() {
        // A shared vault root holds other projects' cards, and fs.rs::resolve
        // already refuses to write those.
        let (_dir, root, ws) = workspace_with_root();
        write_card(&root, "mine.md", "01A", "proj", "todo");
        write_card(&root, "theirs.md", "01B", "other-proj", "todo");
        let report = rewrite_step(&ws, &StepId("todo".into()), &StepId("next".into()), &base_config()).unwrap();
        assert_eq!(report.rewritten, 1);
        assert!(std::fs::read_to_string(root.join("mine.md")).unwrap().contains("status: next"));
        assert!(std::fs::read_to_string(root.join("theirs.md")).unwrap().contains("status: todo"));
    }

    #[test]
    fn rewriting_a_step_validates_against_the_configuration_about_to_be_saved_not_the_one_on_disk() {
        // Review round 1, Critical #1: `rewrite_step` runs before the new
        // configuration is saved, so a rename's target id is not yet in the
        // on-disk board.json — only in the draft the caller is about to save.
        // "in-progress" is nowhere in `TEST_BOARD_JSON`, so this fails unless
        // `rewrite_step` validates against `draft`, not the file.
        let (_dir, root, ws) = workspace_with_root();
        write_card(&root, "mine.md", "01A", "proj", "todo");
        let draft = crate::tasks::board::parse(
            r#"{"steps":[{"id":"todo","label":"To do"},
                         {"id":"in-progress","label":"In progress"},
                         {"id":"done","label":"Done","terminal":true}],
                "kinds":[{"id":"task","label":"Task"}]}"#,
        ).unwrap();
        let report = rewrite_step(&ws, &StepId("todo".into()), &StepId("in-progress".into()), &draft).unwrap();
        assert_eq!(report.rewritten, 1, "{:?}", report.skipped);
        assert!(std::fs::read_to_string(root.join("mine.md")).unwrap().contains("status: in-progress"));
    }

    #[test]
    fn rewriting_a_terminal_step_to_another_terminal_step_preserves_resolved_byte_for_byte() {
        // Re-review round 1: `rewrite_step` validates against the draft (Critical
        // #1's fix), but the draft never lists `from` — that id is exactly what
        // is being renamed away — so `is_terminal(&card.status)` inside `update`
        // looked up an id guaranteed absent from that board and always got
        // `false`, restamping every card in this exact "done -> shipped" case
        // instead of preserving `resolved`.
        let (_dir, root, ws) = workspace_with_root();
        write_card_with_extra(&root, "mine.md", "01A", "proj", "done", "resolved: 2020-01-01T00:00:00Z");
        let draft = crate::tasks::board::parse(
            r#"{"steps":[{"id":"todo","label":"To do"},
                         {"id":"next","label":"Next"},
                         {"id":"shipped","label":"Shipped","terminal":true}],
                "kinds":[{"id":"task","label":"Task"}]}"#,
        ).unwrap();
        let report = rewrite_step(&ws, &StepId("done".into()), &StepId("shipped".into()), &draft).unwrap();
        assert_eq!(report.rewritten, 1, "{:?}", report.skipped);
        let text = std::fs::read_to_string(root.join("mine.md")).unwrap();
        let reread = crate::tasks::frontmatter::parse_card(&text, "mine.md").expect("still a card");
        assert_eq!(reread.status.as_str(), "shipped");
        assert_eq!(
            reread.resolved.as_deref(), Some("2020-01-01T00:00:00Z"),
            "terminal-to-terminal must not restamp: {text}",
        );
    }

    #[test]
    fn retiring_a_terminal_step_to_a_non_terminal_destination_clears_resolved() {
        // The other half of the same collision: `from`'s true terminality has to
        // come from somewhere other than the draft when the draft drops it.
        let (_dir, root, ws) = workspace_with_root();
        write_card_with_extra(&root, "mine.md", "01A", "proj", "done", "resolved: 2020-01-01T00:00:00Z");
        let draft = crate::tasks::board::parse(
            r#"{"steps":[{"id":"todo","label":"To do"},
                         {"id":"next","label":"Next"},
                         {"id":"archived","label":"Archived","terminal":true}],
                "kinds":[{"id":"task","label":"Task"}]}"#,
        ).unwrap();
        // Retiring "done" (terminal on disk) and sending its cards to "next"
        // (non-terminal).
        let report = rewrite_step(&ws, &StepId("done".into()), &StepId("next".into()), &draft).unwrap();
        assert_eq!(report.rewritten, 1, "{:?}", report.skipped);
        let text = std::fs::read_to_string(root.join("mine.md")).unwrap();
        let reread = crate::tasks::frontmatter::parse_card(&text, "mine.md").expect("still a card");
        assert_eq!(reread.status.as_str(), "next");
        assert_eq!(reread.resolved, None, "leaving a terminal step for a non-terminal one must clear resolved: {text}");
    }

    #[test]
    fn rewriting_a_step_skips_a_damaged_card_and_says_which() {
        let (_dir, root, ws) = workspace_with_root();
        std::fs::write(root.join("note.md"), "---\nid: 01C\nstatus: todo\n---\nA note.\n").unwrap();
        let report = rewrite_step(&ws, &StepId("todo".into()), &StepId("next".into()), &base_config()).unwrap();
        assert_eq!(report.rewritten, 0);
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(report.skipped[0].file_name, "note.md");
    }

    #[test]
    fn rewriting_preserves_unknown_frontmatter_keys() {
        let (_dir, root, ws) = workspace_with_root();
        write_card_with_extra(&root, "mine.md", "01A", "proj", "todo", "tags: [inbox]");
        rewrite_step(&ws, &StepId("todo".into()), &StepId("next".into()), &base_config()).unwrap();
        assert!(std::fs::read_to_string(root.join("mine.md")).unwrap().contains("tags: [inbox]"));
    }

    #[test]
    fn step_usage_counts_this_project_s_cards_per_step() {
        let (_dir, root, ws) = workspace_with_root();
        write_card(&root, "a.md", "01A", "proj", "todo");
        write_card(&root, "b.md", "01B", "proj", "todo");
        write_card(&root, "c.md", "01C", "proj", "done");
        let usage = step_usage(&ws).unwrap();
        let count = |id: &str| usage.iter().find(|u| u.step.as_str() == id).map(|u| u.count);
        assert_eq!(count("todo"), Some(2));
        assert_eq!(count("done"), Some(1));
    }

    #[test]
    fn saving_a_configuration_refuses_an_invalid_one_and_leaves_the_file_alone() {
        let (_dir, root, ws) = workspace_with_root();
        let before = std::fs::read(root.join(BOARD_FILE)).unwrap();
        let bad = BoardConfig { v: 1,
            steps: vec![Step { id: StepId("a".into()), label: "A".into(), terminal: false, working: false }],
            kinds: vec![Kind { id: KindId("k".into()), label: "K".into() }] };
        assert!(save_config(&ws, bad).is_err());
        assert_eq!(std::fs::read(root.join(BOARD_FILE)).unwrap(), before);
    }

    #[test]
    fn saving_refuses_to_overwrite_a_board_file_the_program_could_not_parse() {
        // Review round 1, Important #3: a valid *new* configuration must not
        // silently replace a hand-written board.json the program could not
        // read — the person has to fix their own typo, not lose it.
        let (_dir, root, ws) = workspace_with_root();
        std::fs::write(root.join(BOARD_FILE), "{ not json").unwrap();
        let before = std::fs::read(root.join(BOARD_FILE)).unwrap();
        let good = BoardConfig {
            v: 1,
            steps: vec![Step { id: StepId("a".into()), label: "A".into(), terminal: true, working: false }],
            kinds: vec![Kind { id: KindId("k".into()), label: "K".into() }],
        };
        assert!(save_config(&ws, good).is_err(), "an unparsable board.json must not be silently replaced");
        assert_eq!(std::fs::read(root.join(BOARD_FILE)).unwrap(), before);
    }

    #[test]
    fn saving_a_valid_configuration_writes_it_and_it_reads_back() {
        let (_dir, root, ws) = workspace_with_root();
        let cfg = BoardConfig {
            v: 1,
            steps: vec![
                Step { id: StepId("todo".into()), label: "To do".into(), terminal: false, working: false },
                Step { id: StepId("done".into()), label: "Done".into(), terminal: true, working: false },
            ],
            kinds: vec![Kind { id: KindId("task".into()), label: "Task".into() }],
        };
        save_config(&ws, cfg).expect("a valid configuration must save");
        let on_disk = std::fs::read_to_string(root.join(BOARD_FILE)).unwrap();
        assert_eq!(crate::tasks::board::parse(&on_disk).unwrap().step_ids(), vec!["todo", "done"]);
    }

    #[test]
    fn rewriting_a_step_leaves_cards_in_other_steps_alone() {
        let (_dir, root, ws) = workspace_with_root();
        write_card(&root, "mine.md", "01A", "proj", "todo");
        write_card(&root, "other.md", "01B", "proj", "done");
        let report = rewrite_step(&ws, &StepId("todo".into()), &StepId("next".into()), &base_config()).unwrap();
        assert_eq!(report.rewritten, 1);
        assert!(
            std::fs::read_to_string(root.join("other.md")).unwrap().contains("status: done"),
            "a card in a different step must not be touched"
        );
    }

    #[test]
    fn step_usage_ignores_a_damaged_card_with_no_status_field() {
        let (_dir, root, ws) = workspace_with_root();
        write_card(&root, "a.md", "01A", "proj", "todo");
        std::fs::write(root.join("broken.md"), "---\nid: 01Z\nproject: proj\n---\nx\n").unwrap();
        let usage = step_usage(&ws).unwrap();
        assert!(usage.iter().all(|u| !u.step.as_str().is_empty()), "{usage:?}");
        let count = |id: &str| usage.iter().find(|u| u.step.as_str() == id).map(|u| u.count);
        assert_eq!(count("todo"), Some(1));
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

    /// The two functions that used `provider_for` for its concrete methods must
    /// now name `fs_provider_for` — asserted through their public commands'
    /// behaviour rather than by reading the source, so a future edit that
    /// switches one back is caught.
    #[test]
    fn step_usage_refuses_a_github_workspace_rather_than_scanning_a_folder() {
        let err = step_usage(&ws(Some(github_tracker()))).unwrap_err();
        assert!(err.contains("folder"), "{err}");
    }

    #[test]
    fn a_step_rewrite_and_a_config_save_refuse_a_github_workspace() {
        let w = ws(Some(github_tracker()));
        assert!(rewrite_step(&w, &StepId("open".into()), &StepId("closed".into()), &github_board())
            .is_err());
        assert!(save_config(&w, github_board()).is_err());
    }

    /// Only a GitHub board refuses a migration question. The two cases that
    /// matter are the other two: an unconfigured workspace and a source this
    /// build cannot read both have *no offer*, which is `Ok(None)` and not an
    /// error, and Task 10's broader check turned both into one — on a command
    /// polled every board tick whose caller discards the error
    /// (`main.ts:248`). A test that pinned only the GitHub case would pass
    /// again the moment someone widened it back.
    #[test]
    fn only_a_github_board_refuses_a_migration_question() {
        let refusal = migration_refusal(&ws(Some(github_tracker())))
            .expect("a github board has no folder to migrate between");
        assert!(refusal.contains("folder"), "{refusal}");

        // Unconfigured: no refusal, and `offer_for` answers `Ok(None)`. The two
        // together are what make the command return `Ok(None)`, so the
        // composition is pinned rather than just the guard.
        assert_eq!(migration_refusal(&ws(None)), None);
        assert!(offer_for(&ws(None)).unwrap().is_none());

        // A source written by a newer build (#117): same answer, same reason.
        let unknown = ws(Some(TrackerConfig {
            tracker: Tracked::One(TrackerProvider::Unknown(serde_json::json!({"type": "jira"}))),
            previous_location: None,
            version: crate::model::TRACKER_CONFIG_VERSION,
        }));
        assert_eq!(migration_refusal(&unknown), None);
        assert!(offer_for(&unknown).unwrap().is_none());

        // …and `Ok(None)` is where the danger is, because the command reads it
        // as "the pointer has done its job". Give that same config a
        // `previousLocation` whose root exists and the old code cleared the
        // pointer *and* stamped `version` onto a config this build cannot
        // read — a poll tick, every board tick, silently rewriting a newer
        // build's configuration. #117's failure mode by a new route.
        let live = tempfile::tempdir().unwrap();
        let unknown_with_pointer = ws(Some(TrackerConfig {
            tracker: Tracked::One(TrackerProvider::Unknown(serde_json::json!({"type": "jira"}))),
            previous_location: Some(PreviousLocation {
                root: live.path().to_string_lossy().to_string(),
                project: "cowork-deck".into(),
                was_project_root: false,
            }),
            version: crate::model::TRACKER_CONFIG_VERSION,
        }));
        assert!(offer_for(&unknown_with_pointer).unwrap().is_none(), "nothing of ours to read");
        assert!(
            !may_forget_previous_location(&unknown_with_pointer),
            "clearing it would rewrite a config only a newer build understands",
        );
    }

    /// The other half: the gate must not cost a folder-backed workspace the
    /// forgetting it is there for. An old root that is readable and holds
    /// nothing of ours has genuinely done its job.
    #[test]
    fn a_folder_backed_workspace_still_forgets_an_emptied_old_root() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("Tasks");
        std::fs::create_dir_all(&old).unwrap();
        let w = ws_with_previous(dir.path(), "cowork-deck", &old);
        assert!(offer_for(&w).unwrap().is_none(), "an empty old root offers nothing");
        assert!(may_forget_previous_location(&w));
    }

    /// And a root that is not there keeps its pointer, folder-backed or not: an
    /// unmounted volume is not a resolved migration, and the banner has to come
    /// back with the volume.
    #[test]
    fn a_missing_old_root_keeps_its_pointer() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("never-existed");
        assert!(!may_forget_previous_location(&ws_with_previous(dir.path(), "cowork-deck", &gone)));
    }

    /// "Open" is "not closed", asked of the board rather than assumed: the file
    /// board can have three non-terminal steps.
    #[test]
    fn the_open_count_is_everything_not_in_a_terminal_step() {
        let cards = vec![
            issue_card("1", "open"),
            issue_card("2", "open"),
            issue_card("3", "closed"),
        ];
        assert_eq!(open_count(&cards, &github_board()), 2);
    }

    #[test]
    fn a_board_with_no_open_cards_counts_zero_rather_than_being_absent() {
        assert_eq!(open_count(&[issue_card("3", "closed")], &github_board()), 0);
    }

    /// The form asks before the save, so the workspace still has its file
    /// tracker at this point. A workspace whose tracker is already GitHub — or
    /// none — has no folder to count, and `None` is the honest answer.
    #[test]
    fn the_open_count_is_absent_for_a_workspace_with_no_folder() {
        assert_eq!(open_count_at_root(&ws(Some(github_tracker()))), None);
        assert_eq!(open_count_at_root(&ws(None)), None);
    }

    #[test]
    fn the_open_count_reads_the_configured_root() {
        let dir = tempfile::tempdir().unwrap();
        let w = ws(Some(tracker(TrackerRoot::Path { path: dir.path().to_string_lossy().into() })));
        let (root, creation) = resolve_root(&w).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        let p = FsTaskProvider::new(root, creation);
        p.create(crate::tasks::model::TaskDraft {
            title: "A card".into(), kind: KindId("task".into()), body: String::new(),
            project: "cowork-deck".into(), origin: TaskOrigin::Human, session: None,
        })
        .unwrap();
        assert_eq!(open_count_at_root(&w), Some(1));
    }

    /// An unreadable root is not zero: "0 open cards" would invite a switch that
    /// silently abandons a folder full of them.
    #[test]
    fn an_unreadable_root_reports_nothing_rather_than_zero() {
        let w = ws(Some(tracker(TrackerRoot::Path { path: "/nonexistent/xyz".into() })));
        assert_eq!(open_count_at_root(&w), None);
    }

    /// Three page sizes live in both languages, and each is load-bearing on both
    /// sides: two decide what this crate fetches and what the frontend calls a short
    /// page, and the third decides where "Show more" stops offering itself and where
    /// `tasks_list` stops honouring it. That last one is the pairing that would fail
    /// quietly — past the clamp the button asks for a page it already has, so it
    /// would sit on screen doing nothing.
    ///
    /// Read out of `src/issues.ts` rather than duplicated as a literal: a comment
    /// saying "mirrors X" is not a check. Checked from here rather than from vitest
    /// because reading a file there would mean `@types/node` — a dependency for one
    /// assertion. Matched loosely, on the `export const NAME = <digits>` shape: the
    /// point is to fail when one side is edited alone, and a rename fails it too,
    /// which is correct.
    #[test]
    fn the_page_sizes_agree_with_the_frontend() {
        let ts = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/issues.ts"))
            .expect("src/issues.ts");
        let ts_const = |name: &str| -> usize {
            let at = ts
                .find(&format!("export const {name} = "))
                .unwrap_or_else(|| panic!("{name} not found in src/issues.ts — was it renamed?"));
            let rest = &ts[at + format!("export const {name} = ").len()..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().unwrap_or_else(|_| panic!("{name} is not a plain number"))
        };
        assert_eq!(crate::tasks::gh_issues::OPEN_PAGE_LIMIT, ts_const("OPEN_PAGE_LIMIT"));
        assert_eq!(crate::tasks::gh_issues::CLOSED_PAGE_LIMIT, ts_const("CLOSED_PAGE_LIMIT"));
        assert_eq!(MAX_PAGE_LIMIT, ts_const("MAX_PAGE_LIMIT"));
    }
}
