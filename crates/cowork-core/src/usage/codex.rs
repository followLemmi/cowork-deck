//! What a Codex login has left, asked of Codex itself.
//!
//! `codex app-server` answers two questions without a session and without spending
//! anything: who is signed in, and how full the account's windows are. So the
//! reading is the account's own accounting, and the login stays with Codex, which
//! is the rule ADR-0009 sets for Claude too.
//!
//! Paid credits come in the same answer. They are a different thing from a window
//! that refills, so they are in `AiUsage::credit`, and never part of a share.

use crate::usage::model::{
    state_from_fraction, AiUsage, Detection, LimitState, LimitWindow, UsageCapabilities, UsageError, UsageSource, WindowSpec,
};
use crate::usage::provider::UsageProvider;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// In the protocol's own words for the two. How long each is depends on the plan, so
/// what it is called on screen comes with the answer.
const PRIMARY: &str = "primary";
const SECONDARY: &str = "secondary";

pub struct CodexUsage;

impl UsageProvider for CodexUsage {
    fn id(&self) -> &'static str {
        "codex"
    }

    fn label(&self) -> &'static str {
        "Codex"
    }

    fn capabilities(&self) -> UsageCapabilities {
        UsageCapabilities {
            windows: vec![WindowSpec::new(PRIMARY, "Current session"), WindowSpec::new(SECONDARY, "Current week")],
            needs_credential: false,
            // A process and a request to the account for every answer, as with Claude.
            min_poll_secs: 300,
            // `/status` inside it draws the same figures.
            probe_command: Some("codex".to_string()),
        }
    }

    fn detect(&self) -> Detection {
        match crate::core::launch::which_codex() {
            Some(_) => Detection::Present { version: None },
            None => Detection::Absent,
        }
    }

    fn fetch(&self, now_ms: i64, deadline: Duration) -> Result<AiUsage, UsageError> {
        let found = crate::core::launch::which_codex().ok_or(UsageError::NotDetected)?;
        let mut cmd = found.command();
        cmd.arg("app-server");
        // A little less than the registry waits, so that the process is put away by us.
        let said = ask(cmd, deadline.mul_f32(0.9))?;
        Ok(read(&said, now_ms))
    }
}

/// What it answered to the two questions, each with its result or its complaint.
#[derive(Debug, Default)]
struct Said {
    account: Option<Result<Value, String>>,
    limits: Option<Result<Value, String>>,
}

/// Put both questions to a process of its own, and end it.
fn ask(mut cmd: std::process::Command, deadline: Duration) -> Result<Said, UsageError> {
    let until = Instant::now() + deadline;
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| UsageError::Failed(format!("could not be started: {e}")))?;
    let said = talk(&mut child, until);
    end(child);
    said
}

fn talk(child: &mut Child, until: Instant) -> Result<Said, UsageError> {
    let gone = || UsageError::Failed("ended without an answer".to_string());
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else { return Err(gone()) };
    let (tx, rx) = mpsc::channel();
    // It ends with the process, whose output it reads.
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                return;
            }
        }
    });
    let mut say = |m: Value| writeln!(stdin, "{m}").and_then(|()| stdin.flush()).map_err(|_| gone());
    say(json!({ "id": 1, "method": "initialize", "params": {
        "clientInfo": { "name": "cowork-deck", "title": "cowork-deck", "version": env!("CARGO_PKG_VERSION") },
    } }))?;
    let mut said = Said::default();
    while said.account.is_none() || said.limits.is_none() {
        let line = match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(line) => line,
            Err(mpsc::RecvTimeoutError::Timeout) => return Err(UsageError::Timeout),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(gone()),
        };
        let Ok(m) = serde_json::from_str::<Value>(&line) else { continue };
        // A request of its own may have the number of one of ours.
        if m.get("method").is_some() {
            continue;
        }
        let answer = match m.get("error") {
            Some(e) => Err(e["message"].as_str().unwrap_or("no reason given").to_string()),
            None => Ok(m["result"].clone()),
        };
        // They need not come in the order they were asked in.
        match m["id"].as_i64() {
            Some(1) => {
                answer.map_err(UsageError::Failed)?;
                say(json!({ "method": "initialized" }))?;
                say(json!({ "id": 2, "method": "account/read", "params": {} }))?;
                say(json!({ "id": 3, "method": "account/rateLimits/read" }))?;
            }
            Some(2) => said.account = Some(answer),
            Some(3) => said.limits = Some(answer),
            _ => {}
        }
    }
    Ok(said)
}

/// Its input is closed by now, which is how it is asked to end. An npm-installed one
/// is a script with the real one below it, which a kill would leave running, so it
/// gets a moment to go by itself.
fn end(mut child: Child) {
    let until = Instant::now() + Duration::from_secs(1);
    while Instant::now() < until {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn read(said: &Said, now_ms: i64) -> AiUsage {
    let nothing = |why: Option<&str>| {
        let mut snap = AiUsage::unknown(CodexUsage.id(), CodexUsage.label(), &CodexUsage.capabilities(), now_ms);
        for w in &mut snap.windows {
            w.note = why.map(str::to_string);
        }
        snap
    };
    let failed = |why: &str| {
        let mut snap = nothing(None);
        snap.error = Some(format!("did not say what is left: {}", why.chars().take(200).collect::<String>()));
        snap
    };
    let who = match &said.account {
        Some(Ok(who)) => who,
        Some(Err(why)) => return failed(why),
        None => return nothing(None),
    };
    let account = &who["account"];
    match account["type"].as_str() {
        Some("chatgpt") => {}
        None if who["requiresOpenaiAuth"] == false => {
            return nothing(Some("Codex is set up with an endpoint of its own here, and reports no limits for it."));
        }
        None => {
            let mut snap = nothing(None);
            snap.error = Some("not signed in — run `codex login`".to_string());
            return snap;
        }
        Some(kind) => {
            let mut snap = nothing(Some("Codex reports no limits for a login that is paid by use."));
            snap.plan = Some(if kind == "apiKey" { "API key" } else { kind }.to_string());
            return snap;
        }
    }
    let mut snap = match &said.limits {
        Some(Ok(limits)) => {
            let limits = &limits["rateLimits"];
            let refused = limits["rateLimitReachedType"].is_string();
            let windows: Vec<_> =
                [PRIMARY, SECONDARY].into_iter().filter_map(|id| window(id, &limits[id], refused)).collect();
            if windows.is_empty() {
                nothing(Some("Codex reports no limits for this account."))
            } else {
                AiUsage::from_windows(CodexUsage.id(), CodexUsage.label(), windows, now_ms)
            }
        }
        Some(Err(why)) => failed(why),
        None => nothing(None),
    };
    snap.account = account["email"].as_str().map(str::to_string);
    snap.plan = account["planType"].as_str().filter(|p| *p != "unknown").map(|p| p.replace('_', " "));
    if let Some(Ok(limits)) = &said.limits {
        snap.credit = credit(&limits["rateLimits"]);
    }
    snap
}

fn window(id: &str, w: &Value, refused: bool) -> Option<LimitWindow> {
    let used = w["usedPercent"].as_f64()?;
    let fraction = (used / 100.0).clamp(0.0, 1.0) as f32;
    Some(LimitWindow {
        id: id.to_string(),
        label: called(id, w["windowDurationMins"].as_i64()),
        used_fraction: Some(fraction),
        amount: None,
        resets_at: w["resetsAt"].as_i64().map(|s| s * 1000),
        // Being full is not being refused. It says which of the two it is.
        state: if refused && used >= 100.0 { LimitState::Exhausted } else { state_from_fraction(fraction) },
        source: UsageSource::Reported,
        note: None,
    })
}

/// How long it is, since that is what tells one from another: a plan may have five
/// hours and a week, or a month alone.
fn called(id: &str, minutes: Option<i64>) -> String {
    match minutes {
        Some(10_080) => "Weekly limit".to_string(),
        Some(m) if m > 0 && m % 1440 == 0 => format!("{}-day limit", m / 1440),
        Some(m) if m > 0 && m % 60 == 0 => format!("{}-hour limit", m / 60),
        Some(m) if m > 0 => format!("{m}-minute limit"),
        _ if id == PRIMARY => "Limit".to_string(),
        _ => "Longer limit".to_string(),
    }
}

/// What is paid for beyond the plan, in words: what is left of the credits, and what
/// the person's own cap has let through.
fn credit(limits: &Value) -> Option<String> {
    let credits = &limits["credits"];
    let left = if credits["unlimited"] == true {
        Some("unlimited credits".to_string())
    } else {
        credits["balance"].as_str().filter(|_| credits["hasCredits"] == true).map(|b| format!("{b} credits left"))
    };
    let cap = &limits["individualLimit"];
    let spent = cap["used"].as_str().zip(cap["limit"].as_str()).map(|(used, limit)| {
        let of = |n: &str| if cap["unit"] == "usd" { format!("${n}") } else { n.to_string() };
        let unit = if cap["unit"] == "usd" { "" } else { " credits" };
        if limit == "unlimited" { format!("{}{unit} spent", of(used)) } else { format!("{} of {}{unit} spent", of(used), of(limit)) }
    });
    let all: Vec<String> = [left, spent].into_iter().flatten().collect();
    (!all.is_empty()).then(|| all.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed_in(limits: Value) -> AiUsage {
        read(
            &Said {
                account: Some(Ok(json!({
                    "account": { "type": "chatgpt", "email": "person@example.com", "planType": "plus" }, "requiresOpenaiAuth": true,
                }))),
                limits: Some(Ok(json!({ "rateLimits": limits }))),
            },
            1_000,
        )
    }

    #[test]
    fn both_windows_are_the_accounts_own_figures() {
        let u = signed_in(json!({
            "primary": { "usedPercent": 23, "windowDurationMins": 300, "resetsAt": 1_800_000_000 },
            "secondary": { "usedPercent": 91, "windowDurationMins": 10080, "resetsAt": null },
        }));
        assert_eq!((u.plan.as_deref(), u.source, u.credit.as_deref()), (Some("plus"), UsageSource::Reported, None));
        let [five, week] = &u.windows[..] else { panic!("two windows") };
        assert_eq!((five.label.as_str(), five.used_fraction, five.resets_at), ("5-hour limit", Some(0.23), Some(1_800_000_000_000)));
        assert_eq!((week.label.as_str(), week.state, week.resets_at), ("Weekly limit", LimitState::Near, None));
    }

    #[test]
    fn only_a_refusal_makes_a_full_window_spent() {
        let full = |reached: Value| {
            let u = signed_in(json!({
                "primary": { "usedPercent": 100, "windowDurationMins": 300 }, "secondary": { "usedPercent": 40 },
                "rateLimitReachedType": reached,
            }));
            (u.windows[0].state, u.windows[1].state)
        };
        assert_eq!(full(Value::Null), (LimitState::Near, LimitState::Ok));
        assert_eq!(full(json!("rate_limit_reached")), (LimitState::Exhausted, LimitState::Ok));
    }

    /// The second half of what #560 asks: a paid balance changes no share.
    #[test]
    fn paid_credit_is_said_apart_from_the_limits() {
        let with = |more: Value| {
            let mut limits = json!({ "primary": { "usedPercent": 50, "windowDurationMins": 43200 } });
            limits.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            let u = signed_in(limits);
            assert_eq!((u.windows.len(), u.windows[0].label.as_str(), u.windows[0].used_fraction), (1, "30-day limit", Some(0.5)));
            u.credit
        };
        assert_eq!(with(json!({ "credits": { "hasCredits": false, "unlimited": false, "balance": "0" } })), None);
        assert_eq!(with(json!({ "credits": { "hasCredits": true, "unlimited": false, "balance": "12.5" } })).unwrap(), "12.5 credits left");
        assert_eq!(
            with(json!({ "credits": { "hasCredits": true, "unlimited": true }, "individualLimit": { "used": "3", "limit": "20", "unit": "usd" } })).unwrap(),
            "unlimited credits, $3 of $20 spent",
        );
    }

    /// Recorded from Codex 0.179.0 without a login, and what a login by key is.
    #[test]
    fn a_login_with_no_limits_says_why_and_never_a_zero() {
        let by = |who: Value| {
            read(&Said { account: Some(Ok(who)), limits: Some(Err("codex account authentication required to read rate limits".into())) }, 1)
        };
        let out = by(json!({ "account": null, "requiresOpenaiAuth": true }));
        assert_eq!(out.error.as_deref(), Some("not signed in — run `codex login`"));
        let key = by(json!({ "account": { "type": "apiKey" }, "requiresOpenaiAuth": true }));
        assert_eq!((key.plan.as_deref(), key.error), (Some("API key"), None));
        assert!(key.windows[0].note.as_ref().unwrap().contains("reports no limits"));
        let own = by(json!({ "account": null, "requiresOpenaiAuth": false }));
        assert!(own.windows[0].note.as_ref().unwrap().contains("endpoint of its own"));
        let chatgpt = by(json!({ "account": { "type": "chatgpt", "email": "a@b.c", "planType": "pro" } }));
        assert!(chatgpt.error.unwrap().contains("did not say what is left"));
        for u in [out.windows, key.windows, own.windows, chatgpt.windows] {
            assert!(u.iter().all(|w| w.used_fraction.is_none() && w.source == UsageSource::Unknown));
        }
    }

    #[cfg(unix)]
    fn stand_in(script: &str) -> std::process::Command {
        let mut cmd = std::process::Command::new("sh");
        cmd.args(["-c", script]);
        cmd
    }

    /// Answers out of order, with a request of its own under one of our numbers.
    #[cfg(unix)]
    #[test]
    fn the_two_questions_are_asked_once_it_is_ready() {
        let said = ask(
            stand_in(
                r#"read a; echo '{"id":1,"result":{}}'; read b; read c; read d
                case "$b$c$d" in *initialized*account/read*rateLimits/read*) ;; *) exit 1;; esac
                echo '{"id":2,"method":"something/ask","params":{}}'; echo 'not json'
                echo '{"id":3,"error":{"code":-32600,"message":"no"}}'; echo '{"id":2,"result":{"account":null}}'; cat"#,
            ),
            Duration::from_secs(20),
        )
        .unwrap();
        assert_eq!(said.limits, Some(Err("no".to_string())));
        assert_eq!(said.account, Some(Ok(json!({ "account": null }))));
    }

    #[cfg(unix)]
    #[test]
    fn one_that_is_silent_or_gone_does_not_hold_anybody_up() {
        let before = Instant::now();
        assert_eq!(ask(stand_in("exec sleep 60"), Duration::from_millis(200)).unwrap_err(), UsageError::Timeout);
        assert!(matches!(ask(stand_in("exit 3"), Duration::from_secs(20)).unwrap_err(), UsageError::Failed(_)));
        assert!(before.elapsed() < Duration::from_secs(15));
    }
}
