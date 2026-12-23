---
status: Accepted
date: 2026-12-23
deciders:
  - evgenykharetski
---

# ADR-0031 — A plan is a list of issues that the person fills by hand

## Context

A person follows a few large items out of many, in several projects, and wants to see how
far each has got. They also meet issues that have to be done soon, but not now, and want
not to forget them. The Work page (ADR-0030) shows what is in a project. It does not say
which of it this person cares about.

The trackers have means that come near: a version, a sprint, a filter, a label. A version
that stands for "what we do now" is another one every week, and what a person follows is
neither all of it nor only what is in it.

## Decision

**A plan is a list of issues, filled and emptied by hand.** No query fills it and no
version moves it. The parts of an issue in it are not put in: they are read with it, so a
new one is there by itself.

**Favourites is one more list**, always there, filled by a star. An issue in it can have a
note and a day to be reminded of it, and it is said when one has been there for a week.
There may be any number of plans, and an issue can be in several.

**A list is kept by the deck, on this machine, and is nobody else's to see.** The tracker is
told nothing. A list holds which issues and in what order; what they are like is always
read from the tracker.

**Each plan and Favourites is a row in the sidebar and a page.** The page is the outline of
ADR-0030 in the person's own order. Work starts from it as it does anywhere. What is done
goes to the end and stays until it is taken out.

**Progress is counted in parts**: those of every issue that has some, and one for an issue
that has none. A plan can have a day to be done by. Nothing is forecast.

**What others did to an issue since it was last opened is marked**, on its row and at the
plan. What this account did is not, and so neither is what an agent did through it. No
notification is sent for it; the only one is the reminder that was asked for.

**A plan starts nothing by itself and is not a goal.** It is finished by the person, and can
then be looked at and taken up again.

## Consequences

- A plan that follows a version has to be kept up by hand. That is the point: it holds what
  the person chose.
- The marks cost one request for all issues of a site every five minutes, one for their
  parts, and two for each issue that changed.
- Once GitHub is a source of Work (#680), its issues go into the same lists. Once parts can
  be queued (#682), they can be chosen for it from a plan.
- Lists do not travel between machines yet. They will with the rest of what is synced.

## Alternatives considered

**A plan filled by a query, "this version and assigned to me".** The version changes every
week, so each week would need another plan. A plan that moves along a series of versions
was worked out as well: with a step from one to the next, what was left over, and a picture
of each week past. It is a lot to understand, and it still guesses what the person follows.

**A label or a filter in the tracker.** Others see the first, and neither has an order, a
note or a reminder.

Three working mockups are on the branch `prototype/plans-page`. All lists on one page takes
much scrolling with two or three of them. A plan as cards in columns shows less at once and
has no order of its own.
