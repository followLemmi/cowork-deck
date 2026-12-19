---
status: Proposed
date: 2026-12-19
deciders:
  - evgenykharetski
---

# ADR-0022 — The browser runs where the session runs

## Context

A session on another machine starts a dev server on that machine's `localhost`,
and may sit on a network this one cannot reach. The deck needs a browser that can
open both, and an agent should be able to drive the same tab a person sees.

## Decision

**A tab belongs to a host. Chromium runs there, under `cowork-deckd`, and the
client shows its frames and returns input over the existing connection.** Control
goes through the Chrome DevTools Protocol. A local tab works the same way, with
the local daemon as its host.

Each workspace has a browser profile of its own. Chromium is downloaded on first
use, after a prompt.

This stays Proposed until a spike over SSH shows that typing and scrolling are
comfortable to use. `Page.startScreencast` is marked experimental.

## Consequences

- Anything the remote machine can reach opens with no proxy, VPN or port rule.
- Cookies and sign-ins stay on the host and are never synchronised.
- Agent control of a signed-in tab is a permission of its own, off by default.
- A headless host carries the memory and CPU cost of Chromium.
- Text input, clipboard, downloads and file pickers need explicit handling.

## Alternatives considered

**A local webview through a tunnel.** Feels native, but Tauri's child webviews are
behind its `unstable` feature, and each platform brings a different engine.

**Tauri's Chromium runtime.** The strongest alternative, still 3.0.0-alpha.
Revisit once it is stable or if the spike fails.

**Port forwarding alone.** Kept as a convenience for opening a port in one's own
browser. It cannot reach other sites on the remote network.
