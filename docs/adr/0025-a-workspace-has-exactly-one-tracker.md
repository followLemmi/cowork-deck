---
status: Proposed
date: 2026-12-19
deciders:
  - evgenykharetski
---

# ADR-0025 — A workspace has exactly one tracker, and it names one project in it

## Context

A workspace already chooses between markdown cards and its repository's GitHub
issues. Jira is next, and it breaks an assumption: a GitHub repository identifies
its own issues, while one Jira site holds many projects. Choosing just "Jira"
would put every project's work on every board.

The stored `providers` is a list, so the format also permits a mixture the
product does not want.

## Decision

**A workspace has one tracker or none, and the setting names an exact scope:**

| Tracker | Scope |
|---|---|
| Cards | a folder |
| GitHub | the workspace's repository, or another one named explicitly |
| Jira Cloud | account, site and project key, with an optional JQL filter |

**The scope binds agents, not the person.** It is applied in the core, to every
read and write an agent makes. A session gets
only its workspace's tracker: agents cannot name another through the deck's tools.

A person browses the tracker freely: the Jira page shows any project and board the
account can open. Starting work from a project nothing is bound to asks which code
it belongs to, and remembers.

**A goal may sit outside the scope.** Some teams keep one in a tracker project with
no repository, linked to work in several others. An agent may read the goal its task
belongs to and may not change it. Which relation makes an item a goal is found when
the tracker is connected and confirmed by a person, because teams differ.

**Moving an issue as work progresses is agreed once, per project:** which status
means started, in review and done. Every other change to a tracker is asked for.

## Consequences

- `TrackerConfig.providers` becomes a single optional value. A stored list with
  several entries is not guessed at: the workspace asks which one to keep.
- Switching trackers moves nothing. Existing links keep the tracker they were
  made with, so an old issue link still opens.
- A goal whose tasks are all done is offered for closing, never closed by itself.
- Two workspaces may point at one Jira project; the JQL filter separates them.
- Jira transitions are read per issue. A move Jira does not allow is not offered.
- `cowork_task` writes card files directly today. It has to go through the core
  for GitHub and Jira, so that the scope is enforced in one place.
- The scope is a guard in the deck, not a sandbox. An agent holding its own Jira
  token could still reach other projects.

## Alternatives considered

**Several trackers per workspace with a filter.** Rejected: it is the mixing this
record exists to prevent.

**One global tracker.** Rejected: different projects use different systems.
