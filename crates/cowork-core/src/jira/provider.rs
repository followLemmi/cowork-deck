//! A Jira project as a workspace's tracker.

use super::http::Http;
use super::{adf, search, Accounts, Refusal, Scope};
use crate::tasks::board::{KindId, StepId};
use crate::tasks::model::{Task, TaskDraft, TaskError, TaskOrigin};
use crate::tasks::provider::{ProviderCapabilities, TaskPatch, TaskProvider};
use serde_json::{json, Value};

pub(super) const FIELDS: &[&str] = &["summary", "status", "labels", "created", "resolutiondate", "updated", "issuetype", "project", "description"];
const OPEN: usize = 50;
const CLOSED: usize = 20;

pub struct JiraProvider<'a> {
    accounts: &'a Accounts,
    scope: Scope,
}

impl<'a> JiraProvider<'a> {
    pub fn new(accounts: &'a Accounts, scope: Scope) -> JiraProvider<'a> {
        JiraProvider { accounts, scope }
    }

    fn card(&self, project: &str, issue: &Value) -> Option<Task> {
        let (key, fields) = (issue["key"].as_str()?, &issue["fields"]);
        let text = |v: &Value| v.as_str().map(str::to_string);
        let closed = fields["status"]["statusCategory"]["key"] == "done";
        Some(Task {
            id: key.to_string(),
            title: text(&fields["summary"])?,
            kind: KindId(text(&fields["issuetype"]["name"]).unwrap_or_default()),
            status: StepId(text(&fields["status"]["name"]).unwrap_or_default()),
            project: project.to_string(),
            created: text(&fields["created"]).unwrap_or_default(),
            // Whether it is done is its state's to say. A project may set no resolution.
            resolved: closed.then(|| text(&fields["resolutiondate"]).or_else(|| text(&fields["updated"])).unwrap_or_default()),
            origin: TaskOrigin::Human,
            session: None,
            body: adf::to_markdown(&fields["description"]),
            path: format!("https://{}/browse/{key}", self.scope.site),
            damaged: None,
            conflict: false,
            labels: fields["labels"].as_array().into_iter().flatten().filter_map(text).collect(),
        })
    }

    fn page(&self, project: &str, and: &str, limit: usize) -> Result<Vec<Task>, TaskError> {
        let jql = self.scope.jql(and);
        let found = self.accounts.ask(&self.scope.account, |http| search(http, &jql, limit)).map_err(TaskError::Jira)?;
        Ok(found.iter().filter_map(|i| self.card(project, i)).collect())
    }

    /// An issue by its key, if it is of the scope. Its key alone does not say so: one that
    /// was moved to another project still answers to the old one, and the filter may
    /// leave it out.
    fn one(&self, id: &str) -> Result<Value, TaskError> {
        let none = || TaskError::NotFound(id.to_string());
        let number = id.strip_prefix(&self.scope.project).and_then(|r| r.strip_prefix('-')).ok_or_else(none)?;
        if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
            return Err(none());
        }
        let found = self.accounts.ask(&self.scope.account, |http| {
            let issue = match http.get(&format!("/rest/api/3/issue/{id}"), &[("fields", &FIELDS.join(","))]) {
                Err(Refusal::Missing(_)) => return Ok(None),
                issue => issue?,
            };
            if issue["fields"]["project"]["key"] != self.scope.project.as_str() {
                return Ok(None);
            }
            let Some(filter) = &self.scope.filter else { return Ok(Some(issue)) };
            let number: Option<i64> = issue["id"].as_str().and_then(|n| n.parse().ok());
            let said = http.post("/rest/api/3/jql/match", &json!({ "issueIds": [number], "jqls": [filter] }))?;
            let within = said["matches"][0]["matchedIssues"].as_array().is_some_and(|m| !m.is_empty());
            Ok(within.then_some(issue))
        });
        found.map_err(TaskError::Jira)?.ok_or_else(none)
    }
}

/// The kinds of issue that can be made in a project: neither an epic nor a part of
/// another issue.
pub(super) fn plain_kinds(http: &Http, project: &str) -> Result<Vec<Value>, Refusal> {
    let said = http.get(&format!("/rest/api/3/issue/createmeta/{project}/issuetypes"), &[])?;
    let plain = |k: &&Value| k["subtask"] != true && k["hierarchyLevel"].as_i64().unwrap_or(0) == 0;
    Ok(["issueTypes", "values"].iter().filter_map(|n| said[*n].as_array()).flatten().filter(plain).cloned().collect())
}

impl TaskProvider for JiraProvider<'_> {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities { can_create: true, can_resolve: false, statuses: self.accounts.known_states(&self.scope).unwrap_or_default() }
    }

    fn list(&self, project: &str) -> Result<Vec<Task>, TaskError> {
        self.list_page(project, None)
    }

    fn list_page(&self, project: &str, limit: Option<usize>) -> Result<Vec<Task>, TaskError> {
        let mut cards = self.page(project, " AND statusCategory != Done ORDER BY updated DESC", limit.unwrap_or(OPEN))?;
        cards.extend(self.page(project, " AND statusCategory = Done ORDER BY updated DESC", limit.unwrap_or(CLOSED))?);
        Ok(cards)
    }

    fn read(&self, project: &str, id: &str) -> Result<Task, TaskError> {
        self.card(project, &self.one(id)?).ok_or_else(|| TaskError::NotFound(id.to_string()))
    }

    fn create(&self, draft: TaskDraft) -> Result<Task, TaskError> {
        let Scope { account, project, site, .. } = &self.scope;
        let made = self.accounts.ask(account, |http| {
            let kinds = plain_kinds(http, project)?;
            let kind = kinds.iter().find(|k| k["name"] == draft.kind.as_str())
                .or_else(|| kinds.iter().find(|k| k["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case("task"))))
                .or(kinds.first());
            let Some(kind) = kind else {
                return Err(Refusal::Forbidden(format!("it may not create issues in {project}.")));
            };
            // One line, or Jira refuses it.
            let title = draft.title.split_whitespace().collect::<Vec<_>>().join(" ");
            let mut fields = json!({ "project": { "key": project }, "issuetype": { "id": kind["id"] }, "summary": title });
            if !draft.body.trim().is_empty() {
                fields["description"] = adf::from_markdown(&draft.body);
            }
            http.post("/rest/api/3/issue", &json!({ "fields": fields }))
        }).map_err(TaskError::Jira)?;
        let id = made["key"].as_str().unwrap_or_default().to_string();
        Ok(Task {
            path: if id.is_empty() { String::new() } else { format!("https://{site}/browse/{id}") },
            id,
            title: draft.title,
            kind: draft.kind,
            // Which state it begins in is the project's to say, and nobody asked yet.
            status: StepId(String::new()),
            project: draft.project,
            created: String::new(),
            resolved: None,
            origin: TaskOrigin::Human,
            session: None,
            body: draft.body,
            damaged: None,
            conflict: false,
            labels: Vec::new(),
        })
    }

    /// Which state closes an issue is not known until the project says so (#586).
    fn resolve(&self, _: &str) -> Result<Task, TaskError> {
        Err(TaskError::Jira("Say which state the issue is to be in.".into()))
    }

    /// Only its state can be changed. A title or a text a person changes in Jira.
    fn update(&self, id: &str, patch: TaskPatch) -> Result<Task, TaskError> {
        let mut issue = self.one(id)?;
        if patch.title.is_some() || patch.body.is_some() || patch.kind.is_some() {
            return Err(TaskError::Jira("Only the state of an issue can be changed from here.".into()));
        }
        let Some(to) = patch.status else { return self.read("", id) };
        let moves = format!("/rest/api/3/issue/{id}/transitions");
        let state = self.accounts.ask(&self.scope.account, |http| {
            let said = http.get(&moves, &[])?;
            let all: Vec<&Value> = said["transitions"].as_array().into_iter().flatten().collect();
            let same = |t: &&&Value| t["to"]["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(to.as_str()));
            let Some(way) = all.iter().find(same) else {
                let from = issue["fields"]["status"]["name"].as_str().unwrap_or_default();
                let ways: Vec<&str> = all.iter().filter_map(|t| t["to"]["name"].as_str()).collect();
                let ways = if ways.is_empty() { "nowhere".to_string() } else { ways.join(", ") };
                return Err(Refusal::Wrong(format!("{id} cannot go from {from} to {}. This account can move it to: {ways}.", to.as_str())));
            };
            http.post(&moves, &json!({ "transition": { "id": way["id"] } }))?;
            Ok(way["to"].clone())
        }).map_err(TaskError::Jira)?;
        // Not read back: it is what was just asked for and agreed to.
        issue["fields"]["status"] = state;
        self.card("", &issue).ok_or_else(|| TaskError::NotFound(id.to_string()))
    }
}
