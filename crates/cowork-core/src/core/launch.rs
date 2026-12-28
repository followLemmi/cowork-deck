//! Starting a process on a pty: an agent, one command, or a plain shell.

use super::auth::SessionAuth;
use super::sessions::{report_exit, run_status_of};
use super::Core;
use crate::hooks::build_settings_json;
use crate::store::Store;
use crate::which;
use serde::Serialize;

/// Successful discoveries only — a miss stays retryable so installing claude
/// and pressing "try again" works without restarting the app. The expensive
/// probes run at most once per process; `start_session` reads the cache.
static CLAUDE_CACHE: std::sync::OnceLock<which::Resolution> = std::sync::OnceLock::new();

pub fn which_claude() -> Option<which::Resolution> {
    // Respect an explicit override, else run the shared discovery: PATH,
    // known install dirs, login shell. An npm/nvm-installed claude is a
    // `#!/usr/bin/env node` script, which is why the resolution's captured
    // PATH matters to the session that runs it (see `which::Resolution`).
    if let Ok(p) = std::env::var("COWORK_CLAUDE_PATH") {
        if !p.is_empty() {
            return Some(which::Resolution { program: p, path_env: None });
        }
    }
    if let Some(hit) = CLAUDE_CACHE.get() {
        return Some(hit.clone());
    }
    let names: &[&str] = if cfg!(windows) { &["claude.cmd", "claude"] } else { &["claude"] };
    // Native installer, `claude migrate-installer`, and common npm setups.
    let mut candidates = which::under_home(if cfg!(windows) {
        &[".local/bin/claude.exe", ".bun/bin/claude.exe", ".volta/bin/claude.exe"]
    } else {
        &[".local/bin/claude", ".claude/local/claude", ".npm-global/bin/claude", ".volta/bin/claude", ".bun/bin/claude"]
    });
    if cfg!(windows) {
        if let Ok(appdata) = std::env::var("APPDATA") {
            candidates.push(format!("{appdata}\\npm\\claude.cmd"));
        }
    } else {
        candidates.push("/opt/homebrew/bin/claude".to_string());
        candidates.push("/usr/local/bin/claude".to_string());
    }
    let found = which::discover(names, &candidates, &which::version_runs)?;
    Some(CLAUDE_CACHE.get_or_init(|| found).clone())
}

static CODEX_CACHE: std::sync::OnceLock<which::Resolution> = std::sync::OnceLock::new();

/// [`which_claude`], for Codex.
pub fn which_codex() -> Option<which::Resolution> {
    if let Some(p) = std::env::var("COWORK_CODEX_PATH").ok().filter(|p| !p.is_empty()) {
        return Some(which::Resolution { program: p, path_env: None });
    }
    if let Some(hit) = CODEX_CACHE.get() {
        return Some(hit.clone());
    }
    let mut candidates = which::under_home(&[".local/bin/codex", ".npm-global/bin/codex", ".volta/bin/codex", ".bun/bin/codex", ".cargo/bin/codex"]);
    candidates.extend(["/opt/homebrew/bin/codex", "/usr/local/bin/codex"].map(String::from));
    let found = which::discover(&["codex"], &candidates, &which::version_runs)?;
    Some(CODEX_CACHE.get_or_init(|| found).clone())
}

/// The sentence a workspace with no folder on this machine gets.
///
/// A marker the frontend can match on, the way `unavailableFrom` matches the
/// `gh` states, plus prose for anywhere that only shows the text.
pub fn no_local_path(workspace_id: Option<&str>) -> String {
    let _ = workspace_id;
    "no-local-path: this workspace has no folder on this machine yet. \
     Point it at one before starting a session here."
        .to_string()
}

/// Build the argv (after the program name) for launching an interactive claude
/// session. First launch pins our own session id via `--session-id`; restart/
/// restore resumes a conversation via `--resume` (no prompt — context already
/// lives in the resumed session).
///
/// `resume` names the conversation rather than merely asking for one, and that
/// is deliberate: it used to be a `bool`, and the id it resumed was
/// `session_id` — the id the deck launched with, which stops naming the
/// conversation the person is in the moment they type `/clear` (#199). A caller
/// that has to state the id cannot reintroduce that by omission. See
/// [`resume_target`] for where the id comes from.
pub fn build_claude_args(
    settings_json: &str,
    initial_prompt: &Option<String>,
    session_id: &str,
    resume: Option<&str>,
    memory: &[String],
) -> Vec<String> {
    let mut args = vec!["--settings".to_string(), settings_json.to_string()];
    // Before the branch, so memory reaches **both** launch paths. Added inside
    // one of them, a session that survived a restart would quietly lose its
    // memory — and a restored tile is exactly the long-running session most
    // likely to want it.
    //
    // Position also matters for a second, sharper reason. `--mcp-config` is
    // **variadic** — `<configs...>` — so it keeps consuming arguments until one
    // starts with a dash. Measured: `claude --mcp-config '<json>' mcp list` fails
    // with "MCP config file not found: mcp" and "…: list", having swallowed both.
    // On a first launch the initial prompt is a *positional* argument, so memory
    // placed after `--session-id <id>` would have `--mcp-config` eat the prompt.
    // Here it is followed by `--session-id` or `--resume`, both flags, so the
    // variadic stops where it should. `no_positional_follows_the_mcp_config`
    // pins that.
    args.extend_from_slice(memory);
    if let Some(conversation) = resume {
        args.push("--resume".to_string());
        args.push(conversation.to_string());
    } else {
        args.push("--session-id".to_string());
        args.push(session_id.to_string());
        if let Some(p) = initial_prompt {
            args.push(p.clone());
        }
    }
    args
}

/// How Claude Code is told of the memory's server and when to use it, for
/// [`build_claude_args`]. Nothing where there is none, so that needs no branch there.
///
/// Additive, and deliberately **not** with `--strict-mcp-config`, which would switch off
/// every MCP server the person configured for themselves.
fn memory_flags(server: Option<crate::memory::Server>) -> Vec<String> {
    let Some(server) = server else { return Vec::new() };
    let config = serde_json::json!({
        "mcpServers": { crate::memory::SERVER: { "command": server.program, "args": server.args } }
    });
    vec![
        "--mcp-config".to_string(),
        config.to_string(),
        "--append-system-prompt".to_string(),
        crate::memory::MEMORY_INSTRUCTION.to_string(),
    ]
}

/// Which conversation a restart or a restore should resume, for a tile the deck
/// knows as `session`.
///
/// Three sources, in this order, and each one covers a case the next cannot:
///
/// 1. [`crate::resume_ids`] — what a hook reported during **this** app run. The
///    freshest answer, and the only one that is right for a `/clear` followed by
///    a ⟳ before the frontend's next poll tick has persisted anything.
/// 2. `resume_id` on the layout entry — the only copy that survives a restart,
///    and so the answer on the auto-restore path, where the map above is empty
///    for the whole of a restored tile's life until its first hook arrives.
/// 3. The launch id itself, which is what a session that has never been cleared
///    means, and what every layout written before the field existed says.
///
/// Resolved here rather than passed in from the frontend, and that is the point:
/// a caller that forgot to pass it would resume the pre-`/clear` conversation
/// with **nothing failing** — the launch id still names a real, resumable
/// conversation. That is #199 exactly, and it is not a mistake a second caller
/// should be able to make. The same reasoning put transcript recording inside
/// the listener rather than behind a callback.
///
/// The id is not checked against the transcripts on disk. A `--resume` naming a
/// conversation that has been deleted fails visibly — the tile goes to `error`
/// and offers ⟳ — whereas quietly falling back to the launch id is the silent
/// wrong answer this whole issue is about.
///
/// The layout is read best-effort all the same, and that is a decision rather
/// than an oversight. `layout()` reads an unparseable `sessions.json` as an
/// empty one, so a file damaged *while the app runs* would send a cleared tile
/// back to its launch id without a word — the failure above, by another route.
/// Refusing instead would mean no session restarts at all while the file is
/// damaged, uncleared ones included, and those are the great majority and would
/// all have been right. A tile that loses one `/clear` is the smaller harm than
/// a deck that will not restart anything, so this reads what it can get.
fn resume_target(store: &Store, session: &str) -> String {
    if let Some(current) = crate::resume_ids::get(session) {
        return current;
    }
    // Takes the store rather than the mutex, and the caller passes
    // `&state.store()` — so the guard is a temporary, dropped at the end of that
    // statement rather than held into the launch. See the note at the top of
    // this file about what `start_session` may and may not do. It used to take
    // the mutex and `lock().ok()`, which meant a poisoned lock fell back to the
    // launch id silently: after a `/clear` that is the conversation the person
    // just left, resumed on purpose (#463).
    //
    // Every window's entries, not this window's: a session that was handed to
    // another deck is owned by that one, and the id it should resume is a fact
    // about the conversation rather than about who is showing it.
    store
        .layout()
        .into_iter()
        .find(|e| e.session_id == session)
        .and_then(|e| e.resume_id)
        .filter(|id| !id.trim().is_empty())
        .unwrap_or_else(|| session.to_string())
}

/// Environment a session needs to file its own tickets. When the workspace has
/// no tracker, the tracker vars are omitted entirely rather than set to an
/// empty string — the CLI then fails loudly instead of writing somewhere
/// arbitrary, and the agent has no empty path to misread. `COWORK_TASK_ID` is
/// the exception: it is pushed unconditionally, same as `COWORK_SESSION`,
/// because the hooks that key off it need to know a card is linked even when
/// the workspace's tracker is unreachable.
///
/// The GitHub half is two variables and no folder. `COWORK_ISSUE_REPO` exists
/// for one reason: without it `guard`'s no-card branch goes silent, and that
/// branch is the only thing telling a *plainly started* session that this
/// workspace has a tracker at all — the launch prompt is built on the launch
/// path alone. Losing it would quietly kill the "found a side problem, file a
/// ticket" convention in every GitHub workspace. `COWORK_ISSUE_NUMBER` is the
/// analogue of `COWORK_TASK_ID` and is set only on the launch-from-an-issue path.
pub fn session_env(
    root: Option<&std::path::Path>,
    project: &str,
    task_bin: &str,
    session: &str,
    task_id: Option<&str>,
    issue_repo: Option<&str>,
    issue_number: Option<&str>,
) -> Vec<(String, String)> {
    let mut env = vec![("COWORK_SESSION".to_string(), session.to_string())];
    if let Some(root) = root {
        env.push(("COWORK_TASKS_DIR".to_string(), root.to_string_lossy().to_string()));
        env.push(("COWORK_PROJECT".to_string(), project.to_string()));
        env.push(("COWORK_TASK_BIN".to_string(), task_bin.to_string()));
    }
    // The hooks in hooks.rs find the card through this. Set on resume too:
    // a restored session that lost it would silently stop being reminded.
    if let Some(id) = task_id {
        env.push(("COWORK_TASK_ID".to_string(), id.to_string()));
    }
    if let Some(repo) = issue_repo {
        env.push(("COWORK_ISSUE_REPO".to_string(), repo.to_string()));
    }
    if let Some(n) = issue_number {
        env.push(("COWORK_ISSUE_NUMBER".to_string(), n.to_string()));
    }
    env
}

/// Everything the frontend supplies to launch a `claude` session.
///
/// A struct rather than fourteen parameters, which is what this was (#463). The
/// arity was not the whole objection: at that width a caller passing `cols` where
/// `rows` belongs, or a `bool` into the wrong one of two, compiles — and both
/// pairs are adjacent here. Named fields on one side and named properties on the
/// other remove the class.
///
/// The three things NOT in here are the ones the frontend does not send: the
/// window, the state, and the output channel. `sink` in
/// particular has to stay a parameter of its own — Tauri gives a `Channel` its
/// identity from the payload, and burying it in a struct is not a shape it
/// deserialises.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchRequest {
    pub session: String,
    pub cwd: String,
    pub workspace_id: Option<String>,
    pub initial_prompt: Option<String>,
    /// Set when the session is launched from (or restored with) a tracker card —
    /// see `session_env`.
    pub task_id: Option<String>,
    pub cols: u16,
    pub rows: u16,
    pub resume: bool,
    /// Set when this launch comes from a scenario, by any route. Absent for a
    /// card, an issue, a pull request or a bare "+ session" — the journal answers
    /// "what did my scenarios do", not "what did I run yesterday".
    pub scenario: Option<crate::run_journal::ScenarioLaunch>,
    /// Deliberately replacing a process that is still live under this id — the
    /// restart button, and nothing else. Left false, a launch into an id that is
    /// already running is refused rather than silently killing what is there; see
    /// `PtyManager::spawn`.
    pub replace: bool,
}

/// How many shells may be open at once.
///
/// Not a guess about how many a person wants — eight tabs is already more than a
/// tab strip reads well at — but a backstop. Every other spawn in this app is
/// one gesture, one process; the drawer is the first surface where "open a
/// terminal" is cheap enough to hold down by accident, and a shell is the most
/// expensive child the app has.
const MAX_SHELLS: usize = 8;

/// What the drawer needs to write its banner line.
///
/// The branch is deliberately absent: reading it means running `git`, and this
/// command is on the thread that paints the window. The drawer already has
/// `git_status`, which carries `(async)`, so it asks for the branch itself and
/// composes the line. Everything here is already in memory.
#[derive(Serialize)]
pub struct ShellStart {
    /// The account this shell's `gh` will act as, and why not when it cannot.
    pub auth: SessionAuth,
    /// The git identity the shell carries in its environment, as
    /// `Name <email>` — or `None` when the workspace injects none and the
    /// shell inherits whatever `~/.gitconfig` says.
    ///
    /// This exists because a person cannot otherwise *check* it: `GIT_AUTHOR_*`
    /// in the environment outranks the config, and `git config user.email`
    /// reports the config — so the honest answer is only available from the side
    /// that set it.
    pub identity: Option<String>,
    /// The program the shell actually is, for the tab's name.
    pub program: String,
}

/// The person's own shell, as an interactive terminal would start it.
///
/// `$SHELL` rather than a fixed program: this is the shell they configured, and
/// an app that silently gave them bash when they use fish would be lying about
/// what it opened. A login shell on macOS, plain elsewhere, which is what
/// Terminal.app and gnome-terminal respectively do — and on macOS it is load-
/// bearing rather than cosmetic, because an .app launched from the Dock
/// inherits launchd's minimal `PATH` and a non-login shell would keep it.
fn user_shell() -> (String, Vec<String>) {
    #[cfg(windows)]
    {
        let ps = "powershell.exe".to_string();
        (std::env::var("COMSPEC").unwrap_or(ps), Vec::new())
    }
    #[cfg(not(windows))]
    {
        let shell = std::env::var("SHELL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if std::path::Path::new("/bin/bash").exists() { "/bin/bash" } else { "/bin/sh" }
                    .to_string()
            });
        let args = if cfg!(target_os = "macos") { vec!["-l".to_string()] } else { Vec::new() };
        (shell, args)
    }
}

/// The last segment of a shell's path — `zsh`, not `/bin/zsh` — for a tab label.
fn shell_name(program: &str) -> String {
    program
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(program)
        .trim_end_matches(".exe")
        .to_string()
}

/// `Name <email>` out of a resolved session environment, when it carries both.
///
/// Reads the environment rather than the workspace configuration on purpose: the
/// environment is what the shell will actually be given, and if the two ever
/// disagree the banner must say what is true rather than what was intended.
fn git_identity(env: &[(String, String)]) -> Option<String> {
    let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    match (get("GIT_AUTHOR_NAME"), get("GIT_AUTHOR_EMAIL")) {
        (Some(n), Some(e)) => Some(format!("{n} <{e}>")),
        (Some(n), None) => Some(n.to_string()),
        (None, Some(e)) => Some(e.to_string()),
        (None, None) => None,
    }
}

impl Core {
    /// The environment an agent that needs no terminal is started in, whatever runs
    /// it: the workspace's account and the login shell's PATH, for the reasons
    /// [`Core::start_session`] gives. Blocks for up to some seconds.
    pub(crate) fn agent_env(&self, workspace_id: Option<&str>) -> Vec<(String, String)> {
        let ws = workspace_id.and_then(|id| self.store().workspaces().into_iter().find(|w| w.id == id));
        let mut env = self.session_auth(workspace_id, ws.and_then(|w| w.github).as_ref()).env;
        env.extend(which::login_path().map(|p| ("PATH".to_string(), p)));
        env
    }

    /// Start an agent session, or resume one, held by `holder`.
    ///
    /// Its output goes to `sink` in batches, in order, from the thread that drains
    /// the pty. How it went is reported through the event sink.
    pub fn start_session(
        &self,
        holder: &str,
        req: LaunchRequest,
        sink: impl Fn(Vec<u8>) + Send + Sync + 'static,
    ) -> Result<SessionAuth, String> {
        let LaunchRequest {
            session,
            cwd,
            workspace_id,
            initial_prompt,
            task_id,
            cols,
            rows,
            resume,
            scenario,
            replace,
        } = req;
        // A workspace that arrived over sync has no folder on this machine until
        // somebody says where it is (#316). Everything downstream — the pty's
        // working directory, worktrees, `gh` resolving a repository from where it
        // stands — assumes this names a directory that exists. Refused here with a
        // sentence, because the alternative is a shell in an unspecified directory
        // and a failure three layers further in.
        if cwd.trim().is_empty() {
            return Err(no_local_path(workspace_id.as_deref()));
        }
        let resolved = which_claude().ok_or_else(|| "claude-not-found".to_string())?;
        let program = resolved.program;
        let settings = build_settings_json(
            &self.reporter_path,
            self.listener_port,
            &session,
            &self.task_bin_path,
            workspace_id.as_deref(),
        );
        // Off the store lock and off any network: this stats one file and formats a
        // JSON string. #35's rule that memory stays off the session launch
        // path is about the *index* and the model, neither of which is touched here.
        let memory = memory_flags(crate::memory::server(workspace_id.as_deref()));
        // The conversation, not merely the fact that there is one to resume: after a
        // `/clear` the launch id names the conversation the person left, and
        // resuming it succeeds — see `resume_target` (#199).
        let resuming = resume.then(|| resume_target(&self.store(), &session));
        let args = build_claude_args(
            &settings, &initial_prompt, &session, resuming.as_deref(), &memory,
        );

        // The store lock is taken and released BEFORE the token is resolved:
        // `gh::token` blocks for up to five seconds, and holding the shared mutex
        // that long would stall every other store operation behind it.
        let ws = match workspace_id.as_deref() {
            Some(id) => {
                let store = self.store();
                store.workspaces().into_iter().find(|w| w.id == id)
            }
            None => None,
        };

        // Tracker environment, resolved from the workspace's configuration. Three
        // outcomes: a folder, a repository, or nothing at all.
        let (root, project, issue_repo) = match &ws {
            Some(ws) => match crate::core::tracker::tracker_kind(ws) {
                Some(crate::core::tracker::TrackerKind::Fs { root, creation }) => {
                    // A project-kind root may not exist yet on a freshly configured
                    // workspace — create it now so the CLI the session is about to
                    // get has somewhere to write. Best-effort, as before.
                    let _ = crate::core::tracker::ensure_root_if_ours(&root, &creation);
                    (Some(root), ws.name.clone(), None)
                }
                // The repository is resolved the same way `pr_list` resolves it, and
                // cached: a session launch must not spend a point rediscovering what
                // the board already asked. A failure here is not fatal — the session
                // starts without the tracker line rather than not at all.
                Some(crate::core::tracker::TrackerKind::GitHub { repo }) => (
                    None,
                    ws.name.clone(),
                    crate::core::tracker::issue_repo_for(self, &ws.id, repo.as_ref()).ok(),
                ),
                // The old sessions' own commands know nothing of Jira.
                Some(crate::core::tracker::TrackerKind::Jira(_)) | None => (None, ws.name.clone(), None),
            },
            None => (None, String::new(), None),
        };
        let mut env = session_env(
            root.as_deref(), &project, &self.task_bin_path, &session, task_id.as_deref(),
            issue_repo.as_deref(),
            // For a GitHub workspace a card id *is* the issue number, so no new
            // parameter is threaded through this already 10-argument command.
            issue_repo.as_ref().and(task_id.as_deref()),
        );

        // The GitHub account's environment goes on top of the tracker's: the two
        // key sets do not overlap, and the session gets both.
        let outcome =
            self.session_auth(workspace_id.as_deref(), ws.and_then(|w| w.github).as_ref());
        env.extend(outcome.env.clone());

        // Hand the session the login shell's PATH. Not only for a claude that is
        // really an `env node` script — which dies instantly under the app's
        // launchd-minimal environment — but for everything claude then spawns:
        // stdio MCP servers (`npx ...`, `#!/usr/bin/env node` shims), hooks, the
        // Bash tool. All of them resolve through PATH, and under launchd's
        // `/usr/bin:/bin:/usr/sbin:/sbin` none of them is found (#332).
        //
        // The resolution's own PATH wins where there is one, so a claude found
        // *through* the login shell keeps the exact environment it was validated
        // under. `login_path` covers every other route, which is all the routes
        // that captured nothing: a natively installed claude (a self-contained
        // binary, so it passes `--version` under launchd's PATH and never reaches
        // the login-shell stage) and `COWORK_CLAUDE_PATH`. That last one is a
        // deliberate change — the override names a binary, not an environment.
        if let Some(path_env) = resolved.path_env.or_else(which::login_path) {
            env.push(("PATH".to_string(), path_env));
        }

        // Read on the way past, not instead of: the terminal gets every byte, and
        // this is a copy taken from the same batch. It is here rather than in the
        // frontend because the PTY is the only place these bytes are still whole —
        // xterm has consumed them by the time anything in `src/` could look.
        //
        // Only on a `claude` session, and deliberately not on a shell or command
        // tile: "limit reached" from a build script is not this account's budget, and
        // a parser that refuses to guess is worth more than the coverage.
        let sess_watch = session.clone();
        let watch_events = self.events.clone();
        let on_output = move |bytes: Vec<u8>| {
            let now = chrono::Utc::now().timestamp_millis();
            if crate::usage::observed::note_output(&sess_watch, &bytes, now) {
                // Something the cache cannot know has just happened. The frontend
                // answers this by re-reading with `force`, which is why nothing here
                // needs a route to the core.
                watch_events.usage_changed();
            }
            sink(bytes);
        };

        let events = self.events.clone();
        let sess_exit = session.clone();
        let on_exit = move |exit: crate::pty::Exit| {
            // The record closes here rather than on the frontend's say-so: a
            // scheduled run's tile may have no window to report from, and the
            // process dying is the fact the journal is about.
            crate::run_journal::close(&sess_exit, run_status_of(&exit));
            report_exit(&*events, &sess_exit, &exit);
        };

        // Before the spawn, because `pty.spawn` starts the waiter thread that calls
        // `on_exit` before it returns: a process that dies on the spot — a rejected
        // `--resume`, a shim that refuses — would otherwise fire `on_exit` while the
        // record did not yet exist, and nothing would ever close it. A launch that
        // never happened is closed below instead of going unrecorded, which is the
        // more useful of the two silences: "the schedule fired and died instantly" is
        // exactly what somebody opens a history to find out.
        if let Some(launch) = &scenario {
            crate::run_journal::open(
                &session, launch, &cwd, workspace_id.as_deref(), initial_prompt.as_deref(),
            );
        }
        if let Err(e) = self.pty
            .spawn(&session, &program, &args, &cwd, cols, rows, &env, replace, on_output, on_exit)
        {
            let e = e.to_string();
            crate::run_journal::failed_to_start(&session, &e);
            return Err(e);
        }
        // After the spawn, so a session that failed to start leaves no owner behind
        // for a later id collision to inherit. Whoever started a session owns it
        // until they hand it on.
        self.session_owners.claim(&session, holder);
        Ok(outcome.auth)
    }

    /// Run one arbitrary command in a PTY tile.
    ///
    /// The command is typed by the person and shown to them in full before it runs
    /// — the `gh` install form is where this is used — so the app never executes
    /// anything privileged unseen. Claude Code's hooks are not injected here: this is
    /// an ordinary terminal rather than an agent session, and its state is read from
    /// the process exiting and nothing else.
    #[allow(clippy::too_many_arguments)]
    pub fn start_command_session(
        &self,
        holder: &str,
        session: String,
        cwd: String,
        command: String,
        cols: u16,
        rows: u16,
        sink: impl Fn(Vec<u8>) + Send + Sync + 'static,
    ) -> Result<(), String> {
        let (program, args) = if cfg!(windows) {
            ("cmd".to_string(), vec!["/C".to_string(), command])
        } else {
            ("sh".to_string(), vec!["-lc".to_string(), command])
        };

        let events = self.events.clone();
        let sess_exit = session.clone();
        let on_exit = move |exit: crate::pty::Exit| {
            report_exit(&*events, &sess_exit, &exit);
        };

        // Never a replacement: a command tile's id is minted for it and used once,
        // and this command offers no restart. An id that is somehow already live is
        // a double-launch, which is exactly what the refusal is for.
        self.pty
            .spawn(&session, &program, &args, &cwd, cols, rows, &[], false, sink, on_exit)
            .map_err(|e| e.to_string())?;
        self.session_owners.claim(&session, holder);
        Ok(())
    }

    /// Open an interactive shell on a pty.
    ///
    /// Synchronous and ordered like the other session commands, and it can afford to
    /// be: the account binding is already resolved (`prepare_workspace`), and
    /// nothing here shells out. The three guards are the ones an ordinary shell
    /// needs and `claude` never did — a person opens these, closes them, and opens
    /// them again, which is exactly the traffic that finds a race.
    #[allow(clippy::too_many_arguments)]
    pub fn start_shell_session(
        &self,
        holder: &str,
        session: String,
        cwd: String,
        workspace_id: Option<String>,
        cols: u16,
        rows: u16,
        sink: impl Fn(Vec<u8>) + Send + Sync + 'static,
    ) -> Result<ShellStart, String> {
        // Ids the manager no longer holds are closed tabs; they must not count
        // toward the cap, and pruning here means no bookkeeping anywhere else.
        {
            let mut shells = self.shells();
            shells.retain(|id| self.pty.is_live(id));
            if !shells.contains(&session) && shells.len() >= MAX_SHELLS {
                return Err(format!("terminal-limit:{MAX_SHELLS}"));
            }
        }

        let ws = match workspace_id.as_deref() {
            Some(id) => {
                let store = self.store();
                store.workspaces().into_iter().find(|w| w.id == id)
            }
            None => None,
        };
        let github = ws.and_then(|w| w.github);
        let outcome = self.session_auth(workspace_id.as_deref(), github.as_ref());
        let identity = git_identity(&outcome.env);

        let (program, args) = user_shell();

        let events = self.events.clone();
        let sess_exit = session.clone();
        let on_exit = move |exit: crate::pty::Exit| {
            report_exit(&*events, &sess_exit, &exit);
        };

        // Never a replacement. A person who presses the same key twice, or a restore
        // that raced a manual open, must not silently kill a shell that is running
        // something — refusing is the whole point of the guard.
        self.pty
            .spawn(&session, &program, &args, &cwd, cols, rows, &outcome.env, false, sink, on_exit)
            .map_err(|e| e.to_string())?;

        self.session_owners.claim(&session, holder);
        self.shells().insert(session);
        Ok(ShellStart { auth: outcome.auth, identity, program: shell_name(&program) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SessionEntry;

    #[test]
    fn session_env_carries_tracker_paths_when_configured() {
        let root = std::path::PathBuf::from("/home/u/vault/Tasks");
        let env = session_env(Some(&root), "cowork-deck", "/opt/cowork_task", "sess-9", None, None, None);
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("COWORK_TASKS_DIR"), Some("/home/u/vault/Tasks"));
        assert_eq!(get("COWORK_PROJECT"), Some("cowork-deck"));
        assert_eq!(get("COWORK_TASK_BIN"), Some("/opt/cowork_task"));
        assert_eq!(get("COWORK_SESSION"), Some("sess-9"));
    }

    #[test]
    fn session_env_omits_tracker_vars_when_not_configured() {
        // Otherwise the agent would see an empty path and start guessing.
        let env = session_env(None, "cowork-deck", "/opt/cowork_task", "sess-9", None, None, None);
        assert!(env.iter().all(|(n, _)| n != "COWORK_TASKS_DIR"));
        assert!(env.iter().all(|(n, _)| n != "COWORK_TASK_BIN"));
    }

    #[test]
    fn a_session_launched_from_a_card_carries_its_id() {
        let root = std::path::PathBuf::from("/home/u/vault/Tasks");
        let env = session_env(
            Some(&root), "cowork-deck", "/opt/cowork_task", "sess-9", Some("01K1CARD"), None, None,
        );
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("COWORK_TASK_ID"), Some("01K1CARD"));
    }

    #[test]
    fn a_session_launched_without_a_card_carries_no_card_id() {
        // The guard reads its absence as "nothing to demand" and allows.
        let root = std::path::PathBuf::from("/home/u/vault/Tasks");
        let env = session_env(Some(&root), "cowork-deck", "/opt/cowork_task", "sess-9", None, None, None);
        assert!(env.iter().all(|(n, _)| n != "COWORK_TASK_ID"));
    }

    fn value<'a>(env: &'a [(String, String)], key: &str) -> Option<&'a str> {
        env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// The leak test, written as an assertion about what is *missing*, because
    /// that is the failure mode. With no `COWORK_TASK_BIN` the agent has no path
    /// to the sidecar; with no `COWORK_TASKS_DIR` every subcommand fails loudly
    /// at `run()`'s env check for anyone who finds it anyway.
    #[test]
    fn a_github_session_is_told_nothing_about_files_or_the_sidecar() {
        let env = session_env(
            None, "cowork-deck", "/opt/cowork_task", "sess-1", None,
            Some("followLemmi/cowork-deck"), None,
        );
        for k in ["COWORK_TASKS_DIR", "COWORK_PROJECT", "COWORK_TASK_BIN"] {
            assert!(value(&env, k).is_none(), "{k} must not be set for a github workspace");
        }
        assert_eq!(value(&env, "COWORK_ISSUE_REPO"), Some("followLemmi/cowork-deck"));
        assert!(value(&env, "COWORK_ISSUE_NUMBER").is_none(), "no issue on a plain launch");
        // And no value anywhere names a folder of ours.
        assert!(
            !env.iter().any(|(_, v)| v.contains("cowork-deck-tasks") || v.contains("board.json")),
            "{env:?}",
        );
    }

    /// The analogue of `COWORK_TASK_ID`, set only on the launch-from-an-issue
    /// path — which is the same path, since for a GitHub workspace a card id *is*
    /// the issue number.
    #[test]
    fn an_issue_launch_names_the_issue() {
        let env = session_env(
            None, "cowork-deck", "/opt/cowork_task", "sess-1", Some("42"),
            Some("followLemmi/cowork-deck"), Some("42"),
        );
        assert_eq!(value(&env, "COWORK_ISSUE_NUMBER"), Some("42"));
        // Still pushed, for the reason its own comment gives: the hooks that key
        // off it need to know a card is linked. Inert here — `guard` dispatches
        // on COWORK_ISSUE_REPO before it ever reads this — and consistent, which
        // is what the assertion pins.
        assert_eq!(value(&env, "COWORK_TASK_ID"), Some("42"));
    }

    /// The file workspace's environment is unchanged, in both directions: this
    /// is the test that would fail if the new branch were reached by mistake.
    #[test]
    fn a_file_session_is_told_nothing_about_github() {
        let env = session_env(
            Some(std::path::Path::new("/home/u/vault/cowork-deck-tasks/deck")),
            "deck", "/opt/cowork_task", "sess-1", Some("01ABC"), None, None,
        );
        assert_eq!(value(&env, "COWORK_TASKS_DIR"), Some("/home/u/vault/cowork-deck-tasks/deck"));
        assert_eq!(value(&env, "COWORK_PROJECT"), Some("deck"));
        assert_eq!(value(&env, "COWORK_TASK_BIN"), Some("/opt/cowork_task"));
        for k in ["COWORK_ISSUE_REPO", "COWORK_ISSUE_NUMBER"] {
            assert!(value(&env, k).is_none(), "{k} must not be set for a file workspace");
        }
    }

    /// Neither set of arguments gets both. A contradictory environment is the
    /// state that should never occur, and this pins the half of that which
    /// `session_env` decides: given a root and no repository, or a repository and
    /// no root, the two variable groups do not leak into each other. Whether a
    /// real caller can ever pass both is not visible from here — the arguments
    /// are seven hand-written values, not a workspace.
    #[test]
    fn the_two_tracker_environments_are_never_both_present() {
        let file = session_env(
            Some(std::path::Path::new("/r")), "deck", "/b", "s", None, None, None,
        );
        let gh = session_env(None, "deck", "/b", "s", None, Some("o/n"), None);
        assert!(value(&file, "COWORK_ISSUE_REPO").is_none());
        assert!(value(&gh, "COWORK_TASKS_DIR").is_none());
    }

    #[test]
    fn builds_claude_args_first_launch_with_session_id_and_prompt() {
        let args = build_claude_args("{\"hooks\":{}}", &Some("collect email report".into()), "sess-1", None, &[]);
        assert_eq!(args, vec![
            "--settings".to_string(), "{\"hooks\":{}}".to_string(),
            "--session-id".to_string(), "sess-1".to_string(),
            "collect email report".to_string(),
        ]);
    }

    #[test]
    fn builds_claude_args_first_launch_without_prompt() {
        let args = build_claude_args("{}", &None, "sess-1", None, &[]);
        assert_eq!(args, vec![
            "--settings".to_string(), "{}".to_string(),
            "--session-id".to_string(), "sess-1".to_string(),
        ]);
    }

    /// The failure this ordering exists to prevent: memory added inside one
    /// branch means a session that survived a restart quietly loses it, and a
    /// restored tile is the long-running session most likely to want it.
    #[test]
    fn memory_reaches_both_launch_paths() {
        let memory = vec![
            "--mcp-config".to_string(),
            "{\"mcpServers\":{}}".to_string(),
            "--append-system-prompt".to_string(),
            "consult it".to_string(),
        ];
        for resume in [None, Some("sess-1")] {
            let args = build_claude_args("{}", &Some("p".into()), "sess-1", resume, &memory);
            assert!(args.iter().any(|a| a == "--mcp-config"), "resume={resume:?}: {args:?}");
            assert!(
                args.iter().any(|a| a == "--append-system-prompt"),
                "resume={resume:?}: {args:?}",
            );
        }
    }

    /// The hazard the placement exists to avoid, asserted rather than reasoned
    /// about. `--mcp-config` takes `<configs...>` and keeps consuming arguments
    /// until one starts with a dash — measured against the real CLI, which read
    /// `mcp` and `list` as two more config paths and failed. The initial prompt is
    /// positional, so a `--mcp-config` immediately in front of it would lose the
    /// prompt into the flag.
    #[test]
    fn no_positional_follows_the_mcp_config() {
        let memory = vec![
            "--mcp-config".to_string(),
            "{\"mcpServers\":{}}".to_string(),
            "--append-system-prompt".to_string(),
            "consult it".to_string(),
        ];
        for resume in [None, Some("sess-1")] {
            let args =
                build_claude_args("{}", &Some("a prompt".into()), "sess-1", resume, &memory);
            let at = args.iter().position(|a| a == "--mcp-config").expect("the flag");
            // One value, then something that stops the variadic.
            let after = args.get(at + 2).map(String::as_str);
            assert!(
                after.is_none_or(|a| a.starts_with('-')),
                "resume={resume:?}: {after:?} would be eaten by --mcp-config in {args:?}",
            );
        }
    }

    /// A build with no sidecar staged adds nothing, so the launch is exactly what
    /// it was before memory existed — no empty flag, no `--mcp-config {}`.
    #[test]
    fn no_memory_to_offer_adds_no_arguments() {
        let with = build_claude_args("{}", &None, "sess-1", None, &[]);
        assert_eq!(with, vec!["--settings", "{}", "--session-id", "sess-1"]);
    }

    /// `--settings` stays first. It carries the hooks, and the reporter's own
    /// tests read that position.
    #[test]
    fn the_settings_stay_where_they_were() {
        let args = build_claude_args("{\"hooks\":{}}", &None, "s", None, &["--x".to_string()]);
        assert_eq!(args[0], "--settings");
        assert_eq!(args[1], "{\"hooks\":{}}");
    }

    /// The prompt is the last argument on a first launch — it is positional, and
    /// a flag appended after it would be read as part of it.
    #[test]
    fn the_prompt_stays_last_with_memory_in_front_of_it() {
        let args = build_claude_args(
            "{}",
            &Some("collect the report".into()),
            "s",
            None,
            &["--mcp-config".to_string(), "{}".to_string()],
        );
        assert_eq!(args.last().unwrap(), "collect the report");
    }

    #[test]
    fn builds_claude_args_resume_uses_resume_flag_and_ignores_prompt() {
        let args = build_claude_args("{}", &Some("ignored".into()), "sess-1", Some("sess-1"), &[]);
        assert_eq!(args, vec![
            "--settings".to_string(), "{}".to_string(),
            "--resume".to_string(), "sess-1".to_string(),
        ]);
    }

    /// #199, at the one line that decides it. A cleared session's tile is still
    /// `sess-1` — its pty key, its `COWORK_SESSION`, the key its hooks are
    /// attributed by — but the conversation it is in is a different id, and that
    /// is what `--resume` must name. The old signature took a `bool` and could
    /// only ever resume `session_id`, which succeeds and brings back the
    /// conversation the person cleared away.
    #[test]
    fn a_cleared_session_resumes_the_conversation_it_is_in_not_its_launch_id() {
        let args = build_claude_args("{}", &None, "sess-1", Some("after-the-clear"), &[]);
        assert_eq!(args, vec![
            "--settings".to_string(), "{}".to_string(),
            "--resume".to_string(), "after-the-clear".to_string(),
        ]);
        assert!(!args.iter().any(|a| a == "sess-1"), "the launch id is not resumed: {args:?}");
        // And it is still not pinned: `--session-id` belongs to a first launch.
        assert!(!args.iter().any(|a| a == "--session-id"), "{args:?}");
    }

    fn store_in_a_temp_dir() -> std::sync::Mutex<Store> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "cowork-resume-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed),
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::sync::Mutex::new(Store::new(dir))
    }

    fn entry(session: &str, resume_id: Option<&str>) -> SessionEntry {
        SessionEntry {
            session_id: session.to_string(),
            cwd: "/tmp".to_string(),
            name: "session".to_string(),
            workspace_id: None,
            task_id: None,
            scheduled_skill_id: None,
            user_name: None,
            name_kind: None,
            skill_id: None,
            run_id: None,
            owner: None,
            cli_kind: None,
            resume_id: resume_id.map(str::to_string),
        }
    }

    /// A session that has never been cleared resumes itself, which is every
    /// session before #199 and the great majority after it.
    #[test]
    fn resume_target_falls_back_to_the_launch_id() {
        let store = store_in_a_temp_dir();
        assert_eq!(resume_target(&store.lock().unwrap(), "t-plain"), "t-plain");
        // Including one whose layout entry exists and says nothing.
        store.lock().unwrap().save_layout("main", &[entry("t-stored-none", None)]).unwrap();
        assert_eq!(resume_target(&store.lock().unwrap(), "t-stored-none"), "t-stored-none");
    }

    /// The auto-restore path: the app has been closed and reopened, so nothing
    /// is in memory and the layout entry is the only copy of the fact left.
    #[test]
    fn resume_target_reads_the_layout_when_nothing_is_in_memory() {
        let store = store_in_a_temp_dir();
        store
            .lock()
            .unwrap()
            .save_layout("main", &[entry("t-restored", Some("conversation-2"))])
            .unwrap();
        assert_eq!(resume_target(&store.lock().unwrap(), "t-restored"), "conversation-2");
    }

    /// A `/clear` followed by a ⟳ before the poll tick has persisted anything —
    /// what a hook reported during this app run outranks the file, which may be
    /// one conversation behind.
    #[test]
    fn resume_target_prefers_what_a_hook_reported_over_the_layout() {
        let store = store_in_a_temp_dir();
        store
            .lock()
            .unwrap()
            .save_layout("main", &[entry("t-live", Some("conversation-2"))])
            .unwrap();
        crate::resume_ids::record("t-live", "conversation-3");
        assert_eq!(resume_target(&store.lock().unwrap(), "t-live"), "conversation-3");
        crate::resume_ids::forget("t-live");
    }

    /// A blank field is the launch id, not a `--resume ""`. Nothing this app
    /// writes produces one, and a hand-edited or half-written `sessions.json`
    /// should cost a tile its `/clear` rather than its launch.
    #[test]
    fn resume_target_ignores_a_blank_stored_id() {
        let store = store_in_a_temp_dir();
        store
            .lock()
            .unwrap()
            .save_layout("main", &[entry("t-blank", Some("   "))])
            .unwrap();
        assert_eq!(resume_target(&store.lock().unwrap(), "t-blank"), "t-blank");
    }

    /// A tab is labelled with the shell, not with the path to it.
    #[test]
    fn a_shell_is_named_by_what_it_is_called() {
        assert_eq!(shell_name("/bin/zsh"), "zsh");
        assert_eq!(shell_name("/opt/homebrew/bin/fish"), "fish");
        assert_eq!(shell_name("bash"), "bash");
        assert_eq!(shell_name(r"C:\Windows\System32\cmd.exe"), "cmd");
        // Nothing useful to shorten: better the whole string than an empty tab.
        assert_eq!(shell_name("/"), "/");
    }

    /// The banner's whole reason for existing: `GIT_AUTHOR_*` in the environment
    /// outranks `.git/config`, so `git config user.email` reports the value that
    /// does **not** win. The only side that can answer honestly is the one that
    /// set the variable, which is why this reads the environment rather than the
    /// workspace's configuration.
    #[test]
    fn the_banner_names_the_identity_the_shell_will_actually_commit_as() {
        let env = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
        };
        assert_eq!(
            git_identity(&env(&[
                ("GIT_AUTHOR_NAME", "Evgeny"),
                ("GIT_AUTHOR_EMAIL", "e@example.com"),
            ])),
            Some("Evgeny <e@example.com>".to_string()),
        );
        // Half a binding is still worth naming.
        assert_eq!(git_identity(&env(&[("GIT_AUTHOR_NAME", "Evgeny")])), Some("Evgeny".into()));
        assert_eq!(git_identity(&env(&[("GIT_AUTHOR_EMAIL", "e@x")])), Some("e@x".into()));
        // Nothing injected: the shell inherits `~/.gitconfig`, and claiming an
        // identity the app did not set would be the same lie in reverse.
        assert_eq!(git_identity(&env(&[("GH_TOKEN", "gho_x")])), None);
    }

    /// A shell the person did not configure is still a shell, and a dead tab
    /// would be worse than the wrong prompt.
    #[test]
    fn there_is_always_a_shell_to_open() {
        let (program, _args) = user_shell();
        assert!(!program.trim().is_empty());
    }

    /// The marker is what the frontend matches on, the way `unavailableFrom`
    /// matches the `gh` states — so it is bare and stays at the front, and the
    /// prose after it can be reworded without breaking the match.
    #[test]
    fn the_sentence_carries_a_marker_and_says_what_to_do() {
        let m = no_local_path(Some("ws-1"));
        assert!(m.starts_with("no-local-path:"), "{m}");
        assert!(m.to_lowercase().contains("point it at one"), "{m}");
    }
}
