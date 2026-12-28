//! A session once it is running: who may write to it, where it works, how it ends.

use super::Core;
use crate::events::{EventSink, ExitPayload, OwnerPayload, StatePayload};
use crate::model::{SessionEntry, TerminalLayout};
use std::collections::HashMap;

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

/// The same judgement for the run journal, which records one of two outcomes.
pub(super) fn run_status_of(exit: &crate::pty::Exit) -> crate::runs::RunStatus {
    if exit.ok() || exit.signalled() {
        crate::runs::RunStatus::Ended
    } else {
        crate::runs::RunStatus::Error
    }
}

/// Pass on a state the listener heard from a session's hooks.
///
/// `Ended` closes the session's journal record; `Done` deliberately does not.
/// The agent finishing a turn and parking at the prompt leaves a tile the person
/// can keep typing into, and the last thing it said is read at close time off
/// the same transcript either way — see `run_journal::close`.
pub fn report_state(events: &dyn EventSink, session: String, state: crate::model::SessionState) {
    if state == crate::model::SessionState::Ended {
        crate::run_journal::close(&session, crate::runs::RunStatus::Ended);
    }
    events.session_state(StatePayload { session, state });
}

/// A closing session's note, when the person has agreed to one.
///
/// `Option<CaptureOnClose>` on `close_session` rather than a flag, because the
/// three fields are meaningless apart: a consent with no workspace has nowhere
/// to file the note, and one with no CLI cannot say which reader understands the
/// log. Absent means "close it and write nothing", which is what every close
/// before #366 meant.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct CaptureOnClose {
    #[serde(rename = "workspaceId")]
    pub workspace_id: String,
    #[serde(rename = "cliKind", default)]
    pub cli_kind: Option<String>,
    /// What the tile was called, so a failed job can name something a person
    /// recognises rather than an id.
    #[serde(rename = "sessionName", default)]
    pub session_name: Option<String>,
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
    /// Input for a session, from the window that owns it.
    ///
    /// `holder` is a name the shell vouches for, never one the caller sent: a window
    /// gets it from the runtime. The refusals are named rather
    /// than described: `not-owner` tells a window it is stale and should dispose,
    /// `no-session` says the session is gone, which for a keystroke arriving just
    /// after a close is ordinary. Both used to be `Ok(())`, which is exactly why a
    /// stale window could never detect itself.
    pub fn write_session(&self, holder: &str, session: &str, data: &str) -> Result<(), String> {
        self.session_owners.check(session, holder).map_err(|r| r.as_str().to_string())?;
        self.pty.write(session, data.as_bytes()).map_err(session_io_error)
    }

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

    /// Take a running session over, output and all.
    ///
    /// The receiving half of a workspace moving between windows. The order is the
    /// whole design and it is not negotiable: **the receiving window becomes
    /// authoritative before the source gives anything up.** By the time this
    /// returns, the new window owns the session, its output arrives there, and every
    /// write from the old window is refused (#240) — so the source can dispose
    /// whenever it notices, and losing that race costs nothing.
    ///
    /// It spawns nothing. `start_session` with `resume: true` would run
    /// `claude --resume` against a PTY that is still alive, which is a second agent
    /// on one conversation — the defect this whole epic starts from.
    ///
    /// `sink` is a fresh output channel belonging to the calling window;
    /// `PtyManager::retarget` swaps it in under the same lock the reader takes, so a
    /// batch goes wholly to one window or wholly to the other. One already in flight
    /// lands in the source, which is why the caller reconciles what it buffered
    /// against the scrollback it was handed rather than assuming a clean cut.
    pub fn claim_session(
        &self, holder: &str, session: String, sink: impl Fn(Vec<u8>) + Send + Sync + 'static,
    ) -> Result<(), String> {
        // Refuse an id nothing is running under, rather than recording an owner for
        // a session that does not exist and leaving the caller to build a panel for
        // it.
        self.pty.retarget(&session, sink).map_err(session_io_error)?;
        // After the retarget: if that failed there is nothing to own.
        self.take_over(holder, session);
        Ok(())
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
    pub fn close_session(&self, session: &str, capture: Option<CaptureOnClose>) {
        // First of all, and it is a parameter of this command rather than a call the
        // frontend makes beforehand for exactly that reason. The note needs the
        // transcript path, `transcripts::forget` below takes it away, and an ordering
        // that lives inside one function cannot be got wrong by a caller — the same
        // reasoning as the `run_journal::close` line under it, one step earlier.
        if let Some(c) = capture {
            crate::memory::enqueue_on_close(session, &c.workspace_id, c.cli_kind, c.session_name);
        }
        // Before the kill, so the result is read off the transcript this session was
        // still reporting. `run_journal::close` takes the record out of its own map,
        // so the PTY's `on_exit` arriving a moment later finds nothing to close and
        // cannot overwrite `ended` with an exit code nobody asked for.
        crate::run_journal::close(session, crate::runs::RunStatus::Ended);
        self.pty.kill(session);
        self.session_owners.release(session);
        crate::transcripts::forget(session);
        // And which conversation it was in, for the same reason: the id belongs to a
        // tile that is gone, and the next session to be given this id is a different
        // conversation entirely.
        crate::resume_ids::forget(session);
        // And where it was working, which is the same reason once more — plus one of
        // its own: a directory left behind here is a directory `git_roots` goes on
        // letting through, and the reachable set should shrink when a session ends.
        crate::session_cwd::forget(session);
        // The trailing output buffer, for the same reason the transcript goes: a
        // tile that is gone should not contribute a half-drawn banner to whatever
        // reuses its id.
        crate::usage::observed::forget(session);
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

    /// Where each of these sessions is working now, for the displays that used to
    /// read the launch directory forever (#508).
    ///
    /// One command for the whole deck rather than one per tile, because the caller is
    /// the poll: a tick already asks one question about every session
    /// (`session_snapshots`) and one per unique directory (`git_status`), and this
    /// rides the same tick. Neither source costs a process — a hook's answer is a map
    /// lookup, and the OS read is a `readlink` — so the tick grows by a lookup per
    /// tile and not by a spawn.
    ///
    /// **The order of the two sources is the answer to "whose directory".** A hook's
    /// `cwd` is the session's own statement and wins whenever there is one; the
    /// leader's directory read from the OS answers for a session with no hooks to
    /// report anything. A session that has neither is simply absent from the map,
    /// which is how the frontend is told to keep using the launch path rather than
    /// being handed a guess. See `crate::session_cwd` for what each source can and
    /// cannot see.
    pub fn session_cwds(&self, sessions: Vec<String>) -> HashMap<String, String> {
        sessions
            .into_iter()
            .filter_map(|id| {
                let dir = crate::session_cwd::get(&id).or_else(|| self.pty.cwd(&id))?;
                Some((id, dir))
            })
            .collect()
    }

    /// Where the live sessions are working, as roots for `git_roots` and
    /// `revealable_roots`.
    ///
    /// **Both of `session_cwds`' sources, and it has to be both.** A hook's reported
    /// directory is only half the answer: Claude Code pins its working directory, so
    /// that half always names the directory the session was launched in — which every
    /// workspace root already contains. The half that can name a folder outside every
    /// workspace is the other one, the leader's directory read from the OS, because
    /// that is the source for the sessions that genuinely move: a `command` tile, and
    /// a `codex`, `copilot` or `opencode` session, none of which emit a Claude Code
    /// hook. Deriving these roots from the reported half alone would therefore admit
    /// exactly the paths that needed no admitting and refuse the ones #508 is about —
    /// the display would follow its session and then be unable to read where it had
    /// followed it to.
    ///
    /// Duplicates are not filtered: `Roots::contains` asks whether any root contains
    /// the path, so a repeated root costs one comparison and changes no answer.
    pub(crate) fn session_dirs(&self) -> Vec<String> {
        let mut dirs: Vec<String> =
            crate::session_cwd::all().into_iter().map(|(_, dir)| dir).collect();
        dirs.extend(self.pty.cwds());
        dirs
    }

    /// The tiles `holder` should restore, and nobody else's.
    pub fn layout(&self, holder: &str) -> Vec<SessionEntry> {
        self.store().layout_for(holder)
    }

    /// Write this window's tiles into `sessions.json` without disturbing another
    /// window's. See `Store::save_layout` for what the merge holds and why a
    /// failed read refuses rather than truncating.
    ///
    /// The conversation each session is in is taken from [`crate::resume_ids`] and
    /// not from the caller, wherever this app run has learned one. The frontend does
    /// send it — it reads it off the poll tick and keeps it on the tile — but the
    /// backend is the one that knows, and two saves in the same tick used to be able
    /// to lose it: `persistLayout` serialises the tiles it can see at the moment it
    /// is called, so a save fired for tile A carried tile B's fork as still absent,
    /// and if that save landed last the id was gone from the file with nothing left
    /// to notice — the in-memory copy already matched, so nothing would write it
    /// again (#199). Taking it from the map instead makes every save carry the
    /// freshest answer, whatever order they arrive in.
    ///
    /// What the caller sent still stands where the map has nothing: a restored tile
    /// carries its fork from the layout for the whole of its life until its first
    /// hook arrives, and that copy is the only one there is.
    pub fn save_layout(&self, holder: &str, mut sessions: Vec<SessionEntry>) -> Result<(), String> {
        for entry in sessions.iter_mut() {
            if let Some(current) = crate::resume_ids::get(&entry.session_id) {
                entry.resume_id = Some(current);
            }
        }
        let store = self.store();
        store.save_layout(holder, &sessions).map_err(|e| e.to_string())
    }

    pub fn terminals(&self) -> TerminalLayout {
        self.store().terminals()
    }

    pub fn save_terminals(&self, layout: &TerminalLayout) -> Result<(), String> {
        self.store().save_terminals(layout).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(run_status_of(&signalled), crate::runs::RunStatus::Ended);

        let failed = crate::pty::Exit { code: Some(1), signal: None, unknown: false };
        assert_eq!(state_of(&failed), crate::model::SessionState::Error);
        assert_eq!(run_status_of(&failed), crate::runs::RunStatus::Error);

        let clean = crate::pty::Exit { code: Some(0), signal: None, unknown: false };
        assert_eq!(state_of(&clean), crate::model::SessionState::Ended);

        // Not knowing is not success. It was `false` before, which happened to
        // be right for the wrong reason — the same `false` as `exit 1`.
        let unknown = crate::pty::Exit { code: None, signal: None, unknown: true };
        assert_eq!(state_of(&unknown), crate::model::SessionState::Error);
    }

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

    /// Poll until `ready`, for a fact that arrives from a pty's own thread.
    #[cfg(unix)]
    fn wait_for(what: &str, ready: impl Fn() -> bool) {
        for _ in 0..200 {
            if ready() { return }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        panic!("gave up waiting for {what}");
    }

    /// A sink that keeps what it is given, and a way to read it.
    #[cfg(unix)]
    fn screen() -> (impl Fn(Vec<u8>) + Send + Sync + 'static, impl Fn() -> String) {
        let bytes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let write = bytes.clone();
        (
            move |b: Vec<u8>| write.lock().unwrap().extend(b),
            move || String::from_utf8_lossy(&bytes.lock().unwrap()).into_owned(),
        )
    }

    /// What #276 is for: a session started, typed into, handed over and ended by
    /// callers that are not windows.
    #[cfg(unix)]
    #[test]
    fn a_session_is_driven_from_start_to_exit_with_no_window() {
        use crate::events::recording::Heard;
        let (core, heard, dir) = crate::core::tests::bare();
        let (first, first_screen) = screen();
        core.start_command_session(
            "laptop", "s".into(), dir.path().display().to_string(),
            "read a; echo got-$a; read b; echo then-$b".into(), 80, 24, first,
        ).unwrap();

        assert_eq!(core.write_session("phone", "s", "x\n"), Err("not-owner".into()));
        assert_eq!(core.write_session("laptop", "nope", "x\n"), Err("no-session".into()));
        core.write_session("laptop", "s", "one\n").unwrap();
        wait_for("the first answer", || first_screen().contains("got-one"));

        let (second, second_screen) = screen();
        core.claim_session("phone", "s".into(), second).unwrap();
        assert_eq!(core.write_session("laptop", "s", "x\n"), Err("not-owner".into()));
        core.write_session("phone", "s", "two\n").unwrap();
        wait_for("the second answer", || second_screen().contains("then-two"));
        assert!(!first_screen().contains("then-two"), "output still goes to who gave it up");

        wait_for("the exit", || heard.heard().iter().any(|h| matches!(h, Heard::SessionExit(_))));
        let exit = crate::pty::Exit { code: Some(0), signal: None, unknown: false };
        assert_eq!(heard.heard(), vec![
            Heard::SessionOwner(OwnerPayload { session: "s".into(), owner: "phone".into() }),
            Heard::SessionState(StatePayload {
                session: "s".into(), state: crate::model::SessionState::Ended,
            }),
            Heard::SessionExit(ExitPayload::new("s".into(), &exit)),
        ]);
    }

    /// Closing is final for the id: whoever held it is told it is gone, rather
    /// than that somebody else has it.
    #[cfg(unix)]
    #[test]
    fn a_closed_session_is_gone_for_the_one_who_held_it() {
        let (core, _, dir) = crate::core::tests::bare();
        core.start_command_session(
            "laptop", "s".into(), dir.path().display().to_string(), "sleep 60".into(), 80, 24, |_| {},
        ).unwrap();
        core.close_session("s", None);
        assert_eq!(core.write_session("laptop", "s", "x"), Err("no-session".into()));
    }
}
