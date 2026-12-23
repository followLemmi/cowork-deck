//! What an agent may do in a chat: read, and nothing that changes anything
//! (ADR-0027).
//!
//! The answer is worked out here and never asked of the model, and it stands above
//! the person's own allow rules: it is given in a hook, which the runtime puts before
//! them. What is not known to be harmless is refused, commands above all. So a
//! command is taken apart the way a shell does it, and anything this does not take
//! apart with certainty is refused too.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Nothing against it here. The person's own rules still apply.
    Fine,
    /// It may, without asking the person.
    Yes,
    /// Only if the person says so.
    Ask(&'static str),
    /// No, and this is for the agent to read.
    No(&'static str),
}

const NO_COMMAND: &str = "This is a chat: it reads and changes nothing. Use plain commands that only read, \
    without command substitution, redirection or scripts, or tell the person that this needs a task.";
const NO_TOOL: &str = "This is a chat: it changes nothing. Describe the change instead, or tell the person \
    that this needs a task.";

/// Tools that read, or keep notes for the agent alone.
const READING: &[&str] = &[
    "Read", "Glob", "Grep", "LS", "NotebookRead", "WebSearch", "WebFetch", "AskUserQuestion", "ToolSearch",
    "TodoWrite", "TaskCreate", "TaskGet", "TaskList", "TaskUpdate", "TaskOutput", "BashOutput",
    "ListMcpResourcesTool", "ReadMcpResourceTool",
];

pub fn may(tool: &str, input: &Value) -> Verdict {
    match tool {
        "Bash" => match input["command"].as_str() {
            Some(command) if only_reads(command) => Verdict::Fine,
            _ => Verdict::No(NO_COMMAND),
        },
        // Each of its own calls comes here too. A working copy made for it is a change.
        "Agent" | "Task" if input["isolation"].is_null() => Verdict::Fine,
        // Our own, in `memory::session_args`.
        "mcp__cowork-memory__search_memory" | "mcp__cowork-memory__read_note" => Verdict::Yes,
        // Those of [`super::spawn`]. What they start is asked about there, as one plan.
        super::spawn::START => Verdict::Ask(super::spawn::PLAN),
        super::spawn::SEND => Verdict::Yes,
        _ if super::spawn::OTHERS.contains(&tool) || super::tracker::READS.contains(&tool) => Verdict::Yes,
        super::tracker::CREATE | super::tracker::MOVE | super::tracker::COMMENT | super::tracker::PART => Verdict::Ask(super::tracker::CHANGE),
        // Whose [`super::browse`] is, and never this.
        _ if super::browse::is(tool) => Verdict::No(super::browse::NOT),
        "Skill" => Verdict::Ask("A skill may run commands of its own."),
        _ if READING.contains(&tool) => Verdict::Fine,
        _ if tool.starts_with("mcp__") => Verdict::Ask("This uses a connected service."),
        _ => Verdict::No(NO_TOOL),
    }
}

/// Whether nothing in this command line can change anything.
pub fn only_reads(line: &str) -> bool {
    commands(line).is_some_and(|all| !all.is_empty() && all.iter().all(|words| reads(words)))
}

/// The simple commands of a line, each as its words. `None` for whatever is more
/// than that: substitution, redirection into a file, groups, comments.
fn commands(line: &str) -> Option<Vec<Vec<String>>> {
    let (mut all, mut words): (Vec<Vec<String>>, Vec<String>) = Default::default();
    // `None` between words, because `''` is a word and a space is not.
    let mut word: Option<String> = None;
    let mut rest = line;
    loop {
        // The redirections that write nowhere, where a shell would see one.
        if word.is_none() {
            let harmless = ["2>&1", "2>/dev/null", "2> /dev/null", "1>/dev/null", ">/dev/null", "> /dev/null", "&>/dev/null"];
            if let Some(after) = harmless.iter().find_map(|r| rest.strip_prefix(r)) {
                if !after.is_empty() && !after.starts_with([' ', '\t', '\n', ';', '|', '&']) {
                    return None;
                }
                rest = after;
                continue;
            }
        }
        let mut chars = rest.chars();
        let Some(c) = chars.next() else { break };
        let next = chars.clone().next();
        match c {
            ' ' | '\t' => words.extend(word.take()),
            '\n' | ';' | '|' | '&' => {
                if c == '&' && next != Some('&') {
                    return None;
                }
                if matches!(c, '|' | '&') && next == Some(c) {
                    chars.next();
                }
                words.extend(word.take());
                if !words.is_empty() {
                    all.push(std::mem::take(&mut words));
                }
            }
            '\'' => {
                let (inside, after) = chars.as_str().split_once('\'')?;
                word.get_or_insert_default().push_str(inside);
                chars = after.chars();
            }
            '"' => loop {
                match chars.next()? {
                    '"' => {
                        word.get_or_insert_default();
                        break;
                    }
                    '`' => return None,
                    '$' if matches!(chars.clone().next(), Some('(' | '{' | '[')) => return None,
                    '\\' => match chars.next()? {
                        '\n' => {}
                        x @ ('"' | '\\' | '$' | '`') => word.get_or_insert_default().push(x),
                        x => word.get_or_insert_default().extend(['\\', x]),
                    },
                    x => word.get_or_insert_default().push(x),
                }
            },
            '\\' => match chars.next()? {
                '\n' => {}
                x => word.get_or_insert_default().push(x),
            },
            '$' if matches!(next, Some('(' | '{' | '[' | '\'' | '"')) => return None,
            // A comment hides its quotes from a shell and would not from us.
            '#' if word.is_none() => return None,
            '`' | '<' | '>' | '(' | ')' | '{' | '}' => return None,
            c if c.is_control() => return None,
            c => word.get_or_insert_default().push(c),
        }
        rest = chars.as_str();
    }
    words.extend(word);
    if !words.is_empty() {
        all.push(words);
    }
    Some(all)
}

fn reads(words: &[String]) -> bool {
    let args: Vec<&str> = words[1..].iter().map(String::as_str).collect();
    let none = |bad: &dyn Fn(&str) -> bool| !args.iter().any(|a| bad(a));
    match words[0].as_str() {
        "ls" | "cat" | "head" | "tail" | "wc" | "pwd" | "cd" | "echo" | "printf" | "true" | "test" | "stat" | "du"
        | "jq" | "cut" | "nl" | "grep" | "basename" | "dirname" | "realpath" | "readlink" | "diff" | "cmp" | "which" => true,
        // Its second file is written to.
        "uniq" => none(&|a| !a.starts_with('-')),
        "sort" => none(&|a| a.starts_with("--") || (a.starts_with('-') && a.contains(['o', 'T']))),
        "tree" => none(&|a| a.starts_with("--o") || (a.starts_with('-') && !a.starts_with("--") && a.contains('o'))),
        "file" => none(&|a| a.starts_with("--c") || (a.starts_with('-') && !a.starts_with("--") && a.contains('C'))),
        "rg" => none(&|a| (a.starts_with("--pre") && a != "--pretty") || a.starts_with("--hostname")),
        "find" => none(&|a| ["-delete", "-exec", "-ok", "-fprint", "-fls"].iter().any(|bad| a.starts_with(bad))),
        "command" => args.first() == Some(&"-v"),
        // Printing lines, and no other of its commands: some of them write and run.
        "sed" => args.first() == Some(&"-n")
            && args.get(1).is_some_and(|s| s.chars().all(|c| c.is_ascii_digit() || ",$; p".contains(c)))
            && !args[2..].iter().any(|a| a.starts_with('-')),
        "git" => git_reads(&args),
        "gh" => gh_reads(&args),
        _ => false,
    }
}

fn git_reads(mut args: &[&str]) -> bool {
    while let ["-C", _, rest @ ..] | ["--no-pager", rest @ ..] = args {
        args = rest;
    }
    let Some((what, args)) = args.split_first() else { return false };
    // Git takes the beginning of an option for the whole, so these are beginnings.
    let writes = |a: &&str| {
        (a.starts_with("--o") && !["--oneline", "--others", "--ours"].contains(a)) || a.starts_with("--ext")
    };
    if args.iter().any(writes) {
        return false;
    }
    match *what {
        "status" | "log" | "show" | "diff" | "blame" | "ls-files" | "ls-tree" | "rev-parse" | "rev-list" | "merge-base"
        | "describe" | "shortlog" | "cat-file" => true,
        // `-O` opens what it found in a program.
        "grep" => !args.iter().any(|a| a.starts_with('-') && !a.starts_with("--") && a.contains('O')),
        "branch" => args.iter().all(|a| ["--show-current", "--list", "--all", "-a", "-r", "-v", "-vv", "-av", "-avv"].contains(a)),
        "remote" => matches!(args, [] | ["-v"] | ["get-url", _]),
        "tag" => matches!(args, [] | ["-l"] | ["--list"]),
        "worktree" | "stash" => matches!(args, ["list"]),
        "config" => matches!(args, ["--get", name] if !name.starts_with('-')),
        _ => false,
    }
}

/// What a chat plans from beside the code: issues, pull requests, their checks and
/// runs (ADR-0029). Only the commands that read, none that opens a browser, and
/// only of the repository it is in, which is the workspace's (ADR-0025).
fn gh_reads(args: &[&str]) -> bool {
    let short = |a: &&str| a.starts_with('-') && !a.starts_with("--");
    // `--web` and `-w` open a browser in front of whoever is at the machine.
    if args.iter().any(|a| *a == "--web" || (short(a) && a.contains('w')))
        || args.iter().any(|a| a.to_ascii_lowercase().contains("method-override"))
        || args.iter().any(|a| a.starts_with("-R") || a.starts_with("--repo")) {
        return false;
    }
    let words: Vec<&str> = args.iter().copied().filter(|a| !a.starts_with('-')).collect();
    match words.as_slice() {
        ["issue", what, ..] => matches!(*what, "view" | "list" | "status"),
        ["pr", what, ..] => matches!(*what, "view" | "list" | "diff" | "checks" | "status"),
        ["run", what, ..] => matches!(*what, "view" | "list" | "watch"),
        ["release" | "workflow", what, ..] => matches!(*what, "view" | "list"),
        ["repo", "view"] | ["label", "list", ..] => true,
        // A request is a GET unless it says otherwise or sends fields, and `gh` fills
        // in `{owner}/{repo}` from the repository it is in.
        ["api", path, ..] => {
            let path = path.trim_start_matches('/');
            (path == "repos/{owner}/{repo}" || path.starts_with("repos/{owner}/{repo}/"))
                && !args.iter().any(|a| {
                    ["-X", "--method", "-f", "-F", "--field", "--raw-field", "--input"].iter().any(|bad| a.starts_with(bad))
                })
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plain_reading_is_fine() {
        for line in [
            "ls -la", "cat a.txt | head -50", "git status && git diff --stat", "git log --oneline -5 2>/dev/null",
            "grep -rn \"foo\\|bar\" src | wc -l", "find . -name '*.rs' -not -path './target/*'", "sed -n '10,40p' a.rs",
            "git -C /work/shop show HEAD:cart.js", "ls\nls src; pwd", "rg --pretty 'a b' 2>&1", "git branch -a",
            "echo \"--- files:\" && ls -A1 | wc -l", "find . -maxdepth 1 \\( -name a -o -name b \\)", "cat 'it is #1'",
            "sort -rn a.txt | uniq -c", "cat \"\" 'x'", "echo $HOME", "ls missing || true",
        ] {
            assert!(only_reads(line), "{line}");
        }
    }

    #[test]
    fn github_is_read_and_not_written() {
        for line in [
            "gh issue view 12 --comments", "gh issue list --state open --json number,title | jq '.[].title'",
            "gh pr view 7", "gh pr diff 7", "gh pr checks 7", "gh pr status", "gh run view 99 --log-failed",
            "gh run list -L 5", "gh api 'repos/{owner}/{repo}/pulls/7/comments' --paginate --jq '.[].body'",
            "gh repo view", "gh label list",
        ] {
            assert!(only_reads(line), "{line}");
        }
        for line in [
            "gh issue create -t a", "gh issue comment 1 -b x", "gh issue close 1", "gh issue edit 1 --add-label x",
            "gh pr merge 7", "gh pr create", "gh pr checkout 7", "gh pr review 7 --approve", "gh pr view 7 --web",
            "gh pr view -w 7", "gh run rerun 9", "gh run download 9", "gh api -X POST repos/a/b/issues",
            "gh api --method=DELETE repos/a/b", "gh api repos/a/b/issues -f title=x", "gh api graphql -F query=@q",
            "gh api 'repos/{owner}/{repo}' -H 'X-HTTP-Method-Override: DELETE'", "gh auth token", "gh secret list", "gh",
            // Another repository is outside the workspace's scope.
            "gh pr list -R other/repo", "gh issue view 1 --repo=other/repo", "gh api repos/other/repo/issues",
            "gh repo view other/repo", "gh search issues flaky", "gh api user",
        ] {
            assert!(!only_reads(line), "{line}");
        }
    }

    #[test]
    fn whatever_could_change_something_is_not() {
        for line in [
            "", "rm a", "touch a", "ls && rm a", "ls; rm a", "ls\nrm a", "ls | xargs rm", "ls & rm a", "ls |& tee a",
            "echo a > b", "echo a >> b", "echo a>b", "echo a 2>b", "ls >/dev/nullx", "cat < a", "cat <<E\nrm a\nE",
            "echo $(rm a)", "echo `rm a`", "echo \"$(rm a)\"", "echo \"`rm a`\"", "echo ${x:=a}", "echo $[1]",
            "(rm a)", "{ rm a; }", "ls # '\nrm a # '", "echo $'a\\'; rm b #'", "find . -del{ete,}",
            "find . -delete", "find . -exec rm {} +", "find . -fprintf a b", "FOO=1 ls", "env ls", "sudo ls",
            "git push", "git checkout a", "git branch new", "git diff --output=a", "git diff --outp=a", "git log --ext-diff",
            "git grep -O a", "git grep -nO a", "git -c core.pager=sh log", "git config user.name x", "git stash", "git tag v1",
            "uniq a b", "sort -o a b", "sort -no a b", "sort --output=a b", "tree -o a", "rg --pre sh a", "sed -i s/a/b/ c",
            "sed -n 'w out' a", "sed -n 1p -i a", "sed s/a/b/e", "awk 1", "node -e 1", "npm test", "\"rm\" a", "r\\m a",
            "ls 'a", "ls \"a", "command rm a", "ls\rrm",
        ] {
            assert!(!only_reads(line), "{line}");
        }
    }

    #[test]
    fn a_tool_it_does_not_know_is_refused() {
        assert_eq!(may("Read", &json!({})), Verdict::Fine);
        assert_eq!(may("Bash", &json!({ "command": "ls" })), Verdict::Fine);
        assert_eq!(may("Agent", &json!({ "prompt": "look" })), Verdict::Fine);
        for (tool, input) in [
            ("Edit", json!({})), ("Write", json!({})), ("NotebookEdit", json!({})), ("Monitor", json!({})),
            ("SomethingNew", json!({})), ("Bash", json!({})), ("Agent", json!({ "isolation": "worktree" })),
        ] {
            assert!(matches!(may(tool, &input), Verdict::No(_)), "{tool}");
        }
        assert!(matches!(may("mcp__jira__create_issue", &json!({})), Verdict::Ask(_)));
        assert_eq!(may("mcp__cowork-memory__search_memory", &json!({})), Verdict::Yes);
    }
}
