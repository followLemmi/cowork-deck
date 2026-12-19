---
status: Proposed
date: 2026-12-19
deciders:
  - evgenykharetski
---

# ADR-0021 — The interface is written again, in React

## Context

The interface is vanilla TypeScript: `app.ts` is about 3100 lines, `sessions.ts`
about 2800, `styles.css` 5000. It was built around one thing, a grid of
terminals. What comes next is a streaming chat, diffs, a browser, several boards
and a view that must also work in a web client.

## Decision

**The interface is rewritten from scratch in React and TypeScript, against the
daemon's protocol and nothing else.** Its centre is the conversation (ADR-0020)
and the tree of agents around it (ADR-0026), not a grid of terminals. xterm.js
stays only for the workspace's shell.

It is built beside the current one and replaces it once the agreed feature list
works there. The old interface gets only fixes for data loss and broken launches
in the meantime.

**Its visual language is liquid glass.** Glass is the material of controls that
float: navigation, toolbars, the composer, menus. What is read for long stretches,
a conversation or a diff, sits on a ground opaque enough to keep its
contrast whatever is behind it. Glass is never stacked on glass.

## Consequences

- Blur costs frames, and this app already lost them once on WebKitGTK (#261). The
  glass is measured there before the component set is built on it.
- Refraction through an SVG filter in `backdrop-filter` is a Chromium feature. In
  the system webviews the material is blur, tint and a lit edge, and the design
  must be complete with those alone.
- Reduced transparency is a setting, honours the system preference, and replaces
  glass with solid surfaces.
- Interface work planned for v0.7.0 stops: #491-#495 and #500-#506. The needs
  behind them are requirements for the new interface.
- No component may import a Tauri API outside one host module. That is what
  leaves a browser or phone client possible.
- Tests of DOM structure go with the old interface. Tests of rules that do not
  depend on it are ported.
- The README's "no framework" claim changes when this ships, not before.

## Alternatives considered

**Redesign in place.** Rejected: the layout and the state are the same code, so a
new information architecture means rewriting both anyway.

**Svelte or Solid.** Both would work. React wins on the supply of ready parts for
chat, diffs and accessible controls, including MIT code in T3 Code.
