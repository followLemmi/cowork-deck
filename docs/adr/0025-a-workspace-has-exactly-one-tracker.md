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

The scope is applied in the core, to every read and every write. A session gets
only its workspace's tracker: agents cannot name another through the deck's tools.

Work that spans several workspaces has a home workspace, and that one's tracker
is used. A combined list may show several workspaces, always grouped by workspace,
and an item always says where it came from.

## Consequences

- `TrackerConfig.providers` becomes a single optional value. A stored list with
  several entries is not guessed at: the workspace asks which one to keep.
- Switching trackers moves nothing. Existing links keep the tracker they were
  made with, so an old issue link still opens.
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
