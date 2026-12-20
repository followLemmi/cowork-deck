//! Working copies beside a workspace: one per pull request or issue, made and
//! removed by the deck, and never one it did not make.

use super::github::repo_facts_for;
use super::launch::no_local_path;
use super::Core;
use serde::Serialize;

/// Whether a worktree holds no uncommitted work.
///
/// An error is not "clean": if `git status` cannot answer, the only safe
/// reading is that we do not know, and we do not delete what we cannot inspect.
fn worktree_is_clean(path: &std::path::Path) -> Result<bool, String> {
    let out = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(path)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().is_empty())
}

/// The path of the workspace a command names, or an error if there is no such
/// workspace. The store lock is taken and released here and nowhere else, so no
/// git process ever runs while it is held.
fn workspace_path(state: &Core, workspace_id: &str) -> Result<String, String> {
    let found = {
        let store = state.store();
        store.workspaces().into_iter().find(|w| w.id == workspace_id).map(|w| w.path)
    };
    // Empty is not the same as absent, and both are refused: a workspace that
    // arrived over sync exists as a record while naming no folder here, and
    // every caller of this — worktrees, git status, `gh` resolving from a
    // directory — would otherwise run somewhere unspecified.
    match found {
        Some(p) if !p.trim().is_empty() => Ok(p),
        Some(_) => Err(no_local_path(Some(workspace_id))),
        None => Err("no such workspace".to_string()),
    }
}

impl Core {
    /// Where this pull request's worktree would live, and whether it is there.
    /// Read-only: the cleanup offer needs the path before it can name it.
    pub fn pr_worktree_path(
        &self,
        workspace_id: String,
        number: u64,
        branch: String,
    ) -> Result<Option<String>, String> {
        let ws_path = workspace_path(self, &workspace_id)?;
        let path = crate::gh_pr::worktree_path(&ws_path, number, &branch);
        Ok(path.exists().then(|| path.to_string_lossy().to_string()))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeAdded {
    pub path: String,
    /// True when this is the directory an issue was already being worked in.
    /// The tile's prompt says so: the same commits under two names would
    /// otherwise read as two pieces of work.
    pub reused: bool,
}

/// The worktree `pr_worktree_add` may reuse for a pull request on `branch`, out
/// of `git worktree list --porcelain`.
///
/// `worktree_on_branch` answers a narrower question — which worktree is on this
/// branch — and its first candidate is the workspace's **own working copy**,
/// because that is the first block git prints. For the ordinary pull request,
/// pushed from the workspace with its branch still checked out there, that block
/// is the one that matches; handing it back opens a session in the workspace
/// root beside every other live session there, which is the precise harm this
/// command refuses `gh pr checkout` to avoid.
///
/// So reuse is limited to the two sibling directories this app creates worktrees
/// in, which is also what makes it meaningful: the case reuse exists for is the
/// worktree our own issue flow made on the issue's branch. A directory somebody
/// created by hand is on the right branch and nothing else, and `reused: true`
/// would tell the tile it is the same piece of work.
fn reusable_worktree(
    porcelain: &str,
    branch: &str,
    ws_path: &str,
    number: u64,
) -> Option<std::path::PathBuf> {
    let found = crate::gh_pr::worktree_on_branch(porcelain, branch)?;
    if found == std::path::Path::new(ws_path) {
        return None;
    }
    // Built by the two functions that create them, so those names keep one
    // source; only the parent is read, and `number` and `branch` reach no
    // further than the leaf both of them discard.
    let ours = [
        crate::gh_pr::worktree_path(ws_path, number, branch),
        cowork_deck::tasks::gh_issues::issue_worktree_path(ws_path, number, branch),
    ];
    ours.iter()
        .any(|d| d.parent().is_some() && d.parent() == found.parent())
        .then_some(found)
}

impl Core {
    pub fn pr_worktree_add(
        &self,
        workspace_id: String,
        number: u64,
        branch: String,
        cross_repository: bool,
    ) -> Result<WorktreeAdded, String> {
        let ws_path = workspace_path(self, &workspace_id)?;

        let path = crate::gh_pr::worktree_path(&ws_path, number, &branch);
        // Already there from an earlier launch: hand it back rather than failing.
        // The session that opens in it will see whatever state it was left in.
        if path.exists() {
            return Ok(WorktreeAdded { path: path.to_string_lossy().to_string(), reused: false });
        }

        // The ordinary path through the issues board produces a worktree on the
        // issue's own branch before the pull request exists. Reuse it rather than
        // fetching the same commits into a second directory under a second name.
        // Never for a fork: the head is not a local branch there, and our own issue
        // flow cannot have produced the first worktree anyway.
        if !cross_repository {
            let out = std::process::Command::new("git")
                .args(["worktree", "list", "--porcelain"])
                .current_dir(&ws_path)
                .output();
            // Best effort: a failure here means "no reuse", never "no worktree". One
            // extra git invocation per launch is the cost of the choice.
            if let Ok(out) = out {
                if out.status.success() {
                    let listed = String::from_utf8_lossy(&out.stdout);
                    if let Some(found) = reusable_worktree(&listed, &branch, &ws_path, number) {
                        return Ok(WorktreeAdded {
                            path: found.to_string_lossy().to_string(),
                            reused: true,
                        });
                    }
                }
            }
        }
        std::fs::create_dir_all(path.parent().unwrap_or(&path)).map_err(|e| e.to_string())?;

        // Fetch the head into a local branch first, then attach a worktree to it.
        // `gh pr checkout` is not used: it would move the branch inside the
        // workspace's own working copy, under every live session there.
        let local = format!("pr-{number}");
        let refspec = format!("pull/{number}/head:{local}");
        let fetch: Vec<String> = vec!["fetch".into(), "origin".into(), refspec, "--force".into()];
        let out = std::process::Command::new("git")
            .args(&fetch)
            .current_dir(&ws_path)
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }

        let out = std::process::Command::new("git")
            .args(["worktree", "add", &path.to_string_lossy(), &local])
            .current_dir(&ws_path)
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(WorktreeAdded { path: path.to_string_lossy().to_string(), reused: false })
    }

    pub fn pr_worktree_remove(
        &self,
        workspace_id: String,
        number: u64,
        branch: String,
    ) -> Result<(), String> {
        let ws_path = workspace_path(self, &workspace_id)?;
        let path = crate::gh_pr::worktree_path(&ws_path, number, &branch);
        if !path.exists() {
            return Ok(());
        }
        match worktree_is_clean(&path) {
            Ok(true) => {}
            Ok(false) => {
                return Err(format!(
                    "{} has uncommitted changes — nothing was removed",
                    path.to_string_lossy()
                ))
            }
            Err(e) => {
                return Err(format!(
                    "cannot tell whether {} is clean, so it was left alone: {e}",
                    path.to_string_lossy()
                ))
            }
        }
        let out = std::process::Command::new("git")
            .args(["worktree", "remove", &path.to_string_lossy()])
            .current_dir(&ws_path)
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(())
    }
}

/// `git worktree add` for an issue branch. `base` is `Some` when the branch has
/// to be created and `None` when it already exists.
fn worktree_add_argv(path: &str, branch: &str, base: Option<&str>) -> Vec<String> {
    let mut argv: Vec<String> = vec!["worktree".into(), "add".into()];
    match base {
        Some(default) => {
            argv.push("-b".into());
            argv.push(branch.into());
            argv.push(path.into());
            argv.push(format!("origin/{default}"));
        }
        None => {
            argv.push(path.into());
            argv.push(branch.into());
        }
    }
    argv
}

fn branch_exists(ws_path: &str, branch: &str) -> bool {
    std::process::Command::new("git")
        .args(["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")])
        .current_dir(ws_path)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

impl Core {
    /// A worktree on a new branch off the repository's default branch, and the path
    /// to it. Beside the workspace, never inside it — see
    /// `gh_issues::issue_worktree_path` and BUG-026.
    pub fn issue_worktree_add(
        &self,
        workspace_id: String,
        number: u64,
        title: String,
    ) -> Result<String, String> {
        let ws_path = workspace_path(self, &workspace_id)?;
        let path = cowork_deck::tasks::gh_issues::issue_worktree_path(&ws_path, number, &title);
        // Already there from an earlier launch: hand it back rather than failing, as
        // `pr_worktree_add` does. The session that opens in it sees whatever state it
        // was left in.
        if path.exists() {
            return Ok(path.to_string_lossy().to_string());
        }
        std::fs::create_dir_all(path.parent().unwrap_or(&path)).map_err(|e| e.to_string())?;

        let branch = cowork_deck::tasks::gh_issues::issue_branch(number, &title);
        let base = if branch_exists(&ws_path, &branch) {
            None
        } else {
            let facts = repo_facts_for(self, &workspace_id)?;
            if facts.default_branch.is_empty() {
                return Err("this repository has no default branch to base an issue branch on".into());
            }
            // Fetched first, so a branch is not cut from a stale `origin/main`. The
            // failure is surfaced rather than swallowed: the same choice
            // `pr_worktree_add` makes about its own fetch.
            let out = std::process::Command::new("git")
                .args(["fetch", "origin", &facts.default_branch])
                .current_dir(&ws_path)
                .output()
                .map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
            Some(facts.default_branch)
        };

        let argv = worktree_add_argv(&path.to_string_lossy(), &branch, base.as_deref());
        let out = std::process::Command::new("git")
            .args(&argv)
            .current_dir(&ws_path)
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(path.to_string_lossy().to_string())
    }

    /// Where this issue's worktree would live, and whether it is there. Read-only:
    /// the cleanup offer needs the path before it can name it. Same shape as
    /// `pr_worktree_path`, keyed by `(number, title)` rather than `(number, branch)`.
    pub fn issue_worktree_path(
        &self,
        workspace_id: String,
        number: u64,
        title: String,
    ) -> Result<Option<String>, String> {
        let ws_path = workspace_path(self, &workspace_id)?;
        let path = cowork_deck::tasks::gh_issues::issue_worktree_path(&ws_path, number, &title);
        Ok(path.exists().then(|| path.to_string_lossy().to_string()))
    }

    /// Remove an issue's worktree, keeping all three of `pr_worktree_remove`'s
    /// guards: never remove what is not there, refuse while it is dirty, and refuse
    /// when cleanliness cannot be determined at all.
    pub fn issue_worktree_remove(
        &self,
        workspace_id: String,
        number: u64,
        title: String,
    ) -> Result<(), String> {
        let ws_path = workspace_path(self, &workspace_id)?;
        let path = cowork_deck::tasks::gh_issues::issue_worktree_path(&ws_path, number, &title);
        if !path.exists() {
            return Ok(());
        }
        match worktree_is_clean(&path) {
            Ok(true) => {}
            Ok(false) => {
                return Err(format!(
                    "{} has uncommitted changes — nothing was removed",
                    path.to_string_lossy()
                ))
            }
            Err(e) => {
                return Err(format!(
                    "cannot tell whether {} is clean, so it was left alone: {e}",
                    path.to_string_lossy()
                ))
            }
        }
        let out = std::process::Command::new("git")
            .args(["worktree", "remove", &path.to_string_lossy()])
            .current_dir(&ws_path)
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The workspace: `/home/u/projects/cowork-deck`, its two sibling worktree
    /// directories `…-issue/` and `…-pr/`. The first block is the workspace's own
    /// working copy, because that is where `git worktree list --porcelain` puts
    /// it, and `feature/x` is checked out there — a developer pushed the branch
    /// from the workspace and opened a pull request, which is the ordinary case.
    const WS: &str = "/home/u/projects/cowork-deck";

    const REUSE_PORCELAIN: &str = "worktree /home/u/projects/cowork-deck\n\
HEAD aaaa\n\
branch refs/heads/feature/x\n\
\n\
worktree /home/u/projects/cowork-deck-issue/42-sidebar\n\
HEAD bbbb\n\
branch refs/heads/issue-42-sidebar\n\
\n\
worktree /home/u/projects/cowork-deck-pr/9-old\n\
HEAD cccc\n\
branch refs/heads/pr-9\n\
\n\
worktree /home/u/scratch/wip\n\
HEAD dddd\n\
branch refs/heads/feature/y\n";

    /// Clicking ▶ on that pull request must not open a session in the workspace
    /// root, alongside every other live session there. That is the precise harm
    /// `pr_worktree_add` refuses `gh pr checkout` to avoid, and reuse walked
    /// straight into it.
    #[test]
    fn the_workspaces_own_working_copy_is_never_reused() {
        // The pure function is right, and stays right: that worktree really is
        // on the branch. The judgement belongs to the caller.
        assert_eq!(
            crate::gh_pr::worktree_on_branch(REUSE_PORCELAIN, "feature/x"),
            Some(WS.into()),
        );
        assert_eq!(reusable_worktree(REUSE_PORCELAIN, "feature/x", WS, 11), None);
    }

    /// Reuse exists for one situation: the worktree our own issue flow made on
    /// the issue's branch. A directory somebody created by hand is on the right
    /// branch and nothing else — the tile would call it "reused" and describe
    /// work it knows nothing about.
    #[test]
    fn only_a_worktree_this_app_created_is_reused() {
        assert_eq!(
            reusable_worktree(REUSE_PORCELAIN, "issue-42-sidebar", WS, 11),
            Some("/home/u/projects/cowork-deck-issue/42-sidebar".into()),
        );
        assert_eq!(
            reusable_worktree(REUSE_PORCELAIN, "pr-9", WS, 11),
            Some("/home/u/projects/cowork-deck-pr/9-old".into()),
        );
        assert_eq!(
            reusable_worktree(REUSE_PORCELAIN, "feature/y", WS, 11),
            None,
            "/home/u/scratch/wip is on the branch and is not ours",
        );
    }

    #[test]
    fn a_branch_with_no_worktree_at_all_is_not_reused() {
        assert_eq!(reusable_worktree(REUSE_PORCELAIN, "feature/none", WS, 11), None);
    }

    /// `reusable_worktree` compares parent directories and throws the leaves
    /// away, which is what lets it build its two candidates from the functions
    /// that create those directories instead of spelling `-pr` and `-issue` a
    /// third time. It is sound only while the leaf is the only part the
    /// title-or-branch argument decides. Nest either builder one level deeper and
    /// the comparison silently changes meaning — reuse stops working, or starts
    /// matching a directory it should not — with nothing to fail. These two fail.
    ///
    /// `assert_ne` on the whole path is half the invariant: the parents must
    /// agree *because* the argument reaches no further than the leaf, not because
    /// the builder ignores it.
    #[test]
    fn a_pull_request_worktrees_parent_does_not_depend_on_the_branch() {
        let one = crate::gh_pr::worktree_path(WS, 11, "one");
        let other = crate::gh_pr::worktree_path(WS, 11, "another");
        assert_eq!(one.parent().expect("a parent"), other.parent().expect("a parent"));
        assert_ne!(one, other, "the branch still reaches the leaf");
    }

    #[test]
    fn an_issue_worktrees_parent_does_not_depend_on_the_title() {
        use cowork_deck::tasks::gh_issues::issue_worktree_path;
        let one = issue_worktree_path(WS, 11, "one");
        let other = issue_worktree_path(WS, 11, "another");
        assert_eq!(one.parent().expect("a parent"), other.parent().expect("a parent"));
        assert_ne!(one, other, "the title still reaches the leaf");
    }

    #[test]
    fn a_dirty_worktree_is_never_removed() {
        let dir = std::env::temp_dir().join(format!("cowork-wt-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        // Not a git repository at all: `git status` fails, which must read as
        // "refuse", never as "clean, go ahead and delete".
        let verdict = worktree_is_clean(&dir);
        // Removed before the assertion so a failure cannot leak the directory.
        let _ = std::fs::remove_dir_all(&dir);
        assert!(verdict.is_err());
    }

    /// The base is the repository's default branch, never the workspace's
    /// current HEAD: the person may be sitting on a feature branch, and an issue
    /// branch based on it would silently inherit unrelated work.
    #[test]
    fn a_new_issue_worktree_branches_off_the_remote_default() {
        let argv = worktree_add_argv("/tmp/x-issue/42-t", "issue-42-t", Some("main"));
        assert_eq!(&argv[0..2], &["worktree".to_string(), "add".to_string()]);
        let at = argv.iter().position(|a| a == "-b").expect("-b");
        assert_eq!(argv[at + 1], "issue-42-t");
        assert_eq!(argv.last().unwrap(), "origin/main");
    }

    /// If the branch exists but the directory does not — a manual `rm -rf` — a
    /// worktree is attached to the existing branch rather than created, or the
    /// second launch dies where the first succeeded.
    #[test]
    fn an_existing_branch_is_attached_rather_than_recreated() {
        let argv = worktree_add_argv("/tmp/x-issue/42-t", "issue-42-t", None);
        assert!(!argv.iter().any(|a| a == "-b"), "an existing branch is not created again");
        assert_eq!(argv.last().unwrap(), "issue-42-t");
    }
}
