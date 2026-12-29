//! Telling a person that a session wants them, and which machine does it (#292).
//!
//! While a client is attached it is the client's to do: it is where the person is,
//! and knows what they are looking at. The daemon does it only while there is none,
//! on the machine it runs on. What to tell of is one setting for both, kept here
//! because the window that keeps it on its screen is not always there to ask.

use crate::events::StatePayload;
use crate::model::SessionState;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    /// What needs a person, and what is finished.
    #[default]
    All,
    /// Only what cannot go on without one.
    Needed,
    None,
}

impl Level {
    pub(super) fn tells(self, state: SessionState) -> Option<&'static str> {
        match (self, state) {
            (Level::All | Level::Needed, SessionState::WaitingInput) => Some("Needs your answer"),
            (Level::All | Level::Needed, SessionState::Error) => Some("Stopped with an error"),
            (Level::All, SessionState::Done) => Some("Finished"),
            _ => None,
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Notices {
    pub level: Level,
}

fn path(dir: &Path) -> PathBuf {
    dir.join("notices.json")
}

/// What is set, or the default where nothing is or it cannot be read.
pub fn read(dir: &Path) -> Notices {
    std::fs::read_to_string(path(dir)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save(dir: &Path, level: Level) -> Result<Notices, String> {
    let notices = Notices { level };
    let body = serde_json::to_string_pretty(&notices).map_err(|e| e.to_string())?;
    crate::store::Store::write_atomic(&path(dir), &body).map_err(|e| e.to_string())?;
    Ok(notices)
}

/// How long a session has to want somebody, with nobody attached, before that is
/// told. A window that reloads or is opened again is away for less.
pub const PAUSE: Duration = Duration::from_secs(4);

/// What a person is told of a session.
pub struct About {
    pub title: String,
    /// Its project's name, or another machine's.
    pub place: Option<String>,
    /// What to say in place of what its state is.
    pub what: Option<String>,
}

type Find = dyn Fn(&str, SessionState) -> Option<About> + Send;

/// What the daemon is asked about a session before it speaks of it.
pub struct Ask {
    pub level: Box<dyn Fn() -> Level + Send>,
    /// Whether no client is attached.
    pub alone: Box<dyn Fn() -> bool + Send>,
    /// What it is, if it is one to tell of and is still in this state.
    pub find: Box<Find>,
}

/// Tell of what comes in through `heard`, until nothing more can.
pub fn tell(heard: Receiver<(Instant, StatePayload)>, pause: Duration, ask: Ask, say: impl Fn(&str, &str)) {
    for (at, StatePayload { session, state }) in heard {
        let Some(what) = (ask.level)().tells(state) else { continue };
        std::thread::sleep(pause.saturating_sub(at.elapsed()));
        if !(ask.alone)() {
            continue;
        }
        if let Some(About { title, place, what: own }) = (ask.find)(&session, state) {
            let what = own.unwrap_or_else(|| what.to_string());
            say(&title, &place.map_or_else(|| what.clone(), |p| format!("{what} · {p}")));
        }
    }
}

/// Show it on this machine's desktop. A server has none, and then nobody is told.
pub fn show(title: &str, body: &str) {
    let mut command = command(title, body);
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    if let Ok(mut child) = command.spawn() {
        let _ = child.wait();
    }
}

#[cfg(target_os = "macos")]
fn command(title: &str, body: &str) -> std::process::Command {
    let mut c = std::process::Command::new("osascript");
    // Given as arguments, so that nothing in a title is read as script.
    c.args(["-e", "on run argv", "-e", "display notification (item 2 of argv) with title (item 1 of argv)", "-e", "end run", "--", title, body]);
    c
}

#[cfg(not(target_os = "macos"))]
fn command(title: &str, body: &str) -> std::process::Command {
    let mut c = std::process::Command::new("notify-send");
    // The body is markup.
    let body = body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    c.args(["--app-name=Cowork", "--icon=cowork-deck", "--", title, &body]);
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{mpsc, Mutex};

    fn told(level: Level, alone: bool, states: &[SessionState], now: SessionState) -> Vec<String> {
        let (tx, rx) = mpsc::channel();
        for &state in states {
            tx.send((Instant::now(), StatePayload { session: "s".into(), state })).unwrap();
        }
        drop(tx);
        let said = Mutex::new(Vec::new());
        let ask = Ask {
            level: Box::new(move || level),
            alone: Box::new(move || alone),
            find: Box::new(move |_, state| (state == now).then(|| About { title: "Fix the cart".into(), place: Some("shop".into()), what: None })),
        };
        tell(rx, Duration::from_millis(1), ask, |title, body| said.lock().unwrap().push(format!("{title}: {body}")));
        said.into_inner().unwrap()
    }

    #[test]
    fn it_speaks_only_while_nobody_is_attached_and_of_what_still_holds() {
        use SessionState::*;
        assert_eq!(told(Level::All, true, &[Working, WaitingInput], WaitingInput), ["Fix the cart: Needs your answer · shop"]);
        assert_eq!(told(Level::All, false, &[WaitingInput], WaitingInput), [""; 0], "the client tells of it");
        assert_eq!(told(Level::All, true, &[WaitingInput], Working), [""; 0], "it was answered meanwhile");
        assert_eq!(told(Level::All, true, &[Done], Done), ["Fix the cart: Finished · shop"]);
        assert_eq!(told(Level::Needed, true, &[Done], Done), [""; 0]);
        assert_eq!(told(Level::Needed, true, &[Error], Error), ["Fix the cart: Stopped with an error · shop"]);
        assert_eq!(told(Level::None, true, &[WaitingInput], WaitingInput), [""; 0]);
    }

    #[test]
    fn what_is_set_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()).level, Level::All);
        save(dir.path(), Level::Needed).unwrap();
        assert_eq!(read(dir.path()).level, Level::Needed);
        std::fs::write(path(dir.path()), "{").unwrap();
        assert_eq!(read(dir.path()).level, Level::All);
    }

    #[test]
    fn a_title_is_never_more_than_text() {
        let c = command("--help", "<b>x</b> & \"y\"");
        let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        let at = args.iter().position(|a| a == "--").unwrap();
        assert_eq!(args[at + 1], "--help");
        #[cfg(not(target_os = "macos"))]
        assert_eq!(args[at + 2], "&lt;b&gt;x&lt;/b&gt; &amp; \"y\"");
    }
}
