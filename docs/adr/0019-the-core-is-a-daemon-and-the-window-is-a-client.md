---
status: Proposed
date: 2026-12-19
deciders:
  - evgenykharetski
---

# ADR-0019 — The core is a daemon, and the window is one of its clients

## Context

Sessions are children of the app process, and the scheduler only fires while the
window is open. The remote epic (#273) needs the opposite: sessions that outlive
whoever is watching them. It reaches a headless daemon (#299) only in its last
phase, after a stdio server started by the app.

The deck is also becoming a multi-agent product with a new interface. Forking
T3 Code, which is MIT and already covers much of that ground, was on the table.

## Decision

**The deck keeps its own Rust core, and that core runs as `cowork-deckd` on every
machine, the local one included.** It owns PTYs, agent processes, the store, the
scheduler, worktrees, trackers, memory and the run journal. A window attaches to
it over the protocol of #280 and owns only what is local to a person: windows,
notifications, dialogs, the updater.

Closing a client never ends a session. Ending one is always an explicit act.

## Consequences

- Local and remote are one code path, so remote work cannot lag behind as a
  second implementation.
- #299 moves from the end of #273 to its beginning. `--serve-stdio` (#281)
  becomes a bridge to a running daemon rather than a core of its own.
- ADR-0012's lock is claimed by the daemon. Several windows may then attach to
  one config directory.
- Quitting the window no longer stops work, so the interface has to show that
  sessions are still running and offer a way to stop them all.
- The daemon and its clients are versioned separately, and #283's handshake
  becomes a permanent cost.

## Alternatives considered

**Fork T3 Code.** The shorter route to a working tool. Rejected because this is
meant to be a product of its own, and the core here already carries memory, the
run journal and per-workspace GitHub accounts. Individual ideas and MIT code may
still be borrowed, with attribution.

**Keep the core in the window and serve it only when remote.** Rejected: two
lifetimes for a session, and unattended runs still need an open window.
