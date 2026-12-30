//! The client's side of this machine's daemon: find it, or start it.
//!
//! # Where it runs from
//!
//! Not from where the app is. An AppImage is a mount that goes away with the app,
//! and an update replaces the bundle under whatever runs from it, while the daemon
//! and the helpers its sessions call are to outlive both. So the binaries are first
//! copied to `bin/<release>` in the config directory, and the daemon runs there.
//!
//! # When the app has been updated
//!
//! The daemon that is running is then an older one. It is replaced when that costs
//! nothing, which is when it has no session running ([`super::Daemon::make_way`]).
//! Otherwise the app goes on with it, as long as they speak one protocol, and
//! [`Attached::outdated`] says so. One that is newer than the app was updated from
//! another machine ([`crate::update`]) and stays: it is the app that is behind. A daemon that a service manager started is never
//! replaced: updating it is for whoever installed it.

use super::socket;
use crate::instance;
use crate::wire::client::{self, Arrivals, Client};
use crate::wire::hello::{Hello, Refused};
use serde_json::Value;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tokio::net::UnixStream;

/// What the daemon is called, and what it needs beside it.
pub const PROGRAM: &str = "cowork-deckd";
pub const HELPERS: [&str; 2] = ["cowork_report", "cowork_memory"];

/// How long a daemon may take to answer after it was started.
const START: Duration = Duration::from_secs(20);

/// How long one may take to stop: its sessions get a moment to leave.
const STOP: Duration = Duration::from_secs(30);

/// How much of its log is kept from one start to the next.
const LOG: u64 = 1024 * 1024;

/// A connection to this machine's daemon.
pub struct Attached {
    pub client: Client,
    pub arrivals: Arrivals,
    pub core: Hello,
    /// It is of another release and was left running, for the sake of its sessions
    /// or because it is not ours to replace.
    pub outdated: bool,
}

/// Why there is no connection. Each is a different thing to do about it.
#[derive(Debug)]
pub enum Failed {
    /// Something answered and would not go on. [`Refused::Version`] is a daemon from
    /// before or after a change of protocol.
    Refused(Refused),
    /// Another program holds the config directory, and it is not a daemon.
    InUse,
    /// It could not be put in place or started, or it stopped at once.
    DidNotStart(String),
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failed::Refused(why) => why.fmt(f),
            Failed::InUse => f.write_str("Another cowork-deck is using this configuration. Close it and try again."),
            Failed::DidNotStart(why) => write!(f, "The background service did not start: {why}"),
        }
    }
}

/// Connect to the daemon of `dir`. With none running, start the one that is beside
/// this program, in `from`.
pub async fn attach(dir: &Path, from: &Path) -> Result<Attached, Failed> {
    let us = crate::version();
    let mut found = match connect(dir).await {
        Some(found) => found.map_err(Failed::Refused)?,
        None => return started(dir, from).await,
    };
    // One that is newer was updated from another machine, and is not to go back for this one.
    if found.core.version != us && !crate::update::release::newer(&found.core.version, us) {
        // An older daemon does not know the question, and a managed one says no.
        let going = found.client.call("make_way", Value::Null).await;
        if matches!(going, Ok(Value::Bool(true))) {
            drop(found);
            until_gone(dir).await?;
            return started(dir, from).await;
        }
        found.outdated = true;
    }
    Ok(found)
}

/// `None` when nobody listens, which is the one case for starting a daemon.
async fn connect(dir: &Path) -> Option<Result<Attached, Refused>> {
    let stream = match UnixStream::connect(socket(dir)).await {
        Ok(stream) => stream,
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused) => return None,
        Err(e) => return Some(Err(Refused::Gone(e.to_string()))),
    };
    let greeted = client::connect(stream, &Hello::client(crate::version())).await;
    Some(greeted.map(|(client, arrivals, core)| Attached { client, arrivals, core, outdated: false }))
}

async fn started(dir: &Path, from: &Path) -> Result<Attached, Failed> {
    let did_not = |e: io::Error| Failed::DidNotStart(e.to_string());
    // Asked before anything is written, since the holder may be using `bin`.
    let mut looks = 0;
    while held(dir).await.map_err(did_not)? {
        // A daemon between taking the directory and listening, or a whole other app.
        if let Some(found) = answer(dir, None, Duration::from_secs(3)).await {
            return found;
        }
        // Or another window asking the same question, which takes the directory
        // for an instant to do so. Then it is free again, and one starts after all.
        looks += 1;
        if looks == 3 {
            return Err(Failed::InUse);
        }
    }
    let (owned, from) = (dir.to_path_buf(), from.to_path_buf());
    let program = tokio::task::spawn_blocking(move || put_in_place(&owned, &from)).await
        .map_err(|e| Failed::DidNotStart(e.to_string()))?
        .map_err(did_not)?;
    // A process this one started at the moment of the copy has the new file open for
    // writing until its own program begins, and such a file cannot be run.
    let mut tries = 0;
    let mut child = loop {
        match spawn(dir, &program) {
            Err(e) if e.kind() == io::ErrorKind::ExecutableFileBusy && tries < 40 => {
                tries += 1;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            spawned => break spawned.map_err(did_not)?,
        }
    };
    if let Some(answer) = answer(dir, Some(&mut child), START).await {
        // Taken in when it ends, so that it is not left as a zombie.
        std::thread::spawn(move || child.wait());
        return answer;
    }
    let stopped = matches!(child.try_wait(), Ok(Some(_)));
    if stopped {
        // Two windows may have started one each, and then this was the other's.
        if let Some(answer) = answer(dir, None, Duration::from_secs(3)).await {
            return answer;
        }
        return Err(Failed::DidNotStart(last_words(dir)));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(Failed::DidNotStart(format!("no answer in {} seconds", START.as_secs())))
}

/// Wait for a daemon to answer, for `patience` or until `child` has ended.
async fn answer(dir: &Path, mut child: Option<&mut Child>, patience: Duration) -> Option<Result<Attached, Failed>> {
    let until = Instant::now() + patience;
    loop {
        if let Some(found) = connect(dir).await {
            return Some(found.map_err(Failed::Refused));
        }
        let ended = child.as_mut().is_some_and(|c| !matches!(c.try_wait(), Ok(None)));
        if ended || Instant::now() >= until {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
}

/// Whether some process holds `dir`. Asked by taking it and letting go again, and
/// more than once: windows that ask at the same time each find it taken by the other
/// for an instant, and a real holder does not let go.
async fn held(dir: &Path) -> io::Result<bool> {
    std::fs::create_dir_all(dir)?;
    for wait in [7, 13, 29, 41, 0] {
        if !matches!(instance::claim(dir)?, instance::Claim::Taken) {
            return Ok(false);
        }
        tokio::time::sleep(Duration::from_millis(wait)).await;
    }
    Ok(true)
}

async fn until_gone(dir: &Path) -> Result<(), Failed> {
    let until = Instant::now() + STOP;
    while held(dir).await.map_err(|e| Failed::DidNotStart(e.to_string()))? {
        if Instant::now() >= until {
            return Err(Failed::DidNotStart("the one before it has not stopped".into()));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(())
}

/// Copy the binaries of this release to where they run from, and remove those of
/// others. Nobody holds `dir`, so nothing runs from there.
fn put_in_place(dir: &Path, from: &Path) -> io::Result<PathBuf> {
    let bin = dir.join("bin");
    let ours = bin.join(crate::version());
    std::fs::create_dir_all(&ours)?;
    for old in std::fs::read_dir(&bin)?.flatten() {
        if old.path() != ours {
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
    copy(&from.join(PROGRAM), &ours.join(PROGRAM))
        .map_err(|e| io::Error::new(e.kind(), format!("{} ({e})", from.join(PROGRAM).display())))?;
    for name in HELPERS {
        // Sessions run without them, with less reported. `helpers` and the memory
        // module each say what is missing.
        if let Err(e) = copy(&from.join(name), &ours.join(name)) {
            eprintln!("warning: {name} was not put in place ({e})");
        }
    }
    Ok(ours.join(PROGRAM))
}

/// Unless the same file is there already. A build of the same release is told apart
/// by its time, which the copy is given.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let new = std::fs::metadata(from)?;
    let same = std::fs::metadata(to)
        .is_ok_and(|old| old.len() == new.len() && old.modified().ok() == new.modified().ok());
    if same {
        return Ok(());
    }
    // In one step, so that a copy that was cut short is never taken for the program.
    // Of its own name, because two windows may be doing this at once.
    let part = to.with_extension(ulid::Ulid::generate().to_string());
    std::fs::copy(from, &part)?;
    std::fs::File::options().write(true).open(&part)?.set_modified(new.modified()?)?;
    std::fs::rename(&part, to)
}

fn log(dir: &Path) -> PathBuf {
    dir.join("run").join("deckd.log")
}

/// Start it so that it belongs to nobody: not to the app, nor to the terminal the
/// app was started from.
fn spawn(dir: &Path, program: &Path) -> io::Result<Child> {
    use std::os::unix::process::CommandExt;
    let log = log(dir);
    std::fs::create_dir_all(log.parent().expect("a log is in a directory"))?;
    let long = std::fs::metadata(&log).is_ok_and(|m| m.len() > LOG);
    let out = std::fs::File::options().create(true).append(!long).write(true).truncate(long).open(&log)?;
    let mut command = Command::new(program);
    command.arg("--for-app").arg("--dir").arg(dir)
        .current_dir("/")
        .stdin(Stdio::null()).stdout(out.try_clone()?).stderr(out);
    crate::appimage::leave_out(&mut command);
    // Safety: `setsid` is safe to call between fork and exec.
    unsafe {
        command.pre_exec(|| if libc::setsid() < 0 { Err(io::Error::last_os_error()) } else { Ok(()) });
    }
    command.spawn()
}

/// The last thing a daemon that stopped had to say.
fn last_words(dir: &Path) -> String {
    let text = std::fs::read(log(dir)).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    text.lines().rev().find(|l| !l.trim().is_empty())
        .map(|l| l.trim_start_matches("cowork-deckd: ").to_string())
        .unwrap_or_else(|| "it stopped without saying why".into())
}
