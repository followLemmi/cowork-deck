---
status: Proposed
date: 2026-12-19
deciders:
  - evgenykharetski
---

# ADR-0028 — The deck protects the host from its agents

## Context

Several subagents have each started the same test suite, or their own containers, and
frozen the machine they shared. Asking them not to does not work: no agent sees what
the others are doing. Only the core sees them all.

## Decision

**The core decides when a heavy command runs.** Test runs, builds and containers go
through one queue per host, one at a time by default. A command is heavy if the
project's recipe or a built-in list says so. The person sees what is running and
what waits.

- Subagents may not run heavy commands. The main agent or the core does, and a check
  already done on the same files is not repeated.
- A host has a limit on agents at work: three that change code, four that only read.
- Agents share at most 75% of memory and yield the processor to the person. New work
  waits when memory is short.
- Containers start from the recipe or with approval, carry limits of their own and
  are removed with the task.

All numbers are settings of the host.

## Consequences

- Both runtimes let a hook see a command before it runs. A hook has a time limit, so
  a long wait needs care: a command that times out of the queue must be refused, not
  let through.
- On Linux the memory limit is a systemd user scope, which needs no administrator.
  Containers belong to the Docker daemon, so their limits are set separately.
- macOS has no equivalent limit. There the queue and pausing are all there is, and
  the interface says so.
- A heavy command hidden in a script is missed by the queue and met by the memory
  limit.
- Waiting agents hold their place in a conversation, which costs time but no tokens.

## Alternatives considered

**Instructions in the prompt.** Rejected: it is what failed.

**A container for every agent.** Stronger isolation, but it makes Docker a
requirement and every project's setup harder. Possible later as a recipe option.
