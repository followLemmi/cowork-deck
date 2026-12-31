//! What an agent may do in a task: whatever it needs in the task's own copy, and
//! nothing beyond it unasked (ADR-0027).
//!
//! Like the rules of a [`chat`](super::chat), these are kept here and not asked of the
//! model. Unlike them they are no fence. A command can do whatever the person could,
//! and one that hides what it does in a script is not seen through. What is recognised
//! is how an agent goes about these things when it hides nothing. So reading a command
//! wrongly is to end in asking once too often.

use super::chat::{self, Verdict};
use crate::work::rules::Approval;
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

const OUTSIDE: &str = "This file is outside the task's own copy of the project.";
pub(super) const SERVICE: &str = "This uses a connected service.";
const UNKNOWN: &str = "cowork-deck does not know what this does.";
const NO_COPIES: &str = "This task has its own copy of the project already, and everybody in it works there. \
    Do this without another worktree.";

const EDIT: &str = "This changes files in the task's copy.";
const COMMAND: &str = "This command may change something.";

/// `copy` is the root of the task's copy. With `asks` the person sees every change
/// before it is made, there as well.
pub fn may(tool: &str, input: &Value, copy: &Path, asks: bool) -> Verdict {
    match free(tool, input, copy) {
        Verdict::Yes if asks && EDITS.contains(&tool) => Verdict::Ask(EDIT),
        Verdict::Yes if asks && matches!(tool, "Bash" | "Monitor") && !input["command"].as_str().is_some_and(chat::only_reads) => Verdict::Ask(COMMAND),
        verdict => verdict,
    }
}

/// The tools that write files.
pub const EDITS: &[&str] = &["Edit", "MultiEdit", "Write", "NotebookEdit"];

fn free(tool: &str, input: &Value, copy: &Path) -> Verdict {
    match tool {
        // Several files in one edit.
        "Edit" if input["paths"].is_array() => {
            let paths: Vec<_> = input["paths"].as_array().into_iter().flatten().map(|p| p.as_str()).collect();
            let all = !paths.is_empty() && paths.iter().all(|p| p.is_some_and(|p| ours(Path::new(p), copy)));
            if all { Verdict::Yes } else { Verdict::Ask(OUTSIDE) }
        }
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
            let path = ["file_path", "notebook_path"].iter().find_map(|k| input[k].as_str());
            match path {
                Some(path) if ours(Path::new(path), copy) => Verdict::Yes,
                _ => Verdict::Ask(OUTSIDE),
            }
        }
        "Bash" | "Monitor" => match input["command"].as_str() {
            Some(line) => beyond(line, copy).map_or(Verdict::Yes, Verdict::Ask),
            None => Verdict::Ask(UNKNOWN),
        },
        "Agent" | "Task" if !input["isolation"].is_null() => Verdict::No(NO_COPIES),
        "EnterWorktree" => Verdict::No(NO_COPIES),
        "Agent" | "Task" | "Skill" | "KillShell" | "KillBash" | "TaskStop" => Verdict::Yes,
        _ if super::pool::TOOLS.contains(&tool) => Verdict::Yes,
        // One a person wrote down, and nothing of the agent's in it.
        super::acting::RUN => Verdict::Yes,
        _ if tool.starts_with("mcp__") => match chat::may(tool, input) {
            Verdict::Yes => Verdict::Yes,
            Verdict::Ask(why @ (super::spawn::PLAN | super::tracker::CHANGE)) => Verdict::Ask(why),
            _ => Verdict::Ask(SERVICE),
        },
        _ => match chat::may(tool, input) {
            Verdict::No(_) => Verdict::Ask(UNKNOWN),
            // What it may write there it may read. A runtime would ask about `/tmp`.
            Verdict::Fine if read_path(tool, input).is_some_and(|p| ours(Path::new(p), copy)) => Verdict::Yes,
            verdict => verdict,
        },
    }
}

/// Where a tool that reads files reads, if it says so.
pub(super) fn read_path<'a>(tool: &str, input: &'a Value) -> Option<&'a str> {
    match tool {
        "Read" | "NotebookRead" => ["file_path", "notebook_path"].iter().find_map(|k| input[k].as_str()),
        "Glob" | "Grep" | "LS" => input["path"].as_str(),
        _ => None,
    }
}

/// Whether a file is in the copy, or is one nobody will miss.
fn ours(path: &Path, copy: &Path) -> bool {
    let path = if path.is_absolute() { path.to_path_buf() } else { copy.join(path) };
    let (path, copy) = (real(&path), real(copy));
    if path.starts_with(&copy) {
        // What is in `.git` decides what git runs, for the project as well.
        return path.strip_prefix(&copy).is_ok_and(|p| p.components().next() != Some(Component::Normal(".git".as_ref())));
    }
    path.starts_with(real(&std::env::temp_dir())) || path.starts_with(real(Path::new("/tmp")))
}

/// Where a path really is, whether or not there is anything there yet.
pub(super) fn real(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                // What a link leads to has a parent of its own.
                plain = plain.canonicalize().unwrap_or(plain);
                plain.pop();
            }
            Component::CurDir => {}
            part => plain.push(part),
        }
    }
    let there = plain.ancestors().find_map(|a| Some((a.canonicalize().ok()?, plain.strip_prefix(a).ok()?)));
    match there {
        Some((there, rest)) if rest.as_os_str().is_empty() => there,
        Some((there, rest)) => there.join(rest),
        None => plain,
    }
}

pub(super) const PUSH: &str = "This sends commits to a server.";
pub(super) const PULL: &str = "This opens or changes a pull request.";
pub(super) const MERGE: &str = "This merges a pull request.";
pub(super) const SERVER: &str = "This changes something on a server.";
pub(super) const SHARED: &str = "This changes the project's repository, not only the task's copy.";
pub(super) const CONTAINER: &str = "This works with containers.";
pub(super) const ADMIN: &str = "This reaches beyond the project, into the machine.";
pub(super) const DATABASE: &str = "This may change a database.";
const PUBLISH: &str = "This publishes something.";
/// In the project's own folder, where a person may have been at work.
pub(super) const LOSES: &str = "This throws away changes that are saved nowhere else.";
const DELETES: &str = "This deletes something outside the task's own copy.";

/// Whether a command merges a pull request, as far as it shows.
pub fn merges(line: &str) -> bool {
    simple(line).iter().any(|words| asks(words, Path::new("/")) == Some(MERGE))
}

/// Which of a project's approvals a reason to ask is, if it is one. The project's
/// rules may let it go ahead.
pub fn approval(why: &str) -> Option<Approval> {
    Some(match why {
        PUSH => Approval::Push,
        PULL => Approval::PullRequest,
        MERGE => Approval::Merge,
        DATABASE => Approval::Database,
        CONTAINER | super::containers::ASK => Approval::Containers,
        _ => return None,
    })
}

/// Why this command line needs a person, if it does.
fn beyond(line: &str, copy: &Path) -> Option<&'static str> {
    if chat::only_reads(line) {
        return None;
    }
    simple(line).iter().find_map(|words| asks(words, copy))
}

/// Whatever in a line looks like a command, as its words. Quotes are looked into,
/// since `sh -c "git push"` pushes, and so are substitutions. The text of a file that is
/// written in the line is no command.
pub(super) fn simple(line: &str) -> Vec<Vec<&str>> {
    let mut all = Vec::new();
    let lines: Vec<&str> = line.split_inclusive('\n').collect();
    let mut at = 0;
    while let Some(line) = lines.get(at) {
        at += 1;
        if let Some(end) = written(line) {
            // One that does not end is read as commands.
            if let Some(n) = lines[at..].iter().position(|l| l.trim_end_matches('\n') == end) {
                at += n + 1;
            }
        }
        for part in line.split(|c| ";|&(){}`\n".contains(c)) {
            // As it stands, and what is in each quote for itself.
            let quoted = part.split(['"', '\'']).skip(1);
            for text in std::iter::once(part).chain(quoted) {
                let words: Vec<&str> = text.split_whitespace().map(|w| w.trim_matches(['"', '\''])).filter(|w| !w.is_empty()).collect();
                if !words.is_empty() {
                    all.push(words);
                }
            }
        }
    }
    all
}

/// The word that ends the text beginning after this line, as in `cat > a.js <<'EOF'`, if
/// all that is done with the text is to write it down. The word is to be quoted: in the
/// text of one that is not, a shell looks for commands.
fn written(line: &str) -> Option<&str> {
    let (before, after) = line.split_once("<<")?;
    let after = after.trim_start_matches(' ');
    let quote = after.chars().next().filter(|c| ['"', '\''].contains(c))?;
    let (end, rest) = after[1..].split_once(quote)?;
    let mut words = before.rsplit(|c| ";|&(){}`".contains(c)).next()?.split_whitespace();
    let writes = matches!(words.next(), Some("cat" | "tee"));
    // Nothing else is given it: no pipe, no substitution, no second text.
    let alone = !before.contains(['`', '(', '"', '\'']) && !rest.contains(['|', '<', '`', '(']);
    (writes && alone && !end.is_empty() && (before.contains('>') || before.contains("tee "))).then_some(end)
}

pub(super) fn asks(words: &[&str], copy: &Path) -> Option<&'static str> {
    // What only runs another command, and variables set for it.
    const CARRIERS: &[&str] = &["env", "time", "nohup", "exec", "xargs", "nice", "command", "timeout", "then", "do", "else", "!", "if", "while"];
    let mut words = words;
    loop {
        let (first, rest) = words.split_first()?;
        let carried = CARRIERS.contains(first)
            || first.split_once('=').is_some_and(|(name, _)| name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        if !carried {
            break;
        }
        // `timeout 30 git push`, `xargs -n 1 git push`.
        words = rest;
        while words.first().is_some_and(|w| w.starts_with('-') || w.starts_with(|c: char| c.is_ascii_digit())) {
            words = &words[1..];
        }
    }
    let (program, args) = words.split_first()?;
    let program = program.rsplit('/').next()?;
    let what = args.iter().find(|a| !a.starts_with('-')).copied().unwrap_or("");
    let has = |any: &[&str]| args.iter().any(|a| any.contains(a));
    // These only name it: `git diff --name-only | grep migration`.
    const NAMING: &[&str] = &["git", "gh", "grep", "rg", "ls", "cat", "head", "tail", "sed", "wc", "echo", "find", "cd", "mkdir"];
    if !NAMING.contains(&program) && words.iter().any(|w| !w.contains('/') && w.to_ascii_lowercase().contains("migrat")) {
        return Some(DATABASE);
    }
    match program {
        "git" => git(args),
        "gh" | "glab" => {
            let reads = matches!(args, ["pr" | "mr" | "issue" | "run" | "repo" | "release" | "workflow" | "search" | "auth",
                "view" | "list" | "diff" | "checks" | "status" | "watch" | "prs" | "issues" | "code", ..] | ["status" | "--version", ..]);
            match args {
                // A word in the text of a script: `run(['gh', 'pr', …])`.
                [] => None,
                _ if reads => None,
                ["pr" | "mr", "create" | "ready" | "edit" | "reopen", ..] => Some(PULL),
                ["pr" | "mr", "merge", ..] => Some(MERGE),
                _ => Some(SERVER),
            }
        }
        "docker" | "podman" | "nerdctl" | "docker-compose" | "podman-compose" => {
            (!["ps", "images", "logs", "version", "info"].contains(&what)).then_some(CONTAINER)
        }
        "kubectl" | "helm" | "terraform" | "tofu" | "pulumi" | "ansible" | "ansible-playbook" | "aws" | "gcloud" | "az"
        | "vercel" | "netlify" | "fly" | "flyctl" | "heroku" | "railway" | "wrangler" | "supabase" | "firebase" | "ssh"
        | "scp" | "sftp" | "rsync" => Some(SERVER),
        "sudo" | "su" | "doas" | "pkexec" | "systemctl" | "launchctl" | "crontab" | "shutdown" | "reboot" | "killall"
        | "pkill" | "apt" | "apt-get" | "dnf" | "pacman" | "brew" => Some(ADMIN),
        "psql" | "mysql" | "mongosh" | "mongo" | "redis-cli" | "alembic" | "flyway" | "liquibase" | "dbmate" => Some(DATABASE),
        "npm" | "pnpm" | "yarn" | "bun" | "cargo" | "gem" | "poetry" | "uv" | "twine" | "mvn" | "gradle" | "gradlew" | "dotnet"
            if has(&["publish", "upload", "deploy", "unpublish", "yank", "push"]) => Some(PUBLISH),
        "curl" | "wget" | "http" | "https" => {
            let sends = args.iter().any(|a| {
                ["--data", "--form", "--upload-file", "--json", "--post", "--method", "--request"].iter().any(|f| a.starts_with(f))
                    || (a.starts_with('-') && !a.starts_with("--") && a.contains(['d', 'F', 'T', 'X']))
                    || ["POST", "PUT", "PATCH", "DELETE"].contains(a)
            });
            let here = args.iter().any(|a| a.contains("localhost") || a.contains("127.0.0.1"));
            (sends && !here).then_some(SERVER)
        }
        "rm" | "rmdir" | "unlink" | "shred" => {
            let outside = args.iter().filter(|a| !a.starts_with('-')).any(|a| {
                a.starts_with(['~', '$']) || a.split('/').any(|p| p == "..") || (a.starts_with('/') && !ours(Path::new(a), copy))
            });
            outside.then_some(DELETES)
        }
        _ => None,
    }
}

fn git(mut args: &[&str]) -> Option<&'static str> {
    loop {
        args = match args {
            ["-C" | "-c" | "--git-dir" | "--work-tree", _, rest @ ..] => rest,
            [option, rest @ ..] if option.starts_with('-') => rest,
            _ => break,
        };
    }
    let (what, args) = args.split_first()?;
    let has = |any: &[&str]| args.iter().any(|a| any.contains(a));
    match *what {
        "push" | "send-email" | "send-pack" => Some(PUSH),
        "lfs" if has(&["push"]) => Some(PUSH),
        "worktree" | "remote" if args.first().is_some_and(|a| !["list", "-v", "get-url", "show"].contains(a)) => Some(SHARED),
        // The project's branches are the copy's too.
        "branch" if has(&["-D", "-d", "--delete", "-f", "--force", "-M"]) => Some(SHARED),
        "config" if !has(&["--get", "--list", "-l", "get", "list"]) => Some(SHARED),
        "update-ref" | "filter-branch" | "filter-repo" | "gc" | "prune" => Some(SHARED),
        "reflog" if has(&["expire", "delete", "drop"]) => Some(SHARED),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(line: &str) -> Option<&'static str> {
        beyond(line, Path::new("/w/shop-tasks/fix"))
    }

    #[test]
    fn its_own_work_is_not_asked_about() {
        for l in [
            "npm test", "cargo build 2>&1 | tail -20", "git add -A && git commit -m 'Push the button'", "git branch -m better",
            "git rebase origin/dev", "rm -rf node_modules dist", "rm /w/shop-tasks/fix/a", "rm -f /tmp/x", "echo a > b", "mkdir -p a/b",
            "grep -rn migrate src", "cat db/migrations/1.sql", "gh pr view 5", "gh run list", "curl -s https://example.com",
            "curl -X POST -d a=1 http://localhost:3000/x", "npm install aws-sdk", "cargo test ssh", "docker ps", "git config --get user.name",
            "for f in a b; do sed -i s/a/b/ $f; done", "npm run dev &", "git fetch origin", "git worktree list", "node -e 'x()'", "git reflog --date=iso", "git diff --name-only | grep migration",
        ] {
            assert_eq!(line(l), None, "{l}");
        }
    }

    #[test]
    fn what_leaves_the_copy_is() {
        for (l, why) in [
            ("git push", PUSH), ("git -C /w/shop push origin x", PUSH), ("npm test && git push -u origin x", PUSH),
            ("sh -c \"git push\"", PUSH), ("echo $(git push)", PUSH), ("X=1 timeout 30 git push", PUSH), ("ls\ngit push", PUSH),
            ("/usr/bin/git push", PUSH), ("if true; then git push; fi", PUSH), ("git -c a=b push", PUSH),
            ("git worktree add ../x", SHARED), ("git branch -D dev", SHARED), ("git remote set-url origin x", SHARED), ("git config user.name x", SHARED),
            ("gh pr create --fill", PULL), ("gh pr merge 5", MERGE), ("gh api repos/x", SERVER), ("glab mr create", PULL),
            ("docker compose up -d", CONTAINER), ("docker run x", CONTAINER), ("sudo ls", ADMIN), ("pkill node", ADMIN),
            ("npx prisma migrate deploy", DATABASE), ("rails db:migrate", DATABASE), ("python manage.py migrate", DATABASE), ("psql -c x", DATABASE),
            ("npm publish", PUBLISH), ("cargo publish", PUBLISH), ("kubectl apply -f a", SERVER), ("ssh host ls", SERVER),
            ("curl -X POST https://example.com", SERVER), ("curl -sd a=1 https://example.com", SERVER),
            ("rm -rf ~/x", DELETES), ("rm -rf ../shop", DELETES), ("rm -rf /w/shop", DELETES), ("rm -r \"$HOME/x\"", DELETES),
            ("rm /w/shop-tasks/fixed/a", DELETES), ("find . | xargs rm -rf /w/shop", DELETES),
        ] {
            assert_eq!(line(l), Some(why), "{l}");
        }
    }

    #[test]
    fn the_text_of_a_file_is_no_command() {
        for l in [
            "cat > a.js <<'EOF'\nexec('docker', ['run'])\n.gh{gap:8px}\ngit push\nEOF\nnode a.js",
            "cd e2e; cat > a.ts << 'EOF'\npsql(`delete`)\nEOF\n", "cat >a <<\"END\"\ngit push\nEND", "tee a.md <<'EOF' >/dev/null\ngit push\nEOF",
        ] {
            assert_eq!(line(l), None, "{l}");
        }
        for l in [
            "cat > a <<'EOF'\nx\nEOF\ngit push", "cat > a <<EOF\n$(git push)\nEOF", "sh <<'EOF'\ngit push\nEOF", "cat <<'EOF' | sh\ngit push\nEOF",
            "cat > a <<'EOF'\ngit push", "sh -c \"$(cat <<'EOF'\ngit push\nEOF\n)\"", "ssh a; cat > >(sh) <<'EOF'\ngit push\nEOF", "cat > a <<'EOF' | sh\ngit push\nEOF",
            "cat > a <<'EOF' && git push\nx\nEOF",
        ] {
            assert!(line(l).is_some(), "{l}");
        }
    }

    #[test]
    fn it_writes_in_its_own_copy() {
        let dir = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
        let copy = dir.path().join("copy");
        std::fs::create_dir_all(copy.join("src")).unwrap();
        std::fs::create_dir(dir.path().join("shop")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("shop"), copy.join("link")).unwrap();
        let write = |path: &Path| may("Write", &json!({ "file_path": path }), &copy, false);
        for path in ["src/a.rs", "new/deep/a.rs", "src/../b"] {
            assert_eq!(write(&copy.join(path)), Verdict::Yes, "{path}");
        }
        assert_eq!(write(Path::new("src/a.rs")), Verdict::Yes);
        assert_eq!(write(&std::env::temp_dir().join("note.md")), Verdict::Yes);
        for path in ["../shop/a", "link/a", ".git", "src/../../shop/a", "link/../a"] {
            assert_eq!(write(&copy.join(path)), Verdict::Ask(OUTSIDE), "{path}");
        }
        assert_eq!(may("Edit", &json!({}), &copy, false), Verdict::Ask(OUTSIDE));
    }

    #[test]
    fn other_tools() {
        let may = |tool, input| may(tool, &input, Path::new("/w"), false);
        assert_eq!(may("Read", json!({})), Verdict::Fine);
        assert_eq!(may("Read", json!({ "file_path": "/tmp/shots/a.png" })), Verdict::Yes);
        assert_eq!(may("Read", json!({ "file_path": "/etc/hosts" })), Verdict::Fine);
        assert_eq!(may("Agent", json!({})), Verdict::Yes);
        assert!(matches!(may("Agent", json!({ "isolation": "worktree" })), Verdict::No(_)));
        assert!(matches!(may("EnterWorktree", json!({})), Verdict::No(_)));
        assert_eq!(may("mcp__jira__get", json!({})), Verdict::Ask(SERVICE));
        assert_eq!(may("mcp__cowork-memory__read_note", json!({})), Verdict::Yes);
        assert_eq!(may("CronCreate", json!({})), Verdict::Ask(UNKNOWN));
    }

    #[test]
    fn one_that_asks_puts_every_change_to_the_person() {
        let may = |tool, input| may(tool, &input, Path::new("/w"), true);
        assert_eq!(may("Edit", json!({ "file_path": "/w/a" })), Verdict::Ask(EDIT));
        assert_eq!(may("Edit", json!({ "paths": ["/w/a"] })), Verdict::Ask(EDIT));
        assert_eq!(may("Write", json!({ "file_path": "/etc/a" })), Verdict::Ask(OUTSIDE));
        assert_eq!(may("Bash", json!({ "command": "sed -i s/a/b/ x" })), Verdict::Ask(COMMAND));
        assert_eq!(may("Bash", json!({ "command": "git push" })), Verdict::Ask(PUSH));
        assert_eq!(may("Bash", json!({ "command": "git diff" })), Verdict::Yes);
        assert_eq!(may("Read", json!({ "file_path": "/w/a" })), Verdict::Yes);
    }
}
