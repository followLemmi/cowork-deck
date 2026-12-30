---
status: Proposed
date: 2026-12-23
deciders:
  - evgenykharetski
---

# ADR-0030 — Work is one page for every tracker, and a goal is an item that has parts

## Context

The Jira page of ADR-0025 was tried with a real site for the first time. A person who
wanted to look at one large piece of work and start sessions for its parts could not:

- Jira had a page and GitHub had none, so the way to begin differed by tracker.
- The way in went through the settings of a project, which decide what agents may
  reach and have nothing to do with what a person looks at.
- The page showed a board. The larger item, whose parts are the work, was only a word
  on a card.
- Goals of the deck and the larger items of a tracker were two things that said the
  same.
- An issue opened in a column beside the board, while everything else in the app
  opens as a page.
- Sessions stood under their projects, so nothing showed that three of them in three
  projects were one piece of work.

## Decision

**One page, Work, for every tracker.** A source is a Jira project or a GitHub
repository. The repositories of the deck's projects are there from the start; any
other source is searched for and pinned. Trackers are connected on this page. The
settings of a project say only what its agents may reach. What a tracker does not
have, such as sprints on GitHub, is not shown.

**An item with parts is shown as a tree, whatever it is called.** The deck knows no
"capability" or "epic". An item has parts or it has none, and the name of each level
is the tracker's own. On Jira parts are the issues that name it as their parent; on
GitHub they are sub-issues, and the issues of a milestone. Work without a parent is
listed below. The same work is shown as a board, one lane for each item with parts.

**An item with parts is a goal.** Starting a part makes it one in the deck, and its
progress is read from the tracker. A goal is made by hand only where there is no
tracker.

**The sidebar gathers sessions under their goal**, whichever project they are in, and
marks each with its project's colour. Sessions without a goal follow.

**What is pressed opens as a page in the main area.** There are no side columns. Pages
are kept in tabs: a click opens in the current one, Ctrl+click or the middle button in
a new one.

**One start is one session, one branch and one pull request**, at any level. Starting
an item that has parts does all of it, with the parts as its plan. Several parts can be
chosen and started together. They run one at a time unless the person says two or three
at that start. The next begins when the one before it has a pull request, and one that
is blocked by another waits for that to be merged. A start can be a discussion instead,
which changes no code (ADR-0029).

**A session is told of its own item in full** and of the goal's text. Of its siblings
it gets titles and states only.

**One session works in one project.** On GitHub that is the repository's. For a Jira
project it is asked once and remembered, shown for every part before a start, and can
be changed there; within a goal the last choice is offered first. An item that needs
several projects gets a session in each, all under it.

## Consequences

- ADR-0029's "one goal never runs two tasks on its own initiative" still holds: more
  than one at a time is the person's choice at that start, and never a default.
- The Jira page becomes a source of Work. Its board, search and issue stay.
- #587, one list across workspaces, and #607, goals from a tracker, are met by this
  page and by the sidebar, not by views of their own.
- A goal no longer belongs to one workspace.

## Alternatives considered

Three working mockups were tried; they are on the branch `prototype/work-page`.

**A goal is a tab, with a strip of its sessions inside it.** Two rows of tabs, and in
the sidebar, which is always in view, the goal is still scattered over projects.

**Lanes as the only view.** Everything is seen at once, but few goals fit a screen.
Kept as the board of the chosen layout.

**A page for each tracker.** Each could show all its tracker has, and a person would
learn the same work twice.
