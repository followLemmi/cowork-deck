---
status: Accepted
date: 2026-12-28
deciders:
  - evgenykharetski
---

# ADR-0032 — Each person has a vault on Cloudflare, and only their machines can read it

## Context

[ADR-0024](0024-cloud-sync-is-end-to-end-encrypted.md) decided that sync is encrypted on the device,
and that its server is a private project on Rust, Postgres and S3-compatible storage. That server costs
money every month and somebody to look after it. Sync is for one person's machines and a few friends'
for now, and it has to be free. We already run a Cloudflare Durable Object as our relay (ADR-0023).

This record keeps what ADR-0024 promises, replaces its server, and writes the encryption down (#590).

## Decision

**The server is a Cloudflare Worker with one Durable Object for each vault**, in `cloud/` of this
repository. An object runs one request at a time and has an SQLite database of its own, which is all
that conditional writes and a list of changes need. One vault cannot reach another's records, because
they are not in the same database. There are no accounts and no e-mail: whoever holds a vault's key is
its owner.

### Keys

| Key | Made | Who has it |
|---|---|---|
| Vault key, 32 bytes, one for each *epoch* | with the vault, and again whenever a machine is removed | every machine in the vault |
| Name key, 32 bytes | with the vault, never changed | every machine in the vault |
| A machine's box key, X25519 | on that machine | that machine; the others know its public half |
| A machine's token, 32 bytes | on that machine | that machine; the server keeps its SHA-256 |
| Recovery key, 16 bytes | with the vault | the person, on paper or in a password manager |

They are kept in `.sync/` in the config directory, readable by the person only, as `device.key` is. What
they protect lies beside them unencrypted, so a keychain would add nothing.

### A record

One file is one record. Its **id** is a keyed BLAKE3 hash of its path under the name key. Its content is
whether it is a file or was deleted, the path and the text, padded to 512 bytes and sealed with
XChaCha20-Poly1305 under a random nonce. The vault, the id, the version and the epoch are authenticated
with it, so the server cannot pass one record off as another or an old version as a new one.

A write names the version it replaces, and the server refuses it if that is not the last one. The
machine then reads what is new, merges, and writes again.

### A new machine

A **door** is a secret of 16 bytes, shown as 28 letters and digits with a check byte. From it come, by
BLAKE3 key derivation, a name to find the door by and an X25519 key pair. The vault's keys and a word of
admission are sealed to that key (`crypto_box`) and left at the door.

- **From a machine that is in**, the door is open for ten minutes and lets one machine in. If the two are
  paired already, the code travels between them and nobody types it.
- **The recovery key** is a door that stays. Losing every machine and the recovery key loses the vault,
  and nobody can bring it back.

The server knows a door's name and not its secret, and 16 random bytes cannot be guessed offline. It does
not know the public half either, so it cannot leave another vault's keys there.

### Removing a machine

The machine that removes another makes the next epoch's key, seals it to the public key of each one that
stays and to the recovery key, and gives all of that to the server in one request, which also forgets the
removed machine. What was written before is not encrypted again: the removed machine had it.

### What travels

`sync::cloud::files` is the list, and what is not on it stays:

- projects by name, colour, GitHub login and repository, never by path;
- facts, session notes, lessons and the rooms they are in;
- scenarios, with their schedules off on a machine where nobody switched them on;
- plans and Favourites.

What is of no project goes only between machines that share all they have
([ADR-0034](0034-work-stays-on-its-machine.md)).

**A project travels only if the person said so**, for each or for all of them,
and its lessons stay with it. Rules, recipes, agent
profiles and limits never travel: they decide what may be done on *that* machine, and a machine must not
become less strict because another one is. The journal of runs stays too. Conversations
stayed at first, and travel since [ADR-0033](0033-conversations-are-on-every-machine.md).
Credentials are not in any of these files.

### One project that both machines had

Each made an id of its own for it, and sessions, tasks, rules and folders on both are kept under that id. So
no machine renames anything. The one that is asked, and answers that they are one, remembers which id of the
vault is which of its own, and translates where a record is sealed and opened. If both were in the vault
already, the lower id stays, so that two machines that answer at once choose the same one.

ADR-0007 asks before two projects become one, and so does this. Its ledger of answers is of the git sync
and does not travel here, as each machine answers for itself.

A project removed from one machine is not deleted in the vault: the others may have work in it. That machine
remembers that it does without it.

### When two machines changed the same thing

Facts, lessons and lists of lines take both changes. A record in JSON is merged field by field against
what both began from, and the later writer wins a field that both changed. A session note that both
changed is kept twice. A file deleted on one machine and changed on another stays.

## What the server still learns

The number of records and roughly how large they are, when each changed, how many machines there are,
their addresses, and which token wrote. Cloudflare learns the same. Neither learns a name, a path, a
project, or what a machine is called.

## What this does not protect from

- **A server that withholds changes** or answers with an older list to a machine that is new. It cannot
  forge a record, and a machine that is in notices a version that went backwards.
- **A removed machine whose owner also runs the server.** It knows the public keys, and could seal keys of
  its own to the others.
- **Anybody who can read the person's own disk.** The notes are there in the clear.

## Consequences

- ADR-0024 stands but for its server. `cowork-cloud` is not a project of its own, and the client and the
  server are tested against each other here.
- The free plan holds. A machine asks once a minute, 1,440 requests a day of the 100,000 the plan has,
  which the relay shares. A record may be 1 MB and a vault 200 MB.
- A vault can be made only with the token the app was built with, so strangers cannot fill the plan.
- Cloudflare can close the account, and then the machines still have everything, since the server only
  ever had copies.
- **An outside review is still needed before anybody but the author keeps data in it** (#590).
- Jira's sign-in through the browser is not part of this. It waits (#588).

## Alternatives considered

**Machines sync with each other over iroh, with no server.** Nothing to run or to review. Rejected as the
only way: a laptop and a desktop are often not on at the same time.

**Postgres and S3 on a rented server.** What ADR-0024 said. Rejected for now: it costs money and attention
that a handful of vaults do not need. The protocol does not depend on it, so it can still come.

**A private GitHub repository, as today.** Rejected by ADR-0024: the operator reads everything, and its
conflicts are git's.
