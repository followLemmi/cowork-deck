# cowork-deck

## Language

**All documentation, all tasks and all pull requests are written in English.**
So is everything else committed to this repository or filed in its GitHub
project. The only exceptions are the ones written down below; anything not on
that list is English, and the list does not grow by argument.

In full, that covers:

- **Documentation** — `README.md`, this file, and every document under `docs/`,
  architecture decision records included.
- **Tasks** — GitHub issue titles and bodies, checklists, epics, and comments
  posted on them.
- **Pull requests** — titles, bodies, review comments, and replies.
- **Code** — identifiers, UI strings, log and error messages.
- **Comments and doc comments**, TypeScript and Rust alike.
- **Commit messages and branch names.**

Conversation with the user is **not** covered. Reply in whatever language the
user writes in — the rule governs artefacts that outlive the conversation, not
the conversation itself.

Writing something in another language and translating it afterwards is not the
intent: draft it in English in the first place.

### The deliberate exception: a fixture is not prose

Some Cyrillic in the source is a **test fixture or an example**, not interface
text, and must survive any future translation sweep. Rewriting one in ASCII does
not translate the test — it deletes the coverage, because in every case below the
non-Latin text IS the thing under test.

Two features rest on it directly, and their comments say so:

- `src/next/placeholders.ts` and `tests/next/placeholders.test.ts` — the placeholder regex
  uses `\p{L}`, not `\w`, so a name like `{{ветка}}` is recognised. A prompt is
  written in whatever language its author thinks in, which the UI's language
  does not constrain.
- `src/next/Finder.tsx` and `tests/next/finder.test.tsx` — hotkeys match on `e.code`,
  the physical key, because with a Cyrillic layout active `Cmd+K` arrives as
  `л`. An English interface does not imply a Latin keyboard layout.

And four classes of fixture, each testing a rule that an ASCII fixture cannot
reach:

- **A cap counted in characters, not bytes.** `"я".repeat(300)` and its like in
  `commands.rs`, `frontmatter.rs`, `memory/corpus.rs`, `memory/rooms.rs` and
  `memory/transcript.rs`. A byte cap would cut such a name in half and land
  mid-sequence; an ASCII fixture cannot tell the two apart.
- **A slug that keeps letters rather than ASCII.** `slug("Память проекта")`,
  `slugify("Баг: пилюля мигает!")` — `char::is_alphanumeric`, not an ASCII test,
  because a card title and a note's topic are written in whatever language their
  author thinks in and the file name has to stay readable.
- **Multi-byte UTF-8 across a read boundary.** `"─┤абв┃"` in `pty.rs`. The Darwin
  tty caps a pty read at 1024 bytes where Linux fills 4096, so a glyph split by a
  buffer boundary is a platform-shaped bug — see the note in `.github/workflows/ci.yml`.
- **The memory corpus.** `crates/cowork-memory/tests/fixtures/notes/*.md`,
  `golden.json`, `index.rs`, `cli.rs`, `onnx.rs`, `embed.rs`. The indexer is
  exercised against a real Russian corpus with a golden parity output, which is
  the safety property ADR-0003 rests the whole port on; and the embedder's tests
  assert that two languages embed differently and that "как починить сборку" and
  "рецепт борща" are far apart. Translating the corpus invalidates the golden
  file and deletes the property.

The **prose** in these files is English, and all of it is: the audit of
2 September counted 142 Cyrillic lines across fifteen Rust files, and every
comment among them is translated (#463). What is left is fixture, and each site
says why it is one.

## Branches and releases

`dev` is the trunk and the default branch: **every pull request targets `dev`.**
`main` is the released state and nothing else — what is installed on the
machines of the people using the app.

A release is a pull request from `dev` into `main`, a version bump in
`src-tauri/tauri.conf.json`, and a `v*` tag pushed on the resulting `main`
commit. `.github/workflows/release.yml` triggers on that tag rather than on any
branch, and refuses to build when the tag and the config version disagree.

Three things follow, and each is easy to get wrong:

- **A pull request against `main` is a mistake unless it is the release.**
  `gh pr create` uses the default branch, so this only goes wrong when someone
  passes `--base main` by hand.
- **`main`'s README describes the shipped app.** Documentation for something not
  yet released belongs on `dev`, and reaches `main` when the release carries it
  over.
- **`main` does not require a pull request's head to be up to date with it.**
  `dev-ruleset` sets `strict_required_status_checks_policy` and `main-ruleset`
  deliberately does not. On `dev` the policy earns its keep, because several task
  branches are in flight at once and one tested against a stale `dev` is a real
  risk. `main` moves from one source only, so on it the policy bought nothing and
  cost a loop: the release is a merge commit, that commit lands on `main` and not
  on `dev`, and the next release then sat at `BEHIND` until a pull request with an
  empty diff cleared it — a pull request, because `dev` allows no bypass actor
  either. Two of those shipped with 0.6.0 before the policy came off (#527). The
  three required checks are unchanged on both branches; only up-to-dateness went.

So an ordinary release needs nothing merged back. A hotfix does: it branches from
`main` and its pull request goes to `main`, and `main` is then merged back into
`dev`, or the fix is lost at the next release. That merge carries content, which
is what makes it the only one that should ever exist.

## Where work is written down

Two places, and no third:

- **GitHub issues** carry the work — what is wrong, what should happen, and what
  counts as done. See `docs/agents/issue-tracker.md`.
- **`docs/adr/`** carries the decisions worth outliving the issue that prompted
  them, one record per decision. See `docs/agents/domain.md`.

Standalone specification and plan documents are not part of this project. A
design argument belongs in an ADR if it is a decision and in the issue if it is
the work; a rationale that only explains one module belongs in that module's
doc comment, next to the code it justifies.

<!-- gitnexus:start -->
# GitNexus — Code Intelligence

This project is indexed by GitNexus as **cowork-deck** (5772 symbols, 18038 relationships, 300 execution flows). Use the GitNexus MCP tools to understand code, assess impact, and navigate safely.

> If any GitNexus tool warns the index is stale, run `npx gitnexus analyze` in terminal first.

## Always Do

- **MUST run impact analysis before editing any symbol.** Before modifying a function, class, or method, run `gitnexus_impact({target: "symbolName", direction: "upstream"})` and report the blast radius (direct callers, affected processes, risk level) to the user.
- **MUST run `gitnexus_detect_changes()` before committing** to verify your changes only affect expected symbols and execution flows.
- **MUST warn the user** if impact analysis returns HIGH or CRITICAL risk before proceeding with edits.
- When exploring unfamiliar code, use `gitnexus_query({query: "concept"})` to find execution flows instead of grepping. It returns process-grouped results ranked by relevance.
- When you need full context on a specific symbol — callers, callees, which execution flows it participates in — use `gitnexus_context({name: "symbolName"})`.

## When Debugging

1. `gitnexus_query({query: "<error or symptom>"})` — find execution flows related to the issue
2. `gitnexus_context({name: "<suspect function>"})` — see all callers, callees, and process participation
3. `READ gitnexus://repo/cowork-deck/process/{processName}` — trace the full execution flow step by step
4. For regressions: `gitnexus_detect_changes({scope: "compare", base_ref: "dev"})` — see what your branch changed

## When Refactoring

- **Renaming**: MUST use `gitnexus_rename({symbol_name: "old", new_name: "new", dry_run: true})` first. Review the preview — graph edits are safe, text_search edits need manual review. Then run with `dry_run: false`.
- **Extracting/Splitting**: MUST run `gitnexus_context({name: "target"})` to see all incoming/outgoing refs, then `gitnexus_impact({target: "target", direction: "upstream"})` to find all external callers before moving code.
- After any refactor: run `gitnexus_detect_changes({scope: "all"})` to verify only expected files changed.

## Never Do

- NEVER edit a function, class, or method without first running `gitnexus_impact` on it.
- NEVER ignore HIGH or CRITICAL risk warnings from impact analysis.
- NEVER rename symbols with find-and-replace — use `gitnexus_rename` which understands the call graph.
- NEVER commit changes without running `gitnexus_detect_changes()` to check affected scope.

## Tools Quick Reference

| Tool | When to use | Command |
|------|-------------|---------|
| `query` | Find code by concept | `gitnexus_query({query: "auth validation"})` |
| `context` | 360-degree view of one symbol | `gitnexus_context({name: "validateUser"})` |
| `impact` | Blast radius before editing | `gitnexus_impact({target: "X", direction: "upstream"})` |
| `detect_changes` | Pre-commit scope check | `gitnexus_detect_changes({scope: "staged"})` |
| `rename` | Safe multi-file rename | `gitnexus_rename({symbol_name: "old", new_name: "new", dry_run: true})` |
| `cypher` | Custom graph queries | `gitnexus_cypher({query: "MATCH ..."})` |

## Impact Risk Levels

| Depth | Meaning | Action |
|-------|---------|--------|
| d=1 | WILL BREAK — direct callers/importers | MUST update these |
| d=2 | LIKELY AFFECTED — indirect deps | Should test |
| d=3 | MAY NEED TESTING — transitive | Test if critical path |

## Resources

| Resource | Use for |
|----------|---------|
| `gitnexus://repo/cowork-deck/context` | Codebase overview, check index freshness |
| `gitnexus://repo/cowork-deck/clusters` | All functional areas |
| `gitnexus://repo/cowork-deck/processes` | All execution flows |
| `gitnexus://repo/cowork-deck/process/{name}` | Step-by-step execution trace |

## Self-Check Before Finishing

Before completing any code modification task, verify:
1. `gitnexus_impact` was run for all modified symbols
2. No HIGH/CRITICAL risk warnings were ignored
3. `gitnexus_detect_changes()` confirms changes match expected scope
4. All d=1 (WILL BREAK) dependents were updated

## Keeping the Index Fresh

After committing code changes, the GitNexus index becomes stale. Re-run analyze to update it:

```bash
npx gitnexus analyze
```

If the index previously included embeddings, preserve them by adding `--embeddings`:

```bash
npx gitnexus analyze --embeddings
```

To check whether embeddings exist, inspect `.gitnexus/meta.json` — the `stats.embeddings` field shows the count (0 means no embeddings). **Running analyze without `--embeddings` will delete any previously generated embeddings.**

> Claude Code users: A PostToolUse hook handles this automatically after `git commit` and `git merge`.

## CLI

- Re-index: `npx gitnexus analyze`
- Check freshness: `npx gitnexus status`
- Generate docs: `npx gitnexus wiki`

<!-- gitnexus:end -->

## Agent skills

### Issue tracker

Issues live in GitHub Issues on `followLemmi/cowork-deck`, driven by the `gh`
CLI. See `docs/agents/issue-tracker.md`.

### Triage labels

The five canonical triage roles, each label string equal to its name. See
`docs/agents/triage-labels.md`.

### Domain docs

Single-context: `CONTEXT.md` and `docs/adr/` at the repo root. See
`docs/agents/domain.md`.
