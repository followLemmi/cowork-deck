---
status: Accepted
date: 2026-12-30
deciders:
  - evgenykharetski
---

# ADR-0040 — Each machine updates itself when asked

## Context

A person with several machines had to go to each one to update the deck, and to each one again for Claude Code and
Codex (#794). A machine set up as a service was updated by copying files by hand. The window is often not of the same
kind as the machine it reaches, and a machine may be reached only through a relay, so sending it a program is slow
or impossible.

Updating a daemon ends what its agents do at that moment, and one that does not start again cannot be reached to be
repaired.

## Decision

**The machine that is asked does the work.** It looks up the newest release, downloads it and puts it in place. The
window only asks and shows how far it is.

**Only a release of the project's is taken, and only a newer one.** The daemon checks the signature with the key the
window's updater uses. The signature also says which version it is, so an old release cannot be passed off as a new
one. Whoever may ask can run commands on that machine anyway, so asking needs no right of its own.

**It is tried before anything is given up for it.** The new program has to start and say its version on that machine.
Everything is unpacked beside the old programs, so that putting it in place is a rename.

**It waits until nobody works.** A person can say that it is not to wait.

**The daemon becomes the new one with `exec`.** The process stays the same, so it does not matter whether systemd,
launchd, the app or a person started it.

**The newer side stays.** A window that is older than its daemon does not put its own back in place, and the daemon
does not make way for an older window. The app follows by itself where that needs neither a person nor a password.

**An agent is updated by its own command.** `claude update` and `codex update` know how they were installed. The deck
only runs them, and says so when the version is the same afterwards.

## Consequences

- A release has to be able to talk to the one before it, since the machines are never all updated at the same moment.
- A daemon in a place that belongs to the system, such as `/usr/bin`, cannot be replaced this way and says so.
- An open terminal holds an update back, as an agent at work does. The person sees that and can start it at once.
- A release before 0.8 has to be updated by hand once. There is a script for it.
- What is newest among the agents is read from the npm registry, which hears of nothing but the question.
