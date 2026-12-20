//! A task's pull request, as GitHub has it, and what has changed in it since it was
//! last looked at (#605). Nothing here calls a model: what is found is compared with
//! what was known, and what needs a person is put to them with one thing to do.

use crate::gh_pr::{summarise_checks, ChecksSummary};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What is asked of `gh pr list` for one branch.
pub const FIELDS: &str = "number,url,state,author,headRefOid,statusCheckRollup,mergeable,comments,reviews";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pull {
    pub number: u64,
    pub url: String,
    /// `OPEN`, `MERGED` or `CLOSED`.
    pub state: String,
    pub checks: ChecksSummary,
    /// The names of the checks that failed.
    #[serde(default)]
    pub failed: Vec<String>,
    /// The commit its checks are of.
    pub head: String,
    pub conflicts: bool,
    /// Comments and reviews by anybody but its author.
    pub heard: usize,
}

/// What a task waits for a person to decide, and what is sent to its agent if they
/// take the one thing offered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    pub text: String,
    /// What the button says.
    pub action: String,
    /// What the agent is told when it is pressed.
    pub ask: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Opened,
    Failed,
    Heard(usize),
    Conflicts,
    Merged,
    Closed,
}

/// The pull request of a branch, from `gh pr list --head <branch> --state all --json
/// <FIELDS>`, newest first. `None` if there is none.
pub fn read(json: &str) -> Result<Option<Pull>, String> {
    let rows: Vec<Value> = serde_json::from_str(json).map_err(|e| format!("gh returned unreadable JSON: {e}"))?;
    // An open one, if a closed one came before it on the same branch.
    let Some(row) = rows.iter().find(|r| r["state"] == "OPEN").or(rows.first()) else { return Ok(None) };
    let text = |k: &str| row[k].as_str().unwrap_or("").to_string();
    let author = row["author"]["login"].as_str().unwrap_or("");
    let others = |k: &str| {
        row[k].as_array().map_or(0, |all| all.iter().filter(|c| c["author"]["login"].as_str().is_some_and(|a| a != author)).count())
    };
    let rollup = &row["statusCheckRollup"];
    Ok(Some(Pull {
        number: row["number"].as_u64().unwrap_or(0),
        url: text("url"),
        state: text("state"),
        checks: summarise_checks(rollup),
        failed: failed_checks(rollup),
        head: text("headRefOid"),
        conflicts: row["mergeable"] == "CONFLICTING",
        heard: others("comments") + others("reviews"),
    }))
}

fn failed_checks(rollup: &Value) -> Vec<String> {
    const FAILING: [&str; 5] = ["FAILURE", "CANCELLED", "TIMED_OUT", "ACTION_REQUIRED", "STARTUP_FAILURE"];
    let nodes = rollup.as_array().map(Vec::as_slice).unwrap_or_default();
    nodes.iter().filter_map(|n| {
        let bad = FAILING.contains(&n["conclusion"].as_str().unwrap_or("")) || matches!(n["state"].as_str(), Some("FAILURE" | "ERROR"));
        bad.then(|| n["name"].as_str().or(n["context"].as_str()).unwrap_or("a check").to_string())
    }).collect()
}

/// What changed since `before`, oldest worry first.
pub fn compare(before: Option<&Pull>, now: &Pull) -> Vec<Change> {
    let mut changes = Vec::new();
    let same = before.filter(|b| b.number == now.number);
    if same.is_none() && now.state == "OPEN" {
        changes.push(Change::Opened);
    }
    let was = |state: &str| same.is_some_and(|b| b.state == state);
    match now.state.as_str() {
        "MERGED" if !was("MERGED") => changes.push(Change::Merged),
        "CLOSED" if !was("CLOSED") => changes.push(Change::Closed),
        "OPEN" => {
            let failed_before = same.is_some_and(|b| matches!(b.checks, ChecksSummary::Failed { .. }) && b.head == now.head);
            if matches!(now.checks, ChecksSummary::Failed { .. }) && !failed_before {
                changes.push(Change::Failed);
            }
            let heard = same.map_or(0, |b| b.heard);
            if now.heard > heard {
                changes.push(Change::Heard(now.heard - heard));
            }
            if now.conflicts && !same.is_some_and(|b| b.conflicts) {
                changes.push(Change::Conflicts);
            }
        }
        _ => {}
    }
    changes
}

/// What the conversation says of a change, and what a person is asked to decide.
pub fn about(pull: &Pull, change: &Change) -> (String, Option<Waiting>) {
    let n = pull.number;
    let waiting = |text: String, action: &str, ask: String| (text.clone(), Some(Waiting { text, action: action.into(), ask }));
    match change {
        Change::Opened => (format!("Pull request #{n} is open: {}", pull.url), None),
        Change::Merged => (format!("Pull request #{n} was merged."), None),
        Change::Closed => (format!("Pull request #{n} was closed without being merged."), None),
        Change::Failed => {
            let names = if pull.failed.is_empty() { "some checks".to_string() } else { pull.failed.join(", ") };
            waiting(
                format!("Checks failed on #{n}: {names}."),
                "Fix it",
                format!("The checks of pull request #{n} failed: {names}. Find out why with `gh pr checks {n}` and \
                    `gh run view --log-failed`, fix it here, run the project's checks, commit, and push."),
            )
        }
        Change::Heard(k) => waiting(
            format!("#{n} has {} new.", if *k == 1 { "a comment".to_string() } else { format!("{k} comments") }),
            "Answer",
            format!("Pull request #{n} has new comments or reviews. Read them with `gh pr view {n} --comments` and \
                `gh api repos/{{owner}}/{{repo}}/pulls/{n}/comments`. Make the changes asked for, commit and push, and \
                write a reply to each. Show me the replies before you post them."),
        ),
        Change::Conflicts => waiting(
            format!("#{n} conflicts with the branch it goes into."),
            "Resolve",
            format!("Pull request #{n} conflicts with its base branch. Bring the base into this branch, resolve the \
                conflicts so that both sides' intent survives, run the project's checks, commit, and push."),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pr(state: &str, head: &str, rollup: Value, mergeable: &str, comments: Value) -> String {
        json!([{
            "number": 7, "url": "https://github.com/o/r/pull/7", "state": state, "author": { "login": "me" },
            "headRefOid": head, "statusCheckRollup": rollup, "mergeable": mergeable, "comments": comments,
            "reviews": [{ "author": { "login": "me" } }],
        }]).to_string()
    }

    fn run(name: &str, conclusion: &str) -> Value {
        json!({ "__typename": "CheckRun", "name": name, "status": "COMPLETED", "conclusion": conclusion })
    }

    #[test]
    fn what_changed_is_said_once() {
        let pending = json!([{ "__typename": "CheckRun", "name": "rust", "status": "IN_PROGRESS" }]);
        let open = read(&pr("OPEN", "a", pending, "MERGEABLE", json!([]))).unwrap().unwrap();
        assert_eq!(compare(None, &open), [Change::Opened]);
        assert!(compare(Some(&open), &open).is_empty());

        let failed = read(&pr("OPEN", "a", json!([run("rust", "FAILURE"), run("web", "SUCCESS")]), "MERGEABLE", json!([]))).unwrap().unwrap();
        assert_eq!(failed.failed, ["rust"]);
        assert_eq!(compare(Some(&open), &failed), [Change::Failed]);
        assert!(compare(Some(&failed), &failed).is_empty(), "said once for a commit");
        let again = Pull { head: "b".into(), ..failed.clone() };
        assert_eq!(compare(Some(&failed), &again), [Change::Failed], "and again for the next one");

        let comments = json!([{ "author": { "login": "me" } }, { "author": { "login": "ann" } }, { "author": { "login": "bob" } }]);
        let heard = read(&pr("OPEN", "b", json!([]), "CONFLICTING", comments)).unwrap().unwrap();
        assert_eq!(heard.heard, 2, "not the author's own");
        assert_eq!(compare(Some(&again), &heard), [Change::Heard(2), Change::Conflicts]);

        let merged = Pull { state: "MERGED".into(), ..heard.clone() };
        assert_eq!(compare(None, &merged), [Change::Merged], "first seen when it is merged already");
        assert_eq!(compare(Some(&heard), &merged), [Change::Merged]);
        assert!(compare(Some(&merged), &merged).is_empty());
    }

    #[test]
    fn an_open_one_counts_before_an_older_closed_one() {
        let rows = json!([
            { "number": 3, "state": "CLOSED", "author": { "login": "me" } },
            { "number": 4, "state": "OPEN", "author": { "login": "me" } },
        ]);
        assert_eq!(read(&rows.to_string()).unwrap().unwrap().number, 4);
        assert_eq!(read("[]").unwrap(), None);
        assert!(read("nonsense").is_err());
    }

    #[test]
    fn a_failure_offers_one_thing_to_do() {
        let pull = read(&pr("OPEN", "a", json!([run("lint", "FAILURE"), run("test", "TIMED_OUT")]), "", json!([]))).unwrap().unwrap();
        let (note, waiting) = about(&pull, &Change::Failed);
        let waiting = waiting.unwrap();
        assert_eq!(note, "Checks failed on #7: lint, test.");
        assert_eq!(waiting.action, "Fix it");
        assert!(waiting.ask.contains("lint, test") && waiting.ask.contains("push"));
        assert!(about(&pull, &Change::Heard(1)).1.unwrap().ask.contains("before you post"));
        assert_eq!(about(&pull, &Change::Merged).1, None);
    }
}
