# PROTOTYPE: an iroh relay on Cloudflare (#546)

iroh's own relay server needs a machine. This speaks the same protocol from one
Durable Object, so iroh 1.7.0 uses it unchanged.

    npm install
    npx wrangler deploy
    openssl rand -hex 32 > .token && npx wrangler secret put RELAY_TOKEN < .token

Without the secret it refuses everyone. With it, a device needs the token and must
prove that it holds its key. Datagrams arrive encrypted between the devices; the
relay sees keys, times and sizes. It stores and logs nothing.

Measured from `../iroh-link` (`CF_RELAY=https://… ./lab.py run cf cf_direct cf_tcp`):

- 62 Mbit/s, against 1 Mbit/s through n0's public relay, at the same delay.
- It passes when only TCP 443 is let out.
- **It has no UDP side**, so it cannot tell a device its public address, and a
  direct path needs that. Keeping a public relay beside it does not work: iroh
  picks the faster one to answer, which was the public one. Asking a public relay
  once and then removing it (`ASK_ADDRESS`) does work, and takes 0.4 s. It has to
  be asked again after every network change, which the prototype does not do.
- One object carries all devices. Enough for one person, not for a public service.
