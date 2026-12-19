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

**A session is a conversation the deck draws itself, not a terminal.** Every
runtime is driven through its structured interface, and one without such an
interface is not supported. A capability a runtime lacks is hidden, never
emulated. A plain shell stays available beside a session for running commands by
hand; it is a tool of the workspace and never a session.

**A person picks models by role:** main work, simple work such as searching and
writing notes, and review. A task may change them. When a limit runs out the task
waits and offers to continue after the reset or on another model. The deck never
moves work to a paid model by itself, and a project may name the only runtimes and
endpoints its code can be sent to.

## Consequences

- #400-#404 fold into this: an agent is a profile rather than a Claude flag.
- Credentials follow ADR-0001. A profile holds a reference, never a secret.
- Memory must reach every runtime, so its MCP wiring moves out of
  `build_claude_args` and into each adapter.
- Anthropic does not let third-party products offer claude.ai login. The deck
  never handles that login. Whether a chat presentation over a subscription is
  acceptable in a public release has to be confirmed with Anthropic before one,
  because there is no terminal presentation to fall back on. If the answer is no,
  Claude sessions in the public build need an API key.
- What a person could do only inside a runtime's own terminal interface is gone
  unless the structured interface offers it. For Claude Code 2.1.353 the #548
  prototype found every state the deck needs in the stream. Of the commands,
  `/doctor`, `/color`, `/focus` and `/reload-plugins` are terminal-only.
- The control messages that carry approvals, interruption and rollback are not
  described in the binary's help. The Claude adapter checks the version and the
  capabilities reported at start, and a recorded conversation guards it in tests.
- A session's limits are enforced by the core in a hook, above the person's own
  allow rules, and not by asking the model. A model also remembers old limits: a
  chat turned into a task has to be told so in its next message.
- State is read from structured events. Hooks, and reading a turn off the
  terminal's screen (ADR-0015), are retired with the old interface.

## Alternatives considered

**One provider list.** Rejected: it makes OpenRouter look like an agent.

**ACP for everything.** Claude and Codex both reach it through adapters, so it
adds a layer to the two runtimes that matter most. Kept as the likely route for
others later.

**A terminal presentation beside the chat.** Cheaper to start and always
complete. Rejected: it keeps two ways to show every state, and a screen of text
cannot be a tree of agents, an approval or a message between sessions.

**OpenCode as the OpenRouter runtime.** The fallback if the Codex spike shows
tool calls are unreliable across non-OpenAI models.
