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
    use cowork_core::daemon::{self, stdio, Daemon, Ear};
    use cowork_core::instance::{self, Held};
    use cowork_core::peer::{self, Peers, Reach, Ticket};
    use cowork_core::wire::client::{self, Client};
    use cowork_core::wire::message::Code;
    use cowork_core::wire::hello::Hello;
    use serde_json::Value;
    use std::path::{Path, PathBuf};
    use std::process::ExitCode;
    use tokio::signal::unix::{signal, SignalKind};

    const USAGE: &str = "\
Usage: cowork-deckd [--dir <config directory>] [<command>]

Runs the deck's core with no window. With a command, asks the one that is running.

  status [--on <machine id>]   what it is doing, which is worth knowing before
                               stopping it; --on asks another machine instead
  invite                       a code another machine can pair with this one by
  pair <ticket>                pair this machine with the one that showed <ticket>,
                               and keep it among the machines the window offers
  devices                      the machines paired with this one
  unpair <machine id>          take one off, and close what it has open
  forward <machine id> <port>  open a port of a paired machine on this one's
                               localhost, until stopped
  setup <ssh host>             put cowork-deckd on a machine in your SSH config,
                               keep it running there, and pair with it
  remove <machine id>          take it off a machine set up that way
  relay [set <url> | public | default]
                               the relay this machine goes through where it cannot
                               reach another directly; `set` reads the relay's
                               token from standard input
  servers [set | default]      your own relay and sync server; `set` reads the line
                               of `npm run servers` from standard input

  --dir <path>   the config directory, when it is not the app's own
  --version      the release this is
  --help         this";

    enum Command {
        Status(Option<String>),
        Invite,
        Pair(String),
        Devices,
        Unpair(String),
        Relay(Option<RelaySetting>),
        /// Set them, or take them back, or say what they are.
        Servers(Option<bool>),
        SetUp(String),
        Remove(String),
        Forward(String, String),
        Stdio(String, String),
        LetIn(String, String),
    }

    enum RelaySetting {
        Set(String),
        Public,
        Default,
    }

    enum Wanted {
        Run(PathBuf, bool),
        Ask(PathBuf, Command),
        Say(String),
    }

    fn wanted(args: impl Iterator<Item = String>) -> Result<Wanted, String> {
        let (mut dir, mut command, mut on, mut for_app) = (None, None, None, false);
        let mut args = args;
        let one = |what: &str, args: &mut dyn Iterator<Item = String>| args.next().ok_or(format!("{what} is missing"));
        while let Some(arg) = args.next() {
            let next = match arg.as_str() {
                "--help" | "-h" => return Ok(Wanted::Say(USAGE.into())),
                "--version" | "-V" => return Ok(Wanted::Say(format!("cowork-deckd {}", cowork_core::version()))),
                "--dir" => {
                    dir = Some(PathBuf::from(one("--dir's path", &mut args)?));
                    continue;
                }
                "--on" => {
                    on = Some(one("--on's machine id", &mut args)?);
                    continue;
                }
                // Not in the usage: it says that the app may replace this one.
                "--for-app" => {
                    for_app = true;
                    continue;
                }
                // Nor these two: another machine runs them, over ssh, to be paired with
                // this one and to reach it.
                "--let-in" => Command::LetIn(one("the machine id", &mut args)?, one("its name", &mut args)?),
                "--stdio" => Command::Stdio(one("this machine's id", &mut args)?, one("the machine id", &mut args)?),
                "status" => Command::Status(None),
                "invite" => Command::Invite,
                "pair" => Command::Pair(one("the ticket", &mut args)?),
                "devices" => Command::Devices,
                "unpair" => Command::Unpair(one("the machine id", &mut args)?),
                "setup" => Command::SetUp(one("the SSH host", &mut args)?),
                "forward" => Command::Forward(one("the machine id", &mut args)?, one("the port", &mut args)?),
                "remove" => Command::Remove(one("the machine id", &mut args)?),
                "relay" => Command::Relay(match args.next().as_deref() {
                    None => None,
                    Some("set") => Some(RelaySetting::Set(one("the relay's address", &mut args)?)),
                    Some("public") => Some(RelaySetting::Public),
                    Some("default") => Some(RelaySetting::Default),
                    Some(other) => return Err(format!("`relay {other}` is not something this knows\n\n{USAGE}")),
                }),
                "servers" => Command::Servers(match args.next().as_deref() {
                    None => None,
                    Some("set") => Some(true),
                    Some("default") => Some(false),
                    Some(other) => return Err(format!("`servers {other}` is not something this knows\n\n{USAGE}")),
                }),
                other => return Err(format!("`{other}` is not something this knows\n\n{USAGE}")),
            };
            if command.replace(next).is_some() {
                return Err(format!("one command at a time\n\n{USAGE}"));
            }
        }
        let command = match (command, on) {
            (Some(Command::Status(_)), on) => Some(Command::Status(on)),
            (_, Some(_)) => return Err("--on goes with status".into()),
            (command, None) => command,
        };
        if dir.is_none() {
            cowork_core::moved::take_over();
        }
        let dir = dir.or_else(cowork_core::config_dir)
            .ok_or("there is no home directory to find the configuration in; say where with --dir")?;
        Ok(match command {
            Some(command) => Wanted::Ask(dir, command),
            None => Wanted::Run(dir, for_app),
        })
    }

    pub fn main() -> ExitCode {
        let runtime = || tokio::runtime::Runtime::new().map_err(|e| format!("could not start ({e})"));
        let done = wanted(std::env::args().skip(1)).and_then(|w| match w {
            Wanted::Say(text) => {
                println!("{text}");
                Ok(())
            }
            Wanted::Ask(dir, command) => runtime()?.block_on(ask(&dir, command)),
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
        // A window asks whether the directory is taken by taking it for an instant
        // (`daemon::local`), and a daemon it started a moment before may be just then
        // making its own claim. A holder that is really there holds on; one that
        // only looked lets go again.
        let mut held = instance::hold(&dir);
        for _ in 0..20 {
            if !matches!(held, Ok(Held::Theirs)) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            held = instance::hold(&dir);
        }
        match held {
            Ok(Held::Ours) => {}
            Ok(Held::Theirs) => {
                return Err(format!("{} is in use, by the app or by another cowork-deckd", dir.display()));
            }
            Err(e) => return Err(format!("could not claim {} ({e})", dir.display())),
        }
        let path = daemon::socket(&dir);
        let listener = daemon::listen(&dir).map_err(|e| format!("could not listen on {} ({e})", path.display()))?;

        let (ear, due) = Ear::new();
        let dir_of_peers = dir.clone();
        let core = cowork_core::boot::start(dir, ear.clone()).await;
        let daemon = Daemon::new(core, ear, for_app);
        let launching = daemon.clone();
        std::thread::spawn(move || launching.launch_due(due));
        daemon.tell_when_alone(daemon::notices::show);
        daemon.tell_phones();
        daemon.remind(daemon::notices::show);
        daemon.keep_in_step();
        tokio::spawn(daemon.clone().serve(listener));
        let peers = match Peers::open(&dir_of_peers, Reach::Host) {
            Ok(peers) => {
                daemon.open_to(peers.clone());
                Some(peers)
            }
            Err(e) => {
                eprintln!("warning: other machines cannot connect ({e})");
                None
            }
        };
        println!("cowork-deckd {} is listening on {}", cowork_core::version(), path.display());

        tokio::select! {
            _ = stop.recv() => {}
            _ = interrupt.recv() => {}
            _ = daemon.asked_to_leave() => {}
        }
        println!("stopping, and ending every session");
        if let Some(peers) = &peers {
            peers.leave().await;
        }
        let _ = std::fs::remove_file(&path);
        daemon.close_browsers().await;
        let next = daemon.next();
        let _ = tokio::task::spawn_blocking(move || daemon.stop()).await;
        if let Some(next) = next {
            use std::os::unix::process::CommandExt;
            // The same process, so whoever keeps this one running sees no end of it.
            let why = std::process::Command::new(&next).args(std::env::args_os().skip(1)).exec();
            eprintln!("cowork-deckd: {} did not start ({why})", next.display());
            // As a failure, which a service manager starts anew.
            std::process::exit(1);
        }
        // Not by returning: that would wait for whatever is still blocked on a
        // network or a process.
        std::process::exit(0);
    }

    /// A client of the daemon of `dir`.
    async fn here(dir: &Path) -> Result<(Client, Hello), String> {
        let path = daemon::socket(dir);
        let stream = tokio::net::UnixStream::connect(&path).await
            .map_err(|e| format!("nothing answers on {} ({e})", path.display()))?;
        let (client, _, core) = client::connect(stream, &Hello::client(cowork_core::version())).await.map_err(|e| e.to_string())?;
        Ok((client, core))
    }

    /// What the daemon running here answers `method`. The network is its: a second endpoint
    /// with this machine's key would push it off the relay. None when none runs, or one
    /// from before it could be asked.
    async fn through_ours(dir: &Path, method: &'static str, params: Value) -> Option<Result<(Client, Value), String>> {
        let (client, _) = here(dir).await.ok()?;
        match client.call(method, params).await {
            Err(e) if e.code == Code::UnknownMethod => None,
            said => Some(said.map(|v| (client, v)).map_err(|e| e.message)),
        }
    }

    fn reached(machine: &str, way: &str) {
        println!("reached {machine} {}", match way {
            "direct" => "directly",
            "ssh" => "over SSH, as the peer connection did not get there",
            _ => "through a relay",
        });
    }

    async fn ask(dir: &Path, command: Command) -> Result<(), String> {
        let call = |client: Client, method: &'static str, params: Value| async move {
            client.call(method, params).await.map_err(|e| e.message)
        };
        match command {
            Command::Status(None) => {
                let (client, core) = here(dir).await?;
                status(client, core).await
            }
            Command::Status(Some(id)) => {
                let host = id.parse::<iroh::EndpointId>().map_err(|_| format!("`{id}` is not a machine's id"))?;
                if let Some(opened) = through_ours(dir, "open_way", serde_json::json!({ "machine": id })).await {
                    let (ours, opened) = opened?;
                    if let Some(said) = opened["refused"].as_str() {
                        return Err(said.into());
                    }
                    let stream = tokio::net::UnixStream::connect(opened["socket"].as_str().unwrap_or_default()).await.map_err(|e| e.to_string())?;
                    let greeted = client::connect(stream, &Hello::client(cowork_core::version())).await;
                    let look = serde_json::json!({ "way": opened["way"], "ended": greeted.is_err() });
                    let looked = ours.call("look_at_way", look).await.unwrap_or_default();
                    let (client, _, core) = greeted.map_err(|e| looked["refused"].as_str().map_or_else(|| e.to_string(), String::from))?;
                    reached(&host.fmt_short().to_string(), looked["way"].as_str().unwrap_or("relayed"));
                    return status(client, core).await;
                }
                let caller = peer::Caller::open(dir, Reach::Client).map_err(|e| format!("this machine cannot reach others ({e})"))?;
                let to = caller.attach(host, &Hello::client(cowork_core::version())).await?;
                reached(&host.fmt_short().to_string(), match to.link.way() {
                    peer::Way::Direct => "direct",
                    peer::Way::Relayed => "relayed",
                    peer::Way::Ssh => "ssh",
                });
                status(to.client, to.core).await
            }
            Command::Invite => {
                let invitation = call(here(dir).await?.0, "pair_device", Value::Null).await?;
                println!("Pair another machine with this one by running, on it:\n");
                println!("  cowork-deckd pair {}\n", invitation["ticket"].as_str().unwrap_or("?"));
                println!("The code is {} and is good once, for {} minutes.", invitation["code"].as_str().unwrap_or("?"),
                    invitation["expiresInS"].as_u64().unwrap_or(600) / 60);
                println!("A machine paired with it can do here all that you can: run commands, read and change files.");
                Ok(())
            }
            Command::Pair(ticket) => {
                // Checked here, so that a mistyped one is said before a daemon is asked.
                let parsed: Ticket = ticket.parse()?;
                let host = call(here(dir).await?.0, "pair_with", serde_json::json!({ "ticket": ticket })).await?;
                println!("Paired with {}. Reach it with: cowork-deckd status --on {}", host["name"].as_str().unwrap_or("it"), parsed.host);
                Ok(())
            }
            Command::Devices => {
                let devices = call(here(dir).await?.0, "list_devices", Value::Null).await?;
                let devices = devices.as_array().cloned().unwrap_or_default();
                if devices.is_empty() {
                    println!("No machine is paired with this one.");
                }
                for d in devices {
                    println!("{}  {}", d["id"].as_str().unwrap_or("?"), d["name"].as_str().unwrap_or("?"));
                }
                Ok(())
            }
            Command::Relay(setting) => relay(dir, setting),
            Command::Servers(set) => servers(dir, set),
            Command::LetIn(id, name) => {
                let said = call(here(dir).await?.0, "let_device_in", serde_json::json!({ "id": id, "name": name })).await?;
                println!("{said}");
                Ok(())
            }
            Command::Stdio(me, device) => {
                let done = stdio::carry(dir, &me, &device, tokio::io::stdin(), tokio::io::stdout()).await;
                if let Err(why) = &done {
                    eprintln!("cowork-deckd: {why}");
                }
                // Not by returning, which waits for a read of standard input to end.
                std::process::exit(match done {
                    Ok(()) => 0,
                    Err(stdio::No::NotPaired) => stdio::NOT_PAIRED.into(),
                    Err(stdio::No::Other(_)) => 1,
                });
            }
            Command::SetUp(host) => {
                let client = here(dir).await?.0;
                let look = call(client.clone(), "look_over_ssh", serde_json::json!({ "host": host })).await?;
                let key = match look["key"].as_str() {
                    None => None,
                    Some(key) => {
                        println!("{host} is not among your known hosts. It shows this key:\n\n  {key}\n");
                        println!("Check it with whoever runs {host}. Type yes if it is the one.");
                        let mut said = String::new();
                        std::io::stdin().read_line(&mut said).map_err(|e| format!("could not read the answer ({e})"))?;
                        if said.trim() != "yes" {
                            return Err("nothing was changed".into());
                        }
                        Some(key.to_string())
                    }
                };
                println!("Setting up {host}; this takes up to a minute.");
                let done = call(client, "set_up_over_ssh", serde_json::json!({ "host": host, "key": key })).await?;
                let machine = &done["machine"];
                println!("{host} runs cowork-deckd and is paired as {}. Reach it with: cowork-deckd status --on {}",
                    machine["name"].as_str().unwrap_or("?"), machine["id"].as_str().unwrap_or("?"));
                if let Some(note) = done["note"].as_str() {
                    println!("{note}");
                }
                Ok(())
            }
            Command::Forward(id, port) => {
                let host = id.parse::<iroh::EndpointId>().map_err(|_| format!("`{id}` is not a machine's id"))?;
                let port: u16 = port.parse().map_err(|_| format!("`{port}` is not a port"))?;
                let to = serde_json::json!({ "machine": id, "port": port });
                if let Some(opened) = through_ours(dir, "open_port", to.clone()).await {
                    // Open for as long as this client is there.
                    let (ours, local) = opened?;
                    println!("Port {port} of {} is on http://localhost:{local} here, until this is stopped.", host.fmt_short());
                    let mut look = tokio::time::interval(std::time::Duration::from_secs(5));
                    loop {
                        tokio::select! {
                            _ = tokio::signal::ctrl_c() => std::process::exit(0),
                            // One that is open is only named again.
                            _ = look.tick() => if ours.call("open_port", to.clone()).await.ok() != Some(local.clone()) {
                                return Err("the machine has gone, and the port with it".into());
                            },
                        }
                    }
                }
                let caller = peer::Caller::open(dir, Reach::Client).map_err(|e| format!("this machine cannot reach others ({e})"))?;
                let forward = caller.forward(host, port).await?;
                println!("Port {port} of {} is on http://localhost:{} here, until this is stopped.", host.fmt_short(), forward.local);
                let mut look = tokio::time::interval(std::time::Duration::from_secs(1));
                loop {
                    tokio::select! {
                        _ = tokio::signal::ctrl_c() => std::process::exit(0),
                        _ = look.tick() => if forward.ended() {
                            eprintln!("cowork-deckd: the machine has gone, and the port with it");
                            // Not by returning, which waits for the endpoint to give up on it.
                            std::process::exit(1);
                        },
                    }
                }
            }
            Command::Remove(id) => {
                let said = call(here(dir).await?.0, "remove_over_ssh", serde_json::json!({ "id": id })).await?;
                println!("{}", said.as_str().unwrap_or("Done."));
                Ok(())
            }
            Command::Unpair(id) => {
                let was = call(here(dir).await?.0, "revoke_device", serde_json::json!({ "id": id })).await?;
                println!("{}", if was == Value::Bool(true) { "Unpaired, and its connections are closed." } else { "No machine with that id is paired." });
                Ok(())
            }
        }
    }

    /// Which relay is used, or a new one. Read by the daemon and the window when
    /// they start, so a change is not asked of the one running.
    fn relay(dir: &Path, setting: Option<RelaySetting>) -> Result<(), String> {
        use peer::relay::{self, Choice, Relay};
        let failed = |e: std::io::Error| format!("could not change the relay ({e})");
        let choice = match setting {
            None => {
                let choice = relay::choice(dir).map_err(|e| e.to_string())?;
                println!("{}", match (&choice, relay::built_in()) {
                    (Choice::Ours(r), _) => format!("Through {}, set here.", r.url),
                    (Choice::Public, _) => "Through iroh's public relays, set here.".into(),
                    (Choice::BuiltIn, Some(r)) => format!("Through {}, which this release was built with.", r.url),
                    (Choice::BuiltIn, None) => "Through iroh's public relays: this release was built with no relay of its own.".into(),
                });
                return Ok(());
            }
            Some(RelaySetting::Set(url)) => {
                let mut token = String::new();
                std::io::stdin().read_line(&mut token).map_err(|e| format!("could not read the token ({e})"))?;
                Choice::Ours(Relay::new(&url, &token)?)
            }
            Some(RelaySetting::Public) => Choice::Public,
            Some(RelaySetting::Default) => Choice::BuiltIn,
        };
        relay::choose(dir, &choice).map_err(failed)?;
        println!("Done. It is used from the next start of cowork-deckd and the app.");
        println!("A machine paired with this one before knows the old relay: pair it again, with a new code.");
        Ok(())
    }

    /// The same for both servers at once.
    fn servers(dir: &Path, set: Option<bool>) -> Result<(), String> {
        use cowork_core::servers;
        let Some(set) = set else {
            println!("{}", serde_json::to_string_pretty(&servers::shown(dir)?).map_err(|e| e.to_string())?);
            return Ok(());
        };
        let mut line = String::new();
        if set {
            std::io::stdin().read_line(&mut line).map_err(|e| format!("could not read the line ({e})"))?;
        }
        if servers::save(dir, set.then_some(line.as_str()))? {
            println!("Done. The relay is used from the next start of cowork-deckd. Pair your phone again after it.");
        } else {
            println!("Done.");
        }
        Ok(())
    }

    async fn status(client: Client, core: Hello) -> Result<(), String> {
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
