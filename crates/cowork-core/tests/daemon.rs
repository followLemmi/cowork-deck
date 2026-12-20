//! The `cowork-deckd` that is installed, started as a service manager starts it.
#![cfg(unix)]

use cowork_core::daemon::{local, socket};
use cowork_core::wire::{client, hello::Hello, server};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_cowork-deckd");

/// One with a home of its own, and a `claude` that writes down what it was asked and
/// then waits, as the real one does at its prompt.
struct Deckd {
    home: tempfile::TempDir,
    dir: PathBuf,
    child: Child,
}

impl Drop for Deckd {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Under `/tmp` by name. A socket's path has to fit in 104 bytes on macOS, and the
/// directory it gives to temporary files takes half of that.
fn short_dir() -> tempfile::TempDir {
    tempfile::tempdir_in("/tmp").unwrap()
}

fn command(home: &Path) -> Command {
    let mut c = Command::new(BIN);
    c.env_clear().env("HOME", home).env("PATH", "/usr/bin:/bin").env("COWORK_CLAUDE_PATH", home.join("claude"));
    c
}

fn wait<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < until, "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn start(prepare: impl FnOnce(&Path, &Path)) -> Deckd {
    use std::os::unix::fs::PermissionsExt;
    let home = short_dir();
    let claude = home.path().join("claude");
    std::fs::write(&claude, format!(
        "#!/bin/sh\nfor a; do last=$a; done\necho \"$last\" > '{0}/asked.part'\nmv '{0}/asked.part' '{0}/asked'\necho $$ > '{0}/pid'\nread line\n",
        home.path().display(),
    )).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let dir = home.path().join(if cfg!(target_os = "macos") {
        "Library/Application Support/ca.jvl.coworkdeck"
    } else {
        ".config/ca.jvl.coworkdeck"
    });
    std::fs::create_dir_all(&dir).unwrap();
    prepare(home.path(), &dir);
    let child = command(home.path()).stdout(Stdio::null()).spawn().unwrap();
    wait("the socket", || std::os::unix::net::UnixStream::connect(socket(&dir)).ok());
    Deckd { home, dir, child }
}

impl Deckd {
    fn call(&self, method: &str) -> Value {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let stream = tokio::net::UnixStream::connect(socket(&self.dir)).await.unwrap();
            let (c, _, _) = client::connect(stream, &Hello::client("1")).await.unwrap();
            c.call(method, Value::Null).await.unwrap()
        })
    }
    fn run(&self, args: &[&str]) -> (bool, String) {
        let out = command(self.home.path()).args(args).output().unwrap();
        (out.status.success(), String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned())
    }
}

/// The whole of "runs unattended": nobody is attached, the schedule came due while
/// the machine was off, and the agent is started with its prompt filled in.
#[test]
fn a_schedule_runs_with_no_client_attached_and_ends_with_the_daemon() {
    let mut deckd = start(|home, dir| {
        let at = home.to_str().unwrap();
        let put = |name: &str, v: Value| std::fs::write(dir.join(name), v.to_string()).unwrap();
        put("workspaces.json", json!([{ "id": "w", "name": "w", "path": at, "color": "#fff" }]));
        put("skills.json", json!([{
            "id": "k", "name": "Nightly", "icon": "x", "prompt": "check {{what}}", "workspaceId": "w",
            "schedule": { "preset": { "kind": "hourly", "minute": 0 }, "defaults": { "what": "the build" }, "enabled": true },
        }]));
        put("schedule_state.json", json!({
            "k": { "lastAttempt": 1_700_000_000_000_i64, "lastRun": null, "lastOutcome": null, "preset": "hourly:0", "v": 2 },
        }));
    });
    let asked = wait("the agent", || std::fs::read_to_string(deckd.home.path().join("asked")).ok());
    assert_eq!(asked.trim(), "check the build");
    let pid: i32 = wait("its pid", || std::fs::read_to_string(deckd.home.path().join("pid")).ok()?.trim().parse().ok());

    let all = deckd.call("list_sessions");
    assert_eq!(all["sessions"].as_array().unwrap().len(), 1, "{all}");
    assert_eq!(all["sessions"][0]["scheduledSkillId"], "k");
    wait("the outcome", || (deckd.call("load_schedule_state")["k"]["lastOutcome"] == "launched").then_some(()));

    let (ok, said) = deckd.run(&["status"]);
    assert!(ok && said.contains("is running") && said.contains("agent"), "{said}");

    unsafe { libc::kill(deckd.child.id() as i32, libc::SIGTERM) };
    assert!(wait("it to stop", || deckd.child.try_wait().unwrap()).success());
    assert!(!socket(&deckd.dir).exists());
    wait("the agent to have ended", || (unsafe { libc::kill(pid, 0) } != 0).then_some(()));
}

#[test]
fn one_directory_has_one_daemon_and_status_says_when_it_has_none() {
    let mut deckd = start(|_, _| {});
    let (ok, said) = deckd.run(&[]);
    assert!(!ok && said.contains("is in use"), "{said}");
    assert!(deckd.run(&["status"]).0, "and the one that runs was not disturbed");

    // However it dies, the next one starts.
    deckd.child.kill().unwrap();
    deckd.child.wait().unwrap();
    let (ok, said) = deckd.run(&["status"]);
    assert!(!ok && said.contains("nothing answers"), "{said}");
    deckd.child = command(deckd.home.path()).stdout(Stdio::null()).spawn().unwrap();
    wait("the second one", || deckd.run(&["status"]).0.then_some(()));
}

/// Everything a test of [`local::attach`] starts is ended with it.
struct Place(tempfile::TempDir);

impl Place {
    fn new() -> Place {
        Place(short_dir())
    }
    fn dir(&self) -> PathBuf {
        self.0.path().join("config")
    }
    fn attach(&self) -> Result<local::Attached, local::Failed> {
        self.attach_from(Path::new(BIN).parent().unwrap())
    }
    fn attach_from(&self, from: &Path) -> Result<local::Attached, local::Failed> {
        runtime().block_on(local::attach(&self.dir(), from))
    }
    fn pid(&self) -> Option<i32> {
        let said = std::fs::read_to_string(self.dir().join("instance.json")).ok()?;
        serde_json::from_str::<Value>(&said).ok()?["pid"].as_i64().map(|p| p as i32)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Some(pid) = self.pid().filter(|p| *p != std::process::id() as i32) {
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
    }
}

/// One for all of them: a connection ends with the runtime it was made on.
fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RUNTIME.get_or_init(|| tokio::runtime::Runtime::new().unwrap())
}

#[test]
fn the_first_to_attach_starts_it_and_the_next_one_finds_it() {
    let place = Place::new();
    let first = place.attach().unwrap_or_else(|e| panic!("{e}"));
    assert!(!first.outdated && first.core.version == cowork_core::version());
    let pid = place.pid().unwrap();
    // It leads a session of its own, so a closed terminal does not take it along.
    assert_eq!(unsafe { libc::getsid(pid) }, pid);
    drop(first);
    drop(place.attach().unwrap_or_else(|e| panic!("{e}")));
    assert_eq!(place.pid(), Some(pid), "a second one was started");
    // And from a copy, since the app's own files come and go.
    let program = place.dir().join("bin").join(cowork_core::version()).join("cowork-deckd");
    assert!(program.exists() && program.with_file_name("cowork_report").exists());
}

#[test]
fn two_windows_opened_at_once_share_one() {
    let place = Place::new();
    let both = std::thread::scope(|s| {
        let calls = [0; 4].map(|_| s.spawn(|| place.attach().map(|a| a.core.version).map_err(|e| e.to_string())));
        calls.map(|c| c.join().unwrap())
    });
    for one in both {
        one.unwrap();
    }
}

#[test]
fn a_directory_the_app_holds_is_said_to_be_in_use() {
    let place = Place::new();
    std::fs::create_dir_all(place.dir()).unwrap();
    let _app = cowork_core::instance::claim(&place.dir()).unwrap();
    assert!(matches!(place.attach(), Err(local::Failed::InUse)));
    assert!(!place.dir().join("bin").exists(), "nothing of the holder's was touched");
}

#[test]
fn what_stopped_it_from_starting_is_what_is_said() {
    let place = Place::new();
    let empty = tempfile::tempdir().unwrap();
    let missing = place.attach_from(empty.path()).err().unwrap().to_string();
    assert!(missing.contains("cowork-deckd") && missing.contains("did not start"), "{missing}");

    // One that starts and gives up.
    let place = Place::new();
    std::fs::create_dir_all(place.dir()).unwrap();
    std::fs::write(empty.path().join("cowork-deckd"), "#!/bin/sh\necho 'cowork-deckd: the disk is on fire' >&2\nexit 1\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(empty.path().join("cowork-deckd"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let said = place.attach_from(empty.path()).err().unwrap().to_string();
    assert!(said.ends_with("the disk is on fire"), "{said}");
}

/// The daemon of another release, which says yes or no to making way for this one.
struct Older {
    agrees: bool,
    claim: std::sync::Mutex<Option<cowork_core::instance::Claim>>,
}

impl server::Service for Older {
    fn call(&self, _: &server::Peer, method: &str, _: Value) -> server::Answer {
        assert_eq!(method, "make_way");
        if self.agrees {
            self.claim.lock().unwrap().take();
        }
        let agrees = self.agrees;
        Box::pin(async move { Ok(json!(agrees)) })
    }
}

/// One connection's worth of it.
fn older(place: &Place, agrees: bool) {
    std::fs::create_dir_all(place.dir()).unwrap();
    let claim = std::sync::Mutex::new(Some(cowork_core::instance::claim(&place.dir()).unwrap()));
    let _in = runtime().enter();
    let listener = cowork_core::daemon::listen(&place.dir()).unwrap();
    runtime().spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let conn = server::accept(stream, &Hello::core("0.0.1")).await.unwrap();
        conn.serve(std::sync::Arc::new(Older { agrees, claim })).await;
    });
}

#[test]
fn an_older_one_is_replaced_if_it_agrees_and_worked_with_if_not() {
    let place = Place::new();
    older(&place, true);
    let new = place.attach().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((new.core.version.as_str(), new.outdated), (cowork_core::version(), false));

    let place = Place::new();
    older(&place, false);
    let old = place.attach().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((old.core.version.as_str(), old.outdated), ("0.0.1", true));
}
