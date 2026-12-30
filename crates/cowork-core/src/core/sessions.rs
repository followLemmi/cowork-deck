//! A session once it is running: who may write to it, where it works, how it ends.

use super::Core;
use crate::events::{EventSink, ExitPayload, OwnerPayload, StatePayload};

/// The tile's two-state summary of an outcome that now has more than two.
///
/// A signalled process is `Ended`, not `Error`: it did not fail, it was stopped —
/// by this app at shutdown, by the person, or by the system. Reading "error" on
/// a tile the app itself hung up is the exact confusion this payload exists to
/// end. A failed `wait()` is `Error`, because not knowing is not success.
fn state_of(exit: &crate::pty::Exit) -> crate::model::SessionState {
    if exit.ok() || exit.signalled() {
        crate::model::SessionState::Ended
    } else {
        crate::model::SessionState::Error
    }
}

/// Say that a session's process is gone: what its tile should read, then how it
/// went. In that order, which is the order the frontend has always had them in.
pub(super) fn report_exit(events: &dyn EventSink, session: &str, exit: &crate::pty::Exit) {
    events.session_state(StatePayload { session: session.to_string(), state: state_of(exit) });
    events.session_exit(ExitPayload::new(session.to_string(), exit));
}

/// Name the one io error the frontend has to recognise, and pass every other
/// through as it reads.
///
/// A session the manager no longer holds is `NotFound`, and that is a race
/// between a keystroke and a close rather than a fault. Anything else reached
/// the PTY and failed there, which is worth its own words.
fn session_io_error(e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound {
        crate::ownership::NO_SESSION.to_string()
    } else {
        e.to_string()
    }
}

impl Core {
    /// A new geometry for a session, from the window that owns it.
    ///
    /// The ownership check is what keeps a resize that was in flight across the IPC
    /// boundary when ownership changed from reaching the child: without it the
    /// process gets a SIGWINCH for a geometry no visible window has, and an Ink
    /// application repaints at the wrong width.
    pub fn resize_session(
        &self, holder: &str, session: &str, cols: u16, rows: u16,
    ) -> Result<(), String> {
        self.session_owners.check(session, holder).map_err(|r| r.as_str().to_string())?;
        self.pty.resize(session, cols, rows).map_err(session_io_error)
    }

    /// Make `holder` the one who may write to this session, and say so to everybody.
    ///
    /// Where the output goes is another matter: a window is the only place it goes,
    /// so it takes both at once (`claim_session`), while the daemon sends it to
    /// every client that asked.
    pub fn take_over(&self, holder: &str, session: String) {
        self.session_owners.claim(&session, holder);
        // Global rather than aimed at the source, because the source is whoever used
        // to own it and this is the message telling them so. A window compares the
        // owner against its own label; the one that matches has just asked for this
        // and ignores it.
        self.events.session_owner(OwnerPayload { session, owner: holder.to_string() });
    }

    pub(crate) fn runs_in_a_terminal(&self, session: &str) -> bool {
        self.pty.is_live(session)
    }

    /// End a session and forget everything that was kept under its id.
    pub fn close_session(&self, session: &str) {
        self.pty.kill(session);
        self.session_owners.release(session);
    }

    /// How many jobs a session is running right now.
    ///
    /// What the close confirmation asks. A shell has no hooks and therefore no state
    /// of its own to read — the tile chip says `idle` whether the shell is at a
    /// prompt or halfway through a release build — so the only honest answer comes
    /// from the process table.
    pub fn session_jobs(&self, session: &str) -> usize {
        self.pty.jobs(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tile settles on what it reads before it is told how the process went, and
    /// a session the app stopped is not one that failed.
    #[test]
    fn an_exit_is_reported_as_a_state_and_then_an_outcome() {
        use crate::events::recording::{Heard, Recorder};
        let r = Recorder::default();
        let exit = crate::pty::Exit { code: None, signal: Some("SIGHUP".into()), unknown: false };
        super::report_exit(&r, "s", &exit);
        assert_eq!(r.heard(), vec![
            Heard::SessionState(StatePayload {
                session: "s".into(), state: crate::model::SessionState::Ended,
            }),
            Heard::SessionExit(ExitPayload::new("s".into(), &exit)),
        ]);
    }

    /// The reason the exit payload had to grow: with one boolean, a session the
    /// app hung up at shutdown reported itself as an error, indistinguishable
    /// from a command that failed. It was stopped, not broken — and a tile that
    /// says "error" about the app's own teardown is a bug report waiting to be
    /// filed against nothing.
    #[test]
    fn a_stopped_session_is_ended_and_a_failed_one_is_an_error() {
        let signalled = crate::pty::Exit {
            code: None,
            signal: Some("Hangup".into()),
            unknown: false,
        };
        assert_eq!(state_of(&signalled), crate::model::SessionState::Ended);

        let failed = crate::pty::Exit { code: Some(1), signal: None, unknown: false };
        assert_eq!(state_of(&failed), crate::model::SessionState::Error);

        let clean = crate::pty::Exit { code: Some(0), signal: None, unknown: false };
        assert_eq!(state_of(&clean), crate::model::SessionState::Ended);

        // Not knowing is not success. It was `false` before, which happened to
        // be right for the wrong reason — the same `false` as `exit 1`.
        let unknown = crate::pty::Exit { code: None, signal: None, unknown: true };
        assert_eq!(state_of(&unknown), crate::model::SessionState::Error);
    }
}
