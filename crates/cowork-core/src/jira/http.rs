//! Requests to Jira Cloud, and what its refusals mean in words.
//!
//! The token goes into one header and nowhere else. No redirect is followed, so it is
//! sent to no host but the site and Atlassian's own gateway, and no error quotes it.

use super::keep::Token;
use base64::{prelude::BASE64_STANDARD, Engine};
use serde_json::Value;
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(30);
/// A large file over a slow line.
const UPLOAD: Duration = Duration::from_secs(600);
/// A page of issues with long descriptions stays well below this.
const LARGEST: u64 = 32 * 1024 * 1024;
const GATEWAY: &str = "https://api.atlassian.com/ex/jira";

/// Why Jira did not do something.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// It does not know who this is: a wrong token or address, or one that has expired.
    /// Jira does not tell them apart.
    Unknown,
    /// It has had too many wrong tokens and wants the person to sign in on its page.
    Locked,
    /// It knows who this is, and they may not.
    Forbidden(String),
    /// There is none, or none this account may see. Jira does not tell them apart.
    Missing(String),
    Busy(Option<u64>),
    /// What was asked for is wrong, in Jira's words.
    Wrong(String),
    /// It could not be reached, or did not answer as Jira does.
    Unreachable(String),
}

impl Refusal {
    /// In words, for an account on `site`.
    pub fn says(&self, site: &str) -> String {
        match self {
            Refusal::Unknown => format!("{site} does not accept this email address and token."),
            Refusal::Locked => format!("{site} has had too many failed sign-ins and wants you to sign in once in the browser. Then try again."),
            Refusal::Forbidden(why) if why.is_empty() => "This account may not do that in Jira.".into(),
            Refusal::Forbidden(why) => format!("This account may not do that in Jira: {why}"),
            Refusal::Missing(why) if why.is_empty() => "Jira has nothing there, or nothing this account may see.".into(),
            Refusal::Missing(why) | Refusal::Wrong(why) => format!("Jira says: {why}"),
            Refusal::Busy(Some(s)) => format!("Jira is asked too often. Try again in {s} seconds."),
            Refusal::Busy(None) => "Jira is asked too often. Try again in a while.".into(),
            Refusal::Unreachable(why) => format!("{site} could not be reached: {why}"),
        }
    }
}

/// One account's way to its site.
pub struct Http {
    agent: ureq::Agent,
    base: String,
    header: String,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(PATIENCE))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .build()
        .new_agent()
}

/// Where a site is. In a debug build a plain address of this machine is taken as well,
/// for a server that stands in for Jira.
fn address(site: &str) -> String {
    if super::stands_in(site) { format!("http://{site}") } else { format!("https://{site}") }
}

impl Http {
    /// `cloud` is the site's id, where the token only works through the gateway.
    pub fn new(site: &str, cloud: Option<&str>, email: &str, token: &Token) -> Http {
        let base = match cloud {
            Some(id) if super::stands_in(site) => format!("{}/ex/jira/{id}", address(site)),
            Some(id) => format!("{GATEWAY}/{id}"),
            None => address(site),
        };
        let header = format!("Basic {}", BASE64_STANDARD.encode(format!("{email}:{}", token.reveal())));
        Http { agent: agent(), base, header }
    }

    pub fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value, Refusal> {
        let mut request = self.agent.get(format!("{}{path}", self.base));
        for (k, v) in query {
            request = request.query(*k, *v);
        }
        read(request.header("Authorization", &self.header).header("Accept", "application/json").call())
    }

    pub fn post(&self, path: &str, body: &Value) -> Result<Value, Refusal> {
        self.send(self.agent.post(format!("{}{path}", self.base)), body)
    }

    pub fn put(&self, path: &str, body: &Value) -> Result<Value, Refusal> {
        self.send(self.agent.put(format!("{}{path}", self.base)), body)
    }

    pub fn delete(&self, path: &str, query: &[(&str, &str)]) -> Result<Value, Refusal> {
        let mut request = self.agent.delete(format!("{}{path}", self.base));
        for (k, v) in query {
            request = request.query(*k, *v);
        }
        read(request.header("Authorization", &self.header).header("Accept", "application/json").call())
    }

    /// Send a file, as a form with nothing else in it.
    pub fn upload(&self, path: &str, name: &str, data: &[u8]) -> Result<Value, Refusal> {
        let edge = format!("cowork-{}", ulid::Ulid::generate());
        // It stands between quotes on a line of its own.
        let name: String = name.chars().map(|c| if c.is_control() || matches!(c, '"' | '\\') { '_' } else { c }).collect();
        let mut body = format!("--{edge}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(format!("\r\n--{edge}--\r\n").as_bytes());
        let request = self.agent.post(format!("{}{path}", self.base)).config().timeout_global(Some(UPLOAD)).build();
        let request = request.header("Authorization", &self.header).header("Accept", "application/json").header("X-Atlassian-Token", "no-check");
        read(request.header("Content-Type", format!("multipart/form-data; boundary={edge}")).send(&body[..]))
    }

    /// A file, if it is no larger than `most`.
    pub fn file(&self, path: &str, query: &[(&str, &str)], most: u64) -> Result<Vec<u8>, Refusal> {
        let mut request = self.agent.get(format!("{}{path}", self.base));
        for (k, v) in query {
            request = request.query(*k, *v);
        }
        let mut answer = request.header("Authorization", &self.header).call().map_err(|e| Refusal::Unreachable(format!("{e}.")))?;
        if answer.status().as_u16() != 200 {
            return Err(read(Ok(answer)).err().unwrap_or_else(|| Refusal::Missing(String::new())));
        }
        answer.body_mut().with_config().limit(most).read_to_vec().map_err(|e| Refusal::Unreachable(format!("{e}.")))
    }

    fn send(&self, request: ureq::RequestBuilder<ureq::typestate::WithBody>, body: &Value) -> Result<Value, Refusal> {
        let request = request.header("Authorization", &self.header);
        read(request.header("Accept", "application/json").header("Content-Type", "application/json").send(body.to_string()))
    }
}

/// Where Atlassian keeps the pictures of people. An address of one comes from Jira, and
/// what is somewhere else is not asked for.
const FACES: [&str; 6] = ["avatars.githubusercontent.com", ".atl-paas.net", ".atlassian.com", ".atlassian.net", ".gravatar.com", ".wp.com"];

fn face_address(url: &str) -> bool {
    let host = |rest: &str| rest.split(['/', '?', '#']).next().unwrap_or_default().to_ascii_lowercase();
    match url.split_once("://") {
        Some(("https", rest)) => FACES.iter().any(|f| host(rest).ends_with(f)),
        Some(("http", rest)) => super::stands_in(&host(rest)),
        _ => false,
    }
}

/// Somebody's picture. It is there for everybody, so no token is sent.
pub fn face(url: &str, most: u64) -> Result<Vec<u8>, String> {
    let none = || "There is no picture there.".to_string();
    let mut url = url.to_string();
    // One without a picture of their own is sent on to one that is drawn for them.
    for _ in 0..4 {
        if !face_address(&url) {
            return Err(none());
        }
        let mut answer = agent().get(&url).call().map_err(|_| none())?;
        match answer.status().as_u16() {
            200 => return answer.body_mut().with_config().limit(most).read_to_vec().map_err(|_| none()),
            300..=399 => url = answer.headers().get("location").and_then(|v| v.to_str().ok()).ok_or_else(none)?.to_string(),
            _ => return Err(none()),
        }
    }
    Err(none())
}

/// The id of a site, which anybody may ask for.
pub fn cloud_id(site: &str) -> Option<String> {
    let said = read(agent().get(format!("{}/_edge/tenant_info", address(site))).call()).ok()?;
    let id = said["cloudId"].as_str()?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).then(|| id.to_string())
}

fn read(answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, Refusal> {
    let mut answer = answer.map_err(|e| Refusal::Unreachable(match e {
        ureq::Error::Timeout(_) => "it took too long to answer.".into(),
        ureq::Error::HostNotFound => "there is no such address.".into(),
        e => format!("{e}."),
    }))?;
    let status = answer.status().as_u16();
    let named = |name: &str| answer.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    let login = named("x-seraph-loginreason").unwrap_or_default();
    let after = named("retry-after").and_then(|v| v.parse().ok());
    let text = answer.body_mut().with_config().limit(LARGEST).read_to_string().unwrap_or_default();
    let said: Option<Value> = serde_json::from_str(&text).ok();
    // Some of its pages answer whoever failed to sign in as they would a stranger, with
    // nothing in it and no error.
    if login.contains("AUTHENTICATION_DENIED") {
        return Err(Refusal::Locked);
    }
    if status == 401 || login.contains("AUTHENTICATED_FAILED") {
        return Err(Refusal::Unknown);
    }
    let why = said.as_ref().map(complaint).unwrap_or_default();
    match status {
        200..=299 if text.trim().is_empty() => Ok(Value::Null),
        200..=299 => said.ok_or_else(|| Refusal::Unreachable("what answered is not Jira.".into())),
        400 | 409 | 422 => Err(Refusal::Wrong(if why.is_empty() { format!("it cannot do that ({status}).") } else { why })),
        403 => Err(Refusal::Forbidden(why)),
        404 => Err(Refusal::Missing(why)),
        429 => Err(Refusal::Busy(after)),
        300..=399 => Err(Refusal::Unreachable("it sends requests elsewhere, so this is not the site's own address.".into())),
        _ => Err(Refusal::Unreachable(format!("it answered with an error ({status})."))),
    }
}

/// What Jira says is wrong, from wherever in its answer it says so.
fn complaint(said: &Value) -> String {
    let list = said["errorMessages"].as_array().into_iter().flatten().filter_map(|m| m.as_str().map(str::to_string));
    let fields = said["errors"].as_object().into_iter().flatten().filter_map(|(k, v)| Some(format!("{k}: {}", v.as_str()?)));
    let one = said["message"].as_str().map(str::to_string);
    list.chain(fields).chain(one).collect::<Vec<_>>().join(" ").chars().take(400).collect()
}
