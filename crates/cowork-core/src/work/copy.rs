//! A task's own copy of a project: a git worktree on a branch of its own, beside the
//! project and never inside it. [`crate::gh_pr::worktree_path`] tells why beside.

use super::Copy;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// How long the server may take to say what is new. Work can begin without it, and
/// a server behind a VPN that is off does not answer at all.
const FETCH: Duration = Duration::from_secs(15);

type Env = [(String, String)];

/// Run git and say what it printed, or what it complained of.
pub(super) fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = command(dir, args).output().map_err(|e| format!("git could not be started: {e}"))?;
    if !out.status.success() {
        return Err(crate::gh::redact(String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

/// The commit a copy stands on.
pub fn head(dir: &Path) -> Option<String> {
    git(dir, &["rev-parse", "HEAD"]).ok()
}

pub(crate) fn command(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(dir).stdin(std::process::Stdio::null());
    // Nobody is there to be asked, in a terminal or in a window.
    cmd.env("GIT_TERMINAL_PROMPT", "0").env("SSH_ASKPASS_REQUIRE", "never");
    // What git sets for its own hooks would point it at another repository.
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        cmd.env_remove(name);
    }
    cmd
}

/// Whether there is such a branch, tag or commit.
pub(super) fn known(repo: &Path, name: &str) -> bool {
    git(repo, &["rev-parse", "--verify", "--quiet", &format!("{name}^{{commit}}")]).is_ok()
}

/// Where a task called `title` is to work. Nothing is made yet, and `taken` are the
/// names of copies that are not made yet either. `mark` comes first in the name of the
/// branch, as it is: the key of an issue, by which its tracker finds the branch.
pub fn plan(project: &Path, mark: Option<&str>, title: &str, id: &str, taken: &[String]) -> Result<Copy, String> {
    let root = git(project, &["rev-parse", "--show-toplevel"])
        .map_err(|_| format!("{} is not a git repository, and a task needs one.", project.display()))?;
    let inside = git(project, &["rev-parse", "--show-prefix"])?;
    let root = PathBuf::from(root);
    if !known(&root, "HEAD") {
        return Err("This repository has no commits yet, and a task starts from one.".into());
    }
    let project_name = root.file_name().map_or_else(|| "project".into(), |n| n.to_string_lossy().into_owned());
    let home = root.parent().ok_or("A repository at the root of the disk has no place beside it.")?
        .join(format!("{project_name}-tasks"));

    let base = crate::tasks::frontmatter::slugify(title);
    // Both names get into scripts and onto servers that expect no other letters. The
    // agent gives the branch a better one.
    let base = match (mark, base.is_ascii()) {
        (Some(mark), true) => format!("{mark}-{base}"),
        (Some(mark), false) => mark.to_string(),
        (None, true) => base,
        (None, false) => format!("task-{}", id[id.len() - 6..].to_lowercase()),
    };
    let name = free_name(&root, &home, &base, taken);
    Ok(Copy {
        project: root.to_string_lossy().into_owned(),
        path: home.join(&name).to_string_lossy().into_owned(),
        inside,
        branch: name,
        base: None,
    })
}

/// A name that is neither a folder in `home` nor a branch, nor `taken`.
fn free_name(root: &Path, home: &Path, base: &str, taken: &[String]) -> String {
    let free = |name: &String| {
        let path = home.join(name);
        !path.exists() && !taken.iter().any(|t| Path::new(t) == path) && !known(root, &format!("refs/heads/{name}"))
    };
    (1..).map(|n| if n == 1 { base.to_string() } else { format!("{base}-{n}") }).find(free).expect("some number is free")
}

/// Where another agent on the same task is to work: beside `main`, on a branch of its
/// own that starts from the task's when it is made.
pub fn plan_beside(main: &Copy, agent: u32, taken: &[String]) -> Copy {
    let root = PathBuf::from(&main.project);
    let home = Path::new(&main.path).parent().map_or_else(|| root.clone(), Path::to_path_buf);
    let folder = Path::new(&main.path).file_name().map_or_else(|| "task".into(), |n| n.to_string_lossy().into_owned());
    let name = free_name(&root, &home, &format!("{folder}-agent-{agent}"), taken);
    Copy { project: main.project.clone(), path: home.join(&name).to_string_lossy().into_owned(), inside: main.inside.clone(), branch: name, base: None }
}

/// Make another agent's copy if it is not there, from where the task's copy is now.
pub fn make_beside(copy: &mut Copy, main: &Copy) -> Result<Option<String>, String> {
    let (repo, path) = (PathBuf::from(&copy.project), PathBuf::from(&copy.path));
    if path.join(".git").exists() {
        return Ok(None);
    }
    git(&repo, &["worktree", "prune"])?;
    if known(&repo, &format!("refs/heads/{}", copy.branch)) {
        git(&repo, &["worktree", "add", &copy.path, &copy.branch])?;
        return Ok(Some(format!("Goes on in a new copy of the project, on the branch {}.", copy.branch)));
    }
    let from = git(Path::new(&main.path), &["rev-parse", "HEAD"])?;
    git(&repo, &["worktree", "add", "--no-track", "-b", &copy.branch, &copy.path, &from])?;
    copy.base = Some(from);
    Ok(Some(format!("Works in a copy of its own, on the branch {}, from where the task is.", copy.branch)))
}

/// What became of bringing one agent's commits into the task's branch.
#[derive(Debug, Clone, PartialEq)]
pub enum Brought {
    /// There was nothing that is not in it already.
    Nothing,
    Merged { commit: String, files: Vec<String> },
    /// Both changed the same lines. `shown` is how the merge left them, with both sides.
    Conflict { files: Vec<String>, shown: String },
    /// Not now, and why: the task's copy is busy with it.
    Later(String),
}

/// How much of a conflict is shown.
const SHOWN: usize = 6 * 1024;

/// Bring the commits of `helper` into the branch the task's copy is on, without a
/// working tree and so without a model: the merge is made by git, and the task's
/// copy only moves forward to it. A conflict changes nothing.
pub fn bring_in(main: &Copy, helper: &Copy, message: &str) -> Result<Brought, String> {
    let (here, theirs) = (Path::new(&main.path), Path::new(&helper.path));
    if !here.join(".git").exists() || !theirs.join(".git").exists() {
        return Ok(Brought::Later("A copy is not there.".into()));
    }
    let ours = git(here, &["rev-parse", "HEAD"])?;
    let other = git(theirs, &["rev-parse", "HEAD"])?;
    if git(here, &["merge-base", "--is-ancestor", &other, &ours]).is_ok() {
        return Ok(Brought::Nothing);
    }
    let out = command(here, &["merge-tree", "--write-tree", "--name-only", "--no-messages", &ours, &other]).output()
        .map_err(|e| format!("git could not be started: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut lines = text.lines();
    let tree = lines.next().unwrap_or_default().to_string();
    match out.status.code() {
        Some(0) => {}
        Some(1) => {
            let files: Vec<String> = lines.take_while(|l| !l.is_empty()).map(String::from).collect();
            let mut shown = String::new();
            for file in &files {
                let merged = git(here, &["cat-file", "-p", &format!("{tree}:{file}")]).unwrap_or_default();
                // Named by their branches, which a person knows them by.
                let name = |dir: &Path, sha: &str| git(dir, &["symbolic-ref", "--quiet", "--short", "HEAD"]).unwrap_or_else(|_| sha[..7].to_string());
                let merged = merged.replace(&format!("<<<<<<< {ours}"), &format!("<<<<<<< {}", name(here, &ours)))
                    .replace(&format!(">>>>>>> {other}"), &format!(">>>>>>> {}", name(theirs, &other)));
                let marked: Vec<&str> = conflicted_lines(&merged);
                shown.push_str(&format!("{file}\n{}\n\n", marked.join("\n")));
            }
            if shown.len() > SHOWN {
                let mut cut = SHOWN;
                while !shown.is_char_boundary(cut) {
                    cut -= 1;
                }
                shown.truncate(cut);
                shown.push_str("\n…");
            }
            return Ok(Brought::Conflict { files, shown: shown.trim_end().to_string() });
        }
        _ => return Err(crate::gh::redact(String::from_utf8_lossy(&out.stderr).trim())),
    }
    let files = git(here, &["diff", "--name-only", &ours, &tree])?.lines().map(String::from).collect();
    let mut commit_tree = command(here, &["commit-tree", &tree, "-p", &ours, "-p", &other, "-m", message]);
    // Whoever git says the person is. If it knows nobody, the one whose work it is.
    if git(here, &["var", "GIT_COMMITTER_IDENT"]).is_err() {
        let who = git(here, &["log", "-1", "--format=%an%n%ae", &other])?;
        let (name, email) = who.split_once('\n').unwrap_or((&who, ""));
        for role in ["AUTHOR", "COMMITTER"] {
            commit_tree.env(format!("GIT_{role}_NAME"), name).env(format!("GIT_{role}_EMAIL"), email);
        }
    }
    let out = commit_tree.output().map_err(|e| format!("git could not be started: {e}"))?;
    if !out.status.success() {
        return Err(crate::gh::redact(String::from_utf8_lossy(&out.stderr).trim()));
    }
    let commit = String::from_utf8_lossy(&out.stdout).trim().to_string();
    // Forward only: if its agent committed meanwhile, or has changes in these files,
    // this waits for the next time.
    match git(here, &["merge", "--ff-only", "--quiet", &commit]) {
        Ok(_) => Ok(Brought::Merged { commit, files }),
        Err(why) => Ok(Brought::Later(why)),
    }
}

/// The conflicted parts of a file git merged, with a line around each.
fn conflicted_lines(merged: &str) -> Vec<&str> {
    let lines: Vec<&str> = merged.lines().collect();
    let mut keep = vec![false; lines.len()];
    let mut inside = false;
    for (i, line) in lines.iter().enumerate() {
        if line.starts_with("<<<<<<<") {
            inside = true;
            if i > 0 {
                keep[i - 1] = true;
            }
        }
        if inside {
            keep[i] = true;
        }
        if line.starts_with(">>>>>>>") {
            inside = false;
            if i + 1 < lines.len() {
                keep[i + 1] = true;
            }
        }
    }
    lines.into_iter().zip(keep).filter(|(_, k)| *k).map(|(l, _)| l).collect()
}

/// What `commit` changed in `files`, to show how a conflict was settled.
pub fn settled(main: &Copy, commit: &str, files: &[String]) -> String {
    let mut args = vec!["diff", "--no-color", "--unified=1"];
    let range = format!("{commit}^1");
    args.extend([range.as_str(), commit, "--"]);
    args.extend(files.iter().map(String::as_str));
    let diff = git(Path::new(&main.path), &args).unwrap_or_default();
    if diff.len() <= SHOWN {
        return diff;
    }
    let mut cut = SHOWN;
    while !diff.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}\n…", &diff[..cut])
}

/// Delete a branch if everything on it is in `into` as well.
pub fn drop_merged(copy: &Copy, into: &str) -> Result<(), String> {
    let repo = Path::new(&copy.project);
    let branch = format!("refs/heads/{}", copy.branch);
    if known(repo, &branch) && git(repo, &["merge-base", "--is-ancestor", &branch, into]).is_ok() {
        git(repo, &["branch", "-D", "--", &copy.branch])?;
    }
    Ok(())
}

/// Make the copy if it is not there. Says what is worth knowing about what it starts
/// from, or nothing if it was there.
pub fn make(copy: &mut Copy, env: &Env) -> Result<Option<String>, String> {
    let (repo, path) = (PathBuf::from(&copy.project), PathBuf::from(&copy.path));
    if path.join(".git").exists() {
        return Ok(None);
    }
    if !repo.is_dir() {
        return Err(format!("There is no folder {}.", copy.project));
    }
    // One that was deleted by hand is still on git's list, and in the way.
    git(&repo, &["worktree", "prune"])?;
    if known(&repo, &format!("refs/heads/{}", copy.branch)) {
        git(&repo, &["worktree", "add", &copy.path, &copy.branch])?;
        return Ok(Some(format!("Goes on in a new copy of the project, on the branch {}.", copy.branch)));
    }

    let mut said = Vec::new();
    let (base, from) = match main_branch(&repo) {
        Some((remote, branch)) => {
            let mut fetch = command(&repo, &["fetch", "--quiet", "--no-tags", &remote, &branch]);
            fetch.envs(env.iter().cloned());
            let fetched = crate::which::output_with_deadline(fetch, FETCH).is_some_and(|o| o.status.success());
            if !fetched {
                said.push(format!("{remote} did not answer, so what is new there is not in it."));
            }
            (branch.clone(), format!("refs/remotes/{remote}/{branch}"))
        }
        None => {
            match git(&repo, &["symbolic-ref", "--quiet", "--short", "HEAD"]) {
                Ok(here) => (here.clone(), format!("refs/heads/{here}")),
                Err(_) => ("where the project is".into(), git(&repo, &["rev-parse", "HEAD"])?),
            }
        }
    };
    git(&repo, &["worktree", "add", "--no-track", "-b", &copy.branch, &copy.path, &from])?;
    if git(&repo, &["status", "--porcelain"]).is_ok_and(|s| !s.is_empty()) {
        said.push("Changes in the project that are not committed are not in it either.".into());
    }
    said.insert(0, format!("Works in its own copy of the project, on a new branch from {base}."));
    copy.base = Some(from);
    Ok(Some(said.join(" ")))
}

/// The remote and the branch on it that work starts from and goes back to.
pub(super) fn main_branch(repo: &Path) -> Option<(String, String)> {
    let remotes = git(repo, &["remote"]).ok()?;
    let remote = remotes.lines().find(|r| *r == "origin").or(remotes.lines().next())?.to_string();
    let head = git(repo, &["symbolic-ref", "--quiet", "--short", &format!("refs/remotes/{remote}/HEAD")]).ok();
    let named = head.and_then(|h| h.strip_prefix(&format!("{remote}/")).map(String::from));
    let branch = named.or_else(|| {
        ["main", "master"].into_iter().find(|b| known(repo, &format!("refs/remotes/{remote}/{b}"))).map(String::from)
    })?;
    Some((remote, branch))
}

/// The branch a copy is on now, read without git, since it is asked for often. `None`
/// if there is no copy, or it is on none.
pub fn branch_now(copy: &Copy) -> Option<String> {
    let link = std::fs::read_to_string(Path::new(&copy.path).join(".git")).ok()?;
    let head = std::fs::read_to_string(Path::new(link.trim().strip_prefix("gitdir: ")?).join("HEAD")).ok()?;
    head.trim().strip_prefix("ref: refs/heads/").map(String::from)
}

/// What a copy holds.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Standing {
    /// It is there.
    pub here: bool,
    pub branch: String,
    /// Commits that are in no other place the task could start from.
    pub commits: usize,
    /// Files with changes that are not committed, new ones included. At least one
    /// while it is on no branch, when deleting it would lose its commits too.
    pub uncommitted: usize,
}

/// Look at a copy. Says no rather than guessing: what is asked here decides whether
/// something may be deleted.
pub fn look(copy: &Copy) -> Result<Standing, String> {
    let path = Path::new(&copy.path);
    let here = path.join(".git").exists();
    let at = if here { path } else { Path::new(&copy.project) };
    let on = if here { git(at, &["symbolic-ref", "--quiet", "--short", "HEAD"]).ok() } else { Some(copy.branch.clone()) };
    // In the middle of a rebase it is on no branch, and its commits are on none either.
    let between = on.is_none();
    let branch = on.unwrap_or_else(|| copy.branch.clone());
    let tip = if here { "HEAD".to_string() } else { format!("refs/heads/{branch}") };
    let commits = match &copy.base {
        Some(base) if known(at, &tip) => {
            let count = git(at, &["rev-list", "--count", &tip, "--not", base])?;
            count.parse().map_err(|_| format!("git counted {count} commits"))?
        }
        _ => 0,
    };
    let uncommitted = if here { git(at, &["status", "--porcelain"])?.lines().count() } else { 0 };
    let uncommitted = if between { uncommitted.max(1) } else { uncommitted };
    Ok(Standing { here, branch, commits, uncommitted })
}

/// Delete a copy, whatever is in it. The branch stays.
pub fn remove(copy: &Copy) -> Result<(), String> {
    let repo = Path::new(&copy.project);
    if Path::new(&copy.path).exists() {
        git(repo, &["worktree", "remove", "--force", &copy.path])?;
    }
    // Only if it was the last in there.
    let _ = Path::new(&copy.path).parent().map(std::fs::remove_dir);
    Ok(())
}

/// Delete the branch. For one that has nothing of its own.
pub fn drop_branch(copy: &Copy) -> Result<(), String> {
    if known(Path::new(&copy.project), &format!("refs/heads/{}", copy.branch)) {
        git(Path::new(&copy.project), &["branch", "-D", "--", &copy.branch])?;
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A repository with a commit in it, and one it was cloned from.
    pub fn project() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (server, shop) = (root.join("server"), root.join("shop"));
        std::fs::create_dir_all(server.join("api")).unwrap();
        run(&server, &["init", "-q", "-b", "trunk"]);
        std::fs::write(server.join("api/a.txt"), "a\n").unwrap();
        commit(&server, "first");
        run(&root, &["clone", "-q", "server", "shop"]);
        (dir, shop)
    }

    pub fn run(dir: &Path, args: &[&str]) -> String {
        git(dir, args).unwrap_or_else(|e| panic!("git {args:?}: {e}"))
    }

    pub fn commit(dir: &Path, message: &str) {
        run(dir, &["add", "-A"]);
        run(dir, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", message]);
    }

    #[test]
    fn a_copy_starts_from_what_the_server_has_now() {
        let (dir, shop) = project();
        std::fs::write(dir.path().join("server/new.txt"), "n").unwrap();
        commit(&dir.path().join("server"), "second");
        std::fs::write(shop.join("mine.txt"), "m").unwrap();

        let mut copy = plan(&shop.join("api"), None, "Fix the cart!", "01ABCDEF", &[]).unwrap();
        assert!(copy.path.ends_with("shop-tasks/fix-the-cart") && copy.inside == "api/", "{copy:?}");
        let said = make(&mut copy, &[]).unwrap().unwrap();
        assert!(said.contains("from trunk") && said.contains("not committed") && !said.contains("did not answer"), "{said}");
        assert!(Path::new(&copy.path).join("new.txt").exists());
        assert!(!Path::new(&copy.path).join("mine.txt").exists());
        assert_eq!(make(&mut copy, &[]), Ok(None), "it is there");
        assert_eq!(look(&copy).unwrap(), Standing { here: true, branch: "fix-the-cart".into(), commits: 0, uncommitted: 0 });
    }

    #[test]
    fn names_do_not_collide_and_are_plain() {
        let (_dir, shop) = project();
        run(&shop, &["branch", "same"]);
        let second = plan(&shop, None, "Same", "01ABCDEF", &[]).unwrap();
        assert_eq!(second.branch, "same-2");
        assert_eq!(plan(&shop, None, "same", "01ABCDEF", &[second.path]).unwrap().branch, "same-3");
        assert_eq!(plan(&shop, None, "Корзина", "01ABCDEF", &[]).unwrap().branch, "task-abcdef");
        assert_eq!(plan(&shop, Some("SHOP-7"), "Fix the cart!", "01ABCDEF", &[]).unwrap().branch, "SHOP-7-fix-the-cart");
        assert_eq!(plan(&shop, Some("SHOP-7"), "Корзина", "01ABCDEF", &[]).unwrap().branch, "SHOP-7");
    }

    #[test]
    fn work_begins_without_the_server() {
        let (dir, shop) = project();
        std::fs::rename(dir.path().join("server"), dir.path().join("gone")).unwrap();
        let mut copy = plan(&shop, None, "x", "01ABCDEF", &[]).unwrap();
        assert!(make(&mut copy, &[]).unwrap().unwrap().contains("origin did not answer"));
    }

    #[test]
    fn what_cannot_have_a_task_says_so() {
        let dir = tempfile::tempdir().unwrap();
        assert!(plan(dir.path(), None, "x", "01ABCDEF", &[]).unwrap_err().contains("not a git repository"));
        run(dir.path(), &["init", "-q"]);
        assert!(plan(dir.path(), None, "x", "01ABCDEF", &[]).unwrap_err().contains("no commits"));
    }

    #[test]
    fn a_copy_comes_back_as_it_was_committed() {
        let (_dir, shop) = project();
        let mut copy = plan(&shop, None, "x", "01ABCDEF", &[]).unwrap();
        make(&mut copy, &[]).unwrap();
        let path = PathBuf::from(&copy.path);
        run(&path, &["branch", "-m", "better"]);
        std::fs::write(path.join("b.txt"), "b").unwrap();
        assert_eq!(look(&copy).unwrap().uncommitted, 1);
        commit(&path, "work");
        let standing = look(&copy).unwrap();
        assert_eq!((standing.branch.as_str(), standing.commits, standing.uncommitted), ("better", 1, 0));

        run(&path, &["checkout", "-q", "--detach"]);
        assert_eq!(look(&copy).unwrap().uncommitted, 1);
        run(&path, &["switch", "-q", "better"]);

        copy.branch = standing.branch;
        remove(&copy).unwrap();
        assert!(!path.exists() && !path.parent().unwrap().exists());
        assert_eq!(look(&copy).unwrap(), Standing { here: false, branch: "better".into(), commits: 1, uncommitted: 0 });
        assert!(make(&mut copy, &[]).unwrap().unwrap().contains("better"));
        assert!(path.join("b.txt").exists());

        // Deleted by hand, and the branch with it.
        std::fs::remove_dir_all(&path).unwrap();
        run(&shop, &["worktree", "prune"]);
        drop_branch(&copy).unwrap();
        make(&mut copy, &[]).unwrap();
        assert!(path.join("api").exists() && !path.join("b.txt").exists());
    }

    #[test]
    fn another_agents_work_is_brought_in_by_git_and_a_conflict_shows_both_sides() {
        let (_dir, shop) = project();
        let mut main = plan(&shop, None, "x", "01ABCDEF", &[]).unwrap();
        make(&mut main, &[]).unwrap();
        let mut helper = plan_beside(&main, 2, &[]);
        assert!(helper.path.ends_with("shop-tasks/x-agent-2") && helper.branch == "x-agent-2", "{helper:?}");
        assert!(make_beside(&mut helper, &main).unwrap().unwrap().contains("x-agent-2"));
        let (m, h) = (PathBuf::from(&main.path), PathBuf::from(&helper.path));
        assert_eq!(bring_in(&main, &helper, "in").unwrap(), Brought::Nothing);

        // Different files: one branch, and no model.
        std::fs::write(m.join("api/a.txt"), "a\nmine\n").unwrap();
        commit(&m, "main");
        std::fs::write(h.join("theirs.txt"), "t\n").unwrap();
        commit(&h, "helper");
        let Brought::Merged { commit: merged, files } = bring_in(&main, &helper, "Bring in agent 2").unwrap() else { panic!() };
        assert_eq!(files, ["theirs.txt"]);
        assert!(m.join("theirs.txt").exists());
        assert_eq!(run(&m, &["rev-parse", "HEAD"]), merged);
        assert_eq!(run(&m, &["log", "-1", "--format=%p"]).split(" ").count(), 2, "a merge, with both parents");
        assert_eq!(bring_in(&main, &helper, "in").unwrap(), Brought::Nothing);

        // The same lines.
        std::fs::write(m.join("api/a.txt"), "a\nours\n").unwrap();
        commit(&m, "ours");
        std::fs::write(h.join("api/a.txt"), "a\ntheirs\n").unwrap();
        commit(&h, "theirs");
        let before = run(&m, &["rev-parse", "HEAD"]);
        let Brought::Conflict { files, shown } = bring_in(&main, &helper, "in").unwrap() else { panic!() };
        assert_eq!(files, ["api/a.txt"]);
        assert!(shown.contains("<<<<<<< x\nours\n=======\ntheirs\n>>>>>>> x-agent-2"), "{shown}");
        assert_eq!(run(&m, &["rev-parse", "HEAD"]), before, "nothing changed");

        // Settled by the helper, then brought in, and how is said.
        let _ = git(&h, &["-c", "user.name=t", "-c", "user.email=t@t", "merge", "-q", &before]);
        std::fs::write(h.join("api/a.txt"), "a\nours and theirs\n").unwrap();
        commit(&h, "settled");
        let brought = bring_in(&main, &helper, "in").unwrap();
        let Brought::Merged { commit: merged, .. } = brought else { panic!("{brought:?}") };
        assert!(settled(&main, &merged, &files).contains("+ours and theirs"));

        // A change of the same file in the task's copy that is not committed waits.
        std::fs::write(h.join("api/a.txt"), "a\nlater\n").unwrap();
        commit(&h, "later");
        std::fs::write(m.join("api/a.txt"), "a\nbusy\n").unwrap();
        assert!(matches!(bring_in(&main, &helper, "in").unwrap(), Brought::Later(_)));
        assert_eq!(std::fs::read_to_string(m.join("api/a.txt")).unwrap(), "a\nbusy\n");

        drop_merged(&helper, "HEAD").unwrap();
        assert!(known(&shop, "refs/heads/x-agent-2"), "not all of it is in");
        run(&m, &["checkout", "-q", "--", "."]);
        assert!(matches!(bring_in(&main, &helper, "in").unwrap(), Brought::Merged { .. }));
        remove(&helper).unwrap();
        drop_merged(&helper, &main.branch).unwrap();
        assert!(!known(&shop, "refs/heads/x-agent-2"));
    }

    #[test]
    fn a_project_without_a_server_starts_from_where_it_is() {
        let (_dir, shop) = project();
        run(&shop, &["remote", "remove", "origin"]);
        run(&shop, &["switch", "-q", "-c", "here"]);
        let mut copy = plan(&shop, None, "x", "01ABCDEF", &[]).unwrap();
        assert!(make(&mut copy, &[]).unwrap().unwrap().contains("from here"));
    }
}
