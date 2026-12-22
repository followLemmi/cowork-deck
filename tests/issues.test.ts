import { describe, it, expect } from "vitest";
import {
  ISSUE_POLL_MS, FILE_POLL_MS, boardPollMs, OPEN_PAGE_LIMIT, CLOSED_PAGE_LIMIT, needsTotals,
  countLine, needsCloseConfirmation, closeConfirmText, RATE_WARN_BELOW, rateLimitBanner, sourceOf,
  unavailableFrom, repoFromIssueUrl, fsRootOf, bodyExcerpt,
  PAGE_STEP, MAX_PAGE_LIMIT, initialPageLimit, nextPageLimit, canShowMore,
} from "../src/issues";
import type { BoardConfig, TrackerConfig } from "../src/ipc";

const GH: BoardConfig = {
  v: 1,
  steps: [{ id: "open", label: "Open" }, { id: "closed", label: "Closed", terminal: true }],
  kinds: [{ id: "issue", label: "Issue" }],
};

describe("the poll interval", () => {
  // 30 s, and one interval rather than two: nothing on an issue changes on its
  // own the way a check run does, so the PR view's fast/slow split has no
  // analogue. Far slower than the board's blind 5 s, because at that rate one
  // workspace would spend 14.4% of the hourly GraphQL budget.
  it("is 30 seconds for a github board and unchanged for a file one", () => {
    expect(ISSUE_POLL_MS).toBe(30_000);
    expect(boardPollMs("github")).toBe(ISSUE_POLL_MS);
    expect(boardPollMs("fs")).toBe(FILE_POLL_MS);
    expect(FILE_POLL_MS).toBe(5_000);
  });
});

describe("the totals call", () => {
  // A page that came back with fewer rows than the cap *is* the total —
  // "showing 12 of 12" needs no second call — so the only moment the totals
  // query can change the message is the moment the page is capped. In a
  // repository with fewer than 50 open issues it never fires at all.
  it("fires only when the open page came back full", () => {
    expect(needsTotals(12)).toBe(false);
    expect(needsTotals(OPEN_PAGE_LIMIT - 1)).toBe(false);
    expect(needsTotals(OPEN_PAGE_LIMIT)).toBe(true);
  });

  it("is skipped for an empty repository", () => {
    expect(needsTotals(0)).toBe(false);
  });
});

describe("the count line", () => {
  it("has two real numbers when the page was capped and the total came back", () => {
    expect(countLine(50, 63, true)).toBe("Showing 50 of 63 open issues.");
  });

  // Absent on a short page: the list is the whole truth there, and a line
  // saying so is noise on every render. Whether a total is known makes no
  // difference — nothing is being hidden.
  it("is absent on a short page, total or no total", () => {
    expect(countLine(12, 12, false)).toBeNull();
    expect(countLine(12, null, false)).toBeNull();
  });

  // `issue_totals` is a second `gh api` call and fails independently of the list.
  // It used to leave the board showing exactly 50 cards with no indication there
  // were more — indistinguishable from a repository with exactly 50 open issues,
  // which on any repository with a triage backlog is the common case. One number,
  // and no claim the board cannot support.
  it("says the page was capped when the totals call failed", () => {
    expect(countLine(50, null, true)).toBe("Showing the first 50 open issues.");
  });

  // The total can be lower than the page if an issue closed between the two
  // calls. "Showing 50 of 49" would look like a bug in the app rather than a
  // moment's inconsistency at GitHub — but silence would say the repository has
  // exactly 50, which is the one thing known to be false here. The sentence
  // without a second number is true whichever of the two numbers moved.
  it("drops the second number when the total has fallen below what is on screen", () => {
    expect(countLine(50, 49, true)).toBe("Showing the first 50 open issues.");
  });
});

describe("the close confirmation", () => {
  // A close is visible to the whole repository; a reopen restores the state of
  // a moment ago. Same asymmetry, same reason, as the pull request view's.
  it("is asked in the closing direction only", () => {
    expect(needsCloseConfirmation(GH, "open", "closed")).toBe(true);
    expect(needsCloseConfirmation(GH, "closed", "open")).toBe(false);
    expect(needsCloseConfirmation(GH, "open", "open")).toBe(false);
  });

  // The file board writes a local file; nothing there is worth a modal, and
  // adding one would change a shipped board's behaviour for no reason.
  it("is never asked on a board that has no such asymmetry", () => {
    const fs: BoardConfig = {
      v: 1,
      steps: [{ id: "todo", label: "To do" }, { id: "done", label: "Done", terminal: true }],
      kinds: [{ id: "task", label: "Task" }],
    };
    expect(needsCloseConfirmation(fs, "todo", "done", "fs")).toBe(false);
  });

  it("names the issue and offers both reasons", () => {
    const t = closeConfirmText(42, "Sidebar badge sticks");
    expect(t).toContain("#42");
    expect(t).toContain("Sidebar badge sticks");
    expect(t).toContain("everyone in the repository");
  });
});

describe("the rate limit banner", () => {
  // Detected proactively, never by matching the refusal's message: that text is
  // unverified — the refusal could not be provoked safely — and a string match
  // on an unobserved message is a guess that fails on the one day it matters.
  it("appears below the threshold and says the fix is to wait", () => {
    const b = rateLimitBanner(RATE_WARN_BELOW - 1);
    expect(b).not.toBeNull();
    expect(b).toContain("stop refreshing");
  });

  it("is absent with a healthy budget and absent when nothing is known", () => {
    expect(rateLimitBanner(RATE_WARN_BELOW)).toBeNull();
    expect(rateLimitBanner(4873)).toBeNull();
    // Null, not zero: an absent header must never read as exhausted.
    expect(rateLimitBanner(null)).toBeNull();
  });
});

describe("fsRootOf", () => {
  it("answers with the root of a file-backed provider and null for the other source", () => {
    expect(fsRootOf({ type: "fs", root: { kind: "project" } })).toEqual({ kind: "project" });
    expect(fsRootOf({ type: "fs", root: { kind: "path", path: "/v/T" } }))
      .toEqual({ kind: "path", path: "/v/T" });
    expect(fsRootOf({ type: "github" })).toBeNull();
    expect(fsRootOf(null)).toBeNull();
    expect(fsRootOf(undefined)).toBeNull();
  });

  /// The reason this is a function and not a ternary at each call site. All three
  /// are representable at runtime — a record from a newer build, or one written
  /// half-way — and unrepresentable in the closed union the type used to be. A
  /// caller reaching for `.root` after checking only `.type` would read
  /// `undefined.kind` on the second of these.
  it("refuses a record whose shape it cannot trust", () => {
    expect(fsRootOf({ type: "jira" } as never)).toBeNull();
    expect(fsRootOf({ type: "fs" } as never)).toBeNull();
    expect(fsRootOf({ type: "fs", root: { kind: "elsewhere" } } as never)).toBeNull();
  });
});

describe("unavailableFrom", () => {
  /// The messages as they actually arrive, wrapped: a GitHub failure comes back
  /// through `TaskError::Remote`, whose Display prefixes "GitHub: ". So this
  /// matches on a marker inside the message and never on the whole string — an
  /// equality check would recognise none of these, and it is what let that prefix
  /// be corrected from `TaskError::Io`'s "filesystem error: " with no change here
  /// beyond these fixtures.
  it("recognises the three states a GitHub source cannot work in", () => {
    expect(unavailableFrom("GitHub: gh-not-found")).toBe("no-gh");
    expect(unavailableFrom("no-account")).toBe("no-account");
    expect(unavailableFrom("GitHub: no git remotes found")).toBe("no-repo");
    expect(unavailableFrom("fatal: not a git repository")).toBe("no-repo");
    expect(unavailableFrom("none of the git remotes point at GitHub")).toBe("no-repo");
  });

  /// The one state carried by an exit code rather than by `gh`'s prose. The
  /// backend appends the marker to whatever `gh` said instead of replacing it
  /// (`commands.rs`'s `gh_failure`), so the message arrives with the marker at the
  /// end and `gh`'s own words in front of it — exactly the shape `includes` was
  /// chosen for, and one an equality check would miss.
  it("recognises the marker an exit-4 gh failure carries", () => {
    expect(unavailableFrom("GitHub: gh: run: gh auth login (no-account)")).toBe("no-account");
  });

  /// The important half. Everything else — offline, rate-limited, a missing
  /// scope, HTTP 502 — keeps the last good list on screen beside the error, and
  /// mapping one of those onto a screen would replace real data with a wrong
  /// explanation. A missing scope in particular is exit 1 with nothing on stdout.
  it("maps anything it does not recognise to null rather than to a screen", () => {
    expect(unavailableFrom("HTTP 502")).toBeNull();
    expect(unavailableFrom("GitHub: your token has not been granted 'repo'")).toBeNull();
    expect(unavailableFrom("API rate limit exceeded")).toBeNull();
    expect(unavailableFrom("")).toBeNull();
  });
});

describe("repoFromIssueUrl", () => {
  it("reads owner/name off the issue's own URL", () => {
    expect(repoFromIssueUrl("https://github.com/followLemmi/cowork-deck/issues/42"))
      .toBe("followLemmi/cowork-deck");
  });

  /// An enterprise host is not github.com, and nothing here may assume it is:
  /// the owner and the name are the two segments before `issues`, whatever the
  /// host.
  it("works on an enterprise host", () => {
    expect(repoFromIssueUrl("https://github.acme.example/team/tools/issues/7")).toBe("team/tools");
  });

  /// Found by searching for the `issues` segment from the end rather than by
  /// indexing: a repository may legitimately be called `issues`, and taking
  /// positions 1 and 2 would be right only by luck.
  it("survives an owner or a repository called issues", () => {
    expect(repoFromIssueUrl("https://github.com/issues/issues/issues/1")).toBe("issues/issues");
  });

  /// The empty string, never a guess and never a throw: this feeds the prompt,
  /// and a card file's `path` is a filesystem path rather than a URL.
  it("falls back to the empty string on anything it cannot read", () => {
    expect(repoFromIssueUrl("/home/u/vault/Tasks/01AAA-pill.md")).toBe("");
    expect(repoFromIssueUrl("https://github.com/o/issues/42")).toBe("");
    expect(repoFromIssueUrl("not a url at all")).toBe("");
    expect(repoFromIssueUrl("")).toBe("");
  });
});

describe("sourceOf", () => {
  it("reads the workspace's one configured source", () => {
    expect(sourceOf({ providers: [{ type: "github" }] })).toBe("github");
    expect(sourceOf({ providers: [{ type: "github-repo", repo: "acme/plans" }] })).toBe("github");
    expect(sourceOf({ providers: [{ type: "fs", root: { kind: "project" } }] })).toBe("fs");
    // Several on record: the first is not taken for the one that is meant.
    expect(sourceOf({ providers: [{ type: "github" }, { type: "fs", root: { kind: "project" } }] })).toBe("fs");
    expect(sourceOf(null)).toBe("fs");
    // A record from a future build, or an empty list: treated as file-backed,
    // which is the conservative answer — it polls slowly and asks for no token.
    expect(sourceOf({ providers: [] } as TrackerConfig)).toBe("fs");
  });
});

describe("paging", () => {
  /// The two defaults are the backend's own (`gh_issues.rs`), and which one a short
  /// page is measured against decides whether "Show more" appears: eighteen closed
  /// rows are the whole of that state, eighteen open ones are evidence of nothing.
  it("starts each state at the page the source actually asks for", () => {
    expect(initialPageLimit(false)).toBe(OPEN_PAGE_LIMIT);
    expect(initialPageLimit(true)).toBe(CLOSED_PAGE_LIMIT);
  });

  it("grows by one step and never past the ceiling", () => {
    expect(nextPageLimit(OPEN_PAGE_LIMIT)).toBe(OPEN_PAGE_LIMIT + PAGE_STEP);
    expect(nextPageLimit(CLOSED_PAGE_LIMIT)).toBe(CLOSED_PAGE_LIMIT + PAGE_STEP);
    expect(nextPageLimit(MAX_PAGE_LIMIT)).toBe(MAX_PAGE_LIMIT);
    expect(nextPageLimit(MAX_PAGE_LIMIT - 1)).toBe(MAX_PAGE_LIMIT);
  });

  describe("whether Show more has anything left", () => {
    /// A page shorter than what was asked for *is* the whole of that state, and this
    /// is the common case — so it needs no total and costs no request.
    it("refuses a short page whatever the total says", () => {
      expect(canShowMore(12, null, 50)).toBe(false);
      expect(canShowMore(12, 400, 50)).toBe(false);
    });

    it("offers a full page with more behind it", () => {
      expect(canShowMore(50, 63, 50)).toBe(true);
      expect(canShowMore(20, 400, 20)).toBe(true);
    });

    /// Everything the repository has is on screen: the same answer as a short page,
    /// with a number behind it.
    it("refuses a full page that is already all of them", () => {
      expect(canShowMore(50, 50, 50)).toBe(false);
      expect(canShowMore(50, 49, 50)).toBe(false);
    });

    /// The honest direction. The cost of offering the button wrongly is one wasted
    /// request; the cost of withholding it wrongly is issues nobody can reach.
    it("offers a full page when the total is unknown", () => {
      expect(canShowMore(50, null, 50)).toBe(true);
    });

    /// At the ceiling the backend clamps the next page back to the one already on
    /// screen, so the button would do nothing — which is worse than not being there.
    it("stops at the ceiling the backend clamps to", () => {
      expect(canShowMore(MAX_PAGE_LIMIT, null, MAX_PAGE_LIMIT)).toBe(false);
      expect(canShowMore(MAX_PAGE_LIMIT, 900, MAX_PAGE_LIMIT)).toBe(false);
    });
  });
});

describe("the count line's noun", () => {
  /// Defaulted to the open issues, because that is what the line counted when there
  /// was one column it could describe — and the list passes the state's own name, so
  /// "showing the first 20 open issues" never appears under a list of closed ones.
  it("counts whichever issues it was given", () => {
    expect(countLine(50, 63, true)).toBe("Showing 50 of 63 open issues.");
    expect(countLine(20, 400, true, "closed issues")).toBe("Showing 20 of 400 closed issues.");
    expect(countLine(20, null, true, "closed issues")).toBe("Showing the first 20 closed issues.");
  });
});

describe("bodyExcerpt", () => {
  it("takes the first line of prose", () => {
    expect(bodyExcerpt("The receiver treats 410 as retryable.\n\nMore below."))
      .toBe("The receiver treats 410 as retryable.");
  });

  it("skips markdown furniture that says nothing on one line", () => {
    const body = "## Steps to reproduce\n\n> quoted\n\n![shot](a.png)\n\nIt loops forever.";
    expect(bodyExcerpt(body)).toBe("It loops forever.");
  });

  it("falls back to a checklist rather than reporting no description", () => {
    // "no description" and "a list of tasks" are different facts.
    expect(bodyExcerpt("## Plan\n\n- [ ] wire the retry budget\n- [ ] add a test"))
      .toBe("wire the retry budget");
  });

  it("flattens inline code, links and emphasis", () => {
    expect(bodyExcerpt("A `410 Gone` from [the API](https://x.y) is **permanent**."))
      .toBe("A 410 Gone from the API is permanent.");
  });

  it("is empty for an empty body", () => {
    expect(bodyExcerpt("")).toBe("");
    expect(bodyExcerpt("\n\n   \n")).toBe("");
  });

  it("cuts on a word boundary and marks the cut", () => {
    const src = "alpha bravo charlie delta echo foxtrot golf hotel";
    const out = bodyExcerpt(src, 20);
    expect(out.endsWith("…")).toBe(true);
    expect(out.length).toBeLessThanOrEqual(20);
    // The real property, and the one a `/[a-z]…$/` assertion cannot express: what was
    // kept is a prefix of the source that ends exactly where a word ends.
    const kept = out.slice(0, -1);
    expect(src.startsWith(kept)).toBe(true);
    expect(src[kept.length]).toBe(" ");
  });

  it("cuts through a single token when there is no boundary to prefer", () => {
    const out = bodyExcerpt("https://example.com/a/very/long/path/that/never/breaks", 20);
    expect(out.endsWith("…")).toBe(true);
    expect(out.length).toBe(20);
  });
});
