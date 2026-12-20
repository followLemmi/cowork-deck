//! Bringing a core to life over a config directory, in the one order that works.
//!
//! `Core::new` starts nothing. This starts everything that belongs to a core
//! whoever is over it, and both programs go through it: the app puts windows
//! over what comes back, the daemon puts a socket.

use crate::core::{sessions::report_state, Core, Host};
use crate::events::Events;
use crate::{helpers, instance, listener, memory, run_journal, scheduler, store, usage};
use std::path::PathBuf;
use std::sync::Arc;

/// Start a core over `dir`, reporting to `events`.
///
/// Call it once in a process, and only while holding `dir` (`instance::hold`):
/// it closes the runs and jobs a crash left open, which is sound only when no
/// other process can have one open.
///
/// Schedules wait for `Core::scheduler_ready`, so that the first of them is not
/// announced before anybody can hear it.
pub async fn start(dir: PathBuf, events: Events) -> Arc<Core> {
    // A scheduled scenario runs only in the workspace it is pinned to (#249).
    // Schedules written before that rule may have no pin, so they acquire the
    // stored active workspace — the very one the old fallback would have picked
    // on this machine — before anything reads `skills.json`: the scheduler's
    // first catch-up tick is one of those readers, and a schedule owed a run must
    // not miss it over a pin the migration was going to give it a moment later.
    scheduler::migrate_pins(&store::Store::new(dir.clone()));

    // Before the listener, and long before anybody can launch anything: a hook or
    // a PTY exit arriving with the journal unwired would be a run nobody recorded.
    // `sweep_and_compact` then closes whatever a crash left open — nothing has a
    // live PTY behind it at this point, so every record still `running` is one of
    // those.
    run_journal::init(dir.clone(), events.clone());
    run_journal::sweep_and_compact();

    // Same reasoning one line up, for the same kind of fact: a limit observed
    // before the last quit has to be back before the first snapshot is asked for,
    // or the block opens saying "unknown" about something already known. Records
    // whose reset has passed are dropped on the way in.
    usage::observed::restore(dir.clone(), chrono::Utc::now().timestamp_millis());

    // And once more for the same reason, about the queue that carries the memory
    // of a closed session. `recover_wrapup_queue` puts back whatever a crash left
    // mid-job — sound only here, before anybody can close a session, because
    // nothing has a job in flight at this point and so every `running` job on disk
    // is one of those.
    memory::init(dir.clone(), events.clone());
    memory::recover_wrapup_queue();
    // And then drain it, on a thread of its own: #35 is explicit that memory stays
    // off the session launch path, and a summary is worth none of that delay.
    memory::spawn_drain();
    // And bring the index up to date with whatever is already on disk — notes this
    // machine wrote before the last quit, and notes that arrived from another one.
    // Its own thread, guarded against overlapping the drain's own reindex.
    memory::spawn_reindex();

    // A bind that fails is not fatal, and used to be (#463): a firewall or a
    // security product that forbids a loopback listener took everything down on a
    // machine where every terminal would have worked. Port 0 is the "no listener"
    // value, and it degrades along a path that already exists — the reporter's
    // `TcpStream::connect` to port 0 fails at once and it exits quietly, so a
    // session's state stays `idle` while the terminal under it is unaffected. That
    // is the graceful degradation the README documents, reached by one more route.
    let heard = events.clone();
    let port = listener::start_listener(move |session, state| {
        report_state(&*heard, session, state);
    })
    .await
    .unwrap_or_else(|e| {
        eprintln!(
            "warning: could not listen on 127.0.0.1 ({e}). Sessions will run, but nothing \
             will report their state: every one will read `idle`, notifications and the \
             waiting count will stay empty, and a session will not be handed what memory \
             has on its prompt.",
        );
        0
    });
    // And now the guard can say where to knock. Until this line the claim on the
    // config directory names a pid and nothing else, so a second launch in the
    // meantime exits without focusing anything — which is a launch that quietly
    // does nothing, not a second app.
    instance::publish_port(&dir, port);

    let core = Arc::new(Core::new(
        dir.clone(),
        events.clone(),
        Host {
            listener_port: port,
            reporter_path: helpers::path("cowork_report").to_string_lossy().to_string(),
            task_bin_path: helpers::path("cowork_task").to_string_lossy().to_string(),
        },
    ));
    tokio::spawn(scheduler::run(events, dir, core.scheduler_ready.clone()));
    core
}
