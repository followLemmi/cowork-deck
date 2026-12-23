//! The Jira page: every project and board the account can open.
//!
//! All of this is the person's, by their own hand, so no workspace's scope narrows it
//! (ADR-0025) and none of it is among the tools of an agent.

use super::http::{Http, Refusal};
use super::{adf, fields, lock, Accounts, JiraProvider, Scope};
use crate::tasks::model::Task;
use crate::tasks::provider::TaskProvider;
use base64::{prelude::BASE64_STANDARD, Engine};
use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const CARD: &str = "summary,status,labels,updated,issuetype,project,assignee,priority,parent";
/// As many as a board shows. Past that it is said that there are more.
const CARDS: usize = 500;
const FOUND: usize = 50;
/// As many issues as a list shows.
const LISTED: usize = 500;
/// As many parts as are counted for one page of issues.
const COUNTED: usize = 2000;
const PAGE: usize = 50;
const COMMENTS: usize = 100;
const PICTURE: u64 = 5 * 1024 * 1024;
const FACE: u64 = 512 * 1024;
/// Not SVG, which is a program as well.
const PICTURES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
/// What was done long ago is not on a board that has no sprints.
const RECENT: &str = "(statusCategory != Done OR updated >= -14d)";

#[derive(Debug, PartialEq, Serialize)]
pub struct Board {
    pub id: u64,
    pub name: String,
    /// It is worked on in sprints.
    pub sprints: bool,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Column {
    pub name: String,
    /// The ids of the states in it.
    pub states: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<u64>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Sprint {
    pub id: u64,
    pub name: String,
    pub active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
}

/// One of the board's own filters.
#[derive(Debug, PartialEq, Serialize)]
pub struct Quick {
    pub id: u64,
    pub name: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Laid {
    pub columns: Vec<Column>,
    pub sprints: Vec<Sprint>,
    pub filters: Vec<Quick>,
    /// Its cards have an order that can be changed.
    pub ranked: bool,
}

/// Which of a board's cards.
#[derive(Debug, Default, Deserialize)]
pub struct Which {
    #[serde(default)]
    pub sprint: Option<u64>,
    #[serde(default)]
    pub backlog: bool,
    /// Only those of this project. A board shows what its filter finds, and that may be
    /// the work of several.
    #[serde(default)]
    pub project: Option<String>,
    /// Ids of its own filters. A card has to pass all of them.
    #[serde(default)]
    pub filters: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Person {
    pub id: String,
    pub name: String,
    /// Where their picture is, for [`face`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct State {
    pub id: String,
    pub name: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Card {
    pub key: String,
    pub title: String,
    pub url: String,
    pub project: String,
    pub state: State,
    pub kind: String,
    pub labels: Vec<String>,
    pub updated: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assignee: Option<Person>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    /// The epic it is part of, or the issue it is a subtask of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<Named>,
    /// How many it has, where the tracker says so along with it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parts: Option<Parts>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Named {
    pub key: String,
    pub title: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Cards {
    pub cards: Vec<Card>,
    /// There are more than were read.
    pub more: bool,
}

/// A state an issue can go to from the one it is in.
#[derive(Debug, PartialEq, Serialize)]
pub struct Move {
    /// The transition's id.
    pub id: String,
    pub to: State,
    /// What Jira wants to be told with it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<fields::Field>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Comment {
    /// This account wrote it.
    pub mine: bool,
    /// Written back from here it would lose something.
    pub rough: bool,
    pub id: String,
    pub by: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    pub at: String,
    pub body: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Attachment {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub url: String,
    /// It is a picture that can be shown.
    pub picture: bool,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Made {
    pub key: String,
    /// Why it is not in the sprint it was made for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub astray: Option<String>,
}

/// Something issues can be looked for by.
#[derive(Debug, PartialEq, Serialize)]
pub struct Sieve {
    pub name: String,
    /// What JQL calls it.
    pub jql: String,
    /// What to call it when asking for its values.
    pub ask: String,
    /// `pick` from values that can be asked for, `date`, `number`, `text` to look for
    /// words in, or `word` for a value that has to be known.
    pub kind: &'static str,
    /// Its values are people.
    pub people: bool,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Choice {
    pub value: String,
    pub name: String,
}

/// A filter somebody keeps in Jira.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Saved {
    pub id: String,
    pub name: String,
    pub jql: String,
}

/// How many issues name one as their parent, and how many of those are done.
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize)]
pub struct Parts {
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Linked {
    pub id: String,
    /// As Jira says it: "blocks", "is blocked by".
    pub how: String,
    pub card: Card,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Opened {
    pub card: Card,
    pub body: String,
    pub by: String,
    pub created: String,
    /// What it is linked to, and how.
    pub links: Vec<Linked>,
    pub attachments: Vec<Attachment>,
    /// The newest last.
    pub comments: Vec<Comment>,
    /// How many older ones were not read.
    pub earlier: u64,
    pub moves: Vec<Move>,
    /// Whether this account is told of what happens to it.
    pub watched: bool,
    /// What the tracker has no place for on it: `files`, `time`, and so on.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lacks: Vec<&'static str>,
}

pub(crate) fn text(v: &Value) -> Option<String> {
    v.as_str().filter(|t| !t.is_empty()).map(str::to_string)
}

pub(crate) fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

/// Jira gives an id as a number in one place and as text in another.
pub(super) fn id(v: &Value) -> Option<String> {
    text(v).or_else(|| v.as_u64().map(|n| n.to_string()))
}

fn state(v: &Value) -> State {
    State { id: id(&v["id"]).unwrap_or_default(), name: text(&v["name"]).unwrap_or_default(), done: v["statusCategory"]["key"] == "done" }
}

fn card(site: &str, issue: &Value) -> Option<Card> {
    let (key, f) = (text(&issue["key"])?, &issue["fields"]);
    let name = |v: &Value| text(&v["name"]);
    Some(Card {
        url: format!("https://{site}/browse/{key}"),
        title: text(&f["summary"]).unwrap_or_default(),
        project: text(&f["project"]["key"]).or_else(|| Some(key.rsplit_once('-')?.0.to_string())).unwrap_or_default(),
        state: state(&f["status"]),
        kind: name(&f["issuetype"]).unwrap_or_default(),
        labels: list(&f["labels"]).filter_map(text).collect(),
        updated: text(&f["updated"]).unwrap_or_default(),
        assignee: person(&f["assignee"]),
        priority: name(&f["priority"]),
        parent: text(&f["parent"]["key"]).map(|key| Named { key, title: text(&f["parent"]["fields"]["summary"]).unwrap_or_default() }),
        parts: None,
        key,
    })
}

/// A key stands in an address, so it has to be one.
pub(crate) fn key(raw: &str) -> Result<String, String> {
    let key = raw.trim().to_ascii_uppercase();
    let good = key.rsplit_once('-').is_some_and(|(project, n)| super::project(project).is_ok() && !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    if good { Ok(key) } else { Err(format!("“{}” is not the key of an issue. It looks like SHOP-12.", raw.trim())) }
}

/// What a person typed, as words Jira looks for. The signs of its query language are
/// taken out, so that none of them is an error or means something.
fn words(raw: &str) -> String {
    let plain: String = raw.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let mut all: Vec<String> = plain.split_whitespace().map(str::to_string).collect();
    // The last may be half typed.
    if let Some(last) = all.last_mut() {
        last.push('*');
    }
    all.join(" ")
}

/// All of a list that comes in pages by number, up to about `limit`, and whether there is more.
pub(super) fn pages(http: &Http, path: &str, query: &[(&str, &str)], of: &str, limit: usize) -> Result<(Vec<Value>, bool), Refusal> {
    let mut all: Vec<Value> = Vec::new();
    loop {
        let from = all.len().to_string();
        let size = PAGE.to_string();
        let mut ask = vec![("startAt", from.as_str()), ("maxResults", size.as_str())];
        ask.extend_from_slice(query);
        let said = http.get(path, &ask)?;
        let page = said[of].as_array().cloned().unwrap_or_default();
        let got = page.len();
        all.extend(page);
        // Some lists say how many there are, some that this was the last page.
        let over = got == 0 || said["isLast"] == true || said["total"].as_u64().is_some_and(|t| all.len() as u64 >= t)
            || (said["isLast"].is_null() && said["total"].is_null() && got < PAGE);
        if over || all.len() >= limit {
            all.truncate(limit);
            return Ok((all, !over));
        }
    }
}

/// A picture as an address with all of it inside.
fn shown(bytes: &[u8]) -> Result<String, String> {
    // By what it is, since its name and type are whatever somebody said they were.
    let kind = match bytes {
        [0x89, b'P', b'N', b'G', ..] => "png",
        [0xff, 0xd8, ..] => "jpeg",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        _ => return Err("This is not a picture.".into()),
    };
    Ok(format!("data:image/{kind};base64,{}", BASE64_STANDARD.encode(bytes)))
}

/// Somebody's picture, by the address Jira gave for it.
pub fn face(url: &str) -> Result<String, String> {
    shown(&super::http::face(url, FACE)?)
}

/// All that a search finds, up to `limit`, and whether there is more.
fn searched(http: &Http, jql: &str, fields: &str, limit: usize) -> Result<(Vec<Value>, bool), Refusal> {
    let fields: Vec<&str> = fields.split(',').collect();
    let (mut all, mut token) = (Vec::new(), None::<String>);
    loop {
        let mut ask = json!({ "jql": jql, "maxResults": 100, "fields": fields });
        if let Some(token) = &token {
            ask["nextPageToken"] = json!(token);
        }
        let said = http.post("/rest/api/3/search/jql", &ask)?;
        all.extend(list(&said["issues"]).cloned());
        token = text(&said["nextPageToken"]);
        if token.is_none() || all.len() >= limit {
            let more = token.is_some() || all.len() > limit;
            all.truncate(limit);
            return Ok((all, more));
        }
    }
}

fn sieve(field: &Value) -> Option<Sieve> {
    if field["searchable"] == "false" {
        return None;
    }
    let jql = text(&field["value"])?;
    let has = |what: &str, name: &str| list(&field[what]).any(|t| t.as_str().is_some_and(|t| if what == "types" { t.ends_with(name) } else { t == name }));
    let kind = if has("types", "Date") { "date" }
        else if field["auto"] == "true" { "pick" }
        else if has("operators", "~") { "text" }
        else if has("operators", ">") && has("types", "Number") { "number" }
        else { "word" };
    // “Story Points - cf[10016]” is “Story Points” to a person.
    let name = text(&field["displayName"]).unwrap_or_else(|| jql.clone());
    let name = name.split(" - ").next().unwrap_or_default().trim_matches('"').to_string();
    Some(Sieve { name, ask: text(&field["cfid"]).unwrap_or_else(|| jql.clone()), kind, people: has("types", "User"), jql })
}

/// Words Jira has marked what was typed in, as they are read.
fn unmarked(html: &str) -> String {
    let mut out = String::new();
    let mut within = false;
    for c in html.chars() {
        match c {
            '<' => within = true,
            '>' if within => within = false,
            c if !within => out.push(c),
            _ => {}
        }
    }
    for (code, sign) in [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")] {
        out = out.replace(code, sign);
    }
    out
}

pub(super) fn person(v: &Value) -> Option<Person> {
    Some(Person { id: text(&v["accountId"])?, name: text(&v["displayName"]).unwrap_or_default(), picture: text(&v["avatarUrls"]["48x48"]) })
}

fn moves(http: &Http, key: &str) -> Result<Vec<Move>, Refusal> {
    let said = http.get(&format!("/rest/api/3/issue/{key}/transitions"), &[("expand", "transitions.fields")])?;
    Ok(list(&said["transitions"]).filter_map(|t| Some(Move {
        id: id(&t["id"])?, to: state(&t["to"]), needs: fields::asked_of(&t["fields"]).into_iter().filter(|f| f.required && !f.preset).collect(),
    })).collect())
}

impl Accounts {
    /// `ask`, where it is about boards. They are another part of Jira, with scopes of
    /// their own, and a token without them is answered like one that has expired.
    pub(super) fn board<T>(&self, account: &str, f: impl FnOnce(&Http) -> Result<T, Refusal>) -> Result<T, String> {
        let scoped = self.account(account)?.cloud.is_some();
        self.ask(account, |http| match f(http) {
            Err(Refusal::Unknown) if scoped => Ok(Err("This token's scopes do not cover boards. Make one without scopes, and put it in, in the project's settings.".to_string())),
            said => said.map(Ok),
        })?
    }

    /// The boards of a project.
    pub fn boards(&self, account: &str, project: &str) -> Result<Vec<Board>, String> {
        let project = super::project(project)?;
        let (all, _) = self.board(account, |http| pages(http, "/rest/agile/1.0/board", &[("projectKeyOrId", &project)], "values", 200))?;
        // A board of a newer kind of project says neither: it has sprints if it can be
        // asked for them, which is found out when it is opened.
        Ok(all.iter().filter_map(|b| Some(Board { id: b["id"].as_u64()?, name: text(&b["name"])?, sprints: b["type"] == "scrum" })).collect())
    }

    /// How a board is laid out.
    pub fn open_board(&self, account: &str, board: u64) -> Result<Laid, String> {
        let at = format!("/rest/agile/1.0/board/{board}");
        self.board(account, |http| {
            let said = http.get(&format!("{at}/configuration"), &[])?;
            let columns = list(&said["columnConfig"]["columns"]).map(|c| Column {
                name: text(&c["name"]).unwrap_or_default(),
                states: list(&c["statuses"]).filter_map(|s| id(&s["id"])).collect(),
                max: c["max"].as_u64(),
            }).collect();
            // One without sprints refuses to be asked for them, and that is an answer.
            let sprints = match pages(http, &format!("{at}/sprint"), &[("state", "active,future")], "values", 100) {
                Err(Refusal::Wrong(_) | Refusal::Missing(_)) => Vec::new(),
                said => said?.0,
            };
            let filters = match pages(http, &format!("{at}/quickfilter"), &[], "values", 100) {
                Err(Refusal::Wrong(_) | Refusal::Missing(_) | Refusal::Forbidden(_)) => Vec::new(),
                said => said?.0,
            };
            Ok(Laid {
                columns,
                sprints: sprints.iter().filter_map(|s| Some(Sprint {
                    id: s["id"].as_u64()?, name: text(&s["name"])?, active: s["state"] == "active", goal: text(&s["goal"]), end: text(&s["endDate"]),
                })).collect(),
                filters: filters.iter().filter_map(|f| Some(Quick { id: f["id"].as_u64()?, name: text(&f["name"])? })).collect(),
                ranked: !said["ranking"]["rankCustomFieldId"].is_null(),
            })
        })
    }

    /// The cards of a board, in its order.
    pub fn board_cards(&self, account: &str, board: u64, which: &Which) -> Result<Cards, String> {
        let site = self.account(account)?.site;
        let within = which.project.as_deref().map(super::project).transpose()?;
        let at = format!("/rest/agile/1.0/board/{board}");
        self.board(account, |http| {
            let mut only: Vec<String> = within.iter().map(|p| format!("project = \"{p}\"")).collect();
            if which.sprint.is_none() && !which.backlog {
                only.push(RECENT.to_string());
            }
            for filter in &which.filters {
                if let Some(jql) = text(&http.get(&format!("{at}/quickfilter/{filter}"), &[])?["jql"]) {
                    only.push(format!("({jql})"));
                }
            }
            let path = match which.sprint {
                Some(sprint) => format!("{at}/sprint/{sprint}/issue"),
                None if which.backlog => format!("{at}/backlog"),
                None => format!("{at}/issue"),
            };
            let jql = only.join(" AND ");
            let mut query = vec![("fields", CARD)];
            if !jql.is_empty() {
                query.push(("jql", &jql));
            }
            let (all, more) = pages(http, &path, &query, "issues", CARDS)?;
            Ok(Cards { cards: all.iter().filter_map(|i| card(&site, i)).collect(), more })
        })
    }

    /// The issues a query finds. What is wrong with one is said in Jira's words.
    pub fn issues(&self, account: &str, jql: &str) -> Result<Cards, String> {
        let site = self.account(account)?.site;
        let (all, more) = self.ask(account, |http| searched(http, jql.trim(), CARD, LISTED))?;
        Ok(Cards { cards: all.iter().filter_map(|i| card(&site, i)).collect(), more })
    }

    /// These issues, by the keys they were asked for by. One that was moved to another
    /// project answers to the key it had. One that is gone is not in the answer.
    pub fn these(&self, account: &str, raw: &[String]) -> Result<BTreeMap<String, Card>, String> {
        let site = self.account(account)?.site;
        let keys: Vec<String> = raw.iter().map(|k| key(k)).collect::<Result<_, _>>()?;
        let fields: Vec<&str> = CARD.split(',').collect();
        self.ask(account, |http| {
            let mut found = BTreeMap::new();
            for some in keys.chunks(100) {
                let said = http.post("/rest/api/3/issue/bulkfetch", &json!({ "issueIdsOrKeys": some, "fields": fields }))?;
                found.extend(list(&said["issues"]).filter_map(|i| card(&site, i)).map(|c| (c.key.clone(), c)));
            }
            // It does not say which of them had another key, so those are asked for one by one.
            for key in &keys {
                if !found.contains_key(key) {
                    match http.get(&format!("/rest/api/3/issue/{key}"), &[("fields", CARD)]) {
                        Ok(issue) => found.extend(card(&site, &issue).map(|c| (key.clone(), c))),
                        Err(Refusal::Missing(_)) => {}
                        Err(why) => return Err(why),
                    }
                }
            }
            found.retain(|k, _| keys.contains(k));
            Ok(found)
        })
    }

    /// Whether an issue is known to be done. Where it cannot be asked it is not.
    pub fn is_done(&self, site: &str, raw: &str) -> bool {
        let account = self.list().ok().and_then(|all| all.into_iter().find(|a| a.site == site));
        account.and_then(|a| self.these(&a.id, &[raw.to_string()]).ok()).is_some_and(|found| found.values().any(|c| c.state.done))
    }

    /// All that the issues of the site can be looked for by, its own fields included.
    pub fn sieves(&self, account: &str) -> Result<Vec<Sieve>, String> {
        let said = self.ask(account, |http| http.get("/rest/api/3/jql/autocompletedata", &[]))?;
        let mut all: Vec<Sieve> = list(&said["visibleFieldNames"]).filter_map(sieve).collect();
        all.sort_by_key(|s| s.name.to_lowercase());
        // Some are there by their name and by their number.
        all.dedup_by(|b, a| a.name == b.name && a.ask == b.ask);
        Ok(all)
    }

    /// Values of a field that begin with or hold what was typed.
    pub fn choices(&self, account: &str, field: &str, typed: &str) -> Result<Vec<Choice>, String> {
        let said = self.ask(account, |http| http.get("/rest/api/3/jql/autocompletedata/suggestions", &[("fieldName", field), ("fieldValue", typed.trim())]))?;
        Ok(list(&said["results"]).filter_map(|r| {
            let value = text(&r["value"])?;
            let bare = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(&value).to_string();
            Some(Choice { name: text(&r["displayName"]).map_or_else(|| bare.clone(), |n| unmarked(&n)), value: bare })
        }).collect())
    }

    /// The filters this person keeps in Jira: those with a star, then their own.
    pub fn saved_filters(&self, account: &str) -> Result<Vec<Saved>, String> {
        self.ask(account, |http| {
            let mut all: Vec<Saved> = Vec::new();
            for at in ["/rest/api/3/filter/favourite", "/rest/api/3/filter/my"] {
                for f in list(&http.get(at, &[])?) {
                    if let (Some(id), Some(name), Some(jql)) = (id(&f["id"]), text(&f["name"]), text(&f["jql"])) {
                        if !all.iter().any(|s| s.id == id) {
                            all.push(Saved { id, name, jql });
                        }
                    }
                }
            }
            Ok(all)
        })
    }

    /// The issues that name this one as their parent, whatever project they are in and
    /// whatever the two are called.
    pub fn parts(&self, account: &str, raw: &str) -> Result<Cards, String> {
        let (site, key) = (self.account(account)?.site, key(raw)?);
        let (all, more) = self.ask(account, |http| searched(http, &format!("parent = \"{key}\" ORDER BY created ASC"), CARD, LISTED))?;
        Ok(Cards { cards: all.iter().filter_map(|i| card(&site, i)).collect(), more })
    }

    /// How many parts each of these issues has. One that has none is not in the answer.
    pub fn count_parts(&self, account: &str, raw: &[String]) -> Result<BTreeMap<String, Parts>, String> {
        let keys: Vec<String> = raw.iter().map(|k| key(k).map(|k| format!("\"{k}\""))).collect::<Result<_, _>>()?;
        if keys.len() > 100 {
            return Err("Ask for a hundred at a time.".into());
        }
        let mut count = BTreeMap::<String, Parts>::new();
        if keys.is_empty() {
            return Ok(count);
        }
        let (all, _) = self.ask(account, |http| searched(http, &format!("parent IN ({})", keys.join(", ")), "parent,status", COUNTED))?;
        for f in all.iter().map(|i| &i["fields"]) {
            if let Some(parent) = text(&f["parent"]["key"]) {
                let of = count.entry(parent).or_default();
                of.total += 1;
                of.done += usize::from(state(&f["status"]).done);
            }
        }
        Ok(count)
    }

    /// Issues with these words in them, the last changed first, or the one with this key.
    /// Of one project, or of all the account can see.
    pub fn find(&self, account: &str, query: &str, project: Option<&str>) -> Result<Cards, String> {
        let site = self.account(account)?.site;
        let within = project.map(|p| super::project(p).map(|p| format!("project = \"{p}\" AND "))).transpose()?.unwrap_or_default();
        let words = words(query);
        if words.is_empty() {
            return Ok(Cards { cards: Vec::new(), more: false });
        }
        let ask = |http: &Http, jql: &str| http.post("/rest/api/3/search/jql", &json!({ "jql": jql, "maxResults": FOUND, "fields": CARD.split(',').collect::<Vec<_>>() }));
        let said = self.ask(account, |http| {
            // A key is looked for everywhere. One there is none of is an error to Jira,
            // and to a person something to look for as words.
            if let Ok(key) = key(query) {
                match ask(http, &format!("key = \"{key}\"")) {
                    Err(Refusal::Wrong(_)) => {}
                    said => return said,
                }
            }
            ask(http, &format!("{within}text ~ \"{words}\" ORDER BY updated DESC"))
        })?;
        Ok(Cards { cards: list(&said["issues"]).filter_map(|i| card(&site, i)).collect(), more: text(&said["nextPageToken"]).is_some() })
    }

    pub fn open_issue(&self, account: &str, raw: &str) -> Result<Opened, String> {
        let (site, key) = (self.account(account)?.site, key(raw)?);
        let fields = format!("{CARD},description,reporter,created,issuelinks,attachment,watches");
        // Only what it wrote itself is offered to be changed. Without this nothing is.
        let own = self.own(account).unwrap_or_default();
        self.ask(account, |http| {
            let at = format!("/rest/api/3/issue/{key}");
            let issue = http.get(&at, &[("fields", &fields)])?;
            // The newest first, or a long discussion would show its beginning.
            let said = http.get(&format!("{at}/comment"), &[("orderBy", "-created"), ("maxResults", &COMMENTS.to_string())])?;
            let f = &issue["fields"];
            let mut comments: Vec<Comment> = list(&said["comments"]).filter_map(|c| Some(Comment {
                id: id(&c["id"])?, mine: !own.is_empty() && c["author"]["accountId"] == own.as_str(), rough: !adf::comes_back(&c["body"]), by: text(&c["author"]["displayName"]).unwrap_or_default(), picture: text(&c["author"]["avatarUrls"]["48x48"]), at: text(&c["created"]).unwrap_or_default(), body: adf::to_markdown(&c["body"]),
            })).collect();
            comments.reverse();
            Ok(Opened {
                card: card(&site, &issue).ok_or_else(|| Refusal::Missing(String::new()))?,
                body: adf::to_markdown(&f["description"]),
                by: text(&f["reporter"]["displayName"]).unwrap_or_default(),
                created: text(&f["created"]).unwrap_or_default(),
                links: list(&f["issuelinks"]).filter_map(|l| {
                    let (how, to) = if l["outwardIssue"].is_null() { ("inward", "inwardIssue") } else { ("outward", "outwardIssue") };
                    Some(Linked { id: id(&l["id"]).unwrap_or_default(), how: text(&l["type"][how]).unwrap_or_default(), card: card(&site, &l[to])? })
                }).collect(),
                attachments: list(&f["attachment"]).filter_map(|a| {
                    let id = id(&a["id"])?;
                    Some(Attachment { url: format!("https://{site}/rest/api/3/attachment/content/{id}"), name: text(&a["filename"])?, size: a["size"].as_u64().unwrap_or(0),
                        picture: a["mimeType"].as_str().is_some_and(|m| PICTURES.contains(&m)) && a["size"].as_u64().is_some_and(|s| s <= PICTURE), id })
                }).collect(),
                earlier: said["total"].as_u64().unwrap_or(0).saturating_sub(comments.len() as u64),
                comments,
                moves: moves(http, &key)?,
                watched: f["watches"]["isWatching"] == true,
                lacks: Vec::new(),
            })
        })
    }

    /// Where an issue can go from the state it is in.
    pub fn issue_moves(&self, account: &str, raw: &str) -> Result<Vec<Move>, String> {
        let key = key(raw)?;
        self.ask(account, |http| moves(http, &key))
    }

    pub fn move_issue(&self, account: &str, raw: &str, transition: &str, given: &[fields::Given]) -> Result<(), String> {
        let (key, given) = (key(raw)?, fields::all_given(given)?);
        self.ask(account, |http| http.post(&format!("/rest/api/3/issue/{key}/transitions"), &if given.is_empty() {
            json!({ "transition": { "id": transition } })
        } else {
            json!({ "transition": { "id": transition }, "fields": given })
        }))?;
        Ok(())
    }

    /// Put an issue right before another in the order they share, or right after it.
    pub fn rank_issue(&self, account: &str, raw: &str, before: Option<&str>, after: Option<&str>) -> Result<(), String> {
        let mut body = json!({ "issues": [key(raw)?] });
        match (before, after) {
            (Some(to), None) => body["rankBeforeIssue"] = json!(key(to)?),
            (None, Some(to)) => body["rankAfterIssue"] = json!(key(to)?),
            _ => return Err("Say which issue it goes before, or which it goes after.".into()),
        }
        let said = self.board(account, |http| http.put("/rest/agile/1.0/issue/rank", &body))?;
        // It answers well even when it did not do it, and says so inside.
        let why: Vec<String> = list(&said["entries"]).flat_map(|e| list(&e["errors"])).filter_map(text).collect();
        if why.is_empty() { Ok(()) } else { Err(format!("Jira says: {}", why.join(" "))) }
    }

    pub fn comment(&self, account: &str, raw: &str, body: &str) -> Result<Comment, String> {
        let key = key(raw)?;
        if body.trim().is_empty() {
            return Err("There is nothing in the comment.".into());
        }
        let said = self.ask(account, |http| http.post(&format!("/rest/api/3/issue/{key}/comment"), &json!({ "body": adf::from_markdown(body) })))?;
        Ok(Comment {
            id: id(&said["id"]).unwrap_or_default(), mine: true, rough: false, by: text(&said["author"]["displayName"]).unwrap_or_default(), picture: text(&said["author"]["avatarUrls"]["48x48"]),
            at: text(&said["created"]).unwrap_or_default(), body: body.trim().to_string(),
        })
    }

    /// A picture that is attached to an issue, as an address with all of it inside.
    pub fn picture(&self, account: &str, raw: &str) -> Result<String, String> {
        if raw.is_empty() || !raw.chars().all(|c| c.is_ascii_digit()) {
            return Err("There is no such attachment.".into());
        }
        // Sent by the site itself: another host would be given the token.
        let bytes = self.ask(account, |http| http.file(&format!("/rest/api/3/attachment/content/{raw}"), &[("redirect", "false")], PICTURE))?;
        shown(&bytes)
    }

    /// Who can be given an issue, or any issue of a project.
    pub fn people(&self, account: &str, raw: &str, query: &str) -> Result<Vec<Person>, String> {
        let (of, key) = match key(raw) {
            Ok(key) => ("issueKey", key),
            Err(why) => ("project", super::project(raw).map_err(|_| why)?),
        };
        let size = PAGE.to_string();
        let said = self.ask(account, |http| http.get("/rest/api/3/user/assignable/search", &[(of, &key), ("query", query.trim()), ("maxResults", &size)]))?;
        Ok(list(&said).filter_map(person).collect())
    }

    /// Give an issue to somebody, or to nobody.
    pub fn assign(&self, account: &str, raw: &str, person: Option<&str>) -> Result<(), String> {
        let key = key(raw)?;
        self.ask(account, |http| http.put(&format!("/rest/api/3/issue/{key}/assignee"), &json!({ "accountId": person })))?;
        Ok(())
    }

    fn whole(&self, account: &str, project: &str) -> Result<Scope, String> {
        Ok(Scope { account: account.to_string(), site: self.account(account)?.site, project: super::project(project)?, filter: None })
    }

    /// An issue as the work of a task, of any project the account can open.
    pub fn as_work(&self, account: &str, raw: &str) -> Result<Task, String> {
        let key = key(raw)?;
        let project = key.rsplit_once('-').map_or("", |(p, _)| p);
        JiraProvider::new(self, self.whole(account, project)?).read("", &key).map_err(|e| e.to_string())
    }

    fn codes(&self) -> BTreeMap<String, String> {
        std::fs::read(self.path.with_file_name("jira-code.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// The workspace that work from a project was last begun in.
    pub fn code_of(&self, account: &str, project: &str) -> Result<Option<String>, String> {
        let scope = self.whole(account, project)?;
        Ok(self.code_at(&format!("{}/{}", scope.site, scope.project)))
    }

    /// The same by a site and a project, whoever keeps it.
    pub(crate) fn code_at(&self, place: &str) -> Option<String> {
        self.codes().remove(place)
    }

    /// Remember which workspace has the code of an issue's project.
    pub fn remember_code(&self, account: &str, raw: &str, workspace: &str) -> Result<(), String> {
        let scope = self.whole(account, raw.rsplit_once('-').map_or("", |(p, _)| p))?;
        self.remember_at(format!("{}/{}", scope.site, scope.project), workspace)
    }

    pub(crate) fn remember_at(&self, place: String, workspace: &str) -> Result<(), String> {
        let _one = lock(&self.changing);
        let mut all = self.codes();
        all.insert(place, workspace.to_string());
        let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
        crate::store::Store::write_atomic(&self.path.with_file_name("jira-code.json"), &text).map_err(|e| e.to_string())
    }
}
