# CONTEXT — the vocabulary of the deck

`docs/agents/domain.md` asks that anything naming a domain concept — an issue title, a test
name, a refactor proposal — use the term as this file defines it, and not drift to a synonym.
This is that list. It says what each word means *here*, and where two words are deliberately
close it says what separates them, because those are the pairs that get confused.

It is not a description of the interface; the README is that, and it is the place to look for
what the app does. Nor is it a decision record: a decision and its reasoning go in
`docs/adr/`, and the entries below name the ADR where one settles the meaning.

## What a person sees

**Deck** — the app, and what it is called in the code. "cowork-deck" is the product.

**Overview** — the first page: what needs the person, then what is finished, then what runs.

**Work** — the page of trackers: Jira projects and GitHub repositories, their issues, and plans.

**State** — what a session is doing. Two are separate on purpose: *finished* has nothing owed, and
*needs you* is stopped until a person answers. Collapsing them would make the count a lie.

**Reading** — a number about a limit. It always carries its **source**, and that is a rule rather
than a habit: see ADR-0009.

**Shell** — a terminal of the person's own beside a session, in the folder it works in. The agent
neither sees it nor is told of it.

## What it is made of

**Host** — a machine that runs the deck's core. Work belongs to the host it started on, and
runs only while that host is on.

**Project** — one body of code, known by its repository and shown once however many hosts
have a copy. It has one tracker, one set of rules about what agents may do, and its own
facts. A project may exist before its repository does.

**Workspace** — a project's folder on one host, with a colour and a GitHub account. A project with copies on two
hosts has two workspaces.

**Task** — a piece of work with a result, given to an agent by a session. It holds its
conversation, its branch, its pull requests and, where there is one, the tracker issue it came
from. Follow-up work a week later is the same task. Not to be confused with a **card**, which
is an item in a tracker.

**Plan** — a list of issues a person put together by hand to follow, from any project. It is
theirs alone, starts nothing, and changes nothing in the tracker. It is not a
**pool**: no session sees it. In the code it is a **list**.

**Favourites** — the list that is always there and is filled by a star: what a person means to
get to and does not want to forget. An issue in it can have a note and a day to be reminded.

**Session** — a conversation in a project with an agent that orchestrates
(ADR-0035). It is drawn by the deck and is not a terminal, and it is the only thing a person starts.
It makes small changes itself and gives everything longer to sessions of its own, each with a task.

**Pool** — the tasks of one session, added at any time and related or not. The core keeps it,
and the agent changes it through tools.

**Question** — what an agent wants of the person, kept as a record: *waiting*, *decided* by the
agent for now, or *closed*. It is not an **approval**, which lets one command go ahead.

**Runtime** — the program an agent runs in, such as Claude Code or Codex. It brings its own
tools and login; the deck drives it and judges what it does. A project says which may see its
code.

**Endpoint** — where a runtime sends its requests to a model: its maker's own, or another
that speaks the same protocol. Chosen apart from the runtime (ADR-0020).

**Agent profile** — a runtime with its model, endpoint and settings under one name, kept on
one host. It holds no key, only where a key is read from. A project's agents start with the
profile chosen for it.

**Spawned session** — a session another session started. It is independent of its parent.
A **subagent** is the opposite: it lives inside the runtime that created it.

**Task branch** — the one branch a task has in each project it touches, with one pull request.
Its agent works in a copy of the project of its own.

**Recipe** — how a project's working copy is prepared and checked: setup commands, local files
to copy, services it needs, and the commands that decide whether it works.

**Action** — a command of a project that a person runs with one click, in the project's folder
and in every working copy of it at once. What a schedule starts is an **automation**, and what
decides whether a task works is the **recipe**.

**Secret** — a variable for the commands the deck runs itself, which are actions and a copy's setup.
It is a project's, or one working copy's in its place. An agent is told its name and never its value.

**Review** — a pass over a task's changes by an agent that did not make them, before they are
merged. The session asks for one where a mistake would cost, and its report says so where there was none.

**Heavy command** — one that can exhaust a host, such as a test run, a build or a container.
Heavy commands wait in one queue per host, whichever agent asked.

**Automation** — a saved prompt, what starts it, and the record of its runs. A run is a session
that only reads, or a **task** where the automation may change code. Each distinct `{{name}}` in the
prompt becomes a field when a person runs it, matched by letter rather than by ASCII. The code
calls its three parts by older names: **scenario** or skill, **schedule** and **journal**.

## Memory

**Note** — what a finished task leaves behind, written by a model, markdown on disk under
the workspace's directory. It is somebody's notes, indexed — not a record of truth. Its
`## TL;DR` is what a search reads first.

**Capture** — the one model call that writes the note: consented when the task is done, owed to
a queue, and charged to the user's own account. ADR-0014, ADR-0027.

**Fact** — a durable claim, one line in `Facts.md`, appended and never rewritten. Replacing
one marks the old line and puts the new one under it, so the corpus can still say when it
changed and to what (ADR-0004).

**Diary room** — where a lesson worth carrying to *another* project is filed. Rooms are
global on purpose: that is what lets a mistake made in one repository stop the same mistake
in the next.

**Corpus** — every note, fact and lesson on this machine, rooted at the config directory.
The markdown is the memory; the **index** is a cache that may be thrown away (ADR-0004).
A note's **date is its path** — `ws-1/Sessions/2026-08/31-topic.md` is the thirty-first, a
diary is a month — which is what lets a search ask for a period without the index keeping a
second copy of a fact the corpus already states.

**Sidecar** — a helper binary bundled beside the app: `cowork_report` (what an agent's hooks
run), `cowork_memory` (the indexer, and what hears a dictated message). The
indexer is a sidecar because `ort` links ONNX Runtime — ADR-0003.

## Between machines

**Vault** — what a person's machines share, encrypted, on a server that cannot read it (ADR-0032).
A **door** is a way into it: a code for one machine, or the recovery key. An **epoch** is the time
between two removals of a machine, each with a key of its own.

**Talk** — the copy of a conversation another machine holds (ADR-0033). It is read here, and **goes
on** as a conversation of this one.

**Config directory** — where the deck keeps everything on one machine. One core runs on it at a
time, and a lock in it holds that (ADR-0012).

## A word this project avoids

**"Project"** for a folder. In the code, a symbol or a test name for a project's folder on this
machine is `workspace`; the interface says project, since a person thinks of the code and not of
its copies.
