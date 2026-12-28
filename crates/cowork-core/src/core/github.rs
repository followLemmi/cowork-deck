//! Asking GitHub, through `gh`, as the account a workspace is bound to.

use super::Core;
use crate::gh;
use crate::hub::{self, Hub};
use crate::model::WorkspaceGithub;
use serde::Serialize;

/// Cap on one page of pull requests. Named rather than inlined because the
/// frontend prints "showing N of M" against it: a silently truncated list reads
/// as a complete one.
pub const PR_PAGE_LIMIT: usize = 50;

/// `-R` rather than letting `gh` resolve the repository from `cwd`: this feature
/// creates worktrees whose `origin` is related to but not identical with the
/// workspace's, and a call that resolves from wherever it is standing is a call
/// waiting to answer for the wrong repository (decision 11).
pub fn pr_list_argv(repo: &str, limit: usize) -> Vec<String> {
    vec![
        "pr".into(),
        "list".into(),
        "--state".into(),
        "open".into(),
        "--limit".into(),
        limit.to_string(),
        "--json".into(),
        crate::gh_pr::PR_LIST_FIELDS.into(),
        "-R".into(),
        repo.into(),
    ]
}

/// One pull request's contents. Same `-R` discipline, same reason.
pub fn pr_detail_argv(repo: &str, number: u64) -> Vec<String> {
    vec![
        "pr".into(),
        "view".into(),
        number.to_string(),
        "--json".into(),
        crate::gh_pr::PR_DETAIL_FIELDS.into(),
        "-R".into(),
        repo.into(),
    ]
}

/// Cap on how many files of one diff cross IPC, named for the same reason
/// `PR_PAGE_LIMIT` is: the drawer prints "showing N of M" against it, and a
/// silently truncated file list reads as a complete one. A 900-file pull request
/// has to say so rather than quietly stopping at 300.
pub const PR_DIFF_FILE_LIMIT: usize = 300;

/// One page of the files endpoint, and GitHub's own maximum for it. #151's 62
/// files arrive in a single page at this size — the measurement the whole
/// one-call design rests on.
const PR_DIFF_PER_PAGE: usize = 100;

/// One page of a pull request's changed files, with their patches.
///
/// `gh api` has no `-R`; the repository goes in the path instead, which is the
/// same discipline `pr_list_argv` states, spelled the way this endpoint spells
/// it. Explicit `page` rather than `--paginate` because the cap has to be ours:
/// `--paginate` would fetch all 900 files of a 900-file pull request, patches
/// included, before anything here got a chance to stop.
pub fn pr_files_argv(repo: &str, number: u64, per_page: usize, page: usize) -> Vec<String> {
    vec!["api".into(), format!("repos/{repo}/pulls/{number}/files?per_page={per_page}&page={page}")]
}

impl Core {
    /// One file of a diff, on a page of its own, with no cap of ours applied.
    ///
    /// **A page of one is the whole mechanism**, and it is measured rather than clever.
    /// GitHub zeroes a file's counts and drops its patch when the *response* hits a
    /// budget, so the fix for a file it declined to describe is to ask for a response
    /// small enough that it cannot. On #151 `tests/tasks.test.ts` is index 60: in the
    /// 62-file response it reads 0/0/0 with no patch, and at `per_page=1&page=61` it
    /// comes back 163/3 with a 193-line patch.
    ///
    /// The same call answers the other refusal for free. A file over `PR_DIFF_LINE_CAP`
    /// was dropped by us and not by GitHub, so re-asking for it alone and parsing it
    /// uncapped is exactly "show anyway" — one mechanism serving both states, which is
    /// why no `uncapped_path` exemption was added to `pr_diff`. A path would not have
    /// worked as the key anyway: 2 of 549 measured responses name the same path twice.
    ///
    /// It does **not** answer `TooLargeUpstream`, and that is measured too — #151's
    /// 5290-change plan has no patch at `per_page=1` either. The view offers no button
    /// there, because the bytes never existed to be fetched.
    pub fn pr_file_patch(
        &self,
        workspace_id: String,
        number: u64,
        file_index: usize,
    ) -> Result<crate::gh_pr::DiffFile, String> {
        let repo = repo_facts_for(self, &workspace_id)?.repo;
        // The index in the accumulated list *is* the one-based page number of a
        // one-per-page request. That equivalence is why the drawer keys files by index
        // and never by path.
        let argv = pr_files_argv(&repo, number, 1, file_index + 1);
        let json = run_gh_for_workspace(self, &workspace_id, &argv)?;
        crate::gh_pr::parse_pr_files_capped(&json, usize::MAX)?
            .files
            .pop()
            .ok_or_else(|| format!("the pull request has no file at position {}", file_index + 1))
    }
}

/// How many files GitHub says the pull request touches.
///
/// Exactly the shape and the reasoning of `issue_totals_argv`: a page shorter
/// than the cap *is* the total, so this second call happens only when the pages
/// ran out at `PR_DIFF_FILE_LIMIT` — which on a repository of ordinary pull
/// requests is never. GraphQL rather than `pr view --json changedFiles` because
/// the whole point is to move one integer, not a detail payload.
const CHANGED_FILES_QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) { changedFiles }
  }
}";

pub fn pr_changed_files_argv(repo: &str, number: u64) -> Vec<String> {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    vec![
        "api".into(),
        "graphql".into(),
        "-F".into(),
        format!("owner={owner}"),
        "-F".into(),
        format!("name={name}"),
        "-F".into(),
        format!("number={number}"),
        "-f".into(),
        format!("query={CHANGED_FILES_QUERY}"),
    ]
}

/// Resolve the workspace's account token, caching it in memory.
///
/// The account feature deliberately keeps tokens out of the app: one is
/// resolved at session start and lives only in the child's memory. Polling is
/// why this cache exists — resolving on every tick would run `gh auth token`
/// every few seconds, and a locked keyring is exactly the case the timeout was
/// added for. So the cache is narrow: in memory only, keyed by host and login,
/// never logged, never persisted, dropped when a binding changes.
fn workspace_token(state: &Core, cfg: &WorkspaceGithub) -> Option<String> {
    let key = (cfg.host.clone(), cfg.login.clone());
    if let Some(t) = state.gh_tokens().get(&key) {
        return Some(t.clone());
    }
    let t = gh::token(&cfg.host, &cfg.login, std::time::Duration::from_secs(5)).ok()?;
    state.gh_tokens().insert(key, t.clone());
    Some(t)
}

/// Who a repository of `host` is reached as: the account the workspace is bound to if
/// `gh` still has it, else the one that is in use there, else any.
fn account_on<'a>(accounts: &'a [gh::GhAccount], host: &str, bound: Option<&str>) -> Option<&'a gh::GhAccount> {
    let on = || accounts.iter().filter(|a| a.host == host && a.state == "success");
    on().find(|a| Some(a.login.as_str()) == bound).or_else(|| on().find(|a| a.active)).or_else(|| on().next())
}

/// Who a workspace that is bound to nobody is reached as, which is all of those that
/// were added since projects are. Asked of `gh` once, because that takes a moment and
/// the pull requests of tasks are looked at every minute.
fn own_account(state: &Core, ws: &crate::model::Workspace) -> Option<WorkspaceGithub> {
    if let Some(known) = state.gh_accounts().get(&ws.id) {
        return Some(known.clone());
    }
    let (host, _) = hub::repo_of_remote(&crate::sync::git::remote_url(std::path::Path::new(&ws.path))?)?;
    let accounts = gh::status().accounts;
    let by = account_on(&accounts, &host, None)?;
    let own = WorkspaceGithub { host, login: by.login.clone(), git_name: None, git_email: None, ssh_key: None };
    state.gh_accounts().insert(ws.id.clone(), own.clone());
    Some(own)
}

/// Everything a `gh` call in a workspace needs before it can be spawned.
///
/// A struct rather than the three-element tuple this started as: the tuple's
/// type trips `clippy::type_complexity`, and the ceiling this plan works under
/// allows neither a new warning nor an `allow` to hide one.
struct GhInvocation {
    /// The `gh` program itself.
    path: String,
    /// The workspace folder the call runs in — `gh` resolves the repository from
    /// it, so it is not incidental.
    cwd: String,
    /// What decides which account the call speaks as.
    env: Vec<(String, String)>,
}

/// Resolve that invocation. Factored out of the two runners below so the account
/// resolution exists once and they can only differ in how they spawn.
fn gh_invocation(
    state: &Core,
    workspace_id: &str,
) -> Result<GhInvocation, String> {
    // The store lock is taken and released before the token is resolved:
    // `gh::token` blocks for up to five seconds, and holding the shared mutex
    // that long would stall every other operation on the store.
    let ws = {
        let store = state.store();
        store.workspaces().into_iter().find(|w| w.id == workspace_id)
    }
    .ok_or_else(|| "no such workspace".to_string())?;
    let cfg = match &ws.github {
        Some(bound) => bound.clone(),
        None => own_account(state, &ws).ok_or_else(|| "no-account".to_string())?,
    };
    let resolved = gh::which_gh().ok_or_else(|| "gh-not-found".to_string())?;
    let token = workspace_token(state, &cfg);

    let dir = state.noauth_dir();
    let mut env = gh::session_env(&cfg, token.as_deref(), &dir.to_string_lossy());
    // A gh resolved through the login shell was validated under that shell's
    // PATH; every spawn of it must carry the same one.
    if let Some(path_env) = &resolved.path_env {
        env.push(("PATH".to_string(), path_env.clone()));
    }

    Ok(GhInvocation { path: resolved.program, cwd: ws.path.clone(), env })
}

/// `gh`'s own exit code for "authentication required" — the one status worth
/// interpreting rather than merely reporting.
const GH_EXIT_AUTH: i32 = 4;

/// The message a failed `gh` leaves behind, out of its exit status and its stderr.
///
/// **Never empty, and that is why it exists.** `gh` killed by a signal, or a
/// future `gh` that reports to stdout, leaves stderr blank; the bare
/// `Err(redacted stderr)` this replaces then reached the board as
/// `TaskError::Remote("")`, rendered as an error paragraph containing no words at
/// all above a list the user had no way to tell was stale. Nothing downstream can
/// rescue that, because there is no phrase to match — so the exit status, the one
/// fact that always exists, is the fallback.
///
/// Exit 4 is `gh`'s "authentication required", and `no-account` is appended so
/// `unavailableFrom` (`src/issues.ts:124`) resolves it to a screen that says what
/// to do about it. The nearest of the three states rather than an exact one: it
/// covers a workspace with no account bound, and this is a bound account whose
/// credentials `gh` will not accept — but "Bind an account" is the right action
/// for both, and the alternative is an unrecognised error.
///
/// **stderr is kept verbatim and the marker is appended, never substituted:**
/// `unavailableFrom` matches with `includes`, which survives an added prefix or
/// suffix but not a replaced body. The marker is bare for the same reason — it is
/// a contract with that table, and prose around it invites a rewording that
/// breaks the match.
///
/// Redaction happens here rather than at the two call sites, because this is the
/// only place a failed `gh` becomes a message and therefore the only place that
/// could forget.
fn gh_failure(code: Option<i32>, stderr: &str) -> String {
    let said = gh::redact(stderr.trim());
    let mut msg = match (said.is_empty(), code) {
        (false, _) => said,
        (true, Some(c)) => format!("gh exited with code {c} and wrote no error"),
        // No code at all: killed by a signal, so there is not even a number.
        (true, None) => "gh was killed before it could write an error".to_string(),
    };
    if code == Some(GH_EXIT_AUTH) {
        msg.push_str(" (no-account)");
    }
    msg
}

/// The one place a finished `gh` becomes a `Result`, shared by both runners.
///
/// **The exit code is read before stdout is**, and the order is load-bearing: a
/// missing scope is exit 1 with nothing on stdout, so a parse-first runner would
/// report a scope failure as unreadable JSON.
fn gh_output(out: std::process::Output) -> Result<String, String> {
    if !out.status.success() {
        return Err(gh_failure(out.status.code(), &String::from_utf8_lossy(&out.stderr)));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Run `gh` in the workspace's folder, under the workspace's account.
///
/// Every path out of here is redacted: `gh` is capable of echoing a token back
/// in an error, and this and `gh_output` are the only places that decide what the
/// frontend sees.
pub(crate) fn run_gh_for_workspace(
    state: &Core,
    workspace_id: &str,
    args: &[String],
) -> Result<String, String> {
    let GhInvocation { path, cwd, env } = gh_invocation(state, workspace_id)?;

    let out = std::process::Command::new(&path)
        .args(args)
        .current_dir(&cwd)
        .envs(env)
        .output()
        .map_err(|e| gh::redact(&e.to_string()))?;
    gh_output(out)
}

/// `run_gh_for_workspace` for a call nobody waits on, which is stopped after
/// `deadline`: a server behind a VPN that is off does not answer at all.
pub(crate) fn run_gh_with_deadline(
    state: &Core,
    workspace_id: &str,
    args: &[String],
    deadline: std::time::Duration,
) -> Result<String, String> {
    let GhInvocation { path, cwd, env } = gh_invocation(state, workspace_id)?;
    let mut cmd = std::process::Command::new(&path);
    cmd.args(args).current_dir(&cwd).envs(env);
    let out = crate::which::output_with_deadline(cmd, deadline)
        .ok_or_else(|| "gh did not answer in time".to_string())?;
    gh_output(out)
}

/// `run_gh_for_workspace` with a body on stdin.
///
/// `Command::output()` sets stdin to null, so the existing runner cannot feed
/// one — and `gh issue create` prompts interactively for a missing body, which
/// in a child process is a hang waiting for the one case that reaches it. Same
/// account resolution, same `cwd`, and — since both end on `gh_output` — the same
/// redaction and the same check-the-exit-code-before-parsing rule by construction
/// rather than by agreement; the only difference is the pipe.
pub(crate) fn run_gh_with_stdin(
    state: &Core,
    workspace_id: &str,
    args: &[String],
    stdin_body: &str,
) -> Result<String, String> {
    let GhInvocation { path, cwd, env } = gh_invocation(state, workspace_id)?;

    let mut child = std::process::Command::new(&path)
        .args(args)
        .current_dir(&cwd)
        .envs(env)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| gh::redact(&e.to_string()))?;
    // Best effort, and deliberately not fatal: gh may have exited already (an
    // argument error, no credentials), and a BrokenPipe here would report that
    // as a write failure instead of letting the real message through.
    if let Some(mut sink) = child.stdin.take() {
        use std::io::Write;
        let _ = sink.write_all(stdin_body.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| gh::redact(&e.to_string()))?;
    gh_output(out)
}

/// The person's own way to GitHub, where no workspace is meant (ADR-0030).
impl Core {
    /// GitHub as one of the accounts `gh` is signed in with.
    pub fn hub(&self, account: &str) -> Result<Hub<'_>, String> {
        let (host, login) = hub::who(account)?;
        let cfg = WorkspaceGithub { host: host.clone(), login: login.clone(), git_name: None, git_email: None, ssh_key: None };
        Ok(Hub { host, login, run: Box::new(move |args, body| {
            let once = || self.gh_as(&cfg, args, body);
            let said = once()?;
            // One that was kept may have been revoked since.
            if !said.ok && said.err.contains("HTTP 401") && self.gh_tokens().remove(&(cfg.host.clone(), cfg.login.clone())).is_some() {
                return once();
            }
            Ok(said)
        }) })
    }

    fn gh_as(&self, cfg: &WorkspaceGithub, args: &[String], body: Option<&str>) -> Result<hub::Said, String> {
        let gh = gh::which_gh().ok_or("GitHub is reached with its own tool, gh, and it is not on this machine.")?;
        let token = workspace_token(self, cfg).ok_or_else(|| format!("gh did not give the token of {}. Its keyring may be locked, or the account is signed out: gh auth login puts that right.", cfg.login))?;
        let mut cmd = gh.command();
        cmd.args(args).envs(gh::session_env(cfg, Some(&token), &self.noauth_dir().to_string_lossy()));
        if cfg.host != "github.com" {
            cmd.env("GH_ENTERPRISE_TOKEN", &token);
        }
        cmd.stdin(if body.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() })
            .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| gh::redact(&e.to_string()))?;
        // gh may be gone already, and then it says why itself.
        if let (Some(mut sink), Some(body)) = (child.stdin.take(), body) {
            use std::io::Write;
            let _ = sink.write_all(body.as_bytes());
        }
        let out = child.wait_with_output().map_err(|e| gh::redact(&e.to_string()))?;
        Ok(hub::Said { ok: out.status.success(), out: String::from_utf8_lossy(&out.stdout).into(), err: gh::redact(&String::from_utf8_lossy(&out.stderr)) })
    }

    /// The accounts there are, and which of the workspaces are copies of what.
    pub fn reach_github(&self) -> hub::Reach {
        let known = gh::status();
        let here: Vec<_> = known.accounts.into_iter().filter(|a| a.state == "success").collect();
        let all = self.store().workspaces();
        let code = all.into_iter().filter_map(|w| {
            let (host, project) = hub::repo_of_remote(&crate::sync::git::remote_url(std::path::Path::new(&w.path))?)?;
            let by = account_on(&here, &host, w.github.as_ref().map(|g| g.login.as_str()))?;
            Some(hub::Code { account: hub::account_id(&by.host, &by.login), project, workspace: w.id })
        }).collect();
        let accounts = here.iter().map(|a| hub::Account { id: hub::account_id(&a.host, &a.login), site: a.host.clone(), email: a.login.clone(), name: a.login.clone() }).collect();
        hub::Reach { found: known.path.is_some(), accounts, code }
    }

    /// An issue as the work of a task, by an account of whichever tracker.
    pub fn work_of(&self, account: &str, issue: &str) -> Result<crate::tasks::model::Task, String> {
        if hub::is_hub(account) { self.hub(account)?.as_work(issue) } else { self.jira.as_work(account, issue) }
    }

    /// The workspace that has a project's code: the copy of that repository, and else
    /// where work from it was last begun.
    pub fn code_of(&self, account: &str, project: &str) -> Result<Option<String>, String> {
        if !hub::is_hub(account) {
            return self.jira.code_of(account, project);
        }
        let place = self.hub(account)?.place(&hub::repo(project)?);
        let all = self.store().workspaces();
        let own = all.iter().find(|w| crate::sync::git::remote_url(std::path::Path::new(&w.path)).and_then(|u| hub::repo_of_remote(&u))
            .is_some_and(|(host, of)| format!("{host}/{of}").eq_ignore_ascii_case(&place)));
        Ok(own.map(|w| w.id.clone()).or_else(|| self.jira.code_at(&place)))
    }

    pub fn remember_code(&self, account: &str, issue: &str, workspace: &str) -> Result<(), String> {
        if !hub::is_hub(account) {
            return self.jira.remember_code(account, issue, workspace);
        }
        let project = issue.split(['#']).next().and_then(|p| p.split("/milestone/").next()).unwrap_or_default();
        self.jira.remember_at(self.hub(account)?.place(&hub::repo(project)?), workspace)
    }

    /// The account of a site that an issue there can be asked for by.
    pub fn account_at(&self, site: &str, key: &str) -> Option<String> {
        if !key.contains('/') {
            return self.jira.list().ok()?.into_iter().find(|a| a.site == site).map(|a| a.id);
        }
        gh::status().accounts.into_iter().find(|a| a.host == site && a.state == "success").map(|a| hub::account_id(&a.host, &a.login))
    }

    /// An issue with its text and its links, by an account of whichever tracker.
    pub fn opened(&self, account: &str, key: &str) -> Result<crate::jira::board::Opened, String> {
        if hub::is_hub(account) { self.hub(account)?.open_issue(key) } else { self.jira.open_issue(account, key) }
    }

    pub fn parts_of(&self, account: &str, key: &str) -> Result<crate::jira::board::Cards, String> {
        if hub::is_hub(account) { self.hub(account)?.parts(key) } else { self.jira.parts(account, key) }
    }

    pub fn comment(&self, account: &str, key: &str, text: &str) -> Result<(), String> {
        if hub::is_hub(account) { self.hub(account)?.comment(key, text) } else { self.jira.comment(account, key, text) }.map(|_| ())
    }

    /// A new issue in the project of `own`, as a part of `up`, which is that one or what
    /// it is a part of. What type it is follows from the level it is to be on.
    pub fn add_part(&self, account: &str, own: &str, up: &str, title: &str, body: &str) -> Result<crate::jira::board::Made, String> {
        use crate::jira::fields::{Given, Kind};
        let given = |id: &str, kind, value| Given { id: id.into(), kind, value: serde_json::json!(value) };
        let all = [given("summary", Kind::Line, title), given("description", Kind::Text, body), given("parent", Kind::Issue, up)];
        if hub::is_hub(account) {
            return self.hub(account)?.add_part(own, &all);
        }
        let project = own.rsplit_once('-').map_or("", |(p, _)| p);
        let kind = self.jira.these(account, &[own.to_string()])?.into_values().next().ok_or_else(|| format!("{own} is not there any more."))?.kind;
        let types = self.jira.types(account, project)?;
        let level = types.iter().find(|t| t.name == kind).map_or(0, |t| t.level) - i64::from(own == up);
        // A task says the least about what it is, and a bug often has to say more.
        let rank = |name: &str| ["Task", "Story"].iter().position(|n| *n == name).unwrap_or(if name == "Bug" { 9 } else { 5 });
        let of = types.iter().filter(|t| t.level == level).min_by_key(|t| rank(&t.name)).ok_or_else(|| format!("In {project} nothing can be a part of a {kind}."))?;
        self.jira.make_issue(account, project, &of.id, &all, None)
    }

    /// The address of an issue.
    pub fn page_of(site: &str, key: &str) -> String {
        match hub::Which::read(key) {
            Ok(which) => which.page(site),
            Err(_) => format!("https://{site}/browse/{key}"),
        }
    }

    fn card_at(&self, site: &str, key: &str) -> Option<crate::jira::board::Card> {
        let (account, one) = (self.account_at(site, key)?, [key.to_string()]);
        let found = if hub::is_hub(&account) { self.hub(&account).ok()?.these(&one) } else { self.jira.these(&account, &one) };
        found.ok()?.into_values().next()
    }

    /// Whether an issue is done, as far as that can be told.
    pub fn is_done(&self, site: &str, key: &str) -> bool {
        self.card_at(site, key).is_some_and(|c| c.state.done)
    }

    /// Where the page of an issue is: its site, and its key there.
    pub fn issue_at(url: &str) -> Option<(String, String)> {
        if let Some((host, which)) = hub::page_of(url) {
            return Some((host, which.key()));
        }
        let (site, key) = url.strip_prefix("https://")?.split_once("/browse/")?;
        Some((site.to_string(), crate::jira::board::key(key).ok()?))
    }

    /// What the issue at an address is a part of. `None` as well where that cannot be asked.
    pub fn larger(&self, url: &str) -> Option<crate::work::goals::Item> {
        let (site, key) = Self::issue_at(url)?;
        let up = self.card_at(&site, &key)?.parent?;
        let url = Self::page_of(&site, &up.key);
        Some(crate::work::goals::Item { site, key: up.key, title: up.title, url })
    }
}

/// Split `gh api --include` output into the remaining GraphQL budget and the
/// body. The budget is the proactive rate-limit signal of decision 9: the
/// refusal's own text is unverified, so nothing matches on it.
fn split_gh_response(out: &str) -> (Option<u64>, &str) {
    let (head, body) = match out.split_once("\r\n\r\n") {
        Some(p) => p,
        None => match out.split_once("\n\n") {
            Some(p) => p,
            // No header block: the call was made without `--include`, or gh
            // changed. The body is all of it, and there is no signal — which is
            // `None`, never `0`: zero means exhausted and would raise the
            // banner on every tick.
            None => return (None, out),
        },
    };
    let remaining = head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case("x-ratelimit-remaining").then(|| v.trim().parse().ok())?
    });
    (remaining, body)
}

pub fn issue_totals_argv_with_headers(repo: &str) -> Vec<String> {
    let mut argv = crate::tasks::gh_issues::issue_totals_argv(repo);
    argv.push("--include".into());
    argv
}

/// `owner/name` and the default branch for a workspace, resolved once and
/// cached. Not parsed out of `git remote get-url`: that is free but has to
/// handle both SSH and HTTPS forms, and `gh`'s own answer is authoritative about
/// which remote `gh` would have picked.
pub(crate) fn repo_facts_for(
    state: &Core,
    workspace_id: &str,
) -> Result<crate::tasks::gh_issues::RepoFacts, String> {
    if let Some(f) = state.gh_repos().get(workspace_id).cloned() {
        return Ok(f);
    }
    let json = run_gh_for_workspace(
        state,
        workspace_id,
        &crate::tasks::gh_issues::repo_facts_argv(),
    )?;
    let facts = crate::tasks::gh_issues::parse_repo_facts(&json)?;
    state.gh_repos().insert(workspace_id.to_string(), facts.clone());
    Ok(facts)
}

impl Core {
    /// The pull requests of a branch, as [`crate::work::watch::read`] reads them.
    /// Bounded, because it is asked every minute in the background.
    pub(crate) fn branch_pulls(&self, workspace_id: &str, branch: &str) -> Result<String, String> {
        let repo = repo_facts_for(self, workspace_id)?.repo;
        let args = ["pr", "list", "--head", branch, "--state", "all", "--limit", "5", "--json", crate::work::watch::FIELDS, "-R", &repo];
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        run_gh_with_deadline(self, workspace_id, &args, std::time::Duration::from_secs(30))
    }

    /// How many issues the repository has, in both states. One GraphQL point, and
    /// the frontend only calls it when the open page came back full — a shorter page
    /// *is* the total.
    pub fn issue_totals(&self, workspace_id: String) -> Result<IssueTotalsView, String> {
        let ws = self.store().workspaces().into_iter().find(|w| w.id == workspace_id);
        let named = ws.as_ref().and_then(super::tracker::tracker_kind).and_then(|k| match k {
            super::tracker::TrackerKind::GitHub { repo } => repo,
            super::tracker::TrackerKind::Fs { .. } | super::tracker::TrackerKind::Jira(_) => None,
        });
        let repo = super::tracker::issue_repo_for(self, &workspace_id, named.as_ref())?;
        let out = run_gh_for_workspace(self, &workspace_id, &issue_totals_argv_with_headers(&repo))?;
        let (remaining, body) = split_gh_response(&out);
        let t = crate::tasks::gh_issues::parse_issue_totals(body)?;
        Ok(IssueTotalsView { open: t.open, closed: t.closed, rate_remaining: remaining })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueTotalsView {
    pub open: u64,
    pub closed: u64,
    /// GraphQL points left this hour, from the response headers. `None` when the
    /// headers said nothing — never `0`, which means exhausted.
    pub rate_remaining: Option<u64>,
}

impl Core {
    pub fn pr_list(&self, workspace_id: String) -> Result<Vec<crate::gh_pr::PullRequest>, String> {
        // One cached lookup on the first refresh of an app run, none thereafter.
        let repo = repo_facts_for(self, &workspace_id)?.repo;
        let json = run_gh_for_workspace(self, &workspace_id, &pr_list_argv(&repo, PR_PAGE_LIMIT))?;
        crate::gh_pr::parse_pull_requests(&json)
    }

    /// What one pull request holds, for a row somebody opened.
    ///
    /// Not part of the poll: the view fetches this once per expansion and keeps the
    /// answer, so a description does not travel every 15 s alongside the rows.
    pub fn pr_detail(
        &self,
        workspace_id: String,
        number: u64,
    ) -> Result<crate::gh_pr::PrDetail, String> {
        let repo = repo_facts_for(self, &workspace_id)?.repo;
        let json = run_gh_for_workspace(self, &workspace_id, &pr_detail_argv(&repo, number))?;
        crate::gh_pr::parse_pr_detail(&json)
    }

    /// The whole diff of one pull request, in one call.
    ///
    /// **`gh pr diff` cannot serve this.** GitHub caps that endpoint at 20,000 lines
    /// and answers HTTP 406 above it; this repository's own PR #151 is 19,854 patch
    /// lines *after* GitHub has already dropped its largest file, so the path fails
    /// on precisely the pull request the drawer exists for, and it fails at the
    /// moment of use. The files endpoint has no such cap and pages instead.
    ///
    /// Stateless, exactly like `pr_detail`: fetch, parse, return, keep nothing. All
    /// 62 files of #151 arrive in one response, so serving one file per call would
    /// be 62 IPC round trips slicing a single fetch, each taking the `AppState`
    /// mutex — and it would need an eviction policy, a lifetime tied to the head
    /// commit, and a cache-miss error case existing only because of the
    /// optimisation. What makes handing over the lot affordable is
    /// `gh_pr::PR_DIFF_LINE_CAP`, applied before any of this is serialised.
    pub fn pr_diff(&self, workspace_id: String, number: u64) -> Result<crate::gh_pr::PrDiff, String> {
        let repo = repo_facts_for(self, &workspace_id)?.repo;
        let mut files: Vec<crate::gh_pr::DiffFile> = Vec::new();
        let mut fetched: u64 = 0;
        let mut page = 1;
        // A page shorter than the one asked for *is* the end of the list — the rule
        // `issue_totals_argv` states, and what makes the count below free in every
        // ordinary case.
        let mut full_page = true;
        // Read off page one and kept, rather than overwritten per page. Later pages
        // are served by separate requests and a push between them would give two
        // different commits; the first is the one the bulk of what we return came
        // from, and the head moving mid-fetch is what the staleness bar is for.
        let mut head_ref_oid = String::new();
        while full_page && files.len() < PR_DIFF_FILE_LIMIT {
            let argv = pr_files_argv(&repo, number, PR_DIFF_PER_PAGE, page);
            let json = run_gh_for_workspace(self, &workspace_id, &argv)?;
            let got = crate::gh_pr::parse_pr_files(&json)?;
            if head_ref_oid.is_empty() {
                head_ref_oid = got.head_ref_oid;
            }
            full_page = got.total_files as usize == PR_DIFF_PER_PAGE;
            fetched += got.total_files;
            files.extend(got.files);
            page += 1;
        }
        files.truncate(PR_DIFF_FILE_LIMIT);

        // Still full at the cap, so `fetched` is a floor and not a total. Asking
        // GitHub for the real number is one small request on a path an ordinary pull
        // request never reaches — and its failure is not this command's failure: a
        // diff in hand beats throwing 300 files away over a count, so the floor
        // stands in. It can only understate, which reads as "showing 300 of 300".
        let total_files = if full_page {
            run_gh_for_workspace(self, &workspace_id, &pr_changed_files_argv(&repo, number))
                .ok()
                .and_then(|json| crate::gh_pr::parse_pr_changed_files(&json).ok())
                .unwrap_or(fetched)
        } else {
            fetched
        };
        Ok(crate::gh_pr::PrDiff { head_ref_oid, files, total_files })
    }

    pub fn pr_merge_options(&self, workspace_id: String) -> Result<crate::gh_pr::MergeOptions, String> {
        let args: Vec<String> = vec![
            "repo".into(),
            "view".into(),
            "--json".into(),
            "mergeCommitAllowed,squashMergeAllowed,rebaseMergeAllowed,\
    viewerDefaultMergeMethod,deleteBranchOnMerge"
                .into(),
        ];
        let json = run_gh_for_workspace(self, &workspace_id, &args)?;
        crate::gh_pr::parse_merge_options(&json)
    }
}

fn merge_strategy_flag(strategy: &str) -> Option<&'static str> {
    match strategy {
        "merge" => Some("--merge"),
        "squash" => Some("--squash"),
        "rebase" => Some("--rebase"),
        _ => None,
    }
}

pub fn pr_merge_argv(
    number: u64,
    strategy: &str,
    head_oid: &str,
    delete_branch: bool,
) -> Vec<String> {
    let mut argv: Vec<String> = vec!["pr".into(), "merge".into(), number.to_string()];
    if let Some(flag) = merge_strategy_flag(strategy) {
        argv.push(flag.into());
    }
    // Pins the merge to the commit the person actually read. gh fails if the
    // head has moved, which is the outcome we want.
    argv.push("--match-head-commit".into());
    argv.push(head_oid.into());
    if delete_branch {
        argv.push("--delete-branch".into());
    }
    argv
}

impl Core {
    pub fn pr_merge(
        &self,
        workspace_id: String,
        number: u64,
        strategy: String,
        head_oid: String,
        delete_branch: bool,
    ) -> Result<(), String> {
        if merge_strategy_flag(&strategy).is_none() {
            return Err(format!("unknown merge strategy: {strategy}"));
        }
        let mut argv = pr_merge_argv(number, &strategy, &head_oid, delete_branch);
        // Told which repository, gh leaves the one in the folder alone. It would
        // otherwise delete the branch there too, and fail where a task's copy is on
        // it, after the merge itself went through.
        argv.extend(["-R".into(), repo_facts_for(self, &workspace_id)?.repo]);
        run_gh_for_workspace(self, &workspace_id, &argv).map(|_| ())
    }

    pub fn pr_close(&self, workspace_id: String, number: u64) -> Result<(), String> {
        let args: Vec<String> = vec!["pr".into(), "close".into(), number.to_string()];
        run_gh_for_workspace(self, &workspace_id, &args).map(|_| ())
    }

    pub fn pr_reopen(&self, workspace_id: String, number: u64) -> Result<(), String> {
        let args: Vec<String> = vec!["pr".into(), "reopen".into(), number.to_string()];
        run_gh_for_workspace(self, &workspace_id, &args).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repository_is_reached_as_whoever_is_in_use_unless_it_is_bound() {
        let one = |host: &str, login: &str, active, state: &str| gh::GhAccount { host: host.into(), login: login.into(), active, scopes: vec![], state: state.into() };
        let all = [one("github.com", "a", false, "success"), one("github.com", "b", true, "success"), one("git.work", "c", false, "success"), one("gone.host", "d", true, "error")];
        let who = |host, bound| account_on(&all, host, bound).map(|a| a.login.as_str());
        assert_eq!(who("github.com", None), Some("b"));
        assert_eq!(who("github.com", Some("a")), Some("a"));
        assert_eq!(who("github.com", Some("signed-out")), Some("b"));
        assert_eq!(who("git.work", None), Some("c"));
        assert_eq!(who("gone.host", None), None);
    }

    /// A failed `gh` always says something.
    ///
    /// The empty case needs no unusual conditions — `gh` killed by a signal, or a
    /// future `gh` that reports to stdout — and it used to return `Err("")`,
    /// which the board turns into `TaskError::Remote("")`, "GitHub: ", and an
    /// error paragraph containing no words at all above a list nothing said was
    /// stale. Nothing downstream can rescue it, because there is no phrase to
    /// match; the exit status is the one fact that always exists.
    #[test]
    fn a_failed_gh_always_says_something() {
        for (code, stderr) in [
            (Some(1), ""),
            (Some(4), ""),
            (Some(128), ""),
            // Whitespace only: `trim` empties it, which is the same hole.
            (Some(1), " \n "),
            // No code at all — killed by a signal, and the case that has no
            // number to fall back on either.
            (None, ""),
            (None, "\n"),
        ] {
            let msg = gh_failure(code, stderr);
            assert!(!msg.trim().is_empty(), "{code:?} with {stderr:?} said nothing");
            // And it says what happened, not merely *something*: the code is the
            // only fact left, so it has to be in there when there is one.
            if let Some(c) = code {
                assert!(msg.contains(&c.to_string()), "{msg}");
            }
        }
    }

    /// stderr survives verbatim, because that is what the frontend matches on:
    /// `unavailableFrom` (`src/issues.ts:124`) uses `includes`, which survives an
    /// added prefix or suffix but not a replaced body.
    #[test]
    fn stderr_is_kept_verbatim_so_the_frontends_markers_still_match() {
        for said in [
            "gh: no git remotes found",
            "fatal: not a git repository (or any of the parent directories): .git",
            "none of the git remotes configured for this repository point to a known GitHub host",
            "API rate limit exceeded for user ID 1234",
        ] {
            assert!(gh_failure(Some(1), said).contains(said), "{said}");
        }
    }

    /// Exit 4 is `gh`'s own "authentication required", and it is the signal
    /// `src/issues.ts` wanted and could not have while the status was dropped
    /// here. The marker is appended, never substituted, so a stderr that names
    /// something the table also knows is still readable.
    #[test]
    fn exit_four_is_reported_as_the_no_account_state() {
        let msg = gh_failure(Some(4), "gh: To get started with GitHub CLI, please run: gh auth login");
        assert!(msg.contains("no-account"), "{msg}");
        assert!(msg.contains("gh auth login"), "the cause is still in it: {msg}");
        // And only exit 4: every other status stays an ordinary error, which
        // keeps the last good list on screen beside it.
        for code in [Some(1), Some(2), Some(3), Some(128), None] {
            let msg = gh_failure(code, "something else went wrong");
            assert!(!msg.contains("no-account"), "{code:?} claimed an auth failure: {msg}");
        }
    }

    /// The constraint the whole function exists inside: nothing from `gh` leaves
    /// the backend unredacted, and there is exactly one place that can forget.
    #[test]
    fn a_token_echoed_back_by_gh_is_redacted_on_every_branch() {
        assert!(!gh_failure(Some(1), "bad credentials: gho_secretvalue").contains("gho_secret"));
        assert!(!gh_failure(Some(4), "token ghp_secretvalue rejected").contains("ghp_secret"));
    }

    /// The argv is what decides which account and which repository answer, so
    /// it is worth pinning even though the call itself needs the network.
    #[test]
    fn pr_list_argv_asks_for_open_prs_with_every_field() {
        let argv = pr_list_argv("o/n", 50);
        assert_eq!(argv[0], "pr");
        assert_eq!(argv[1], "list");
        assert!(argv.contains(&"--state".to_string()));
        assert!(argv.contains(&"open".to_string()));
        assert!(argv.contains(&"--limit".to_string()));
        assert!(argv.contains(&"50".to_string()));
        let json_at = argv.iter().position(|a| a == "--json").expect("--json");
        assert_eq!(argv[json_at + 1], crate::gh_pr::PR_LIST_FIELDS);
    }

    /// Explicit rather than resolved from `cwd`. This feature creates worktrees
    /// whose `origin` is related to but not identical with the workspace's, so a
    /// command that resolves its repository from wherever it happens to be
    /// standing is a command waiting to act on the wrong one.
    #[test]
    fn the_pr_list_call_names_its_repository() {
        let argv = pr_list_argv("o/n", PR_PAGE_LIMIT);
        let at = argv.iter().position(|a| a == "-R").expect("-R");
        assert_eq!(argv[at + 1], "o/n");
    }

    /// `view <n>`, not `list -S <n>`: `-S` is a relevance-ranked full-text search
    /// capped at `gh`'s own default, so on a busy repository the pull request
    /// asked for is simply not in the answer — the same mistake an early draft of
    /// `GhIssueProvider::resolve` made and records.
    #[test]
    fn the_pr_detail_call_names_its_number_its_fields_and_its_repository() {
        let argv = pr_detail_argv("o/n", 7);
        assert_eq!(argv[0], "pr");
        assert_eq!(argv[1], "view");
        assert_eq!(argv[2], "7");
        let json_at = argv.iter().position(|a| a == "--json").expect("--json");
        assert_eq!(argv[json_at + 1], crate::gh_pr::PR_DETAIL_FIELDS);
        let repo_at = argv.iter().position(|a| a == "-R").expect("-R");
        assert_eq!(argv[repo_at + 1], "o/n");
        assert!(!argv.contains(&"-S".to_string()), "-S is a search, not a lookup");
    }

    /// The files endpoint, its page and its size all on the URL. `gh api` takes
    /// no `-R`, so the repository being in the path is the same "never resolve
    /// from `cwd`" discipline the other two argv builders state.
    #[test]
    fn the_diff_call_names_its_repository_its_number_and_its_page() {
        let argv = pr_files_argv("o/n", 151, PR_DIFF_PER_PAGE, 2);
        assert_eq!(argv[0], "api");
        assert_eq!(argv[1], "repos/o/n/pulls/151/files?per_page=100&page=2");
    }

    /// `--paginate` would fetch every file of a 900-file pull request, patches
    /// and all, before `PR_DIFF_FILE_LIMIT` got a chance to stop it. The cap is
    /// only a cap if the paging is ours.
    #[test]
    fn the_diff_call_pages_itself_rather_than_letting_gh_do_it() {
        let argv = pr_files_argv("o/n", 151, PR_DIFF_PER_PAGE, 1);
        assert!(!argv.iter().any(|a| a == "--paginate"), "paging must stay under our cap");
        assert!(PR_DIFF_FILE_LIMIT.is_multiple_of(PR_DIFF_PER_PAGE), "the cap must land on a page");
    }

    /// The count query is only reached when the file pages ran out at the cap,
    /// so it must ask for the count and nothing else — a `files` field here
    /// would refetch the payload the cap exists to bound.
    #[test]
    fn the_changed_files_query_moves_one_integer_and_names_its_pull_request() {
        let argv = pr_changed_files_argv("o/n", 151);
        assert_eq!(argv[0], "api");
        assert_eq!(argv[1], "graphql");
        assert!(argv.contains(&"owner=o".to_string()));
        assert!(argv.contains(&"name=n".to_string()));
        assert!(argv.contains(&"number=151".to_string()));
        let q = argv.last().expect("query");
        assert!(q.contains("changedFiles"));
        assert!(!q.contains("files(") && !q.contains("patch"), "the payload stays out of it");
    }

    /// --match-head-commit is the whole safety story of this button: without it
    /// the merge takes whatever is at the head now, not what was on screen.
    #[test]
    fn merge_argv_pins_the_head_commit() {
        let argv = pr_merge_argv(7, "squash", "abc123", false);
        assert_eq!(argv[0], "pr");
        assert_eq!(argv[1], "merge");
        assert_eq!(argv[2], "7");
        assert!(argv.contains(&"--squash".to_string()));
        let at = argv.iter().position(|a| a == "--match-head-commit").expect("pin");
        assert_eq!(argv[at + 1], "abc123");
        assert!(!argv.contains(&"--delete-branch".to_string()));
    }

    #[test]
    fn merge_argv_maps_every_strategy_and_can_delete_the_branch() {
        assert!(pr_merge_argv(1, "merge", "a", true).contains(&"--merge".to_string()));
        assert!(pr_merge_argv(1, "rebase", "a", true).contains(&"--rebase".to_string()));
        assert!(pr_merge_argv(1, "merge", "a", true).contains(&"--delete-branch".to_string()));
    }

    /// An unknown strategy must not silently become a merge commit.
    #[test]
    fn an_unknown_strategy_is_rejected() {
        assert!(merge_strategy_flag("cherry-pick").is_none());
    }

    /// `gh api --include` prints the response headers, a blank line, then the
    /// body. The remaining budget is read from the headers and the body is
    /// handed on untouched — a parser that fed the whole thing to serde would
    /// report a perfectly good response as unreadable JSON.
    #[test]
    fn headers_and_body_are_split_and_the_budget_is_read() {
        let out = "HTTP/2.0 200 OK\r\nX-Ratelimit-Resource: graphql\r\n\
                   X-Ratelimit-Remaining: 4873\r\n\r\n{\"data\":{}}";
        let (remaining, body) = split_gh_response(out);
        assert_eq!(remaining, Some(4873));
        assert_eq!(body.trim(), "{\"data\":{}}");
    }

    /// Header names are case-insensitive on the wire and gh does not normalise
    /// them; a match on one exact spelling would read as "no signal" forever.
    #[test]
    fn the_budget_header_is_matched_case_insensitively() {
        let (remaining, _) = split_gh_response("x-ratelimit-remaining: 12\n\n{}");
        assert_eq!(remaining, Some(12));
    }

    /// No headers at all — an older gh, or a call made without `--include`. The
    /// body must survive and the signal must simply be absent, never zero: zero
    /// means "exhausted" and would raise the banner on every tick.
    #[test]
    fn a_response_without_headers_keeps_its_body_and_reports_no_budget() {
        let (remaining, body) = split_gh_response("{\"data\":{}}");
        assert_eq!(remaining, None);
        assert_eq!(body, "{\"data\":{}}");
    }

    #[test]
    fn the_totals_call_asks_for_headers() {
        let argv = issue_totals_argv_with_headers("o/n");
        assert!(argv.iter().any(|a| a == "--include"), "the budget comes from the headers");
        assert!(argv.iter().any(|a| a.starts_with("query=")));
    }
}
