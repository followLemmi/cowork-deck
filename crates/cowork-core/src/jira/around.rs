//! What is kept beside an issue: its links, files, comments, watchers, the time that
//! went into it, and what became of it.

use super::board::{self, list, text};
use super::{adf, lock, Accounts};
use serde::Serialize;
use serde_json::{json, Value};

/// How one issue can stand to another.
#[derive(Debug, PartialEq, Serialize)]
pub struct Relation {
    pub id: String,
    /// "blocks": said of the one it is made from.
    pub outward: String,
    /// "is blocked by".
    pub inward: String,
}

/// Something that was done to an issue.
#[derive(Debug, PartialEq, Serialize)]
pub struct Change {
    pub by: String,
    pub at: String,
    pub what: String,
    pub from: String,
    pub to: String,
}

/// What others did to an issue since it was looked at.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct News {
    pub comments: usize,
    pub changes: usize,
    /// The state it was put in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

/// Time that somebody spent.
#[derive(Debug, PartialEq, Serialize)]
pub struct Spent {
    pub by: String,
    pub at: String,
    pub time: String,
    pub note: String,
}

/// Jira writes a time zone without the colon that others want.
fn moment(at: &str) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    chrono::DateTime::parse_from_str(at, "%Y-%m-%dT%H:%M:%S%.f%z").ok()
}

/// As many changes as are shown.
const CHANGES: u64 = 100;

/// It becomes a part of an address.
fn number(raw: &str) -> Result<&str, String> {
    if !raw.is_empty() && raw.chars().all(|c| c.is_ascii_digit()) { Ok(raw) } else { Err("There is no such thing on this issue.".into()) }
}

impl Accounts {
    /// Who the account is to Jira. It does not change, so it is asked once.
    pub(super) fn own(&self, account: &str) -> Result<String, String> {
        if let Some(id) = lock(&self.own).get(account) {
            return Ok(id.clone());
        }
        let said = self.ask(account, |http| http.get("/rest/api/3/myself", &[]))?;
        let id = text(&said["accountId"]).ok_or("Jira did not say who this account is.")?;
        lock(&self.own).insert(account.to_string(), id.clone());
        Ok(id)
    }

    pub fn relations(&self, account: &str) -> Result<Vec<Relation>, String> {
        let said = self.ask(account, |http| http.get("/rest/api/3/issueLinkType", &[]))?;
        Ok(list(&said["issueLinkTypes"]).filter_map(|t| Some(Relation { id: board::id(&t["id"])?, outward: text(&t["outward"])?, inward: text(&t["inward"])? })).collect())
    }

    /// Say that `from` stands to `to` as the outward words of a relation have it.
    pub fn link(&self, account: &str, relation: &str, from: &str, to: &str) -> Result<(), String> {
        let (relation, from, to) = (number(relation)?, board::key(from)?, board::key(to)?);
        if from == to {
            return Err("An issue cannot be linked to itself.".into());
        }
        // The one the outward words are said of is what Jira calls the inward one here.
        self.ask(account, |http| http.post("/rest/api/3/issueLink", &json!({ "type": { "id": relation }, "inwardIssue": { "key": from }, "outwardIssue": { "key": to } })))?;
        Ok(())
    }

    pub fn unlink(&self, account: &str, link: &str) -> Result<(), String> {
        let link = number(link)?;
        self.ask(account, |http| http.delete(&format!("/rest/api/3/issueLink/{link}"), &[]))?;
        Ok(())
    }

    pub fn attach(&self, account: &str, raw: &str, name: &str, data: &[u8]) -> Result<(), String> {
        let key = board::key(raw)?;
        self.ask(account, |http| http.upload(&format!("/rest/api/3/issue/{key}/attachments"), name, data))?;
        Ok(())
    }

    pub fn detach(&self, account: &str, file: &str) -> Result<(), String> {
        let file = number(file)?;
        self.ask(account, |http| http.delete(&format!("/rest/api/3/attachment/{file}"), &[]))?;
        Ok(())
    }

    /// Write a comment anew. Whom it is shown to stays as it was.
    pub fn rewrite(&self, account: &str, raw: &str, comment: &str, body: &str) -> Result<(), String> {
        let (key, comment) = (board::key(raw)?, number(comment)?);
        if body.trim().is_empty() {
            return Err("There is nothing in the comment.".into());
        }
        let at = format!("/rest/api/3/issue/{key}/comment/{comment}");
        self.ask(account, |http| {
            let was = http.get(&at, &[])?;
            let mut now = json!({ "body": adf::from_markdown(body) });
            // Left out, it would be shown to everybody.
            if !was["visibility"].is_null() {
                now["visibility"] = was["visibility"].clone();
            }
            http.put(&at, &now)
        })?;
        Ok(())
    }

    pub fn uncomment(&self, account: &str, raw: &str, comment: &str) -> Result<(), String> {
        let (key, comment) = (board::key(raw)?, number(comment)?);
        self.ask(account, |http| http.delete(&format!("/rest/api/3/issue/{key}/comment/{comment}"), &[]))?;
        Ok(())
    }

    /// Be told of what happens to an issue, or no longer.
    pub fn watch(&self, account: &str, raw: &str, on: bool) -> Result<(), String> {
        let (key, me) = (board::key(raw)?, self.own(account)?);
        let at = format!("/rest/api/3/issue/{key}/watchers");
        self.ask(account, |http| if on { http.post(&at, &Value::String(me.clone())) } else { http.delete(&at, &[("accountId", &me)]) })?;
        Ok(())
    }

    /// What others did to an issue after `since`. What this account did is no news to its
    /// person, and neither is what an agent did by it.
    pub fn news(&self, account: &str, raw: &str, since: &str) -> Result<News, String> {
        let (key, me) = (board::key(raw)?, self.own(account)?);
        let since = moment(since).ok_or("This is not a time.")?;
        let new = |one: &Value| one["author"]["accountId"].as_str() != Some(me.as_str()) && one["created"].as_str().and_then(moment).is_some_and(|at| at > since);
        let mut news = News::default();
        for change in self.history(account, &key)?.iter().filter(|c| new(c)) {
            // Its place among the others is not about the issue.
            for item in list(&change["items"]).filter(|i| i["field"] != "Rank") {
                news.changes += 1;
                if item["field"] == "status" {
                    news.state = text(&item["toString"]);
                }
            }
        }
        let said = self.ask(account, |http| http.get(&format!("/rest/api/3/issue/{key}/comment"), &[("orderBy", "-created"), ("maxResults", "50")]))?;
        news.comments = list(&said["comments"]).filter(|c| new(c)).count();
        Ok(news)
    }

    /// The last changes of an issue, the newest first.
    pub fn changes(&self, account: &str, raw: &str) -> Result<Vec<Change>, String> {
        let mut all: Vec<Change> = self.history(account, &board::key(raw)?)?.iter().flat_map(|one| list(&one["items"]).map(|i| Change {
            by: text(&one["author"]["displayName"]).unwrap_or_default(),
            at: text(&one["created"]).unwrap_or_default(),
            what: text(&i["field"]).unwrap_or_default(),
            from: short(&i["fromString"]),
            to: short(&i["toString"]),
        })).collect();
        all.reverse();
        Ok(all)
    }

    /// The last changes of an issue as Jira has them, the newest last.
    fn history(&self, account: &str, key: &str) -> Result<Vec<Value>, String> {
        let at = format!("/rest/api/3/issue/{key}/changelog");
        let size = CHANGES.to_string();
        let said = self.ask(account, |http| {
            // The oldest come first, and only once they are read is it known how many there are.
            let first = http.get(&at, &[("maxResults", &size)])?;
            match first["total"].as_u64() {
                Some(total) if total > CHANGES => http.get(&at, &[("startAt", &(total - CHANGES).to_string()), ("maxResults", &size)]),
                _ => Ok(first),
            }
        })?;
        Ok(list(&said["values"]).cloned().collect())
    }

    pub fn spent(&self, account: &str, raw: &str) -> Result<Vec<Spent>, String> {
        let key = board::key(raw)?;
        let said = self.ask(account, |http| http.get(&format!("/rest/api/3/issue/{key}/worklog"), &[]))?;
        let mut all: Vec<Spent> = list(&said["worklogs"]).map(|w| Spent {
            by: text(&w["author"]["displayName"]).unwrap_or_default(),
            at: text(&w["started"]).unwrap_or_default(),
            time: text(&w["timeSpent"]).unwrap_or_default(),
            note: adf::to_markdown(&w["comment"]),
        }).collect();
        all.reverse();
        Ok(all)
    }

    pub fn spend(&self, account: &str, raw: &str, time: &str, note: &str) -> Result<(), String> {
        let key = board::key(raw)?;
        if time.trim().is_empty() {
            return Err("Say how long it took, like 1h 30m.".into());
        }
        let mut said = json!({ "timeSpent": time.trim() });
        if !note.trim().is_empty() {
            said["comment"] = adf::from_markdown(note);
        }
        self.ask(account, |http| http.post(&format!("/rest/api/3/issue/{key}/worklog"), &said))?;
        Ok(())
    }
}

/// A description that was changed is in there whole, twice.
fn short(v: &Value) -> String {
    let all = v.as_str().unwrap_or_default();
    let cut: String = all.chars().take(120).collect();
    if cut.len() < all.len() { format!("{cut}…") } else { cut }
}
