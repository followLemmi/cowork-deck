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
machine, and talks to the machine through the relay, which cannot read it. There is no app in a store. A prototype
showed that this holds on iOS; what it found is below. The pages are laid out for a phone, not made narrower.

## What the prototype found

On an iPhone with iOS 27, against a machine behind a home router, on 29 December 2026 ([#717](https://github.com/followLemmi/cowork-deck/issues/717),
branch `prototype/phone`). Android was not tried.

- **The connection.** iroh in WebAssembly reaches a daemon through our relay, unchanged on the daemon's side.
  Pairing took 1.0 s and connecting 0.9 to 1.1 s. The module is 1.1 MB compressed. A browser has no direct way, so
  everything goes through the relay and counts towards its limits.
- **Coming back.** After 41 to 53 s out of sight the connection was gone, and was made again in about 1 s once the
  page was shown. After 15 s and less it had held. An answer written meanwhile was there whole, because a client reads
  the conversation anew and not what it missed. From the home network to the mobile one it went on. The page has to
  ask whether the line is alive when it is shown, and to begin with a new endpoint when it is not: an old one waits
  before it tries the relay again, once for 3.9 s.
- **The key** is in IndexedDB. A page on the home screen was granted lasting storage; one that stays in Safari
  loses what it stored after seven days without a visit. The two do not share storage, so pairing belongs to the
  page on the home screen. A code in the fragment of the address survives “Add to Home Screen”, and no
  server is sent it.
- **Notifications** reach a page on the home screen while it is closed, by Web Push. The machine encrypts them for the
  phone. Apple learns when, how long, from which address and for which phone, and not what they say.

## Notifications on a phone

**The phone gives each of its machines the address to push to and the key to sign with** ([#722](https://github.com/followLemmi/cowork-deck/issues/722)).
A page may be told by one sender only, and a phone may be paired with several machines, so the sender is the phone's and
not a machine's. Whoever has the two can put a message on that phone, and nothing more.

**A machine tells the phone while its person is at no client.** That a window is attached says nothing: it stays open on
a desk that was left. So each client says whether somebody is at it, which is one that is in front and was touched in
the last two minutes. What happens while somebody is there is held for four minutes, and told if they left meanwhile
without seeing to it.

**Whoever serves the page can take over what the phone may do**, by serving another one. Encryption does not help
against that. So the page is only static files on our own domain, with no script of anybody else and a policy that
forbids one; it is deployed by hand; and the phone can be taken off on the machine like any other device. A friend who
does not want to trust us with that serves the same files from a place of their own.

## Consequences

- A machine that is off cannot be worked on. Only what was chosen for the sync can be read then.
- A paired device can do on the machine all that its owner can. Whether an employer allows that is for
  the person to find out, and the app says so when a device is paired.
- A lesson of a project that was removed from a machine still names it, and is not held back.
- Turning "all" off does not call back what other machines already have.
- Whoever serves the page a phone runs is trusted with the machines it is paired with, as above.
- The address of the page cannot change without pairing every phone again, since the key belongs to the address.

## Alternatives considered

**Copy everything and work anywhere.** It works while a machine is off. Rejected as the main way: it puts an
employer's work on a private computer, and code and accounts would have to follow.

**Two vaults, one for work and one for oneself.** It keeps them apart as well. Rejected: the person would
have to think about which one everything belongs to, and reaching the machine needs no copy at all.

**A native app for the phone.** Notifications are surer. Rejected for now: a second interface to keep, and stores
to be admitted to, for one person and a few friends.
