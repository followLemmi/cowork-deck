# Running the core without a window

`cowork-deckd` is the deck's core as a program of its own: sessions, schedules, the run journal, tasks
and memory, with nothing on screen. It runs on a machine nobody is logged in to, and what it started
goes on when the last client leaves. [ADR-0019](adr/0019-the-core-is-a-daemon-and-the-window-is-a-client.md)
is why it exists.

The app is a client of it: the window starts a daemon when none is running, and closing the window ends
nothing. The window before this one, `cowork-deck --old`, carries a core of its own. It and the daemon
take turns on one config directory, and whichever starts second is refused, so with the daemon running
it exits at once and says so only on the terminal. The daemon listens on this machine only (a socket in
the config directory). It does not run the sync through a git
repository, which goes on only while the old window is open; its own is under [Sync](#sync).

## Install

### From another machine, over SSH

A machine in your SSH config can be set up from one that already runs the deck: on the Machines page,
or with

```bash
cowork-deckd setup <ssh host>
```

It copies this machine's `cowork-deckd` and helpers to `~/.local/lib/cowork-deck` there, installs the
systemd unit or launchd agent below, starts it, and pairs the two machines. Nothing has to be run on the
other machine, and no password is asked for: ssh signs in with your key and agent, through your jump
hosts. A host ssh does not know yet shows its key's fingerprint first, and only that key is added to
your known hosts once you confirm it. `cowork-deckd remove <machine id>` takes it off again; what it kept
in its config directory there stays.

For now the other machine has to be of the same kind as this one, Linux or macOS on the same processor,
because it gets this machine's own build. On Linux, the service outlives your SSH connection only with
lingering on; the deck turns it on where it is allowed to (`loginctl enable-linger`, or `sudo -n`) and
says so where it is not.

### By hand

It is not in the release bundles yet, so it is built from a checkout. It finds its helpers beside
itself, so the four go in one directory.

```bash
cargo build --release --manifest-path src-tauri/Cargo.toml -p cowork-core
cargo build --release --manifest-path crates/cowork-memory/Cargo.toml
mkdir -p ~/.local/lib/cowork-deck
install -m 0755 src-tauri/target/release/{cowork-deckd,cowork_report,cowork_task} \
  crates/cowork-memory/target/release/cowork_memory ~/.local/lib/cowork-deck/
```

Neither build needs the system packages the app does. `cowork_memory` may be left out, and then
everything works but memory.

By default the daemon uses the app's own config directory: `~/.config/ca.jvl.coworkdeck` on Linux,
`~/Library/Application Support/ca.jvl.coworkdeck` on macOS. `--dir` names another.

## Keep it running on Linux

`~/.config/systemd/user/cowork-deckd.service`:

```ini
[Unit]
Description=cowork-deck core

[Service]
ExecStart=%h/.local/lib/cowork-deck/cowork-deckd
Restart=on-failure
RestartSec=5
# The daemon ends its own sessions, and gives each a moment to leave cleanly.
KillMode=mixed
TimeoutStopSec=30

[Install]
WantedBy=default.target
```

```bash
systemctl --user daemon-reload
systemctl --user enable --now cowork-deckd
loginctl enable-linger      # or it stops when you log out, and does not start at boot
journalctl --user -u cowork-deckd -f
```

## Keep it running on macOS

`~/Library/LaunchAgents/ca.jvl.cowork-deckd.plist`, with your own home directory written out, because
launchd does not expand `~`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>ca.jvl.cowork-deckd</string>
  <key>ProgramArguments</key>
  <array><string>/Users/you/.local/lib/cowork-deck/cowork-deckd</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ExitTimeOut</key><integer>30</integer>
  <key>StandardOutPath</key><string>/Users/you/Library/Logs/cowork-deckd.log</string>
  <key>StandardErrorPath</key><string>/Users/you/Library/Logs/cowork-deckd.log</string>
</dict></plist>
```

```bash
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/ca.jvl.cowork-deckd.plist
```

A launch agent belongs to a login, so a Mac nobody logs in to has to log in by itself after a restart
(System Settings, Users & Groups). macOS keeps the login keychain, which is where Claude Code keeps its
credentials there, closed until then, so a daemon started earlier would have agents that cannot sign in.

## Look at it, and update it

```bash
~/.local/lib/cowork-deck/cowork-deckd status
```

says which release is running and what each session is doing.

**Stopping the daemon ends its sessions**, and so does updating it. A conversation is not lost: it is on
disk and can be resumed. Work in the middle of a turn is. So look at `status` first. Then build and
`install` as above, over the old files (a running program keeps the copy it started from), and restart:

```bash
systemctl --user restart cowork-deckd                       # Linux
launchctl kickstart -k gui/$(id -u)/ca.jvl.cowork-deckd     # macOS
```

A client and a daemon of different releases work together as long as they speak the same version of the
protocol. When they do not, the client says which of the two to update.

## Started by the app

The other way to have it running is not to install it at all. An app that attaches finds the daemon of
its config directory, or copies the one it came with to `bin/<release>` there and starts it. That one
writes its log to `run/deckd.log` in the same directory. After an update it is replaced by the new one
as soon as it has no session running. One that systemd or launchd started is left alone, whatever its
release. No released app attaches yet.

## Notifications

A session that needs an answer, stopped with an error or finished is told of once. While a window is
attached that window does it, for every machine it reaches, and not for
the session on its screen. While no window is attached the daemon does it on its own machine, with
`notify-send` on Linux and `osascript` on macOS; a server with neither stays silent. What to tell of is
chosen in the menu at the top of the sidebar, and kept in `notices.json` on the machine the window is on.

A click on a notification of the window brings it to the front with that session, on Linux. On macOS it
brings the app to the front.

## Other machines

Another machine reaches the daemon by its key, from any network, with no port opened and no VPN
(ADR-0023). Each machine has a key in `device.key` of its config directory, readable only by its owner.
The daemon lets in only the machines in `devices.json` beside it.

A machine is added there by a code. On the machine that is to be reached:

```bash
cowork-deckd invite
```

prints a ticket. On the other machine, `cowork-deckd pair <ticket>` pairs it. The code is good once and for
ten minutes, and three wrong guesses end it. **A paired machine can do there all that you can**: run
commands, read and change files. It cannot pair or unpair others. Only someone at the machine itself can.

```bash
cowork-deckd devices                 # the machines paired with this one
cowork-deckd unpair <machine id>     # take one off; what it has open is closed at once
cowork-deckd status --on <machine id>   # from a paired machine: is it there, and how is it reached
```

The new window does the same on its Machines page, and `pair` keeps the machine in `hosts.json`: the
window connects to every machine in it when it starts, and once a minute tries those that did not answer. The
sidebar has a group for each, which can be folded away, with whether the connection is direct, relayed or over
SSH; the overview, the finder and the count of what needs you are of all of them (ADR-0034). Opening something
of a machine makes it the one that is looked at, and the pages at the top of the sidebar are of that one. While
another machine is looked at, its daemon answers everything; what is paired is still this machine's own.

The connection goes straight between the two machines where it can, and through a relay where it cannot.
The relay forwards what it cannot read: it sees which keys talk, when and how much, and never what is said.
It is our own (`relay/`), which a release is built to use; the lookup that finds a machine by its key is
iroh's. A daemon with nothing paired opens no connection at all until a code is asked for.

Some networks let neither through. A machine that was set up over SSH is then reached over SSH: when the
connection has not been made in four seconds, `ssh <host>` is started beside it, runs `cowork-deckd --stdio`
there, and carries the same protocol; whichever gets through first is used. Its ports are forwarded by ssh
too. The window says "SSH" where it otherwise says "direct" or "relayed", and it goes back to the peer
connection when it next reconnects and that works again. Setting a machine up needs nothing but SSH either. The host's list of paired machines holds here as
well: unpairing closes such a connection within a second or so. It does not take the SSH key off that
machine, and whoever can sign in there can do all that its user can.

```bash
cowork-deckd relay                   # which relay this machine goes through
cowork-deckd relay set <url> < token # another one, with its token on standard input
cowork-deckd relay public            # iroh's public relays
cowork-deckd relay default           # back to the one this release was built with
```

A change is read when the daemon and the app next start, and is kept in `relay.json`. A host's ticket
names its relay and token, so a machine paired with it goes through that relay to it; after a host
changes relay, pair its machines again. A build given no relay of its own uses iroh's public relays.

## Projects

A project is added from the window by choosing its folder. The daemon lists the folders of its own machine,
so this works the same for a machine the window is only connected to. A repository can also be fetched
there by its address, over `https` or `ssh`, with whatever git on that machine signs in by; nobody can be
asked for a password, so a repository git has no access to is refused with what git said. A project that
sync brought from another machine has no folder until it is given one.

Removing a project takes it off the list and touches nothing on disk. One with tasks that are not done
stays. Where [sync](#sync) is on, the other machines keep theirs.

## Sync

To work on a machine that is on, [pair it](#other-machines); that needs no sync. The sync keeps copies of
chosen projects on the other machines, with their conversations and memory, so that they are there while a
machine is off ([ADR-0032](adr/0032-each-person-has-a-vault-on-cloudflare.md),
[ADR-0034](adr/0034-work-stays-on-its-machine.md)). It is off until it is turned on, under
Settings, and shares nothing until a project is chosen. What is of no project, which is the plans, and the
automations and chats about none, goes only between machines that share all they have. The daemon then asks the server once a minute what is new, and at once when something is changed
there. A machine without a window takes part too.

- **The server** is the one the build was given (`COWORK_SYNC_URL`, `COWORK_SYNC_TOKEN`), or the one that
  `sync-server.json` in the config directory names, as `{"url", "token"}`. [`cloud/`](../cloud/README.md) is
  its source. Without one, nothing about sync is shown.
- **A machine joins** with a code from one that is in, good once and for ten minutes, or with the recovery
  key, which is shown once when the sync is turned on. One this machine already [reaches](#other-machines) is
  added with a press, and the code goes over that connection.
- **A project that comes** has no folder until it is given one, and its automations do not run by themselves
  until they are switched on there.
- **A project that is on both machines already**, of the same repository, is asked about. As one project it
  keeps its folder, its name and its sessions on each, and the memory is put together. Until it is answered,
  the one here is not shared.
- **Removing a project** from one machine leaves it on the others. Not sharing it any more leaves it on all of
  them and deletes it from the server.
- **A conversation** ([ADR-0033](adr/0033-conversations-are-on-every-machine.md)) of a project that is shared
  can be read on every machine, also while the one it is held on is off. It is sent within seconds of the end
  of a turn, and once a minute while the agent works. Whoever writes in it on another machine goes on with it
  there, as a chat that begins with all that was said and with the runtime that machine uses. The first one is
  not touched, and is listed again only when somebody writes in it. A chat about no project is shared where all
  projects are. Files that were attached stay where they were sent from.
- **What goes wrong** is said on the page about it and in the sidebar. A round that failed is tried again
  with the next.

`read_vault` says all of it, and `vault://changed` that it is to be read again. `make_vault{every}` answers
with the recovery key, `join_vault{code, every}`, `sync_vault`, `leave_vault`, `erase_vault`,
`invite_to_vault`, `add_to_vault{machine}`, `renew_vault_key`, `remove_from_vault{machine}`,
`share_project{workspaceId, travels}` (no id means all of them), `bring_project{workspaceId}` and
`answer_alike{came, mine, same}` are the rest. `list_talks` has the conversations of the other machines,
`read_conversation` reads them as it does one's own, and `go_on{session, text, files}` goes on with one. What lets a machine in, puts one out or ends the sync for all
is done at the machine itself and not from a paired one.

What the daemon knows of the vault, its keys among it, is in `.sync/`, readable by its owner only.

## Conversations

A chat with an agent is run by the daemon, which talks to `claude` itself and shows no terminal. What was
said is kept in `conversations/` in the config directory, two files for each, and clients are sent it from
there. The process behind a chat ends after ten minutes without work and is started again by the next
message. A turn that stopping the daemon cut off is marked as such, and the conversation goes on from it.

Files can go with a message: chosen with `+`, pasted, or dropped on the window, up to 50 MB each. They are
carried to the machine the agent runs on, so this works for another machine too, and are kept in
`conversations/files/` there until the conversation is removed. The agent is told where they are and reads
them itself. One that was attached and never sent is deleted after a week. A path pasted instead of a file is
refused while another machine is looked at, because the agent there could not read it.

A link to `localhost` that an agent on another machine wrote opens here through a forward of that port, as
the line of ports does.

A chat changes nothing: every tool the agent calls is judged before it runs, by the rules in
`crates/cowork-core/src/conversation/chat.rs`, and what is not known to only read is refused.

## A shell beside a session

A project's chat, a task and a session of the old interface each have a shell of their own: the terminal
button in the bar, or `Ctrl+`` `. It is the person's login shell, on the machine the session is on and in
the folder it works in, for a task its copy. The agent neither sees it nor is told of it.

Hiding it, going to another session and closing the window leave it running. Ending it, or `exit`, leaves
the session as it is. It ends by itself when the session is removed or its folder is deleted, as a task's
copy is when the task is done. Eight can be open on a machine at once.

A file or a picture that is dropped on it or pasted into it is copied to that machine first, as an attached
one is, and its path there is typed. The copy is deleted after a week. A file of the machine the window is
on needs no copy when its path is known, and then that is what is typed.

## Tasks

A task has a copy of its project to itself, so that its agent may change files while you work in yours. The
copy is a git worktree in `<project>-tasks/`, beside the project, on a new branch from the main branch of
its remote. It is made when the agent first needs it. If the remote does not answer within fifteen seconds
the copy starts from what is known of it, and the conversation says so.

In the copy the agent may do anything without asking. It asks before it pushes, opens or merges a pull
request, works with containers, databases or servers, or writes or deletes outside the copy. The rules are
in `crates/cowork-core/src/conversation/task.rs`. They recognise how an agent goes about these things in the
open, and are no protection from a script that does them out of sight.

Finishing a task deletes its copy and leaves its branch. A copy with changes that are not committed stays.
The next message makes the copy again.

### The tracker

A workspace has one tracker or none (ADR-0025): cards in a folder, or the issues of a GitHub repository, which
is the workspace's own or another one named as `owner/name`. `save_tracker{workspaceId, tracker}` sets it, and
`null` takes it off. It moves nothing: cards and issues stay where they are, and a task keeps the issue it was
made with. Branches and pull requests are always those of the workspace's own repository.

It is stored as the list `providers`, because an older version reads a list and would make no tracker of
anything else. Another repository is stored as `{"type": "github-repo", "repo": "owner/name"}`, which an older
version keeps without using it; a field beside `github` it would have ignored, and used the wrong repository.
A list with several entries is kept as it is and none of them is used until the person chooses one. A tracker
that this version does not know is kept in the same way.

#### Jira

`{"type": "jira", "account", "site", "project", "filter"?}` is a project of a Jira Cloud site. `filter` is a
condition in JQL that narrows it, for a project in Jira that holds the work of several workspaces. It is checked
to be closed in itself, so that it cannot reach out of the project it stands beside. `save_tracker` asks Jira
whether the account can read the project and whether the filter is one, and saves nothing if not.

`connect_jira{site, email, token}` connects an account, and is how one gets a new token. The site has to be one
of Atlassian's own addresses. The token is tried before anything is kept, and then goes into the system's
keychain (ADR-0001), or, on a machine without one, into a file only its owner can read, in `jira-tokens/`. The
account says which, in `held`. `list_jira_accounts`, `remove_jira_account{id}`, `list_jira_projects{account,
query}` and `check_jira{scope}`, which names what the account may not do there, are the rest. Nothing answers
with a token, writes one to a log, or puts one in a session's environment. Neither the accounts nor a tracker
that names one travels with sync: the other machine connects its own.

Jira answers a wrong token and an expired one alike. The deck tells them apart by when it happens: one that was
never accepted is wrong, and one that worked when the account was connected has expired or was revoked. A token
with scopes is refused by the site itself and works through `api.atlassian.com`, which is found out when it is
connected. Text goes to Jira and comes from it as Markdown.

What is done with a session's own shell is as with any other secret of the person's: a process of the same user
can ask the keychain too. The deck gives it no way there and no hint.

##### The Work page

The person's page shows every project and board the account can open, and every repository of GitHub (ADR-0030). The workspace's scope does not narrow it
(ADR-0025), and no agent has a tool for any of this.

- `list_jira_boards{account, project}`, and `open_jira_board{account, board}`: the board's own columns with the
  states in each, its running and coming sprints, and its filters.
- `list_jira_cards{account, board, project?, sprint? | backlog?, filters}`: up to 500 cards in the board's order,
  and only those of `project` where it is named, since one board may hold the work of several. On a board
  without sprints, what was done more than two weeks ago is left out.
- `list_jira_issues{account, jql}`: up to 500 issues that a query finds. It needs no board. What is wrong with the
  query is said in Jira's words.
- `list_jira_fields{account}`: all that issues can be looked for by, the site's own fields included, and
  `list_jira_choices{account, field, typed}` for the values of one. `list_jira_filters{account}`: the filters the
  person keeps in Jira.
- `list_jira_parts{account, key}`: the issues that name this one as their parent, in any project. What the two are
  called is the site's own business. `count_jira_parts{account, keys}` answers for up to a hundred issues with how
  many parts each has and how many are done, and leaves out those without any.
- `find_jira_issues{account, query, project?}`: by key, or by words. Signs of JQL in the words mean nothing.
- `open_jira_issue{account, key}`: the text, the attachments, what it is linked to, the last hundred comments and where it can go.
- `list_jira_moves`, `move_jira_issue{transition}`, `rank_jira_issue{before | after}` and `comment_jira_issue{body}`
  change an issue at once: the person did it by hand, so nobody is asked.

- `list_jira_people{account, key}` for who can be given an issue, or any of a project where `key` is one, and
  `find_jira_people` for anybody of the site. `assign_jira_issue{person | null}`.
- `list_jira_types{account, project}` and `read_jira_form{account, project, type}`: what can be made in a project and
  what is filled in for it. `read_jira_fields{account, key}`: what this account can change in an issue, with what
  stands there. A field is told by its `kind`, one of a dozen shapes, since every site makes its own. `other` is one
  that can only be filled in in Jira, and `rough` a text with things in it that would be lost here.
- `edit_jira_issue{key, fields}` and `create_jira_issue{project, type, fields, sprint?}`, where a field is `{id, kind,
  value}` and a value that is chosen is its id. `astray` in the answer to the last says why the issue, which is made
  by then, is not in the sprint. A move of `list_jira_moves` says in `needs` what has to be given with it, and
  `move_jira_issue` takes `fields` too.
- `list_jira_relations{account}` and `link_jira_issues{relation, from, to}`, where `from` stands to `to` in the outward
  words of the relation; `unlink_jira_issues{link}`. `attach_jira_file{key, file}` for a file that `attach_file` has
  carried over, and `detach_jira_file{file}`. `rewrite_jira_comment{key, comment, body}`, `remove_jira_comment`,
  `watch_jira_issue{key, on}`, `list_jira_changes{key}` for the last hundred, `list_jira_time{key}` and
  `log_jira_time{key, time, note?}`.
- `read_jira_issues{account, keys}`: issues by the keys they were asked for by. One that was moved answers to the key it
  had, one that is gone is left out. `read_jira_news{account, key, since}`: how many comments and changes others made
  after `since`, and the state they put it in. What the account did itself is not counted.
- `read_jira_picture{account, id}`: an attached picture of up to 5 MB, told by its first bytes. SVG is none.
- `read_jira_face{url}`: somebody's picture, by the address an answer gave as `picture`. It is public, so the token
  is not sent, and only the hosts where Atlassian keeps such pictures are asked.

Plans and Favourites (ADR-0031) are lists of issues, kept in `plans.json`. An issue in them is `{site, key}`, by its site
because an account that is connected again is another. `read_lists` gives all, Favourites (`favourites`) first, and every
change answers with all of them as they are then: `make_list{name}`, `save_list{id, name, by, finished}`,
`remove_list{id}`, `put_in_list{list, items, before?}`, `take_from_list{list, item}`, `place_in_list{list, item,
before?}`, `note_in_list{list, item, note, remind}` and `saw_issues{issues: [{site, key, updated, parts}]}`, which says
what the person has seen. On the day of `remind`, from nine in the morning, the daemon tells of it on its own desktop,
once, unless notices are off or the issue is done.

`start_task{workspaceId, issue, jira}` begins the work of an issue of any project, read by the account `jira`. Which
workspace it was is kept by site and project, in `jira-code.json`, and `read_jira_code{account, project}` answers
with it. The window asks only where no one workspace is bound to the project and nothing is remembered.

What the issue is a part of becomes a goal then (ADR-0030): `list_goals` gives it an `item`, `{site, key, url}`, and it is
one goal whatever workspaces its tasks are in. Work that was begun on the whole of it before joins it. The tracker says
what it is called and how many of its parts are done, so neither is kept as the goal's own.

`start_parts{parts: [{account, issue, workspaceId}], atOnce, text?}` starts several, up to twenty, with one to three at
work at once. All are read first, and nothing is made if one cannot be. Each becomes a planned task under its goal, and
as many begin as there is room for. The next begins when one that was begun has a pull request. What the tracker says is
blocked by another issue is passed over until that is merged, or is done where no task here is the work of it; that is
asked again each time there is room, and where it cannot be asked the part waits. A task that was marked done with nothing
merged frees nothing until its issue is done too. `list_queues` gives what is not all begun, as `{id, atOnce, held,
tasks, why?}`, kept in `queues.json`, and it is looked at after every look at the pull requests, so a restart loses
nothing. `change_queue{queue, held?, atOnce?}` pauses one, lets it go on or changes how many; `remove_task` takes a part
out. The person may begin any of them before its turn with `start_planned`.

The agent of a part is told its own issue in full, the text of what it is a part of, and of the other parts only their
names and states. `start_conversation{workspaceId, issues: [{account, issue}], text}` is the start that does no work: a
chat that is told what the issues say.

An issue in Jira follows the work on it where a person said how for its project. `read_jira_states{account, project}`
answers with the project's `states` and, if that was said, `ways: {started, review, done}`, each a state's name or `null`
to leave the issue where it is. `save_jira_states{account, project, ways}` keeps them, by site and project, in
`jira-states.json`, and `ways: null` moves nothing any more. Saving them is the approval for those moves; without it no
issue is moved. An issue is moved once for each stage: when the work begins, when its pull request is open, and when it is
merged with no other task still at the same issue. A pull request that is closed unmerged takes it back to the first.
What a person does to the issue in between is left alone, and one that is done is not taken back. Where Jira's workflow has
no way there, or wants something filled in, the task says so and that is not tried again; where Jira does not answer, it
is tried after the next look at the pull requests. A task's branch begins with the key of its issue, `SHOP-12-…`, or with
its number on GitHub, and its agent is asked to keep the key. On GitHub nothing is moved: merging closes the issue.

The same methods answer for GitHub where `account` is `github:login@host`, in the same shapes. A project is a
repository, `owner/name`; an issue is `owner/name#12`; a milestone is an item with parts, `owner/name/milestone/3`; and
`jql` is GitHub's own search. `reach_github` says which accounts `gh` is signed in with, as `{found, accounts, code}`,
where `code` names the repositories that the projects here are copies of, so that the window need not ask. The core goes
through `gh` and keeps no token of GitHub. What GitHub has none of is left out: `lacks` in an opened issue names it, no
repository has boards, and an issue is open or closed.

A card can go only where Jira's workflow lets it, which is read when it is picked up. Boards are a part of Jira
with scopes of its own, so a token with scopes that does not cover them opens issues and no boards.

#### What an agent can do

An agent whose project has a tracker is given four tools for it, on the `cowork` server that also has those for
[other sessions](#sessions-that-start-sessions): `list_issues`, `read_issue`, `create_issue` and `move_issue`.
None of them takes a tracker, a project or a repository. The core takes the tracker from the workspace the
conversation is in, so an agent has no way to name another, and an id that is not of that tracker is not found.
That holds for another project's card in the same folder too. A session that reviews has none of them.

Reading asks nobody. Filing an issue and moving one ask the person every time, in a chat and in a task alike,
with the text or the issue's name and the tracker in view. What was allowed is done once, and a call that comes
in any other way is refused. An issue has to have been read before it is moved, which is how the question can
say what it is called. A card that an agent filed carries `origin: session` and the session's id; GitHub has no
place for that. The scope is a guard and no sandbox: an agent with a shell can still run `gh` itself, and a
command that changes something on GitHub is asked about as any other is.

An agent whose task is the work of an issue in Jira or on GitHub has two more, whichever tracker its project has:
`comment_on_issue{text}` and `add_part{title, body, under}`, where `under` is `issue` for a part of its own issue or
`goal` for one beside it. Neither takes an id or a site: the core knows which issue the task is the work of. The person
sees the text and where it goes, and each is done once, under their account, only when they allow it. The type of a
part follows from the level it is to be on. A site that wants more filled in refuses it, and the agent is told why.

### From an issue

`list_issues{workspaceId}` lists the open issues of the workspace's tracker: a folder of cards, or GitHub
through `gh`. `start_task` with `issue` set to one of their ids begins a task that is the work of that issue.
The issue is read before anything is made, and a task whose issue cannot be read is not begun. The task is
named after the issue, keeps its id, title and address, and its agent is told what the issue says. Where the
issue is on GitHub the agent is also asked to write `Closes <owner>/<name>#<number>` in the pull request, so
that merging it closes the issue, whichever repository it is in.

### From a plan

A chat's agent that is asked for a plan ends its answer with a fenced `plan` block, which the window shows as
a card the person edits. `create_plan{chat, plan}` makes it: a goal (`list_goals`) and a task for each step,
each with an issue in the workspace's tracker if it has one. Nothing starts. A planned task is listed with
`planned: {brief, after}`, where `after` names the tasks whose pull requests it was to wait for, and has no
conversation and no copy yet.

`start_planned{task, text?}` begins one. Its agent is told the goal and its tasks in order, what the
discussion settled, and the issue, and is sent `text` or else the brief. Not the chat itself: what the
discussion settled is a summary of it, made once, in the background, by the cheap model that writes memory
(`claude -p --model haiku`). Without it a task still has its brief and its issue.

A goal runs its tasks one at a time once the person has begun one of them. When none of its begun tasks is
at work, because each is in review or merged, it starts the first planned one, unless that one waits for a
task that is not merged yet. It looks after every look at the pull requests, once a minute, and when a task
is marked done; its note says why it started. `hold_goal{goal, held}` pauses a goal, so that its next task
waits for the person, and lets it go on.

Any agent asked to make a task of something on the side ends its answer with a fenced `task` block, shown as a
card. `plan_task{session, title, brief}` makes one planned task in the conversation's workspace, with its
issue. It joins the goal of the conversation's task, or the newest goal made of the chat's plans, and is
otherwise in none. Nothing starts and the conversation goes on.

### Tests, builds and containers

Several agents that run the test suite at once can freeze the machine, and none of them sees the others, so
the daemon decides when such a command runs (ADR-0028). Its hook recognises tests, builds and containers by
how they are usually written (`npm test`, `cargo test`, `pytest`, `make`, `docker compose up` and the like)
and by the checks of the project's recipe, and holds each one until the machine's queue lets it run: one at
a time. `list_heavy` says what runs and what waits, and the overview shows it.

- One that waits nine minutes is refused, with what holds the machine, rather than let through: the hook
  may take no more than ten.
- The same command on the same files, by git's account of what is committed, changed and new, is not run
  again by another conversation within half an hour. It is refused with the end of what the first printed.
  Its own conversation may run it again.
- A subagent may not run one, and one may not run in the background, where its end cannot be seen.

A heavy command hidden in a script is not recognised; the memory share below still holds it.

### What the agents may take of the machine

The rest of ADR-0028. Every number is a setting of the machine, in `limits.json` in its store:
`read_machine` says them with what is at work and how much memory is left, and `save_limits{limits}`
changes them. The overview shows them and lets the person change them.

- **Places.** An agent at work holds a place from the message it is given to the end of its answer: three at
  once that change code (tasks) and four that only read (chats). A message that finds none waits, says
  "Waiting for room on this machine", and goes in the order it came once a place is free. Stopping it then
  gives up its turn. While less than a tenth of the memory is left, nothing new begins, unless no agent at
  all is at work.
- **Memory and processor.** On Linux every agent process starts with `systemd-run --user --scope` in
  `cowork-agents.slice`, which holds all of them and what they start to 75% of the memory and gives the
  processor to the person first (`CPUWeight=20`). It needs no administrator, and the share is set on the
  slice again whenever it changes. Without a user's systemd, and on macOS, there is no such share, and the
  overview says so. Everywhere the agents' processes start ten steps lower in line for the processor.
- **Containers.** Docker's daemon runs them, so neither the slice nor ending an agent reaches them.
  `docker run` and `docker compose up` ask the person first, unless the recipe's checks have them. A
  `docker run` runs with the task's label and the limits of one container (4 GB and 2 processors) unless
  it sets its own. When the task is removed, its containers go with it: those with its label, and those
  Compose started in its copy. Compose's own are not limited.

### Sessions that start sessions

Where a project's rules let its agents do it, each of them gets a tool server named `cowork` (ADR-0026),
carried by `cowork_report tools`. It works the same for every runtime. An agent can:

- **`list_projects`**: the projects of this machine, with the profiles and runtimes each may be worked on with.
- **`start_sessions`**: start one or several, each with a title, a prompt, a project, a profile and a model,
  as a chat that only reads or as a task with its own copy and branch.
- **`list_sessions`**, **`wait_for_sessions`** and **`stop_session`**: only those below its own. Waiting costs
  no tokens, frees the agent's place on the machine, and gives it each session's last message.

One call of `start_sessions` is a plan. The person sees who does what, where and in what, and approves or
refuses it as a whole. What was approved is started once. No rule or profile skips this question.

**A started session never may do more than the one that started it.** A chat starts only chats. Of the rules
of every project above it and its own, the stricter one counts for each approval, and so does the stricter
way of working unasked. A runtime the target project does not allow is refused.

**They write to each other.** Every session of a tree, the one a person began included, can write to any other
of it with **`send_message`**, whatever runtime each one has. One that may start none gets this tool and
`list_sessions` only.

- The receiver is told which session wrote it, that it is not the person's word, and that it approves nothing.
  A message never answers a question: a session that waits for the person goes on waiting.
- It waits while the receiver works, and starts its next turn. One in `wait_for_sessions` gets it at once,
  as what that call returns.
- To a session the person stopped, or one that may not go on, it waits for the person. Both conversations show
  it as waiting, and the person can let it in or remove it.
- After `treeMessages` of them without a word from the person to any session of the tree, 20 unless changed,
  the next is put to the person. They let the sessions write as many again, or have them finish.

Three more numbers in `limits.json` hold for everything one session set off, together:

| | |
|---|---|
| `treeAgents`, 4 | how many may be at work at once |
| `treeDepth`, 2 | how deep sessions start others |
| `treeTokens`, 2 million | what they may use before the person is asked again |

Going over the first two is refused, and the agent is told which limit and what to do instead. When the
tokens are used, the next tool call of any of them waits for the person, who lets them use as much again or
has them finish with what there is. The tokens are what the runtime reports for a session and its subagents,
without what was read from the cache.

`stop_conversation{session, below}` stops a session, and with `below` all it set off. Without it they go on,
which the window asks about. The end of a started session is no notification while the one that started it is
at work.

#### On other machines

A session can start others on any machine its own is paired with, in the projects there. `list_projects` names
those machines and, given one as `machine`, asks it for its projects and agents. `start_sessions` then takes
the `machine` too, and the plan shows it. Pairing goes one way, so only the machine that starts a session ever
calls the other:

| Method | For |
|---|---|
| `far_projects` | the projects there and who may work in each |
| `far_start` | start one, under an id the caller chose |
| `far_message` | hand over a message |
| `far_stop` | stop one, with what it started |
| `far_ask` | how they stand and what they wrote. Held for up to 25 seconds while something is at work and nothing is new |

They answer only another machine, and only about the sessions it started. `list_far` is for a window: the
sessions started from here on other machines, and the messages that wait for a machine. `say_far{session, text}`
and `stop_far{session, below}` are for a window too: what `send_message` and `stop_conversation` are here, for
one there, be it one started from here or one that one of those started. They say so when the machine cannot
be reached, and nothing is kept for later.

- **What it may do.** It keeps to the rules of its project there and of everything above it here, whichever is
  stricter. The latter come with every `far_ask`, so a rule made stricter holds there within half a minute
  while it works.
- **Limits.** It is counted on both machines, on each against that machine's own limits.
- **Messages** go between a session and the one that started it. One that cannot be delivered is kept in
  `far.json` of the machine it was written on, is shown as waiting, and is delivered once.
- **Out of reach.** Its sessions are shown so and go on there. They are tried again after 3 seconds and then ever more
  rarely, up to every 2 minutes, and after an hour every 10. `wait_for_sessions` stops waiting after 2 minutes
  of it and says so.
- **At rest.** With nothing at work there, the connection is let go of and the machine is asked once a minute,
  after an hour every 10. So a relay carries nothing for sessions that are done.
- **A branch** made there is there. It gets here as any other does, by being pushed.

#### Everyone who is working

`read_agents` is what a window draws the tree from: `agents` are the sessions at work and those of any tree, on
this machine and on others, each with its `parent`, state, runtime, model, tokens, how long it worked, its
subagents and the `step` it is at (the tool and what that is about, or what it asks a person); `messages` are
the last 100 that the sessions of each tree wrote to each other, kept in `letters.json` until the tree is gone.

A step changes every few seconds, so no event tells of it. A window asks every two seconds while it shows
them. Another machine says how all of its part stands with each answer to `far_ask`, which it gives at once
when one of them comes to work, to rest or to a question; while somebody looks it is asked every five seconds
for the steps as well.

### Several agents

A task has one agent by default. `add_agent{task, text}` sets another to work on it, in a copy of its own on
a branch that starts from where the task's copy is. It is told it is one of several, to keep its branch, and
to leave pushing and the pull request to the first agent.

Whenever an agent on the task stops, and the first one is not at work, the daemon brings the others' new
commits into the task's branch with `git merge-tree`, which needs no working tree and no model. The task's
copy then only moves forward to the merge. If that agent has committed meanwhile, or has changes in the same
files that are not committed, it waits for the next stop. Where both changed the same lines nothing changes:
the first agent's conversation shows both sides as git left them, and the agent whose work it is is asked to
settle it in its own branch. That is the only time a model is called for it. The merge that follows shows
what the settled files became.

Finishing a task removes the other agents' copies too, and their branches once everything on them is in the
task's.

### Pull request

Every minute the daemon asks GitHub, through the workspace's account, for the pull request of each task's
branch: of each task at work, and of each finished one whose pull request is open. It calls no model. What
changed goes into the task's conversation, once:

- **opened**, **merged** or **closed**. A merged pull request finishes the task, unless its agent is at work.
- **checks failed** on a commit, **new comments or reviews** by somebody else, or **conflicts** with the base.
  Each of these brings the task back to the person (`waiting` on the task, "Needs you" in the window) with one
  thing to do. What that sends the agent is written out, so the person sees what they approve. Whatever the
  person says next in the task answers it.

The agent may prepare a fix and a reply, but pushing and posting are asked for, as everything that changes a
server is. A task with an open pull request and nothing waiting is in review.

### Recipe

A project's recipe says what a new copy needs that git does not carry, and how to tell whether the work is
right. It has three lists, each relative to the workspace's folder:

- **files**, such as `.env`, copied from the project into each new copy. A copy shares the disk's blocks
  where the file system can, and a file already in the copy is left as it is.
- **setup**, commands run in order in a new copy, up to the first that fails. The agent is told what that
  one printed, and the conversation says it stopped.
- **checks**, commands run in order before a pull request and whenever somebody asks (`check_task`), all of them whatever one says.
  The agent is told them too. How they went last is kept with the task.

A recipe runs commands on the host, so only one a person saved is run. `read_recipe` offers a draft read
from the project's lockfiles, `package.json` scripts and ignored files for them to correct, and a recipe
never comes from the repository itself. Each command runs with `sh -c` in a process session of its own,
`CI=1`, the workspace's account and twenty minutes before it is stopped with everything it started.

Each copy has a port of its own in `COWORK_PORT`, for its commands and its agent, so that two copies of a
server do not want the same one. Recipes are in `<config>/recipes/<workspace>.json`. Services a project
needs, such as a database in a container, are not in a recipe yet. A container an agent starts has
the limits of #601, and the checks of a recipe may start one without asking.

### Rules

A project's rules say what a task's agents do without asking, and which runtimes may see its code
(ADR-0027). They sit beside the recipe on the project's page, in `<config>/rules/<workspace>.json`, and
are read with `read_rules{workspaceId}` and saved with `save_rules{workspaceId, rules}`.

- **Approvals.** Pushing, opening or changing a pull request, merging one, migrations and databases, and
  starting containers are each `ask` or `allow`. Our hook asks the person about each of them unless the
  project allows it, and holds from the agent's next step after a save.
- **Runtimes.** The ones that may work on the project. A session with any other is refused before
  anything is made for it, with the rule named, and so is the next message to one already running.
- **Model servers.** Where the project's code may go besides those runtimes' own servers. An agent profile
  sends it elsewhere by its endpoint, by a variable that ends in `_BASE_URL`, or by one that turns on
  Bedrock, Vertex AI or Foundry, and each of these is refused until it is ticked, in the same way. What a
  runtime's own settings files say is not seen here.
- **Other sessions.** Whether the project's agents may start sessions, which is off until a person turns
  it on. See [Sessions that start sessions](#sessions-that-start-sessions).

A project with no rules written down, and one whose rules cannot be read, is strict: everything is asked
about and only Claude Code works on it. A chat about nothing in particular has no project and no rules
to keep.

### Reviews

What an agent looks for in a task's changes before its pull request is a list of the project's own, on
its page, in `<config>/reviews/<workspace>.json`: `read_reviews{workspaceId}` and
`save_reviews{workspaceId, reviews}`. Each has a name, one aim, and an agent profile if it is to run with
another model than the project's agents do. A project has none until a person writes them, and six at
most, since each reads the changes anew.

`prepare_pull{task}` runs a round, which is the task's `round` in `list_tasks`:

1. The recipe's checks. If one fails, the round is held and the task offers to have it fixed.
2. Each review in order, in a session of its own under the task's. It works in the task's copy, changes
   nothing, and ends with what it found as a list. An answer without that list is not taken for a clean
   one: the round is held.
3. After each, the task's agent gets what was serious, once, and fixes it. There is no second look at the
   fix. The rest stays with the task, each on its line, until the person asks for it or dismisses it
   (`dismiss_finding{task, finding}`).
4. The checks again if anything was committed or an agent was asked to fix something.
5. The pull request, or the push where one is open, is offered. The agent opens it when the person says so.

`skip_review{task, review}` leaves one out, by its place, unless its findings are being fixed.
`hold_reviews{task}` stops the round where it is, and `prepare_pull` goes on from there. A round that was
going when the daemon stopped is held. While a project has reviews, an agent that opens a pull request
before they are through is asked about, even where the rules let it go ahead.

### What a task has changed

`read_changes{task}` lists the files that differ between where the task's branch started and its copy as
it is now, committed or not. New files count, ignored ones do not, and what the main branch got meanwhile
is not in it. Once the copy is gone, it is what the branch holds. `read_patch{task, path, was}` gives one
file's lines as git writes them, up to 256 KB. The agent's own index is not touched: git compares with a
temporary one.

### Reading and editing files

A person can look through the files of a project, by its `workspaceId`, or of a task's copy, by its
`task`. Every method below takes one of the two. Nothing is indexed (ADR-0018), so each question is
answered from the files as they are.

- `list_folder{path}` is what is in one folder, with what git ignores marked.
- `find_files{sought}` finds files by parts of their path, the best 60 first.
- `search_files{sought, word}` finds a text, up to 300 lines. Capitals count if there are any in it.
- `find_definition{path, name}` finds the lines that look like a declaration of `name` in the language of
  the file at `path`. `known: false` says that its language has no row in the table, and that these are
  all the places the name is in.
- `read_file{path, was}` gives the text, the full path and a `mark`, which changes whenever the file does.
  With the last mark as `was` the text comes only if it is another one, so a window can ask often.

`write_file{path, text, from}` saves a file, where `from` is the text the person began with. If the file is
something else by then, git puts both changes together. Where they are about the same lines, nothing is
written, and the answer is `saved: false` with what the file holds now. A path is held to the folder, links
followed, and git's own files are left out. A file over 1 MB, one that is not UTF-8 text and one with
mixed line breaks are refused, since they could not be written back as they were.

The window keeps what a person writes about the lines until they send it. It goes to the agent as one
ordinary message, which names the file and the line and quotes it, since the line may have moved by then.

### Agent profiles

A profile says how a project's agents are started: a runtime, a model, an endpoint, how freely they
work in a task, extra variables, and where their key is read from (ADR-0020). The profiles are this
machine's, in `<config>/profiles.json` with each workspace's choice beside them, and do not travel with
sync. They are read with `read_profiles`, written with `save_profile{profile}` (no id makes a new one),
removed with `remove_profile{id}`, and chosen with `choose_profile{workspaceId, id}`, where a null id
goes back to the runtime's own settings. A project without one starts its agents as the runtime would.

- **No key is kept.** A key is a reference, per ADR-0001: a variable of the daemon's environment, or a
  command that prints it, such as `secret-tool lookup …` or a password manager's. It is read each time an
  agent starts and is given to that process alone. When it cannot be read, the agent does not start and
  the conversation says why, without the key. A profile with a value shaped like a key anywhere in it, a
  variable named like one, or an endpoint with a login or query in it is refused.
- **Permissions.** `edits` or `ask`, below.
- **Endpoint.** For Claude Code, `ANTHROPIC_BASE_URL`; for Codex, a model provider in its configuration,
  which has to speak the Responses API. The variable a key is given as defaults to the runtime's own,
  `ANTHROPIC_API_KEY` or `OPENAI_API_KEY`.

A profile takes effect from the next agent that starts. The project's rules are checked against the
profile's runtime. A conversation keeps the runtime it began with, whatever the profile becomes: only
that runtime has what was said in it.

### What is left of the limits

`usage_snapshot{force}` answers what each login on the machine has left. The runtimes are asked
themselves, at most every five minutes and without spending anything: Claude Code with `claude -p /usage`,
Codex with `account/read` and `account/rateLimits/read` of a short-lived `codex app-server`. The deck reads
nobody's credentials, and every number keeps its source (ADR-0009): the window says so where a number
is not the account's own.

Paid credit is in `credit`, in words, apart from `windows`. It does not refill, so it is never added to a
limit nor drawn as a share of one.

The numbers are those of the runtime's own login, so the window shows them only for a profile that uses it:

| Profile | What is shown |
| --- | --- |
| the runtime's own login | its windows, and its paid credit if there is any |
| a key | that it is paid by the key, and the runtime reports no limits for it |
| another endpoint | that the runtime reports no limits for it |
| a variable that takes it to another account, such as `CODEX_HOME` | that the limits of that account are not read |

Those variables are in `elsewhere` for each runtime in `read_profiles`.

### How far an agent goes unasked

There are three modes. The deck's hook keeps to them, not the agent's prompt, so each means the same in
every runtime. A conversation says which it is in, as `mode` beside `runtime`, and the window shows both
under the message box.

| Mode | Where | Without asking | A person is asked | Refused |
| --- | --- | --- | --- | --- |
| `reads` | every chat | reading files, commands that only read | connected services, skills | everything that changes something |
| `edits` | a task, unless its profile says `ask` | edits and commands in the task's own copy | what reaches beyond the copy, unless the project's rules allow it | another working copy |
| `ask` (`asks`) | a task whose profile says `ask` | reading, and the recipe's checks exactly as written | every edit, every command not known to only read, and the above | another working copy |

A changed profile holds from the agent's next step. An agent allowed "for this conversation" is allowed
that kind of thing for that reason only: edits in the copy do not cover a file outside it.

What each runtime adds:

- **Claude Code** is started with `--permission-mode default`. The person's own settings still apply
  where the hook has nothing against a call. Its `plan`, `acceptEdits` and `bypassPermissions` modes are
  not used: the first is what a chat is for, and the hook stands above the others.
- **Codex** is started with `approvalPolicy: untrusted`, and its approvals are answered as the hook
  decided. A chat also has its `read-only` sandbox with the network open. A task has none
  (`danger-full-access`), because the project's tools need the machine, as with Claude Code.

A command that hides what it does, in a script say, is not seen through. In a task the modes are a
safeguard against an agent that goes further than was meant, not a fence.

### Codex

Codex is run as the person's own `codex`, found on the `PATH` or in the usual places, or named by
`COWORK_CODEX_PATH`, and signed in with `codex login` as in a terminal. A project uses it once its
profile names Codex and its rules let Codex work on it. The deck speaks to `codex app-server`.

- **Rules.** Codex's own approvals can be skipped by the person's rules in `~/.codex/rules`, so they are
  not what holds it. The deck adds a `PreToolUse` hook for its own processes only, which asks the daemon
  about every command, patch and connected service before it runs. The hook is
  `cowork_report gate <port> <word>`, and refuses when the daemon does not answer. If Codex does not list
  the hook, the agent does not start; if it ever runs something the hook did not let through, it is ended.
- **A chat** also runs in Codex's read-only sandbox, with the network open.
- **What is typed into a command that already runs** does not come to the hook. A shell opened only to be
  typed into is refused for that reason.
- **Memory.** Its tools come as the server `cowork_memory`. What memory has on a message is added to it by a
  second hook, `UserPromptSubmit`; a Codex that does not list that one goes on without it, and can still search.
- **Not there yet:** its subagents, which are turned off.

## Memory

Every agent has the project's memory, whichever runtime it is in: the tools `search_memory` and `read_note`,
a word in its instructions on when to use them, and what memory has on a message, added to the message. It
takes `cowork_memory` beside the daemon; without it the agents do without.

A task leaves one note when it is done, and a chat can leave one before it is deleted. The note is written by
`claude -p --model haiku`, on the person's account, from what was said and not from what was run, at most 24,000
characters of it. It is read from the deck's own log of the conversations, so a task on which Claude Code and
Codex both worked has one note of both. Reviews are left out. A task taken up again gets a note of what was
said since the last.

- `note_of{session}` says how it stands: `{not, always, fresh, last}`. `not` is why there can be no note, as
  for a project whose rules do not let Claude Code work on it, since what was said would go to the same
  service. `fresh` means there is something no note has told. `last` is the last job, with its state and file.
- `leave_note{session}` has one written, of the whole task for any of its sessions.
- `save_ui_state{ui: {captureOnClose}}` is the person's answer for every task that is done from then on, by
  hand or by its merged pull request. Without an answer nothing is written unasked.

What was said waits in `told/` for its turn, readable only by this user, and is deleted once the note is
written. It is on no other machine: neither it nor the queue is synced.

## Automations

An automation is a saved prompt, what starts it, and the record of its runs. It is kept as the scenario
it was in the old window (`skills.json`, `schedule_state.json` and the run journal), so those that exist
are there without being brought over. `list_automations` answers each with when it runs next and its
newest run, `run_automation` runs one now, and `save_skill`, `remove_skill`, `list_runs` and
`delete_skill_history` are the app's.

- **A run is a session.** A chat, which only reads, unless the automation says `works`: then it is a task
  with a copy of its own. A scenario from before there was that choice only reads until a person changes it.
- **A schedule runs whether or not anybody is attached**, in the one project it names. The run is over when
  its agent stops; what is said in the session afterwards does not change the record.
- **A run that was missed** while the machine was off happens once when it is back, if it is less than
  twelve hours late. Later than that it is skipped. Either way the record has `due`, the time it should
  have run, and a skipped one the reason `missed`.
- **A scheduled run is skipped** while one before it is still working or waits for an answer.
- **Old runs make room** when the next begins. A copy of the project in which nothing changed goes, and so
  does the session of the tenth run before it. One that changed something stays, and so does one that a
  person went on talking with. The record keeps the last thing each agent said.

### Ports

What an agent starts on a machine, a dev server say, listens on that machine's `localhost`. Looking at
another machine, the window lists the ports that programs the deck started there listen on, and one
press opens one in this machine's browser: the port is listened for on this machine's `localhost`,
under the same number where that is free, and each connection to it is carried to the other machine's
`localhost` over the paired connection. Nothing is opened to a network on either side. From a terminal:

```bash
cowork-deckd forward <machine id> <port>
```

A forward ends when it is stopped, when the window is closed or reloaded, or when the other machine
goes. A daemon that stops closes its connections first, so a paired machine usually knows within a
second; where that close is lost on the way, it knows when the connection times out, within about
half a minute.

### The browser

Each project has a browser, opened from the sidebar or from a session's header. It is a Chromium that the
daemon runs where the project is, so `localhost:3000` in it is that machine's, and what it is signed in
to stays there: a client is sent a picture of the page and nothing else (ADR-0022).

The daemon uses a Chrome or Chromium that is installed. Where there is none the window offers to download
Chrome for Testing from Google, a little under 200 MB, into `browser/chrome/` in the config directory.
Nothing is downloaded unasked. A Chromium from snap is passed over, since it cannot use a profile kept
there. Its sandbox is always on; where the system forbids that, the browser does not start and says why.

- **Tabs and sign-ins** are kept in `browser/<project>/`, readable by its owner only, and are never synced.
  Removing the project removes them.
- **It rests** once nobody has looked at a tab for half an hour: the processes end, the tabs stay in the
  list and are loaded again when one is looked at. What was typed into a page and not sent is lost then.
- **One window at a time** shows a tab. Another that opens it takes it, and the first is told.
- **Downloads** go to the Downloads folder of the machine the browser runs on. A file that is there
  already is never written over: the new one gets a number.
- **Files a page asks for** are chosen on the computer the window is on, and copied to the browser's
  machine for the page. Up to 512 MB at once; they are deleted when the browser ends.

`Ctrl+T`, `Ctrl+W`, `Ctrl+L`, `Ctrl+R` and `Alt` with an arrow do what they do in any browser. Other keys
go to the page, by their place on the keyboard where they are commands, so `Ctrl+C` works with any layout.
From a page, `Ctrl+L` is the way back to the window for the keyboard.

**Pointing at a part of a page**, by the button beside the address or `Ctrl+Shift+C`: what is under the
mouse is outlined, a press takes it and a drag takes an area. What is written about it goes to the session
the browser was opened from, or to another, or begins something new. With it go a picture of that part, the
address, a selector that finds it, its HTML and, where the page is a development build of React, Vue or
Svelte that says so, the components and the source file. What is in a password field is left out, and the
page is not told of the pointing.

**Agents** use the same browser and the same tabs, once a project's rule "Use the project's browser" is on.
It is off to begin with, and turning it on reaches an agent when its process next starts. The agent opens an address, reads
the page as lines of text with a number at everything that can be used, clicks, types, chooses, presses
keys, and takes a picture; it is told the page's errors too. A chat only opens and reads. A reviewer
gets none of it.

- **Pages of the machine's own `localhost`** need no leave. Any other site is asked about once for each
  conversation, and so is a tab a person opened: the agent sees that site signed in as the person is. The
  site is looked at again before anything of a page is told, so a redirect does not lead around the question.
- **It is seen.** A tab an agent is at says so and names the session. `Stop it` takes the agent off at once,
  in the middle of what it does, and with that goes everything it was allowed; it has to ask anew.
- **What is in a password field is never told**, and a file field cannot be used. Text on a page is
  somebody else's words, and the agent is told to treat it so.

What does not come over yet: sound, the browser's own pickers for dates and colours, its context menu and
search in a page, pasting pictures, and sites that ask for a password in the browser's own prompt.

The picture is VP9 over a WebSocket on the daemon's `127.0.0.1`, let in by a key that is good for one use
within a minute; from another machine it is carried over the paired connection as a port is. Nothing is
sent while nothing on the page moves. A window that cannot decode video is sent JPEG pictures.
