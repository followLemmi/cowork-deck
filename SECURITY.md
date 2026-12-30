# Security

## Report a problem

Use **Security → Report a vulnerability** on this repository's page. It reaches only the maintainer. Please
do not open an issue or a pull request for it.

Say which version, what you did, and what came of it. One person looks after this project: expect a first
answer within a week, not within an hour. Only the latest release is fixed.

## What to know before you rely on it

- **Agents run commands as you.** The deck asks before some of them and lets others through, by the rules of
  the project. It is no sandbox: what an agent may run can do what you can.
- **A paired machine or phone can do there all that you can:** run commands, and read and change files. Pair
  only what is yours, and unpair what you have lost, on the Machines page.
- **The encryption has had no outside review.** Machines talk over QUIC with a key for each device, through
  [iroh](https://www.iroh.computer/). What is synced is sealed before it leaves the machine. Both are described
  in [ADR-0023](docs/adr/0023-machines-reach-each-other-by-key.md) and
  [ADR-0024](docs/adr/0024-cloud-sync-is-end-to-end-encrypted.md), and nobody but the author has checked them.
- **The relay and the sync server can read nothing, but they see something:** which keys talk, when, and how
  much.
- **The phone's page is a web page.** Whoever serves it could serve another one. It is built from `phone/`, and
  you can serve your own.

## What counts

Anything that lets someone who is not paired in; that shows a token, a key or a conversation to who should not
have it; that lets a web page, a repository or an issue's text run a command the rules would have asked about;
or that opens what is synced. That an agent did something its project allows is not one of them, but do open an
issue if a default is wrong.
