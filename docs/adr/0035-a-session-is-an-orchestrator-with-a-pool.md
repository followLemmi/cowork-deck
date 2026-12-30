---
status: Accepted
date: 2026-12-29
deciders:
  - evgenykharetski
---

# ADR-0035 — A session is an orchestrator with a pool of tasks

Supersedes ADR-0027 where it separates a chat from a task, ADR-0029 where a person approves a breakdown before
anything starts, and ADR-0026 where one agent works by default and each plan of children is approved.

## Context

The deck gave a person a chat that changes no code, a task with a working copy, and a goal that queues tasks. A month
of real work showed something else: one conversation per theme, open for days, into which tasks are thrown as they come
up and out of which many pull requests come. With a session for each task, questions grow with the number of tasks
while there is one person to answer them, at times that suit the agents. What is dear is not the answer but recalling
what it is about.

The deck is built for how its author works. Others are served by its defaults, not by other ways through it.

## Decision

**There is one kind of thing to start: a session, in a project.** The person talks to its agent, the orchestrator, and
adds tasks to its pool at any time, related or not. It does small things itself, in the project's folder. It gives the
rest to child sessions it starts, each with a working copy, a branch and a pull request of its own. A second session
that wants to edit the same folder gets a copy.

**The deck remembers, not the agent.** Tasks, their state, questions, decisions, working copies and pull requests are
records of the core. The orchestrator reads and changes them through tools, so nothing is lost when a conversation is
compacted or an agent is started again.

**Clear tasks start at once.** The orchestrator says in one message how it split the work and what is unclear. What is
unclear waits, and the rest goes on.

**A question is a record, and never vanishes in silence.** It holds what is asked, what the agent chose meanwhile and
why, and how dear it is to change later. It is one of:

- *waiting*: the task stands until the person answers;
- *decided*: the agent chose and went on, and the person is to look;
- *closed*: the person answered, or the agent found the answer and wrote where.

A choice that is cheap to undo is made by the agent. One that is dear is not merged before the person has answered. An
answer that comes after a merge becomes a new task in the same pool; merged work is not rewritten.

**A project is trusted or it asks.** This is asked once, at its first session, and the careful answer is the default.
In a trusted project agents push, open and merge pull requests, run migrations on local databases and use containers and
connected services without asking. Four things are asked about everywhere: spending money, deleting data for good,
releasing to real users, and writing to other people. Where a merge itself releases, merging is asked about. So is what the deck cannot place, such as
a command with `sudo`, a file outside the project, or a service's tool that is given anything to execute.
What only reads is never asked about there, in a session that only reviews either, unless it reads where a home keeps
keys and logins.

**The orchestrator picks the model by the role.** A strong one orchestrates, reviews and takes hard tasks; a middling
one writes code; a cheap one runs tests and gathers facts. The person can change the table, and choose for
one session what leads it, when it begins or later. A task that failed twice goes once to the strong model, and is then
set aside with a question. Checks are never switched off or weakened.

**Review follows risk.** Money, data, sign-in and large changes are always reviewed. Where a review was skipped the
report says why.

**How much runs at once follows the machine**: free memory and processor decide whether another child starts, under a
limit the person may set. In one project only tasks that touch different places run together.

**The first page is what needs the person**, across all sessions: questions answered in place, then finished work as one
card for each task, then what is running. A session shows its agents and what they say to each other, and the working
copies it has now. A machine shows what every session runs on it, with a way to stop each.

**A session never ends by itself.** When everything is accepted it goes quiet. A working copy goes when its pull request
is merged; one with work that is saved nowhere is asked about.

## Consequences

- The chat's read-only rule, the separate making of chats and tasks, the page of goals with queues and the set of
  reviews of each task leave the interface.
- The plan of ADR-0031 stays the person's own list. Sessions do not see it; a person sends issues from it to a session.
- An issue is made on GitHub, and closed, for each task that gets a pull request. Nothing is made in Jira unasked.
- When the limits of the model run out, work waits for them to renew. Nothing paid is ever switched on instead.
- Conversations made before this are not carried over; there were none in use.
- Trust is given to an agent that can be misled by what it reads. The four exceptions are kept by the deck's hook, as far
  as a command shows what it does; a script that hides it is not seen through.

## Alternatives considered

**One conversation that does the whole pool.** What the author did before. Rejected: unrelated tasks crowd each other out
of its context, and one stuck task holds up the rest.

**One orchestrator for the machine.** Rejected: a session per theme is how the work is thought of, and the first page
already brings the questions of all sessions together.

**A plan approved before anything starts.** Rejected: it is one more thing to wait for, and the clear tasks were not in
doubt.
