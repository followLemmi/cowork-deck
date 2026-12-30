//! The TCP ports that something the deck started listens on: an agent's dev server,
//! a preview, a test database (#574). Those are the ones worth opening from another
//! machine, so the list is of the daemon's descendants only, and not of every
//! service the machine runs.

use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// A port something listens on, and what.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listening {
    pub port: u16,
    /// The program's name, as the system has it.
    pub program: String,
    /// Where it runs, which says whose it is: a task's working copy, say.
    pub dir: Option<String>,
}

/// What this process's descendants listen on, by port.
pub fn listening() -> Vec<Listening> {
    listening_under(std::process::id())
}

/// What the descendants of `root` listen on, by port, one entry each.
pub fn listening_under(root: u32) -> Vec<Listening> {
    let parents = parents();
    let mine: HashSet<u32> = parents.keys().copied().filter(|&pid| descends(pid, root, &parents)).collect();
    let mut found: Vec<Listening> = sockets(&mine).into_iter().map(|(_, l)| l).collect();
    found.sort_by_key(|l| l.port);
    found.dedup_by_key(|l| l.port);
    found
}

fn descends(mut pid: u32, root: u32, parents: &HashMap<u32, u32>) -> bool {
    // Bounded, in case a table read while it changed has a loop.
    for _ in 0..64 {
        match parents.get(&pid) {
            Some(&parent) if parent == root => return true,
            Some(&parent) if parent > 1 && parent != pid => pid = parent,
            _ => return false,
        }
    }
    false
}

#[cfg(target_os = "linux")]
fn parents() -> HashMap<u32, u32> {
    let mut all = HashMap::new();
    for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else { continue };
        if let Some(parent) = parent_in_stat(&stat) {
            all.insert(pid, parent);
        }
    }
    all
}

/// The fourth field, counted after the name, which may hold spaces and brackets.
#[cfg(any(target_os = "linux", test))]
fn parent_in_stat(stat: &str) -> Option<u32> {
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// What each of these processes listens on.
#[cfg(target_os = "linux")]
pub fn sockets(pids: &HashSet<u32>) -> Vec<(u32, Listening)> {
    let mut ports: HashMap<u64, u16> = HashMap::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        if let Ok(text) = std::fs::read_to_string(table) {
            ports.extend(listening_in_table(&text));
        }
    }
    let mut found = Vec::new();
    for &pid in pids {
        let base = std::path::PathBuf::from(format!("/proc/{pid}"));
        let Ok(fds) = std::fs::read_dir(base.join("fd")) else { continue };
        let mut seen = HashSet::new();
        for fd in fds.flatten() {
            let Ok(link) = std::fs::read_link(fd.path()) else { continue };
            let Some(inode) = link.to_str().and_then(|l| l.strip_prefix("socket:[")).and_then(|l| l.strip_suffix(']'))
                .and_then(|i| i.parse::<u64>().ok()) else { continue };
            if let Some(&port) = ports.get(&inode) {
                if seen.insert(port) {
                    found.push((pid, Listening {
                        port,
                        program: std::fs::read_to_string(base.join("comm")).unwrap_or_default().trim().to_string(),
                        dir: std::fs::read_link(base.join("cwd")).ok().map(|d| d.to_string_lossy().into_owned()),
                    }));
                }
            }
        }
    }
    found
}

/// The sockets of a `/proc/net/tcp` table that listen, by inode, and their ports.
#[cfg(any(target_os = "linux", test))]
fn listening_in_table(text: &str) -> Vec<(u64, u16)> {
    text.lines().skip(1).filter_map(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        // `0A` is LISTEN.
        if fields.get(3) != Some(&"0A") {
            return None;
        }
        let port = u16::from_str_radix(fields.get(1)?.rsplit_once(':')?.1, 16).ok()?;
        let inode = fields.get(9)?.parse().ok()?;
        Some((inode, port))
    }).collect()
}

#[cfg(target_os = "macos")]
fn parents() -> HashMap<u32, u32> {
    let out = std::process::Command::new("ps").args(["-A", "-o", "pid=,ppid="]).output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    text.lines().filter_map(|l| {
        let mut words = l.split_whitespace();
        Some((words.next()?.parse().ok()?, words.next()?.parse().ok()?))
    }).collect()
}

#[cfg(target_os = "macos")]
pub fn sockets(pids: &HashSet<u32>) -> Vec<(u32, Listening)> {
    if pids.is_empty() {
        return Vec::new();
    }
    let list = pids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    let lsof = |args: &[&str]| std::process::Command::new("lsof").args(args).output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    // `-F` writes a field to a line: `p` the process, `c` its name, `n` the address.
    let mut found = Vec::new();
    let (mut pid, mut program) = (0u32, String::new());
    for line in lsof(&["-nP", "-a", "-p", &list, "-iTCP", "-sTCP:LISTEN", "-Fpcn"]).lines() {
        match line.split_at_checked(1) {
            Some(("p", p)) => pid = p.parse().unwrap_or(0),
            Some(("c", c)) => program = c.to_string(),
            Some(("n", n)) => {
                if let Some(port) = n.rsplit_once(':').and_then(|(_, p)| p.parse().ok()) {
                    found.push((pid, Listening { port, program: program.clone(), dir: None }));
                }
            }
            _ => {}
        }
    }
    let mut dirs = HashMap::new();
    let mut at = 0u32;
    for line in lsof(&["-a", "-p", &list, "-d", "cwd", "-Fpn"]).lines() {
        match line.split_at_checked(1) {
            Some(("p", p)) => at = p.parse().unwrap_or(0),
            Some(("n", n)) => {
                dirs.insert(at, n.to_string());
            }
            _ => {}
        }
    }
    found.into_iter().map(|(pid, mut l)| {
        l.dir = dirs.get(&pid).cloned();
        (pid, l)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_this_process_listens_on_is_found_under_its_parent() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let parent = parents()[&std::process::id()];
        let found = listening_under(parent);
        let it = found.iter().find(|l| l.port == port).unwrap_or_else(|| panic!("{port} not in {found:?}"));
        assert!(!it.program.is_empty());
        assert!(!listening_under(std::process::id()).iter().any(|l| l.port == port), "only descendants count");
    }

    #[test]
    fn a_process_name_with_brackets_does_not_hide_its_parent() {
        assert_eq!(parent_in_stat("42 (a) b (c)) S 7 42 42 0"), Some(7));
    }

    #[test]
    fn only_listening_sockets_are_read_off_the_table() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
            0: 0100007F:1435 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 98765 1 0\n\
            1: 0100007F:1435 0100007F:C350 01 00000000:00000000 00:00000000 00000000  1000        0 11111 1 0\n";
        assert_eq!(listening_in_table(table), [(98765, 5173)]);
    }
}
