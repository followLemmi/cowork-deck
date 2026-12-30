# docs/

What the repository writes down besides its code.

## Decisions — [`adr/`](adr/)

Architecture Decision Records, one per decision, numbered and never renumbered again after
the collision of September 2026 (`npm run adr:check` is what makes sure). This is the repo's
single home for them; nothing writes to `docs/architecture/`.

## Design — [`design/`](design/)

Both are of the window that went with #569, kept because ADRs argue from them by name:
[`design/true-ink/`](design/true-ink/README.md), its last palette, tokens and mockups, and
`design/slate-ember/`, the one before. The interface of today is described by
[ADR-0021](adr/) and measured by `npm run contrast`.

## Running it — [`daemon.md`](daemon.md)

Installing `cowork-deckd`, keeping it running under systemd or launchd, and updating it.

## A relay and a sync server of one's own — [`own-servers.md`](own-servers.md)

What they are for, how to put them on Cloudflare in one command, and how to share them.

## Agent contracts — [`agents/`](agents/)

How the skills consume this repo: [`issue-tracker.md`](agents/issue-tracker.md) (issues live in
GitHub, driven by `gh`), [`triage-labels.md`](agents/triage-labels.md) (the five canonical
triage roles), [`domain.md`](agents/domain.md) (single-context: one `CONTEXT.md` and one
`docs/adr/`).

## Images — [`images/`](images/README.md)

The README's screenshots, of the interface over invented data.
