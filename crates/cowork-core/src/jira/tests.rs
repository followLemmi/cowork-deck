//! The account, the scope and the refusals, against a server that stands in for Jira.
//! It answers as the real one is documented to.

use super::*;
use crate::model::TrackerProvider;
use crate::tasks::model::TaskError;
use crate::tasks::provider::TaskProvider;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

/// A keychain that is gone with the test. `None` where there is to be none.
#[derive(Clone, Default)]
pub(crate) struct Pocket {
    tokens: Arc<Mutex<HashMap<String, Token>>>,
    absent: bool,
}

impl Keychain for Pocket {
    fn put(&self, id: &str, token: &Token) -> Result<(), String> {
        if self.absent {
            return Err("there is none".into());
        }
        lock(&self.tokens).insert(id.into(), token.clone());
        Ok(())
    }

    fn get(&self, id: &str) -> Result<Token, String> {
        lock(&self.tokens).get(id).cloned().ok_or_else(|| "it is not there any more".into())
    }

    fn forget(&self, id: &str) -> Result<(), String> {
        lock(&self.tokens).remove(id);
        Ok(())
    }
}

const GOOD: &str = "ATATT-good-token";

/// What the server is like.
#[derive(Clone)]
struct Site {
    /// The token it accepts, or that its gateway does.
    token: String,
    gateway: Option<String>,
    /// What the account may not do in SHOP.
    lacks: Vec<&'static str>,
    locked: bool,
    /// Issues go from state to state, and there is a review.
    flows: bool,
    issues: Vec<Value>,
}

impl Site {
    fn go(&mut self, key: &str, name: &str) {
        let status = &mut self.issues.iter_mut().find(|i| i["key"] == key).unwrap()["fields"]["status"];
        *status = json!({ "name": name, "statusCategory": { "key": if name == "Done" { "done" } else { "indeterminate" } } });
    }
}

pub(crate) struct FakeJira {
    pub site: String,
    like: Arc<Mutex<Site>>,
    /// Method, path with its query, and body of every request.
    asked: Arc<Mutex<Vec<(String, String, Value)>>>,
}

fn issue(key: &str, title: &str, state: &str, done: bool) -> Value {
    json!({ "id": key.rsplit('-').next(), "key": key, "fields": {
        "summary": title, "labels": ["web"], "created": "2026-12-01T10:00:00.000+0100", "updated": "2026-12-02T10:00:00.000+0100",
        "status": { "name": state, "statusCategory": { "key": if done { "done" } else { "new" } } },
        "issuetype": { "name": "Task" }, "project": { "key": key.split('-').next() },
        "description": adf::from_markdown("It says **why**."),
    } })
}

impl FakeJira {
    pub(crate) fn start() -> FakeJira {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
        let issues = vec![
            issue("SHOP-1", "The pill blinks", "To Do", false), issue("SHOP-2", "Old", "Done", true), issue("BANK-1", "The vault is open", "To Do", false),
        ];
        let like = Arc::new(Mutex::new(Site { token: GOOD.into(), gateway: None, lacks: Vec::new(), locked: false, flows: false, issues }));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (l, a) = (like.clone(), asked.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (l, a) = (l.clone(), a.clone());
                std::thread::spawn(move || serve(stream, &l, &a));
            }
        });
        FakeJira { site, like, asked }
    }

    /// Have one issue name another as its parent.
    pub fn part_of(&self, key: &str, parent: &str, title: &str) {
        self.change(|like| {
            let part = like.issues.iter_mut().find(|i| i["key"] == key).unwrap();
            part["fields"]["parent"] = json!({ "key": parent, "fields": { "summary": title } });
        });
    }

    pub fn flows(&self) {
        self.change(|like| like.flows = true);
    }

    pub fn state_of(&self, key: &str) -> String {
        lock(&self.like).issues.iter().find(|i| i["key"] == key).unwrap()["fields"]["status"]["name"].as_str().unwrap().to_string()
    }

    pub fn set_state(&self, key: &str, name: &str) {
        self.change(|like| like.go(key, name));
    }

    pub fn has(&self, key: &str, title: &str) {
        self.change(|like| like.issues.push(issue(key, title, "To Do", false)));
    }

    /// `key` is blocked by the others.
    pub fn blocked(&self, key: &str, by: &[&str]) {
        self.change(|like| {
            let links = by.iter().map(|b| json!({ "type": { "inward": "is blocked by", "outward": "blocks" }, "inwardIssue": like.issues.iter().find(|i| i["key"] == *b).unwrap() })).collect();
            like.issues.iter_mut().find(|i| i["key"] == key).unwrap()["fields"]["issuelinks"] = Value::Array(links);
        });
    }

    fn change(&self, f: impl FnOnce(&mut Site)) {
        f(&mut lock(&self.like));
    }

    /// What was made or said in it, each with where.
    pub fn wrote(&self) -> Vec<(String, Value)> {
        lock(&self.asked).iter().filter(|(method, path, _)| method == "POST" && (path.ends_with("/comment") || path.ends_with("/issue"))).map(|(_, path, body)| (path.clone(), body.clone())).collect()
    }

    fn asked(&self, what: &str) -> Vec<(String, String, Value)> {
        lock(&self.asked).iter().filter(|(_, path, _)| path.contains(what)).cloned().collect()
    }
}

fn serve(stream: std::net::TcpStream, like: &Mutex<Site>, asked: &Mutex<Vec<(String, String, Value)>>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut stream = stream;
    loop {
        let mut first = String::new();
        if reader.read_line(&mut first).unwrap_or(0) == 0 {
            return;
        }
        let mut words = first.split(' ');
        let (method, path) = (words.next().unwrap().to_string(), words.next().unwrap().to_string());
        let (mut length, mut auth) = (0, String::new());
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let Some((name, value)) = line.trim().split_once(':') else { break };
            match name.to_ascii_lowercase().as_str() {
                "content-length" => length = value.trim().parse().unwrap(),
                "authorization" => auth = value.trim().trim_start_matches("Basic ").to_string(),
                _ => {}
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        // What is no JSON is a file on its way, and is kept as it came.
        let body = serde_json::from_slice(&body).unwrap_or_else(|_| if body.is_empty() { Value::Null } else { json!(String::from_utf8_lossy(&body)) });
        let who = String::from_utf8(base64::Engine::decode(&base64::prelude::BASE64_STANDARD, auth).unwrap()).unwrap();
        lock(asked).push((method.clone(), path.clone(), body.clone()));
        let (status, more, answer) = answer(&mut lock(like), &method, &path, &body, &who);
        let answer = match answer {
            Value::Null => String::new(),
            // A file, and not JSON.
            Value::String(file) => file,
            answer => answer.to_string(),
        };
        let _ = write!(stream, "HTTP/1.1 {status} X\r\n{more}content-type: application/json\r\ncontent-length: {}\r\n\r\n{answer}", answer.len());
    }
}

fn answer(like: &mut Site, method: &str, path: &str, body: &Value, who: &str) -> (u16, &'static str, Value) {
    let ok = |v: Value| (200, "", v);
    let none = |why: &str| (404, "", json!({ "errorMessages": [why], "errors": {} }));
    if let Some(face) = path.strip_prefix("/face/") {
        assert!(who.is_empty(), "a picture anybody can see is asked for with no token");
        return match face {
            "ann" => (302, "location: https://elsewhere.test/ann.png\r\n", Value::Null),
            _ => ok(json!("GIF89a")),
        };
    }
    if path == "/_edge/tenant_info" {
        return ok(json!({ "cloudId": "c1-0u" }));
    }
    let (path, through) = match path.strip_prefix("/ex/jira/c1-0u") { Some(p) => (p, true), None => (path, false) };
    if like.locked {
        return (403, "X-Seraph-LoginReason: AUTHENTICATION_DENIED\r\n", Value::Null);
    }
    let accepted = if through { like.gateway.as_deref() } else { Some(like.token.as_str()) };
    if accepted.is_none_or(|t| who != format!("ann@acme.dev:{t}")) {
        return (401, "X-Seraph-LoginReason: AUTHENTICATED_FAILED\r\n", json!({ "message": "Client must be authenticated to access this resource.", "status-code": 401 }));
    }
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    if let Some(rest) = path.strip_prefix("/rest/agile/1.0/") {
        return agile(like, method, rest, query, body);
    }
    let rest = path.strip_prefix("/rest/api/3").unwrap();
    let parts: Vec<&str> = rest.split('/').skip(1).collect();
    match (method, &parts[..]) {
        ("GET", ["myself"]) => ok(json!({ "accountId": "5b", "displayName": "Ann" })),
        ("GET", ["project", "search"]) => {
            // One to a page, whatever was asked for.
            let last = query.contains("startAt=1");
            ok(json!({ "values": [if last { json!({ "key": "BANK", "name": "Bank" }) } else { json!({ "key": "SHOP", "name": "Shop" }) }], "isLast": last }))
        }
        ("GET", ["mypermissions"]) if !query.contains("projectKey=SHOP") => none("No project could be found with key."),
        ("GET", ["mypermissions"]) => {
            let all = ["BROWSE_PROJECTS", "CREATE_ISSUES", "TRANSITION_ISSUES"];
            ok(json!({ "permissions": all.map(|p| (p.to_string(), json!({ "havePermission": !like.lacks.contains(&p) }))).into_iter().collect::<serde_json::Map<_, _>>() }))
        }
        ("GET", ["project", "SHOP", "statuses"]) => {
            let of = |names: &[&str]| json!({ "statuses": names.iter().map(|n| json!({ "name": n })).collect::<Vec<_>>() });
            ok(json!([of(if like.flows { &["To Do", "In Progress", "In Review", "Done"] } else { &["To Do", "In Progress", "Done"] }), of(&["To Do", "Done"])]))
        }
        ("POST", ["search", "jql"]) => {
            let jql = body["jql"].as_str().unwrap();
            if jql.starts_with("key = ") {
                let found: Vec<&Value> = like.issues.iter().filter(|i| jql == format!("key = \"{}\"", i["key"].as_str().unwrap())).collect();
                return if found.is_empty() { (400, "", json!({ "errorMessages": ["An issue with that key does not exist for field 'key'."] })) } else { ok(json!({ "issues": found })) };
            }
            if jql.starts_with("parent ") {
                let of = |i: &&Value| i["fields"]["parent"]["key"].as_str().is_some_and(|p| jql.contains(&format!("\"{p}\"")));
                return ok(json!({ "issues": like.issues.iter().filter(of).collect::<Vec<_>>() }));
            }
            if jql.contains("nonsense") {
                return (400, "", json!({ "errorMessages": ["Field 'nonsense' does not exist."], "errors": {} }));
            }
            let within = |i: &&Value| {
                let done = i["fields"]["status"]["statusCategory"]["key"] == "done";
                i["key"].as_str().unwrap().starts_with("SHOP-") && !(jql.contains("!= Done") && done) && !(jql.contains("= Done") && !jql.contains("!=") && !done)
            };
            // One to a page, so that whoever does not go on sees only the first.
            let from: usize = body["nextPageToken"].as_str().map_or(0, |t| t.parse().unwrap());
            let all: Vec<&Value> = like.issues.iter().filter(within).collect();
            let mut said = json!({ "issues": all.iter().skip(from).take(1).collect::<Vec<_>>() });
            if from + 1 < all.len() {
                said["nextPageToken"] = json!((from + 1).to_string());
            }
            ok(said)
        }
        ("GET", ["jql", "autocompletedata"]) => ok(json!({ "visibleFieldNames": [
            { "value": "summary", "displayName": "summary", "searchable": "true", "operators": ["~", "!~"], "types": ["java.lang.String"] },
            { "value": "reporter", "displayName": "reporter", "searchable": "true", "auto": "true", "operators": ["=", "in"], "types": ["com.atlassian.jira.user.ApplicationUser"] },
            { "value": "Points", "displayName": "Points - cf[10016]", "cfid": "cf[10016]", "searchable": "true", "operators": ["=", ">"], "types": ["java.lang.Number"] },
            { "value": "created", "displayName": "created", "searchable": "true", "operators": ["=", ">"], "types": ["java.util.Date"] },
            { "value": "hidden", "displayName": "hidden", "searchable": "false" },
        ] })),
        ("GET", ["jql", "autocompletedata", "suggestions"]) => ok(json!({ "results": [{ "value": "5b", "displayName": "<b>An</b>n &amp; Bo" }, { "value": "\"In Progress\"" }] })),
        ("GET", ["filter", "favourite"]) => ok(json!([{ "id": "1", "name": "Starred", "jql": "project = SHOP" }])),
        ("GET", ["filter", "my"]) => ok(json!([{ "id": "1", "name": "Starred", "jql": "project = SHOP" }, { "id": "2", "name": "Mine", "jql": "assignee = currentUser()" }])),
        ("POST", ["jql", "match"]) => {
            let matched = if body["jqls"][0] == "labels = web" { body["issueIds"].clone() } else { json!([]) };
            ok(json!({ "matches": [{ "matchedIssues": matched, "errors": [] }] }))
        }
        ("GET", ["issue", "createmeta", "SHOP", "issuetypes"]) => ok(json!({ "issueTypes": [
            { "id": "1", "name": "Epic", "subtask": false, "hierarchyLevel": 1 }, { "id": "2", "name": "Sub-task", "subtask": true, "hierarchyLevel": -1 },
            { "id": "3", "name": "Bug", "subtask": false, "hierarchyLevel": 0 }, { "id": "4", "name": "Task", "subtask": false, "hierarchyLevel": 0 },
        ] })),
        ("GET", ["issue", "createmeta", "SHOP", "issuetypes", "3"]) => {
            let all = form();
            // Four to a page, whatever was asked for.
            let from = if query.contains("startAt=0") { 0 } else { 4 };
            ok(json!({ "total": all.len(), "fields": all.into_iter().skip(from).take(4).collect::<Vec<_>>() }))
        }
        ("GET", ["issue", _, "editmeta"]) => ok(json!({ "fields": form().into_iter().map(|f| (f["fieldId"].as_str().unwrap().to_string(), f)).collect::<serde_json::Map<_, _>>() })),
        ("PUT", ["issue", _]) => (204, "", Value::Null),
        ("POST", ["issue"]) if like.lacks.contains(&"CREATE_ISSUES") => (403, "", json!({ "errorMessages": ["You do not have permission to create issues in this project."] })),
        ("POST", ["issue"]) => (201, "", json!({ "id": "9", "key": "SHOP-9" })),
        ("GET", ["issue", _, "comment"]) => ok(json!({ "total": 7, "comments": [
            { "id": "2", "author": { "displayName": "Bo", "avatarUrls": { "48x48": "https://secure.gravatar.com/avatar/bo" } }, "created": "2026-12-03T10:00:00.000+0100", "body": adf::from_markdown("Newer") },
            { "id": "1", "author": { "accountId": "5b", "displayName": "Ann" }, "created": "2026-12-02T10:00:00.000+0100", "body": adf::from_markdown("Older") },
        ] })),
        ("GET", ["user", "assignable", "search"]) => ok(json!([{ "accountId": "5b", "displayName": "Ann" }, { "accountId": "6c", "displayName": "Bo" }])),
        ("PUT", ["issue", _, "assignee"]) => (204, "", Value::Null),
        ("GET", ["attachment", "content", "4"]) => ok(json!("GIF89a")),
        ("GET", ["attachment", "content", "6"]) => ok(json!("<svg onload=alert(1)>")),
        ("GET", ["attachment", "content", _]) => (303, "location: http://elsewhere.test/\r\n", Value::Null),
        ("GET", ["issue", _, "comment", _]) => ok(json!({ "visibility": { "type": "role", "value": "Administrators" } })),
        ("PUT", ["issue", _, "comment", _]) => ok(json!({ "id": "1" })),
        ("GET", ["issueLinkType"]) => ok(json!({ "issueLinkTypes": [{ "id": "10000", "name": "Blocks", "inward": "is blocked by", "outward": "blocks" }] })),
        ("POST", ["issueLink"]) => (201, "", Value::Null),
        ("DELETE", ["issueLink" | "attachment", _] | ["issue", _, "comment", _] | ["issue", _, "watchers"]) => (204, "", Value::Null),
        ("POST", ["issue", _, "watchers"]) => (204, "", Value::Null),
        ("POST", ["issue", _, "attachments"]) => ok(json!([{ "id": "20" }])),
        // What there is none of is left out without a word.
        ("POST", ["issue", "bulkfetch"]) => {
            let wanted = body["issueIdsOrKeys"].as_array().unwrap();
            ok(json!({ "issues": like.issues.iter().filter(|i| wanted.contains(&i["key"])).collect::<Vec<_>>(), "issueErrors": [] }))
        }
        ("GET", ["issue", "SHOP-2", "changelog"]) => {
            let by = |who: &str, at: &str, items: Value| json!({ "author": { "accountId": who, "displayName": who }, "created": at, "items": items });
            ok(json!({ "total": 4, "values": [
                by("6c", "2026-12-01T10:00:00.000+0100", json!([{ "field": "status", "toString": "Long ago" }])),
                by("6c", "2026-12-03T10:00:00.000+0100", json!([{ "field": "status", "toString": "In Review" }, { "field": "Rank", "toString": "higher" }])),
                by("5b", "2026-12-03T11:00:00.000+0100", json!([{ "field": "status", "toString": "Mine" }])),
                by("6c", "2026-12-03T09:30:00.000+0000", json!([{ "field": "labels", "toString": "web" }])),
            ] }))
        }
        ("GET", ["issue", _, "changelog"]) => ok(json!({ "total": 101, "values": if query.contains("startAt=1&") { json!([
            { "author": { "displayName": "Bo" }, "created": "2026-12-01", "items": [{ "field": "status", "fromString": "To Do", "toString": "Done" }] },
            { "author": { "displayName": "Ann" }, "created": "2026-12-02", "items": [{ "field": "description", "fromString": null, "toString": "я".repeat(300) }] },
        ]) } else { json!([]) } })),
        ("GET", ["issue", _, "worklog"]) => ok(json!({ "worklogs": [{ "author": { "displayName": "Ann" }, "started": "2026-12-02", "timeSpent": "2h", "comment": adf::from_markdown("The *hard* half") }] })),
        ("POST", ["issue", _, "worklog"]) => (201, "", json!({ "id": "1" })),
        ("POST", ["issue", _, "comment"]) => (201, "", json!({ "id": "3", "author": { "displayName": "Ann" }, "created": "2026-12-04T10:00:00.000+0100", "body": body["body"] })),
        // Done is reached from a review only, and asks for nothing.
        ("GET", ["issue", key, "transitions"]) if like.flows => {
            let now = like.issues.iter().find(|i| i["key"] == *key).unwrap()["fields"]["status"]["name"].clone();
            let all = [("21", "In Progress"), ("22", "In Review"), ("23", "Done")].into_iter().filter(|(n, _)| *n != "23" || now == "In Review");
            ok(json!({ "transitions": all.map(|(id, name)| json!({ "id": id, "to": { "id": id, "name": name, "statusCategory": { "key": "new" } } })).collect::<Vec<_>>() }))
        }
        ("POST", ["issue", key, "transitions"]) if like.flows => {
            let to = match body["transition"]["id"].as_str() { Some("21") => "In Progress", Some("22") => "In Review", _ => "Done" };
            like.go(key, to);
            (204, "", Value::Null)
        }
        ("GET", ["issue", _, "transitions"]) => ok(json!({ "transitions": [
            { "id": "11", "name": "Start", "to": { "id": "3", "name": "In Progress", "statusCategory": { "key": "indeterminate" } }, "fields": { "resolution": { "required": false, "name": "Resolution", "schema": { "type": "resolution" } } } },
            { "id": "12", "name": "Close", "to": { "id": "6", "name": "Closed", "statusCategory": { "key": "done" } }, "fields": {
                "resolution": { "required": true, "name": "Resolution", "schema": { "type": "resolution" }, "allowedValues": [{ "id": "1", "name": "Fixed" }] },
            } },
        ] })),
        ("POST", ["issue", _, "transitions"]) => (204, "", Value::Null),
        ("GET", ["issue", key]) => {
            // One that was moved away still answers to the key it had.
            let key = if *key == "SHOP-7" { "BANK-1" } else { key };
            like.issues.iter().find(|i| i["key"] == key).map_or_else(|| none("Issue does not exist or you do not have permission to see it."), |i| ok(i.clone()))
        }
        _ => panic!("nobody asks {method} {path}"),
    }
}

/// The fields of an issue in SHOP, among them some that the site made up.
fn form() -> Vec<Value> {
    let f = |id: &str, name: &str, schema: Value, more: Value| {
        let mut f = json!({ "fieldId": id, "key": id, "name": name, "required": id == "summary", "schema": schema });
        f.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
        f
    };
    vec![
        f("summary", "Summary", json!({ "type": "string", "system": "summary" }), Value::Null),
        f("description", "Description", json!({ "type": "string", "system": "description" }), Value::Null),
        f("project", "Project", json!({ "type": "project" }), Value::Null),
        f("priority", "Priority", json!({ "type": "priority", "system": "priority" }), json!({
            "hasDefaultValue": true, "defaultValue": { "id": "2", "name": "Low" }, "allowedValues": [{ "id": "1", "name": "High" }, { "id": "2", "name": "Low" }],
        })),
        f("components", "Components", json!({ "type": "array", "items": "component" }), json!({ "allowedValues": [{ "id": "9", "name": "web" }, { "id": "8", "name": "old", "archived": true }] })),
        f("customfield_1", "Where", json!({ "type": "option-with-child", "custom": "com.atlassian.jira.plugin.system.customfieldtypes:cascadingselect" }), json!({
            "allowedValues": [{ "id": "5", "value": "Norway", "children": [{ "id": "6", "value": "Oslo" }] }],
        })),
        f("customfield_2", "Sprint", json!({ "type": "array", "items": "json", "custom": "com.pyxis.greenhopper.jira:gh-sprint" }), Value::Null),
        f("customfield_3", "Rank", json!({ "type": "any", "custom": "com.pyxis.greenhopper.jira:gh-lexo-rank" }), Value::Null),
    ]
}

/// The part of Jira that knows of boards. Board 1 has sprints and 2 has none.
fn agile(like: &Site, method: &str, path: &str, query: &str, body: &Value) -> (u16, &'static str, Value) {
    let ok = |v: Value| (200, "", v);
    let parts: Vec<&str> = path.split('/').collect();
    let within = |key: &str| like.issues.iter().filter(|i| i["key"].as_str().unwrap().starts_with(key)).cloned().collect::<Vec<_>>();
    // Two to a page, whatever was asked for.
    let page = |all: Vec<Value>| {
        let from: usize = query.split('&').find_map(|q| q.strip_prefix("startAt=")).unwrap().parse().unwrap();
        json!({ "startAt": from, "total": all.len(), "issues": all.into_iter().skip(from).take(2).collect::<Vec<_>>() })
    };
    match (method, &parts[..]) {
        ("GET", ["board"]) => ok(json!({ "isLast": true, "values": [{ "id": 1, "name": "Shop board", "type": "scrum" }, { "id": 2, "name": "Ops", "type": "kanban" }] })),
        ("GET", ["board", _, "configuration"]) => ok(json!({ "ranking": { "rankCustomFieldId": 10019 }, "columnConfig": { "columns": [
            { "name": "To do", "statuses": [{ "id": "1" }] }, { "name": "Doing", "statuses": [{ "id": "3" }, { "id": "4" }], "max": 3 },
        ] } })),
        ("GET", ["board", "1", "sprint"]) => ok(json!({ "isLast": true, "values": [
            { "id": 7, "name": "Sprint 7", "state": "active", "goal": "Pay by card", "endDate": "2026-12-30T10:00:00.000Z" }, { "id": 8, "name": "Sprint 8", "state": "future" },
        ] })),
        ("GET", ["board", "2", "sprint"]) => (400, "", json!({ "errorMessages": ["The board does not support sprints"] })),
        ("GET", ["board", _, "quickfilter"]) => ok(json!({ "isLast": true, "values": [{ "id": 5, "name": "Only bugs", "jql": "type = Bug" }] })),
        ("GET", ["board", _, "quickfilter", "5"]) => ok(json!({ "id": 5, "name": "Only bugs", "jql": "type = Bug" })),
        ("GET", ["board", _, "issue"]) => ok(page(like.issues.clone())),
        ("GET", ["board", _, "sprint", "7", "issue"]) => ok(page(within("SHOP"))),
        ("GET", ["board", _, "backlog"]) => ok(page(within("BANK"))),
        ("PUT", ["issue", "rank"]) if body["rankAfterIssue"] == "BANK-1" => (207, "", json!({ "entries": [{ "issueId": 1, "status": 403, "errors": ["You may not rank it."] }] })),
        ("PUT", ["issue", "rank"]) => (204, "", Value::Null),
        ("POST", ["sprint", "7", "issue"]) => (204, "", Value::Null),
        ("POST", ["sprint", _, "issue"]) => (400, "", json!({ "errorMessages": ["The sprint is over"] })),
        _ => panic!("nobody asks {method} {path}"),
    }
}

fn accounts() -> (tempfile::TempDir, Accounts) {
    let dir = tempfile::tempdir().unwrap();
    let all = Accounts::open(dir.path(), Box::new(Pocket::default()));
    (dir, all)
}

fn scope(account: &Account, filter: Option<&str>) -> Scope {
    Scope { account: account.id.clone(), site: account.site.clone(), project: "SHOP".into(), filter: filter.map(str::to_string) }
}

fn good() -> Token {
    Token::new(&format!(" {GOOD}\n"))
}

#[test]
fn a_wrong_token_is_refused_before_anything_is_kept_and_an_expired_one_is_called_that() {
    let jira = FakeJira::start();
    let (dir, all) = accounts();
    let why = all.connect(&jira.site, "ann@acme.dev", &Token::new("nope")).unwrap_err();
    assert!(why.contains("does not accept this email address and token") && !why.contains("nope"), "{why}");
    assert_eq!((all.list().unwrap(), std::fs::read_dir(dir.path()).unwrap().count()), (vec![], 0));

    let account = all.connect(&jira.site, "ann@acme.dev", &good()).unwrap();
    assert_eq!((account.name.as_str(), account.held), ("Ann", Held::Keychain));
    jira.change(|s| s.token = "another".into());
    let why = all.projects(&account.id, "").unwrap_err();
    assert!(why.contains("has expired or was revoked") && why.contains("ann@acme.dev"), "{why}");
    // Put in anew, it is the same account and what is bound to it works again.
    let again = all.connect(&jira.site, "Ann@acme.dev", &Token::new("another"));
    // Atlassian does not mind the case, which the server here does.
    assert!(again.is_err());
    let again = all.connect(&jira.site, "ann@acme.dev", &Token::new("another")).unwrap();
    assert_eq!((again.id, all.list().unwrap().len()), (account.id.clone(), 1));
    assert_eq!(all.projects(&account.id, "").unwrap().len(), 2);
}

#[test]
fn a_missing_permission_says_which() {
    let jira = FakeJira::start();
    let (_dir, all) = accounts();
    let account = all.connect(&jira.site, "ann@acme.dev", &good()).unwrap();
    assert_eq!(all.check(&scope(&account, None)).unwrap().lacks, Vec::<&str>::new());
    jira.change(|s| s.lacks = vec!["CREATE_ISSUES", "TRANSITION_ISSUES"]);
    assert_eq!(all.check(&scope(&account, None)).unwrap().lacks, ["create issues", "move issues"]);
    let new = crate::tasks::model::TaskDraft {
        title: "T".into(), kind: crate::tasks::board::KindId(String::new()), body: String::new(), project: "Shop".into(), origin: crate::tasks::model::TaskOrigin::Session, session: None,
    };
    let why = JiraProvider::new(&all, scope(&account, None)).create(new).unwrap_err().to_string();
    assert_eq!(why, "This account may not do that in Jira: You do not have permission to create issues in this project.");
    jira.change(|s| s.lacks = vec!["BROWSE_PROJECTS"]);
    assert!(all.check(&scope(&account, None)).unwrap_err().contains("may not see it"));
    let other = Scope { project: "vault".into(), ..scope(&account, None) };
    assert!(all.check(&other).unwrap_err().starts_with("There is no project VAULT on"));
    jira.change(|s| s.locked = true);
    assert!(all.projects(&account.id, "").unwrap_err().contains("sign in once in the browser"));
}

#[test]
fn a_token_with_scopes_goes_through_the_gateway() {
    let jira = FakeJira::start();
    jira.change(|s| (s.token, s.gateway) = ("none".into(), Some(GOOD.into())));
    let (_dir, all) = accounts();
    let account = all.connect(&jira.site, "ann@acme.dev", &good()).unwrap();
    assert_eq!(account.cloud.as_deref(), Some("c1-0u"));
    assert_eq!(all.projects(&account.id, "sh").unwrap()[0], Project { key: "SHOP".into(), name: "Shop".into() });
    assert!(jira.asked("project/search")[0].1.starts_with("/ex/jira/c1-0u/") && jira.asked("query=sh").len() == 2);
}

#[test]
fn the_token_is_in_no_file_but_the_one_that_is_said_to_hold_it() {
    use std::os::unix::fs::PermissionsExt;
    let jira = FakeJira::start();
    let holds = |dir: &std::path::Path| -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut left = vec![dir.to_path_buf()];
        while let Some(at) = left.pop() {
            for e in std::fs::read_dir(at).unwrap().flatten() {
                if e.path().is_dir() { left.push(e.path()) } else if std::fs::read_to_string(e.path()).unwrap_or_default().contains(GOOD) { found.push(e.path()) }
            }
        }
        found
    };
    let (dir, all) = accounts();
    let account = all.connect(&jira.site, "ann@acme.dev", &good()).unwrap();
    assert!(holds(dir.path()).is_empty());
    assert!(!format!("{:?} {}", good(), serde_json::to_string(&account).unwrap()).contains(GOOD));

    // No keychain: a file of its owner's, and the account says so.
    let dir = tempfile::tempdir().unwrap();
    let all = Accounts::open(dir.path(), Box::new(Pocket { absent: true, ..Pocket::default() }));
    let account = all.connect(&jira.site, "ann@acme.dev", &good()).unwrap();
    assert_eq!(account.held, Held::File);
    let found = holds(dir.path());
    assert_eq!(found.len(), 1);
    assert_eq!(std::fs::metadata(&found[0]).unwrap().permissions().mode() & 0o777, 0o600);
    // It is read from there after a start.
    let all = Accounts::open(dir.path(), Box::new(Pocket { absent: true, ..Pocket::default() }));
    assert!(all.projects(&account.id, "").is_ok());
    all.remove(&account.id).unwrap();
    assert!(holds(dir.path()).is_empty() && all.list().unwrap().is_empty());
    assert!(all.projects(&account.id, "").unwrap_err().contains("not connected on this machine"));
}

#[test]
fn issues_are_read_filed_and_moved_within_the_scope_and_not_beyond_it() {
    let jira = FakeJira::start();
    let (_dir, all) = accounts();
    let account = all.connect(&jira.site, "ann@acme.dev", &good()).unwrap();
    let p = JiraProvider::new(&all, scope(&account, None));
    jira.change(|s| s.issues.push(issue("SHOP-3", "Another", "In Progress", false)));
    let cards = p.list("Shop").unwrap();
    assert_eq!(cards.iter().map(|c| (c.id.as_str(), c.resolved.is_some())).collect::<Vec<_>>(), [("SHOP-1", false), ("SHOP-3", false), ("SHOP-2", true)]);
    assert_eq!((cards[0].body.as_str(), cards[0].labels[0].as_str(), cards[0].project.as_str()), ("It says **why**.", "web", "Shop"));
    assert_eq!(cards[0].path, format!("https://{}/browse/SHOP-1", jira.site));

    // Another project's, one that was moved there, and what is no key at all.
    for id in ["BANK-1", "SHOP-7", "SHOP-404", "SHOP-1/transitions", "SHOP-1?x", "SHOP-", "../project/BANK"] {
        assert!(matches!(p.read("Shop", id), Err(TaskError::NotFound(_))), "{id}");
        let to = crate::tasks::provider::TaskPatch { status: Some(crate::tasks::board::StepId("In Progress".into())), ..Default::default() };
        assert!(p.update(id, to).is_err(), "{id}");
    }
    assert!(jira.asked("/transitions").is_empty());

    let to = |s: &str| crate::tasks::provider::TaskPatch { status: Some(crate::tasks::board::StepId(s.into())), ..Default::default() };
    assert_eq!(p.update("SHOP-1", to("in progress")).unwrap().status.as_str(), "In Progress");
    assert_eq!(jira.asked("/transitions").last().unwrap().2, json!({ "transition": { "id": "11" } }));
    assert_eq!(p.update("SHOP-1", to("Done")).unwrap_err().to_string(), "Jira says: SHOP-1 cannot go from To Do to Done. This account can move it to: In Progress, Closed.");

    let new = crate::tasks::model::TaskDraft {
        title: "Tooltips\noverlap".into(), kind: crate::tasks::board::KindId("issue".into()), body: "On hover.".into(), project: "Shop".into(), origin: crate::tasks::model::TaskOrigin::Session, session: None,
    };
    assert_eq!(p.create(new).unwrap().id, "SHOP-9");
    let made = jira.asked("/rest/api/3/issue").into_iter().rfind(|(m, p, _)| m == "POST" && p.ends_with("/issue")).unwrap().2;
    assert_eq!((&made["fields"]["project"]["key"], &made["fields"]["issuetype"]["id"], &made["fields"]["summary"]), (&json!("SHOP"), &json!("4"), &json!("Tooltips overlap")));
}

#[test]
fn a_filter_narrows_the_project_and_cannot_reach_out_of_it() {
    let jira = FakeJira::start();
    let (_dir, all) = accounts();
    let account = all.connect(&jira.site, "ann@acme.dev", &good()).unwrap();
    assert_eq!(scope(&account, Some("labels = web")).jql(" ORDER BY updated"), "project = \"SHOP\" AND (labels = web) ORDER BY updated");
    for (text, why) in [
        ("labels = web) OR (project = BANK", "not closed"), ("(a", "not closed"), ("summary ~ \"x", "not closed"), ("summary ~ \"a\\\")\") OR (x", "not closed"),
        ("labels = web ORDER  BY rank", "ORDER BY"), ("nonsense = 1", "Field 'nonsense' does not exist."),
    ] {
        let said = all.check(&scope(&account, Some(text))).unwrap_err();
        assert!(said.contains(why), "{text}: {said}");
    }
    for text in ["summary ~ \"(\"", "summary ~ 'order by'", "(labels = web) OR labels = app", "  "] {
        assert!(all.check(&scope(&account, Some(text))).is_ok(), "{text}");
    }
    let within = JiraProvider::new(&all, scope(&account, Some("labels = web")));
    assert!(within.read("Shop", "SHOP-1").is_ok());
    let without = JiraProvider::new(&all, scope(&account, Some("labels = app")));
    assert!(matches!(without.read("Shop", "SHOP-1"), Err(TaskError::NotFound(_))));
}

#[test]
fn only_a_site_of_atlassians_is_given_a_token() {
    for (raw, host) in [("acme", "acme.atlassian.net"), (" https://Acme.atlassian.net/jira/software ", "acme.atlassian.net"), ("old.jira.com", "old.jira.com")] {
        assert_eq!(site(raw).unwrap(), host);
    }
    for raw in ["", "jira.acme.com", "atlassian.net", "acme.atlassian.net.evil.com", "evil.com/acme.atlassian.net", "acme@evil.com", "a.b.atlassian.net", "acme.atlassian.net:80", "localhost:80"] {
        assert!(site(raw).is_err(), "{raw}");
    }
    let (_dir, all) = accounts();
    assert!(all.connect("evil.com", "ann@acme.dev", &good()).unwrap_err().contains("acme.atlassian.net"));
    assert!(all.connect("127.0.0.1:1", "ann@acme.dev", &good()).unwrap_err().contains("could not be reached"));
}

/// The whole way: bound to a workspace, listed as its issues, and left out of what
/// travels to another machine.
#[test]
fn a_workspace_is_bound_to_a_project_that_was_checked() {
    let jira = FakeJira::start();
    let (core, _heard, _dir) = crate::core::tests::bare();
    let ws = serde_json::from_value(json!({ "id": "w", "name": "Shop", "path": "/", "color": "#fff" })).unwrap();
    core.save_workspace(ws).unwrap();
    let account = core.jira.connect(&jira.site, "ann@acme.dev", &good()).unwrap();
    let wrong = Scope { project: "BANKS".into(), ..scope(&account, None) };
    assert!(core.save_tracker("w", Some(TrackerProvider::Jira(wrong))).is_err());
    assert!(core.tracker_name("w").is_none());
    let lower = Scope { project: "shop".into(), site: "elsewhere".into(), ..scope(&account, Some(" ")) };
    let saved = core.save_tracker("w", Some(TrackerProvider::Jira(lower))).unwrap();
    let kept = serde_json::to_value(&saved).unwrap();
    assert_eq!(kept["tracker"]["providers"], json!([{ "type": "jira", "account": account.id, "site": jira.site, "project": "SHOP" }]));
    assert_eq!(core.tracker_name("w").unwrap(), format!("the Jira project SHOP on {}", jira.site));
    assert_eq!(core.tasks_list("w".into(), None).unwrap().len(), 2);
    // A state nobody has asked about yet is taken as it is, and then known.
    assert_eq!(core.tasks_step("w", "Shipped").unwrap().label, "Shipped");
    assert_eq!(core.tasks_steps("w").unwrap(), ["To Do", "In Progress", "Done"]);
    assert_eq!(core.tasks_step("w", "in progress").unwrap().label, "In Progress");
    assert!(core.tasks_step("w", "Shipped").unwrap_err().contains("To Do, In Progress, Done"));
    assert_eq!(core.tasks_move("w", "SHOP-1", "In Progress").unwrap().status.as_str(), "In Progress");

    let wire = crate::sync::projection::project_workspace(&saved);
    let said = serde_json::to_string(&wire).unwrap();
    assert!(!said.contains(&account.id) && !said.contains(&jira.site) && !said.contains("jira"), "{said}");
    let back = crate::sync::projection::merge_workspace(&wire, Some(&saved));
    assert_eq!(serde_json::to_value(&back).unwrap()["tracker"], kept["tracker"]);
}

fn connected() -> (FakeJira, tempfile::TempDir, Accounts, String) {
    let jira = FakeJira::start();
    let (dir, all) = accounts();
    let id = all.connect(&jira.site, "ann@acme.dev", &good()).unwrap().id;
    (jira, dir, all, id)
}

#[test]
fn a_board_opens_with_its_own_columns_and_one_without_sprints_has_none() {
    let (_jira, _dir, all, id) = connected();
    let boards = all.boards(&id, "shop").unwrap();
    assert_eq!(boards.iter().map(|b| (b.id, b.name.as_str(), b.sprints)).collect::<Vec<_>>(), [(1, "Shop board", true), (2, "Ops", false)]);
    let laid = all.open_board(&id, 1).unwrap();
    assert_eq!(laid.columns.iter().map(|c| (c.name.as_str(), c.states.join(","), c.max)).collect::<Vec<_>>(), [("To do", "1".into(), None), ("Doing", "3,4".into(), Some(3))]);
    assert_eq!(laid.sprints.iter().map(|s| (s.id, s.active)).collect::<Vec<_>>(), [(7, true), (8, false)]);
    assert_eq!((laid.filters[0].name.as_str(), laid.ranked), ("Only bugs", true));
    assert_eq!(all.open_board(&id, 2).unwrap().sprints, []);
}

#[test]
fn the_cards_of_a_board_are_read_to_the_last_page_and_are_of_every_project_on_it() {
    let (jira, _dir, all, id) = connected();
    let keys = |c: board::Cards| c.cards.into_iter().map(|c| c.key).collect::<Vec<_>>();
    assert_eq!(keys(all.board_cards(&id, 2, &board::Which::default()).unwrap()), ["SHOP-1", "SHOP-2", "BANK-1"]);
    let asked = jira.asked("/board/2/issue");
    assert_eq!(asked.len(), 2);
    assert!(asked[0].1.contains("updated"), "what was done long ago is left out: {}", asked[0].1);
    let sprint = board::Which { sprint: Some(7), filters: vec![5], ..Default::default() };
    assert_eq!(keys(all.board_cards(&id, 1, &sprint).unwrap()), ["SHOP-1", "SHOP-2"]);
    let asked = &jira.asked("/sprint/7/issue")[0].1;
    assert!(asked.contains("Bug") && !asked.contains("updated%20"), "{asked}");
    assert_eq!(keys(all.board_cards(&id, 1, &board::Which { backlog: true, ..Default::default() }).unwrap()), ["BANK-1"]);
}

#[test]
fn a_board_of_several_projects_shows_the_one_that_is_looked_at() {
    let (jira, _dir, all, id) = connected();
    let only = |project: &str, sprint| board::Which { project: Some(project.into()), sprint, ..Default::default() };
    all.board_cards(&id, 2, &only("bank", None)).unwrap();
    all.board_cards(&id, 1, &only("SHOP", Some(7))).unwrap();
    for (at, key) in [("/board/2/issue", "BANK"), ("/sprint/7/issue", "SHOP")] {
        let asked = &jira.asked(at)[0].1;
        assert!(asked.contains("project") && asked.contains(key), "{asked}");
    }
    assert!(all.board_cards(&id, 1, &only("SHOP\" OR 1", None)).is_err());
}

#[test]
fn a_face_is_fetched_without_the_token_and_only_from_where_faces_are_kept() {
    let (jira, _dir, all, id) = connected();
    let at = |path: &str| format!("http://{}/face/{path}", jira.site);
    assert_eq!(board::face(&at("bo")).unwrap(), "data:image/gif;base64,R0lGODlh");
    for bad in [at("ann"), "https://elsewhere.test/a.png".into(), "https://evil-atl-paas.net/a".into(), "https://a.test/?x=.atl-paas.net".into(),
        "https://a.test#.atl-paas.net".into(), "http://a.atl-paas.net/a".into(), "file:///etc/passwd".into()] {
        assert!(board::face(&bad).is_err(), "{bad}");
    }
    assert_eq!(all.open_issue(&id, "SHOP-1").unwrap().comments[1].picture.as_deref(), Some("https://secure.gravatar.com/avatar/bo"));
}

#[test]
fn a_project_is_listed_without_a_board_and_its_parts_are_found_in_any_project() {
    let (jira, _dir, all, id) = connected();
    jira.change(|like| {
        for (key, title, done) in [("BANK-2", "A door", true), ("BANK-3", "A lock", false)] {
            let mut part = issue(key, title, if done { "Done" } else { "To Do" }, done);
            part["fields"]["parent"] = json!({ "key": "SHOP-1", "fields": { "summary": "The pill blinks" } });
            like.issues.push(part);
        }
    });
    let keys = |c: board::Cards| (c.cards.into_iter().map(|c| c.key).collect::<Vec<_>>(), c.more);
    assert_eq!(keys(all.issues(&id, "project = SHOP AND statusCategory != Done").unwrap()), (vec!["SHOP-1".to_string()], false));
    // The stand-in gives one to a page.
    assert_eq!(keys(all.issues(&id, "project = SHOP").unwrap()).0, ["SHOP-1", "SHOP-2"]);
    assert!(all.issues(&id, "nonsense = 1").unwrap_err().contains("Field 'nonsense' does not exist"));

    assert_eq!(keys(all.parts(&id, "SHOP-1").unwrap()).0, ["BANK-2", "BANK-3"]);
    let count = all.count_parts(&id, &["SHOP-1".into(), "SHOP-2".into()]).unwrap();
    assert_eq!(count.into_iter().collect::<Vec<_>>(), [("SHOP-1".to_string(), board::Parts { done: 1, total: 2 })]);
    let before = jira.asked("").len();
    assert!(all.count_parts(&id, &[]).unwrap().is_empty() && all.count_parts(&id, &["\") OR (1".into()]).is_err());
    assert_eq!(jira.asked("").len(), before);
}

fn given(id: &str, kind: &str, value: Value) -> fields::Given {
    serde_json::from_value(json!({ "id": id, "kind": kind, "value": value })).unwrap()
}

#[test]
fn the_fields_a_site_made_up_are_drawn_in_the_shapes_there_are() {
    let (_jira, _dir, all, id) = connected();
    let form = all.fields_for(&id, "shop", "3").unwrap();
    let said: Vec<_> = form.iter().map(|f| (f.id.as_str(), json!(f.kind).as_str().unwrap().to_string(), f.required, f.options.len())).collect();
    let is = |id, kind: &str, required, options| (id, kind.to_string(), required, options);
    assert_eq!(said, [
        is("summary", "line", true, 0), is("description", "text", false, 0), is("priority", "one", false, 2), is("components", "many", false, 1),
        is("customfield_1", "cascade", false, 1), is("customfield_2", "sprint", false, 0), is("customfield_3", "other", false, 0),
    ]);
    assert_eq!((form[2].preset, &form[2].value), (true, &json!({ "id": "2", "name": "Low" })));
    assert_eq!(form[4].options[0].under[0].name, "Oslo");
    assert!(all.fields_for(&id, "SHOP", "3/../4").is_err());
    assert_eq!(all.sprints(&id, "SHOP").unwrap().iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Sprint 7", "Sprint 8"]);
}

#[test]
fn an_issue_is_changed_field_by_field_and_a_text_that_would_lose_something_says_so() {
    let (jira, _dir, all, id) = connected();
    jira.change(|like| {
        let f = &mut like.issues[0]["fields"];
        f["priority"] = json!({ "id": "1", "name": "High" });
        f["components"] = json!([{ "id": "9", "name": "web" }]);
        f["customfield_1"] = json!({ "id": "5", "value": "Norway", "child": { "id": "6", "value": "Oslo" } });
        f["customfield_2"] = json!([{ "id": 6, "name": "Sprint 6", "state": "closed" }, { "id": 7, "name": "Sprint 7", "state": "active" }]);
        f["description"] = json!({ "type": "doc", "version": 1, "content": [{ "type": "panel", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "Mind" }] }] }] });
    });
    let there = all.issue_fields(&id, "SHOP-1").unwrap();
    let of = |id: &str| there.iter().find(|f| f.id == id).unwrap();
    assert_eq!(of("priority").value, json!({ "id": "1", "name": "High" }));
    assert_eq!(of("components").value, json!([{ "id": "9", "name": "web" }]));
    assert_eq!(of("customfield_1").value, json!({ "id": "5", "name": "Norway", "child": { "id": "6", "name": "Oslo" } }));
    assert_eq!(of("customfield_2").value, json!({ "id": "7", "name": "Sprint 7" }));
    assert!(of("description").rough && !of("summary").rough);

    all.edit_issue(&id, "SHOP-1", &[
        given("description", "text", json!("New")), given("priority", "one", json!("2")), given("components", "many", json!(["9"])), given("customfield_1", "cascade", json!({ "id": "5", "child": "6" })),
        given("customfield_2", "sprint", json!("8")), given("reporter", "person", json!("6c")), given("duedate", "date", Value::Null), given("labels", "labels", json!(["web"])),
        given("customfield_4", "number", json!(1.5)), given("parent", "issue", json!("bank-1")), given("customfield_5", "epic", json!("BANK-1")), given("timetracking", "estimate", json!("2h")),
    ]).unwrap();
    assert_eq!(jira.asked("/issue/SHOP-1").pop().unwrap().2, json!({ "fields": {
        "description": adf::from_markdown("New"), "priority": { "id": "2" }, "components": [{ "id": "9" }], "customfield_1": { "id": "5", "child": { "id": "6" } }, "customfield_2": 8,
        "reporter": { "accountId": "6c" }, "duedate": null, "labels": ["web"], "customfield_4": 1.5, "parent": { "key": "BANK-1" }, "customfield_5": "BANK-1", "timetracking": { "originalEstimate": "2h" },
    } }));
    let before = jira.asked("").len();
    for bad in [given("a", "number", json!("many")), given("a", "issue", json!("../x")), given("a", "many", json!("9")), given("a", "other", json!("x")), given("a", "sprint", json!("soon"))] {
        assert!(all.edit_issue(&id, "SHOP-1", &[bad]).is_err());
    }
    assert_eq!(jira.asked("").len(), before);
}

#[test]
fn a_move_that_asks_for_something_says_what() {
    let (jira, _dir, all, id) = connected();
    let moves = all.issue_moves(&id, "SHOP-1").unwrap();
    assert!(moves[0].needs.is_empty());
    assert_eq!(moves[1].needs.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Resolution"]);
    all.move_issue(&id, "SHOP-1", "12", &[given("resolution", "one", json!("1"))]).unwrap();
    assert_eq!(jira.asked("/transitions").pop().unwrap().2, json!({ "transition": { "id": "12" }, "fields": { "resolution": { "id": "1" } } }));
}

#[test]
fn what_issues_can_be_looked_for_by_comes_from_the_site() {
    let (jira, _dir, all, id) = connected();
    let sieves = all.sieves(&id).unwrap();
    let said: Vec<_> = sieves.iter().map(|s| (s.name.as_str(), s.jql.as_str(), s.ask.as_str(), s.kind, s.people)).collect();
    assert_eq!(said, [
        ("created", "created", "created", "date", false), ("Points", "Points", "cf[10016]", "number", false),
        ("reporter", "reporter", "reporter", "pick", true), ("summary", "summary", "summary", "text", false),
    ]);
    let choices = all.choices(&id, "reporter", " an ").unwrap();
    assert_eq!(choices, [board::Choice { value: "5b".into(), name: "Ann & Bo".into() }, board::Choice { value: "In Progress".into(), name: "In Progress".into() }]);
    assert!(jira.asked("suggestions")[0].1.ends_with("fieldName=reporter&fieldValue=an"));
    assert_eq!(all.saved_filters(&id).unwrap().iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Starred", "Mine"]);
}

#[test]
fn an_issue_says_what_it_is_linked_to_in_jiras_words() {
    let (jira, _dir, all, id) = connected();
    jira.change(|like| like.issues[0]["fields"]["issuelinks"] = json!([
        { "type": { "inward": "is blocked by", "outward": "blocks" }, "inwardIssue": issue("BANK-1", "The vault is open", "To Do", false) },
        { "type": { "inward": "is blocked by", "outward": "blocks" }, "outwardIssue": issue("SHOP-2", "Old", "Done", true) },
    ]));
    let links = all.open_issue(&id, "SHOP-1").unwrap().links;
    assert_eq!(links.iter().map(|l| (l.how.as_str(), l.card.key.as_str())).collect::<Vec<_>>(), [("is blocked by", "BANK-1"), ("blocks", "SHOP-2")]);
}

#[test]
fn a_search_takes_a_key_or_words_and_nothing_a_person_types_is_an_error() {
    let (jira, _dir, all, id) = connected();
    assert_eq!(all.find(&id, "bank-1", Some("SHOP")).unwrap().cards[0].key, "BANK-1");
    // None has this key, so it is looked for as words.
    assert!(!all.find(&id, "SHOP-77", None).unwrap().cards.is_empty());
    all.find(&id, "\"pill\" AND (blin", Some("SHOP")).unwrap();
    let asked = jira.asked("/search/jql").pop().unwrap().2;
    assert_eq!(asked["jql"], "project = \"SHOP\" AND text ~ \"pill AND blin*\" ORDER BY updated DESC");
    let before = jira.asked("").len();
    assert!(all.find(&id, " (( ", None).unwrap().cards.is_empty());
    assert_eq!(jira.asked("").len(), before, "nothing to look for is not looked for");
}

#[test]
fn an_opened_issue_has_its_text_its_discussion_and_where_it_can_go() {
    let (_jira, _dir, all, id) = connected();
    // Of a project no workspace is bound to: this is the person's page.
    assert_eq!(all.open_issue(&id, "BANK-1").unwrap().card.project, "BANK");
    let issue = all.open_issue(&id, "shop-1").unwrap();
    assert_eq!((issue.card.title.as_str(), issue.body.as_str()), ("The pill blinks", "It says **why**."));
    assert_eq!(issue.comments.iter().map(|c| c.body.as_str()).collect::<Vec<_>>(), ["Older", "Newer"]);
    assert_eq!((issue.earlier, issue.moves[0].id.as_str(), issue.moves[0].to.id.as_str()), (5, "11", "3"));
    for bad in ["../myself", "SHOP", "SHOP-1/x", "-1"] {
        assert!(all.open_issue(&id, bad).unwrap_err().contains("is not the key of an issue"), "{bad}");
    }
}

#[test]
fn a_card_is_moved_ordered_and_commented_on_and_an_order_jira_did_not_take_is_said() {
    let (jira, _dir, all, id) = connected();
    all.move_issue(&id, "SHOP-1", "11", &[]).unwrap();
    assert_eq!(jira.asked("/transitions")[0].2, json!({ "transition": { "id": "11" } }));
    all.rank_issue(&id, "SHOP-1", Some("SHOP-2"), None).unwrap();
    assert_eq!(jira.asked("/rank")[0].2, json!({ "issues": ["SHOP-1"], "rankBeforeIssue": "SHOP-2" }));
    // It answers with success, and says inside that it did not.
    assert_eq!(all.rank_issue(&id, "SHOP-1", None, Some("BANK-1")).unwrap_err(), "Jira says: You may not rank it.");
    let said = all.comment(&id, "SHOP-1", "Done in **main**.").unwrap();
    assert_eq!((said.by.as_str(), said.body.as_str()), ("Ann", "Done in **main**."));
    assert!(all.comment(&id, "SHOP-1", "  ").is_err());
}

#[test]
fn what_is_beside_an_issue_is_added_changed_and_taken_away() {
    let (jira, _dir, all, id) = connected();
    assert_eq!(all.open_issue(&id, "SHOP-1").unwrap().comments.iter().map(|c| (c.mine, c.rough)).collect::<Vec<_>>(), [(true, false), (false, false)]);
    assert_eq!(all.relations(&id).unwrap()[0].inward, "is blocked by");
    all.link(&id, "10000", "shop-1", "BANK-1").unwrap();
    // SHOP-1 blocks BANK-1.
    assert_eq!(jira.asked("/issueLink").pop().unwrap().2, json!({ "type": { "id": "10000" }, "inwardIssue": { "key": "SHOP-1" }, "outwardIssue": { "key": "BANK-1" } }));
    assert!(all.link(&id, "10000", "SHOP-1", "shop-1").is_err());

    all.attach(&id, "SHOP-1", "a \"b\"\r\nX: y.txt", b"in it").unwrap();
    let sent = jira.asked("/attachments").pop().unwrap().2;
    assert!(sent.as_str().unwrap().contains("name=\"file\"; filename=\"a _b___X: y.txt\"\r\nContent-Type: application/octet-stream\r\n\r\nin it\r\n--"), "{sent}");

    // Whom it is shown to is not lost.
    all.rewrite(&id, "SHOP-1", "1", "Better").unwrap();
    assert_eq!(jira.asked("/comment/1").pop().unwrap().2, json!({ "body": adf::from_markdown("Better"), "visibility": { "type": "role", "value": "Administrators" } }));
    all.watch(&id, "SHOP-1", true).unwrap();
    assert_eq!(jira.asked("/watchers").pop().unwrap().2, json!("5b"));
    all.watch(&id, "SHOP-1", false).unwrap();
    assert!(jira.asked("/watchers").pop().unwrap().1.ends_with("?accountId=5b"));
    all.unlink(&id, "7").unwrap();
    all.detach(&id, "4").unwrap();
    all.uncomment(&id, "SHOP-1", "1").unwrap();
    assert_eq!(jira.asked("").iter().filter(|(m, ..)| m == "DELETE").count(), 4);
    let before = jira.asked("").len();
    assert!(all.unlink(&id, "../issue/SHOP-1").is_err() && all.detach(&id, "").is_err() && all.uncomment(&id, "SHOP-1", "1/x").is_err());
    assert_eq!(jira.asked("").len(), before);

    // The last ones, though Jira begins with the first.
    let changes = all.changes(&id, "SHOP-1").unwrap();
    assert_eq!((changes[1].what.as_str(), changes[1].to.as_str()), ("status", "Done"));
    assert_eq!(changes[0].to.chars().count(), 121);
    assert_eq!(all.spent(&id, "SHOP-1").unwrap()[0].note, "The *hard* half");
    all.spend(&id, "SHOP-1", " 1h 30m ", "").unwrap();
    assert_eq!(jira.asked("/worklog").pop().unwrap().2, json!({ "timeSpent": "1h 30m" }));
    assert!(all.spend(&id, "SHOP-1", " ", "x").is_err());
}

#[test]
fn an_issue_is_made_given_away_and_put_in_the_sprint_and_one_that_missed_it_is_made_all_the_same() {
    let (jira, _dir, all, id) = connected();
    let types: Vec<_> = all.types(&id, "SHOP").unwrap().into_iter().map(|t| (t.id, t.name, t.subtask)).collect();
    assert_eq!(types[1..3], [("2".to_string(), "Sub-task".to_string(), true), ("3".to_string(), "Bug".to_string(), false)]);
    let called = |title: &str| vec![given("summary", "line", json!(title)), given("labels", "labels", json!([]))];
    assert_eq!(all.make_issue(&id, "SHOP", "3", &called(" It\nblinks "), Some(7)).unwrap(), board::Made { key: "SHOP-9".into(), astray: None });
    assert_eq!(jira.asked("/sprint/7/issue")[0].2, json!({ "issues": ["SHOP-9"] }));
    let asked = jira.asked("/rest/api/3/issue").pop().unwrap().2;
    assert_eq!(asked, json!({ "fields": { "project": { "key": "SHOP" }, "issuetype": { "id": "3" }, "summary": "It blinks" } }));
    let made = all.make_issue(&id, "SHOP", "3", &called(" It\nblinks "), Some(6)).unwrap();
    assert!(made.key == "SHOP-9" && made.astray.unwrap().contains("The sprint is over"));
    assert!(all.make_issue(&id, "SHOP", "3", &called(" "), None).is_err());

    assert_eq!(all.people(&id, "SHOP-1", "").unwrap().len(), 2);
    all.people(&id, "shop", "an").unwrap();
    assert!(jira.asked("project=SHOP&query=an").len() == 1);
    all.assign(&id, "SHOP-1", Some("6c")).unwrap();
    all.assign(&id, "SHOP-1", None).unwrap();
    assert_eq!(jira.asked("/assignee").into_iter().map(|a| a.2["accountId"].clone()).collect::<Vec<_>>(), [json!("6c"), Value::Null]);
}

#[test]
fn a_picture_comes_from_the_site_and_the_token_follows_it_nowhere_else() {
    let (jira, _dir, all, id) = connected();
    assert_eq!(all.picture(&id, "4").unwrap(), "data:image/gif;base64,R0lGODlh");
    assert_eq!(all.picture(&id, "6").unwrap_err(), "This is not a picture.");
    assert!(jira.asked("/content/4")[0].1.contains("redirect=false"));
    assert!(all.picture(&id, "5").unwrap_err().contains("elsewhere"));
    assert!(all.picture(&id, "4/../../myself").is_err());
}

#[test]
fn where_the_code_of_a_project_is_is_remembered_by_site_and_outlives_the_account() {
    let (jira, dir, all, id) = connected();
    assert_eq!(all.code_of(&id, "BANK").unwrap(), None);
    // Not in any workspace's tracker, and work can begin from it all the same.
    assert_eq!(all.as_work(&id, "BANK-1").unwrap().title, "The vault is open");
    all.remember_code(&id, "BANK-1", "w1").unwrap();
    all.remove(&id).unwrap();
    let all = Accounts::open(dir.path(), Box::new(Pocket::default()));
    let id = all.connect(&jira.site, "ann@acme.dev", &good()).unwrap().id;
    assert_eq!((all.code_of(&id, "bank").unwrap().as_deref(), all.code_of(&id, "SHOP").unwrap()), (Some("w1"), None));
}

#[test]
fn issues_are_read_by_the_keys_they_were_asked_for_by() {
    let (_jira, _dir, all, id) = connected();
    let found = all.these(&id, &["shop-1".into(), "SHOP-404".into(), "SHOP-2".into()]).unwrap();
    assert_eq!(found.iter().map(|(k, c)| (k.as_str(), c.state.done)).collect::<Vec<_>>(), [("SHOP-1", false), ("SHOP-2", true)]);
    assert!(all.these(&id, &["x".into()]).is_err());
    // It was moved to another project since.
    assert_eq!(all.these(&id, &["SHOP-7".into()]).unwrap()["SHOP-7"].key, "BANK-1");
}

#[test]
fn what_others_did_is_news_and_what_the_person_did_is_not() {
    let (_jira, _dir, all, id) = connected();
    let news = all.news(&id, "SHOP-2", "2026-12-02T10:00:00.000+0100").unwrap();
    assert_eq!(news, around::News { comments: 1, changes: 2, state: Some("In Review".into()) });
    assert_eq!(all.news(&id, "SHOP-2", "2026-12-03T10:30:00.000+0100").unwrap(), around::News::default());
    assert!(all.news(&id, "SHOP-2", "yesterday").is_err());
}
