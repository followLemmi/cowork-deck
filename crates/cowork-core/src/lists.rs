//! Issues a person gathered by hand: the plans they made, and Favourites (ADR-0031).
//!
//! A list says which issues and nothing of what they are like, which is always read
//! from the tracker. It is theirs alone: nothing of it is told to the tracker. Where the
//! sync is on (ADR-0032), it is on their other machines too.

use chrono::{NaiveDate, NaiveDateTime, Timelike};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// The one that is always there, and is filled by a star.
pub const FAVOURITES: &str = "favourites";
const NAME: usize = 120;
const NOTE: usize = 500;
/// As many issues as one list holds.
const HOLDS: usize = 500;
/// A person is reminded in the morning, not at midnight.
const MORNING: u32 = 9;

/// Which issue. By its site, because an account that is connected again is another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Which {
    pub site: String,
    pub key: String,
}

/// An issue as it was when the person last looked at it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    /// When it had last changed, as its tracker writes it.
    pub updated: String,
    pub parts: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    #[serde(flatten)]
    pub which: Which,
    /// What it was called when it was put here, for when it cannot be read.
    pub title: String,
    #[serde(default)]
    pub added_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remind: Option<NaiveDate>,
    /// The person was reminded.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reminded: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Seen>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct List {
    pub id: String,
    pub name: String,
    /// When it is to be done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<NaiveDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_ms: Option<i64>,
    /// In the person's own order.
    #[serde(default)]
    pub items: Vec<Item>,
}

pub struct Lists {
    path: PathBuf,
    /// One change at a time, from reading the file to writing it.
    changing: Mutex<()>,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// A key as its tracker writes it: `SHOP-12`, or `owner/name#12`.
fn named_issue(raw: &str) -> Result<String, String> {
    if raw.contains('/') { crate::hub::Which::read(raw).map(|w| w.key()) } else { crate::jira::board::key(raw) }
}

fn gone() -> String {
    "This plan is not there any more.".into()
}

impl Lists {
    pub fn open(dir: &Path) -> Lists {
        Lists { path: dir.join("plans.json"), changing: Mutex::default() }
    }

    /// All of them, Favourites first.
    pub fn read(&self) -> Result<Vec<List>, String> {
        let mut all: Vec<List> = match std::fs::read(&self.path) {
            // Not an empty list, or the next change would write over what is in it.
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("The plans on record cannot be read: {e}."))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(format!("The plans on record cannot be read: {e}.")),
        };
        if !all.iter().any(|l| l.id == FAVOURITES) {
            all.insert(0, List { id: FAVOURITES.into(), name: "Favourites".into(), by: None, finished_ms: None, items: Vec::new() });
        }
        Ok(all)
    }

    fn change(&self, f: impl FnOnce(&mut Vec<List>) -> Result<(), String>) -> Result<Vec<List>, String> {
        let _one = self.changing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all = self.read()?;
        let was = all.clone();
        f(&mut all)?;
        if all != was {
            let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
            crate::store::Store::write_atomic(&self.path, &text).map_err(|e| format!("The plan could not be put on record: {e}."))?;
        }
        Ok(all)
    }

    fn within(&self, id: &str, f: impl FnOnce(&mut List) -> Result<(), String>) -> Result<Vec<List>, String> {
        self.change(|all| f(all.iter_mut().find(|l| l.id == id).ok_or_else(gone)?))
    }

    /// Make a plan, the last of all.
    pub fn make(&self, name: &str) -> Result<Vec<List>, String> {
        let name = named(name)?;
        self.change(|all| {
            all.push(List { id: ulid::Ulid::generate().to_string(), name, by: None, finished_ms: None, items: Vec::new() });
            Ok(())
        })
    }

    pub fn save(&self, id: &str, name: &str, by: Option<NaiveDate>, finished: bool) -> Result<Vec<List>, String> {
        let name = named(name)?;
        self.within(id, |l| {
            if l.id == FAVOURITES {
                return Err("Favourites stays as it is.".into());
            }
            (l.name, l.by) = (name, by);
            l.finished_ms = finished.then(|| l.finished_ms.unwrap_or_else(now));
            Ok(())
        })
    }

    pub fn remove(&self, id: &str) -> Result<Vec<List>, String> {
        self.change(|all| {
            all.retain(|l| l.id != id || l.id == FAVOURITES);
            Ok(())
        })
    }

    /// Put issues in a list, before one that is in it or at its end. What is there
    /// already stays where it is.
    pub fn put(&self, id: &str, items: Vec<Item>, before: Option<&Which>) -> Result<Vec<List>, String> {
        self.within(id, |l| {
            let mut at = before.and_then(|b| l.items.iter().position(|i| i.which == *b)).unwrap_or(l.items.len());
            for mut item in items {
                if l.items.iter().any(|i| i.which == item.which) {
                    continue;
                }
                if l.items.len() >= HOLDS {
                    return Err(format!("A list holds {HOLDS} issues at most."));
                }
                item.which.key = named_issue(&item.which.key)?;
                if item.added_ms <= 0 {
                    item.added_ms = now();
                }
                l.items.insert(at, item);
                at += 1;
            }
            Ok(())
        })
    }

    pub fn take(&self, id: &str, which: &Which) -> Result<Vec<List>, String> {
        self.within(id, |l| {
            l.items.retain(|i| i.which != *which);
            Ok(())
        })
    }

    /// Put one before another, or last.
    pub fn place(&self, id: &str, which: &Which, before: Option<&Which>) -> Result<Vec<List>, String> {
        self.within(id, |l| {
            if before == Some(which) {
                return Ok(());
            }
            let Some(at) = l.items.iter().position(|i| i.which == *which) else { return Ok(()) };
            let item = l.items.remove(at);
            let to = before.and_then(|b| l.items.iter().position(|i| i.which == *b)).unwrap_or(l.items.len());
            l.items.insert(to, item);
            Ok(())
        })
    }

    pub fn note(&self, id: &str, which: &Which, note: &str, remind: Option<NaiveDate>) -> Result<Vec<List>, String> {
        let note = note.trim();
        if note.chars().count() > NOTE {
            return Err(format!("A note is {NOTE} characters at most."));
        }
        self.within(id, |l| {
            if let Some(i) = l.items.iter_mut().find(|i| i.which == *which) {
                i.reminded &= i.remind == remind;
                i.note = (!note.is_empty()).then(|| note.to_string());
                i.remind = remind;
            }
            Ok(())
        })
    }

    /// The person has looked at issues, in every list they are in.
    pub fn saw(&self, all: &[(Which, Seen)]) -> Result<Vec<List>, String> {
        self.change(|lists| {
            for item in lists.iter_mut().flat_map(|l| &mut l.items) {
                if let Some((_, seen)) = all.iter().find(|(w, _)| *w == item.which) {
                    item.seen = Some(seen.clone());
                }
            }
            Ok(())
        })
    }

    /// What the person asked to be reminded of by `at`, each once.
    pub fn due(&self, at: NaiveDateTime) -> Result<Vec<Item>, String> {
        let ripe = |i: &Item| !i.reminded && i.remind.is_some_and(|d| d < at.date() || (d == at.date() && at.hour() >= MORNING));
        // Asked every minute, so nothing is locked or written where there is nothing.
        if !self.read()?.iter().flat_map(|l| &l.items).any(ripe) {
            return Ok(Vec::new());
        }
        let mut due = Vec::new();
        self.change(|all| {
            for item in all.iter_mut().filter(|l| l.finished_ms.is_none()).flat_map(|l| &mut l.items).filter(|i| ripe(i)) {
                item.reminded = true;
                due.push(item.clone());
            }
            Ok(())
        })?;
        Ok(due)
    }
}

fn named(raw: &str) -> Result<String, String> {
    match raw.trim() {
        "" => Err("Give the plan a name.".into()),
        n if n.chars().count() > NAME => Err(format!("A name is {NAME} characters at most.")),
        n => Ok(n.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lists() -> (tempfile::TempDir, Lists) {
        let dir = tempfile::tempdir().unwrap();
        let all = Lists::open(dir.path());
        (dir, all)
    }

    fn which(key: &str) -> Which {
        Which { site: "acme.atlassian.net".into(), key: key.into() }
    }

    fn item(key: &str) -> Item {
        Item { which: which(key), title: key.into(), added_ms: 0, note: None, remind: None, reminded: false, seen: None }
    }

    fn keys(all: &[List], id: &str) -> String {
        all.iter().find(|l| l.id == id).unwrap().items.iter().map(|i| i.which.key.clone()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_list_keeps_the_order_it_is_given_and_each_issue_once() {
        let (dir, all) = lists();
        let plan = all.make("  My MVP ").unwrap().pop().unwrap();
        assert_eq!(plan.name, "My MVP");
        let id = plan.id.as_str();
        all.put(id, vec![item("SHOP-1"), item("shop-2"), item("SHOP-3")], None).unwrap();
        assert_eq!(keys(&all.put(id, vec![item("SHOP-1"), item("SHOP-4")], Some(&which("SHOP-2"))).unwrap(), id), "SHOP-1 SHOP-4 SHOP-2 SHOP-3");
        assert_eq!(keys(&all.place(id, &which("SHOP-3"), Some(&which("SHOP-1"))).unwrap(), id), "SHOP-3 SHOP-1 SHOP-4 SHOP-2");
        assert_eq!(keys(&all.place(id, &which("SHOP-3"), None).unwrap(), id), "SHOP-1 SHOP-4 SHOP-2 SHOP-3");
        assert_eq!(keys(&all.place(id, &which("SHOP-1"), Some(&which("SHOP-1"))).unwrap(), id), "SHOP-1 SHOP-4 SHOP-2 SHOP-3");
        assert_eq!(keys(&all.take(id, &which("SHOP-4")).unwrap(), id), "SHOP-1 SHOP-2 SHOP-3");
        assert!(all.put(id, vec![item("../x")], None).is_err());
        // What is on record is what was said.
        assert_eq!(keys(&Lists::open(dir.path()).read().unwrap(), id), "SHOP-1 SHOP-2 SHOP-3");
    }

    #[test]
    fn a_plan_is_finished_and_taken_up_again_and_favourites_stays() {
        let (_dir, all) = lists();
        let id = all.make("One").unwrap().pop().unwrap().id;
        let by = NaiveDate::from_ymd_opt(2027, 1, 9);
        let done = all.save(&id, "Two", by, true).unwrap().pop().unwrap();
        assert!(done.finished_ms.is_some() && done.by == by && done.name == "Two");
        assert_eq!(all.save(&id, "Two", None, false).unwrap().pop().unwrap().finished_ms, None);
        assert!(all.save(&id, " ", None, false).is_err() && all.save(FAVOURITES, "Mine", None, true).is_err());
        assert_eq!(all.remove(FAVOURITES).unwrap().len(), 2);
        assert_eq!(all.remove(&id).unwrap().len(), 1);
        assert!(all.put(&id, vec![item("SHOP-1")], None).is_err());
    }

    #[test]
    fn a_person_is_reminded_once_in_the_morning_of_the_day() {
        let (_dir, all) = lists();
        all.put(FAVOURITES, vec![item("SHOP-1"), item("SHOP-2")], None).unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
        all.note(FAVOURITES, &which("SHOP-1"), " ask Bo ", Some(day)).unwrap();
        let at = |day: NaiveDate, hour| all.due(day.and_hms_opt(hour, 0, 0).unwrap()).unwrap().into_iter().map(|i| i.which.key).collect::<Vec<_>>();
        assert!(at(day, 8).is_empty());
        assert_eq!(at(day, 9), ["SHOP-1"]);
        assert!(at(day, 10).is_empty());
        // The words can change without another reminder, the day cannot.
        all.note(FAVOURITES, &which("SHOP-1"), "ask Ann", Some(day)).unwrap();
        assert!(at(day, 10).is_empty());
        let next = day.succ_opt().unwrap();
        all.note(FAVOURITES, &which("SHOP-1"), "ask Ann", Some(next)).unwrap();
        // The machine was off that day.
        assert_eq!(at(next.succ_opt().unwrap(), 1), ["SHOP-1"]);
    }

    #[test]
    fn what_was_looked_at_is_so_in_every_list_and_a_broken_file_is_not_written_over() {
        let (dir, all) = lists();
        let id = all.make("One").unwrap().pop().unwrap().id;
        all.put(&id, vec![item("SHOP-1")], None).unwrap();
        all.put(FAVOURITES, vec![item("SHOP-1")], None).unwrap();
        let seen = Seen { updated: "x".into(), parts: 2 };
        assert!(all.saw(&[(which("SHOP-1"), seen.clone())]).unwrap().iter().all(|l| l.items[0].seen.as_ref() == Some(&seen)));
        std::fs::write(dir.path().join("plans.json"), "[{").unwrap();
        assert!(all.make("Two").is_err());
        assert_eq!(std::fs::read_to_string(dir.path().join("plans.json")).unwrap(), "[{");
    }
}
