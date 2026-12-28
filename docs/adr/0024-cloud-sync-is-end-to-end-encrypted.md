---
status: Accepted
date: 2026-12-19
deciders:
  - evgenykharetski
---

# ADR-0024 — Cloud sync is end-to-end encrypted, and its server is a separate private project

## Context

Sync today is a private GitHub repository (ADR-0006). Every user needs GitHub,
conflicts are git conflicts, and the config directory has to be a repository.
Other people should be able to use sync without any of that, which needs a hosted
service. Notes quote code and internal details, and we do not want to hold them.

## Decision

> **Amended by [ADR-0032](0032-each-person-has-a-vault-on-cloudflare.md)**: the server is a Cloudflare
> Durable Object for each vault, in this repository. ADR-0032 is also where the encryption is written down.

**Sync moves to a hosted service that stores only ciphertext.** Contents, names
and paths are encrypted on the device. The operator cannot read them, and cannot
recover them if a user loses every device and the recovery key.

- An account has a vault key. Each device receives it wrapped to its own key when
  an existing device approves it; a recovery key is the other way in.
- Records carry a version, and a write names the version it replaces. Appended
  facts merge; two edits of one note keep both copies.
- `sync::manifest` still decides what travels. Credentials never do.
- The search index stays local and rebuildable (ADR-0004).

**The client, protocol and cryptography live in this public repository. The
server lives in a private one, `cowork-cloud`:** Rust, Postgres and S3-compatible
storage, multi-tenant from its first migration.

Sync remains optional, and the deck is complete without an account. **It is also a
choice per project, and off for a new one.** Lessons from a project that does not
sync stay out of every project that does.

## Consequences

- ADR-0006 is superseded on transport once this ships. Its layout and allowlist
  stand. Git sync remains for one transition release, with a one-way import.
- There is no server-side search and no web view of notes without a device key.
- The server still learns the account, record sizes, times and IP addresses. The
  privacy text must say so.
- Export and account deletion ship with the first public version.
- The cryptographic design needs an outside review before other people use it.
- Jira's OAuth needs a server-held client secret, so this service hosts that
  exchange. Jira tokens would pass through it, which is a separate promise from
  vault encryption and must be described separately.

## Alternatives considered

**Server-readable storage.** Easier sharing, search and recovery. Rejected: we do
not want to hold other people's data.

**Keep git as the transport.** Rejected as the main route: it makes GitHub a
requirement and git conflicts a user-facing problem.
