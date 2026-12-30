//! Dictating a message: what is said to the microphone of this machine, as text (ADR-0037).
//!
//! A recorder of the system is started, and what it records goes straight to `cowork_memory
//! hear`, which has the model. Both are there only while somebody speaks. Nothing is written
//! to a disk and nothing leaves the machine.
//!
//! Only the window at the machine may ask for that: a microphone that a paired device could
//! turn on would be a bug in the other sense of the word. A phone has a microphone of its
//! own and sends what it hears: see [`brought`].

pub mod brought;
pub mod words;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A recording that nobody has looked at for so long has lost its window, and is ended and
/// thrown away.
const UNSEEN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });
/// How long a word goes on after the button is pressed.
const LAST_WORD: Duration = Duration::from_millis(250);
/// How long what was said may take to be written down: ten minutes of it take one and a half.
const DEADLINE: Duration = Duration::from_secs(300);
/// Quieter than any room, which is what a microphone that is switched off gives.
const SILENCE: f32 = 0.0005;

/// The model, as `cowork_memory hear --status` has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    /// `absent`, `partial` or `present`.
    state: String,
    have: u64,
    total: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Fetched {
    got: u64,
    total: u64,
}

/// What the window shows of it.
#[derive(Debug, Serialize)]
pub struct Shown {
    /// Why there is no dictating here at all.
    unable: Option<String>,
    model: Option<Model>,
    fetching: Option<Fetched>,
    /// Why the model did not come.
    problem: Option<String>,
    recording: Option<Now>,
}

#[derive(Debug, Serialize)]
pub struct Now {
    seconds: u64,
    /// How loud it is, from 0 to 1.
    level: f32,
    /// The recorder is gone, and there is only what it recorded until then.
    ended: bool,
}

struct Recording {
    recorder: Child,
    ear: Child,
    level: Arc<AtomicU32>,
    /// Gives the loudest there was.
    pump: Option<JoinHandle<f32>>,
    began: Instant,
    looked: Instant,
}

impl Drop for Recording {
    fn drop(&mut self) {
        for child in [&mut self.recorder, &mut self.ear] {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[derive(Default)]
struct State {
    recording: Option<Recording>,
    fetching: Option<Fetched>,
    problem: Option<String>,
    /// By the name each was begun under.
    brought: HashMap<String, brought::Brought>,
    /// Known once it is whole, since it does not go away by itself.
    whole: Option<Model>,
}

pub struct Hearing {
    /// Where the model is.
    dir: PathBuf,
    helper: PathBuf,
    /// The recorder and what it is told, or why there is none.
    recorder: Result<(PathBuf, Vec<String>), String>,
    state: Mutex<State>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The first of the recorders a Linux desktop may have. Each writes bare samples to its
/// output until it is ended.
fn recorder() -> Result<(PathBuf, Vec<String>), String> {
    if !cfg!(target_os = "linux") {
        return Err("Dictating works only on Linux so far.".into());
    }
    const KNOWN: &[(&str, &[&str])] = &[
        ("pw-record", &["--raw", "--rate=16000", "--channels=1", "--format=s16", "--media-category=Capture", "--media-role=Communication", "-"]),
        ("parec", &["--raw", "--rate=16000", "--channels=1", "--format=s16le"]),
        ("arecord", &["-q", "-t", "raw", "-f", "S16_LE", "-r", "16000", "-c", "1"]),
    ];
    let path = std::env::var_os("PATH").unwrap_or_default();
    KNOWN
        .iter()
        .find_map(|(name, args)| {
            let program = std::env::split_paths(&path).map(|dir| dir.join(name)).find(|p| p.is_file())?;
            Some((program, args.iter().map(|a| a.to_string()).collect()))
        })
        .ok_or_else(|| "Dictating needs a recorder: pw-record, parec or arecord, and none of them is installed.".into())
}

impl Hearing {
    /// With what is kept of the deck in `dir`.
    pub fn new(dir: &std::path::Path) -> Arc<Hearing> {
        Self::with(dir.join("hearing"), crate::helpers::path("cowork_memory"), recorder())
    }

    fn with(dir: PathBuf, helper: PathBuf, recorder: Result<(PathBuf, Vec<String>), String>) -> Arc<Hearing> {
        Arc::new(Hearing { dir, helper, recorder, state: Mutex::default() })
    }

    fn helper(&self, more: &[&str]) -> Command {
        let mut cmd = Command::new(&self.helper);
        cmd.arg("--root").arg(&self.dir).arg("hear").args(more).stdin(Stdio::null()).stdout(Stdio::piped());
        cmd
    }

    fn unable(&self) -> Option<String> {
        self.recorder.as_ref().err().cloned().or_else(|| self.deaf())
    }

    /// Why nothing can be recognised here, wherever it was recorded.
    fn deaf(&self) -> Option<String> {
        // One that was not built is an empty file.
        let staged = std::fs::metadata(&self.helper).is_ok_and(|m| m.len() > 0);
        (!staged).then(|| "This build of the deck has no part that hears.".into())
    }

    fn ready(&self) -> Result<(), String> {
        match self.model() {
            Some(m) if m.state == "present" => Ok(()),
            _ => Err("The speech model is not here yet.".into()),
        }
    }

    fn ear(&self) -> Result<Child, String> {
        self.helper(&[]).stdin(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("What hears could not be started: {e}"))
    }

    fn model(&self) -> Option<Model> {
        if let Some(whole) = &lock(&self.state).whole {
            return Some(whole.clone());
        }
        let out = self.helper(&["--status"]).output().ok()?;
        let model: Model = serde_json::from_slice(&out.stdout).ok()?;
        if model.state == "present" {
            lock(&self.state).whole = Some(model.clone());
        }
        Some(model)
    }

    /// How things are. Asked for as long as something goes on, and a recording ends when it
    /// is not.
    pub fn look(&self) -> Shown {
        self.shown(self.unable())
    }

    fn shown(&self, unable: Option<String>) -> Shown {
        let model = if unable.is_none() { self.model() } else { None };
        // One of an earlier version does not know the question.
        let unable = unable.or_else(|| model.is_none().then(|| "The part of the deck that hears gave no answer. It may be older than the rest.".into()));
        let mut st = lock(&self.state);
        let recording = st.recording.as_mut().map(|r| {
            r.looked = Instant::now();
            Now {
                seconds: r.began.elapsed().as_secs(),
                level: f32::from_bits(r.level.load(Ordering::Relaxed)),
                ended: r.pump.as_ref().is_none_or(JoinHandle::is_finished),
            }
        });
        Shown { unable, model, fetching: st.fetching, problem: st.problem.clone(), recording }
    }

    /// Download the model, if it is not coming already.
    pub fn fetch(self: &Arc<Self>) -> Result<(), String> {
        if let Some(why) = self.deaf() {
            return Err(why);
        }
        {
            let mut st = lock(&self.state);
            if st.fetching.is_some() {
                return Ok(());
            }
            st.fetching = Some(Fetched { got: 0, total: 0 });
            st.problem = None;
        }
        let all = self.clone();
        std::thread::spawn(move || {
            let got = all.download();
            let mut st = lock(&all.state);
            st.fetching = None;
            st.problem = got.err();
        });
        Ok(())
    }

    fn download(&self) -> Result<(), String> {
        let mut child = self.helper(&["--download"]).stderr(Stdio::piped()).spawn().map_err(|e| format!("The download could not begin: {e}"))?;
        // What it says in the end is short, so its pipe does not fill meanwhile.
        for line in BufReader::new(child.stdout.take().expect("it is piped")).lines().map_while(Result::ok) {
            if let Ok(got) = serde_json::from_str(&line) {
                lock(&self.state).fetching = Some(got);
            }
        }
        let mut why = String::new();
        let _ = child.stderr.take().expect("it is piped").read_to_string(&mut why);
        match child.wait() {
            Ok(status) if status.success() => Ok(()),
            _ => Err(format!("The model did not come: {}. What is here already is kept.", why.trim().trim_start_matches("Error: ").lines().next().unwrap_or("no reason was given"))),
        }
    }

    /// Begin to record.
    pub fn start(self: &Arc<Self>) -> Result<(), String> {
        if let Some(why) = self.unable() {
            return Err(why);
        }
        self.ready()?;
        let (program, args) = self.recorder.as_ref().map_err(Clone::clone)?;
        let mut st = lock(&self.state);
        if st.recording.is_some() {
            return Err("Something is being dictated already, in another window perhaps.".into());
        }
        let mut ear = self.ear()?;
        let recorder = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
        let mut recorder = match recorder {
            Ok(recorder) => recorder,
            Err(e) => {
                let _ = ear.kill();
                let _ = ear.wait();
                return Err(format!("The microphone could not be opened: {e}"));
            }
        };
        let level = Arc::new(AtomicU32::new(0));
        let pump = pump(recorder.stdout.take().expect("it is piped"), ear.stdin.take().expect("it is piped"), level.clone());
        let now = Instant::now();
        st.recording = Some(Recording { recorder, ear, level, pump: Some(pump), began: now, looked: now });
        drop(st);
        let all = Arc::downgrade(self);
        std::thread::spawn(move || loop {
            std::thread::sleep(UNSEEN / 4);
            let Some(all) = all.upgrade() else { return };
            let mut st = lock(&all.state);
            match &st.recording {
                Some(r) if r.began == now => {
                    if r.looked.elapsed() > UNSEEN {
                        st.recording = None;
                    }
                }
                _ => return,
            }
        });
        Ok(())
    }

    /// End it and throw it away.
    pub fn drop_it(&self) {
        let gone = lock(&self.state).recording.take();
        drop(gone);
    }

    /// End it, and give what was said, with `names` in it as they are written.
    pub fn end(&self, names: &[String]) -> Result<String, String> {
        let mut r = lock(&self.state).recording.take().ok_or("Nothing is being dictated.")?;
        std::thread::sleep(LAST_WORD);
        let _ = r.recorder.kill();
        let loudest = r.pump.take().and_then(|p| p.join().ok()).unwrap_or(0.0);
        if loudest < SILENCE {
            let mut why = String::new();
            let _ = r.recorder.stderr.take().map(|mut e| e.read_to_string(&mut why));
            return Err(match why.trim().lines().last() {
                Some(why) if !why.is_empty() => format!("The microphone could not be heard: {why}"),
                _ => "The microphone gave nothing but silence. Is it switched on, and the right one chosen in the system's settings?".into(),
            });
        }
        heard(&mut r.ear, names)
    }
}

/// What it makes of all it was given, once there is no more of it.
fn heard(ear: &mut Child, names: &[String]) -> Result<String, String> {
    let (tell, told) = mpsc::channel();
    let (mut out, mut err) = (ear.stdout.take().expect("it is piped"), ear.stderr.take().expect("it is piped"));
    std::thread::spawn(move || {
        let (mut said, mut why) = (String::new(), String::new());
        let _ = out.read_to_string(&mut said);
        let _ = err.read_to_string(&mut why);
        let _ = tell.send((said, why));
    });
    let (said, why) = told.recv_timeout(DEADLINE).map_err(|_| "It took too long to write down, and was given up.")?;
    #[derive(Deserialize)]
    struct Said {
        text: String,
    }
    let said: Said = serde_json::from_str(said.trim())
        .map_err(|_| format!("It could not be written down: {}", why.trim().trim_start_matches("Error: ").lines().next().unwrap_or("no reason was given")))?;
    if said.text.trim().is_empty() {
        return Err("No words were heard in it.".into());
    }
    Ok(words::mend(&said.text, names))
}

/// Carry the recording over, and say how loud it is.
fn pump(mut from: impl Read + Send + 'static, mut to: impl Write + Send + 'static, level: Arc<AtomicU32>) -> JoinHandle<f32> {
    std::thread::spawn(move || {
        let mut loudest = 0f32;
        let mut piece = [0u8; 3_200];
        // A tenth of a second at a time, whole samples each time.
        loop {
            let mut have = 0;
            while have < piece.len() {
                match from.read(&mut piece[have..]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => have += n,
                }
            }
            if have == 0 || to.write_all(&piece[..have]).is_err() {
                return loudest;
            }
            let loud = loudness(&piece[..have]);
            loudest = loudest.max(loud);
            level.store(shown(loud).to_bits(), Ordering::Relaxed);
        }
    })
}

/// The root of the mean of the squares, from 0 to 1.
fn loudness(piece: &[u8]) -> f32 {
    let (samples, _) = piece.as_chunks::<2>();
    let sum: f32 = samples.iter().map(|s| (i16::from_le_bytes(*s) as f32 / 32_768.0).powi(2)).sum();
    (sum / samples.len().max(1) as f32).sqrt()
}

/// As an ear has it: from a quiet room at 0 to a loud voice at 1.
fn shown(loud: f32) -> f32 {
    ((20.0 * loud.max(1e-6).log10() + 55.0) / 45.0).clamp(0.0, 1.0)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    /// A helper and a recorder that are scripts. The recorder says `says`, and goes on.
    pub(super) fn made(dir: &Path, model: &str, recorder: &str) -> Arc<Hearing> {
        let script = |name: &str, body: &str| {
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let helper = script("helper", &format!(
            r#"case "$4" in
--status) if [ -e "$2.here" ]; then echo '{{"state":"present","have":9,"total":9}}'; else echo '{{"state":"{model}","have":0,"total":9}}'; fi;;
--download) echo '{{"got":4,"total":9}}'; if [ -e "$2.off" ]; then echo 'Error: no network' >&2; exit 1; fi; touch "$2.here";;
*) echo "{{\"text\":\"ребейз ветки фичер логин, $(($(wc -c)))\"}}";;
esac"#
        ));
        Hearing::with(dir.join("m"), helper, Ok((script("recorder", recorder), Vec::new())))
    }

    /// A tenth of a second of noise, and then nothing more until it is ended.
    pub(super) const SPEAKS: &str = "head -c 3200 /dev/urandom; exec sleep 60";

    pub(super) fn until(what: impl Fn() -> bool) {
        let began = Instant::now();
        while !what() {
            assert!(began.elapsed() < Duration::from_secs(10), "it did not come");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn what_is_said_comes_back_with_the_names_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let h = made(dir.path(), "present", SPEAKS);
        h.start().unwrap();
        assert!(h.start().unwrap_err().contains("already"));
        until(|| h.look().recording.unwrap().level > 0.5);
        assert!(!h.look().recording.unwrap().ended);
        assert_eq!(h.end(&["feature/login".into()]).unwrap(), "rebase ветки feature/login, 3200");
        assert!(h.look().recording.is_none());
        assert!(h.end(&[]).is_err());
    }

    #[test]
    fn it_is_thrown_away_when_asked_and_when_nobody_looks() {
        let dir = tempfile::tempdir().unwrap();
        let h = made(dir.path(), "present", SPEAKS);
        h.start().unwrap();
        h.drop_it();
        assert!(h.look().recording.is_none());
        h.start().unwrap();
        // Not `look`, which is what keeps it.
        until(|| lock(&h.state).recording.is_none());
    }

    #[test]
    fn a_microphone_that_gives_nothing_is_said_to() {
        let dir = tempfile::tempdir().unwrap();
        let h = made(dir.path(), "present", "head -c 3200 /dev/zero; exec sleep 60");
        h.start().unwrap();
        assert!(h.end(&[]).unwrap_err().contains("nothing but silence"));
        let h = made(dir.path(), "present", "echo 'no such device' >&2; exit 1");
        h.start().unwrap();
        until(|| h.look().recording.unwrap().ended);
        assert!(h.end(&[]).unwrap_err().ends_with("no such device"));
    }

    #[test]
    fn the_model_is_fetched_once_and_why_it_did_not_come_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let h = made(dir.path(), "absent", SPEAKS);
        assert!(h.start().unwrap_err().contains("not here yet"));
        std::fs::write(dir.path().join("m.off"), "").unwrap();
        h.fetch().unwrap();
        until(|| h.look().fetching.is_none());
        assert!(h.look().problem.unwrap().contains("no network"));
        std::fs::remove_file(dir.path().join("m.off")).unwrap();
        h.fetch().unwrap();
        until(|| h.look().fetching.is_none());
        let now = h.look();
        assert_eq!((now.model.unwrap().state.as_str(), now.problem), ("present", None));
    }

    #[test]
    fn a_machine_without_the_parts_for_it_says_which() {
        let dir = tempfile::tempdir().unwrap();
        let none = Hearing::with(dir.path().into(), dir.path().join("nothing"), Ok((PathBuf::new(), Vec::new())));
        assert!(none.look().unable.unwrap().contains("no part that hears"));
        let none = Hearing::with(dir.path().into(), dir.path().join("nothing"), Err("no recorder".into()));
        assert_eq!((none.look().unable.as_deref(), none.start().is_err()), (Some("no recorder"), true));
        let older = Hearing::with(dir.path().into(), "/usr/bin/false".into(), Ok((PathBuf::new(), Vec::new())));
        assert!(older.look().unable.unwrap().contains("older"));
    }
}
