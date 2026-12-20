//! The `cowork-deckd` that is installed, started as a service manager starts it.
#![cfg(unix)]

use cowork_core::daemon::socket;
use cowork_core::wire::{client, hello::Hello};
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
