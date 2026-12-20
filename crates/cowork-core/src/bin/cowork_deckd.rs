//! The core on its own, with no window: see `cowork_core::daemon`, and
//! `docs/daemon.md` for keeping it running.

#[cfg(not(unix))]
fn main() {
    eprintln!("cowork-deckd runs on Linux and macOS.");
    std::process::exit(2);
}

#[cfg(unix)]
fn main() -> std::process::ExitCode {
    unix::main()
}

#[cfg(unix)]
mod unix {
    use cowork_core::daemon::{self, Daemon, Ear};
    use cowork_core::instance::{self, Held};
    use cowork_core::wire::client;
    use cowork_core::wire::hello::Hello;
    use serde_json::Value;
    use std::path::{Path, PathBuf};
    use std::process::ExitCode;
    use tokio::signal::unix::{signal, SignalKind};

    const USAGE: &str = "\
Usage: cowork-deckd [--dir <config directory>] [status]

Runs the deck's core with no window. `status` asks the one that is running what it
is doing, which is worth knowing before stopping it.

  --dir <path>   the config directory, when it is not the app's own
  --version      the release this is
  --help         this";

    enum Wanted {
        Run(PathBuf, bool),
        Status(PathBuf),
        Say(String),
    }

    fn wanted(args: impl Iterator<Item = String>) -> Result<Wanted, String> {
        let (mut dir, mut status, mut for_app) = (None, false, false);
        let mut args = args;
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--help" | "-h" => return Ok(Wanted::Say(USAGE.into())),
                "--version" | "-V" => return Ok(Wanted::Say(format!("cowork-deckd {}", cowork_core::version()))),
                "--dir" => dir = Some(PathBuf::from(args.next().ok_or("--dir needs a path")?)),
                // Not in the usage: it says that the app may replace this one.
                "--for-app" => for_app = true,
                "status" => status = true,
                other => return Err(format!("`{other}` is not something this knows\n\n{USAGE}")),
            }
        }
        let dir = dir.or_else(cowork_core::config_dir)
            .ok_or("there is no home directory to find the configuration in; say where with --dir")?;
        Ok(if status { Wanted::Status(dir) } else { Wanted::Run(dir, for_app) })
    }

    pub fn main() -> ExitCode {
        let runtime = || tokio::runtime::Runtime::new().map_err(|e| format!("could not start ({e})"));
        let done = wanted(std::env::args().skip(1)).and_then(|w| match w {
            Wanted::Say(text) => {
                println!("{text}");
                Ok(())
            }
            Wanted::Status(dir) => runtime()?.block_on(status(&dir)),
            Wanted::Run(dir, for_app) => runtime()?.block_on(run(dir, for_app)),
        });
        match done {
            Ok(()) => ExitCode::SUCCESS,
            Err(why) => {
                eprintln!("cowork-deckd: {why}");
                ExitCode::FAILURE
            }
        }
    }

    async fn run(dir: PathBuf, for_app: bool) -> Result<(), String> {
        // Before the first session, so there is no moment in which being told to stop
        // would leave one behind.
        let mut stop = signal(SignalKind::terminate()).map_err(|e| e.to_string())?;
        let mut interrupt = signal(SignalKind::interrupt()).map_err(|e| e.to_string())?;

        // Unlike the app, which starts without the claim when it cannot be made: a
        // person can see two windows, and nobody sees two daemons.
        match instance::hold(&dir) {
            Ok(Held::Ours) => {}
            Ok(Held::Theirs) => {
                return Err(format!("{} is in use, by the app or by another cowork-deckd", dir.display()));
            }
            Err(e) => return Err(format!("could not claim {} ({e})", dir.display())),
        }
        let path = daemon::socket(&dir);
        let listener = daemon::listen(&dir).map_err(|e| format!("could not listen on {} ({e})", path.display()))?;

        let (ear, due) = Ear::new();
        let core = cowork_core::boot::start(dir, ear.clone()).await;
        let daemon = Daemon::new(core, ear, for_app);
        let launching = daemon.clone();
        std::thread::spawn(move || launching.launch_due(due));
        tokio::spawn(daemon.clone().serve(listener));
        println!("cowork-deckd {} is listening on {}", cowork_core::version(), path.display());

        tokio::select! {
            _ = stop.recv() => {}
            _ = interrupt.recv() => {}
            _ = daemon.asked_to_leave() => {}
        }
        println!("stopping, and ending every session");
        let _ = std::fs::remove_file(&path);
        let _ = tokio::task::spawn_blocking(move || daemon.stop()).await;
        // Not by returning: that would wait for whatever is still blocked on a
        // network or a process.
        std::process::exit(0);
    }

    async fn status(dir: &Path) -> Result<(), String> {
        let path = daemon::socket(dir);
        let stream = tokio::net::UnixStream::connect(&path).await
            .map_err(|e| format!("nothing answers on {} ({e})", path.display()))?;
        let me = Hello::client(cowork_core::version());
        let (client, _, core) = client::connect(stream, &me).await.map_err(|e| e.to_string())?;
        let answer = client.call("list_sessions", Value::Null).await.map_err(|e| e.to_string())?;
        let chats = client.call("list_conversations", Value::Null).await.map_err(|e| e.to_string())?;
        println!("cowork-deckd {} is running", core.version);
        let sessions = answer["sessions"].as_array().cloned().unwrap_or_default();
        for s in &sessions {
            let state = if s["exit"].is_null() { s["state"].as_str().unwrap_or("?") } else { "exited" };
            println!("  {:<13} {:<8} {}", state, s["kind"].as_str().unwrap_or("?"), s["cwd"].as_str().unwrap_or("?"));
        }
        // One that rests is on disk and loses nothing, so only the others matter here.
        let at_work = |c: &&Value| matches!(c["state"].as_str(), Some("working" | "waitingInput"));
        let chats: Vec<&Value> = chats.as_array().into_iter().flatten().filter(at_work).collect();
        for c in &chats {
            println!("  {:<13} {:<8} {}", c["state"].as_str().unwrap_or("?"), "chat", c["title"].as_str().unwrap_or("?"));
        }
        if sessions.is_empty() && chats.is_empty() {
            println!("  no sessions");
        }
        Ok(())
    }
}
