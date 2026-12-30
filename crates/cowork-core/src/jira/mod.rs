//! Jira Cloud, with an account the person connects by an API token (ADR-0025).
//!
//! The token is kept in the system's keychain and read from there when it is needed.
//! What is on record of an account is where it is and whose, never the token, and the
//! accounts belong to this machine: neither they nor a tracker that names one travels
//! with sync. A session is given no token either. What it does in Jira, the core does
//! for it, held to its workspace's project and filter.

mod adf;
pub mod around;
pub mod board;
pub mod fields;
mod http;
mod provider;
#[cfg(test)]
pub(crate) mod tests;
pub mod ways;

pub use http::Refusal;
pub use provider::JiraProvider;

use board::moves as moves_of;
use http::Http;
use crate::keep::{Held, Keep, Keychain, Token};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// How many projects are offered at once. Past that a person types what they look for.
/// Past that a project is looked for by name.
const OFFERED: usize = 1000;

/// An account as it is on record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    /// `acme.atlassian.net`.
    pub site: String,
    pub email: String,
    /// What Jira calls the person.
    pub name: String,
    /// Where its token is.
    pub held: Held,
    /// The site's id, where the token has scopes: such a one works only through
    /// Atlassian's gateway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud: Option<String>,
}

/// What of Jira is one workspace's tracker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    pub account: String,
    pub site: String,
    /// A project's key, `SHOP`.
    pub project: String,
    /// A condition in JQL that narrows it further.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Project {
    pub key: String,
    pub name: String,
}

/// What an account may do with a project it can read.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Checked {
    pub scope: Scope,
    /// What it may not, in words: "create issues".
    pub lacks: Vec<&'static str>,
}

/// Whether a site is a server on this machine that stands in for Jira. Only a debug
/// build takes one.
fn stands_in(site: &str) -> bool {
    cfg!(debug_assertions) && site.strip_prefix("127.0.0.1:").is_some_and(|p| p.parse::<u16>().is_ok())
}

/// A site by its host. It has to be one of Atlassian's: a token sent to a host that is
/// only spelled like it is a token given away.
fn site(raw: &str) -> Result<String, String> {
    let bare = raw.trim().trim_start_matches("https://").trim_start_matches("http://");
    let host = bare.split(['/', '?', '#']).next().unwrap_or_default().to_ascii_lowercase();
    if stands_in(&host) {
        return Ok(host);
    }
    let host = if host.contains('.') { host } else { format!("{host}.atlassian.net") };
    let name = host.strip_suffix(".atlassian.net").or_else(|| host.strip_suffix(".jira.com"));
    match name {
        Some(n) if !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => Ok(host),
        _ => Err("Write the site as acme.atlassian.net. Only Jira Cloud can be connected, by its address at Atlassian.".into()),
    }
}

/// A filter that can stand in brackets beside the project without reaching out of them.
fn filter(raw: Option<&str>) -> Result<Option<String>, String> {
    let text = raw.unwrap_or_default().trim();
    if text.is_empty() {
        return Ok(None);
    }
    let (mut depth, mut quote, mut bare) = (0i32, None, String::new());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(_), '\\') => _ = chars.next(),
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => {
                quote = Some(c);
                bare.push(' ');
            }
            (None, c) => {
                depth += match c { '(' => 1, ')' => -1, _ => 0 };
                if depth < 0 {
                    break;
                }
                bare.push(c.to_ascii_lowercase());
            }
        }
    }
    if depth != 0 || quote.is_some() {
        return Err("The filter has a bracket or a quote that is not closed.".into());
    }
    if bare.split_whitespace().collect::<Vec<_>>().windows(2).any(|w| w == ["order", "by"]) {
        return Err("Leave ORDER BY out of the filter. It says which issues, not in what order.".into());
    }
    Ok(Some(text.to_string()))
}

fn project(raw: &str) -> Result<String, String> {
    let key = raw.trim().to_ascii_uppercase();
    let good = key.starts_with(|c: char| c.is_ascii_uppercase()) && key.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if good { Ok(key) } else { Err(format!("“{}” is not the key of a project. It looks like SHOP.", raw.trim())) }
}

impl Scope {
    /// The issues of it, in JQL. `and` says which of them.
    fn jql(&self, and: &str) -> String {
        let filter = self.filter.as_ref().map(|f| format!(" AND ({f})")).unwrap_or_default();
        format!("project = \"{}\"{filter}{and}", self.project)
    }

    pub fn name(&self) -> String {
        let narrowed = if self.filter.is_some() { ", as far as its filter goes" } else { "" };
        format!("the Jira project {} on {}{narrowed}", self.project, self.site)
    }
}

pub struct Accounts {
    path: PathBuf,
    keep: Keep,
    /// One change at a time, from reading the file to writing it.
    changing: Mutex<()>,
    /// Tokens that were read, by account, so that a keychain that asks does so once.
    read: Mutex<HashMap<String, Token>>,
    /// The states of a project's issues, by account and project.
    states: Mutex<HashMap<(String, String), Vec<String>>>,
    /// Who each account is to its site.
    own: Mutex<HashMap<String, String>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Accounts {
    /// Those on record in the config directory `dir`.
    pub fn open(dir: &std::path::Path, keychain: Box<dyn Keychain>) -> Accounts {
        Accounts {
            path: dir.join("jira-accounts.json"),
            keep: Keep::new(keychain, dir.join("jira-tokens"), "Jira token"),
            changing: Mutex::default(),
            read: Mutex::default(),
            states: Mutex::default(),
            own: Mutex::default(),
        }
    }

    pub fn list(&self) -> Result<Vec<Account>, String> {
        match std::fs::read(&self.path) {
            // Not an empty list, or the next change would write over what is in it.
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("The Jira accounts on record cannot be read: {e}.")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(format!("The Jira accounts on record cannot be read: {e}.")),
        }
    }

    fn write(&self, all: &[Account]) -> Result<(), String> {
        let text = serde_json::to_string_pretty(all).map_err(|e| e.to_string())?;
        crate::store::Store::write_atomic(&self.path, &text).map_err(|e| format!("The account could not be put on record: {e}."))
    }

    fn account(&self, id: &str) -> Result<Account, String> {
        self.list()?.into_iter().find(|a| a.id == id).ok_or_else(|| "The Jira account of this project is not connected on this machine. Connect it in the project's settings.".into())
    }

    /// Connect an account, or give one that is a new token. Nothing is kept until Jira
    /// has accepted it.
    pub fn connect(&self, raw_site: &str, email: &str, token: &Token) -> Result<Account, String> {
        let (site, email) = (site(raw_site)?, email.trim());
        if !email.contains('@') || email.contains([':', '\n', '\r']) {
            return Err("Write the email address you sign in to Atlassian with.".into());
        }
        if token.is_empty() {
            return Err("Paste the API token.".into());
        }
        let me = |cloud: Option<&str>| Http::new(&site, cloud, email, token).get("/rest/api/3/myself", &[]);
        let (me, cloud) = match me(None) {
            // A token with scopes is as good as none at the site itself.
            Err(Refusal::Unknown) => match http::cloud_id(&site).map(|id| (me(Some(&id)), id)) {
                Some((Ok(who), id)) => (who, Some(id)),
                Some((Err(Refusal::Forbidden(_)), _)) => {
                    return Err("This token has scopes, and they do not let it read who you are. Make one without scopes, or give it read:jira-user, read:jira-work and write:jira-work.".into())
                }
                _ => return Err(format!("{} A token is copied whole, once, when it is made, and works only with the address of the account it was made in.", Refusal::Unknown.says(&site))),
            },
            Err(why) => return Err(why.says(&site)),
            Ok(who) => (who, None),
        };
        // What answers but knows nobody is not Jira, whatever its address.
        if me["accountId"].as_str().is_none() {
            return Err(format!("{site} answered, but not as Jira does."));
        }
        let _one = lock(&self.changing);
        let mut all = self.list()?;
        let had = all.iter().position(|a| a.site == site && a.email.eq_ignore_ascii_case(email));
        let id = had.map_or_else(|| ulid::Ulid::generate().to_string(), |n| all[n].id.clone());
        let account = Account {
            held: self.keep.put(&id, token)?,
            name: me["displayName"].as_str().unwrap_or(email).to_string(),
            id, site, cloud,
            email: email.to_string(),
        };
        lock(&self.read).insert(account.id.clone(), token.clone());
        match had {
            Some(n) => all[n] = account.clone(),
            None => all.push(account.clone()),
        }
        self.write(&all)?;
        Ok(account)
    }

    /// Forget an account and its token. Jira still honours the token until the person
    /// revokes it there.
    pub fn remove(&self, id: &str) -> Result<(), String> {
        let _one = lock(&self.changing);
        let mut all = self.list()?;
        let Some(at) = all.iter().position(|a| a.id == id) else { return Ok(()) };
        self.keep.forget(id, all[at].held)?;
        lock(&self.read).remove(id);
        all.remove(at);
        self.write(&all)
    }

    fn http(&self, account: &Account) -> Result<Http, String> {
        let had = lock(&self.read).get(&account.id).cloned();
        let token = match had {
            Some(token) => token,
            None => {
                let token = self.keep.get(&account.id, account.held)?;
                lock(&self.read).insert(account.id.clone(), token.clone());
                token
            }
        };
        Ok(Http::new(&account.site, account.cloud.as_deref(), &account.email, &token))
    }

    /// Ask Jira as an account. `f` says what, and the answer to why not is in words.
    fn ask<T>(&self, id: &str, f: impl FnOnce(&Http) -> Result<T, Refusal>) -> Result<T, String> {
        let account = self.account(id)?;
        f(&self.http(&account)?).map_err(|why| match why {
            // It was accepted when the account was connected, so it is not a wrong one.
            Refusal::Unknown => format!("The Jira token of {} no longer works. It has expired or was revoked. Make a new one and \
                put it in, in the project's settings.", account.email),
            why => why.says(&account.site),
        })
    }

    /// The projects an account can open whose name or key has `query` in it.
    pub fn projects(&self, id: &str, query: &str) -> Result<Vec<Project>, String> {
        let query = query.trim();
        let mut ask = vec![("orderBy", "name")];
        if !query.is_empty() {
            ask.push(("query", query));
        }
        let (all, _) = self.ask(id, |http| board::pages(http, "/rest/api/3/project/search", &ask, "values", OFFERED))?;
        Ok(all.iter().filter_map(|p| Some(Project { key: p["key"].as_str()?.into(), name: p["name"].as_str()?.into() })).collect())
    }

    /// Whether a workspace can have this for its tracker, and what the account may not
    /// do there.
    pub fn check(&self, wanted: &Scope) -> Result<Checked, String> {
        let account = self.account(&wanted.account)?;
        let scope = Scope {
            account: account.id.clone(),
            site: account.site.clone(),
            project: project(&wanted.project)?,
            filter: filter(wanted.filter.as_deref())?,
        };
        const MAY: [(&str, &str); 3] = [("BROWSE_PROJECTS", "read it"), ("CREATE_ISSUES", "create issues"), ("TRANSITION_ISSUES", "move issues")];
        let names = MAY.map(|(name, _)| name).join(",");
        let unseen = || format!("There is no project {} on {}, or {} may not see it.", scope.project, scope.site, account.email);
        let said = self.ask(&scope.account, |http| match http.get("/rest/api/3/mypermissions", &[("projectKey", &scope.project), ("permissions", &names)]) {
            Err(Refusal::Missing(_)) => Ok(None),
            said => said.map(Some),
        })?.ok_or_else(unseen)?;
        let lacks: Vec<_> = MAY.iter().filter(|(name, _)| said["permissions"][*name]["havePermission"] != true).map(|(_, what)| *what).collect();
        if lacks.contains(&MAY[0].1) {
            return Err(unseen());
        }
        if scope.filter.is_some() {
            self.ask(&scope.account, |http| match self::search(http, &scope.jql(""), 1) {
                Err(Refusal::Wrong(why)) => Ok(Err(format!("Jira cannot use this filter: {why}"))),
                said => said.map(Ok),
            })??;
        }
        Ok(Checked { scope, lacks })
    }

    /// The states of its issues, as far as they are known without asking.
    pub fn known_states(&self, scope: &Scope) -> Option<Vec<String>> {
        lock(&self.states).get(&(scope.account.clone(), scope.project.clone())).cloned()
    }

    /// The states an issue of the project can be in. Asked for once.
    pub fn states(&self, scope: &Scope) -> Result<Vec<String>, String> {
        if let Some(known) = self.known_states(scope) {
            return Ok(known);
        }
        let said = self.ask(&scope.account, |http| http.get(&format!("/rest/api/3/project/{}/statuses", scope.project), &[]))?;
        let mut states: Vec<String> = Vec::new();
        for state in said.as_array().into_iter().flatten().flat_map(|kind| kind["statuses"].as_array().into_iter().flatten()) {
            if let Some(name) = state["name"].as_str().filter(|n| !states.iter().any(|s| s == n)) {
                states.push(name.to_string());
            }
        }
        lock(&self.states).insert((scope.account.clone(), scope.project.clone()), states.clone());
        Ok(states)
    }
}

/// The issues a query finds, up to `limit` of them, in pages.
fn search(http: &Http, jql: &str, limit: usize) -> Result<Vec<Value>, Refusal> {
    let mut found = Vec::new();
    let mut page: Option<String> = None;
    while found.len() < limit {
        let mut ask = json!({ "jql": jql, "maxResults": (limit - found.len()).min(100), "fields": provider::FIELDS });
        if let Some(page) = &page {
            ask["nextPageToken"] = json!(page);
        }
        let said = http.post("/rest/api/3/search/jql", &ask)?;
        found.extend(said["issues"].as_array().cloned().unwrap_or_default());
        page = said["nextPageToken"].as_str().map(str::to_string);
        if page.is_none() {
            break;
        }
    }
    found.truncate(limit);
    Ok(found)
}
