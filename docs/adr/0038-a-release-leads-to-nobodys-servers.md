---
status: Accepted
date: 2026-12-30
deciders:
  - evgenykharetski
---

# ADR-0038 — A release leads to nobody's servers

Amends ADR-0023, where our relay is the default of a release, and ADR-0032, where a release is given a sync server.

## Context

The repository is about to be public, and anyone may download a release. Until now a release was to be built with the
address and the token of its author's relay and sync server. Everyone would then share one free allowance of 100,000
requests a day, about 30 computers that sync all day, and the author's own machines would stop with it. The tokens
could be read out of the binary. Whoever runs the servers also holds other people's data, sealed or not, and answers
for it.

T3 Code runs such servers for its users. It has accounts to limit each of them by, and a paid product beside it.

## Decision

**A release has no relay and no sync server inside.** Machines go through iroh's public relays, and nothing is synced
until a person names a server.

**Having one's own is one command and one line.** `npm run servers` puts both on the person's own Cloudflare account
and prints a line; Settings takes it on each computer. The line is also how a few friends share what one of them runs.

**A phone works without any of it.** A browser has no direct way to a machine, so a ticket that names no relay means
the public ones, and the phone looks up where the machine is each time.

**The tokens are not read back.** The daemon says where a server is and never its token. Only at the machine itself
can a server be set.

## Consequences

- Over the public relays a phone is slower at times, and they may turn it away under load. They are run by the makers
  of iroh for development, with no promise.
- Sync asks for a Cloudflare account and five minutes. Most people will do without it, which is why the rest of the
  app must never need it.
- A build of one's own can still have both inside, through the same variables as before.
- If many people come to use this, servers for everyone need accounts and somebody to pay. That is another decision.
