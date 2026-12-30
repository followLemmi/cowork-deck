---
status: Accepted
date: 2026-12-30
deciders:
  - evgenykharetski
---

# ADR-0039 — No machine is switched to

Amends ADR-0034, where opening something of a machine made it the one that is looked at.

## Context

The sidebar already listed the sessions of every machine. Under it there was still one machine that was looked at:
the pages at the top, Settings and the open tabs were of that one, and opening a session elsewhere changed all of
them without saying so. A person had to remember which machine they were on to know what a page was about. Trackers
were connected on each machine again, though the account is the same person's, and an issue could only be given to
a session of the machine it was read on.

## Decision

**What is opened knows its machine.** A tab holds the machine beside the place, so sessions of two machines are
open side by side, and nothing else changes when one is opened.

**What is a person's own is of the machine the window is on:** the overview, the work, favourites and plans, sync,
the machines, Settings. The overview reads all machines.

**What is a machine's is reached through the machine.** Its name in the sidebar leads to its page, where its models,
memory and projects are set. A project's name leads to the project's page.

**A page that can only be of one machine says which.** Agents, resources, automations, memory and pull requests have
the machines at their top, to choose from. With one machine nothing of this is shown.

**A tracker is connected once.** An issue is read where the person is signed in, and what it says is carried to the
session as a file, on whichever machine that session is.

## Consequences

- The token of a tracker does not leave the machine it was given to. An agent elsewhere has the text of its issue,
  and cannot move the issue or read others, unless its machine is connected as well. Lending an account to another
  machine is another decision.
- Each machine's part of the window keeps its own connection, files and links, so one that stops answering takes
  only its own tabs with it.
- A machine is no longer something a phone switches to either: its trail of pages remembers the machine of each.
- A phone has no machine for a person's own things to be on. It takes them from the first one it finds a tracker or
  favourites on, remembers that one, and lets the person choose another in Settings.
