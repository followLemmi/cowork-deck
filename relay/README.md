# The relay

Where two machines cannot reach each other directly, iroh passes their traffic
through a relay, which forwards what it cannot read (ADR-0023). This is one of your own: iroh's
relay protocol on one Cloudflare Durable Object, so iroh uses it unchanged and no
server needs looking after. A release is built with none and goes through iroh's public relays;
[docs/own-servers.md](../docs/own-servers.md) is how to have this one, in one command.

A device needs the relay's token **and** must prove that it holds its key. The relay
sees which keys talk, when and how much, never what is said. It logs nothing; it
stores how much each key sent today, for the limits.

## Deploy

```bash
cd relay
npm install
npx wrangler deploy
openssl rand -hex 32 > .token && npx wrangler secret put RELAY_TOKEN < .token
```

Without `RELAY_TOKEN` it refuses everyone. `.token` is ignored by git, as is `.url`,
a convenient place for the address `wrangler deploy` printed.

The app takes both in Settings, under "Your own servers", as the line `npm run servers`
prints. A build of your own can have them inside, from `COWORK_RELAY_URL` and
`COWORK_RELAY_TOKEN`. On one machine, `cowork-deckd relay set <url>` sets another
relay and reads its token from standard input; `relay public` and `relay default`
go back. A host's pairing ticket carries its relay, so a machine paired with it can
go through it too.

## Limits

`src/limits.ts`, per device and per UTC day, each to be raised with a worker
variable such as `LIMIT_MESSAGES_PER_DAY`:

| | default |
|---|---|
| rate | 4 MiB/s, 8 MiB at once |
| a device's day | 500,000 messages or 2 GiB |
| the whole relay's day | 1,000,000 messages |
| devices connected | 16 |

Past a limit the relay drops what a device sends, as a full link would: QUIC
recovers, or the connection tries the direct path. Pings are never dropped, and
count toward the relay's day. From the outside that looks like a machine out of reach
while both are connected to the relay; `npx wrangler tail` shows messages coming in, and
the metrics of the Durable Object show few going out.

## Load and cost

Measured on 21 December 2026, with `prototypes/iroh-link/lab.py` on the
`prototype/iroh-link` branch, two machines in two simulated homes:

- **Relayed only** (UDP blocked, TCP 443 let out): 37 Mbit/s, held at the rate
  limit; without it the same object passed 62 Mbit/s. The typing that ran beside
  the transfer saw no fault.
- **Direct where it can be**: connected through the relay in 0.12 s, moved to the
  direct path and stayed on it. Learning the public address
  from one of iroh's relays took 0.36 s.
- **A bulk transfer** of about 30 MB arrived as 8,257 messages: about 3.6 KB each.
- **An idle machine** sends a ping every 15 s on each connection: about 5,800
  messages a day.

The Cloudflare account is on the **free plan**: Durable Objects take 100,000
requests and 13,000 GB-s a day. Duration is no concern, since an object waiting on
hibernatable sockets is not billed for it. Requests are: Cloudflare bills 20
incoming WebSocket messages as one request, but does not say that the free day
counts them that way. It seems to: on 30 December 2026 the relay took 135,000
messages and was served to the end of the day. The defaults keep to half of what
that makes, 1,000,000 messages, since past the free day every device is without a
relay. A working day with one remote machine is some 25,000 messages an hour.

On the **paid plan** ($5 a month), a million requests a month are included and the
next cost $0.15 a million. At 20 messages to a request, a gigabyte relayed is about
14,000 requests, so $0.002, and an idle machine about 290 requests a day. The
limits then cost under $0.10 a month beyond the plan at most.

One object carries every device, which is enough for one person and a few friends;
a public release needs more than one.
