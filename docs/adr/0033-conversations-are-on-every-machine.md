---
status: Accepted
date: 2026-12-29
deciders:
  - evgenykharetski
---

# ADR-0033 — A conversation is on every machine, and is written by one

## Context

[ADR-0032](0032-each-person-has-a-vault-on-cloudflare.md) left conversations on the machine they were held on.
A person who changes from one computer to another wants above all to go on with what they were talking about,
and [reaching the other machine](0023-machines-reach-each-other-by-key.md) needs it to be on.

A conversation is not like the files that travel already. It grows all day, two versions of it cannot be merged
into something that was ever said, and the runtime keeps a record of its own that no other runtime reads and
whose form is not ours.

## Decision

**Every conversation of a project that is shared travels through the vault, whole and sealed like the rest.**
One about no project travels where all projects do.

**It is written by the machine it is held on, and by no other.** The others have a copy they only read. So
there is nothing to merge and no conflict.

**Writing in a copy goes on with it here.** That makes a new conversation, which begins with everything that
was said and remembers what it came from. The first one is not touched. It is not listed any more, on any
machine, until somebody writes in it again; then there are two, which is what happened.

**The agent is told what was said, not given the other runtime's record.** It gets the words of both sides and
which tools were used, the beginning and as much of the end as fits in 120,000 characters. What the tools gave
back is left out, since the files may be different here, and it can look again. So a conversation begun in one
runtime goes on in another, by the rules this machine has for the project.

**A task goes on as a chat.** Its changes are in a copy of the project on its own machine, and code does not
travel. The person can make a task of the chat.

A conversation is sent in pieces of about 200 KB, so that what was said long ago is not sent each time, and a
long text is packed before it is sealed. It is sent when a turn ends, and once a minute while one goes on.

## Consequences

- The vault holds what agents read and printed, which may include code and secrets that were on the screen. It
  is encrypted as all of it is, and this makes the outside review (#590) matter more.
- What can be done about a vault that is full is not decided. The files go first and the newest conversations
  next, so it is the old ones that stay behind, and the page about the sync says so.
- Files attached to a message stay on the machine they were sent from. Their names are shown.
- A conversation is deleted where it is held, and then goes everywhere.
- Going on costs what the agent reads anew, about as much as resuming after its cache has expired.

## Alternatives considered

**Send the runtime's own record and resume from it.** Nothing would be left out. Rejected: it belongs to one
runtime and one path, its form changes with every release, and it is many times larger.

**Take the conversation over, so that there is only ever one.** Rejected: the machine that has it may be off
with something unsent, and then either both write or one is told no.

**Keep them on their machine and open that one from afar.** It works already, and only while that machine is
on. It stays the way to work on a task from another machine.
