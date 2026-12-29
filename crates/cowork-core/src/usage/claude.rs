//! Claude, as a usage provider: two windows, both as Claude Code itself reports them.
//!
//! Nothing here ever produces a zero it would have to apologise for. A window nobody
//! could say anything about is `Unknown`, never `Ok`.

use crate::usage::model::{
    state_from_fraction, AiUsage, Detection, LimitWindow, UsageCapabilities,
    UsageError, UsageSource, WindowSpec,
};
use crate::usage::provider::UsageProvider;
use crate::usage::{banner, reported};
use std::time::Duration;

pub struct ClaudeUsage;

impl UsageProvider for ClaudeUsage {
    fn id(&self) -> &'static str {
        "claude"
    }

    fn label(&self) -> &'static str {
        "Claude"
    }

    fn capabilities(&self) -> UsageCapabilities {
        UsageCapabilities {
            // Claude Code's own names for them, so the dialog reads the way
            // `/usage` reads. The weekly label is replaced per fetch when a
            // model-scoped week is the binding one.
            windows: vec![
                WindowSpec::new(banner::SESSION, "Current session"),
                WindowSpec::new(banner::WEEK, "Current week"),
            ],
            // The reported source asks the program that holds the credential
            // rather than reaching for the credential — the `gh.rs` move. So
            // nothing here needs one, and the screen does not offer to sign
            // anybody in.
            needs_credential: false,
            // A whole `claude` process answers this, in about four seconds. A
            // 5-hour window moves roughly 0.3% a minute, so five minutes of
            // staleness is invisible and a window left open all day costs 288
            // invocations of something that spends no quota.
            min_poll_secs: 300,
            // What a person can run to see the truth with their own eyes, in a
            // tile, when this provider has nothing to show. It is the same
            // command the reported source uses.
            probe_command: Some("claude -p \"/usage\"".to_string()),
        }
    }

    fn detect(&self) -> Detection {
        match crate::core::launch::which_claude() {
            Some(_) => Detection::Present { version: None },
            None => Detection::Absent,
        }
    }

    fn fetch(&self, now_ms: i64, deadline: Duration) -> Result<AiUsage, UsageError> {
        // Detection is cached by the registry for the run, so it can be stale by
        // the time this runs — an upgrade that moves the binary, an uninstall.
        // Saying "not found on this machine" is worth more than a row of
        // unexplained unknowns.
        if crate::core::launch::which_claude().is_none() {
            return Err(UsageError::NotDetected);
        }

        // Two subprocesses share one deadline, and the split is by cost: asking
        // who is signed in is a fast read, asking what is left starts a session.
        let auth_budget = deadline / 4;
        let auth = reported::ask_auth(auth_budget);

        // Not asked when we have just been told nobody is signed in: that is the
        // difference between a row that says "sign in" and four seconds
        // spent finding that out again.
        let signed_in = auth.as_ref().map(|a| a.logged_in).unwrap_or(true);
        let rep = if signed_in {
            reported::ask_usage(deadline - auth_budget)
        } else {
            None
        };

        let specs = self.capabilities().windows;
        let scoped = rep.as_ref().is_some_and(|r| r.model_scoped);
        let (session, week) = rep.map_or((None, None), |r| (r.session, r.week));
        let windows = vec![window(&specs[0], session, false), window(&specs[1], week, scoped)];

        let mut snap = AiUsage::from_windows(self.id(), self.label(), windows, now_ms);
        if let Some(a) = &auth {
            snap.account = a.account.clone();
            snap.plan = a.plan.clone();
            if !a.logged_in {
                // An error rather than a silent unknown, because this one has an
                // answer a person can act on in ten seconds.
                snap.error = Some("not signed in — run `claude auth login`".to_string());
            }
        }
        Ok(snap)
    }
}

/// One window as it was reported, or nothing known about it.
fn window(spec: &WindowSpec, rep: Option<reported::ReportedWindow>, model_scoped: bool) -> LimitWindow {
    let Some(r) = rep else { return LimitWindow::unknown(spec) };
    LimitWindow {
        id: spec.id.clone(),
        resets_at: reported::resolve(r.reset_text.as_deref()),
        // The provider's own words for this window, which for a model-scoped week is
        // the only place the model's name appears.
        label: r.label,
        used_fraction: Some(r.used_fraction),
        amount: None,
        state: state_from_fraction(r.used_fraction),
        source: UsageSource::Reported,
        note: model_scoped
            .then(|| "This is a model-scoped weekly limit, which is the one binding first.".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::model::LimitState;
    use crate::usage::reported::ReportedWindow;

    fn rep(label: &str, share: f32, reset: Option<&str>) -> Option<ReportedWindow> {
        Some(ReportedWindow { label: label.into(), used_fraction: share, reset_text: reset.map(Into::into) })
    }

    #[test]
    fn a_reported_share_is_the_quantity_and_is_near_but_never_exhausted() {
        let spec = WindowSpec::new(banner::SESSION, "Current session");
        let w = window(&spec, rep("Current session", 0.23, Some("4pm")), false);
        assert_eq!((w.source, w.used_fraction, w.state), (UsageSource::Reported, Some(0.23), LimitState::Ok));
        assert!(w.resets_at.is_some());
        assert_eq!(window(&spec, rep("Current session", 0.97, None), false).state, LimitState::Near);
    }

    #[test]
    fn a_model_scoped_weekly_window_says_so_and_keeps_its_own_label() {
        let w = window(&WindowSpec::new(banner::WEEK, "Current week"), rep("Current week (Opus)", 0.91, None), true);
        assert_eq!(w.label, "Current week (Opus)");
        assert!(w.note.unwrap().contains("model-scoped"));
    }

    /// What was not said is unknown, and the row is still there: never a zero.
    #[test]
    fn a_window_nobody_reported_is_unknown_and_keeps_its_row() {
        let w = window(&WindowSpec::new(banner::SESSION, "Current session"), None, false);
        assert_eq!((w.label.as_str(), w.state, w.source), ("Current session", LimitState::Unknown, UsageSource::Unknown));
        assert_eq!((w.used_fraction, w.amount), (None, None));
    }

    #[test]
    fn the_declared_windows_are_the_two_the_epic_names() {
        let caps = ClaudeUsage.capabilities();
        let ids: Vec<&str> = caps.windows.iter().map(|w| w.id.as_str()).collect();
        assert_eq!(ids, vec!["session", "week"]);
        assert!(!caps.needs_credential, "the credential belongs to claude, not to this app");
        assert!(caps.probe_command.is_some(), "an unknown row has to offer an answer");
    }
}
