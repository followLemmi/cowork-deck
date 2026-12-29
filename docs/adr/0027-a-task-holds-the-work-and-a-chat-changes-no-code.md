---
status: Proposed
date: 2026-12-19
deciders:
  - evgenykharetski
---

# ADR-0027 — A task holds the work, and a chat changes no code

> Superseded in part by ADR-0035: a session is neither chat nor task.

## Context

A session is one conversation with one agent. Real work is more: several agents,
branches in two repositories, a review comment a week later. With the session as the
main thing a person sees, that work scatters over a list of conversations. But not
every conversation is work: people also ask about a project or think through an idea.

## Decision

**A person starts a task or a chat, and the choice is visible before the first
message.**

- A **task** has a result. It holds its sessions, branches, pull requests and
  tracker issue, and follow-up work returns to it.
- A **chat** changes no code and has no branch. It is about a project or none, and
  may become a task, taking what was agreed with it. A new project begins as a chat.
- A **goal** groups tasks across projects. It is optional.

**A task has one branch and one pull request in each project it touches.** Each
agent that changes code has a working copy of its own. The core merges their work
into the task branch; a model is called only when there is a conflict.

A task is working, waiting for a person, in review or done. The state follows events
and can be set by hand. It is done when its pull requests are merged, and a new
message reopens it.

Before a pull request is offered, the core runs the checks in the project's recipe,
then the project's reviews in order. Each has one aim and at most one round of fixes.
Pushing, opening and merging a pull request, and migrations need a person's approval
unless the project says otherwise.

## Consequences

- The sidebar lists tasks, not sessions.
- Finishing a task removes its working copies, except one holding changes that are
  not committed.
- Memory writes one note per task instead of one per closed session, read from the
  deck's own log, so that it is the same for every runtime. The consent and the
  queue of ADR-0014 stay: the person is asked when a task is done, for it alone or
  for every one after it.
- A chat's read-only rule is enforced by the runtime's permissions, not requested in
  its prompt.
- After a pull request opens, the core watches it without a model and returns the
  task to the person when something needs doing.

## Alternatives considered

**The session as the main thing.** Simpler, and what most tools do. Rejected: the
second week of any real piece of work has no home in it.

**Everything is a task.** Rejected: questions and ideas would each get a branch.

**A chat turns into a task at its first edit.** Attractive, but a runtime is started
in a folder, and moving a running conversation to another is not something either
runtime promises.
