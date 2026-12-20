//! Which account a session acts as, and the environment that makes it so.

use super::launch::which_claude;
use super::Core;
use crate::gh;
use crate::model::WorkspaceGithub;
use crate::which;
use serde::Serialize;
use std::path::PathBuf;

/// What the front end learns about a started session's account. There is no token
/// here and there cannot be — the login, and where something went wrong, the
/// reason.
#[derive(Debug, Clone, Serialize)]
pub struct SessionAuth {
    pub account: Option<String>,
    pub degraded: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AuthOutcome {
    pub env: Vec<(String, String)>,
    pub auth: SessionAuth,
}

/// Resolve a workspace's binding into a session's environment. A failed resolve
/// does NOT block the launch: the session starts degraded (see `gh::session_env`)
/// and the reason travels to the front end for the badge on the tile.
///
/// Takes the config already extracted rather than `State`, deliberately:
/// `gh::token` blocks for up to its timeout, and the store's mutex must not be
/// held for that long.
pub fn resolve_session_auth(
    cfg: Option<&WorkspaceGithub>,
    noauth_dir: &str,
    timeout: std::time::Duration,
) -> AuthOutcome {
    let cfg = match cfg {
        Some(c) => c,
        None => {
            return AuthOutcome {
                env: Vec::new(),
                auth: SessionAuth { account: None, degraded: None },
            }
        }
    };
    match gh::token(&cfg.host, &cfg.login, timeout) {
        Ok(t) => AuthOutcome {
            env: gh::session_env(cfg, Some(&t), noauth_dir),
            auth: SessionAuth { account: Some(cfg.login.clone()), degraded: None },
        },
        Err(reason) => AuthOutcome {
            env: gh::session_env(cfg, None, noauth_dir),
            auth: SessionAuth { account: Some(cfg.login.clone()), degraded: Some(reason) },
        },
    }
}

/// `r-x` for the owner and nothing for anyone else: `gh` must be able to look
/// and find nothing, and must not be able to write.
#[cfg(unix)]
fn harden_noauth_dir(dir: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o500));
}

/// Windows has no equivalent one-liner — denying writes means an ACL edit
/// through the API. The degraded session there keeps the older, weaker promise:
/// `GIT_TERMINAL_PROMPT=0` still stops git soliciting a credential, and a
/// `gh auth login` still has to be typed deliberately.
#[cfg(not(unix))]
fn harden_noauth_dir(_dir: &std::path::Path) {}

impl Core {
    /// The empty directory a degraded session's `gh` is pointed at, so that it says
    /// "you are not logged in" instead of quietly working as whichever account
    /// happens to be globally active.
    ///
    /// **Read-only, and that is the feature.** "You are not logged in" is precisely
    /// the message that makes a person run `gh auth login`, and with `GH_CONFIG_DIR`
    /// pointing here that login would write a real `hosts.yml` into a directory
    /// every degraded session of every workspace shares — from then on, all of them
    /// silently authenticate as that account. That inverts the invariant the whole
    /// per-workspace binding rests on (see the head of `gh.rs`: the app never
    /// changes global `gh` state). Unwritable, the login fails loudly and nothing
    /// becomes app-wide by accident.
    ///
    /// The permission is re-applied on every call rather than only at creation: an
    /// installation that already has the directory from an older build gets it
    /// fixed, and a failed login cannot leave it writable behind itself.
    pub(crate) fn noauth_dir(&self) -> PathBuf {
        let dir = self.store().dir.join("gh-noauth");
        let _ = std::fs::create_dir_all(&dir);
        harden_noauth_dir(&dir);
        dir
    }

    /// The workspace's identity environment, taken from the cache that
    /// `prepare_workspace` fills off the main thread.
    ///
    /// A miss still resolves here, synchronously, because a session that starts
    /// with the wrong identity is worse than a session that starts slowly — the
    /// cache is a de-risking, not a contract. What it costs when it misses is what
    /// this used to cost every time: up to five seconds on the thread that paints
    /// the window.
    ///
    /// Successful resolutions only. A degraded outcome — a locked keyring, a `gh`
    /// that timed out — stays out of the cache, so unlocking the keyring does not
    /// require restarting the app. Same rule as `which_gh`'s discovery cache, for
    /// the same reason.
    pub(super) fn session_auth(
        &self,
        workspace_id: Option<&str>,
        github: Option<&WorkspaceGithub>,
    ) -> AuthOutcome {
        if let Some(id) = workspace_id {
            let hit = self.session_envs().get(id).cloned();
            if let Some(outcome) = hit {
                return outcome;
            }
        }
        let dir = self.noauth_dir();
        let outcome =
            resolve_session_auth(github, &dir.to_string_lossy(), std::time::Duration::from_secs(5));
        if let (Some(id), None) = (workspace_id, outcome.auth.degraded.as_ref()) {
            self.session_envs().insert(id.to_string(), outcome.clone());
        }
        outcome
    }

    /// Resolve everything a session launch would otherwise block on, off the thread
    /// that paints the window, and remember it.
    ///
    /// Called when a workspace becomes the active one and before each launch, so
    /// that `start_session` — which stays synchronous because ordering with
    /// `write_session` is the feature — finds its environment already resolved
    /// instead of shelling out to `gh` and to the login shell while the window is
    /// frozen. Everything that can block is warmed here: the account binding,
    /// `claude`'s own discovery, which probes install directories and may run the
    /// login shell, and the login shell's PATH, which the session needs whatever
    /// that discovery found.
    ///
    /// Returns what the binding resolved to, so a caller that wants to show the
    /// account badge before the session exists can.
    pub fn prepare_workspace(&self, workspace_id: &str) -> SessionAuth {
        // Warms `CLAUDE_CACHE`; the result is read again, from the cache, by the
        // launch itself.
        let _ = which_claude();
        // And the session's PATH, which the launch now asks for on every route
        // rather than only after a login-shell discovery — so without this the
        // first launch pays up to five seconds for a login shell on a path
        // somebody is watching.
        let _ = which::login_path();
        let github = {
            let store = self.store();
            store.workspaces().into_iter().find(|w| w.id == workspace_id).and_then(|w| w.github)
        };
        self.session_auth(Some(workspace_id), github.as_ref()).auth
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_binding_means_no_env_and_no_badge() {
        let outcome = resolve_session_auth(None, "/tmp/noauth", std::time::Duration::from_secs(5));
        assert!(outcome.env.is_empty());
        assert_eq!(outcome.auth.account, None);
        assert_eq!(outcome.auth.degraded, None);
    }

    #[test]
    fn binding_to_an_unknown_account_degrades_but_keeps_identity() {
        let cfg = WorkspaceGithub {
            host: "github.com".into(),
            login: "definitely-not-a-real-account-xyz".into(),
            git_name: Some("Evgeny".into()),
            git_email: None,
            ssh_key: None,
        };
        let outcome =
            resolve_session_auth(Some(&cfg), "/tmp/noauth", std::time::Duration::from_secs(5));
        assert_eq!(outcome.auth.account.as_deref(), Some("definitely-not-a-real-account-xyz"));
        assert!(outcome.auth.degraded.is_some(), "a degraded launch must carry its reason");
        let keys: Vec<&str> = outcome.env.iter().map(|(k, _)| k.as_str()).collect();
        assert!(keys.contains(&"GH_CONFIG_DIR"), "a degraded launch must point gh at an empty config");
        assert!(keys.contains(&"GIT_AUTHOR_NAME"), "the identity is known without a token");
        assert!(!keys.contains(&"GH_TOKEN"), "GH_TOKEN must not be set when there is no token");
    }

    /// "You are not logged in" is exactly the message that makes a person run
    /// `gh auth login`, and this is the directory that login would write into —
    /// one directory shared by every degraded session of every workspace. A
    /// writable one turns the app's own honest degradation into app-wide global
    /// state, which is the inverse of the invariant the whole per-workspace
    /// binding rests on.
    #[cfg(unix)]
    #[test]
    fn a_login_cannot_write_into_the_shared_no_auth_directory() {
        use std::os::unix::fs::PermissionsExt;
        // Permission bits do not apply to root, so there is nothing to assert
        // in a container that runs as it.
        if unsafe { libc::geteuid() } == 0 {
            eprintln!("skipped: running as root, where the mode bits do not bind");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("gh-noauth");
        std::fs::create_dir_all(&dir).unwrap();
        harden_noauth_dir(&dir);

        assert_eq!(
            std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o500,
            "the no-auth directory must be readable and not writable",
        );
        assert!(
            std::fs::write(dir.join("hosts.yml"), "github.com:\n").is_err(),
            "a `gh auth login` could write credentials into the shared directory",
        );
        // Handed back so the temporary directory can be cleaned up.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
}
