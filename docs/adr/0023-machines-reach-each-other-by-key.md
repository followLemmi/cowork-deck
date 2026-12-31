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
- iroh's public relays promise no uptime and passed 1 Mbit/s in our test. That
  carries a conversation, not a remote browser or a large file. We run a relay of
  our own from the first step, not only for a public release.
- **Our relay is a Cloudflare Durable Object** that speaks iroh's relay protocol.
  It costs no server to look after. It is private: a device needs a shared token and
  must prove it holds its key. A public release needs more than one such object.
- A relay sees addresses, timing and volume, though not content.
- A person can use this with no cloud account.

## What the prototype settled

Measured for #546 with iroh 1.7.0, between containers behind two NAT routers with
added delay. Not yet measured between two real networks or on macOS.

- **No admin rights and no open ports** were needed on Linux. First output came
  about 0.2 s after connecting, through the relay, and the direct path took over
  0.2 s later.
- **The relay is the normal case for some networks.** With a router that gives
  every destination its own port, or a firewall that passes only TCP 443, the
  connection stayed on the relay and worked.
- **A session is not a connection.** The host keeps output by offset and a
  returning client asks for what it missed. Across sleep, a network change, a
  20 s outage and a dead relay, no output was lost or repeated.
- **The client watches the link itself.** iroh takes 5 s to notice after sleep.
  Comparing the wall clock with the monotonic clock finds sleep at once and
  brings the session back in 0.3 s. A heartbeat with a 3 s limit covers the rest.
- **Large transfers need a limit.** On a slow relay an unlimited one raised
  typing delay from 0.1 s to 9 s. A 64 KiB stream window held it near 0.5 s.
- **Losing the relay in use took 20 s to recover**, since the host must first
  move to another. A direct connection did not notice.
- **The Cloudflare relay passed 62 Mbit/s**, also when only TCP 443 was let out,
  with iroh unchanged.
- **It has no UDP, so a device must learn its public address elsewhere**, or there is
  no direct path. Listed side by side, iroh chose a public relay over ours. Asking a
  public one briefly and then removing it worked and took 0.4 s. It must be repeated
  after each network change.
- **The allow list works as decided.** An unknown key is refused, and removing a
  device closed its live connection within a second.

## What running our relay settled (#575)

- **It is the app's default**, compiled in from two release secrets, so its
  address and token are not in the source. `relay.json` sets another, and a host's
  pairing ticket carries its relay and token to the machine that pairs.
- **A device learns its public address from one of iroh's relays**, which is
  added for the asking and removed, now and every five minutes. With ours as its
  only relay the direct path still came up.
- **SSH is tried four seconds after the peer connection**, and only for a machine
  that was set up over it (#648). Its far end is `cowork-deckd --stdio`, which
  asks the daemon whether the device is paired, so one list decides both ways in.
  Setup pairs over SSH as well, with no code: who is signed in there may let a
  machine in.
- **The free plan is the limit, not the money.** Durable Objects take 100,000
  requests a day there, and Cloudflare does not say whether its 20:1 count for
  WebSocket messages applies to that day. The relay first counted each message as a
  request, which ended a working day in the afternoon; since a day of 135,000 messages
  was served to its end, it allows 1,000,000, half of what 20:1 makes, and drops what a
  device sends past its share. An idle machine costs
  about 5,800 messages a day in pings alone. Per device it also holds 4 MiB/s,
  which kept a relayed transfer to 37 Mbit/s. Figures are in `relay/README.md`.

## One endpoint for a machine

A relay keeps one connection for each key, and closes the older one. The window used to reach
other machines by an endpoint of its own with the key of its machine, as the daemon beside it did. Each
pushed the other off about every three seconds, and a request to a machine that was only reached
through the relay could wait for minutes. So:

- **Only the daemon is on the network.** It hands each way to another machine to a window as a
  socket, good once, on which the window greets the other daemon itself. The command line does the same.
- **A daemon from before this, or none, leaves the window its own endpoint**, as it was.
- **A machine is asked for its name each time it is reached**, and is told this one's. The name was
  kept from the day of pairing before.

## Alternatives considered

**Embed Tailscale.** `tsnet` is for Go programs. The Rust implementation calls
itself experimental and has no finished NAT traversal. Users would also need an
account with a third party.

**Cloudflare Tunnel.** Traffic to public hostnames passes through Cloudflare's
proxy, which does not fit a promise that nobody else can read it.

**SSH only.** Simple, but it leaves networking to the user.
