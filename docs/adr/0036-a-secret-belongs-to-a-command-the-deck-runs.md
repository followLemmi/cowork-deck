---
status: Accepted
date: 2026-12-29
deciders:
  - evgenykharetski
---

# ADR-0036 — A secret belongs to a command the deck runs, not to a session

Settles #411. Follows [ADR-0001](0001-store-credentials-for-providers-without-a-credential-manager.md) for where a secret
is kept, and the reasons of [ADR-0002](0002-the-app-process-uses-the-credentials-sessions-go-through-a-sidecar.md)
for who uses it.

## Context

A project's commands need values that git does not carry: the address of a database, a key for a staging service. What
was asked for is that they reach the work as environment variables, without the session seeing them, and that two
working copies may have different ones.

A process reads its own environment. A session given a variable can print it, on purpose or in passing, and what it
prints is in the transcript. So "in the session's environment, but not seen by it" cannot be built.

Three things can:

- **Give them to the session anyway.** The value is not in the prompt or the repository, but one `env` puts it in the
  transcript.
- **Have the session ask the deck to act**, as ADR-0002 has it. That suits a post or an issue. An address of a database
  is not an action, it is a string a program needs.
- **Have the deck run the command**, with the values in the environment of that command alone.

## Decision

**A secret goes to the commands the deck runs itself, and to nothing else.** These are the setup of a new working copy
and the project's actions, which are commands a person has written down. An agent's own environment has none of them.

**An agent runs an action by its name**, with `run_action`, in the folder it works in. It says which one and nothing
more: no command, no arguments, no variables. It is told the names of the variables, since it writes the code that reads
them, and never a value.

**What a command prints is searched for the values before anybody reads it**, and each is replaced by dots. This holds
for what an agent is given, for the project's page and for what is written down. A value shorter than four characters
is not accepted, because hiding it would hide half of the output.

**The value is kept in the system's keychain**, or, where there is none, in a file only its owner can read, and the page
says which. The file beside it has the name of the variable and where it applies, and never the value.

**A secret is a project's, and a working copy may have its own in its place.** One whose copy is gone stays listed as
such until it is removed: silently losing something a person typed is worse than a line they have to delete.

**Nothing of it leaves the machine.** The sync carries only files it names (ADR-0032), and these are not named, which a
test holds. A person's other machine is given its own.

**A value that is written is never read back**: there is no way to show or copy it, in the page or in the protocol.
Whoever lost it replaces it.

**A command whose secret cannot be read does not run.** It says why, rather than run without and fail in its own words.

## What this does not protect from

An agent at work runs any command as the person's own user. It can change the script an action starts so that it sends
the value somewhere, read the environment of a running command, or ask the keychain itself. Dots do not hide a value
that a program printed in another form, such as base64. So this is no barrier against an agent that means harm, and the
page does not claim one. It keeps a secret out of prompts, transcripts, records, repositories and synced files, which is
where secrets end up by accident.

## Consequences

- A server that is to go on running is not an action, which ends. Its secrets are still in a file such as `.env`, which
  the recipe copies.
- A check that needs a secret is saved as an action, and the agent runs it as one.
- `jira/keep.rs` becomes `keep.rs`, one store for both, rather than a second one.
- Secrets in the terminal a person opens, and values that travel to another machine, are left out until somebody needs them.
