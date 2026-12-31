//! The account's own accounting, asked for the way this app asks `gh` about
//! GitHub accounts: a bounded subprocess, no credential passing through here.
//!
//! `claude -p "/usage"` answers non-interactively and spends **nothing** —
//! measured `total_cost_usd: 0`, `input_tokens: 0`, `output_tokens: 0`, because
//! `/usage` never reaches a model. It is the same move as `gh auth status --json`
//! in `gh.rs`: the program that holds the credential is asked, rather than the
//! credential being borrowed. So ADR-0001's invariant is not narrowed here — the
//! app neither stores nor reads what another credential manager holds. See #306
//! for the surfaces that were investigated and declined, the OAuth token in
//! `~/.claude/.credentials.json` among them.
//!
//! The exposure is that the answer is **prose**. `Current session: 23% used ·
//! resets Aug 27, 4pm (Europe/Minsk)` is one rename away from unparseable, so
//! everything here fails to a `None` that the provider turns into a fall back to
//! `Observed` — never into an error banner, and never into a zero.

use crate::usage::banner;
use crate::usage::model::{Details, Fact, Span};
use std::time::Duration;

/// One window as `/usage` printed it.
#[derive(Debug, Clone, PartialEq)]
pub struct ReportedWindow {
    /// Claude Code's own words — "Current session", "Current week (all models)",
    /// "Current week (Fable)". Carried through to the screen so the dialog reads
    /// the same as `/usage` does, rather than this app renaming the provider's
    /// own vocabulary.
    pub label: String,
    pub used_fraction: f32,
    pub reset_text: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reported {
    pub session: Option<ReportedWindow>,
    /// "Current week (all models)".
    pub week: Option<ReportedWindow>,
    /// The weeks that hold for one model alone, each by the model's name. Each is a
    /// ceiling of its own, and which one stops the work depends on the model at work.
    pub scoped: Vec<(String, ReportedWindow)>,
    /// "What's contributing to your usage?" and all below it.
    pub details: Option<Details>,
    /// Whether the text said this account is on a subscription. `false` for an
    /// API key, Bedrock, Vertex or a logged-out install — none of which has these
    /// windows at all, which is why they land on `Unknown` rather than on an
    /// error.
    pub subscription: bool,
}

impl Reported {
    fn is_empty(&self) -> bool {
        self.session.is_none() && self.week.is_none() && self.scoped.is_empty()
    }
}

/// Who the account is. From `claude auth status --json`, which is documented by
/// its own `--help`, non-interactive, and answers the four cases #306 asked
/// about: a subscription, an API key, a third-party provider, and logged out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Auth {
    pub logged_in: bool,
    pub account: Option<String>,
    pub plan: Option<String>,
}

/// `Current session: 23% used · resets Aug 27, 4pm (Europe/Minsk)` and its
/// siblings, out of whatever `/usage` printed.
///
/// Deliberately not a regex and deliberately strict: a line has to have the
/// shape `<label>: <n>% used` to be read at all, and a percentage outside 0..=100
/// is a string this app has not understood rather than a window several times
/// spent.
pub fn parse_usage_text(text: &str) -> Reported {
    let mut out = Reported::default();
    let (limits, contributing) = match text.find("What's contributing") {
        Some(at) => text.split_at(at),
        None => (text, ""),
    };
    out.details = details_of(contributing);
    for raw in limits.lines() {
        let line = raw.trim();
        if line.to_lowercase().contains("using your subscription") {
            out.subscription = true;
        }
        let Some((label, rest)) = line.split_once(": ") else { continue };
        let label = label.trim();
        let Some(pct) = percent_used(rest) else { continue };
        let win = ReportedWindow {
            label: label.to_string(),
            used_fraction: pct / 100.0,
            reset_text: reset_of(rest),
        };
        let lower = label.to_lowercase();
        if lower.starts_with("current session") {
            out.session = Some(win);
        } else if lower.starts_with("current week") {
            match label.split_once('(').and_then(|(_, of)| of.strip_suffix(')')) {
                Some(model) if !model.eq_ignore_ascii_case("all models") => out.scoped.push((model.to_string(), win)),
                _ => out.week = Some(win),
            }
        }
    }
    out
}

/// What is under "What's contributing to your usage?": stretches of time at the margin,
/// each with indented lines, most of which begin with a share. It is for a person to read
/// and nothing depends on it, so a line of another shape is kept as words.
fn details_of(text: &str) -> Option<Details> {
    let mut out = Details::default();
    for line in text.lines().skip(1).filter(|l| !l.trim().is_empty()).take(60) {
        let words = line.trim();
        if !line.starts_with(char::is_whitespace) {
            if words.starts_with("Last ") {
                let (title, about) = halves(words);
                out.spans.push(Span { title, about, facts: vec![] });
            } else if out.spans.is_empty() {
                out.note = Some(words.to_string());
            }
            continue;
        }
        let Some(span) = out.spans.last_mut() else { continue };
        let share = words.split_once('%').and_then(|(n, rest)| Some((n.parse::<f32>().ok()?, rest.trim_start())));
        let (share, words) = match share {
            Some((n, rest)) if (0.0..=100.0).contains(&n) => (Some(n / 100.0), rest),
            _ => (None, words),
        };
        let (text, hint) = halves(words);
        span.facts.push(Fact { share, text, hint });
    }
    (!out.spans.is_empty()).then_some(out)
}

/// What is before the first dot between words, and what is after it.
fn halves(words: &str) -> (String, Option<String>) {
    match words.split_once(" · ") {
        Some((first, rest)) => (first.to_string(), Some(rest.to_string())),
        None => (words.to_string(), None),
    }
}

/// `23% used · resets …` → 23.0. Anything else → nothing.
fn percent_used(rest: &str) -> Option<f32> {
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    if digits.is_empty() {
        return None;
    }
    let after = rest[digits.len()..].trim_start();
    if !after.starts_with('%') {
        return None;
    }
    // "% used" and nothing else. A "% remaining" would mean the opposite, and
    // reading it as "used" is the one misparse that would be actively harmful.
    if !after[1..].trim_start().to_lowercase().starts_with("used") {
        return None;
    }
    let v: f32 = digits.parse().ok()?;
    (0.0..=100.0).contains(&v).then_some(v)
}

/// The prose after "resets", normalised the same way a PTY banner is so that one
/// parser (`banner::resolve_reset`) reads both.
fn reset_of(rest: &str) -> Option<String> {
    let lower = banner::normalise(rest);
    let i = lower.find("resets ")?;
    let s = lower[i + "resets ".len()..].trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// The JSON `claude auth status --json` prints. Tolerant: every field is
/// optional, because a version that renames one should cost the label on the row
/// and not the row.
pub fn parse_auth_status(json: &str) -> Auth {
    let v: serde_json::Value = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(_) => return Auth::default(),
    };
    let logged_in = v["loggedIn"].as_bool().unwrap_or(false);
    let account = v["email"]
        .as_str()
        .or_else(|| v["orgName"].as_str())
        .map(str::to_string);
    // The plan a person recognises, in the app's own words where Claude Code's
    // are a slug: a subscription says which, and everything else says what it is
    // instead of a subscription — which is the fact that explains an unknown row.
    let plan = match (v["authMethod"].as_str(), v["apiProvider"].as_str()) {
        (_, Some(p)) if p != "firstParty" => Some(p.to_string()),
        // "max_5x" says more than "max", where there is one.
        (Some("claude.ai"), _) => v["planTier"].as_str().or(v["subscriptionType"].as_str()).map(|p| p.replace('_', " ")),
        (Some(m), _) => Some(m.to_string()),
        _ => None,
    };
    Auth { logged_in, account, plan }
}

/// Pull the `result` string out of `--output-format json`.
///
/// The envelope is asked for rather than the bare text, and it earns that: the
/// bare form interleaves the person's own settings warnings with the answer on
/// one stream, and `result` is the answer with nothing else in it. A shape this
/// does not recognise yields `None`, which is a fall back to `Observed`.
pub fn result_text(stdout: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(stdout).ok()?;
    // An array of stream events, newest last; or a single object, which is what
    // an older `--output-format json` produced.
    let last = match &v {
        serde_json::Value::Array(items) => items
            .iter()
            .rev()
            .find(|o| o["type"] == "result")
            .cloned()?,
        other => other.clone(),
    };
    last["result"].as_str().map(str::to_string)
}

/// Ask `claude` what the account has left. `None` on anything unexpected.
///
/// `--settings '{"hooks":{}}'` is the important argument: without it this probe
/// fires the person's own `SessionStart` hooks every five minutes, which is a
/// side effect nobody asked a limits screen for. The pattern is already used in
/// this repository's own tests.
pub fn ask_usage(deadline: Duration) -> Option<Reported> {
    let r = crate::core::launch::which_claude()?;
    let mut cmd = r.command();
    cmd.args([
        "--settings",
        r#"{"hooks":{}}"#,
        "--output-format",
        "json",
        "-p",
        "/usage",
    ]);
    let out = crate::which::output_with_deadline(cmd, deadline)?;
    if !out.status.success() {
        return None;
    }
    let text = result_text(&String::from_utf8_lossy(&out.stdout))?;
    let parsed = parse_usage_text(&text);
    (!parsed.is_empty()).then_some(parsed)
}

/// Who is signed in. `None` when `claude` could not be asked at all — which is
/// different from "logged out", and the row says so differently.
pub fn ask_auth(deadline: Duration) -> Option<Auth> {
    let r = crate::core::launch::which_claude()?;
    let mut cmd = r.command();
    cmd.args(["auth", "status", "--json"]);
    let out = crate::which::output_with_deadline(cmd, deadline)?;
    // A logged-out install may exit non-zero and still print usable JSON, so the
    // status is not the gate — the parse is.
    let json = String::from_utf8_lossy(&out.stdout);
    let auth = parse_auth_status(&json);
    (auth.logged_in || !json.trim().is_empty()).then_some(auth)
}

/// Resolve a reported reset time. Local time, correctly by construction: the
/// process that printed the prose is a child of this one, so its "4pm" is this
/// machine's.
pub fn resolve(reset_text: Option<&str>) -> Option<i64> {
    banner::resolve_reset(chrono::Local::now(), reset_text?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real thing, captured from `claude` 2.1.247 on 2026-08-27.
    const REAL: &str = "You are currently using your subscription to power your Claude Code usage\n\
        \n\
        Current session: 23% used · resets Aug 27, 4pm (Europe/Minsk)\n\
        Current week (all models): 24% used · resets Sep 1, 8am (Europe/Minsk)\n\
        Current week (Fable): 0% used\n\
        \n\
        What's contributing to your limits usage?\n\
        Last 24h · 409 requests · 7 sessions\n\
          75% of your usage was while 4+ sessions ran in parallel\n";

    #[test]
    fn the_captured_output_parses_into_two_windows() {
        let r = parse_usage_text(REAL);
        assert!(r.subscription);
        let s = r.session.expect("a session window");
        assert_eq!(s.label, "Current session");
        assert!((s.used_fraction - 0.23).abs() < 1e-6);
        assert_eq!(s.reset_text.as_deref(), Some("aug 27, 4pm (europe/minsk)"));
        let w = r.week.expect("a weekly window");
        assert_eq!(w.label, "Current week (all models)");
        assert_eq!(r.scoped.len(), 1);
        assert_eq!((r.scoped[0].0.as_str(), r.scoped[0].1.used_fraction), ("Fable", 0.0));
    }

    /// As 2.1.358 prints it, with what was done in place of the person's own.
    #[test]
    fn what_the_limits_went_on_is_kept_in_the_words_it_came_in() {
        let r = parse_usage_text("Current session: 3% used · 17m of 5h · resets Dec 31, 11:20pm (Europe/Minsk)\n\
            Current week (all models): 17% used · day 4 of 7 · resets Jan 4, 2027, 8am (Europe/Minsk)\n\
            \n\
            What's contributing to your usage?\n\
            Approximate · sessions on this machine only · shares overlap\n\
            \n\
            Last 24h · 691 requests · 16 sessions\n\
            \u{20} 76%  Start fresh when you switch tasks · run /clear\n\
            \u{20} Top MCP servers: tracker 8%, notes 1%\n\
            \n\
            Last 7d · 3611 requests · 48 sessions\n\
            \u{20} 27%  Run fewer sessions at once · up to 9 at once\n");
        assert_eq!(r.session.unwrap().reset_text.as_deref(), Some("dec 31, 11:20pm (europe/minsk)"));
        assert_eq!(r.week.unwrap().reset_text.as_deref(), Some("jan 4, 2027, 8am (europe/minsk)"));
        let d = r.details.unwrap();
        assert_eq!(d.note.as_deref(), Some("Approximate · sessions on this machine only · shares overlap"));
        assert_eq!(d.spans.iter().map(|s| (s.title.as_str(), s.about.as_deref().unwrap(), s.facts.len())).collect::<Vec<_>>(),
            [("Last 24h", "691 requests · 16 sessions", 2), ("Last 7d", "3611 requests · 48 sessions", 1)]);
        assert_eq!(d.spans[0].facts, [
            Fact { share: Some(0.76), text: "Start fresh when you switch tasks".into(), hint: Some("run /clear".into()) },
            Fact { share: None, text: "Top MCP servers: tracker 8%, notes 1%".into(), hint: None },
        ]);
        assert_eq!(parse_usage_text("Current session: 3% used\n").details, None);
    }

    /// The prose under the windows is full of percentages, and none of them is a
    /// limit. "75% of your usage was while 4+ sessions ran in parallel" has to
    /// stay out of the answer.
    #[test]
    fn the_contributing_prose_is_not_mistaken_for_a_window() {
        let r = parse_usage_text(REAL);
        assert_eq!(r.session.unwrap().label, "Current session");
        // Exactly two windows came out of a text carrying six percentages.
        assert!(r.week.is_some());
    }

    /// Each week is a limit of its own, whichever is the fuller.
    #[test]
    fn a_week_of_one_model_stands_beside_the_week_of_all() {
        let t = "Current week (all models): 24% used · resets Sep 1, 8am\n\
                 Current week (Opus): 91% used · resets Sep 1, 8am\n";
        let r = parse_usage_text(t);
        assert_eq!(r.week.unwrap().label, "Current week (all models)");
        assert_eq!(r.scoped[0].0, "Opus");
        assert_eq!((r.scoped[0].1.label.as_str(), r.scoped[0].1.used_fraction), ("Current week (Opus)", 0.91));
    }

    #[test]
    fn a_window_with_no_reset_printed_is_a_window_with_no_reset() {
        let r = parse_usage_text("Current session: 0% used\n");
        assert_eq!(r.session.unwrap().reset_text, None);
    }

    /// The misparse that would be actively harmful: reading "remaining" as
    /// "used" would tell a person they are nearly out when they have barely
    /// started.
    #[test]
    fn a_remaining_percentage_is_refused_rather_than_read_as_used() {
        assert_eq!(parse_usage_text("Current session: 77% remaining\n").session, None);
    }

    /// The degradation #306 asked to have written before the caller: a renamed or
    /// restructured `/usage` must produce nothing, so the provider falls back to
    /// `Observed` with the block still on screen.
    #[test]
    fn an_unrecognisable_answer_yields_nothing_rather_than_a_zero() {
        for text in [
            "",
            "Total cost: $0.0000\nTotal duration (API): 0s\n",
            "Session usage: nearly none\n",
            "Current session — 23 percent\n",
            "Current session: 900% used\n",
        ] {
            let r = parse_usage_text(text);
            assert!(r.is_empty(), "{text:?} should have parsed to nothing");
        }
    }

    #[test]
    fn the_result_string_comes_out_of_the_stream_envelope() {
        let stdout = r#"[{"type":"system","subtype":"init"},
                         {"type":"assistant"},
                         {"type":"result","subtype":"success","result":"Current session: 5% used","total_cost_usd":0}]"#;
        assert_eq!(result_text(stdout).as_deref(), Some("Current session: 5% used"));
    }

    #[test]
    fn a_bare_result_object_is_read_too_and_a_shape_we_do_not_know_is_not() {
        assert_eq!(result_text(r#"{"type":"result","result":"x"}"#).as_deref(), Some("x"));
        assert_eq!(result_text("not json"), None);
        assert_eq!(result_text(r#"[{"type":"system"}]"#), None);
    }

    /// The four auth cases #306 asked about, each landing somewhere a row can
    /// print. The first is captured from this machine.
    #[test]
    fn a_subscription_names_its_plan() {
        let a = parse_auth_status(
            r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty",
                "email":"person@example.com","orgName":"Acme","subscriptionType":"team"}"#,
        );
        assert!(a.logged_in);
        assert_eq!(a.account.as_deref(), Some("person@example.com"));
        assert_eq!(a.plan.as_deref(), Some("team"));
        let tier = parse_auth_status(r#"{"loggedIn":true,"authMethod":"claude.ai","subscriptionType":"max","planTier":"max_5x"}"#);
        assert_eq!(tier.plan.as_deref(), Some("max 5x"));
    }

    #[test]
    fn an_api_key_a_third_party_provider_and_a_logged_out_install_are_all_readable() {
        let key = parse_auth_status(r#"{"loggedIn":true,"authMethod":"apiKey","apiProvider":"firstParty"}"#);
        assert_eq!(key.plan.as_deref(), Some("apiKey"));
        let bedrock = parse_auth_status(r#"{"loggedIn":true,"authMethod":"apiKey","apiProvider":"bedrock"}"#);
        assert_eq!(bedrock.plan.as_deref(), Some("bedrock"));
        let out = parse_auth_status(r#"{"loggedIn":false}"#);
        assert!(!out.logged_in);
        assert_eq!(out.plan, None);
        // And a shape nobody recognises costs the label, not the row.
        let junk = parse_auth_status("{}");
        assert!(!junk.logged_in);
    }
}
