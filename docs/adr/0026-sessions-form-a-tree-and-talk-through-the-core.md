---
status: Proposed
date: 2026-12-19
deciders:
  - evgenykharetski
---

# ADR-0026 — Sessions form a tree, and talk to each other through the core

> Superseded in part by ADR-0035: children start without a plan being approved.

## Context

One piece of work often needs several agents, sometimes in different projects, on
different machines and from different vendors. Each runtime has its own answer
inside its own walls: subagents that only their parent can see, and messages that
only its own sessions can receive. #178 planned a way for a session to start
others, with each one a separate tile, and left their conversation to Claude
Code's own messaging.

## Decision

**A session may start other sessions and exchange messages with them, through
tools the core provides to every runtime.** The core records who started whom and
every message, so the tree and the conversation between agents are the same
whichever runtimes take part.

Two kinds of child are shown in one tree and never confused:

- A **spawned session** is independent. It has its own profile, workspace and
  worktree, may run on another host, and outlives its parent.
- A **subagent** belongs to the runtime that created it. The deck shows what that
  runtime reports and offers only the controls it supports.

**A message between sessions is marked as coming from a session, for the agent
that receives it and for the person reading.** It carries no authority: it cannot
answer an approval or widen permissions. A child never has more permission than
its parent, and approvals always go to a person.

**One agent works by default.** Each extra agent reads its context again and costs
more, so the main agent proposes others only where parts are independent. It shows a
plan: who does what, on which model, at what estimated cost. A person approves the
plan once, and going beyond it asks again. Subagents that only read need no plan.

The limits planned in #183 apply to the whole tree: depth, number of live agents,
and opt-in per workspace. A budget and a stop for the whole tree are added.

## Consequences

- A person can write to any session in the tree, from any other one.
- Messages across hosts need both daemons connected. One that cannot be delivered
  is held and shown as waiting, never dropped in silence.
- Stopping a parent asks what happens to its children, and names them.
- Agents answering each other can loop. The core caps unattended exchanges and
  then asks a person.
- The journal records a run with its tree, so cost adds up to what was asked for.

## Alternatives considered

**Each runtime's own messaging.** Rejected: a Claude session could not reach a
Codex one, and the deck would see neither side reliably.

**Only subagents.** Rejected: they cannot work in another project or machine, and
they end with their parent.
