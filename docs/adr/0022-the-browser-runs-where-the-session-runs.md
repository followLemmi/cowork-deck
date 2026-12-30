---
status: Accepted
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
client shows it as video and returns input over the existing connection.** Control
goes through the Chrome DevTools Protocol. A local tab works the same way, with
the local daemon as its host.

Each workspace has a browser profile of its own. Chromium is downloaded on first
use, after a prompt.

The picture is VP9, captured and encoded by Chromium itself and decoded with
WebCodecs in the client. Frames that nobody has seen yet are replaced, not queued.

## Consequences

- Anything the remote machine can reach opens with no proxy, VPN or port rule.
- Cookies and sign-ins stay on the host and are never synchronised.
- Agent control of a signed-in tab is a permission of its own, off by default.
- A headless host carries the memory and CPU cost of Chromium.
- Text input, clipboard, downloads and file pickers need explicit handling. So do
  lists of a `<select>`, dialogs and the cursor, which no picture contains.
- Chromium used about 600 MB of memory with one tab and its encoder.
- A client whose engine has no WebCodecs falls back to JPEG frames.

## What the prototype settled

Measured for #545 with Chrome 159 and a client in WebKitGTK 2.52, at 1280×800 over
imitated connections. Both ends ran on one machine without a GPU.

| Connection | Key to picture | Scrolling | Video |
| --- | --- | --- | --- |
| Local network | 60 ms | 49 fps | 58 fps |
| Direct, 25 ms round trip | 82 ms | 49 fps | 58 fps |
| Through a relay, 104 ms round trip | 172 ms | 47 fps | 58 fps |
| The same at 1 Mbit/s | 171 ms | 17 fps | 30 fps |

- **Video beat `Page.startScreencast`.** JPEG frames cost 70 KB for a typed letter,
  against 1 KB, and 70 Mbit/s for scrolling, against 10.
- **The client must not trust its decoder.** WebKitGTK held back the last frames
  until pushed and at times lost one. A frame is acknowledged when it arrives, and
  one that is never drawn is asked for again. Without that the picture froze in
  about one run of ten.
- **Dense screens cost more.** At double density scrolling fell to 18 fps in
  software.
- Cyrillic, composed input, shortcuts under a Cyrillic layout, copy, paste, lists,
  dialogs, file pickers and new tabs worked. Not tried: macOS, downloads, sound.

## Alternatives considered

**A local webview through a tunnel.** Feels native, but Tauri's child webviews are
behind its `unstable` feature, and each platform brings a different engine.

**Tauri's Chromium runtime.** The strongest alternative, still 3.0.0-alpha.
Revisit once it is stable or if the spike fails.

**Port forwarding alone.** Kept as a convenience for opening a port in one's own
browser. It cannot reach other sites on the remote network.
