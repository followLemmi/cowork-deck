//! What a task has changed: everything between where its branch started and what is in
//! its copy now, committed or not, so that a person sees one answer to "what did it do".
//! Once the copy is gone, it is what the branch holds.

use super::copy::{command, git, known, main_branch};
use super::Copy;
use serde::Serialize;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// How many files are listed. A folder that should have been ignored has more.
const FILES: usize = 1000;
/// How much of one file's patch is sent.
const PATCH: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Added,
    Changed,
    Deleted,
    Renamed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Changed {
    pub path: String,
    /// What it was called, if it is renamed.
    pub was: Option<String>,
    pub how: How,
    pub added: u32,
    pub removed: u32,
    /// There are no lines to show.
    pub binary: bool,
    /// Another one means that it was written since.
    pub stamp: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Changes {
    /// The commit everything is compared with.
    pub base: String,
    pub files: Vec<Changed>,
    /// How many more there are.
    pub more: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Patch {
    /// As git writes it, without the lines before the first hunk.
    pub text: String,
    /// It goes on, and the rest is not sent.
    pub cut: bool,
}

/// An index with the new files in it, for git to compare with. The copy's own is the
/// agent's, which may be using it.
struct Index(PathBuf);

impl Index {
    fn over(at: &Path) -> Result<Index, String> {
        let own = PathBuf::from(git(at, &["rev-parse", "--path-format=absolute", "--git-path", "index"])?);
        let index = Index(std::env::temp_dir().join(format!("cowork-index-{}", ulid::Ulid::generate())));
        if own.exists() {
            std::fs::copy(&own, &index.0).map_err(|e| format!("The changes could not be compared: {e}"))?;
        }
        // Not a whole repository in a folder of its own, which git refuses to add.
        let new = raw(at, &index, &["ls-files", "--others", "--exclude-standard", "-z"])?;
        let new: Vec<&str> = new.split('\0').filter(|p| !p.is_empty() && !p.ends_with('/')).collect();
        if !new.is_empty() {
            let mut add = command(at, &["--literal-pathspecs", "add", "--intent-to-add", "--pathspec-from-file=-", "--pathspec-file-nul"]);
            let failed = |e: std::io::Error| format!("git could not be started: {e}");
            let mut child = add.env("GIT_INDEX_FILE", &index.0).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null())
                .spawn().map_err(failed)?;
            // One that vanished meanwhile makes git refuse, and the others are then missing
            // until the next look.
            let _ = child.stdin.take().map(|mut to| to.write_all(new.join("\0").as_bytes()));
            child.wait().map_err(failed)?;
        }
        Ok(index)
    }
}

impl Drop for Index {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn raw(at: &Path, index: &Index, args: &[&str]) -> Result<String, String> {
    let out = command(at, args).env("GIT_INDEX_FILE", &index.0).output().map_err(|e| format!("git could not be started: {e}"))?;
    if !out.status.success() {
        return Err(crate::gh::redact(String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// What is compared, and where.
struct Between {
    at: PathBuf,
    base: String,
    /// The branch, when there is no copy to look into.
    tip: Option<String>,
}

fn between(copy: &Copy) -> Result<Between, String> {
    let here = Path::new(&copy.path).join(".git").exists();
    let at = PathBuf::from(if here { &copy.path } else { &copy.project });
    let tip = (!here).then(|| format!("refs/heads/{}", copy.branch));
    let end = tip.as_deref().unwrap_or("HEAD");
    if !known(&at, end) {
        return Err(format!("Its copy and its branch {} are gone, so there is nothing to compare.", copy.branch));
    }
    // One that went on with a branch that was there has none written down.
    let start = copy.base.clone().filter(|b| known(&at, b))
        .or_else(|| main_branch(&at).map(|(remote, branch)| format!("refs/remotes/{remote}/{branch}")))
        .unwrap_or_else(|| end.to_string());
    let base = git(&at, &["merge-base", &start, end]).map_err(|_| "Its branch has nothing in common with where it started.".to_string())?;
    Ok(Between { at, base, tip })
}

fn diff(b: &Between, index: &Index, how: &[&str], paths: &[&str]) -> Result<String, String> {
    let mut args = vec!["--literal-pathspecs", "diff", "--no-color", "--no-ext-diff", "--no-textconv", "--find-renames"];
    args.extend(how);
    args.push(&b.base);
    args.extend(b.tip.as_deref());
    args.push("--");
    args.extend(paths);
    raw(&b.at, index, &args)
}

pub fn changes(copy: &Copy) -> Result<Changes, String> {
    let b = between(copy)?;
    let index = Index::over(&b.at)?;
    let sizes = sizes(&diff(&b, &index, &["--numstat", "-z"], &[])?);
    let mut files = names(&diff(&b, &index, &["--name-status", "-z"], &[])?);
    let more = files.len().saturating_sub(FILES);
    files.truncate(FILES);
    for f in &mut files {
        match sizes.get(&f.path) {
            Some(Some((added, removed))) => (f.added, f.removed) = (*added, *removed),
            Some(None) => f.binary = true,
            None => {}
        }
        if b.tip.is_none() {
            f.stamp = std::fs::symlink_metadata(b.at.join(&f.path)).and_then(|m| m.modified()).ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
        }
    }
    Ok(Changes { base: b.base, files, more })
}

/// The lines of one of [`changes`], by the names it has there.
pub fn patch(copy: &Copy, path: &str, was: Option<&str>) -> Result<Patch, String> {
    let b = between(copy)?;
    let index = Index::over(&b.at)?;
    let paths: Vec<&str> = std::iter::once(path).chain(was).collect();
    let text = diff(&b, &index, &["--patch", "--unified=3"], &paths)?;
    // What is before the first hunk is in the list already.
    let from = if text.starts_with("@@") { 0 } else { text.find("\n@@").map_or(text.len(), |at| at + 1) };
    let text = &text[from..];
    if text.len() <= PATCH {
        return Ok(Patch { text: text.to_string(), cut: false });
    }
    let end = text.as_bytes()[..PATCH].iter().rposition(|c| *c == b'\n').map_or(0, |at| at + 1);
    Ok(Patch { text: text[..end].to_string(), cut: true })
}

/// `--name-status -z`: a letter and a name, or a letter with a number and two names.
fn names(text: &str) -> Vec<Changed> {
    let mut parts = text.split('\0').filter(|p| !p.is_empty());
    let mut files = Vec::new();
    while let Some(mark) = parts.next() {
        let Some(first) = parts.next() else { break };
        let (how, was) = match mark.as_bytes()[0] {
            b'A' => (How::Added, None),
            b'D' => (How::Deleted, None),
            b'R' => (How::Renamed, Some(first.to_string())),
            _ => (How::Changed, None),
        };
        let path = if was.is_some() { parts.next().unwrap_or(first) } else { first };
        files.push(Changed { path: path.to_string(), was, how, added: 0, removed: 0, binary: false, stamp: 0 });
    }
    files
}

/// `--numstat -z`: two numbers and a name, or two numbers and nothing, with both names
/// after it. `None` for what has no lines.
fn sizes(text: &str) -> HashMap<String, Option<(u32, u32)>> {
    let mut parts = text.split('\0');
    let mut sizes = HashMap::new();
    while let Some(line) = parts.next() {
        let mut columns = line.splitn(3, '\t');
        let (Some(added), Some(removed), Some(name)) = (columns.next(), columns.next(), columns.next()) else { continue };
        let path = if name.is_empty() { parts.nth(1).unwrap_or_default() } else { name };
        sizes.insert(path.to_string(), added.parse().ok().zip(removed.parse().ok()));
    }
    sizes
}

#[cfg(test)]
mod tests {
    use super::super::copy::{look, make, plan, remove, tests::{commit, project, run}};
    use super::*;

    fn task() -> (tempfile::TempDir, Copy, PathBuf) {
        let (dir, shop) = project();
        let server = dir.path().join("server");
        std::fs::write(server.join("long.txt"), (0..40).map(|n| format!("line {n}\n")).collect::<String>()).unwrap();
        std::fs::write(server.join("old.txt"), "going\n").unwrap();
        commit(&server, "more");
        let mut copy = plan(&shop, None, "Fix the cart", "01ABCDEF", &[]).unwrap();
        make(&mut copy, &[]).unwrap();
        let at = PathBuf::from(&copy.path);
        (dir, copy, at)
    }

    fn told(c: &Changes) -> Vec<(&str, How, u32, u32)> {
        c.files.iter().map(|f| (f.path.as_str(), f.how, f.added, f.removed)).collect()
    }

    #[test]
    fn what_is_committed_and_what_is_not_are_one_answer() {
        let (dir, copy, at) = task();
        assert_eq!(changes(&copy).unwrap().files, []);
        std::fs::write(at.join("api/a.txt"), "a\nb\n").unwrap();
        run(&at, &["mv", "long.txt", "longer.txt"]);
        commit(&at, "one");
        std::fs::write(at.join("api/a.txt"), "a\nb\nc\n").unwrap();
        std::fs::remove_file(at.join("old.txt")).unwrap();
        std::fs::write(at.join("новый файл.txt"), "x\ny\n").unwrap();
        std::fs::write(at.join("picture.png"), [0u8, 1, 2, 0]).unwrap();
        // What the project moves on to meanwhile is not the task's doing.
        std::fs::write(dir.path().join("server/theirs.txt"), "t").unwrap();
        commit(&dir.path().join("server"), "theirs");
        run(&at, &["fetch", "-q", "origin"]);

        let index = std::fs::read(git(&at, &["rev-parse", "--path-format=absolute", "--git-path", "index"]).unwrap()).unwrap();
        let c = changes(&copy).unwrap();
        assert_eq!(told(&c), [
            ("api/a.txt", How::Changed, 2, 0), ("longer.txt", How::Renamed, 0, 0), ("old.txt", How::Deleted, 0, 1),
            ("picture.png", How::Added, 0, 0), ("новый файл.txt", How::Added, 2, 0),
        ]);
        assert_eq!(c.files[1].was.as_deref(), Some("long.txt"));
        assert_eq!(c.files.iter().map(|f| f.binary).collect::<Vec<_>>(), [false, false, false, true, false]);
        assert!(c.files[0].stamp > 0);
        assert_eq!(patch(&copy, "api/a.txt", None).unwrap(), Patch { text: "@@ -1 +1,3 @@\n a\n+b\n+c\n".into(), cut: false });
        assert_eq!(patch(&copy, "новый файл.txt", None).unwrap().text, "@@ -0,0 +1,2 @@\n+x\n+y\n");
        assert_eq!(patch(&copy, "longer.txt", Some("long.txt")).unwrap().text, "", "only its name");
        let after = std::fs::read(git(&at, &["rev-parse", "--path-format=absolute", "--git-path", "index"]).unwrap()).unwrap();
        assert!(index == after, "the agent's own index is as it was");
        assert_eq!(look(&copy).unwrap().uncommitted, 4);
    }

    #[test]
    fn a_task_that_is_done_shows_what_its_branch_holds() {
        let (_dir, mut copy, at) = task();
        std::fs::write(at.join("api/a.txt"), "b\n").unwrap();
        commit(&at, "one");
        remove(&copy).unwrap();
        assert_eq!(told(&changes(&copy).unwrap()), [("api/a.txt", How::Changed, 1, 1)]);
        assert!(patch(&copy, "api/a.txt", None).unwrap().text.contains("-a\n+b"));
        copy.branch = "gone".into();
        assert!(changes(&copy).unwrap_err().contains("gone"));
    }

    #[test]
    fn a_repository_inside_and_a_path_outside_are_no_way_out() {
        let (_dir, copy, at) = task();
        std::fs::create_dir(at.join("inner")).unwrap();
        run(&at.join("inner"), &["init", "-q"]);
        std::fs::write(at.join("inner/b.txt"), "b").unwrap();
        std::fs::write(at.join("c.txt"), "c\n").unwrap();
        assert_eq!(told(&changes(&copy).unwrap()), [("c.txt", How::Added, 1, 0)]);
        assert!(patch(&copy, "../../shop/api/a.txt", None).is_err());
        // A name, and not a pattern.
        assert_eq!(patch(&copy, "*.txt", None).unwrap().text, "");
    }

    #[test]
    fn a_long_patch_ends_at_a_line() {
        let (_dir, copy, at) = task();
        std::fs::write(at.join("big.txt"), "я нечто длинное\n".repeat(20_000)).unwrap();
        let p = patch(&copy, "big.txt", None).unwrap();
        assert!(p.cut && p.text.len() <= PATCH && p.text.ends_with("длинное\n"));
    }
}
