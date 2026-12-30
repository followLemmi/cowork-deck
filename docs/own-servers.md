# Your own servers

Cowork works on one computer with no server at all. Two things need one:

| | What it is for | Without your own |
|---|---|---|
| **A relay** | Your phone, always. Two computers, only when they cannot reach each other directly. | [iroh's public relays](https://www.iroh.computer/docs/concepts/relay). They are free, slow under load, and promised to nobody. |
| **A sync server** | The same projects, memory and conversations on several computers, also while one is off. | Nothing is synced. |

A release leads to nobody's servers, and that is on purpose. The project has no account, no company and no bill to
send, so it runs none for the public. Your own cost nothing on Cloudflare's free plan and take about five minutes.

Neither can read what goes through it. Everything is encrypted on your devices
([ADR-0023](adr/0023-machines-reach-each-other-by-key.md), [ADR-0024](adr/0024-cloud-sync-is-end-to-end-encrypted.md)).
They do see which keys talk, when and how much.

## Set them up

You need a [Cloudflare account](https://dash.cloudflare.com/sign-up) (the free plan is enough), Node.js 22 and git.

```bash
git clone https://github.com/followLemmi/cowork-deck.git
cd cowork-deck
npm run servers
```

1. Your browser opens once and asks to let Wrangler, Cloudflare's own tool, into your account.
2. If the account is new, it asks for a name under `workers.dev`. Any will do.
3. At the end it prints a line that begins with `cowork-servers:`.
4. In Cowork, open **Settings → Your own servers → Add** and paste the line. Do so on each of your computers.
5. Pair your phone again on the **Machines** page. A phone remembers the relay it was paired through.

**Keep the line like a password.** It does not open your data, but whoever has it can use up your servers.

On a machine with no window:

```bash
cowork-deckd servers set      # paste the line, then Enter
systemctl --user restart cowork-deckd
```

## With friends

Send a friend the line and they add it in the same way. You then share one free allowance, not your data: each
person's projects are locked with their own keys.

## What the free plan holds

Cloudflare gives an account 100,000 requests a day, for both servers together. A computer that syncs all day makes
about 1,440 of them, so sync alone has room for some 30 computers that are always on, and the relay takes its share
of the same. When the day is used up, both stop until midnight UTC and then go on. Nothing is lost and nothing is
billed. Limits for one device and one person are in [`relay/README.md`](../relay/README.md) and
[`cloud/README.md`](../cloud/README.md).

## Later

- **Update them:** `git pull`, then `npm run servers` again. It prints the same line.
- **Change the tokens:** delete `relay/.token` and `cloud/.token`, run it again, and paste the new line everywhere.
- **Stop using them:** Settings → Your own servers → Stop using them. If sync is on, turn it off on the Sync page
  first: what is synced lives on that server.
- **Remove them:** `npx wrangler delete` in `relay/` and in `cloud/`. The second one deletes what was synced from the
  server. What is on your computers stays.

## The page your phone opens

`app.coworkdeck.dev` is a static page that holds nothing of yours and passes nothing on. To serve your own, see
[`phone/README.md`](../phone/README.md).
