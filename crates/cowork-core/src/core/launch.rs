//! Starting a process on a pty: one command, or a plain shell.

use super::auth::SessionAuth;
use super::sessions::report_exit;
use super::Core;
use crate::which;
use serde::Serialize;

/// Successful discoveries only — a miss stays retryable so installing claude
/// and pressing "try again" works without restarting the app. The expensive
/// probes run at most once per process; everything after reads the cache.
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
    /// it: the workspace's account and the login shell's PATH. Blocks for up to some seconds.
    pub(crate) fn agent_env(&self, workspace_id: Option<&str>) -> Vec<(String, String)> {
        let ws = workspace_id.and_then(|id| self.store().workspaces().into_iter().find(|w| w.id == id));
        let mut env = self.session_auth(ws.and_then(|w| w.github).as_ref()).env;
        env.extend(which::login_path().map(|p| ("PATH".to_string(), p)));
        env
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
            .spawn(&session, &program, &args, &cwd, cols, rows, &[], sink, on_exit)
            .map_err(|e| e.to_string())?;
        self.session_owners.claim(&session, holder);
        Ok(())
    }

    /// Open an interactive shell on a pty.
    ///
    /// Synchronous and ordered like the other session commands, and it can afford to
    /// be: nothing here shells out. The three guards are the ones an ordinary shell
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
        let outcome = self.session_auth(github.as_ref());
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
            .spawn(&session, &program, &args, &cwd, cols, rows, &outcome.env, sink, on_exit)
            .map_err(|e| e.to_string())?;

        self.session_owners.claim(&session, holder);
        self.shells().insert(session);
        Ok(ShellStart { auth: outcome.auth, identity, program: shell_name(&program) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
