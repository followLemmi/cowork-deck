//! GitHub as a tracker a person looks at (ADR-0030): repositories, their issues and
//! milestones, in the shapes [`crate::jira`] has, so that one page shows both.
//!
//! It is reached through `gh`, as an account that is signed in there. An account goes
//! by `github:login@host`, and an issue by `owner/name#12`. A milestone is an item with
//! parts like any other and goes by `owner/name/milestone/3`.
//!
//! All of this is the person's, by their own hand. No agent is given any of it.

use crate::jira::around::{Change, News, Relation};
use crate::jira::board::{list, text, Card, Cards, Choice, Comment, Linked, Move, Named, Opened, Parts, Person, State};
use crate::jira::board::Made;
use crate::jira::fields::{self, Field, Given, Kind, Type};
use crate::jira::Project;
use crate::tasks::board::{KindId, StepId};
use crate::tasks::model::{Task, TaskOrigin};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub const PREFIX: &str = "github:";
/// As many issues as a list shows, like Jira's.
const LISTED: usize = 500;
const FOUND: usize = 50;
/// GitHub gives no more at once.
const PAGE: usize = 100;
/// As many issues as are asked for by name in one question.
const AT_ONCE: usize = 50;
/// The type of an issue that has none, and of a repository that knows none.
const ISSUE: &str = "Issue";
const MILESTONE: &str = "Milestone";
const PLAIN: &str = "-";

const CARD: &str = "number title url state stateReason updatedAt repository{nameWithOwner} issueType{name} labels(first:20){nodes{name}} \
    assignees(first:5){nodes{login avatarUrl(size:64)}} parent{number title repository{nameWithOwner}} subIssuesSummary{total completed} milestone{number title}";
const STONE: &str = "number title url state updatedAt description dueOn creator{login} createdAt repository{nameWithOwner} open:issues(states:OPEN){totalCount} shut:issues(states:CLOSED){totalCount}";

/// The rest of what asks for a repository's labels, from the order on.
const LABELS: &str = "orderBy:{field:NAME,direction:ASC}){pageInfo{hasNextPage endCursor} nodes{name}}";
/// A person's own repository has none.
const TYPES: &str = "issueTypes(first:50){nodes{name}}";

/// All that the fields of an issue are chosen from.
fn offers() -> String {
    format!("{TYPES} labels(first:100,{LABELS} milestones(first:100,states:OPEN,orderBy:{{field:NUMBER,direction:DESC}}){{nodes{{number title}}}}")
}

fn types_in(said: &Value) -> Vec<String> {
    list(&said["issueTypes"]["nodes"]).filter_map(|t| text(&t["name"])).collect()
}

/// An account that `gh` is signed in with.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Account {
    pub id: String,
    /// `github.com`.
    pub site: String,
    pub email: String,
    pub name: String,
}

/// The repository a workspace's folder is a copy of.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Code {
    pub account: String,
    pub project: String,
    pub workspace: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Reach {
    /// `gh` is on this machine.
    pub found: bool,
    pub accounts: Vec<Account>,
    pub code: Vec<Code>,
}

pub fn is_hub(account: &str) -> bool {
    account.starts_with(PREFIX)
}

pub fn account_id(host: &str, login: &str) -> String {
    format!("{PREFIX}{login}@{host}")
}

/// The host and the login of an account.
pub fn who(account: &str) -> Result<(String, String), String> {
    account.strip_prefix(PREFIX).and_then(|a| a.rsplit_once('@')).filter(|(login, host)| !login.is_empty() && !host.is_empty())
        .map(|(login, host)| (host.to_string(), login.to_string())).ok_or_else(|| "This is not an account of GitHub.".into())
}

/// `owner/name` as an address may have it, and nothing that reaches out of one.
pub fn repo(raw: &str) -> Result<String, String> {
    let good = |s: &str| !s.is_empty() && s != "." && s != ".." && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    let raw = raw.trim();
    match raw.split_once('/') {
        Some((owner, name)) if good(owner) && good(name) => Ok(raw.to_string()),
        _ => Err(format!("“{raw}” is not a repository. It looks like owner/name.")),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Which {
    Issue(String, u64),
    Milestone(String, u64),
}

impl Which {
    pub fn read(raw: &str) -> Result<Which, String> {
        let raw = raw.trim();
        let none = || format!("“{raw}” does not name an issue. It looks like owner/name#12.");
        let number = |n: &str| n.parse::<u64>().ok().filter(|n| *n > 0).ok_or_else(none);
        if let Some((of, n)) = raw.split_once("/milestone/") {
            return Ok(Which::Milestone(repo(of)?, number(n)?));
        }
        let (of, n) = raw.split_once('#').ok_or_else(none)?;
        Ok(Which::Issue(repo(of)?, number(n)?))
    }

    pub fn key(&self) -> String {
        match self {
            Which::Issue(repo, n) => format!("{repo}#{n}"),
            Which::Milestone(repo, n) => format!("{repo}/milestone/{n}"),
        }
    }

    /// Its page there.
    pub fn page(&self, host: &str) -> String {
        match self {
            Which::Issue(repo, n) => format!("https://{host}/{repo}/issues/{n}"),
            Which::Milestone(repo, n) => format!("https://{host}/{repo}/milestone/{n}"),
        }
    }

    fn repo(&self) -> &str {
        match self { Which::Issue(repo, _) | Which::Milestone(repo, _) => repo }
    }
}

/// The issue or milestone a page of GitHub is of, and the host it is on.
pub fn page_of(url: &str) -> Option<(String, Which)> {
    let (host, path) = url.strip_prefix("https://")?.split_once('/')?;
    let mut parts = path.split('/');
    let of = format!("{}/{}", parts.next()?, parts.next()?);
    let key = match parts.next()? {
        "issues" => format!("{of}#{}", parts.next()?),
        "milestone" => format!("{of}/milestone/{}", parts.next()?),
        _ => return None,
    };
    Some((host.to_string(), Which::read(&key).ok()?))
}

/// Which repository an address of git is of: its host, and `owner/name`.
pub fn repo_of_remote(url: &str) -> Option<(String, String)> {
    let rest = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/')?,
        None => url.split_once(':')?,
    };
    let host = rest.0.rsplit('@').next()?.split(':').next()?.to_ascii_lowercase();
    let path = rest.1.trim_matches('/');
    Some((host, repo(path.strip_suffix(".git").unwrap_or(path)).ok()?))
}

/// What `gh` said: whether it went well, and both of what it wrote.
pub struct Said {
    pub ok: bool,
    pub out: String,
    pub err: String,
}

type Run<'a> = Box<dyn Fn(&[String], Option<&str>) -> Result<Said, String> + 'a>;

pub struct Hub<'a> {
    pub host: String,
    pub login: String,
    pub run: Run<'a>,
}

fn state(v: &Value) -> State {
    let (id, name) = match (v["state"].as_str(), v["stateReason"].as_str()) {
        (Some("OPEN"), _) => ("open", "Open"),
        (_, Some("NOT_PLANNED")) => ("not_planned", "Not planned"),
        (_, Some("DUPLICATE")) => ("duplicate", "Duplicate"),
        _ => ("completed", "Closed"),
    };
    State { id: id.into(), name: name.into(), done: id != "open" }
}

fn person(v: &Value) -> Option<Person> {
    let login = text(&v["login"])?;
    Some(Person { name: login.clone(), id: login, picture: text(&v["avatarUrl"]) })
}

fn count(v: &Value) -> usize {
    v.as_u64().unwrap_or(0) as usize
}

fn card(v: &Value) -> Option<Card> {
    let of = text(&v["repository"]["nameWithOwner"])?;
    let up = &v["parent"];
    let parent = match (up["number"].as_u64(), v["milestone"]["number"].as_u64()) {
        (Some(n), _) => Some(Named { key: Which::Issue(text(&up["repository"]["nameWithOwner"]).unwrap_or_else(|| of.clone()), n).key(), title: text(&up["title"]).unwrap_or_default() }),
        (_, Some(n)) => Some(Named { key: Which::Milestone(of.clone(), n).key(), title: text(&v["milestone"]["title"]).unwrap_or_default() }),
        _ => None,
    };
    let sum = &v["subIssuesSummary"];
    Some(Card {
        key: Which::Issue(of.clone(), v["number"].as_u64()?).key(),
        title: text(&v["title"]).unwrap_or_default(),
        url: text(&v["url"]).unwrap_or_default(),
        project: of,
        state: state(v),
        kind: text(&v["issueType"]["name"]).unwrap_or_else(|| ISSUE.into()),
        labels: list(&v["labels"]["nodes"]).filter_map(|l| text(&l["name"])).collect(),
        updated: text(&v["updatedAt"]).unwrap_or_default(),
        assignee: person(&v["assignees"]["nodes"][0]),
        priority: None,
        parent,
        parts: Some(Parts { done: count(&sum["completed"]), total: count(&sum["total"]) }),
    })
}

fn stone(v: &Value) -> Option<Card> {
    let of = text(&v["repository"]["nameWithOwner"])?;
    let (open, shut) = (count(&v["open"]["totalCount"]), count(&v["shut"]["totalCount"]));
    Some(Card {
        key: Which::Milestone(of.clone(), v["number"].as_u64()?).key(),
        title: text(&v["title"]).unwrap_or_default(),
        url: text(&v["url"]).unwrap_or_default(),
        project: of,
        state: state(v),
        kind: MILESTONE.into(),
        labels: Vec::new(),
        updated: text(&v["updatedAt"]).unwrap_or_default(),
        assignee: None,
        priority: None,
        parent: None,
        parts: Some(Parts { done: shut, total: open + shut }),
    })
}

fn cards(v: &Value) -> Vec<Card> {
    list(&v["nodes"]).filter_map(card).collect()
}

/// `repo:owner/name` in a search, where it names exactly one.
fn only_repo(search: &str) -> Option<String> {
    let mut all = search.split_whitespace().filter_map(|w| w.strip_prefix("repo:"));
    let one = repo(all.next()?).ok()?;
    all.next().is_none().then_some(one)
}

/// What a person typed, as words: none of GitHub's own qualifiers is read out of it.
fn words(raw: &str) -> String {
    raw.chars().map(|c| if "\":()\\".contains(c) { ' ' } else { c }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn field(id: &str, name: &str, kind: Kind, value: Value) -> Field {
    Field { id: id.into(), name: name.into(), kind, required: id == "summary", preset: false, options: Vec::new(), value, rough: false }
}

fn choice(id: impl Into<String>, name: impl Into<String>) -> fields::Choice {
    fields::Choice { id: id.into(), name: name.into(), under: Vec::new() }
}

fn person_value(v: &Value) -> Value {
    json!({ "id": v["login"], "name": v["login"], "picture": v["avatarUrl"] })
}

/// A date as GitHub takes one for a milestone: a moment, of which it keeps the day.
fn day(v: &Value) -> Value {
    v.as_str().filter(|d| !d.is_empty()).map_or(Value::Null, |d| json!(format!("{}T12:00:00Z", &d[..d.len().min(10)])))
}

/// What was filled in, as GitHub's own names have it, and what the issue is to be a
/// part of, if that was among it.
fn body_of(given: &[Given], stone: bool) -> Result<(Map<String, Value>, Option<Value>), String> {
    let (mut out, mut parent) = (Map::new(), None);
    for g in given {
        let v = g.value.clone();
        let (name, v) = match g.id.as_str() {
            "summary" => ("title", if text(&v).is_some_and(|t| !t.trim().is_empty()) { v } else { return Err("It needs a title.".into()) }),
            "description" => (if stone { "description" } else { "body" }, if v.is_null() { json!("") } else { v }),
            "due" if stone => ("due_on", day(&v)),
            "assignees" => ("assignees", if v.is_null() { json!([]) } else { v }),
            "labels" => ("labels", if v.is_null() { json!([]) } else { v }),
            "issuetype" => ("type", v),
            "milestone" => ("milestone", match text(&v) {
                None => Value::Null,
                Some(n) => json!(n.parse::<u64>().map_err(|_| "There is no such milestone.")?),
            }),
            "parent" => { parent = Some(v); continue }
            other => return Err(format!("GitHub has no field “{other}”.")),
        };
        out.insert(name.into(), v);
    }
    Ok((out, parent))
}

/// Which of the things that happen to an issue are told, and in what words.
const EVENTS: &str = "LABELED_EVENT,UNLABELED_EVENT,ASSIGNED_EVENT,UNASSIGNED_EVENT,MILESTONED_EVENT,DEMILESTONED_EVENT,RENAMED_TITLE_EVENT,CLOSED_EVENT,REOPENED_EVENT";
const EVENT: &str = "__typename \
    ... on LabeledEvent{createdAt actor{login} label{name}} ... on UnlabeledEvent{createdAt actor{login} label{name}} \
    ... on AssignedEvent{createdAt actor{login} assignee{... on User{login} ... on Bot{login}}} ... on UnassignedEvent{createdAt actor{login} assignee{... on User{login} ... on Bot{login}}} \
    ... on MilestonedEvent{createdAt actor{login} milestoneTitle} ... on DemilestonedEvent{createdAt actor{login} milestoneTitle} \
    ... on RenamedTitleEvent{createdAt actor{login} previousTitle currentTitle} ... on ClosedEvent{createdAt actor{login} stateReason} ... on ReopenedEvent{createdAt actor{login}}";

fn change(v: &Value) -> Option<Change> {
    let s = |v: &Value| text(v).unwrap_or_default();
    let none = String::new;
    let (what, from, to) = match v["__typename"].as_str()? {
        "LabeledEvent" => ("a label", none(), s(&v["label"]["name"])),
        "UnlabeledEvent" => ("a label", s(&v["label"]["name"]), none()),
        "AssignedEvent" => ("who has it", none(), s(&v["assignee"]["login"])),
        "UnassignedEvent" => ("who has it", s(&v["assignee"]["login"]), none()),
        "MilestonedEvent" => ("the milestone", none(), s(&v["milestoneTitle"])),
        "DemilestonedEvent" => ("the milestone", s(&v["milestoneTitle"]), none()),
        "RenamedTitleEvent" => ("the title", s(&v["previousTitle"]), s(&v["currentTitle"])),
        "ClosedEvent" => ("the state", "Open".into(), state(&json!({ "state": "CLOSED", "stateReason": v["stateReason"] })).name),
        "ReopenedEvent" => ("the state", "Closed".into(), "Open".into()),
        _ => return None,
    };
    Some(Change { by: text(&v["actor"]["login"]).unwrap_or_else(|| "Somebody".into()), at: s(&v["createdAt"]), what: what.into(), from, to })
}

impl Hub<'_> {
    fn site(&self) -> &str {
        &self.host
    }

    /// Why `gh` failed, in GitHub's words where it has some.
    fn failed(said: &Said) -> String {
        let v: Value = serde_json::from_str(&said.out).unwrap_or_default();
        let more: Vec<String> = list(&v["errors"]).filter_map(|e| text(&e["message"]).or_else(|| Some(format!("{} is {}", text(&e["field"])?, text(&e["code"])?.replace('_', " "))))).collect();
        let why = match (text(&v["message"]), more.is_empty()) {
            (Some(m), true) => m,
            (Some(m), false) => format!("{m}: {}", more.join(". ")),
            (None, false) => more.join(". "),
            (None, true) => said.err.trim().trim_start_matches("gh: ").to_string(),
        };
        let why = if why.is_empty() { "gh failed and did not say why".into() } else { crate::gh::redact(&why) };
        format!("GitHub: {}", why.trim_end_matches('.').to_string() + ".")
    }

    /// Ask with GraphQL. `lax` takes what there is where some of it is not.
    fn asked(&self, query: &str, vars: Value, lax: bool) -> Result<Value, String> {
        let body = json!({ "query": query, "variables": vars }).to_string();
        let said = (self.run)(&["api".into(), "graphql".into(), "--hostname".into(), self.host.clone(), "--input".into(), "-".into()], Some(&body))?;
        let v: Value = serde_json::from_str(&said.out).unwrap_or_default();
        let nothing = list(&v["errors"]).all(|e| e["type"] == "NOT_FOUND");
        if v["data"].is_object() && (said.ok || (lax && nothing)) {
            return Ok(v["data"].clone());
        }
        if nothing && v["errors"].is_array() {
            return Err("There is nothing there, or nothing this account may see.".into());
        }
        Err(Self::failed(&said))
    }

    fn ask(&self, query: &str, vars: Value) -> Result<Value, String> {
        self.asked(query, vars, false)
    }

    fn rest(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let mut argv: Vec<String> = ["api", "--hostname", &self.host, "-X", method, path].iter().map(|s| s.to_string()).collect();
        let body = body.map(Value::to_string);
        if body.is_some() {
            argv.extend(["--input".into(), "-".into()]);
        }
        let said = (self.run)(&argv, body.as_deref())?;
        if said.ok { Ok(serde_json::from_str(&said.out).unwrap_or_default()) } else { Err(Self::failed(&said)) }
    }

    /// Ask about one repository, or one thing in it.
    fn within(&self, of: &str, extra: &str, inside: &str, mut vars: Value) -> Result<Value, String> {
        let (owner, name) = of.split_once('/').unwrap_or_default();
        vars["owner"] = json!(owner);
        vars["name"] = json!(name);
        let said = self.ask(&format!("query($owner:String!,$name:String!{extra}){{repository(owner:$owner,name:$name){{{inside}}}}}"), vars)?;
        Ok(said["repository"].clone())
    }

    fn issue(&self, of: &str, n: u64, inside: &str) -> Result<Value, String> {
        Ok(self.within(of, ",$n:Int!", &format!("issue(number:$n){{{inside}}}"), json!({ "n": n }))?["issue"].clone())
    }

    fn stone_at(&self, of: &str, n: u64) -> Result<Value, String> {
        let v = self.within(of, ",$n:Int!", &format!("milestone(number:$n){{{STONE}}}"), json!({ "n": n }))?["milestone"].clone();
        if v.is_null() { Err("There is no such milestone, or none this account may see.".into()) } else { Ok(v) }
    }

    /// The node of an issue, which changes to how issues stand to each other go by.
    fn node(&self, raw: &str) -> Result<String, String> {
        match Which::read(raw)? {
            Which::Issue(of, n) => text(&self.issue(&of, n, "id")?["id"]).ok_or_else(|| "GitHub did not say which issue this is.".into()),
            Which::Milestone(..) => Err("This takes an issue, and it is a milestone.".into()),
        }
    }

    /// Repositories: the person's own, or any by its name.
    pub fn projects(&self, query: &str) -> Result<Vec<Project>, String> {
        let named = |v: &Value| (v["hasIssuesEnabled"] != false).then(|| text(&v["nameWithOwner"])).flatten().map(|n| Project { key: n.clone(), name: n });
        let own = self.ask("{viewer{repositories(first:100,affiliations:[OWNER,COLLABORATOR,ORGANIZATION_MEMBER],ownerAffiliations:[OWNER,COLLABORATOR,ORGANIZATION_MEMBER],orderBy:{field:PUSHED_AT,direction:DESC}){nodes{nameWithOwner hasIssuesEnabled}}}}", json!({}))?;
        let looked = query.trim().to_lowercase();
        let mut all: Vec<Project> = list(&own["viewer"]["repositories"]["nodes"]).filter_map(named).filter(|p| p.name.to_lowercase().contains(&looked)).collect();
        let q = words(query);
        if !q.is_empty() {
            // One that is named in full is meant, and a search need not have it first.
            let search = match repo(&q) { Ok(r) => format!("repo:{r}"), Err(_) => format!("{q} in:name fork:true") };
            let found = self.asked("query($q:String!){search(type:REPOSITORY,query:$q,first:20){nodes{... on Repository{nameWithOwner hasIssuesEnabled}}}}", json!({ "q": search }), true)?;
            for p in list(&found["search"]["nodes"]).filter_map(named) {
                if !all.iter().any(|a| a.key == p.key) {
                    all.push(p);
                }
            }
        }
        Ok(all)
    }

    /// What a search finds, and first the open milestones of `whose`, if it is of one
    /// repository. They are asked for in the same breath, for each question takes a while.
    fn searched(&self, search: &str, limit: usize, mut whose: Option<String>) -> Result<Cards, String> {
        let (mut all, mut after) = (Vec::new(), Value::Null);
        let mut stones = Vec::new();
        // Pull requests are issues to GitHub's search as well.
        let search = format!("is:issue {search}");
        loop {
            let own = whose.take();
            let beside = own.as_ref().map_or(String::new(), |of| {
                let (owner, name) = of.split_once('/').unwrap_or_default();
                // Both are checked to be nothing but a name.
                format!("repository(owner:\"{owner}\",name:\"{name}\"){{milestones(first:50,states:OPEN,orderBy:{{field:DUE_DATE,direction:ASC}}){{nodes{{{STONE}}}}}}}")
            });
            let said = self.ask(
                &format!("query($q:String!,$after:String,$size:Int!){{{beside} search(type:ISSUE_ADVANCED,query:$q,first:$size,after:$after){{pageInfo{{hasNextPage endCursor}} nodes{{... on Issue{{{CARD}}}}}}}}}"),
                json!({ "q": search, "after": after, "size": limit.min(PAGE) }),
            )?;
            all.extend(cards(&said["search"]));
            if own.is_some() {
                stones = list(&said["repository"]["milestones"]["nodes"]).filter_map(stone).collect();
            }
            let page = &said["search"]["pageInfo"];
            let more = page["hasNextPage"] == true;
            if !more || all.len() >= limit {
                all.truncate(limit);
                stones.append(&mut all);
                return Ok(Cards { cards: stones, more });
            }
            after = page["endCursor"].clone();
        }
    }

    /// What a search finds. Where it is of one repository, its open milestones are
    /// first: they are what much of the rest is a part of.
    pub fn issues(&self, search: &str) -> Result<Cards, String> {
        self.searched(search, LISTED, only_repo(search))
    }

    /// Issues by name, with what they are called by whoever asks. What is not there or
    /// may not be seen is left out.
    pub fn these(&self, raw: &[String]) -> Result<BTreeMap<String, Card>, String> {
        let mut out = BTreeMap::new();
        // One that is no name of an issue is no reason to lose the others.
        let named: Vec<(&String, Which)> = raw.iter().filter_map(|r| Some((r, Which::read(r).ok()?))).collect();
        for some in named.chunks(AT_ONCE) {
            let mut query = String::new();
            for (at, (_, w)) in some.iter().enumerate() {
                let (owner, name) = w.repo().split_once('/').unwrap_or_default();
                let inside = match w {
                    Which::Issue(_, n) => format!("issue(number:{n}){{{CARD}}}"),
                    Which::Milestone(_, n) => format!("milestone(number:{n}){{{STONE}}}"),
                };
                // Both are checked to be nothing but a name.
                query.push_str(&format!("a{at}:repository(owner:\"{owner}\",name:\"{name}\"){{{inside}}} "));
            }
            let said = self.asked(&format!("{{{query}}}"), json!({}), true)?;
            for (at, (raw, _)) in some.iter().enumerate() {
                let v = &said[format!("a{at}")];
                if let Some(c) = card(&v["issue"]).or_else(|| stone(&v["milestone"])) {
                    out.insert(raw.to_string(), c);
                }
            }
        }
        Ok(out)
    }

    pub fn count_parts(&self, raw: &[String]) -> Result<BTreeMap<String, Parts>, String> {
        Ok(self.these(raw)?.into_values().filter_map(|c| Some((c.key, c.parts.filter(|p| p.total > 0)?))).collect())
    }

    pub fn parts(&self, raw: &str) -> Result<Cards, String> {
        let which = Which::read(raw)?;
        let (of, n) = (which.repo().to_string(), match &which { Which::Issue(_, n) | Which::Milestone(_, n) => *n });
        let (outer, inner) = match which {
            Which::Issue(..) => ("issue", "parts:subIssues(first:100,after:$after)"),
            Which::Milestone(..) => ("milestone", "parts:issues(first:100,after:$after,orderBy:{field:CREATED_AT,direction:ASC})"),
        };
        let (mut all, mut after) = (Vec::new(), Value::Null);
        loop {
            let said = self.within(&of, ",$n:Int!,$after:String", &format!("one:{outer}(number:$n){{{inner}{{pageInfo{{hasNextPage endCursor}} nodes{{{CARD}}}}}}}"), json!({ "n": n, "after": after }))?;
            let page = &said["one"]["parts"];
            all.extend(cards(page));
            let more = page["pageInfo"]["hasNextPage"] == true;
            if !more || all.len() >= LISTED {
                return Ok(Cards { cards: all, more });
            }
            after = page["pageInfo"]["endCursor"].clone();
        }
    }

    /// Look for words, or for the issue that is named. Without a repository it is
    /// looked for in those of the person and of the organisations they are in, for
    /// the rest of GitHub is not their work.
    pub fn find(&self, query: &str, project: Option<&str>) -> Result<Cards, String> {
        let query = query.trim();
        let project = project.map(repo).transpose()?;
        let number = query.trim_start_matches('#');
        let named = if query.contains('#') && !query.starts_with('#') || query.contains("/milestone/") { Some(query.to_string()) }
            else { project.as_ref().filter(|_| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit())).map(|p| format!("{p}#{number}")) };
        if let Some(one) = named.filter(|k| Which::read(k).is_ok()).map(|k| self.these(&[k])).transpose()?.and_then(|m| m.into_values().next()) {
            return Ok(Cards { cards: vec![one], more: false });
        }
        let within = match project {
            Some(p) => format!("repo:{p}"),
            None => {
                let said = self.asked("{viewer{login organizations(first:50){nodes{login}}}}", json!({}), true)?;
                let mut all = vec![format!("user:{}", self.login)];
                all.extend(list(&said["viewer"]["organizations"]["nodes"]).filter_map(|o| Some(format!("org:{}", text(&o["login"])?))));
                format!("({})", all.join(" OR "))
            }
        };
        self.searched(&format!("{within} {}", words(query)), FOUND, None)
    }

    /// What can stand in a filter: `labels owner/name`, and so on.
    pub fn choices(&self, ask: &str, typed: &str) -> Result<Vec<Choice>, String> {
        let (what, of) = ask.split_once(' ').ok_or("There is nothing to choose from here.")?;
        let of = repo(of)?;
        let typed = typed.trim().to_lowercase();
        let all: Vec<String> = match what {
            "labels" => self.labels(&of, None)?,
            "milestone" => {
                let said = self.within(&of, "", "milestones(first:100,orderBy:{field:NUMBER,direction:DESC}){nodes{title}}", json!({}))?;
                list(&said["milestones"]["nodes"]).filter_map(|m| text(&m["title"])).collect()
            }
            "issuetype" => types_in(&self.within(&of, "", TYPES, json!({}))?),
            "assignee" => return Ok(self.people(&of, &typed)?.into_iter().map(|p| Choice { value: p.id, name: p.name }).collect()),
            _ => return Err("There is nothing to choose from here.".into()),
        };
        Ok(all.into_iter().filter(|n| n.to_lowercase().contains(&typed)).map(|n| Choice { value: n.clone(), name: n }).collect())
    }

    /// `first` is the first page of them, where it was read with something else.
    fn labels(&self, of: &str, mut first: Option<Value>) -> Result<Vec<String>, String> {
        let (mut all, mut after) = (Vec::new(), Value::Null);
        // Some have hundreds. Past five pages of them nobody reads on.
        for _ in 0..5 {
            let said = match first.take() {
                Some(v) => v,
                None => self.within(of, ",$after:String", &format!("labels(first:100,after:$after,{LABELS}"), json!({ "after": after }))?,
            };
            all.extend(list(&said["labels"]["nodes"]).filter_map(|l| text(&l["name"])));
            if said["labels"]["pageInfo"]["hasNextPage"] != true {
                break;
            }
            after = said["labels"]["pageInfo"]["endCursor"].clone();
        }
        Ok(all)
    }

    /// Whom an issue can be given to. `of` is it or its repository.
    pub fn people(&self, of: &str, query: &str) -> Result<Vec<Person>, String> {
        let of = Which::read(of).map(|w| w.repo().to_string()).or_else(|_| repo(of))?;
        let said = self.within(&of, ",$q:String", "assignableUsers(first:50,query:$q){nodes{login avatarUrl(size:64)}}", json!({ "q": query.trim() }))?;
        Ok(list(&said["assignableUsers"]["nodes"]).filter_map(person).collect())
    }

    pub fn open_issue(&self, raw: &str) -> Result<Opened, String> {
        let which = Which::read(raw)?;
        let (of, n) = match &which {
            Which::Issue(of, n) => (of, *n),
            Which::Milestone(of, n) => {
                let v = self.stone_at(of, *n)?;
                let card = stone(&v).ok_or("GitHub said something else than a milestone.")?;
                return Ok(Opened {
                    moves: moves(&card, true),
                    card,
                    body: text(&v["description"]).unwrap_or_default(),
                    by: text(&v["creator"]["login"]).unwrap_or_default(),
                    created: text(&v["createdAt"]).unwrap_or_default(),
                    links: Vec::new(), attachments: Vec::new(), comments: Vec::new(), earlier: 0, watched: false,
                    lacks: vec!["links", "files", "comments", "time", "history", "watch"],
                });
            }
        };
        let v = self.issue(of, n, &format!(
            "{CARD} body createdAt author{{login}} viewerSubscription comments(last:100){{totalCount nodes{{fullDatabaseId viewerDidAuthor createdAt body author{{login avatarUrl(size:64)}}}}}} \
             blockedBy(first:50){{nodes{{{CARD}}}}} blocking(first:50){{nodes{{{CARD}}}}}"))?;
        let mut card = card(&v).ok_or("There is no such issue, or none this account may see.")?;
        // Its milestone is a field of its own here.
        card.parent = card.parent.filter(|p| p.key.contains('#'));
        let comments: Vec<Comment> = list(&v["comments"]["nodes"]).filter_map(comment).collect();
        let key = card.key.clone();
        let mut links: Vec<Linked> = cards(&v["blockedBy"]).into_iter().map(|c| Linked { id: format!("{key} {}", c.key), how: "is blocked by".into(), card: c }).collect();
        links.extend(cards(&v["blocking"]).into_iter().map(|c| Linked { id: format!("{} {key}", c.key), how: "blocks".into(), card: c }));
        Ok(Opened {
            moves: moves(&card, false),
            body: text(&v["body"]).unwrap_or_default(),
            by: text(&v["author"]["login"]).unwrap_or_default(),
            created: text(&v["createdAt"]).unwrap_or_default(),
            links,
            attachments: Vec::new(),
            earlier: v["comments"]["totalCount"].as_u64().unwrap_or(0).saturating_sub(comments.len() as u64),
            comments,
            watched: v["viewerSubscription"] == "SUBSCRIBED",
            // GitHub takes files only on its own page, and keeps no time.
            lacks: vec!["files", "time"],
            card,
        })
    }

    pub fn issue_moves(&self, raw: &str) -> Result<Vec<Move>, String> {
        let card = self.these(&[raw.to_string()])?.into_values().next().ok_or("There is no such issue, or none this account may see.")?;
        Ok(moves(&card, matches!(Which::read(raw)?, Which::Milestone(..))))
    }

    pub fn move_issue(&self, raw: &str, to: &str) -> Result<(), String> {
        let body = match to {
            "open" => json!({ "state": "open" }),
            "completed" | "not_planned" => json!({ "state": "closed", "state_reason": to }),
            _ => return Err("GitHub has no such state.".into()),
        };
        match Which::read(raw)? {
            Which::Issue(of, n) => self.rest("PATCH", &format!("repos/{of}/issues/{n}"), Some(&body))?,
            Which::Milestone(of, n) => self.rest("PATCH", &format!("repos/{of}/milestones/{n}"), Some(&json!({ "state": body["state"] })))?,
        };
        Ok(())
    }

    pub fn comment(&self, raw: &str, body: &str) -> Result<Comment, String> {
        let Which::Issue(of, n) = Which::read(raw)? else { return Err("A milestone has no comments.".into()) };
        if body.trim().is_empty() {
            return Err("There is nothing in the comment.".into());
        }
        let v = self.rest("POST", &format!("repos/{of}/issues/{n}/comments"), Some(&json!({ "body": body })))?;
        Ok(Comment { mine: true, rough: false, id: v["id"].to_string(), by: self.login.clone(), picture: text(&v["user"]["avatar_url"]), at: text(&v["created_at"]).unwrap_or_default(), body: body.into() })
    }

    fn comment_at(raw: &str, comment: &str) -> Result<String, String> {
        if comment.is_empty() || !comment.chars().all(|c| c.is_ascii_digit()) {
            return Err("There is no such comment.".into());
        }
        Ok(format!("repos/{}/issues/comments/{comment}", Which::read(raw)?.repo()))
    }

    pub fn rewrite(&self, raw: &str, comment: &str, body: &str) -> Result<(), String> {
        if body.trim().is_empty() {
            return Err("There is nothing in the comment.".into());
        }
        self.rest("PATCH", &Self::comment_at(raw, comment)?, Some(&json!({ "body": body }))).map(|_| ())
    }

    pub fn uncomment(&self, raw: &str, comment: &str) -> Result<(), String> {
        self.rest("DELETE", &Self::comment_at(raw, comment)?, None).map(|_| ())
    }

    pub fn watch(&self, raw: &str, on: bool) -> Result<(), String> {
        let id = self.node(raw)?;
        self.ask("mutation($id:ID!,$to:SubscriptionState!){updateSubscription(input:{subscribableId:$id,state:$to}){clientMutationId}}", json!({ "id": id, "to": if on { "SUBSCRIBED" } else { "UNSUBSCRIBED" } }))?;
        Ok(())
    }

    pub fn relations(&self) -> Vec<Relation> {
        vec![Relation { id: "blocks".into(), outward: "blocks".into(), inward: "is blocked by".into() }]
    }

    fn blocks(&self, mutation: &str, blocker: &str, blocked: &str) -> Result<(), String> {
        let (by, it) = (self.node(blocker)?, self.node(blocked)?);
        self.ask(&format!("mutation($it:ID!,$by:ID!){{{mutation}(input:{{issueId:$it,blockingIssueId:$by}}){{clientMutationId}}}}"), json!({ "it": it, "by": by }))?;
        Ok(())
    }

    pub fn link(&self, from: &str, to: &str) -> Result<(), String> {
        if from == to {
            return Err("An issue cannot be linked to itself.".into());
        }
        self.blocks("addBlockedBy", from, to)
    }

    pub fn unlink(&self, link: &str) -> Result<(), String> {
        let (blocked, blocker) = link.split_once(' ').ok_or("There is no such link.")?;
        self.blocks("removeBlockedBy", blocker, blocked)
    }

    pub fn changes(&self, raw: &str) -> Result<Vec<Change>, String> {
        let Which::Issue(of, n) = Which::read(raw)? else { return Ok(Vec::new()) };
        let v = self.issue(&of, n, &format!("timelineItems(last:100,itemTypes:[{EVENTS}]){{nodes{{{EVENT}}}}}"))?;
        let mut all: Vec<Change> = list(&v["timelineItems"]["nodes"]).filter_map(change).collect();
        all.reverse();
        Ok(all)
    }

    /// What others did to it since then.
    pub fn news(&self, raw: &str, since: &str) -> Result<News, String> {
        let Which::Issue(of, n) = Which::read(raw)? else { return Ok(News { changes: 1, ..News::default() }) };
        let v = self.within(&of, ",$n:Int!,$since:DateTime!", &format!(
            "issue(number:$n){{comments(last:50){{nodes{{createdAt viewerDidAuthor}}}} timelineItems(last:100,since:$since,itemTypes:[{EVENTS}]){{nodes{{{EVENT}}}}}}}"), json!({ "n": n, "since": since }))?["issue"].clone();
        // Both are written the same way, in the same zone.
        let mut news = News { comments: list(&v["comments"]["nodes"]).filter(|c| c["viewerDidAuthor"] != true && c["createdAt"].as_str().is_some_and(|at| at > since)).count(), ..News::default() };
        for c in list(&v["timelineItems"]["nodes"]).filter_map(change).filter(|c| c.by != self.login && c.at.as_str() > since) {
            if c.what == "the state" { news.state = Some(c.to) } else { news.changes += 1 }
        }
        Ok(news)
    }

    /// The types an issue can be made with. A milestone is above them all.
    pub fn types(&self, of: &str) -> Result<Vec<Type>, String> {
        let of = repo(of)?;
        let mut all: Vec<Type> = types_in(&self.within(&of, "", TYPES, json!({}))?).into_iter().map(|n| Type { id: n.clone(), name: n, subtask: false, level: 0 }).collect();
        if all.is_empty() {
            all.push(Type { id: PLAIN.into(), name: ISSUE.into(), subtask: false, level: 0 });
        }
        all.push(Type { id: MILESTONE.into(), name: MILESTONE.into(), subtask: false, level: 1 });
        Ok(all)
    }

    /// What is asked for when one is made.
    pub fn fields_for(&self, of: &str, kind: &str) -> Result<Vec<Field>, String> {
        let of = repo(of)?;
        let mut all = vec![field("summary", "Title", Kind::Line, Value::Null), field("description", "Description", Kind::Text, Value::Null)];
        if kind == MILESTONE {
            all.push(Field { required: false, ..field("due", "Due", Kind::Date, Value::Null) });
            return Ok(all);
        }
        all.push(field("assignees", "Assignees", Kind::People, Value::Null));
        all.push(field("parent", "Part of", Kind::Issue, Value::Null));
        all.extend(self.offered(&of, &self.within(&of, "", &offers(), json!({}))?)?);
        Ok(all)
    }

    /// Those that are chosen from what the repository has, which was asked for [`offers`].
    fn offered(&self, of: &str, said: &Value) -> Result<Vec<Field>, String> {
        let labels = self.labels(of, Some(said.clone()))?;
        let stones = list(&said["milestones"]["nodes"]).filter_map(|m| Some((m["number"].as_u64()?, text(&m["title"])?)));
        let v = &said["issue"];
        let one = |id: &str, name: &str, options: Vec<fields::Choice>, value: Value, kind: Kind| Field { options, ..field(id, name, kind, value) };
        let m = &v["milestone"];
        Ok(vec![
            one("labels", "Labels", labels.into_iter().map(|l| choice(l.clone(), l)).collect(), Value::Array(list(&v["labels"]["nodes"]).map(|l| json!({ "id": l["name"], "name": l["name"] })).collect()), Kind::Many),
            one("milestone", "Milestone", stones.map(|(n, t)| choice(n.to_string(), t)).collect(), m["number"].as_u64().map_or(Value::Null, |n| json!({ "id": n.to_string(), "name": m["title"] })), Kind::One),
        ])
    }

    pub fn issue_fields(&self, raw: &str) -> Result<Vec<Field>, String> {
        match Which::read(raw)? {
            Which::Milestone(of, n) => {
                let v = self.stone_at(&of, n)?;
                Ok(vec![
                    field("summary", "Title", Kind::Line, v["title"].clone()),
                    field("description", "Description", Kind::Text, v["description"].clone()),
                    field("due", "Due", Kind::Date, v["dueOn"].as_str().and_then(|d| d.get(..10)).map_or(Value::Null, |d| json!(d))),
                ])
            }
            Which::Issue(of, n) => {
                let said = self.within(&of, ",$n:Int!", &format!("issue(number:$n){{{CARD} body}} {}", offers()), json!({ "n": n }))?;
                let v = &said["issue"];
                let mut all = vec![
                    field("summary", "Title", Kind::Line, v["title"].clone()),
                    field("description", "Description", Kind::Text, v["body"].clone()),
                    field("assignees", "Assignees", Kind::People, Value::Array(list(&v["assignees"]["nodes"]).map(person_value).collect())),
                    field("parent", "Part of", Kind::Issue, Value::Null),
                ];
                let types = types_in(&said);
                if !types.is_empty() {
                    let now = &v["issueType"]["name"];
                    all.push(Field { options: types.into_iter().map(|t| choice(t.clone(), t)).collect(), ..field("issuetype", "Type", Kind::One, if now.is_null() { Value::Null } else { json!({ "id": now, "name": now }) }) });
                }
                all.extend(self.offered(&of, &said)?);
                Ok(all)
            }
        }
    }

    /// Put an issue under another, or under none.
    fn put_under(&self, raw: &str, up: &Value) -> Result<(), String> {
        let Which::Issue(of, n) = Which::read(raw)? else { return Err("A milestone is a part of nothing.".into()) };
        match text(up) {
            Some(up) => match Which::read(&up)? {
                Which::Milestone(there, m) if there == of => self.rest("PATCH", &format!("repos/{of}/issues/{n}"), Some(&json!({ "milestone": m }))).map(|_| ()),
                Which::Milestone(..) => Err("A milestone holds only issues of its own repository.".into()),
                issue => self.ask("mutation($up:ID!,$it:ID!){addSubIssue(input:{issueId:$up,subIssueId:$it,replaceParent:true}){clientMutationId}}", json!({ "up": self.node(&issue.key())?, "it": self.node(raw)? })).map(|_| ()),
            },
            None => {
                let v = self.issue(&of, n, "id parent{id}")?;
                let Some(was) = text(&v["parent"]["id"]) else { return Ok(()) };
                self.ask("mutation($up:ID!,$it:ID!){removeSubIssue(input:{issueId:$up,subIssueId:$it}){clientMutationId}}", json!({ "up": was, "it": v["id"] })).map(|_| ())
            }
        }
    }

    pub fn edit_issue(&self, raw: &str, given: &[Given]) -> Result<(), String> {
        let which = Which::read(raw)?;
        let (body, parent) = body_of(given, matches!(which, Which::Milestone(..)))?;
        if !body.is_empty() {
            let at = match &which { Which::Issue(of, n) => format!("repos/{of}/issues/{n}"), Which::Milestone(of, n) => format!("repos/{of}/milestones/{n}") };
            self.rest("PATCH", &at, Some(&Value::Object(body)))?;
        }
        parent.map_or(Ok(()), |up| self.put_under(raw, &up))
    }

    pub fn assign(&self, raw: &str, person: Option<&str>) -> Result<(), String> {
        self.edit_issue(raw, &[Given { id: "assignees".into(), kind: Kind::People, value: json!(person.into_iter().collect::<Vec<_>>()) }])
    }

    /// A new issue in the repository of `own`, of no type: not every repository has them.
    pub fn add_part(&self, own: &str, given: &[Given]) -> Result<Made, String> {
        let Which::Issue(of, _) = Which::read(own)? else { return Err("A milestone has no such parts.".into()) };
        self.make_issue(&of, PLAIN, given)
    }

    pub fn make_issue(&self, of: &str, kind: &str, given: &[Given]) -> Result<Made, String> {
        let of = repo(of)?;
        let (mut body, parent) = body_of(given, kind == MILESTONE)?;
        if !body.contains_key("title") {
            return Err("It needs a title.".into());
        }
        if kind == MILESTONE {
            let v = self.rest("POST", &format!("repos/{of}/milestones"), Some(&Value::Object(body)))?;
            return Ok(Made { key: Which::Milestone(of, v["number"].as_u64().ok_or("GitHub did not say what it is called.")?).key(), astray: None });
        }
        if kind != PLAIN {
            body.insert("type".into(), json!(kind));
        }
        body.retain(|_, v| !v.is_null());
        let v = self.rest("POST", &format!("repos/{of}/issues"), Some(&Value::Object(body)))?;
        let key = Which::Issue(of, v["number"].as_u64().ok_or("GitHub did not say what it is called.")?).key();
        // It is made by now, so what goes wrong after is said beside it.
        let astray = parent.filter(|p| !p.is_null()).and_then(|up| self.put_under(&key, &up).err()).map(|why| format!("It is not a part of {}. {why}", parent_name(given)));
        Ok(Made { key, astray })
    }

    /// An issue as the work of a task. A milestone is told with the issues in it.
    pub fn as_work(&self, raw: &str) -> Result<Task, String> {
        let which = Which::read(raw)?;
        let opened = self.open_issue(raw)?;
        let mut body = opened.body;
        let parts = self.parts(raw)?.cards;
        if !parts.is_empty() {
            let told: Vec<String> = parts.iter().map(|p| format!("- [{}] {} {}", if p.state.done { "x" } else { " " }, p.key, p.title)).collect();
            body = format!("{}\n\nIts parts:\n{}", body.trim(), told.join("\n")).trim().to_string();
        }
        Ok(Task {
            id: match &which { Which::Issue(_, n) => n.to_string(), Which::Milestone(_, n) => format!("milestone {n}") },
            title: opened.card.title,
            kind: KindId(String::new()),
            status: StepId(if opened.card.state.done { "closed" } else { "open" }.into()),
            project: String::new(),
            created: opened.created,
            resolved: opened.card.state.done.then_some(opened.card.updated),
            origin: TaskOrigin::Human,
            session: None,
            body,
            path: opened.card.url,
            damaged: None,
            conflict: false,
            labels: opened.card.labels,
        })
    }

    /// The project an issue is of, for what is remembered of it.
    pub fn place(&self, project: &str) -> String {
        format!("{}/{project}", self.site())
    }
}

fn parent_name(given: &[Given]) -> String {
    given.iter().find(|g| g.id == "parent").and_then(|g| text(&g.value)).unwrap_or_default()
}

fn comment(v: &Value) -> Option<Comment> {
    Some(Comment {
        mine: v["viewerDidAuthor"] == true,
        rough: false,
        id: text(&v["fullDatabaseId"]).or_else(|| v["fullDatabaseId"].as_u64().map(|n| n.to_string()))?,
        by: text(&v["author"]["login"]).unwrap_or_else(|| "Somebody who is gone".into()),
        picture: text(&v["author"]["avatarUrl"]),
        at: text(&v["createdAt"])?,
        body: text(&v["body"]).unwrap_or_default(),
    })
}

fn moves(card: &Card, stone: bool) -> Vec<Move> {
    let to = |id: &str, name: &str| Move { id: id.into(), to: State { id: id.into(), name: name.into(), done: id != "open" }, needs: Vec::new() };
    match (card.state.done, stone) {
        (true, _) => vec![to("open", "Open")],
        (false, true) => vec![to("completed", "Closed")],
        (false, false) => vec![to("completed", "Closed"), to("not_planned", "Not planned")],
    }
}

/// Answer what the window asks of an account, by the names it asks Jira by.
pub fn answer(hub: &Hub, method: &str, p: &Value) -> Result<Value, String> {
    let s = |name: &str| p[name].as_str().unwrap_or_default();
    let maybe = |name: &str| p[name].as_str();
    let keys = || -> Vec<String> { list(&p["keys"]).filter_map(text).collect() };
    let given = || serde_json::from_value::<Vec<Given>>(p["fields"].clone()).map_err(|e| e.to_string());
    fn said<T: Serialize>(v: T) -> Result<Value, String> {
        serde_json::to_value(v).map_err(|e| e.to_string())
    }
    match method {
        "list_jira_projects" => said(hub.projects(s("query"))?),
        "list_jira_issues" => said(hub.issues(s("jql"))?),
        "read_jira_issues" => said(hub.these(&keys())?),
        "read_jira_news" => said(hub.news(s("key"), s("since"))?),
        "list_jira_choices" => said(hub.choices(s("field"), s("typed"))?),
        "list_jira_parts" => said(hub.parts(s("key"))?),
        "count_jira_parts" => said(hub.count_parts(&keys())?),
        "find_jira_issues" => said(hub.find(s("query"), maybe("project"))?),
        "open_jira_issue" => said(hub.open_issue(s("key"))?),
        "list_jira_moves" => said(hub.issue_moves(s("key"))?),
        "move_jira_issue" => said(hub.move_issue(s("key"), s("transition"))?),
        "comment_jira_issue" => said(hub.comment(s("key"), s("body"))?),
        "rewrite_jira_comment" => said(hub.rewrite(s("key"), s("comment"), s("body"))?),
        "remove_jira_comment" => said(hub.uncomment(s("key"), s("comment"))?),
        "list_jira_people" => said(hub.people(s("key"), s("query"))?),
        "assign_jira_issue" => said(hub.assign(s("key"), maybe("person"))?),
        "list_jira_types" => said(hub.types(s("project"))?),
        "read_jira_form" => said(hub.fields_for(s("project"), s("type"))?),
        "read_jira_fields" => said(hub.issue_fields(s("key"))?),
        "edit_jira_issue" => said(hub.edit_issue(s("key"), &given()?)?),
        "create_jira_issue" => said(hub.make_issue(s("project"), s("type"), &given()?)?),
        "list_jira_relations" => said(hub.relations()),
        "link_jira_issues" => said(hub.link(s("from"), s("to"))?),
        "unlink_jira_issues" => said(hub.unlink(s("link"))?),
        "watch_jira_issue" => said(hub.watch(s("key"), p["on"] == true)?),
        "list_jira_changes" => said(hub.changes(s("key"))?),
        // It has neither: no boards without its projects, and no filters it would tell of.
        "list_jira_boards" | "list_jira_filters" | "list_jira_fields" | "list_jira_sprints" => said(Vec::<()>::new()),
        _ => Err("GitHub has nothing of the kind.".into()),
    }
}

#[cfg(test)]
#[path = "hub_tests.rs"]
mod tests;
