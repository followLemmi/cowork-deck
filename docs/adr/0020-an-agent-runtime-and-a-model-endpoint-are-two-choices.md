---
status: Proposed
date: 2026-12-19
deciders:
  - evgenykharetski
---

# ADR-0020 — An agent runtime and a model endpoint are two choices

## Context

The deck launches one binary, `claude`. The next three names asked for are
Claude, Codex and OpenRouter, and they are not three of a kind. Claude Code and
Codex are runtimes: they run tools and edit files. OpenRouter serves models and
runs nothing. A single `provider` field would blur the two.

## Decision

**A session starts from an agent profile: a runtime, an endpoint, a model, a
permission mode and a reference to a credential.** A runtime is an adapter in the
core that declares its capabilities, as `ActivityReader` and `TaskProvider` do.

- **Claude Code** runs as the user's own unmodified binary.
- **Codex** runs through `codex app-server`.
- **OpenRouter** is an endpoint, reached first through Codex's custom model
  providers. Claude Code may use it for Anthropic models only, since OpenRouter
  guarantees nothing else there.

A session has two presentations, chat and terminal, where its runtime supports
both. A capability a runtime lacks is hidden, never emulated.

## Consequences

- #400-#404 fold into this: an agent is a profile rather than a Claude flag.
- Credentials follow ADR-0001. A profile holds a reference, never a secret.
- Memory must reach every runtime, so its MCP wiring moves out of
  `build_claude_args` and into each adapter.
- Anthropic does not let third-party products offer claude.ai login. The deck
  never handles that login. Whether a chat presentation over a subscription is
  acceptable in a public release is to be confirmed with Anthropic first; the
  terminal presentation does not depend on the answer.

## Alternatives considered

**One provider list.** Rejected: it makes OpenRouter look like an agent.

**ACP for everything.** Claude and Codex both reach it through adapters, so it
adds a layer to the two runtimes that matter most. Kept as the likely route for
others later.

**OpenCode as the OpenRouter runtime.** The fallback if the Codex spike shows
tool calls are unreliable across non-OpenAI models.
