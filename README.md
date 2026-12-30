<div align="center">

<img src="src-tauri/icons/128x128@2x.png" alt="cowork-deck" width="128" height="128" />

# cowork-deck

**One place for the work your coding agents do: on this machine and on your others.**

![Tauri v2](https://img.shields.io/badge/Tauri-v2-24C8DB?logo=tauri&logoColor=white)
![Rust](https://img.shields.io/badge/core-Rust-000000?logo=rust&logoColor=white)
![React](https://img.shields.io/badge/window-React-61DAFB?logo=react&logoColor=black)
![Platforms](https://img.shields.io/badge/platforms-macOS%20%C2%B7%20Linux-lightgrey)

<br />

<img src="docs/images/overview.webp" alt="The Overview page: two questions of a session with what was chosen meanwhile and a field for another answer, and sessions that wait for the person. Beside it a panel with the pages, the plans, and every session under its project." width="960" />

</div>

A session is a conversation with an agent that splits the work and hands it out. The deck shows who does what,
keeps everything they have to ask in one list, and brings you what is finished.

## Sessions

**You talk to one agent, and it hands out the work.** Begin a session in a project and write what you want done:
one thing or several, related or not, now or later. It makes small changes itself. Everything longer goes to
agents of its own, each in a git worktree on its own branch, as many at once as the machine can take.

**What it has to ask is a list, and the work goes on meanwhile.** Each question says what was chosen for now, and
is closed when you answer or agree. Only money, deleting for good, releases and messages to other people wait for you.

**A finished task is a card:** what changed, pictures of before and after, what was checked, and its pull request.
You accept it or say what to fix.

Agents are **Claude Code** or **Codex**, signed in the way they already are on your machine, or another
model server you name. Which model leads, which writes code and which only gathers is yours to say.

Sessions run in a small background service, so closing the window ends nothing, and they are taken up
again after a restart.

<img src="docs/images/session.webp" alt="A session in the dark theme: several things asked for in one message and how they were split. Beside it the questions it has, and its agents as connected blocks with what each does now." width="960" />

## Work

Jira Cloud and GitHub issues on one page, as a list or a board, with filters, saved views and the
tracker's own fields. Give an issue, or several, to a session, and it does what they say. **Plans** and **Favourites** are lists you
fill by hand from any board.

<img src="docs/images/work.webp" alt="The Work page on a Jira project: filters, a list of issues with type, state and assignee, an epic with how many of its parts are done, and a button to start each." width="960" />

## What else is here

- **Pull requests:** checks, reviews and the diff, and merging the commit you looked at.
- **Code:** open, search and edit the files of a project or of a task's copy.
- **Browser:** a real Chromium where the session runs. Point at an element to talk about it. An agent
  may use it only if you let it.
- **Automations:** scenarios you start by hand or on a schedule, and a journal of what ran.
- **Memory:** notes, facts and lessons as Markdown on your disk, written by a cheap model when a session
  ends, searched on your machine, and given to every agent.
- **Dictating:** say a message instead of typing it, in Russian or English, with the terms and the
  branches spelled right, at the computer or into your phone. It is recognised on your computer, which
  has to run Linux so far.
- **Other machines:** pair one once, by code or over SSH, and work on it from here with no ports opened. The deck and the agents on
  each are updated from here too.
- **Your phone:** point its camera at the code on the Machines page. It shows the same sessions, answers
  what an agent asks, and is told of a question while the page is closed. How it is built:
  [phone/README.md](phone/README.md).
- **A project's own rules:** its GitHub account, checks, and what agents may do in it.

<kbd>Ctrl</kbd>/<kbd>⌘</kbd> <kbd>K</kbd> goes to anything by name, and <kbd>Ctrl</kbd>/<kbd>⌘</kbd>
<kbd>Shift</kbd> <kbd>]</kbd> to the next session that needs you. <kbd>Ctrl</kbd>/<kbd>⌘</kbd> <kbd>Shift</kbd> <kbd>D</kbd> begins and ends
dictating.

## Your phone and your other computers

On one computer there is nothing to set up. Beyond it:

| | Works at once | Better, or only, with a server of your own |
|---|---|---|
| **Two computers** | Straight between them, or through a public relay where a network is in the way | A relay of your own is faster and steadier than the public ones |
| **Your phone** | Through a public relay | The same |
| **Sync:** the same projects, memory and conversations on each computer | No | Needs a server |

A release leads to nobody's servers: this project has no accounts and no company to pay for them. Your own
are free on Cloudflare and take one command:

```bash
git clone https://github.com/followLemmi/cowork-deck.git && cd cowork-deck
npm run servers
```

It prints one line. Paste it on each computer in **Settings → Your own servers**, and pair your phone again. A
friend can paste the same line and share your servers, not your data. Neither server can read what passes.
**[The whole guide](docs/own-servers.md)** says what the free plan holds, how to update them and how to take them away.

## What leaves your machine

What an agent sends to its own provider, what you ask of Jira and GitHub, and what passes between your
own machines, encrypted between them. The app asks GitHub now and then whether there is a newer
release, and installs it when you say so. The deck has no account and no telemetry. Tokens are kept in the
system's keychain or by `gh`. The encryption has had no outside review; [SECURITY.md](SECURITY.md) says what
to know and how to report a problem.

## Coming from 0.6

The terminal deck of 0.6 is gone. Its terminal sessions are listed on the Overview page, and each can go
on there. Quit it before you open this version: both use the same files.

## Install

Prebuilt bundles are on the [releases page](https://github.com/followLemmi/cowork-deck/releases): a
`.dmg` for macOS (Apple Silicon and Intel), an AppImage, `.deb` and `.rpm` for Linux. macOS and Linux only.

<details>
<summary><b>macOS says the app "is damaged"</b></summary>

<br />

It is not. That wording is Gatekeeper's, and what it means is that the app is not notarized — there is
no paid Apple Developer account behind this project, so macOS quarantines the download instead of
checking a signature. Clear the flag once:

```bash
xattr -cr /Applications/cowork-deck.app
```

System Settings → Privacy & Security → "Open Anyway" is the same decision through the UI. And if you
would rather not clear a flag Apple set on a stranger's binary — fair — everything in the bundle is in
this repository, and `npm run tauri build` produces the same app from source.

</details>

## Build and run

**Prerequisites:** [Node.js](https://nodejs.org/) + npm, a [Rust toolchain](https://rustup.rs/), the
[Tauri v2 system dependencies](https://v2.tauri.app/start/prerequisites/), and Claude Code itself.

```bash
npm install
npm run tauri dev      # hot reload
npm run tauri build    # a release bundle for this platform
```

**A second copy, side by side.** `npm run dev:instance` runs one more dev build beside the one already
open — the usual shape being a change under review in a worktree while trunk keeps running. It moves
the dev server off 1420 and, more importantly, gives that copy a config directory of its own: the
single-instance claim is a lock on *that directory* (`crates/cowork-core/src/instance.rs`), and two copies
sharing one would share a store, a run journal and the repository the sync cycle commits. So the second
copy starts with no workspaces and syncs nowhere, and its window title says which slot it is.

```bash
npm run dev:instance -- --dir .claude/worktrees/limit-dials   # port 1421, slot from that branch
npm run dev:instance -- --port 1422 --slot review             # a second one, beside the first
```

`--dir` is the checkout to launch, and it is an argument rather than "wherever the script lives"
because the branch being checked would not carry the script itself. `--slot` names the config
directory, defaulting to that checkout's branch, so a line of work keeps its state across runs. All of
it is a `--config` merge for that one run: `tauri.conf.json` is untouched.

```bash
npm test                                            # frontend (vitest)
npm run contrast                                    # every colour pair the design claims
cargo test --manifest-path src-tauri/Cargo.toml --workspace   # the core and the app (Rust)
```

> In a fresh clone or worktree, run `npm install && npm run build && bash scripts/stage-sidecar.sh
> --seed-only` once before `cargo test`: neither `dist/` nor `src-tauri/binaries/` is in git, and
> Tauri's build script fails while any sidecar declared in `bundle.externalBin` is missing from disk.
> `--seed-only` writes an empty placeholder for each of them, which is all a `cargo test` needs;
> `npm run tauri dev` and `npm run tauri build` stage the real ones themselves.

**The core is a crate of its own.** `crates/cowork-core` is everything the app does that is not a
window: sessions, tasks, GitHub, schedules, memory and the store. `src-tauri` is the window over it, and
the root of the workspace the two share. The core does not depend on Tauri, so `cargo test -p cowork-core
--manifest-path src-tauri/Cargo.toml` needs none of the system packages above and no placeholders.

**And it runs without a window.** `cowork-deckd`, in the same crate, is that core as a daemon, and the
window is a client of it. [`docs/daemon.md`](docs/daemon.md) is how to install it, keep it running and
update it. `npm run dev` and `http://localhost:1420` show the interface in a browser, over
invented data.

**Two environment variables**, both optional: `COWORK_CLAUDE_PATH` pins a `claude` that is not on
`PATH` (without it, and with none found, the app says so on startup), and `COWORK_GH_PATH` does the
same for `gh`.

**The memory sidecar** is a separate crate under `crates/cowork-memory`, with a target directory of
its own outside that workspace, so `npm run stage:memory` builds and stages it rather than the
script the other sidecars share. Its tests use a deterministic fake embedder; the ones needing the
real model are `#[ignore]`d.

**Both build hooks stage every sidecar**, through the same `stage:*` scripts, and that
symmetry is the point: `bundle.externalBin` declares four binaries, Tauri's build script refuses to
run while any one of them is missing from disk, and `src-tauri/binaries/` is not in git. A hook that
staged a subset would work only on a machine where somebody had once run the rest by hand — which is
exactly how a clean checkout came to be unable to start the app at all.

`dev` therefore stages the same `--release` binaries `build` does, rather than debug ones. It costs a
release compile of the sidecar trees on the first `dev` in a fresh clone, and again after a change to
a sidecar's own source; cargo caches both, so the everyday `dev` pays nothing. The alternative —
teaching the scripts a profile argument and staging debug builds — would buy back those minutes at the
price of two staging paths to keep correct and a `dev` session running sidecars that are not the ones
that ship. Neither is free; this is the one that cannot drift.

## Where things are written down

Two places and no third: **[GitHub issues](https://github.com/followLemmi/cowork-deck/issues)** carry the
work, and **[`docs/adr/`](docs/adr/)** carries the decisions worth outliving the issue that prompted
them. `CLAUDE.md` at the root is the contract for anyone, human or agent, sending a change, and
**[`CONTEXT.md`](CONTEXT.md)** is the vocabulary. [`docs/README.md`](docs/README.md) lists the rest. How
the screenshots are taken is in [`docs/images/README.md`](docs/images/README.md).

## License

[MIT](LICENSE)
