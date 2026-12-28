//! The only place in the code that knows the GitHub CLI exists.
//!
//! The invariant, and it is ADR-0001's: this app NEVER stores a token and NEVER
//! changes `gh`'s global state — no `gh auth switch`, nothing written to
//! `~/.config/gh/hosts.yml`. A token is resolved when a session starts and lives
//! in that process's memory and nowhere else.

use crate::model::WorkspaceGithub;
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct GhAccount {
    pub host: String,
    pub login: String,
    pub active: bool,
    pub scopes: Vec<String>,
    /// `"success"` on a working account. Anything else reaches the UI verbatim:
    /// `gh`'s own word for what is wrong is better than a word of ours.
    pub state: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GhStatus {
    pub path: Option<String>,
    pub version: Option<String>,
    pub accounts: Vec<GhAccount>,
    /// Set when the account listing itself failed — which the UI must show as
    /// a fault, not as "no accounts": a user with two accounts staring at an
    /// empty list has no way to guess the difference.
    pub error: Option<String>,
}

/// Parse `gh auth status --json hosts`. Anything unexpected is "no accounts"
/// rather than a panic: `gh` can change version underneath us, and a deck that
/// will not start because a CLI grew a field is worse than one with no accounts
/// listed.
pub fn parse_auth_status(json: &str) -> Vec<GhAccount> {
    let root: serde_json::Value = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let hosts = match root.get("hosts").and_then(|h| h.as_object()) {
        Some(h) => h,
        None => return Vec::new(),
    };
    let empty = Vec::new();
    let mut out = Vec::new();
    for (host, entries) in hosts {
        for e in entries.as_array().unwrap_or(&empty) {
            let login = e.get("login").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if login.is_empty() {
                continue;
            }
            let scopes = e
                .get("scopes")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            out.push(GhAccount {
                host: e.get("host").and_then(|v| v.as_str()).unwrap_or(host).to_string(),
                login,
                active: e.get("active").and_then(|v| v.as_bool()).unwrap_or(false),
                scopes,
                state: e.get("state").and_then(|v| v.as_str()).unwrap_or("unknown").to_string(),
            });
        }
    }
    out
}

/// Parse what `gh auth status` prints for a person. `--json` came with 2.81, and a
/// distribution's own `gh` stays older than that for years: Ubuntu 26.04 has 2.46.
/// Accounts that can be told apart came with 2.40, so nothing older is read.
fn parse_auth_text(text: &str) -> Vec<GhAccount> {
    let mut out: Vec<GhAccount> = Vec::new();
    for line in text.lines().map(str::trim) {
        let said = [("Logged in to ", "success"), ("Failed to log in to ", "error"), ("Timeout trying to log in to ", "timeout")];
        if let Some((rest, state)) = said.iter().find_map(|(words, state)| Some((line.split_once(words)?.1, *state))) {
            let mut words = rest.split_whitespace();
            if let (Some(host), Some("account"), Some(login)) = (words.next(), words.next(), words.next()) {
                out.push(GhAccount { host: host.into(), login: login.into(), active: false, scopes: Vec::new(), state: state.into() });
            }
        } else if let Some(of) = out.last_mut() {
            if let Some(active) = line.strip_prefix("- Active account: ") {
                of.active = active == "true";
            } else if let Some(scopes) = line.strip_prefix("- Token scopes: ") {
                of.scopes = scopes.split(',').map(|s| s.trim().trim_matches('\'').to_string()).filter(|s| !s.is_empty() && s != "none").collect();
            }
        }
    }
    out
}

/// Successful discoveries only; a miss stays retryable, so installing gh
/// does not require an app restart.
static GH_CACHE: std::sync::OnceLock<crate::which::Resolution> = std::sync::OnceLock::new();

/// Shared discovery (see `which.rs`): override, PATH, installer directories,
/// login shell. A candidate only counts if it knows one account from another —
/// see `usable_gh`.
pub fn which_gh() -> Option<crate::which::Resolution> {
    if let Ok(p) = std::env::var("COWORK_GH_PATH") {
        if !p.is_empty() {
            return Some(crate::which::Resolution { program: p, path_env: None });
        }
    }
    if let Some(hit) = GH_CACHE.get() {
        return Some(hit.clone());
    }
    let mut candidates = crate::which::under_home(&[".local/bin/gh"]);
    if !cfg!(windows) {
        candidates.push("/opt/homebrew/bin/gh".to_string());
        candidates.push("/usr/local/bin/gh".to_string());
        candidates.push("/home/linuxbrew/.linuxbrew/bin/gh".to_string());
    }
    let found = crate::which::discover(&["gh"], &candidates, &usable_gh)?;
    Some(GH_CACHE.get_or_init(|| found).clone())
}

/// gh qualifies if it runs AND can hand out the token of one named account, which
/// 2.40 was the first to do. One older than that may sit on the GUI's PATH while
/// the user's shell sees a newer one, so the search goes on past it. Asked of its
/// help, which touches neither the network nor the keyring.
fn usable_gh(r: &crate::which::Resolution) -> bool {
    if !crate::which::version_runs(r) {
        return false;
    }
    let mut cmd = r.command();
    cmd.args(["auth", "token", "--help"]);
    crate::which::output_with_deadline(cmd, std::time::Duration::from_secs(5))
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("--user"))
}

/// Separates "no accounts" from "the listing failed": an empty parse with a
/// non-zero exit is a fault, except for the one legitimate case of a gh that
/// simply is not logged into any host.
fn accounts_or_error(stdout: &str, stderr: &str, success: bool) -> (Vec<GhAccount>, Option<String>) {
    let accounts = parse_auth_status(stdout);
    if accounts.is_empty() && !success {
        let msg = redact(stderr.trim());
        // Pinned to gh's actual wording ("You are not logged into any GitHub
        // hosts..."); gh ships unlocalized English, so the string is stable.
        // If gh ever rephrases it, the failure is noisy — the empty state
        // shows an error paragraph — never a silent swallow.
        if !msg.to_lowercase().contains("not logged in") {
            return (accounts, Some(msg));
        }
    }
    (accounts, None)
}

pub fn status() -> GhStatus {
    let resolved = match which_gh() {
        Some(r) => r,
        None => return GhStatus { path: None, version: None, accounts: Vec::new(), error: None },
    };
    let version = resolved
        .command()
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.lines().next().map(|l| l.trim().to_string()));
    // `gh auth status` talks to the network and the keyring, and a locked keyring
    // on Linux can hang it behind a dialog (see `token`), so it is bounded.
    let ask = |more: &[&str]| {
        let mut listing = resolved.command();
        listing.args(["auth", "status"]).args(more);
        crate::which::output_with_deadline(listing, std::time::Duration::from_secs(10))
            .map(|o| (String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned(), o.status.success()))
    };
    let answer = match ask(&["--json", "hosts"]) {
        Some((_, err, false)) if err.contains("unknown flag") => ask(&[]).map(|(out, err, ok)| {
            // Which of the two it is printed to depends on whether all is well.
            let accounts = parse_auth_text(&format!("{out}\n{err}"));
            if accounts.is_empty() { accounts_or_error("", &err, ok) } else { (accounts, None) }
        }),
        Some((out, err, ok)) => Some(accounts_or_error(&out, &err, ok)),
        None => None,
    };
    let (accounts, error) = answer.unwrap_or_else(|| (Vec::new(), Some("gh did not answer in time (locked keyring?)".to_string())));
    GhStatus { path: Some(resolved.program.clone()), version, accounts, error }
}

const TOKEN_PREFIXES: [&str; 6] = ["gho_", "ghp_", "ghu_", "ghs_", "ghr_", "github_pat_"];

/// Cut anything that looks like a GitHub token out of text, before it is logged
/// or handed to the front end.
///
/// By prefix rather than by known value, and that is the point: the token may
/// have come out of `gh`'s own stderr, in which case this code has never seen it.
/// A match counts only at a word boundary, so `github.com` and its like are left
/// alone.
pub fn redact(msg: &str) -> String {
    let bytes = msg.as_bytes();
    let is_word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut out = String::with_capacity(msg.len());
    let mut i = 0;
    while i < msg.len() {
        let at_boundary = i == 0 || !is_word(bytes[i - 1]);
        if at_boundary && TOKEN_PREFIXES.iter().any(|p| msg[i..].starts_with(p)) {
            let mut j = i;
            while j < msg.len() && is_word(bytes[j]) {
                j += 1;
            }
            out.push_str("<redacted>");
            i = j;
        } else {
            let ch = msg[i..].chars().next().expect("i is always on a char boundary");
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Read one named account's token out of `gh`'s keyring, WITHOUT switching the
/// active account.
///
/// The timeout is not optional. A locked keyring on Linux will hang the process
/// behind a dialog, and a session launch is the one thing that must not block —
/// see the note at the top of `commands.rs` about what runs on the main thread.
pub fn token(host: &str, login: &str, timeout: std::time::Duration) -> Result<String, String> {
    let (host, login) = (host.to_string(), login.to_string());
    let (tx, rx) = std::sync::mpsc::channel();
    // Discovery runs INSIDE the timed thread, not before it: on a cache miss
    // it probes the PATH, installer dirs and the login shell, and its
    // `gh auth status` probes can stall on the same locked keyring this
    // timeout exists for. This function is reached from `start_session` on
    // the main thread — the caller's deadline has to cover all of it.
    std::thread::spawn(move || {
        let out = match which_gh() {
            None => Err("gh not found".to_string()),
            Some(resolved) => {
                let mut cmd = resolved.command();
                cmd.args(["auth", "token", "--hostname", &host, "--user", &login]);
                cmd.output().map_err(|e| redact(&e.to_string()))
            }
        };
        let _ = tx.send(out);
    });
    match rx.recv_timeout(timeout) {
        Ok(Ok(o)) if o.status.success() => {
            let t = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if t.is_empty() {
                Err("gh returned an empty token".into())
            } else {
                Ok(t)
            }
        }
        Ok(Ok(o)) => Err(redact(String::from_utf8_lossy(&o.stderr).trim())),
        Ok(Err(e)) => Err(e),
        // The thread is left hanging on the locked keyring. It comes back on its
        // own when the dialog is answered; nothing here waits for it.
        Err(_) => Err("gh did not answer in time — the keyring may be locked".into()),
    }
}

/// Build a child session's environment from the workspace's binding.
///
/// `token = Some(_)` is the ordinary path. `token = None` is the degradation, and
/// it is deliberate rather than a failure: the session still starts, but
/// `GH_CONFIG_DIR` is pointed at a directory known to be empty, so `gh` says "you
/// are not signed in" instead of quietly working as whoever the active account
/// happens to be. The git identity is injected either way — it is known without a
/// token.
pub fn session_env(
    cfg: &WorkspaceGithub,
    token: Option<&str>,
    noauth_dir: &str,
) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = Vec::new();
    let mut put = |k: &str, v: &str| env.push((k.to_string(), v.to_string()));

    match token {
        Some(t) => {
            put("GH_TOKEN", t);
            // The GitHub MCP server, where a session starts one, reads this.
            put("GITHUB_PERSONAL_ACCESS_TOKEN", t);
            // `GH_TOKEN` applies to github.com; for any other host `gh` reads
            // `GH_ENTERPRISE_TOKEN`, so the host has to be named explicitly.
            if cfg.host != "github.com" {
                put("GH_HOST", &cfg.host);
            }
        }
        None => {
            put("GH_CONFIG_DIR", noauth_dir);
            // With `gh` pointed at an empty directory, `gh auth git-credential`
            // returns nothing — and git's answer to no credential helper is to
            // ask, in the terminal, for a username and a password. A person may
            // well answer it with a personal access token, and a token typed at
            // that prompt is cached globally and defeats the per-workspace
            // binding for good. `0` makes git fail with "could not read
            // Username" instead of soliciting the wrong credential.
            put("GIT_TERMINAL_PROMPT", "0");
        }
    }

    if let Some(n) = cfg.git_name.as_deref().filter(|s| !s.trim().is_empty()) {
        put("GIT_AUTHOR_NAME", n);
        put("GIT_COMMITTER_NAME", n);
    }
    if let Some(e) = cfg.git_email.as_deref().filter(|s| !s.trim().is_empty()) {
        put("GIT_AUTHOR_EMAIL", e);
        put("GIT_COMMITTER_EMAIL", e);
    }
    if let Some(k) = cfg.ssh_key.as_deref().filter(|s| !s.trim().is_empty()) {
        // Quoted, because git hands this string to `/bin/sh`. A key at
        // `/Users/e/My Keys/id_ed25519` — an entirely ordinary path on macOS —
        // otherwise makes ssh read `Keys/id_ed25519` as the destination host.
        //
        // No `IdentitiesOnly=yes`. It tells ssh to offer only this key and to
        // ignore the agent, and `GIT_SSH_COMMAND` is not scoped per remote: with
        // it set, a push to gitlab.com, a corporate GHES or a deploy remote
        // fails `Permission denied (publickey)` from inside the app while
        // working in the person's own terminal. Worse, it is inherited by
        // everything that shells out to git — `cargo build` with
        // `net.git-fetch-with-cli`, an `npm install` of a `git+ssh://`
        // dependency — so the app looks broken rather than the scoping looking
        // wrong. A bare `-i` still makes ssh prefer this key for the bound host
        // and lets the agent answer for every other one: a marginally weaker
        // guarantee against a much more common failure.
        put("GIT_SSH_COMMAND", &format!("ssh -i {}", sh_quote(k)));
    }
    env
}

/// Wrap a path so that `/bin/sh` reads it as one word, whatever is in it.
///
/// Single quotes take everything literally, which leaves exactly one character
/// to handle: a single quote itself, which closes the run, contributes an
/// escaped quote and opens a new one.
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO_ACCOUNTS: &str = r#"{"hosts":{"github.com":[
        {"state":"success","active":true,"host":"github.com","login":"EvgenyKh_jvl","tokenSource":"keyring","scopes":"gist, read:org, repo, workflow","gitProtocol":"https"},
        {"state":"success","active":false,"host":"github.com","login":"followLemmi","tokenSource":"keyring","scopes":"gist, read:org","gitProtocol":"https"}]}}"#;

    #[test]
    fn parses_two_accounts_with_scopes_split() {
        let accs = parse_auth_status(TWO_ACCOUNTS);
        assert_eq!(accs.len(), 2);
        assert_eq!(accs[0].login, "EvgenyKh_jvl");
        assert!(accs[0].active);
        assert_eq!(accs[0].scopes, vec!["gist", "read:org", "repo", "workflow"]);
        assert_eq!(accs[1].login, "followLemmi");
        assert!(!accs[1].active);
        assert_eq!(accs[1].scopes, vec!["gist", "read:org"]);
    }

    #[test]
    fn reads_the_accounts_of_a_gh_that_has_no_json() {
        let said = "github.com\n  ✓ Logged in to github.com account one (keyring)\n  - Active account: true\n  - Git operations protocol: https\n  - Token: gho_****\n  - Token scopes: 'gist', 'read:org'\n\n  ✓ Logged in to github.com account two (keyring)\n  - Active account: false\n  - Token scopes: none\n\ngit.work\n  X Failed to log in to git.work account three (/home/a/hosts.yml)\n  - Active account: true\n  - The token in keyring is invalid.\n";
        let all = parse_auth_text(said);
        let short: Vec<_> = all.iter().map(|a| (a.host.as_str(), a.login.as_str(), a.active, a.scopes.len(), a.state.as_str())).collect();
        assert_eq!(short, [("github.com", "one", true, 2, "success"), ("github.com", "two", false, 0, "success"), ("git.work", "three", true, 0, "error")]);
        assert!(parse_auth_text("You are not logged into any GitHub hosts. To log in, run: gh auth login").is_empty());
    }

    #[test]
    fn parses_empty_and_malformed_input_as_no_accounts() {
        assert!(parse_auth_status(r#"{"hosts":{}}"#).is_empty());
        assert!(parse_auth_status("").is_empty());
        assert!(parse_auth_status("not json at all").is_empty());
    }

    #[test]
    fn keeps_failed_accounts_but_marks_their_state() {
        let json = r#"{"hosts":{"github.com":[
            {"state":"timeout","active":true,"host":"github.com","login":"stale","scopes":""}]}}"#;
        let accs = parse_auth_status(json);
        assert_eq!(accs.len(), 1);
        assert_eq!(accs[0].state, "timeout");
        assert!(accs[0].scopes.is_empty(), "an empty scope string must not become [\"\"]");
    }

    #[test]
    fn collects_accounts_across_multiple_hosts() {
        let json = r#"{"hosts":{
            "github.com":[{"state":"success","active":true,"host":"github.com","login":"a","scopes":"repo"}],
            "ghe.example.com":[{"state":"success","active":true,"host":"ghe.example.com","login":"b","scopes":"repo"}]}}"#;
        let mut logins: Vec<String> = parse_auth_status(json).into_iter().map(|a| a.login).collect();
        logins.sort();
        assert_eq!(logins, vec!["a", "b"]);
    }

    #[test]
    fn a_failed_listing_is_an_error_not_an_empty_account_list() {
        // An old gh that does not know `--json`: parse is empty, exit is
        // non-zero — the UI must hear about it.
        let (accs, err) = accounts_or_error("", "unknown flag: --json", false);
        assert!(accs.is_empty());
        assert!(err.is_some());

        // Zero accounts is not a fault.
        let (accs, err) =
            accounts_or_error("", "You are not logged into any GitHub hosts. To log in, run: gh auth login", false);
        assert!(accs.is_empty());
        assert!(err.is_none(), "not-logged-in is the legitimate empty state");

        // A healthy listing carries no error.
        let (accs, err) = accounts_or_error(TWO_ACCOUNTS, "", true);
        assert_eq!(accs.len(), 2);
        assert!(err.is_none());
    }

    #[test]
    fn listing_errors_are_redacted_before_leaving_the_module() {
        let (_, err) = accounts_or_error("", "boom gho_secret123 boom", false);
        assert_eq!(err.as_deref(), Some("boom <redacted> boom"));
    }

    #[test]
    fn redact_hides_every_known_token_shape() {
        assert_eq!(redact("failed with gho_abc123DEF here"), "failed with <redacted> here");
        assert_eq!(redact("ghp_xxx"), "<redacted>");
        assert_eq!(redact("token=github_pat_11ABC_longtail"), "token=<redacted>");
        for prefix in ["ghu_", "ghs_", "ghr_"] {
            let msg = format!("oops {prefix}secretvalue");
            assert_eq!(redact(&msg), "oops <redacted>", "the {prefix} prefix was not redacted");
        }
    }

    #[test]
    fn redact_leaves_ordinary_text_untouched() {
        let msg = "gh: could not find any credentials for github.com";
        assert_eq!(redact(msg), msg);
    }

    #[test]
    fn redact_handles_tokens_glued_to_punctuation() {
        assert_eq!(redact("(gho_abc)"), "(<redacted>)");
        assert_eq!(redact("\"gho_abc\","), "\"<redacted>\",");
    }

    #[test]
    fn redact_does_not_fire_mid_word_or_break_utf8() {
        // Something token-shaped inside a word is left alone: the boundary is
        // required. The Cyrillic case is here because a word boundary is not a
        // byte test — `char_indices` and `is_alphanumeric` have to agree about
        // where a word starts in text this app did not write.
        assert_eq!(redact("xgho_abc"), "xgho_abc");
        let cyrillic = "ошибка: gho_abc не подошёл";
        assert_eq!(redact(cyrillic), "ошибка: <redacted> не подошёл");
    }

    fn cfg_full() -> WorkspaceGithub {
        WorkspaceGithub {
            host: "github.com".into(),
            login: "followLemmi".into(),
            git_name: Some("Evgeny".into()),
            git_email: Some("e@example.com".into()),
            ssh_key: Some("/home/u/.ssh/id_work".into()),
        }
    }

    fn cfg_bare() -> WorkspaceGithub {
        WorkspaceGithub {
            host: "github.com".into(),
            login: "followLemmi".into(),
            git_name: None,
            git_email: None,
            ssh_key: None,
        }
    }

    fn get<'a>(env: &'a [(String, String)], key: &str) -> Option<&'a str> {
        env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    #[test]
    fn full_config_with_token_sets_gh_git_and_ssh() {
        let env = session_env(&cfg_full(), Some("gho_secret"), "/tmp/noauth");
        assert_eq!(get(&env, "GH_TOKEN"), Some("gho_secret"));
        assert_eq!(get(&env, "GITHUB_PERSONAL_ACCESS_TOKEN"), Some("gho_secret"));
        assert_eq!(get(&env, "GIT_AUTHOR_NAME"), Some("Evgeny"));
        assert_eq!(get(&env, "GIT_COMMITTER_NAME"), Some("Evgeny"));
        assert_eq!(get(&env, "GIT_AUTHOR_EMAIL"), Some("e@example.com"));
        assert_eq!(get(&env, "GIT_COMMITTER_EMAIL"), Some("e@example.com"));
        assert_eq!(get(&env, "GIT_SSH_COMMAND"), Some("ssh -i '/home/u/.ssh/id_work'"));
        assert_eq!(get(&env, "GH_CONFIG_DIR"), None, "a successful resolve leaves GH_CONFIG_DIR alone");
        assert_eq!(get(&env, "GH_HOST"), None, "github.com needs no GH_HOST");
    }

    #[test]
    fn empty_optional_fields_produce_no_variables_at_all() {
        let env = session_env(&cfg_bare(), Some("gho_secret"), "/tmp/noauth");
        assert_eq!(get(&env, "GH_TOKEN"), Some("gho_secret"));
        for k in [
            "GIT_AUTHOR_NAME",
            "GIT_COMMITTER_NAME",
            "GIT_AUTHOR_EMAIL",
            "GIT_COMMITTER_EMAIL",
            "GIT_SSH_COMMAND",
        ] {
            assert_eq!(get(&env, k), None, "{k} must not appear — it is inherited from ~/.gitconfig");
        }
    }

    #[test]
    fn blank_optional_fields_are_treated_as_absent() {
        let cfg = WorkspaceGithub {
            git_name: Some("   ".into()),
            git_email: Some("".into()),
            ssh_key: Some(" ".into()),
            ..cfg_bare()
        };
        let env = session_env(&cfg, Some("t"), "/tmp/noauth");
        assert_eq!(get(&env, "GIT_AUTHOR_NAME"), None);
        assert_eq!(get(&env, "GIT_AUTHOR_EMAIL"), None);
        assert_eq!(get(&env, "GIT_SSH_COMMAND"), None);
    }

    #[test]
    fn degraded_pins_an_empty_config_dir_and_never_sets_a_token() {
        let env = session_env(&cfg_full(), None, "/tmp/noauth");
        assert_eq!(get(&env, "GH_CONFIG_DIR"), Some("/tmp/noauth"));
        assert_eq!(get(&env, "GH_TOKEN"), None, "falling back to somebody else's active account must never be silent");
        assert_eq!(get(&env, "GITHUB_PERSONAL_ACCESS_TOKEN"), None);
        assert_eq!(get(&env, "GIT_AUTHOR_NAME"), Some("Evgeny"), "the identity is known without a token");
    }

    /// A degraded session has no credential helper, and git's fallback is to ask
    /// for a username and password at the terminal — where a personal access
    /// token typed once is cached globally and defeats the binding for good.
    #[test]
    fn a_degraded_session_may_not_solicit_a_credential() {
        let env = session_env(&cfg_full(), None, "/tmp/noauth");
        assert_eq!(get(&env, "GIT_TERMINAL_PROMPT"), Some("0"));
        // The resolved path has a helper, so the prompt is git's business again.
        let ok = session_env(&cfg_full(), Some("gho_secret"), "/tmp/noauth");
        assert_eq!(get(&ok, "GIT_TERMINAL_PROMPT"), None);
    }

    /// git hands `GIT_SSH_COMMAND` to `/bin/sh`, so an unquoted path with a
    /// space in it — ordinary on macOS — turns the rest of the path into ssh's
    /// destination host. The space-free path in the test above passes either
    /// way, which is why this one exists.
    #[test]
    fn an_ssh_key_path_survives_the_shell_that_reads_it() {
        let spaced = WorkspaceGithub {
            ssh_key: Some("/Users/e/My Keys/id_ed25519".into()),
            ..cfg_bare()
        };
        assert_eq!(
            get(&session_env(&spaced, Some("t"), "/tmp/noauth"), "GIT_SSH_COMMAND"),
            Some("ssh -i '/Users/e/My Keys/id_ed25519'"),
        );

        let quoted = WorkspaceGithub { ssh_key: Some("/keys/o'brien/id".into()), ..cfg_bare() };
        assert_eq!(
            get(&session_env(&quoted, Some("t"), "/tmp/noauth"), "GIT_SSH_COMMAND"),
            Some(r"ssh -i '/keys/o'\''brien/id'"),
        );
    }

    /// `IdentitiesOnly=yes` is not scoped per remote: it tells ssh to ignore the
    /// agent for *every* host, so a push to gitlab.com or a corporate GHES fails
    /// inside the app and works in the person's own terminal.
    #[test]
    fn the_bound_key_does_not_lock_out_every_other_host() {
        let env = session_env(&cfg_full(), Some("t"), "/tmp/noauth");
        let cmd = get(&env, "GIT_SSH_COMMAND").unwrap_or_default();
        assert!(!cmd.contains("IdentitiesOnly"), "the agent is shut out of other hosts: {cmd}");
    }

    #[test]
    fn non_default_host_sets_gh_host() {
        let cfg = WorkspaceGithub { host: "ghe.example.com".into(), ..cfg_bare() };
        let env = session_env(&cfg, Some("t"), "/tmp/noauth");
        assert_eq!(get(&env, "GH_HOST"), Some("ghe.example.com"));
    }

    #[test]
    fn produces_no_duplicate_keys() {
        let env = session_env(&cfg_full(), Some("t"), "/tmp/noauth");
        let mut keys: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
        keys.sort();
        let before = keys.len();
        keys.dedup();
        assert_eq!(before, keys.len(), "duplicate env keys: {keys:?}");
    }
}
