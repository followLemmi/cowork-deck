//! Clone, pull, commit and push, under the account the person picked, with the
//! token never touching the disk.
//!
//! ADR-0002 settles that the app process is the one holding credentials, so
//! these run here rather than in a sidecar.
//!
//! # Where the token goes, and where it must not
//!
//! The obvious way to authenticate a push is to put the token in the remote
//! URL: `https://x-access-token:TOKEN@github.com/…`. It works, and it writes a
//! live credential in clear text into `.git/config` — inside the very directory
//! this epic exists to copy between machines. The allowlist does not save us:
//! `.git/` is never tracked, but the file is still sitting on that disk.
//!
//! So the token is passed in the environment and read by a credential helper
//! that git runs for the length of one command. Nothing is written, and nothing
//! outlives the process.
//!
//! The helper is preceded by an *empty* `credential.helper=`, which is not
//! decoration: it clears whatever the machine has configured globally. Without
//! it, `osxkeychain` — or any other helper — answers first, and the push
//! authenticates as whichever account that keychain happens to hold. That would
//! invert the invariant the whole per-workspace binding rests on (`gh.rs`: the
//! app never changes, and never leans on, global `gh` state).

use std::path::Path;
use std::time::Duration;

/// The environment variable the credential helper reads. Named so that seeing it
/// in a process listing says what it is.
const TOKEN_ENV: &str = "COWORK_SYNC_TOKEN";

/// Long enough for a first clone of a corpus over a slow link, short enough that
/// a wedged process is not permanent. Sync never blocks the window opening
/// (#317), so this is a background wait, not a person's.
pub const NETWORK_DEADLINE: Duration = Duration::from_secs(600);
/// Local plumbing: staging, committing, asking whether anything changed.
pub const LOCAL_DEADLINE: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub enum GitError {
    /// No usable `git`.
    NotFound,
    /// The deadline passed and the child was killed.
    Timeout { step: &'static str },
    /// git ran and said no.
    Failed { step: &'static str, message: String },
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GitError::NotFound => write!(f, "git was not found"),
            GitError::Timeout { step } => write!(f, "git {step} did not finish in time"),
            GitError::Failed { step, message } => write!(f, "git {step} failed: {message}"),
        }
    }
}

/// What decides which account a call speaks as. `None` is a local-only
/// operation, and also the offline path: nothing here needs a token to commit.
#[derive(Default, Clone)]
pub struct Auth {
    pub token: Option<String>,
}

/// The `-c` pair that installs the helper, and the one that disables everything
/// the machine had configured before it.
///
/// The `$` is deliberately not expanded here: the helper is a shell snippet git
/// runs later, and it reads the variable then. Building the string with the
/// token in it would put the credential in argv, where every process listing on
/// the machine can read it.
fn credential_args() -> [String; 4] {
    [
        "-c".to_string(),
        "credential.helper=".to_string(),
        "-c".to_string(),
        format!(
            "credential.helper=!f() {{ echo username=x-access-token; echo \"password=${TOKEN_ENV}\"; }}; f"
        ),
    ]
}

/// Whether `git` can be spawned at all, asked once.
///
/// Without this a missing git is indistinguishable from a hung one:
/// `output_with_deadline` collapses a spawn failure into the same `None` a
/// deadline produces, and "you appear to be offline" is the wrong thing to tell
/// someone who needs to install git.
fn git_present() -> bool {
    static PRESENT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PRESENT.get_or_init(|| {
        std::process::Command::new("git")
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
}

fn run(
    repo: &Path,
    step: &'static str,
    args: &[&str],
    auth: &Auth,
    deadline: Duration,
) -> Result<String, GitError> {
    if !git_present() {
        return Err(GitError::NotFound);
    }
    let mut cmd = std::process::Command::new("git");
    cmd.arg("-C").arg(repo);
    if auth.token.is_some() {
        cmd.args(credential_args());
    }
    cmd.args(args);

    if let Some(t) = &auth.token {
        cmd.env(TOKEN_ENV, t);
    }
    // git must never stop and ask. Without this a missing credential becomes a
    // prompt on a stdin nobody is attached to, and the deadline is the only
    // thing that ends it.
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    // Progress goes to stderr only when stderr is a terminal, and here it is a
    // pipe — which matters, because `output_with_deadline` reads both pipes only
    // after the child exits. A chatty clone could otherwise fill the buffer,
    // stall itself, and be reaped as if it had hung.
    cmd.env("GIT_PROGRESS_DELAY", "31536000");

    let out = crate::which::output_with_deadline(cmd, deadline)
        .ok_or(GitError::Timeout { step })?;
    if !out.status.success() {
        return Err(GitError::Failed {
            step,
            message: crate::gh::redact(String::from_utf8_lossy(&out.stderr).trim()),
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// A command that is not yet inside a repository: `clone`, and `init` on a
/// directory that has content but no `.git` yet.
fn run_outside(
    cwd: &Path,
    step: &'static str,
    args: &[&str],
    auth: &Auth,
    deadline: Duration,
) -> Result<String, GitError> {
    if !git_present() {
        return Err(GitError::NotFound);
    }
    let mut cmd = std::process::Command::new("git");
    cmd.current_dir(cwd);
    if auth.token.is_some() {
        cmd.args(credential_args());
    }
    cmd.args(args);
    if let Some(t) = &auth.token {
        cmd.env(TOKEN_ENV, t);
    }
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env("GIT_PROGRESS_DELAY", "31536000");

    let out = crate::which::output_with_deadline(cmd, deadline)
        .ok_or(GitError::Timeout { step })?;
    if !out.status.success() {
        return Err(GitError::Failed {
            step,
            message: crate::gh::redact(String::from_utf8_lossy(&out.stderr).trim()),
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Clone into `dest`, which must not exist yet.
///
/// Used by the tests here, and by "clone it" when a pulled workspace has no
/// folder on this machine — the offer #316's surface makes.
#[allow(dead_code)]
pub fn clone(url: &str, dest: &Path, auth: &Auth) -> Result<(), GitError> {
    let parent = dest.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| GitError::Failed {
        step: "clone",
        message: e.to_string(),
    })?;
    run_outside(
        parent,
        "clone",
        &["clone", "--quiet", url, &dest.to_string_lossy()],
        auth,
        NETWORK_DEADLINE,
    )?;
    Ok(())
}

/// The remote this repository points at, if any.
///
/// `origin` first, `upstream` next, and then the sole remote when there is
/// exactly one — because "the remote is called `origin`" is a convention, not a
/// rule, and a clone that calls it `github` is still the same project on every
/// machine that has it. A workspace whose remote had an unconventional name used
/// to resolve to "this folder has no remote", which is the one answer that
/// cannot be told apart from a folder that really has none.
///
/// Two or more unconventionally named remotes resolve to nothing. Picking one
/// would be guessing which of several is the project's identity, and a wrong
/// guess makes two machines disagree — worse than admitting there is no answer.
pub fn remote_url(repo: &Path) -> Option<String> {
    for name in ["origin", "upstream"] {
        if let Some(url) = get_url(repo, name) {
            return Some(url);
        }
    }
    let mut names = remotes(repo);
    match names.len() {
        1 => get_url(repo, &names.pop()?),
        _ => None,
    }
}

/// One remote's fetch URL, or nothing when there is no remote by that name.
fn get_url(repo: &Path, name: &str) -> Option<String> {
    // `run` already trims what git printed.
    run(repo, "remote", &["remote", "get-url", name], &Auth::default(), LOCAL_DEADLINE)
        .ok()
        .filter(|s| !s.is_empty())
}

/// Every remote this repository has, by name.
fn remotes(repo: &Path) -> Vec<String> {
    run(repo, "remote", &["remote"], &Auth::default(), LOCAL_DEADLINE)
        .map(|out| out.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect())
        .unwrap_or_default()
}

/// Two spellings of one repository, `git@host:o/r.git` and `https://host/o/r`, have to
/// compare equal, or one project on two machines looks like two.
pub fn normalise_repo(url: &str) -> String {
    let s = url.trim().trim_end_matches('/').trim_end_matches(".git");
    let s = s.strip_prefix("git@").map(|r| r.replacen(':', "/", 1)).unwrap_or_else(|| s.to_string());
    ["https://", "http://", "ssh://git@"].iter().find_map(|p| s.strip_prefix(p)).unwrap_or(&s).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    /// A bare repository on disk, served over `file://`.
    ///
    /// Real git, real refs, real rebases — everything except a network and a
    /// credential. The parts a `file://` remote cannot exercise are the two the
    /// module is most careful about, so they are asserted directly instead: that
    /// no token reaches `.git/config`, and that no code path passes `--force`.
    struct Fixture {
        root: PathBuf,
        origin: PathBuf,
    }

    impl Fixture {
        fn new(tag: &str) -> Fixture {
            let root = std::env::temp_dir().join(format!("cd-git-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            let origin = root.join("origin.git");
            let out = std::process::Command::new("git")
                .args(["init", "--bare", "--quiet", "-b", "main"])
                .arg(&origin)
                .output()
                .expect("git init --bare");
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            Fixture { root, origin }
        }

        fn url(&self) -> String {
            format!("file://{}", self.origin.display())
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn add_remote(dir: &Path, name: &str, url: &str) {
        run(dir, "remote", &["remote", "add", name, url], &Auth::default(), LOCAL_DEADLINE)
            .expect("git remote add");
    }

    /// The failure this module is built around: a credential in a file that
    /// lives inside the repository.
    #[test]
    fn the_token_never_reaches_the_repository_on_disk() {
        let f = Fixture::new("notoken");
        let auth = Auth { token: Some("ghp_notarealtoken_abcdef123456".into()) };
        let a = f.root.join("a");
        clone(&f.url(), &a, &auth).unwrap();

        let config = fs::read_to_string(a.join(".git/config")).unwrap();
        assert!(!config.contains("ghp_"), ".git/config holds a credential: {config}");
        assert!(!config.contains("x-access-token"), "{config}");

        // Nor anywhere else under .git — a helper that cached it would be just
        // as bad as a remote URL that embedded it.
        let mut found = Vec::new();
        fn walk(d: &Path, needle: &str, found: &mut Vec<String>) {
            let Ok(entries) = fs::read_dir(d) else { return };
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, needle, found);
                } else if let Ok(s) = fs::read_to_string(&p) {
                    if s.contains(needle) {
                        found.push(p.display().to_string());
                    }
                }
            }
        }
        walk(&a.join(".git"), "ghp_notarealtoken", &mut found);
        assert!(found.is_empty(), "the token is on disk in: {found:?}");
    }

    /// A clone whose remote is not called `origin` is still the same project on
    /// every machine that has it — which is the whole of what sync compares
    /// (#348, #359).
    #[test]
    fn a_remote_by_any_other_name_is_still_this_project() {
        let f = Fixture::new("othername");
        let dir = f.root.join("named-github");
        fs::create_dir_all(&dir).unwrap();
        run_outside(&dir, "init", &["init", "--quiet"], &Auth::default(), LOCAL_DEADLINE).unwrap();
        add_remote(&dir, "github", "git@github.com:o/r.git");

        assert_eq!(
            remote_url(&dir).as_deref(),
            Some("git@github.com:o/r.git"),
            "the sole remote is the answer, whatever it is called"
        );
    }

    /// Convention still wins where it is present: a fork has both, and `origin`
    /// is the one the other machine will also have.
    #[test]
    fn origin_wins_over_every_other_remote_and_upstream_over_the_rest() {
        let f = Fixture::new("precedence");

        let both = f.root.join("both");
        fs::create_dir_all(&both).unwrap();
        run_outside(&both, "init", &["init", "--quiet"], &Auth::default(), LOCAL_DEADLINE).unwrap();
        add_remote(&both, "github", "git@github.com:o/mirror.git");
        add_remote(&both, "upstream", "git@github.com:o/upstream.git");
        add_remote(&both, "origin", "git@github.com:o/fork.git");
        assert_eq!(remote_url(&both).as_deref(), Some("git@github.com:o/fork.git"));

        let no_origin = f.root.join("no-origin");
        fs::create_dir_all(&no_origin).unwrap();
        run_outside(&no_origin, "init", &["init", "--quiet"], &Auth::default(), LOCAL_DEADLINE)
            .unwrap();
        add_remote(&no_origin, "github", "git@github.com:o/mirror.git");
        add_remote(&no_origin, "upstream", "git@github.com:o/upstream.git");
        assert_eq!(
            remote_url(&no_origin).as_deref(),
            Some("git@github.com:o/upstream.git"),
            "second convention before guesswork"
        );
    }

    /// Guessing which of several remotes is the project's identity is how two
    /// machines come to disagree about it, and disagreeing is worse than not
    /// knowing.
    #[test]
    fn two_unconventional_remotes_are_no_answer_at_all() {
        let f = Fixture::new("ambiguous");
        let dir = f.root.join("two");
        fs::create_dir_all(&dir).unwrap();
        run_outside(&dir, "init", &["init", "--quiet"], &Auth::default(), LOCAL_DEADLINE).unwrap();
        add_remote(&dir, "github", "git@github.com:o/r.git");
        add_remote(&dir, "gitlab", "git@gitlab.com:o/r.git");
        assert!(remote_url(&dir).is_none());
    }

    #[test]
    fn a_missing_remote_is_none_rather_than_an_error() {
        let f = Fixture::new("noremote");
        let dir = f.root.join("bare");
        fs::create_dir_all(&dir).unwrap();
        run_outside(&dir, "init", &["init", "--quiet"], &Auth::default(), LOCAL_DEADLINE).unwrap();
        assert!(remote_url(&dir).is_none());
    }
}
