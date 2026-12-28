---
status: Accepted
date: 2026-12-29
deciders:
  - evgenykharetski
---

# ADR-0034 — Work stays on its machine, and is reached from any device

## Context

A person may have a computer of their own and one of their employer, both left on. They want to work on either
from wherever they are, also from a phone, and to keep the two apart: the code, the accounts and the
conversations of the job stay on the job's computer.

Two ways to that were built. [Machines reach each other](0023-machines-reach-each-other-by-key.md), and a
session runs where its project is. [The sync](0032-each-person-has-a-vault-on-cloudflare.md) copies projects
and, since [ADR-0033](0033-conversations-are-on-every-machine.md), conversations. The sync offered to
copy everything, which mixes what is to be kept apart.

## Decision

**Reaching the machine is the way to work, and a copy is an addition.** A session, its files, its accounts and
its limits are the machine's own. A device that looks at it is a window and keeps nothing of it.

**The sync shares nothing until a project is chosen.** What is of no project, which is the plans, and the
automations and chats about none, goes only between machines that were both told to share all they have. A
machine that is let in never takes that choice over from the one that let it in.

**The window shows all machines at once.** The sessions of every machine it reaches are in one list, each
marked with where it is, and the list can be narrowed to one machine. What is new begins on the machine that
has the project.

**A phone is a client like the window.** It runs `src/next` in the browser, is paired by a code shown on the
machine, and talks to the machine through the relay, which cannot read it. There is no app in a store. This part
waits for a prototype, which has to show that a phone's browser keeps such a connection, comes back after sleep,
and can keep its key.

## Consequences

- A machine that is off cannot be worked on. Only what was chosen for the sync can be read then.
- A paired device can do on the machine all that its owner can. Whether an employer allows that is for
  the person to find out, and the app says so when a device is paired.
- A lesson of a project that was removed from a machine still names it, and is not held back.
- Turning "all" off does not call back what other machines already have.
- Whoever serves the page a phone runs could change it to read the phone's key. The prototype has to
  say how that is limited before this is given to anybody else.

## Alternatives considered

**Copy everything and work anywhere.** It works while a machine is off. Rejected as the main way: it puts an
employer's work on a private computer, and code and accounts would have to follow.

**Two vaults, one for work and one for oneself.** It keeps them apart as well. Rejected: the person would
have to think about which one everything belongs to, and reaching the machine needs no copy at all.

**A native app for the phone.** Notifications are surer. Rejected for now: a second interface to keep, and stores
to be admitted to, for one person and a few friends.
