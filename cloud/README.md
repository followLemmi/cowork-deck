# The sync server

What a person's machines share (ADR-0032) is kept here, sealed on the machine that
wrote it. A Cloudflare Worker passes each request to one Durable Object, the vault,
which has a database of its own. A second kind of object, a door, holds a vault's
keys sealed for whoever has a code or the recovery key.

The server sees when a vault is used, how many records it has and how large they
are, rounded up to 512 bytes, and how many machines. It never sees a name, a path or
a text. It logs nothing. What it is asked, and what it answers, is in
`crates/cowork-core/src/sync/cloud/wire.rs`.

## Try it here

```bash
cd cloud
npm install
npm run check
npm run dev          # http://127.0.0.1:8787, with the token "test"
```

The same tests run against a server in memory and against this one:

```bash
COWORK_SYNC_TEST_URL=http://127.0.0.1:8787 COWORK_SYNC_TEST_TOKEN=test \
  cargo test -p cowork-core --lib -- sync::cloud
```

## Deploy

```bash
npx wrangler deploy
openssl rand -hex 32 > .token && npx wrangler secret put CLOUD_TOKEN < .token
```

Without `CLOUD_TOKEN` it refuses everyone. `.token` is ignored by git, as is `.url`,
a convenient place for the address `wrangler deploy` printed.

The app takes both in Settings, under "Your own servers", as the line `npm run servers`
prints ([docs/own-servers.md](../docs/own-servers.md)). A build of your own can have them
inside, from `COWORK_SYNC_URL` and `COWORK_SYNC_TOKEN`. The token only keeps strangers from using the server; it opens
no vault. A machine can use another server: `sync-server.json` in its config
directory, `{"url": "https://…", "token": "…"}`.

## Limits

| | |
|---|---|
| a vault | 200 MB, 32 machines, 20,000 requests a day |
| a record | 1.4 MB sealed, so a file of 1 MB |

The free plan has 100,000 requests a day for the whole account, and 5 GB. A machine
that asks once a minute makes about 1,440 requests a day, and each reaches the Worker
and its object, so the plan carries about 30 machines that are always on, with the
relay beside them.
