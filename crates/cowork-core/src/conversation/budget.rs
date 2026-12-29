//! What is left of the model's limits, as its agents are told it with every turn, and
//! what is done about it (ADR-0035): with little left nothing new is started, and with
//! nothing left what was cut off goes on by itself once they renew. What is used beyond
//! the limits costs money, and is never used.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

/// The share of the short window, and of any longer one, past which little is left: what
/// is at work already is to come to its end with the rest.
const LOW: f64 = 0.9;
const LOW_LONG: f64 = 0.95;
/// The windows that hold for every model. One of a single model says nothing of others.
const SHORT: &str = "five_hour";
const LONG: &str = "seven_day";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Window {
    used: f64,
    /// When it renews, in milliseconds.
    resets: i64,
    out: bool,
}

/// What a runtime's process said of them.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    windows: BTreeMap<String, Window>,
    /// This process gets nothing until then, or only for money.
    pub until: Option<i64>,
}

/// Why nothing new is started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hold {
    /// Nothing is left, and not just little.
    pub out: bool,
    pub until: i64,
}

/// Claude Code's `rate_limit_event`.
pub fn read(m: &Value) -> Option<Said> {
    let info = m.get("rate_limit_info").filter(|_| m["type"] == "rate_limit_event")?;
    let ms = |v: &Value| v.as_i64().map(|s| s * 1000);
    let mut windows: BTreeMap<String, Window> = info["unifiedWindows"].as_object().into_iter().flatten().filter_map(|(name, w)| {
        Some((name.clone(), Window { used: w["utilization"].as_f64().unwrap_or(0.0), resets: ms(&w["resetsAt"])?, out: w["status"] == "rejected" }))
    }).collect();
    let spent = info["status"] == "rejected" || info["isUsingOverage"] == true;
    let resets = ms(&info["resetsAt"]);
    if let (Some(name), Some(resets)) = (info["rateLimitType"].as_str(), resets) {
        // Older ones say only this of it.
        let w = windows.entry(name.to_string()).or_insert(Window { used: info["utilization"].as_f64().unwrap_or(0.0), resets, out: false });
        w.out |= spent;
    }
    Some(Said { windows, until: resets.filter(|_| spent) })
}

/// An hour of the day here, with the day if it is another one.
pub fn clock(ms: i64) -> String {
    use chrono::{Local, TimeZone};
    let Some(at) = Local.timestamp_millis_opt(ms).single() else { return "later".into() };
    at.format(if at.date_naive() == Local::now().date_naive() { "%H:%M" } else { "%-d %b, %H:%M" }).to_string()
}

pub struct Budget {
    path: PathBuf,
    windows: Mutex<BTreeMap<String, Window>>,
}

impl Budget {
    pub fn open(path: PathBuf) -> Budget {
        let read = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok());
        Budget { path, windows: Mutex::new(read.unwrap_or_default()) }
    }

    /// Take in what was said, and whether that changes what may be started.
    pub fn note(&self, said: &Said, now: i64) -> bool {
        let before = self.hold(now);
        let mut windows = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        let mut next = windows.clone();
        next.extend(said.windows.clone());
        if *windows != next {
            if let Ok(body) = serde_json::to_string(&next) {
                // Without it the next daemon hears of them with its first turn.
                let _ = crate::store::Store::write_atomic(&self.path, &body);
            }
            *windows = next;
        }
        drop(windows);
        self.hold(now) != before
    }

    /// Why nothing new is to start now, if that is so.
    pub fn hold(&self, now: i64) -> Option<Hold> {
        let windows = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        let held = |name: &str, low: f64| windows.get(name).filter(|w| w.resets > now && (w.out || w.used >= low)).map(|w| Hold { out: w.out, until: w.resets });
        // The one that lasts longer is what is waited for.
        [held(SHORT, LOW), held(LONG, LOW_LONG)].into_iter().flatten().max_by_key(|h| (h.out, h.until))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(status: &str, short: f64, long: f64) -> Said {
        read(&json!({ "type": "rate_limit_event", "rate_limit_info": {
            "status": status, "resetsAt": 100, "rateLimitType": "five_hour", "isUsingOverage": false,
            "unifiedWindows": { "five_hour": { "utilization": short, "resetsAt": 100, "status": status }, "seven_day": { "utilization": long, "resetsAt": 900, "status": "allowed" } },
        } })).unwrap()
    }

    #[test]
    fn little_left_starts_nothing_new_and_nothing_left_says_until_when() {
        let dir = tempfile::tempdir().unwrap();
        let budget = Budget::open(dir.path().join("budget.json"));
        assert!(!budget.note(&event("allowed", 0.5, 0.5), 0));
        assert_eq!(budget.hold(0), None);
        assert!(budget.note(&event("allowed_warning", 0.92, 0.5), 0));
        assert_eq!(budget.hold(0), Some(Hold { out: false, until: 100_000 }));
        assert_eq!(budget.hold(100_000), None, "it has renewed");
        let out = event("rejected", 1.0, 0.97);
        assert_eq!(out.until, Some(100_000));
        budget.note(&out, 0);
        assert_eq!(budget.hold(0), Some(Hold { out: true, until: 100_000 }));
        // Kept for the next daemon.
        assert_eq!(Budget::open(dir.path().join("budget.json")).hold(200_000), Some(Hold { out: false, until: 900_000 }));
    }

    #[test]
    fn what_would_cost_money_counts_as_nothing_left() {
        let said = read(&json!({ "type": "rate_limit_event", "rate_limit_info": { "status": "allowed", "resetsAt": 100, "rateLimitType": "seven_day_opus", "isUsingOverage": true } })).unwrap();
        assert_eq!(said.until, Some(100_000));
        let dir = tempfile::tempdir().unwrap();
        let budget = Budget::open(dir.path().join("budget.json"));
        budget.note(&said, 0);
        assert_eq!(budget.hold(0), None, "it is one model's, and the others go on");
        assert_eq!(read(&json!({ "type": "result" })), None);
    }
}
