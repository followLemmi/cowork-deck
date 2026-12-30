//! An agent's containers (ADR-0028). They belong to the Docker daemon and not to the
//! agent's process, so neither the slice nor ending the agent reaches them. So a
//! container an agent starts gets limits of its own and the task's name on it, and
//! goes with the task.
//!
//! `docker run` is changed before it runs: our hook gives the runtime the command
//! with the limits and the label in it. `docker compose up` cannot be changed that
//! way, and is known afterwards by the folder Compose writes on its containers.

use std::process::{Command, Stdio};

/// The label that says which task a container is of.
pub const LABEL: &str = "cowork-deck.task";
/// What Compose writes on its containers: the folder it ran in.
const COMPOSE_DIR: &str = "com.docker.compose.project.working_dir";

pub const ASK: &str = "This starts a container. cowork-deck gives it limits of its own and removes it with the task.";

/// Whether this line starts a container.
pub fn starts(line: &str) -> bool {
    segments(line).iter().any(|words| started(words).is_some())
}

/// The line with every `docker run` in it given `task`'s label and the limits, unless
/// it sets those itself. `None` if there is no `docker run` in it.
pub fn limited(line: &str, task: &str, memory_gb: u32, cpus: u32) -> Option<String> {
    let mut inserts: Vec<(usize, String)> = Vec::new();
    for words in segments(line) {
        let Some(at) = started(&words) else { continue };
        let Some(run) = run_word(&words) else { continue };
        let has = |flags: &[&str]| words[at..].iter().any(|(_, _, w)| flags.iter().any(|f| w == f || w.starts_with(&format!("{f}="))));
        let mut added = format!(" --label {LABEL}={task}");
        if !has(&["--memory", "-m"]) {
            added.push_str(&format!(" --memory {memory_gb}g"));
        }
        if !has(&["--cpus"]) {
            added.push_str(&format!(" --cpus {cpus}"));
        }
        inserts.push((words[run].1, added));
    }
    if inserts.is_empty() {
        return None;
    }
    let mut out = line.to_string();
    for (at, added) in inserts.into_iter().rev() {
        out.insert_str(at, &added);
    }
    Some(out)
}

/// Where the program's words begin, if these words start a container with it.
fn started(words: &[(usize, usize, String)]) -> Option<usize> {
    let at = words.iter().position(|(_, _, w)| !(w.contains('=') && !w.starts_with('-')))?;
    let program = words[at].2.rsplit('/').next().unwrap_or_default();
    let args: Vec<&str> = words[at + 1..].iter().map(|(_, _, w)| w.as_str()).filter(|w| !w.starts_with('-')).collect();
    let yes = match program {
        "docker" | "podman" | "nerdctl" => match args.first().copied() {
            Some("run") => true,
            Some("container") => args.get(1) == Some(&"run"),
            Some("compose") => matches!(args.get(1).copied(), Some("up" | "run")),
            _ => false,
        },
        "docker-compose" | "podman-compose" => matches!(args.first().copied(), Some("up" | "run")),
        _ => false,
    };
    yes.then_some(at)
}

/// The word `run` of a `docker run` or `docker container run`, which the flags go after.
fn run_word(words: &[(usize, usize, String)]) -> Option<usize> {
    let at = started(words)?;
    let program = words[at].2.rsplit('/').next().unwrap_or_default();
    if !matches!(program, "docker" | "podman" | "nerdctl") {
        return None;
    }
    let mut args = (at + 1..words.len()).filter(|i| !words[*i].2.starts_with('-'));
    match words[args.next()?].2.as_str() {
        "run" => (at + 1..words.len()).find(|i| words[*i].2 == "run"),
        "container" => args.next().filter(|i| words[*i].2 == "run"),
        _ => None,
    }
}

/// The simple commands of a line, each as its words with where they begin and end.
/// Quotes keep a separator inside them; anything finer is not needed to find a
/// `docker run`.
fn segments(line: &str) -> Vec<Vec<(usize, usize, String)>> {
    let (mut all, mut words) = (Vec::new(), Vec::new());
    let mut word: Option<(usize, String)> = None;
    let mut quote: Option<char> = None;
    for (i, c) in line.char_indices() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else if let Some((_, w)) = &mut word {
                w.push(c);
            }
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                word.get_or_insert((i, String::new()));
            }
            ' ' | '\t' | '\n' | ';' | '|' | '&' | '(' | ')' => {
                if let Some((start, w)) = word.take() {
                    words.push((start, i, w));
                }
                if c != ' ' && c != '\t' && !words.is_empty() {
                    all.push(std::mem::take(&mut words));
                }
            }
            _ => word.get_or_insert((i, String::new())).1.push(c),
        }
    }
    if let Some((start, w)) = word {
        words.push((start, line.len(), w));
    }
    if !words.is_empty() {
        all.push(words);
    }
    all
}

/// A container as Docker lists it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    pub running: bool,
    pub since_ms: i64,
    /// Those of this machine that lead into it.
    pub ports: Vec<u16>,
    /// The task or the session it was started for, by our label.
    pub task: String,
    /// The folder Compose ran in.
    pub dir: String,
}

impl Container {
    /// Whether it is of this task, or was started by Compose in one of its folders.
    pub fn of(&self, task: &str, folders: &[String]) -> bool {
        self.task == task || (!self.dir.is_empty() && folders.iter().any(|f| !f.is_empty() && within(&self.dir, f)))
    }
}

/// All there are. None without Docker.
pub fn list() -> Vec<Container> {
    let format = format!("{{{{.ID}}}}\t{{{{.Names}}}}\t{{{{.Image}}}}\t{{{{.State}}}}\t{{{{.CreatedAt}}}}\t{{{{.Ports}}}}\t{{{{.Label \"{LABEL}\"}}}}\t{{{{.Label \"{COMPOSE_DIR}\"}}}}");
    docker(&["ps", "-a", "--format", &format]).unwrap_or_default().lines().filter_map(listed).collect()
}

fn listed(line: &str) -> Option<Container> {
    let mut parts = line.split('\t').map(str::to_string);
    let (id, name, image, state, created) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    // The name of the zone after the offset says nothing new.
    let since = created.split(' ').take(3).collect::<Vec<_>>().join(" ");
    let mut ports: Vec<u16> = parts.next()?.split(", ").filter_map(|p| p.split_once("->")?.0.rsplit(':').next()?.parse().ok()).collect();
    ports.sort_unstable();
    ports.dedup();
    Some(Container {
        id, name, image, running: state == "running" || state == "restarting", ports,
        since_ms: chrono::DateTime::parse_from_str(&since, "%Y-%m-%d %H:%M:%S %z").map_or(0, |t| t.timestamp_millis()),
        task: parts.next().unwrap_or_default(), dir: parts.next().unwrap_or_default(),
    })
}

/// The memory, in bytes, and the processor, in percent of one, that running containers
/// take, by the beginning of their ids. Takes about two seconds.
pub fn taken() -> std::collections::HashMap<String, (u64, f64)> {
    docker(&["stats", "--no-stream", "--format", "{{.ID}}\t{{.MemUsage}}\t{{.CPUPerc}}"]).unwrap_or_default().lines().filter_map(|line| {
        let mut parts = line.split('\t');
        let (id, memory, cpu) = (parts.next()?, parts.next()?, parts.next()?);
        Some((id.to_string(), (size(memory.split('/').next()?.trim())?, cpu.trim_end_matches('%').parse().ok()?)))
    }).collect()
}

/// `12.5MiB` in bytes.
fn size(text: &str) -> Option<u64> {
    let at = text.find(|c: char| c.is_ascii_alphabetic())?;
    let unit = match &text[at..] {
        "B" => 1.0,
        "kB" => 1e3, "KiB" => 1024.0,
        "MB" => 1e6, "MiB" => 1_048_576.0,
        "GB" => 1e9, "GiB" => 1_073_741_824.0,
        _ => return None,
    };
    Some((text[..at].parse::<f64>().ok()? * unit) as u64)
}

/// Stop these, and keep what is in them. Says whether that went well.
pub fn stop(ids: &[String]) -> bool {
    let mut args = vec!["stop"];
    args.extend(ids.iter().map(String::as_str));
    ids.is_empty() || docker(&args).is_some()
}

/// Remove the containers of a task: those with its label, and those Compose started
/// in one of its folders. Whatever fails is said and left.
pub fn remove(task: &str, folders: &[String]) {
    let all = list();
    let mut args = vec!["rm", "-f", "-v"];
    args.extend(all.iter().filter(|c| c.of(task, folders)).map(|c| c.id.as_str()));
    if args.len() > 3 && docker(&args).is_none() {
        eprintln!("warning: the containers of task {task} could not be removed");
    }
}

fn within(dir: &str, folder: &str) -> bool {
    let folder = folder.trim_end_matches('/');
    dir == folder || dir.starts_with(&format!("{folder}/"))
}

/// What Docker printed, if it is there and did it.
fn docker(args: &[&str]) -> Option<String> {
    let out = Command::new("docker").args(args).stdin(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_a_line_that_starts_a_container() {
        for yes in ["docker run --rm -it node:22 npm test", "cd x && docker compose up -d", "FOO=1 podman run alpine",
            "docker container run redis", "docker-compose up"] {
            assert!(starts(yes), "{yes}");
        }
        for no in ["docker ps", "docker build .", "docker compose down", "echo 'docker run'", "docker images | grep run"] {
            assert!(!starts(no), "{no}");
        }
    }

    #[test]
    fn a_docker_run_gets_the_task_and_limits_it_does_not_set_itself() {
        assert_eq!(
            limited("docker run --rm node:22 npm test", "T1", 4, 2).unwrap(),
            "docker run --label cowork-deck.task=T1 --memory 4g --cpus 2 --rm node:22 npm test"
        );
        assert_eq!(
            limited("cd app && docker run -m 1g --cpus=1 x && podman container run y", "T", 4, 2).unwrap(),
            "cd app && docker run --label cowork-deck.task=T -m 1g --cpus=1 x && podman container run --label cowork-deck.task=T --memory 4g --cpus 2 y"
        );
        assert_eq!(limited("docker compose up -d", "T", 4, 2), None);
        assert_eq!(limited("echo \"docker run\"", "T", 4, 2), None);
    }

    #[test]
    fn a_compose_folder_is_the_task_s_when_it_is_in_its_copy() {
        assert!(within("/w/t1", "/w/t1/"));
        assert!(within("/w/t1/app", "/w/t1"));
        assert!(!within("/w/t10", "/w/t1"));
    }

    #[test]
    fn a_container_is_read_with_its_ports_and_whose_it_is() {
        let c = listed("f2\tshop-db-1\tpostgres:17\trunning\t2026-12-24 20:25:35 +0300 +03\t0.0.0.0:5433->5432/tcp, [::]:5433->5432/tcp, 9000/tcp\t\t/w/t1/app").unwrap();
        assert_eq!((c.name.as_str(), c.running, &c.ports[..], c.since_ms), ("shop-db-1", true, &[5433][..], 1_798_133_135_000));
        assert!(c.of("T", &["/w/t1".into()]) && !c.of("T", &["/w/t2".into()]));
        assert!(!listed("a\tb\tc\texited\t2026-12-24 20:25:35 +0300 MSK\t\tT\t").unwrap().running);
        assert_eq!([size("12.5MiB"), size("1.5GiB"), size("0B"), size("--")], [Some(13_107_200), Some(1_610_612_736), Some(0), None]);
    }
}
