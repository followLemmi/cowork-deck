---
status: Accepted
date: 2026-12-24
deciders:
  - evgenykharetski
---

# ADR-0017 — The editor is CodeMirror, because highlighting is what picks it

## Context

The new window (ADR-0021) had a plain `<textarea>` for a small change in a task's copy. #608
asks for more: any file of any project, read as well as changed, on any machine. Code that has
most of the window to itself and no colours reads as a dump.

Colours over text that can be edited are what rules a `<textarea>` out. The way around it is a
coloured `<pre>` under a transparent field, scrolled together, and that comes apart on long
lines, on input methods and on large files.

## Decision

**The editor is CodeMirror 6**, the same widget for reading and for changing. A file opens
ready to be edited, and nothing is saved until the person says so.

**It is loaded when a file is first looked at**, and each language when a file of it is. A
window that opens no file pays for neither. Languages with a parser of their own come from the
`lang-*` packages, and the rest from `legacy-modes`, which is one package. What is not known is
shown plain.

**The deck does not own a file's style.** Nothing is formatted on saving, no indent is changed
and no last line break is added. Tab puts in what the lines of the file begin with.

**A person's change and an agent's are put together, or both are kept.** The window looks every
two seconds whether the open file is another one. Where nothing is unsaved the new text goes in
in place, with the cursor and the scrolling left alone. Where something is, the person is told,
and saving merges the two (`work::files`). If they are about the same lines, nothing is written
until one is chosen.

**It is for small changes.** For files of this machine there is a button to a whole editor, at
the same line. Which editors there are is looked up from a list, and the system is never asked
to open the file: it would open a page in the browser, and might run a script.

## Consequences

- The parser that colours a file also knows its names, which ADR-0018 uses.
- CodeMirror is some twenty packages of one author, all MIT.
- Saving by itself (#506) is not made. A draft is kept while the window is open, and a file that
  is saved while an agent works in the same place is better saved on purpose.

## Alternatives considered

- **Monaco**, which is VS Code's. Several megabytes that cannot be loaded in parts, and made to
  run with language servers that are not here (ADR-0018).
- **A highlighter over plain text**, and a `<textarea>` for changes. Two surfaces that look
  different for one file, and the button between them is in the way every time.
