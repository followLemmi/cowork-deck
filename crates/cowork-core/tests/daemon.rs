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
        "Library/Application Support/dev.coworkdeck"
    } else {
        ".config/dev.coworkdeck"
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

/// Speaks as much of the protocol as a run needs: it writes down what it was asked and
/// answers with it.
const TALKING: &str = r#"#!/bin/sh
echo $$ > "$HOME/pid"
while read -r line; do case "$line" in
  *'"initialize"'*) echo '{"type":"control_response","response":{"subtype":"success","request_id":"first","response":{}}}';;
  *'"type":"user"'*)
    printf '%s\n' "$line" >> "$HOME/asked"
    echo '{"type":"system","subtype":"init","session_id":"sid"}'
    echo '{"type":"assistant","message":{"content":[{"type":"text","text":"The build is fine."}]}}'
    echo '{"type":"result","subtype":"success","is_error":false}';;
esac; done
"#;

/// The whole of "runs unattended": nobody is attached, and two schedules came due while
/// the machine was off. One is made up for, and one is too long ago.
#[test]
fn a_schedule_runs_with_no_client_attached_and_says_what_became_of_it() {
    use chrono::Timelike;
    let hour = 3_600_000_i64;
    let now = chrono::Local::now();
    // The hourly one was due three minutes ago, the daily one thirteen hours ago.
    let long_ago = now - chrono::Duration::hours(13);
    let last = now.timestamp_millis() - 100 * hour;
    let hourly = (now.minute() + 57) % 60;
    let mut deckd = start(|home, dir| {
        let at = home.to_str().unwrap();
        let put = |name: &str, v: Value| std::fs::write(dir.join(name), v.to_string()).unwrap();
        std::fs::write(home.join("claude"), TALKING).unwrap();
        put("workspaces.json", json!([{ "id": "w", "name": "w", "path": at, "color": "#fff" }]));
        put("skills.json", json!([{
            "id": "k", "name": "Nightly", "icon": "x", "prompt": "check {{what}}", "workspaceId": "w",
            "schedule": { "preset": { "kind": "hourly", "minute": hourly }, "defaults": { "what": "the build" }, "enabled": true },
        }, {
            "id": "old", "name": "Morning", "icon": "x", "prompt": "wake up", "workspaceId": "w",
            "schedule": { "preset": { "kind": "daily", "hour": long_ago.hour(), "minute": long_ago.minute() }, "defaults": {}, "enabled": true },
        }]));
        put("schedule_state.json", json!({
            "k": { "lastAttempt": last, "lastRun": null, "lastOutcome": null, "preset": format!("hourly:{hourly}"), "v": 2 },
            "old": { "lastAttempt": last, "lastRun": null, "lastOutcome": null, "preset": format!("daily:{}:{}", long_ago.hour(), long_ago.minute()), "v": 2 },
        }));
    });
    let asked = wait("the agent", || std::fs::read_to_string(deckd.home.path().join("asked")).ok().filter(|s| s.ends_with('\n')));
    assert!(asked.contains("check the build"), "{asked}");
    let pid: i32 = wait("its pid", || std::fs::read_to_string(deckd.home.path().join("pid")).ok()?.trim().parse().ok());

    let run = wait("the run to be over", || {
        let all = deckd.call("list_automations");
        Some(all[0]["last"].clone()).filter(|r| r["status"] == "ended")
    });
    assert_eq!((&run["trigger"], &run["result"], &run["cliKind"]), (&json!("schedule"), &json!("The build is fine."), &json!("claude")), "{run}");
    let late = run["startedAt"].as_i64().unwrap() - run["due"].as_i64().expect("it ran late and says so");
    assert!((2 * 60_000..5 * 60_000).contains(&late), "{late}");

    let all = deckd.call("list_conversations");
    assert_eq!(all.as_array().unwrap().len(), 1, "{all}");
    assert_eq!((&all[0]["automation"], &all[0]["title"], &all[0]["session"]), (&json!("k"), &json!("Nightly"), &run["sessionId"]));

    let all = deckd.call("list_automations");
    let missed = &all[1]["last"];
    assert_eq!((&missed["status"], &missed["reason"], &missed["sessionId"]), (&json!("failed-to-launch"), &json!("missed"), &Value::Null), "{missed}");
    assert!(all[1]["nextMs"].as_i64().unwrap() > now.timestamp_millis() && missed["due"].as_i64().unwrap() < now.timestamp_millis() - 12 * hour);
    let state = std::fs::read(deckd.dir.join("schedule_state.json")).unwrap();
    let state: Value = serde_json::from_slice(&state).unwrap();
    assert_eq!((&state["k"]["lastOutcome"], &state["old"]["lastOutcome"]), (&json!("launched"), &json!("missed")));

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
        let socket = socket(&self.dir());
        runtime().block_on(async { tokio::net::UnixStream::connect(socket).await.ok()?.peer_cred().ok()?.pid() })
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

/// Linux refuses to run a file that some process may still write to. macOS has no such
/// refusal to wait out.
#[cfg(target_os = "linux")]
#[test]
fn a_program_still_open_from_its_copying_is_waited_for() {
    let place = Place::new();
    drop(place.attach().unwrap_or_else(|e| panic!("{e}")));
    let pid = place.pid().unwrap();
    unsafe { libc::kill(pid, libc::SIGKILL) };
    wait("it to be gone", || std::os::unix::net::UnixStream::connect(socket(&place.dir())).is_err().then_some(()));
    let program = place.dir().join("bin").join(cowork_core::version()).join("cowork-deckd");
    let open = wait("the file to be free", || std::fs::File::options().append(true).open(&program).ok());
    let closing = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        drop(open);
    });
    drop(place.attach().unwrap_or_else(|e| panic!("{e}")));
    closing.join().unwrap();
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
    of_release(place, "0.0.1", agrees);
}

fn of_release(place: &Place, version: &'static str, agrees: bool) {
    std::fs::create_dir_all(place.dir()).unwrap();
    let claim = std::sync::Mutex::new(Some(cowork_core::instance::claim(&place.dir()).unwrap()));
    let _in = runtime().enter();
    let listener = cowork_core::daemon::listen(&place.dir()).unwrap();
    runtime().spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let conn = server::accept(stream, &Hello::core(version)).await.unwrap();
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

/// It was updated from another machine, and an app that is behind must not undo that.
#[test]
fn a_newer_one_stays() {
    let place = Place::new();
    of_release(&place, "99.0.0", true);
    let new = place.attach().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((new.core.version.as_str(), new.outdated), ("99.0.0", false));
}

/// Two machines, one with a daemon that no peer connection reaches, and an `ssh`
/// that leads to it. Neither is on a network.
struct OverSsh {
    /// The far one's home, with what `ssh` is and what it was asked.
    home: tempfile::TempDir,
    dir: PathBuf,
    host: cowork_core::peer::EndpointId,
    caller: cowork_core::peer::Caller,
    _near: tempfile::TempDir,
}

impl OverSsh {
    fn new() -> OverSsh {
        use cowork_core::core::{Core, Host};
        use cowork_core::daemon::{listen, Daemon, Ear};
        use cowork_core::peer::{self, hosts::Hosts, Caller, Peers, Reach};
        use std::os::unix::fs::PermissionsExt;
        let (home, near) = (short_dir(), short_dir());
        let at = home.path();
        let dir = at.join(if cfg!(target_os = "macos") { "Library/Application Support" } else { ".config" }).join("dev.coworkdeck");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(at.join(".local/lib/cowork-deck")).unwrap();
        std::os::unix::fs::symlink(BIN, at.join(".local/lib/cowork-deck/cowork-deckd")).unwrap();
        // It signs in, as sshd does, to a shell whose profile greets.
        std::fs::write(at.join("ssh"), format!(
            "#!/bin/sh\necho \"$@\" >> '{0}/asked'\nwhile [ \"$1\" != -- ]; do shift; done\n\
             echo 'Welcome to desk!'\nexec env -i HOME='{0}' PATH=/usr/bin:/bin sh -c \"$3\"\n", at.display(),
        )).unwrap();
        std::fs::set_permissions(at.join("ssh"), std::fs::Permissions::from_mode(0o755)).unwrap();

        let (host, me) = (peer::key(&dir).unwrap().public(), peer::key(near.path()).unwrap().public());
        std::fs::write(dir.join("devices.json"), json!([{ "id": me.to_string(), "name": "Laptop", "pairedMs": 1 }]).to_string()).unwrap();
        let hosts = Hosts::open(&near.path().join("hosts.json")).unwrap();
        hosts.add(&host.to_string(), "desk", None).unwrap();
        hosts.set_up_over(&host.to_string(), "desk").unwrap();
        let mut caller = Caller::open(near.path(), Reach::Here).unwrap();
        caller.ssh = at.join("ssh").into();

        let _in = runtime().enter();
        let (ear, _due) = Ear::new();
        let core = Core::new(dir.clone(), ear.clone(), Host { listener_port: 0, reporter_path: String::new() });
        let daemon = Daemon::new(std::sync::Arc::new(core), ear, false);
        daemon.open_to(Peers::open(&dir, Reach::Here).unwrap());
        runtime().spawn(daemon.serve(listen(&dir).unwrap()));
        OverSsh { home, dir, host, caller, _near: near }
    }

    fn reach(&self) -> Result<cowork_core::peer::Reached, cowork_core::peer::Unreached> {
        runtime().block_on(self.caller.attach(self.host, &Hello::client("1")))
    }
}

#[test]
fn a_machine_no_peer_connection_reaches_is_reached_over_ssh_until_it_is_unpaired() {
    use cowork_core::peer::{Unreached, Way};
    let far = OverSsh::new();
    let mut reached = far.reach().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(reached.link.way(), Way::Ssh);
    let said = runtime().block_on(reached.client.call("this_device", Value::Null)).unwrap();
    assert_eq!(said["id"], json!(far.host.to_string()));
    let asked = std::fs::read_to_string(far.home.path().join("asked")).unwrap();
    assert!(asked.contains("BatchMode=yes") && asked.contains("StrictHostKeyChecking=yes") && asked.contains("-- desk "), "{asked}");

    runtime().block_on(async {
        let stream = tokio::net::UnixStream::connect(socket(&far.dir)).await.unwrap();
        let (here, _, _) = client::connect(stream, &Hello::client("1")).await.unwrap();
        let devices = here.call("list_devices", Value::Null).await.unwrap();
        here.call("revoke_device", json!({ "id": devices[0]["id"] })).await.unwrap();
        let ended = async { while reached.arrivals.recv().await.is_some() {} };
        tokio::time::timeout(Duration::from_secs(10), ended).await.expect("the connection to end");
    });
    let refused = far.reach().err().unwrap();
    assert!(matches!(&refused, Unreached::NotPaired(why) if why.contains("not paired")), "{refused:?}");
}

#[test]
fn a_machine_that_neither_way_reaches_says_why_for_both() {
    let far = OverSsh::new();
    std::fs::remove_file(socket(&far.dir)).unwrap();
    let said = far.reach().err().unwrap().to_string();
    assert!(said.contains("could not reach the machine") && said.contains("not running there"), "{said}");

    std::fs::remove_file(far.home.path().join(".local/lib/cowork-deck/cowork-deckd")).unwrap();
    let said = far.reach().err().unwrap().to_string();
    assert!(said.contains("Set it up again"), "{said}");

    std::fs::write(far.home.path().join("ssh"), "#!/bin/sh\necho 'ssh: connect to host desk port 22: No route to host' >&2\nexit 255\n").unwrap();
    let said = far.reach().err().unwrap().to_string();
    assert!(said.contains("could not reach desk") && said.contains("No route to host"), "{said}");
    let said = runtime().block_on(far.caller.forward(far.host, 3000)).err().unwrap();
    assert!(said.contains("could not reach the machine") && said.contains("No route to host"), "{said}");
}
