//! The processes of this machine: what each takes, who started it, and which session
//! its agent works in, which every process an agent starts inherits as a variable. So
//! one that outlives the command that started it is still known as that session's.

use std::collections::HashMap;

/// The variable an agent's process has the session in.
pub const SESSION: &str = "COWORK_SESSION";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Proc {
    pub parent: u32,
    pub program: String,
    /// The whole command, as it was started.
    pub line: String,
    /// In bytes.
    pub memory: u64,
    /// Of one processor, in percent, just now.
    pub cpu: f64,
    pub since_ms: i64,
    pub session: Option<String>,
    /// It runs in a container, which is counted as one.
    pub contained: bool,
}

/// Everything that runs, by its number. Takes a moment, over which the use of the
/// processor is measured.
pub fn table() -> HashMap<u32, Proc> {
    read()
}

/// What `pid` started, and what that started, and itself.
pub fn tree(pid: u32, all: &HashMap<u32, Proc>) -> Vec<u32> {
    let mut found = vec![pid];
    let mut at = 0;
    while let Some(&one) = found.get(at) {
        found.extend(all.iter().filter(|(child, p)| p.parent == one && !found.contains(child)).map(|(child, _)| *child).collect::<Vec<_>>());
        at += 1;
    }
    found
}

/// End these: asked first, and made to after a while. Blocks for that long at most.
#[cfg(unix)]
pub fn end(pids: &[u32]) {
    let own = std::process::id();
    let pids: Vec<i32> = pids.iter().filter(|p| **p > 1 && **p != own).filter_map(|p| i32::try_from(*p).ok()).collect();
    let there = |p: &i32| unsafe { libc::kill(*p, 0) } == 0;
    // Safety: signals to processes that were just seen to be a session's.
    pids.iter().for_each(|p| unsafe { libc::kill(*p, libc::SIGTERM); });
    for _ in 0..30 {
        if !pids.iter().any(there) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    pids.iter().filter(|p| there(p)).for_each(|p| unsafe { libc::kill(*p, libc::SIGKILL); });
}

#[cfg(not(unix))]
pub fn end(_pids: &[u32]) {}

#[cfg(target_os = "linux")]
fn read() -> HashMap<u32, Proc> {
    use std::path::Path;
    // Safety: it only asks for two numbers of the system.
    let (hertz, page) = unsafe { (libc::sysconf(libc::_SC_CLK_TCK).max(1) as f64, libc::sysconf(libc::_SC_PAGESIZE).max(1) as u64) };
    let stats = || -> HashMap<u32, Stat> {
        std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| {
            let pid = e.file_name().to_str()?.parse().ok()?;
            Some((pid, stat(&std::fs::read_to_string(e.path().join("stat")).ok()?)?))
        }).collect()
    };
    let boot = std::fs::read_to_string("/proc/stat").ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse::<i64>().ok())).unwrap_or(0);
    let before = stats();
    let began = std::time::Instant::now();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let after = stats();
    let passed = began.elapsed().as_secs_f64();
    after.into_iter().map(|(pid, s)| {
        let base = Path::new("/proc").join(pid.to_string());
        let words = |name: &str| std::fs::read(base.join(name)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let used = before.get(&pid).filter(|b| b.started == s.started).map_or(0, |b| s.used.saturating_sub(b.used));
        let line = words("cmdline").replace('\0', " ").trim().to_string();
        (pid, Proc {
            parent: s.parent,
            line: if line.is_empty() { s.program.clone() } else { line },
            program: s.program,
            memory: s.pages * page,
            cpu: used as f64 / hertz / passed * 100.0,
            since_ms: boot * 1000 + (s.started as f64 / hertz * 1000.0) as i64,
            session: words("environ").split('\0').find_map(|v| v.strip_prefix(SESSION)?.strip_prefix('=')).map(str::to_string),
            contained: ["docker", "libpod", "containerd"].iter().any(|c| words("cgroup").contains(c)),
        })
    }).collect()
}

/// What is wanted of a process's `stat`.
#[cfg(any(target_os = "linux", test))]
#[derive(Debug, PartialEq)]
struct Stat {
    program: String,
    parent: u32,
    used: u64,
    started: u64,
    pages: u64,
}

#[cfg(any(target_os = "linux", test))]
fn stat(text: &str) -> Option<Stat> {
    // The name may hold spaces and brackets itself.
    let (open, close) = (text.find('(')?, text.rfind(')')?);
    let rest: Vec<&str> = text[close + 1..].split_whitespace().collect();
    let at = |i: usize| rest.get(i)?.parse::<u64>().ok();
    Some(Stat { program: text[open + 1..close].into(), parent: at(1)? as u32, used: at(11)? + at(12)?, started: at(19)?, pages: at(21)? })
}

#[cfg(not(target_os = "linux"))]
fn read() -> HashMap<u32, Proc> {
    let ps = |args: &[&str]| std::process::Command::new("ps").args(args).output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    // With `-E` the variables follow the command, so the command itself is asked apart.
    let marks: HashMap<u32, String> = ps(&["-A", "-E", "-ww", "-o", "pid=,command="]).lines().filter_map(|l| {
        let mark = l.split_whitespace().find_map(|w| w.strip_prefix(SESSION)?.strip_prefix('='))?;
        Some((l.split_whitespace().next()?.parse().ok()?, mark.to_string()))
    }).collect();
    ps(&["-A", "-ww", "-o", "pid=,ppid=,rss=,%cpu=,etime=,command="]).lines().filter_map(|l| {
        let (pid, mut p) = line_of_ps(l, chrono::Utc::now().timestamp_millis())?;
        p.session = marks.get(&pid).cloned();
        Some((pid, p))
    }).collect()
}

/// A line of `ps -o pid=,ppid=,rss=,%cpu=,etime=,command=`.
#[cfg(any(not(target_os = "linux"), test))]
fn line_of_ps(line: &str, now: i64) -> Option<(u32, Proc)> {
    let mut rest = line;
    let mut word = || {
        rest = rest.trim_start();
        let (one, left) = rest.split_once(char::is_whitespace)?;
        rest = left;
        Some(one)
    };
    let (pid, parent, kilobytes, cpu, for_) = (word()?, word()?, word()?, word()?, word()?);
    let (days, clock) = for_.split_once('-').unwrap_or(("0", for_));
    let seconds = clock.split(':').try_fold(0i64, |sum, part| Some(sum * 60 + part.parse::<i64>().ok()?))? + days.parse::<i64>().ok()? * 86_400;
    let line = rest.trim().to_string();
    let program = line.split_whitespace().next().unwrap_or_default().rsplit('/').next().unwrap_or_default().to_string();
    Some((pid.parse().ok()?, Proc {
        parent: parent.parse().ok()?, program, line, memory: kilobytes.parse::<u64>().ok()? * 1024,
        cpu: cpu.replace(',', ".").parse().ok()?, since_ms: now - seconds * 1000, session: None, contained: false,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_is_known_by_its_session_after_its_parent_is_gone() {
        // The shell ends at once, and what it started stays without a parent of ours.
        let mut sh = std::process::Command::new("sh").args(["-c", "sleep 60 & echo $!"]).env(SESSION, "S-one")
            .stdout(std::process::Stdio::piped()).spawn().unwrap();
        let mut said = String::new();
        let mut out = std::io::BufReader::new(sh.stdout.take().unwrap());
        std::io::BufRead::read_line(&mut out, &mut said).unwrap();
        let pid: u32 = said.trim().parse().unwrap();
        sh.wait().unwrap();
        let all = table();
        let it = &all[&pid];
        assert_eq!((it.session.as_deref(), it.line.as_str()), (Some("S-one"), "sleep 60"));
        assert!(it.memory > 0 && (chrono::Utc::now().timestamp_millis() - it.since_ms).abs() < 60_000, "{it:?}");
        end(&[pid]);
        let state = table().get(&pid).map(|p| p.line.clone());
        assert!(state.is_none() || state.as_deref() == Some("sleep"), "{state:?}");
    }

    #[test]
    fn a_tree_is_all_that_came_of_one() {
        let of = |parent| Proc { parent, ..Proc::default() };
        let all = HashMap::from([(2, of(1)), (3, of(2)), (4, of(3)), (5, of(1))]);
        let mut found = tree(2, &all);
        found.sort_unstable();
        assert_eq!(found, [2, 3, 4]);
    }

    #[test]
    fn what_the_system_says_of_a_process_is_read() {
        let line = "42 (a) b (c)) S 7 42 42 0 -1 4194304 1 2 3 4 10 5 0 0 20 0 1 0 900 12345 77 0";
        assert_eq!(stat(line), Some(Stat { program: "a) b (c)".into(), parent: 7, used: 15, started: 900, pages: 77 }));
        let (pid, p) = line_of_ps("  501     1  2048   1.5 01-00:01:05 /usr/bin/node server.js --port 1", 1_000_000_000).unwrap();
        assert_eq!((pid, p.program.as_str(), p.line.as_str(), p.memory, p.cpu), (501, "node", "/usr/bin/node server.js --port 1", 2 << 20, 1.5));
        assert_eq!(p.since_ms, 1_000_000_000 - 86_465_000);
    }
}
