//! One running app per config directory, and how the second launch says so.
//!
//! Nothing used to stop a second process. Five of them were found alive on one
//! machine, three two days old (#361), and every one of them was running the
//! five-minute sync cycle — `publish`, then `job::sync_once`, which stages,
//! commits, rebases and pushes **the config directory itself** (ADR-0006). Two
//! cycles that overlap contend on `.git/index.lock`, and a rebase one process
//! starts is a rebase the other finds in progress. The fault reached the person
//! as an amber indicator with a git error nobody could place.
//!
//! # The config directory is the thing being claimed, not the machine
//!
//! What is contended is one directory: the git repository, the memory corpus and
//! the store are all inside it, and two processes sharing it is the whole defect.
//! Two processes that do *not* share it are contending over nothing and are
//! nobody's business to prevent — so the claim is a lock **in that directory**
//! rather than a machine-wide name.
//!
//! That is also why `tauri-plugin-single-instance` is not what does this. It
//! keys on the bundle identifier — a DBus name on Linux, a socket on macOS — so
//! its answer to "is this app already running?" is the same for every config
//! directory on the host, and for every user account sharing one. Right question,
//! wrong key.
//!
//! # A lock, and nothing written in it
//!
//! `instance.lock` is held open for the life of the process and carries an
//! exclusive OS lock. It is empty: what it holds is the lock, not bytes. The
//! lock is owned by the open file itself, so it is released when the process
//! exits **however it exits** — a stale claim after a crash or a `kill -9` is
//! not a case that can arise, which is exactly what a pid file could not
//! promise.

use std::fs::File;
use std::path::Path;
use std::sync::OnceLock;

/// The file whose lock is the claim.
const LOCK: &str = "instance.lock";

/// What a claim came to.
pub enum Claim {
    /// This process holds the directory, for as long as it holds the file.
    Held(File),
    /// Another process holds it.
    Taken,
}

/// The lock, parked for the life of the process. Dropping the `File` would
/// release the claim while the app is still running, so it is never dropped.
static HELD: OnceLock<File> = OnceLock::new();

/// Take the lock on `dir`, or report that somebody else has it.
///
/// An `Err` is neither of those: it means the question could not be asked —
/// a directory that cannot be written, a filesystem with no lock to take. See
/// [`hold`] for what is done about that, and why.
pub fn claim(dir: &Path) -> std::io::Result<Claim> {
    lock(&dir.join(LOCK))
}

/// `flock`, and deliberately not `fcntl`: an `fcntl` lock is owned by the
/// *process*, so it would be released by any close of any descriptor on the
/// file and would not conflict with a second lock taken by the same process —
/// which would make the tests below pass while the guard did nothing.
#[cfg(unix)]
fn lock(path: &Path) -> std::io::Result<Claim> {
    use std::os::unix::io::AsRawFd;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    // Safety: `file` owns the descriptor and outlives the call.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(Claim::Held(file));
    }
    let err = std::io::Error::last_os_error();
    match err.raw_os_error() {
        Some(libc::EWOULDBLOCK) => Ok(Claim::Taken),
        _ => Err(err),
    }
}

/// Windows has no `flock`. Its form of exclusivity is an open with no sharing:
/// while this handle is alive nobody else can open the file at all, and what a
/// second attempt gets back is a sharing violation.
#[cfg(windows)]
fn lock(path: &Path) -> std::io::Result<Claim> {
    use std::os::windows::fs::OpenOptionsExt;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    const ERROR_LOCK_VIOLATION: i32 = 33;
    match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(path)
    {
        Ok(file) => Ok(Claim::Held(file)),
        Err(e)
            if matches!(
                e.raw_os_error(),
                Some(ERROR_SHARING_VIOLATION) | Some(ERROR_LOCK_VIOLATION)
            ) =>
        {
            Ok(Claim::Taken)
        }
        Err(e) => Err(e),
    }
}

/// What asking for the directory came to, for a process about to start on it.
pub enum Held {
    /// This process has it, until it exits.
    Ours,
    /// Another process has it.
    Theirs,
}

/// Claim `dir` for the life of this process.
///
/// An `Err` means the claim could not be made at all — an unwritable config
/// directory, a filesystem that has no lock to give. The app should **start
/// anyway**: an app that refuses to launch because of its own guard is a worse
/// defect than the one the guard prevents, and the failure it would replace is a
/// git error on a five-minute schedule rather than lost work.
pub fn hold(dir: &Path) -> std::io::Result<Held> {
    let _ = std::fs::create_dir_all(dir);
    match claim(dir)? {
        Claim::Held(file) => {
            let _ = HELD.set(file);
            Ok(Held::Ours)
        }
        Claim::Taken => Ok(Held::Theirs),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(c: &Claim) -> bool {
        matches!(c, Claim::Held(_))
    }

    /// The whole point, and the reason the lock is `flock` rather than `fcntl`:
    /// a second claim is refused even when it is made by the same process.
    #[test]
    fn a_second_claim_on_one_directory_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let first = claim(dir.path()).unwrap();
        assert!(held(&first));
        assert!(!held(&claim(dir.path()).unwrap()));
    }

    /// Two config directories are two apps contending over nothing. This is the
    /// case a machine-wide guard gets wrong.
    #[test]
    fn a_claim_on_another_directory_is_granted() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let _first = claim(a.path()).unwrap();
        assert!(held(&claim(b.path()).unwrap()));
    }

    /// What a crash leaves behind. Dropping the file is the only thing that
    /// releases the claim, and the OS does it on exit however the exit happened.
    #[test]
    fn the_claim_is_released_when_the_holder_lets_go() {
        let dir = tempfile::tempdir().unwrap();
        let first = claim(dir.path()).unwrap();
        assert!(held(&first));
        drop(first);
        assert!(held(&claim(dir.path()).unwrap()));
    }

    /// A second launch is told that somebody has the directory, and that is
    /// not an error: the caller starts on an `Err` and must not start on this.
    #[test]
    fn holding_a_taken_directory_is_refused_and_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let _first = claim(dir.path()).unwrap();
        assert!(matches!(hold(dir.path()), Ok(Held::Theirs)));
    }
}
