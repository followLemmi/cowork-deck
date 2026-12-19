---
status: Proposed
date: 2026-12-19
deciders:
  - evgenykharetski
---

# ADR-0023 — Machines reach each other by key, and SSH is the second way in

## Context

#279 proposes SSH as the first transport. SSH needs an address, an open route and
a configured server, so a desktop behind a home router is out of reach without a
VPN. What is wanted is what Tailscale gives: pair once, then connect from
anywhere with no ports opened.

## Decision

**Each device holds a key pair, and daemons and clients connect by public key
through `iroh`.** It is a Rust library over QUIC. It tries a direct connection
first and falls back to a relay, which forwards traffic it cannot read.

**Pairing is an explicit act on the host**, by QR code or short-lived code. The
host keeps the list of keys it accepts. The cloud account may carry that list
between devices, but it can never add a device by itself.

**SSH stays**, to install the daemon on a new machine and to connect where peer
connections are blocked. Both carry the protocol of #280 unchanged. A machine
already on Tailscale works through SSH at its Tailscale address.

## Consequences

- This amends #273, which ruled out a relay, and replaces the order in #279. #300
  becomes pairing for every network, not only the local one.
- A paired client can run commands on the host. Pairing is therefore shown
  plainly, revocable on the host, and revoked live connections close at once.
- iroh's public relays are rate-limited and promise no uptime. A public release
  needs relays of our own, run beside the cloud service.
- A relay sees addresses, timing and volume, though not content.
- A person can use this with no cloud account.

## Alternatives considered

**Embed Tailscale.** `tsnet` is for Go programs. The Rust implementation calls
itself experimental and has no finished NAT traversal. Users would also need an
account with a third party.

**Cloudflare Tunnel.** Traffic to public hostnames passes through Cloudflare's
proxy, which does not fit a promise that nobody else can read it.

**SSH only.** Simple, but it leaves networking to the user.
