//! Reading a checkout, and showing one of its files, for paths the core has
//! reason to touch.

use super::Core;
use crate::model::{ConfigFile, ConfigPaths, GitChange, GitChanges, GitStatus};

/// The directories a path from the frontend may name, derived from the store and
/// from where the live sessions say they are.
///
/// `worktrees` for the three `git -C` commands, whose argument is always a
/// session's working directory; `revealable` for `reveal_path`, which is also
/// asked about a note in the config directory and a transcript under Claude
/// Code's own. See `reachable` for why this is derived rather than recorded, and
/// for what it does and does not narrow.
///
/// **Every live session's own directory is a root too**, and that is what makes
/// #508 possible rather than merely visible: a display that follows its session
/// has to be able to read the folder that session is in, and a session need not
/// be in a workspace or in a worktree beside one. It stays derived — the paths
/// come from `session_dirs`, which reads what the hooks reported and what the
/// process table says, so there is no list to keep in step and nothing the
/// webview can add to it. The webview can *name* such a path; only a running
/// process can make one exist, and it stops being a root when that session
/// closes (`close_session`).
fn git_roots(state: &Core) -> crate::reachable::Roots {
    let store = state.store();
    let workspaces = store.workspaces();
    let mut roots = crate::reachable::Roots::worktrees(workspaces.iter().map(|w| w.path.as_str()));
    roots.add(state.session_dirs());
    roots
}

fn revealable_roots(state: &Core) -> crate::reachable::Roots {
    let store = state.store();
    let workspaces = store.workspaces();
    let mut roots = crate::reachable::Roots::revealable(
        workspaces.iter().map(|w| w.path.as_str()),
        &store.dir,
    );
    roots.add(state.session_dirs());
    roots
}

impl Core {
    pub fn git_status(&self, cwd: String) -> GitStatus {
        // A path outside every workspace answers the way an unreadable one does —
        // the frontend already draws nothing for a branchless status, and a refusal
        // it had to render would be a message about a path nobody typed.
        if !git_roots(self).contains(&cwd) {
            return GitStatus { branch: None, dirty: false };
        }
        git_status_in(&cwd)
    }
}

/// `git_status` with the reachability check already made.
///
/// Split out so the tests can reach it: the check needs `State<AppState>`, which
/// a unit test cannot build, and a body only reachable through a Tauri command is
/// a body with no tests. The same split is below for the other three.
fn git_status_in(cwd: &str) -> GitStatus {
    use std::process::Command;
    let branch = Command::new("git")
        .arg("-C").arg(cwd)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output().ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty() && s != "HEAD");
    let dirty = branch.is_some()
        && Command::new("git")
            .arg("-C").arg(cwd)
            .args(["status", "--porcelain"])
            .output().ok()
            .map(|o| !o.stdout.is_empty())
            .unwrap_or(false);
    GitStatus { branch, dirty }
}

/// Every file this app writes for itself, by name, in the directory it writes them
/// to.
///
/// Named rather than listed off the disk with `read_dir`, and that is the whole
/// design: `read_dir` answers "what is there", and the question a person opening
/// Settings has is "what does this app keep about me" — which includes the file
/// that does not exist yet because they have never saved a scenario. A directory
/// listing would quietly leave that one out.
const CONFIG_FILES: [&str; 8] = [
    "workspaces.json",
    "skills.json",
    "sessions.json",
    "terminals.json",
    "ui_state.json",
    "schedule_state.json",
    "runs.jsonl",
    "usage_state.json",
];

/// Split from the command so it can be tested against a real directory: the rule
/// with something to get wrong is "a missing file is reported, not dropped".
fn config_files(dir: &std::path::Path) -> Vec<ConfigFile> {
    CONFIG_FILES
        .iter()
        .map(|name| ConfigFile {
            name: (*name).to_string(),
            exists: dir.join(name).exists(),
        })
        .collect()
}

impl Core {
    pub fn config_paths(&self) -> ConfigPaths {
        // The lock is taken and released around the reads rather than held across
        // them, which is the rule the note at the top of this file states.
        let dir = { self.store().dir.clone() };
        ConfigPaths {
            dir: dir.to_string_lossy().to_string(),
            files: config_files(&dir),
        }
    }

    /// The files in a session's own checkout, as git sees them.
    ///
    /// `git ls-files` rather than a directory walk, and that is the whole design: the
    /// question a worktree raises is "what is MINE here", and `--exclude-standard`
    /// answers it with the repository's own ignore rules instead of a list of ignore
    /// patterns we would have to keep in step with them. `node_modules` and `target`
    /// are absent because the repository says they are, not because this code knows
    /// their names.
    ///
    /// Tracked and untracked-but-not-ignored, which is the same pair a person sees in
    /// `git status`. Paths are relative to `cwd` and separated by `\n`; a path with a
    /// newline in it comes back quoted by git and is left that way rather than
    /// silently splitting into two files that do not exist.
    pub fn worktree_files(&self, cwd: String) -> Vec<String> {
        if !git_roots(self).contains(&cwd) {
            return Vec::new();
        }
        worktree_files_in(&cwd)
    }
}

fn worktree_files_in(cwd: &str) -> Vec<String> {
    use std::process::Command;
    let out = Command::new("git")
        .arg("-C").arg(cwd)
        .args(["ls-files", "--cached", "--others", "--exclude-standard"])
        .output().ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let mut files: Vec<String> = out.lines().filter(|l| !l.is_empty()).map(str::to_string).collect();
    files.sort();
    files.dedup();
    files
}

impl Core {
    /// What this checkout has changed, file by file, with the branch it is on.
    ///
    /// Two reads folded into one answer, because they are two halves of one question
    /// and a caller asking twice would paint half of it: `--porcelain` says WHICH
    /// files and how, `--numstat` says how much. A file appears once, with zeroes when
    /// git has nothing to diff it against.
    pub fn git_changes(&self, cwd: String) -> GitChanges {
        if !git_roots(self).contains(&cwd) {
            return GitChanges { branch: None, files: Vec::new() };
        }
        git_changes_in(&cwd)
    }
}

fn git_changes_in(cwd: &str) -> GitChanges {
    use std::process::Command;
    let git = |args: &[&str]| {
        Command::new("git")
            .arg("-C").arg(cwd)
            .args(args)
            .output().ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default()
    };
    let branch = git(&["rev-parse", "--abbrev-ref", "HEAD"]).trim().to_string();
    GitChanges {
        branch: Some(branch).filter(|b| !b.is_empty() && b != "HEAD"),
        files: merge_changes(&git(&["status", "--porcelain"]), &git(&["diff", "--numstat", "HEAD"])),
    }
}

/// Fold `git status --porcelain` and `git diff --numstat HEAD` into one list.
///
/// Split out from the command because it is the part with rules in it, and rules
/// are what tests can hold: the mark is the WORKTREE's letter when there is one
/// and the index's otherwise (a file staged and then edited again is `M` either
/// way, but one staged and untouched since reads `M` only in the index column); a
/// rename's path is the destination, since that is the file that exists now; and a
/// binary file's `-` in numstat is a zero rather than a parse failure.
fn merge_changes(porcelain: &str, numstat: &str) -> Vec<GitChange> {
    let mut sizes: std::collections::HashMap<&str, (u32, u32)> = std::collections::HashMap::new();
    for line in numstat.lines() {
        let mut parts = line.split('\t');
        let added = parts.next().unwrap_or("-");
        let removed = parts.next().unwrap_or("-");
        let Some(path) = parts.next() else { continue };
        sizes.insert(
            path,
            (added.parse().unwrap_or(0), removed.parse().unwrap_or(0)),
        );
    }
    let mut files = Vec::new();
    for line in porcelain.lines() {
        if line.len() < 4 { continue }
        let (status, rest) = line.split_at(2);
        let index = status.as_bytes()[0] as char;
        let work = status.as_bytes()[1] as char;
        let mark = if work != ' ' { work } else { index };
        // `R  old -> new`: the destination is the file that exists now, and the one
        // a person clicking the row wants opened.
        let path = rest.trim_start();
        let path = path.rsplit(" -> ").next().unwrap_or(path);
        let (added, removed) = sizes.get(path).copied().unwrap_or((0, 0));
        files.push(GitChange {
            mark: mark.to_string(),
            path: path.to_string(),
            added,
            removed,
        });
    }
    files
}

/// The argv that shows `path` in the platform's file manager, selected.
///
/// **Reveal only.** Not `open <path>`, which would hand a `.jsonl` to whatever
/// is registered for it — the point is to show somebody where the file is, not
/// to launch something with it. Linux has no standard "select this file", so it
/// gets the containing folder, which is the honest approximation rather than a
/// silently different action.
///
/// Argv, never a shell string: the path comes off a record and may hold spaces,
/// quotes or a newline, and there is no interpreter here for any of them to
/// mean anything to.
///
/// Windows is the exception that proves it. Explorer parses its own command
/// line rather than taking the argv the OS handed it, and it does not recognise
/// `/select` once Rust's quoting rules have wrapped the switch and the path
/// together — which is what happens the moment the path holds a space, as
/// `C:\Users\John Smith\…` does. The form it accepts is `/select,"<path>"`, so
/// the quotes are placed here and the argument goes through `raw_arg` in
/// `reveal_path`, unquoted again by nobody. A Windows path cannot itself contain
/// a `"`, so there is nothing inside for the quoting to get wrong.
pub fn reveal_argv(path: &std::path::Path) -> (String, Vec<String>) {
    let p = path.to_string_lossy().to_string();
    if cfg!(target_os = "macos") {
        ("open".into(), vec!["-R".into(), p])
    } else if cfg!(windows) {
        ("explorer".into(), vec![format!("/select,\"{p}\"")])
    } else {
        let dir = path.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or(p);
        ("xdg-open".into(), vec![dir])
    }
}

impl Core {
    /// Show a run's transcript in the file manager.
    ///
    /// Claude Code owns those files' lifetime and they legitimately disappear, so a
    /// missing one is an ordinary answer rather than a fault — and it is refused
    /// here as well as being disabled in the UI, because the file can go between
    /// the render and the click.
    ///
    /// The helper is waited on, on a thread of its own. `Child`'s `Drop` does not
    /// reap, and this screen invites one press per row: fifty reveals would
    /// otherwise mean fifty `<defunct>` children holding PID slots for as long as
    /// the app runs. Waiting on a thread rather than inline because `open`,
    /// `explorer` and `xdg-open` all return immediately in the ordinary case and
    /// this must not become the one that does not. Their stdio is discarded too —
    /// `xdg-open`'s diagnostics belong nowhere near the app's own output.
    pub fn reveal_path(&self, path: String) -> Result<(), String> {
        // Checked before the file test, so a path outside every root reports the
        // refusal rather than reporting on a file's existence — a "no longer there"
        // for a path that was never openable would answer a question nobody asked.
        // The three roots are a workspace and its worktrees, this app's own config
        // directory, and Claude Code's project directory; see `reachable`.
        if !revealable_roots(self).contains(&path) {
            return Err("That file is not one this app has anything to do with.".into());
        }
        reveal_file(&path)
    }
}

fn reveal_file(path: &str) -> Result<(), String> {
    let p = std::path::PathBuf::from(path);
    if !p.is_file() {
        return Err("The transcript is no longer there.".into());
    }
    let (program, args) = reveal_argv(&p);
    let mut cmd = std::process::Command::new(&program);
    // See `reveal_argv`: Explorer re-parses its own command line, so its one
    // argument is already quoted and must reach it untouched.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        for a in &args {
            cmd.raw_arg(a);
        }
    }
    #[cfg(not(windows))]
    cmd.args(&args);
    let child = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not open the file manager ({program}): {e}"))?;
    std::thread::spawn(move || {
        let mut child = child;
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod config_path_tests {
    use super::{config_files, CONFIG_FILES};

    /// A file that has never been written is reported as absent rather than left
    /// out of the list. The list is what this app keeps ABOUT you, and a person
    /// looking for a file they have not created yet needs to be told it is not
    /// there — not shown a shorter list.
    #[test]
    fn reports_a_missing_file_rather_than_dropping_it() {
        let dir = std::env::temp_dir().join(format!("cowork-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ui_state.json"), "{}").unwrap();

        let files = config_files(&dir);
        assert_eq!(files.len(), CONFIG_FILES.len());
        assert!(files.iter().find(|f| f.name == "ui_state.json").unwrap().exists);
        assert!(!files.iter().find(|f| f.name == "skills.json").unwrap().exists);

        std::fs::remove_dir_all(&dir).ok();
    }

    /// Every name is a plain JSON or JSONL file, which is the promise the window
    /// makes when it lists them: a person can read, diff and back one up without
    /// this app's help.
    #[test]
    fn every_file_is_plain_text() {
        for name in CONFIG_FILES {
            assert!(
                name.ends_with(".json") || name.ends_with(".jsonl"),
                "{name} is neither JSON nor JSONL",
            );
        }
    }
}

#[cfg(test)]
mod change_tests {
    use super::merge_changes;

    /// The mark is the worktree's letter when there is one. A file staged and then
    /// edited again reads `MM`, and what a person is looking at is the second M.
    #[test]
    fn takes_the_worktree_letter_when_there_is_one() {
        let files = merge_changes("MM src/app.ts\n", "4\t2\tsrc/app.ts\n");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].mark, "M");
        assert_eq!(files[0].path, "src/app.ts");
        assert_eq!((files[0].added, files[0].removed), (4, 2));
    }

    /// And the index's when the worktree column is blank — a file staged and not
    /// touched since is a change, and one this would otherwise mark with a space.
    #[test]
    fn falls_back_to_the_index_letter() {
        let files = merge_changes("A  tests/new.test.ts\n", "12\t0\ttests/new.test.ts\n");
        assert_eq!(files[0].mark, "A");
        assert_eq!(files[0].added, 12);
    }

    /// An untracked file has no counts, and 0/0 is the honest answer: `git diff`
    /// has nothing to compare it against, so its length is a number git never
    /// states. It is still a change, and it is still listed.
    #[test]
    fn lists_an_untracked_file_with_no_counts() {
        let files = merge_changes("?? notes.md\n", "");
        assert_eq!(files[0].mark, "?");
        assert_eq!(files[0].path, "notes.md");
        assert_eq!((files[0].added, files[0].removed), (0, 0));
    }

    /// A rename's path is the destination: that is the file that exists now, and
    /// the one a row leads to.
    #[test]
    fn a_rename_reports_where_the_file_went() {
        let files = merge_changes("R  src/old.ts -> src/new.ts\n", "0\t0\tsrc/new.ts\n");
        assert_eq!(files[0].mark, "R");
        assert_eq!(files[0].path, "src/new.ts");
    }

    /// numstat writes `-` for a binary file. Not a parse failure — a zero, beside
    /// the mark that says it changed.
    #[test]
    fn a_binary_file_counts_as_zero_rather_than_failing() {
        let files = merge_changes(" M docs/images/deck.png\n", "-\t-\tdocs/images/deck.png\n");
        assert_eq!(files[0].mark, "M");
        assert_eq!((files[0].added, files[0].removed), (0, 0));
    }

    /// A clean checkout is an empty list, not an error and not a fabricated row.
    #[test]
    fn a_clean_checkout_has_no_files() {
        assert!(merge_changes("", "").is_empty());
    }

    /// numstat carries a path that porcelain does not — a staged deletion whose
    /// entry has already been committed away, say — and the list follows
    /// porcelain: it is the one that says what the working tree looks like now.
    #[test]
    fn numstat_alone_does_not_invent_a_row() {
        assert!(merge_changes("", "3\t1\tsrc/ghost.ts\n").is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reveal, never "open with". `open <path>` would hand a `.jsonl` to
    /// whatever is registered for it; the point is to show somebody where the
    /// file is. Argv rather than a shell string, so a path holding a space, a
    /// quote or a newline is one argument and means nothing to any interpreter.
    #[test]
    fn revealing_selects_the_file_rather_than_opening_it() {
        let path = std::path::Path::new("/home/u/.claude/projects/-p/a b'c.jsonl");
        let (program, args) = reveal_argv(path);
        if cfg!(target_os = "macos") {
            assert_eq!(program, "open");
            assert_eq!(args[0], "-R");
            assert_eq!(args[1], "/home/u/.claude/projects/-p/a b'c.jsonl");
        } else if cfg!(windows) {
            assert_eq!(program, "explorer");
            // The path is quoted and the switch is not: Explorer re-parses its
            // own command line and stops recognising `/select` once Rust's
            // quoting has wrapped the two together, which is what happens the
            // moment the path holds a space. `reveal_path` passes this through
            // `raw_arg` so nothing quotes it a second time.
            assert_eq!(args.len(), 1, "{args:?}");
            assert!(args[0].starts_with("/select,\""), "{args:?}");
            assert!(args[0].ends_with('"'), "{args:?}");
        } else {
            // No standard "select this file" on Linux, so the containing folder
            // is the honest approximation rather than a silently different
            // action on some other file.
            assert_eq!(program, "xdg-open");
            assert_eq!(args[0], "/home/u/.claude/projects/-p");
        }
    }

    /// Claude Code owns those files and they legitimately disappear. The UI
    /// disables the control where it can tell in advance; this covers the file
    /// going between the render and the click.
    #[test]
    fn revealing_a_file_that_is_gone_refuses_rather_than_spawning_anything() {
        let err = reveal_file("/nowhere/at/all/missing.jsonl")
            .expect_err("a missing transcript must not reach the file manager");
        assert!(err.contains("no longer there"), "{err}");
    }

    #[test]
    fn git_status_reports_branch_and_dirty() {
        use std::process::Command;
        let dir = std::env::temp_dir().join(format!("cowork-git-{}-{:?}", std::process::id(), std::time::SystemTime::now()));
        std::fs::create_dir_all(&dir).unwrap();
        let cwd = dir.to_str().unwrap();
        let run = |args: &[&str]| { Command::new("git").arg("-C").arg(cwd).args(args).output().unwrap(); };
        run(&["init"]);
        run(&["config", "user.email", "t@t"]);
        run(&["config", "user.name", "t"]);
        std::fs::write(dir.join("a.txt"), "hi").unwrap();
        run(&["add", "."]);
        run(&["commit", "-m", "init"]);

        let clean = git_status_in(cwd);
        assert!(clean.branch.is_some(), "committed repo must report a branch");
        assert!(!clean.dirty, "just-committed repo is clean");

        std::fs::write(dir.join("b.txt"), "new").unwrap(); // untracked → dirty
        let dirty = git_status_in(cwd);
        assert!(dirty.dirty, "untracked file makes it dirty");

        let non_repo = git_status_in(std::env::temp_dir().to_str().unwrap());
        // temp_dir itself is not a repo (usually); branch None. Tolerate either but dirty must be false when branch is None.
        if non_repo.branch.is_none() { assert!(!non_repo.dirty); }
    }
}
