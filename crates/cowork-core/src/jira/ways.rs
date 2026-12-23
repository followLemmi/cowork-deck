//! Which state an issue goes to when the work on it begins, is in review, and is merged.
//! A person says so once for a project, and saying it is what lets those moves happen
//! by themselves (#586). A project nobody said it for is left as it is.

use super::{lock, moves_of, Accounts, Refusal};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

/// How far the work on an issue is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    Started,
    Review,
    Done,
}

/// The state for each stage by its name, or `None` to leave the issue where it is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ways {
    pub started: Option<String>,
    pub review: Option<String>,
    pub done: Option<String>,
}

impl Ways {
    pub fn at(&self, stage: Stage) -> Option<&str> {
        match stage {
            Stage::Started => &self.started,
            Stage::Review => &self.review,
            Stage::Done => &self.done,
        }.as_deref()
    }
}

/// What became of moving an issue.
#[derive(Debug, PartialEq)]
pub enum Went {
    /// To this state, as the site spells it.
    To(String),
    /// It was there, or was done and is not to be taken back.
    Was,
    /// Jira does not let it, and would not the next time either.
    Not(String),
}

impl Accounts {
    fn all_ways(&self) -> Result<BTreeMap<String, Ways>, String> {
        match std::fs::read(self.path.with_file_name("jira-states.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("jira-states.json cannot be read ({e})")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn ways_at(&self, site: &str, project: &str) -> Option<Ways> {
        self.all_ways().ok()?.remove(&format!("{site}/{project}"))
    }

    /// The states of a project, and what was said of them if anything was.
    pub fn ways(&self, account: &str, project: &str) -> Result<(Vec<String>, Option<Ways>), String> {
        let scope = self.whole(account, project)?;
        let kept = self.all_ways()?.remove(&format!("{}/{}", scope.site, scope.project));
        Ok((self.states(&scope)?, kept))
    }

    /// Keep them, or with `None` move nothing in the project any more.
    pub fn save_ways(&self, account: &str, project: &str, ways: Option<Ways>) -> Result<(), String> {
        let scope = self.whole(account, project)?;
        if let Some(ways) = &ways {
            let states = self.states(&scope)?;
            for state in [&ways.started, &ways.review, &ways.done].into_iter().flatten() {
                if !states.contains(state) {
                    return Err(format!("There is no state {state} in {}.", scope.project));
                }
            }
        }
        let _one = lock(&self.changing);
        let mut all = self.all_ways()?;
        let place = format!("{}/{}", scope.site, scope.project);
        match ways {
            Some(ways) => all.insert(place, ways),
            None => all.remove(&place),
        };
        let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
        crate::store::Store::write_atomic(&self.path.with_file_name("jira-states.json"), &text).map_err(|e| e.to_string())
    }

    /// Put an issue into the state called `to`. An error is one that may pass.
    pub fn go_to(&self, account: &str, raw: &str, to: &str, stage: Stage) -> Result<Went, String> {
        let key = super::board::key(raw)?;
        let now = self.these(account, std::slice::from_ref(&key))?.remove(&key).ok_or_else(|| format!("{key} is not there any more."))?.state;
        let is = |name: &str| name.to_lowercase() == to.to_lowercase();
        if is(&now.name) || (now.done && stage != Stage::Done) {
            return Ok(Went::Was);
        }
        self.ask(account, |http| {
            let all = moves_of(http, &key)?;
            let Some(way) = all.iter().filter(|m| is(&m.to.name)).min_by_key(|m| m.needs.len()) else {
                return Ok(Went::Not(format!("Jira has no way there from {}", now.name)));
            };
            if !way.needs.is_empty() {
                let names: Vec<&str> = way.needs.iter().map(|f| f.name.as_str()).collect();
                return Ok(Went::Not(format!("Jira wants to be told {} with it", names.join(" and "))));
            }
            match http.post(&format!("/rest/api/3/issue/{key}/transitions"), &json!({ "transition": { "id": way.id } })) {
                Ok(_) => Ok(Went::To(way.to.name.clone())),
                Err(Refusal::Wrong(why)) => Ok(Went::Not(why)),
                Err(Refusal::Forbidden(_)) => Ok(Went::Not("this account may not move it".into())),
                Err(e) => Err(e),
            }
        })
    }
}
