---
status: Proposed
date: 2026-12-21
deciders:
  - evgenykharetski
---

# ADR-0029 — A discussion is planned into tasks, and a goal runs them one at a time

> Superseded in part by ADR-0035: a breakdown is not approved first.

## Context

ADR-0027 gives a person a chat, a task and a goal, and lets a chat become one task.
That is not how work is usually done. It goes in three steps: a discussion, then a
breakdown into several tasks, then the tasks done one after another. Midway, a person
also says "make a task for this" about something they noticed, in a chat or inside
another task, and expects to keep going with what they were doing.

Two things in ADR-0027 do not cover this. A chat turns into one task, not into a
goal with several. And a task is working, waiting, in review or done: a task that
exists but has not started yet has no state.

## Decision

**A chat sees everything a task would start from, and changes nothing.** Planning
needs more than code, so a chat reads:

- the project's code on any branch, and its history, as it does today;
- the workspace's tracker: issues, goals and their comments, through the deck's
  tools or, for GitHub, `gh` commands that only read the workspace's own
  repository, so that ADR-0025's scope holds;
- pull requests, their reviews and diffs, and the results of their checks;
- the project's memory and the web.

Its only way to change something is a draft the person turns into a goal or a task.
A comment, a label, or a move on the tracker is still asked for, as ADR-0025 says.
Nothing that writes a file, builds or runs tests is allowed, because a chat has no
working copy of its own to do it in.

**A chat can end in a plan.** The agent drafts the tasks in the conversation: a
title, what to build and when it is done, in order, with "after" links where one
task needs another merged. The person edits, removes and reorders them, then creates
them with one action. That makes a goal holding the tasks, and an issue for each in
the workspace's tracker, or tasks in the deck alone when the workspace has none.

**A created task is planned.** Planned joins working, waiting for a person, in
review and done. Nothing runs until a task leaves it.

**A goal runs its tasks one at a time.** The next planned task starts when the one
before it reaches review, or is merged when the next is linked to it with "after".
A person may start any planned task by hand. One goal never runs two tasks on its own
initiative, so a plan of ten does not spend limits ten times as fast.

**A task starts from its issue and a summary.** Its agent gets the issue text and a
short summary of the discussion that produced it, written once per plan by the cheap
model memory already uses. The transcript itself is not passed on.

**"Make a task for this" gives a card.** Asked in a chat or a task, the agent drafts
one task, and a card in the conversation offers to create it. Created, it is planned
and attached to the current goal if there is one. The conversation goes on; nothing
starts.

## Consequences

- The goal of ADR-0027 is no longer optional in practice: a plan always makes one.
  A goal in a tracker (#607) is the same goal read from outside.
- Creating the plan is one tracker change the person approved, as ADR-0025 asks.
  It is not asked again for each issue.
- The sidebar shows a goal's planned tasks in order, and the running one first.
- The summary costs one call to the cheap model per plan, not one per task.
- Removing a planned task closes its issue; it does not delete it.

## Alternatives considered

**The agent creates the tasks without a draft.** Faster, but a wrong breakdown is
then cleaned up in the tracker, where other people may already have seen it.

**All independent tasks start at once.** Quicker in wall time, and exactly the
growth in limit use the deck promised not to cause.

**The whole discussion is passed to every task.** More faithful, and paid again at
every start. What a task needs belongs in its issue; the summary covers the rest.
