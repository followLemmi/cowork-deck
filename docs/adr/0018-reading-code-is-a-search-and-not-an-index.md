---
status: Accepted
date: 2026-12-24
deciders:
  - evgenykharetski
---

# ADR-0018 — Reading code is a search, not an index, and there is no language server

## Context

Whoever reads what an agent wrote wants to go from a name to where it is declared. Editors
answer that from a language server or from an index. Both have to be started for each project
and each language, take memory for as long as they run, and have to be installed on every
machine the deck reaches. An agent's copy of a project lives for an hour.

## Decision

**In the open file the parser's tree answers**, which CodeMirror has already made for the
colours (ADR-0017). It knows what declares a name, and which of several is meant by the scope
the name is in.

**In the rest of the project `git grep` answers**, with an expression for what a declaration
looks like in the language of the open file, in files of that language only. New files count and
ignored ones do not. Nothing is held between two questions. First the files with the name in
them are found and then the lines, which takes a third of the time.

**It says that it is a search.** One place is gone to. Of several, the one in the file the name
is imported from is, and otherwise they are listed as what they are: places it may be. When there
is none, nothing "looks like a declaration", which is not the same as that there is none. For a
language that is not in the table all places with the name are listed, and that is said.

**A language is a row of a table** (`work::look::LANGUAGES`). The expressions are POSIX ones. Git
takes `\b` and `\w` in them, finds nothing, and says nothing; so there is a notation of our own
without them, and a test that nothing of the kind gets in.

**Words are completed from the open file only**, and only when asked with Ctrl+Space. A list of
places a person picks from can hold a few wrong ones. A list that comes up while they type cannot.

## Consequences

Measured on 60 000 files of twenty functions each, on this project's own machine: a file opens in
under a millisecond, a folder in 60 ms, a file is found by its name in 60 ms and then in 12, a
text in 320 ms, and a declaration in 330. What the way to another machine takes comes on top,
once for each.

What it cannot do, so that nobody reports it as a fault:

- follow an import that renames, or say whose `open` is meant in `this.till.open()`;
- find a declaration that is written in no usual way, or in another language than the open file;
- rename anything.

A language server would be thought about again if the deck became where code is written rather
than where it is read, and it ran where the files are.

## Alternatives considered

- **Tags** made by `ctags`. One more program on every machine, and out of date after every change
  of an agent's.
- **Tree-sitter in the daemon.** Exact for a file, which the window is already; across a project it
  is an index, which has to be built and kept.
