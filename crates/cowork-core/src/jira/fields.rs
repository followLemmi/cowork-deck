//! The fields of an issue. A site makes its own, so none of them is known beforehand:
//! Jira says what an issue has and what may stand in it, and that is put here in the
//! few shapes the window can draw.

use super::board::{list, text, Made};
use super::http::{Http, Refusal};
use super::{adf, board, Accounts};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// How an issue type or a value is offered.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Choice {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub under: Vec<Choice>,
}

/// What can stand in a field. The names are the window's too.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Line,
    /// Markdown.
    Text,
    Number,
    Date,
    Time,
    One,
    Many,
    /// One, and then one of those under it.
    Cascade,
    Person,
    People,
    Labels,
    Issue,
    /// An epic as it was named before every level had a parent.
    Epic,
    Sprint,
    Estimate,
    /// Something this app cannot fill in.
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Field {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub required: bool,
    /// Jira puts something there by itself.
    pub preset: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Choice>,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub value: Value,
    /// A text with things in it that Markdown has no place for. Writing it back would
    /// lose them.
    pub rough: bool,
}

/// A field as it is filled in: for what is chosen, its id.
#[derive(Debug, Clone, Deserialize)]
pub struct Given {
    pub id: String,
    pub kind: Kind,
    #[serde(default)]
    pub value: Value,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Type {
    pub id: String,
    pub name: String,
    /// It is made only as a part of another.
    pub subtask: bool,
    /// Which level it is on: a subtask below nought, an epic above it.
    pub level: i64,
}

/// These have a place of their own, or are none a person fills in.
const APART: [&str; 6] = ["project", "issuelinks", "attachment", "comment", "worklog", "status"];

fn kind(meta: &Value) -> Kind {
    let schema = &meta["schema"];
    let said = |what: &str| schema[what].as_str().unwrap_or_default();
    let custom = said("custom").rsplit(':').next().unwrap_or_default();
    let offered = meta["allowedValues"].is_array();
    match (said("type"), said("items"), custom) {
        (_, _, "gh-sprint") => Kind::Sprint,
        (_, _, "gh-epic-link") => Kind::Epic,
        (_, _, "textarea") => Kind::Text,
        ("string", ..) if matches!(said("system"), "description" | "environment") => Kind::Text,
        ("string", ..) => Kind::Line,
        ("number", ..) => Kind::Number,
        ("date", ..) => Kind::Date,
        ("datetime", ..) => Kind::Time,
        ("user", ..) => Kind::Person,
        ("issuelink", ..) => Kind::Issue,
        ("timetracking", ..) => Kind::Estimate,
        ("option-with-child", ..) => Kind::Cascade,
        ("array", "user", _) => Kind::People,
        ("array", _, _) if offered => Kind::Many,
        ("array", "string", _) => Kind::Labels,
        ("option" | "priority" | "resolution" | "version" | "component" | "securitylevel" | "issuetype", ..) if offered => Kind::One,
        _ => Kind::Other,
    }
}

fn choice(v: &Value) -> Option<Choice> {
    let name = text(&v["name"]).or_else(|| text(&v["value"]))?;
    Some(Choice { id: board::id(&v["id"])?, name, under: list(&v["children"]).filter_map(choice).collect() })
}

/// What stands in a field, as the window shows it.
fn value(kind: Kind, raw: &Value) -> Value {
    let one = |v: &Value| choice(v).map_or(Value::Null, |c| json!({ "id": c.id, "name": c.name }));
    let person = |v: &Value| board::person(v).map_or(Value::Null, |p| json!(p));
    let some = |all: Vec<Value>| if all.is_empty() { Value::Null } else { Value::Array(all) };
    match kind {
        _ if raw.is_null() => Value::Null,
        Kind::Line | Kind::Number | Kind::Date | Kind::Time | Kind::Labels => match raw {
            Value::Array(all) => some(all.clone()),
            Value::String(s) if s.is_empty() => Value::Null,
            raw => raw.clone(),
        },
        // A site of before keeps some of them as they were typed.
        Kind::Text => json!(raw.as_str().map_or_else(|| adf::to_markdown(raw), str::to_string)),
        Kind::One => one(raw),
        Kind::Many => some(list(raw).map(one).filter(|v| !v.is_null()).collect()),
        Kind::Cascade => {
            let mut said = one(raw);
            if !raw["child"].is_null() && !said.is_null() {
                said["child"] = one(&raw["child"]);
            }
            said
        }
        Kind::Person => person(raw),
        Kind::People => some(list(raw).map(person).filter(|v| !v.is_null()).collect()),
        Kind::Issue => text(&raw["key"]).map_or(Value::Null, |key| json!({ "id": key, "name": text(&raw["fields"]["summary"]).unwrap_or_default() })),
        Kind::Epic => text(raw).map_or(Value::Null, |key| json!({ "id": key, "name": "" })),
        // It has been in all of these, and is in the one that is not over.
        Kind::Sprint => list(raw).filter(|s| s["state"] != "closed").last().map_or(Value::Null, one),
        Kind::Estimate => text(&raw["originalEstimate"]).map_or(Value::Null, Value::String),
        Kind::Other => Value::Null,
    }
}

fn field(id: &str, meta: &Value, raw: &Value) -> Option<Field> {
    if APART.contains(&id) {
        return None;
    }
    let kind = kind(meta);
    let preset = &meta["defaultValue"];
    Some(Field {
        id: id.to_string(),
        name: text(&meta["name"]).unwrap_or_else(|| id.to_string()),
        kind,
        required: meta["required"] == true,
        preset: meta["hasDefaultValue"] == true,
        options: list(&meta["allowedValues"]).filter(|v| v["archived"] != true && v["disabled"] != true).filter_map(choice).collect(),
        value: value(kind, if raw.is_null() { preset } else { raw }),
        rough: kind == Kind::Text && raw.is_object() && !adf::comes_back(raw),
    })
}

/// A field as Jira takes it.
fn given(g: &Given) -> Result<Value, String> {
    let bad = || format!("What was given for {} is not what belongs there.", g.id);
    let id = |v: &Value| board::id(v).ok_or_else(bad);
    let all = |f: &dyn Fn(String) -> Value| g.value.as_array().map_or_else(|| if g.value.is_null() { Ok(Vec::new()) } else { Err(bad()) }, |all| all.iter().map(|v| id(v).map(f)).collect()).map(Value::Array);
    Ok(match g.kind {
        Kind::Many => all(&|id| json!({ "id": id }))?,
        Kind::People => all(&|id| json!({ "accountId": id }))?,
        Kind::Labels => all(&|label| json!(label))?,
        Kind::Estimate => json!({ "originalEstimate": g.value.as_str().unwrap_or_default() }),
        Kind::Other => return Err(format!("{} can only be filled in in Jira.", g.id)),
        _ if g.value.is_null() => Value::Null,
        Kind::Line | Kind::Date | Kind::Time => json!(g.value.as_str().ok_or_else(bad)?),
        Kind::Text => adf::from_markdown(g.value.as_str().ok_or_else(bad)?),
        Kind::Number => json!(g.value.as_f64().ok_or_else(bad)?),
        Kind::One => json!({ "id": id(&g.value)? }),
        Kind::Person => json!({ "accountId": id(&g.value)? }),
        Kind::Issue => json!({ "key": board::key(&id(&g.value)?)? }),
        Kind::Epic => json!(board::key(&id(&g.value)?)?),
        Kind::Sprint => json!(id(&g.value)?.parse::<u64>().map_err(|_| bad())?),
        Kind::Cascade => {
            let mut said = json!({ "id": id(&g.value["id"])? });
            if !g.value["child"].is_null() {
                said["child"] = json!({ "id": id(&g.value["child"])? });
            }
            said
        }
    })
}

pub(super) fn all_given(fields: &[Given]) -> Result<serde_json::Map<String, Value>, String> {
    fields.iter().map(|g| Ok((g.id.clone(), given(g)?))).collect()
}

/// A list that says how many there are and calls itself by one of these names.
fn all_of(http: &Http, path: &str, names: [&str; 2]) -> Result<Vec<Value>, Refusal> {
    let mut all: Vec<Value> = Vec::new();
    loop {
        let said = http.get(path, &[("startAt", &all.len().to_string()), ("maxResults", "50")])?;
        let page: Vec<Value> = names.iter().flat_map(|n| list(&said[*n])).cloned().collect();
        let got = page.len();
        all.extend(page);
        if got == 0 || said["total"].as_u64().is_none_or(|t| all.len() as u64 >= t) {
            return Ok(all);
        }
    }
}

/// What a person filled in for a move that asks for it.
pub(super) fn asked_of(fields: &Value) -> Vec<Field> {
    fields.as_object().into_iter().flatten().filter_map(|(id, meta)| field(id, meta, &Value::Null)).collect()
}

impl Accounts {
    /// The types of issue that can be made in a project.
    pub fn types(&self, account: &str, project: &str) -> Result<Vec<Type>, String> {
        let project = super::project(project)?;
        let all = self.ask(account, |http| all_of(http, &format!("/rest/api/3/issue/createmeta/{project}/issuetypes"), ["issueTypes", "values"]))?;
        Ok(all.iter().filter_map(|t| Some(Type { id: board::id(&t["id"])?, name: text(&t["name"])?, subtask: t["subtask"] == true, level: t["hierarchyLevel"].as_i64().unwrap_or(if t["subtask"] == true { -1 } else { 0 }) })).collect())
    }

    /// What can be filled in for a new issue of a type.
    pub fn fields_for(&self, account: &str, project: &str, of: &str) -> Result<Vec<Field>, String> {
        let project = super::project(project)?;
        if of.is_empty() || !of.chars().all(|c| c.is_ascii_digit()) {
            return Err("There is no such type of issue.".into());
        }
        let all = self.ask(account, |http| all_of(http, &format!("/rest/api/3/issue/createmeta/{project}/issuetypes/{of}"), ["fields", "values"]))?;
        Ok(all.iter().filter_map(|f| field(&text(&f["fieldId"]).or_else(|| text(&f["key"]))?, f, &Value::Null)).filter(|f| f.id != "issuetype").collect())
    }

    /// What this account can change in an issue, and what stands there.
    pub fn issue_fields(&self, account: &str, raw: &str) -> Result<Vec<Field>, String> {
        let key = board::key(raw)?;
        self.ask(account, |http| {
            let said = http.get(&format!("/rest/api/3/issue/{key}/editmeta"), &[])?;
            let Some(all) = said["fields"].as_object().filter(|f| !f.is_empty()) else { return Ok(Vec::new()) };
            let names: Vec<&str> = all.keys().map(String::as_str).filter(|k| !APART.contains(k)).collect();
            let issue = http.get(&format!("/rest/api/3/issue/{key}"), &[("fields", &names.join(","))])?;
            let null = json!(null);
            let mut fields: Vec<Field> = all.iter().filter_map(|(id, meta)| {
                // What it would begin with is no news about one that is there.
                let mut meta = meta.clone();
                meta["defaultValue"] = null.clone();
                field(id, &meta, &issue["fields"][id])
            }).collect();
            fields.sort_by_key(|f| f.name.to_lowercase());
            Ok(fields)
        })
    }

    pub fn edit_issue(&self, account: &str, raw: &str, fields: &[Given]) -> Result<(), String> {
        let (key, fields) = (board::key(raw)?, all_given(fields)?);
        self.ask(account, |http| http.put(&format!("/rest/api/3/issue/{key}"), &json!({ "fields": fields })))?;
        Ok(())
    }

    /// Make an issue, in a sprint if one is named, and say its key. That it did not get
    /// into the sprint is said too, since it is made by then.
    pub fn make_issue(&self, account: &str, project: &str, of: &str, given: &[Given], sprint: Option<u64>) -> Result<Made, String> {
        let mut fields = all_given(given)?;
        // One line, or Jira refuses it.
        let title = fields.get("summary").and_then(Value::as_str).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() {
            return Err("Say what the issue is called.".into());
        }
        fields.insert("summary".into(), json!(title));
        fields.insert("project".into(), json!({ "key": super::project(project)? }));
        fields.insert("issuetype".into(), json!({ "id": of }));
        fields.retain(|_, v| !v.is_null() && v.as_array().is_none_or(|a| !a.is_empty()));
        let said = self.ask(account, |http| http.post("/rest/api/3/issue", &json!({ "fields": fields })))?;
        let key = text(&said["key"]).ok_or("Jira did not say what it made.")?;
        let astray = sprint.and_then(|s| self.board(account, |http| http.post(&format!("/rest/agile/1.0/sprint/{s}/issue"), &json!({ "issues": [&key] }))).err());
        Ok(Made { key, astray })
    }

    /// The sprints of a project that are not over.
    pub fn sprints(&self, account: &str, project: &str) -> Result<Vec<Choice>, String> {
        let boards = self.boards(account, project)?;
        self.board(account, |http| {
            let mut all: Vec<Choice> = Vec::new();
            for board in boards.iter().take(8) {
                match board::pages(http, &format!("/rest/agile/1.0/board/{}/sprint", board.id), &[("state", "active,future")], "values", 100) {
                    Err(Refusal::Wrong(_) | Refusal::Missing(_) | Refusal::Forbidden(_)) => {}
                    said => for s in said?.0.iter().filter_map(choice) {
                        if !all.contains(&s) {
                            all.push(s);
                        }
                    },
                }
            }
            Ok(all)
        })
    }

    /// Anybody of the site with this in their name or address.
    pub fn anyone(&self, account: &str, query: &str) -> Result<Vec<board::Person>, String> {
        let said = self.ask(account, |http| http.get("/rest/api/3/user/search", &[("query", query.trim()), ("maxResults", "50")]))?;
        Ok(list(&said).filter(|p| p["accountType"].as_str().is_none_or(|t| t == "atlassian") && p["active"] != false).filter_map(board::person).collect())
    }
}
