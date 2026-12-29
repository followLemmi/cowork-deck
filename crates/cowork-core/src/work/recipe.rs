//! A project's recipe: what a task's copy needs that git does not carry, and the
//! commands that decide whether it works (ADR-0027).
//!
//! A recipe runs commands on the host, so only one a person saved is ever run. What
//! [`draft`] proposes is a suggestion shown to them, and a recipe never comes from
//! the repository itself: a project cloned from somebody else would otherwise run its
//! commands the moment a task began in it.
//!
//! Everything in it is relative to the workspace's folder, which in a copy is
//! [`super::Copy::folder`].

use super::secrets;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recipe {
    /// Files and folders git does not carry, such as `.env`, brought over from the
    /// project into each new copy.
    #[serde(default)]
    pub files: Vec<String>,
    /// Commands that make a new copy ready to work in, in order.
    #[serde(default)]
    pub setup: Vec<String>,
    /// Commands that say whether the work is right, in order.
    #[serde(default)]
    pub checks: Vec<String>,
}

/// How a command went.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ran {
    pub command: String,
    pub ok: bool,
    pub ms: u64,
    /// The end of what it printed.
    pub tail: String,
}

/// The variable a copy's own port is in, for the recipe's commands and the agent.
pub const PORT: &str = "COWORK_PORT";

/// How long one command may take. A cold `npm ci` of a large project takes minutes.
const LIMIT: Duration = Duration::from_secs(20 * 60);

/// How much of what a command printed is kept: its last lines are what says why.
const TAIL: usize = 4 * 1024;
/// What it is taken from, which is more, for the longest secret a line may hold.
const KEPT: usize = 32 * 1024;

/// Where saved recipes are, one file per workspace.
pub struct Recipes {
    dir: PathBuf,
}

impl Recipes {
    pub fn open(dir: PathBuf) -> Recipes {
        Recipes { dir }
    }

    fn path(&self, workspace_id: &str) -> Result<PathBuf, String> {
        // It names a file.
        if workspace_id.is_empty() || !workspace_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err("there is no such workspace".into());
        }
        Ok(self.dir.join(format!("{workspace_id}.json")))
    }

    /// The one a person saved, if they did.
    pub fn get(&self, workspace_id: &str) -> Option<Recipe> {
        let text = std::fs::read_to_string(self.path(workspace_id).ok()?).ok()?;
        serde_json::from_str(&text)
            .inspect_err(|e| eprintln!("warning: could not read the recipe of {workspace_id} ({e})"))
            .ok()
    }

    /// Save it as the person has it, or forget it with `None`.
    pub fn save(&self, workspace_id: &str, recipe: Option<Recipe>) -> Result<(), String> {
        let path = self.path(workspace_id)?;
        let Some(recipe) = recipe else {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("could not forget the recipe ({e})")),
                _ => Ok(()),
            };
        };
        let recipe = tidy(recipe)?;
        std::fs::create_dir_all(&self.dir)
            .and_then(|()| crate::store::Store::write_atomic(&path, &serde_json::to_string_pretty(&recipe)?))
            .map_err(|e| format!("could not write the recipe down ({e})"))
    }
}

/// Without empty lines, and with no file that would be fetched from outside the project.
fn tidy(recipe: Recipe) -> Result<Recipe, String> {
    let lines = |all: Vec<String>| all.into_iter().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect::<Vec<_>>();
    let files = lines(recipe.files);
    if let Some(bad) = files.iter().find(|f| !inside(f)) {
        return Err(format!("{bad} is not a path inside the project"));
    }
    Ok(Recipe { files, setup: lines(recipe.setup), checks: lines(recipe.checks) })
}

fn inside(path: &str) -> bool {
    let path = Path::new(path);
    path.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        && path.components().any(|c| matches!(c, Component::Normal(_)))
}

/// What became of a new copy's setup.
#[derive(Debug, Default, PartialEq)]
pub struct Prepared {
    /// For the person, in a line.
    pub note: Option<String>,
    /// For the agent, with what the failing command printed, so that it can mend it.
    pub agent: Option<String>,
}

/// Make a new copy ready: bring its files over, then run its setup, stopping at the
/// first command that fails. Blocks for as long as setup takes.
pub fn prepare(recipe: &Recipe, project: &Path, copy: &Path, env: &[(String, String)], secrets: &secrets::Read) -> Prepared {
    let mut said = Vec::new();
    let missing: Vec<&str> = recipe.files.iter().map(String::as_str).filter(|f| !bring(project, copy, f)).collect();
    if !missing.is_empty() {
        said.push(format!("Not brought over from the project: {}.", missing.join(", ")));
    }
    let values = if recipe.setup.is_empty() { Ok(Vec::new()) } else { secrets(copy) };
    let values = match values {
        Ok(values) => values,
        Err(why) => {
            said.push(format!("Setup did not run. {why}"));
            return Prepared { note: Some(said.join(" ")), agent: Some(format!("Setting up this copy did not run: {why}")) };
        }
    };
    let failed = recipe.setup.iter().map(|command| run(command, copy, env, &values)).find(|ran| !ran.ok);
    let agent = failed.as_ref().map(|ran| {
        format!("Setting up this copy stopped at `{}`, and what came after it did not run. It printed:\n\n{}", ran.command, ran.tail)
    });
    if let Some(ran) = &failed {
        said.push(format!("Setup stopped at `{}`, and the agent was told why.", ran.command));
    }
    Prepared { note: (!said.is_empty()).then(|| said.join(" ")), agent }
}

/// Copy one file or folder, keeping links as links. Not over one that is there.
fn bring(project: &Path, copy: &Path, name: &str) -> bool {
    let (from, to) = (project.join(name), copy.join(name));
    if to.symlink_metadata().is_ok() {
        return true;
    }
    if from.symlink_metadata().is_err() || to.parent().is_some_and(|p| std::fs::create_dir_all(p).is_err()) {
        return false;
    }
    let mut cp = Command::new("cp");
    // A copy that shares the disk's blocks where the file system can, which makes a
    // large folder cost next to nothing.
    if cfg!(target_os = "macos") {
        cp.arg("-c");
    } else {
        cp.arg("--reflink=auto");
    }
    cp.arg("-pPR").arg(&from).arg(&to).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cp.status().is_ok_and(|s| s.success())
}

/// Run one command with the shell, in a process session of its own so that what it
/// starts ends with it. Never fails: how it went is in what it says.
///
/// `values` are secrets: it is given them as well, and they are hidden in what it says.
pub fn run(command: &str, folder: &Path, env: &[(String, String)], values: &[(String, String)]) -> Ran {
    run_for(command, folder, env, values, LIMIT, &AtomicBool::new(false))
}

/// The same, for as long as `stop` is not set.
pub fn run_until(command: &str, folder: &Path, env: &[(String, String)], values: &[(String, String)], stop: &AtomicBool) -> Ran {
    run_for(command, folder, env, values, LIMIT, stop)
}

fn run_for(command: &str, folder: &Path, env: &[(String, String)], values: &[(String, String)], limit: Duration, stop: &AtomicBool) -> Ran {
    let started = Instant::now();
    let ran = |ok: bool, tail: String| Ran { command: command.into(), ok, ms: started.elapsed().as_millis() as u64, tail };

    let mut sh = Command::new("sh");
    sh.args(["-c", command]).current_dir(folder).envs(env.iter().chain(values).cloned());
    sh.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Not one that a test would take for something to wait for a person on.
    sh.env("CI", "1").env("GIT_TERMINAL_PROMPT", "0");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Safety: `setsid` is safe to call between fork and exec.
        unsafe {
            sh.pre_exec(|| if libc::setsid() < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
        }
    }
    let mut child = match sh.spawn() {
        Ok(child) => child,
        Err(e) => return ran(false, format!("It could not be started: {e}")),
    };
    // Both are read as they come, or one that prints a lot would wait for us forever.
    let out = Arc::new(Mutex::new(Vec::<u8>::new()));
    let readers: Vec<_> = [child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>),
        child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)]
        .into_iter().flatten().map(|mut pipe| {
            let out = out.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                while let Ok(n @ 1..) = pipe.read(&mut buf) {
                    let mut out = out.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    out.extend_from_slice(&buf[..n]);
                    let over = out.len().saturating_sub(KEPT);
                    out.drain(..over);
                }
            })
        }).collect();

    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() >= limit || stop.load(Ordering::SeqCst) => break None,
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break None,
        }
    };
    // What it started may still hold the pipes open; it ends with it.
    #[cfg(unix)]
    crate::pty::end_process_sessions(&[child.id() as i32]);
    let _ = child.kill();
    let _ = child.wait();
    for reader in readers {
        let _ = reader.join();
    }
    let mut out = std::mem::take(&mut *out.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    // What was cut off at its beginning may be the rest of a secret, which nobody would know.
    if out.len() >= KEPT {
        out.drain(..out.iter().position(|b| *b == b'\n').map_or(KEPT / 2, |n| n + 1));
    }
    let tail = tail(&secrets::hide(&plain(&String::from_utf8_lossy(&out)), values));
    match status {
        Some(status) if status.success() => ran(true, tail),
        Some(status) => ran(false, match status.code() {
            Some(code) => format!("{tail}\n(It ended with {code}.)").trim_start().to_string(),
            None => format!("{tail}\n(It was stopped.)").trim_start().to_string(),
        }),
        None if stop.load(Ordering::SeqCst) => ran(false, format!("{tail}\n(It was stopped.)").trim_start().to_string()),
        None => ran(false, format!("{tail}\n(It took longer than {} minutes and was stopped.)", limit.as_secs() / 60).trim_start().to_string()),
    }
}

/// Without the codes that colour a terminal, which are noise anywhere else.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
        } else if chars.next_if_eq(&'[').is_some() {
            // Up to and with the letter that ends it.
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        }
    }
    out
}

/// The last [`TAIL`] bytes, from the start of a line.
fn tail(text: &str) -> String {
    let text = text.trim_end();
    if text.len() <= TAIL {
        return text.to_string();
    }
    let mut from = text.len() - TAIL;
    while !text.is_char_boundary(from) {
        from += 1;
    }
    let cut = &text[from..];
    cut.split_once('\n').map_or(cut, |(_, rest)| rest).to_string()
}

/// A free port for a copy, and none of `taken`.
pub fn free_port(taken: &[u16]) -> Option<u16> {
    (0..20).find_map(|_| {
        let port = std::net::TcpListener::bind(("127.0.0.1", 0)).ok()?.local_addr().ok()?.port();
        (!taken.contains(&port)).then_some(port)
    })
}

/// What a project seems to need, from what is in its folder. A suggestion for a person
/// to correct and save, never run as it is.
pub fn draft(folder: &Path) -> Recipe {
    let has = |name: &str| folder.join(name).exists();
    let mut recipe = Recipe { files: local_files(folder), ..Recipe::default() };

    let node = [("pnpm-lock.yaml", "pnpm", "pnpm install --frozen-lockfile"), ("yarn.lock", "yarn", "yarn install"),
        ("bun.lock", "bun", "bun install"), ("bun.lockb", "bun", "bun install"), ("package-lock.json", "npm", "npm ci")];
    if has("package.json") {
        let (tool, install) = node.iter().find(|(lock, ..)| has(lock)).map_or(("npm", "npm install"), |(_, t, i)| (*t, *i));
        recipe.setup.push(install.into());
        let scripts = std::fs::read_to_string(folder.join("package.json")).ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|p| p["scripts"].as_object().map(|s| s.keys().cloned().collect::<Vec<_>>()))
            .unwrap_or_default();
        for script in ["typecheck", "lint", "test"] {
            if scripts.iter().any(|s| s == script) {
                recipe.checks.push(if script == "test" { format!("{tool} test") } else { format!("{tool} run {script}") });
            }
        }
    }
    if has("Cargo.toml") {
        recipe.checks.push("cargo test".into());
    }
    if has("go.mod") {
        recipe.setup.push("go mod download".into());
        recipe.checks.push("go test ./...".into());
    }
    if has("uv.lock") {
        recipe.setup.push("uv sync".into());
        recipe.checks.push("uv run pytest".into());
    } else if has("poetry.lock") {
        recipe.setup.push("poetry install".into());
        recipe.checks.push("poetry run pytest".into());
    }
    if recipe.checks.is_empty() && std::fs::read_to_string(folder.join("Makefile")).is_ok_and(|m| m.lines().any(|l| l.starts_with("test:"))) {
        recipe.checks.push("make test".into());
    }
    recipe
}

/// Small files git ignores at the top of the folder, which is where `.env` and the like
/// are. What is built or downloaded is made again by setup, and is not among them.
fn local_files(folder: &Path) -> Vec<String> {
    let out = Command::new("git")
        .args(["ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "--no-empty-directory"])
        .current_dir(folder).stdin(Stdio::null()).stderr(Stdio::null()).output();
    let Ok(out) = out else { return Vec::new() };
    let mut files: Vec<String> = String::from_utf8_lossy(&out.stdout).lines()
        .filter(|l| !l.contains('/'))
        .filter(|l| !l.ends_with(".log") && l != &".DS_Store")
        .filter(|l| std::fs::metadata(folder.join(l)).is_ok_and(|m| m.is_file() && m.len() <= 1 << 20))
        .map(String::from)
        .collect();
    files.sort();
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::copy::tests::{commit, project};

    #[test]
    fn a_new_copy_gets_its_files_and_is_set_up() {
        let (_dir, shop) = project();
        std::fs::write(shop.join(".gitignore"), ".env\nnode_modules/\n").unwrap();
        commit(&shop, "ignore");
        std::fs::write(shop.join(".env"), "KEY=1\n").unwrap();
        let copy = tempfile::tempdir().unwrap();
        let recipe = Recipe {
            files: vec![".env".into(), "nowhere.txt".into()],
            setup: vec!["echo \"$COWORK_PORT\" > port".into(), "false".into(), "touch never".into()],
            checks: vec![],
        };
        let env = [(PORT.to_string(), "4321".to_string())];
        let Prepared { note, agent } = prepare(&recipe, &shop, copy.path(), &env, &|_| Ok(Vec::new()));
        let (note, agent) = (note.unwrap(), agent.unwrap());
        assert_eq!(std::fs::read_to_string(copy.path().join(".env")).unwrap(), "KEY=1\n");
        assert_eq!(std::fs::read_to_string(copy.path().join("port")).unwrap(), "4321\n");
        assert!(!copy.path().join("never").exists(), "it stops at the first that fails");
        assert!(note.contains("nowhere.txt") && note.contains("`false`"), "{note}");
        assert!(agent.contains("`false`") && agent.contains("ended with 1"), "{agent}");

        std::fs::write(shop.join(".env"), "KEY=2\n").unwrap();
        assert_eq!(prepare(&Recipe { files: vec![".env".into()], ..Recipe::default() }, &shop, copy.path(), &env, &|_| Ok(Vec::new())), Prepared::default());
        assert_eq!(std::fs::read_to_string(copy.path().join(".env")).unwrap(), "KEY=1\n", "what is there stays");
    }

    #[test]
    fn a_command_says_how_it_went() {
        let dir = tempfile::tempdir().unwrap();
        let ran = ["echo fine", "echo broken >&2; exit 3", "echo after"].iter().map(|c| run(c, dir.path(), &[], &[])).collect::<Vec<_>>();
        assert_eq!(ran.iter().map(|r| r.ok).collect::<Vec<_>>(), [true, false, true]);
        assert_eq!(ran[0].tail, "fine");
        assert_eq!(plain("\x1b[31mNo tests\x1b[39m \x1b[2;1mfound\x1b[0m"), "No tests found");
        assert_eq!(ran[1].tail, "broken\n(It ended with 3.)");
    }

    #[test]
    fn a_command_that_takes_too_long_is_stopped_with_what_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let started = Instant::now();
        // The child keeps the pipe open after the shell is gone.
        let ran = run_for("sleep 30 & echo begun; wait", dir.path(), &[], &[], Duration::from_millis(500), &AtomicBool::new(false));
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(!ran.ok && ran.tail.starts_with("begun") && ran.tail.contains("longer than"), "{ran:?}");
    }

    #[test]
    fn a_lot_of_output_neither_blocks_nor_is_all_kept() {
        let dir = tempfile::tempdir().unwrap();
        let ran = run("seq 1 200000; echo last", dir.path(), &[], &[]);
        assert!(ran.ok && ran.tail.ends_with("200000\nlast") && ran.tail.len() <= TAIL, "{}", ran.tail.len());
        assert!(ran.tail.lines().next().unwrap().parse::<u32>().is_ok(), "from the start of a line");
    }

    #[test]
    fn only_what_a_person_saved_is_kept_and_only_inside_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let recipes = Recipes::open(dir.path().join("recipes"));
        assert_eq!(recipes.get("w1"), None);
        let recipe = Recipe { files: vec![" .env ".into(), "".into()], setup: vec!["npm ci".into()], checks: vec![] };
        recipes.save("w1", Some(recipe)).unwrap();
        assert_eq!(recipes.get("w1").unwrap().files, [".env"]);
        for bad in ["../secrets", "/etc/passwd", "a/../../b", "."] {
            let recipe = Recipe { files: vec![bad.into()], ..Recipe::default() };
            assert!(recipes.save("w1", Some(recipe)).is_err(), "{bad}");
        }
        assert!(recipes.save("../w", Some(Recipe::default())).is_err());
        recipes.save("w1", None).unwrap();
        assert_eq!(recipes.get("w1"), None);
        recipes.save("w1", None).unwrap();
    }

    #[test]
    fn a_draft_reads_the_project() {
        let (_dir, shop) = project();
        std::fs::write(shop.join(".gitignore"), ".env*\n*.log\nnode_modules/\n").unwrap();
        std::fs::write(shop.join("package.json"), r#"{"scripts":{"test":"vitest","lint":"eslint .","dev":"vite"}}"#).unwrap();
        std::fs::write(shop.join("pnpm-lock.yaml"), "").unwrap();
        commit(&shop, "node");
        for name in [".env", ".env.local", "debug.log"] {
            std::fs::write(shop.join(name), "x").unwrap();
        }
        std::fs::create_dir_all(shop.join("node_modules/x")).unwrap();
        std::fs::write(shop.join("node_modules/x/i.js"), "").unwrap();
        assert_eq!(draft(&shop), Recipe {
            files: vec![".env".into(), ".env.local".into()],
            setup: vec!["pnpm install --frozen-lockfile".into()],
            checks: vec!["pnpm run lint".into(), "pnpm test".into()],
        });
        assert_eq!(draft(&shop.join("api")), Recipe::default());
    }
}
