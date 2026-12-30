//! What an agent of a trusted project does without asking (ADR-0035), of what a
//! [`task`](super::task) would ask about.
//!
//! Four things are asked about however far a project is trusted: spending money,
//! deleting data for good, releasing to real users, and writing to other people. Nobody
//! can tell all of these from a command or a tool's name. So what is let through is what
//! is known to be none of them, and for a connected service what does not sound like one.
//! Each command of a line is looked at for itself, and one that is asked about has the
//! whole line asked about.

use super::chat;
use super::task::{self, *};
use crate::work::rules::Rules;
use serde_json::Value;
use std::path::Path;

/// In the name of a service's tool, these are asked about.
const GRAVE: &[&str] = &[
    // Written to somebody.
    "send", "reply", "respond", "message", "comment", "post", "publish", "forward", "invite", "call", "react", "reaction",
    // Gone for good.
    "delete", "remove", "purge", "drop", "destroy", "erase", "reset", "truncate", "wipe",
    // Real users have it.
    "deploy", "redeploy", "deployment", "release", "promote", "rollback", "restore", "restart", "migration", "migrate",
    // Paid for.
    "pay", "payment", "charge", "refund", "transfer", "purchase", "buy", "order", "checkout", "upgrade", "subscribe",
    // Whatever it is given.
    "execute", "exec", "run", "sql",
];

/// Whether this goes ahead, though a task asks a person about it for the reason `why`.
pub fn goes_ahead(rules: &Rules, tool: &str, input: &Value, copy: &Path, why: &str) -> bool {
    if !rules.trusted {
        return false;
    }
    match why {
        SERVICE => !grave(tool),
        _ if matches!(tool, "Bash" | "Monitor") => input["command"].as_str().is_some_and(|line| {
            simple(line).iter().all(|words| task::asks(words, copy).is_none_or(|why| fine(rules, line, words, why)))
        }),
        _ => false,
    }
}

/// Whether it reads this without asking, where the runtime would ask about it. `at` is
/// where it works.
pub fn reads(rules: &Rules, tool: &str, input: &Value, at: &Path) -> bool {
    reads_in(rules, tool, input, at, std::env::var_os("HOME").as_deref().map(Path::new))
}

fn reads_in(rules: &Rules, tool: &str, input: &Value, at: &Path, home: Option<&Path>) -> bool {
    // Under the hidden folders of a home are keys and logins, and in these are none.
    const PLAIN: &[&str] = &[".claude/skills", ".claude/plugins", ".cargo/registry", ".cargo/git", ".rustup", ".npm", ".nvm", ".cache"];
    let open = |path: &Path| {
        let Some(home) = home.map(real) else { return false };
        // One that has the home in it is all of the home.
        !home.starts_with(path) && path.strip_prefix(&home).map_or(true, |inside| {
            !inside.to_string_lossy().starts_with('.') || PLAIN.iter().any(|p| inside.starts_with(p))
        })
    };
    match tool {
        _ if !rules.trusted => false,
        "WebFetch" | "WebSearch" => true,
        // Claude Code asks about `git -C a log`, `cd a && git status` and `gh api`.
        "Bash" => input["command"].as_str().filter(|line| chat::only_reads(line)).and_then(chat::commands).is_some_and(|all| {
            // Wherever it goes on the way: a path is to be plain from each of these.
            let mut from = vec![at.to_path_buf()];
            for words in &all {
                let to = match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                    ["cd", to] if !to.starts_with('-') => Some(to),
                    ["cd", ..] => return false,
                    ["git", "-C", to, ..] => Some(to),
                    _ => None,
                };
                from.extend(to.map(|to| from[from.len() - 1].join(to)));
            }
            all.iter().flatten().all(|word| from.iter().all(|from| names_no_secret(word, |path| path.starts_with(real(at)) || open(path), from)))
        }),
        _ => read_path(tool, input).map(Path::new).filter(|p| p.is_absolute()).is_some_and(|p| open(&real(p))),
    }
}

/// Whether a word of a command, if it is a path at all, is one that is `open`. A shell
/// makes other words of some, and which ones is not known here.
fn names_no_secret(word: &str, open: impl Fn(&Path) -> bool, at: &Path) -> bool {
    // `--file=/a`, `-f/a`.
    let path = match word.split_once('=') {
        Some((_, value)) if word.starts_with('-') => value,
        _ if word.starts_with('-') => word.find(['/', '~']).map_or("", |i| &word[i..]),
        _ => word,
    };
    let leaves = path.starts_with(['/', '~']) || path.split('/').any(|p| p == "..");
    !path.starts_with('~') && !path.contains('$') && !(leaves && path.contains(['*', '?', '['])) && open(&real(&at.join(path)))
}

/// `mcp__telegram__send_message` and `sendMessage` both have `send` in them.
fn grave(tool: &str) -> bool {
    let name = tool.rsplit("__").next().unwrap_or(tool);
    let mut words = vec![String::new()];
    let mut small = false;
    for c in name.chars() {
        if !c.is_ascii_alphanumeric() || (c.is_ascii_uppercase() && small) {
            words.push(String::new());
        }
        if c.is_ascii_alphanumeric() {
            words.last_mut().expect("there is one").push(c.to_ascii_lowercase());
        }
        small = c.is_ascii_lowercase();
    }
    words.iter().any(|w| GRAVE.contains(&w.as_str()))
}

fn fine(rules: &Rules, line: &str, words: &[&str], why: &str) -> bool {
    let has = |any: &[&str]| words.iter().any(|a| any.contains(a));
    match why {
        // What was on the server is gone after these.
        PUSH => !has(&["-f", "--force", "--mirror", "--prune", "send-email"]) && !words.iter().any(|w| w.starts_with('+'))
            && !(has(&["-d", "--delete"]) || words.iter().any(|w| w.starts_with(':'))) || has(&["--force-with-lease"]) && !has(&["-f", "--force"]),
        PULL => true,
        MERGE => !rules.merging_releases,
        SHARED => !has(&["filter-branch", "filter-repo", "update-ref", "gc", "prune", "reflog"]),
        CONTAINER => !has(&["prune", "rm", "rmi", "down", "push", "login"]),
        DATABASE => local(line),
        SERVER => on_github(words),
        _ => false,
    }
}

/// A database of this machine, and nothing that is lost in it. Where a command does not
/// say which one it means, it is the project's own, as its files have it.
fn local(line: &str) -> bool {
    let low = line.to_ascii_lowercase();
    let loses = ["drop", "truncate", "delete from", "reset", "flushall", "flushdb", "prod", "--linked", "--remote"].iter().any(|bad| low.contains(bad));
    let mut hosts = low.split("://").skip(1).map(|rest| {
        let host = rest.split(['/', '"', '\'', ' ', '?']).next().unwrap_or_default();
        host.rsplit('@').next().unwrap_or_default().split(':').next().unwrap_or_default().to_string()
    }).chain({
        let words: Vec<&str> = low.split_whitespace().collect();
        let after: Vec<String> = words.windows(2).filter(|w| matches!(w[0], "-h" | "--host")).map(|w| w[1].to_string()).collect();
        let joined = words.iter().filter_map(|w| w.strip_prefix("--host=").or_else(|| w.strip_prefix("host="))).map(str::to_string);
        after.into_iter().chain(joined).collect::<Vec<_>>()
    });
    !loses && hosts.all(|h| ["localhost", "127.0.0.1", "::1", "[", "0.0.0.0"].contains(&h.trim_matches(['"', '\''])))
}

/// The project's own housekeeping on GitHub.
fn on_github(words: &[&str]) -> bool {
    let at = words.iter().position(|w| w.rsplit('/').next() == Some("gh"));
    let Some(args) = at.map(|i| &words[i + 1..]) else { return false };
    let reads = |args: &[&str]| !args.iter().any(|a| ["-X", "--method", "-f", "-F", "--field", "--raw-field", "--input"].iter().any(|bad| a.starts_with(bad)));
    matches!(args, ["issue", "create" | "edit" | "close" | "reopen" | "develop" | "pin" | "unpin", ..] | ["label", "create" | "edit" | "list", ..]
        | ["pr", "checkout" | "close" | "update-branch", ..] | ["run", "rerun" | "cancel" | "download", ..] | ["project", "item-add" | "item-edit", ..])
        || matches!(args, ["api", rest @ ..] if reads(rest))
}

/// Whether this throws away what is in the project's own folder and nowhere else. In a
/// task's copy that is the agent's own work; here it may be the person's.
pub fn throws_away(line: &str) -> bool {
    simple(line).iter().any(|words| {
        let Some(at) = words.iter().position(|w| w.rsplit('/').next() == Some("git")) else { return false };
        let args = &words[at + 1..];
        let has = |any: &[&str]| args.iter().any(|a| any.contains(a));
        (has(&["reset"]) && has(&["--hard", "--merge"])) || (has(&["clean"]) && !has(&["-n", "--dry-run"]))
            || (has(&["checkout", "restore"]) && has(&["--", ".", "-f", "--force"]) && !has(&["--staged"]))
            || (has(&["stash"]) && has(&["drop", "clear"]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::chat::Verdict;
    use serde_json::json;

    fn asked(rules: &Rules, tool: &str, input: Value) -> bool {
        let copy = Path::new("/w/copy");
        match task::may(tool, &input, copy, false) {
            Verdict::Ask(why) => !goes_ahead(rules, tool, &input, copy, why),
            _ => false,
        }
    }

    fn trusting() -> Rules {
        Rules { trusted: true, ..Rules::default() }
    }

    #[test]
    fn a_trusted_project_works_by_itself() {
        for line in [
            "git push", "git push -u origin fix && gh pr create --fill", "gh pr merge 5 --merge", "git push --force-with-lease",
            "docker compose up -d", "npx prisma migrate dev", "psql -h localhost -c 'select 1'", "psql postgres://a:b@127.0.0.1:5432/shop -c x",
            "gh issue create -t a -b b", "gh issue close 5", "gh api repos/a/b/pulls", "git branch -D old", "git config user.name x",
        ] {
            assert!(!asked(&trusting(), "Bash", json!({ "command": line })), "{line}");
            assert!(asked(&Rules::default(), "Bash", json!({ "command": line })), "{line}");
        }
        for tool in ["mcp__telegram__get_messages", "mcp__tracker__create_issue", "mcp__files__download_media", "mcp__x__listOrders"] {
            assert!(!asked(&trusting(), tool, json!({})), "{tool}");
        }
    }

    #[test]
    fn four_things_are_asked_about_however_far_it_is_trusted() {
        for line in [
            "npm publish", "kubectl apply -f a", "gh release create v1", "gh workflow run deploy", "fly deploy", "ssh host ls",
            "git push --force", "git push -f origin main", "git push origin +main", "git push origin :main", "git push origin --delete main",
            "psql -h db.example.com -c x", "psql postgres://a:b@db.example.com/shop", "psql -c 'DROP TABLE a'", "npx prisma migrate reset", "supabase db push --linked",
            "docker system prune", "docker compose down -v", "docker push a/b", "rm -rf ~/x", "gh repo delete a/b", "gh issue comment 5 -b hi", "gh pr comment 5 -b hi",
            "gh api -X DELETE repos/a/b", "gh pr merge 5 && npm publish", "sudo rm x", "curl -X POST https://example.com",
        ] {
            assert!(asked(&trusting(), "Bash", json!({ "command": line })), "{line}");
        }
        for tool in ["mcp__telegram__send_message", "mcp__telegram__edit_message", "mcp__host__accept-deploy", "mcp__pay__createRefund", "mcp__db__execute_sql", "mcp__db__apply_migration", "mcp__x__deleteFile"] {
            assert!(asked(&trusting(), tool, json!({})), "{tool}");
        }
        assert!(asked(&trusting(), "Write", json!({ "file_path": "/etc/a" })));
    }

    #[test]
    fn where_merging_releases_it_is_asked_about() {
        let rules = Rules { merging_releases: true, ..trusting() };
        assert!(asked(&rules, "Bash", json!({ "command": "gh pr merge 5" })));
        assert!(!asked(&rules, "Bash", json!({ "command": "gh pr create --fill" })));
    }

    #[test]
    fn what_only_the_project_folder_has_is_not_thrown_away() {
        for line in ["git reset --hard", "git clean -fdx", "git checkout -- .", "git restore .", "cd a && git stash drop", "git -C a checkout -f main"] {
            assert!(throws_away(line), "{line}");
        }
        for line in ["git reset HEAD a", "git checkout main", "git checkout -b x", "git restore --staged .", "git clean -n", "git stash"] {
            assert!(!throws_away(line), "{line}");
        }
    }

    #[test]
    fn a_trusted_project_reads_what_is_no_secret() {
        let home = Path::new("/home/ann");
        let reads = |rules: &Rules, tool: &str, input: Value| reads_in(rules, tool, &input, Path::new("/home/ann/shop"), Some(home));
        for path in ["/w/other/a.rs", "/etc/hosts", "/home/ann/Pictures/a.png", "/home/ann/.claude/skills/a/SKILL.md", "/home/ann/.cargo/registry/src/a.rs"] {
            assert!(reads(&trusting(), "Read", json!({ "file_path": path })), "{path}");
            assert!(!reads(&Rules::default(), "Read", json!({ "file_path": path })), "{path}");
        }
        for path in ["/home/ann/.ssh/id", "/home/ann/x/../.aws/credentials", "/home/ann/.claude/.credentials.json", "/home/ann/.cargo/credentials.toml", "/home/ann", "/", "a/b"] {
            assert!(!reads(&trusting(), "Read", json!({ "file_path": path })), "{path}");
        }
        assert!(!reads(&trusting(), "Grep", json!({ "pattern": "key", "path": "/home" })));
        assert!(reads(&trusting(), "WebFetch", json!({ "url": "https://example.com" })));
        for line in [
            "git -C /w/other log --oneline -3", "cd /home/ann/shop/src && git status --short", "git ls-tree --name-only HEAD docs/", "git diff main...HEAD -- '*.ts'",
            "gh api 'repos/{owner}/{repo}/compare/main...dev' --jq .status", "cat a.txt ../other/b.txt", "grep -rn 'a*b' src --include=*.ts",
        ] {
            assert!(reads(&trusting(), "Bash", json!({ "command": line })), "{line}");
            assert!(!reads(&Rules::default(), "Bash", json!({ "command": line })), "{line}");
        }
        for line in [
            "cat ~/.ssh/id", "cat /home/ann/.ssh/id", "cat ../.ssh/id", "cd .. && cat .ssh/id", "cd ../.. && cat ann/.ssh/id", "cat $HOME/.ssh/id", "cd && cat .ssh/id", "cd - && cat a",
            "cd /home/ann/w/b && cat ../../.ssh/id", "cd ../w/b; cd ..; cd ..; cat .ssh/id", "git -C /home/ann/w diff --no-index a ../.ssh/id", "cat /home/a*/.ssh/id",
            "grep --file=/home/ann/.ssh/id a", "grep -f/home/ann/.ssh/id a", "grep -r key /home", "git push", "git -C /w/other commit -m a",
        ] {
            assert!(!reads(&trusting(), "Bash", json!({ "command": line })), "{line}");
        }
        // This is the question itself, and is the person's to answer.
        assert!(!reads(&trusting(), "AskUserQuestion", json!({})));
    }
}
