//! Setting up another machine over SSH: put the daemon there, keep it running as a
//! service, and pair with it (#573). ADR-0023 keeps SSH for exactly this.
//!
//! Everything goes through the `ssh` program the person already uses, so their
//! config, keys, agent, jump hosts and known hosts all apply, and nothing here holds
//! a secret. No password is ever asked for: a host that wants one is said to need a
//! key instead.
//!
//! **A host key is never accepted unseen.** A host ssh does not know yet is first
//! looked at, and its key's fingerprint is shown to the person. Only that key is
//! then written to their known hosts, and only if the host shows the same one when
//! it is connected to again. (Signed in, ssh learns the host's other keys from it
//! by itself, each proved with the one that was checked.)
//!
//! **The daemon is the one this machine runs**, copied over with its helpers. So
//! a machine is set up from one of the same system and processor for now; another
//! kind is refused before anything is changed on it.

use super::devices::Device;
use super::{LetIn, Peers};
use crate::daemon::local::{HELPERS, PROGRAM};
use serde::Serialize;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// Where the daemon goes on the other machine, below its home.
pub(super) const PLACE: &str = ".local/lib/cowork-deck";
/// The systemd unit, below the home.
const UNIT: &str = ".config/systemd/user/cowork-deckd.service";
/// The launchd agent, below the home.
const AGENT: &str = "Library/LaunchAgents/dev.coworkdeck.deckd.plist";
const LABEL: &str = "dev.coworkdeck.deckd";

/// The hosts named in the person's SSH config, in its order, without patterns.
pub fn hosts(home: &Path) -> Vec<String> {
    let mut found = Vec::new();
    read_config(&home.join(".ssh/config"), home, &mut found, 0);
    found
}

fn read_config(path: &Path, home: &Path, found: &mut Vec<String>, depth: u32) {
    let Ok(text) = std::fs::read_to_string(path) else { return };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // `Keyword value`, or `Keyword=value`.
        let (keyword, rest) = match line.find(|c: char| c.is_whitespace() || c == '=') {
            Some(at) => (&line[..at], line[at..].trim_start_matches(|c: char| c.is_whitespace() || c == '=')),
            None => continue,
        };
        let words = rest.split_whitespace().map(|w| w.trim_matches('"'));
        if keyword.eq_ignore_ascii_case("host") {
            for name in words {
                if !name.is_empty() && !name.contains(['*', '?', '!']) && named(name) && !found.iter().any(|f| f == name) {
                    found.push(name.to_string());
                }
            }
        } else if keyword.eq_ignore_ascii_case("include") && depth < 8 {
            for pattern in words {
                for file in included(pattern, home) {
                    read_config(&file, home, found, depth + 1);
                }
            }
        }
    }
}

/// The files an `Include` names: from `~/.ssh` when not absolute, with `*` and `?`
/// in the last part of the path.
fn included(pattern: &str, home: &Path) -> Vec<PathBuf> {
    let path = match pattern.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if pattern.starts_with('/') => PathBuf::from(pattern),
        None => home.join(".ssh").join(pattern),
    };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !name.contains(['*', '?']) {
        return vec![path];
    }
    let Some(dir) = path.parent() else { return Vec::new() };
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten()
        .filter(|e| glob(&name, &e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .collect();
    files.sort();
    files
}

fn glob(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    fn from(p: &[char], n: &[char]) -> bool {
        match p.split_first() {
            None => n.is_empty(),
            Some(('*', rest)) => (0..=n.len()).any(|i| from(rest, &n[i..])),
            Some(('?', rest)) => !n.is_empty() && from(rest, &n[1..]),
            Some((c, rest)) => n.first() == Some(c) && from(rest, &n[1..]),
        }
    }
    from(&p, &n)
}

/// Whether `host` can be handed to ssh as a destination and nothing else.
fn named(host: &str) -> bool {
    !host.is_empty() && !host.starts_with('-') && !host.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// What ssh knows of a host before anything is done on it.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Look {
    /// Its key is among the known hosts.
    Known,
    /// It is not, and this is the key it showed, to be checked by a person.
    Unknown { key: String },
}

/// A machine that was set up, and what the person should know about it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetUp {
    pub machine: Device,
    pub note: Option<String>,
}

/// Look at a host, connecting to it without accepting anything.
pub async fn look(host: &str) -> Result<Look, String> {
    check(host)?;
    let out = ssh(host, &[("StrictHostKeyChecking", "yes"), VERBOSE]).arg("true").output().await.map_err(missing)?;
    let said = String::from_utf8_lossy(&out.stderr);
    if out.status.success() {
        return Ok(Look::Known);
    }
    if said.contains("REMOTE HOST IDENTIFICATION HAS CHANGED") {
        return Err(format!("{host} shows another key than the one ssh knows it by. That can mean someone is in \
            between: check with whoever runs it before you change your known hosts."));
    }
    if said.contains("Host key verification failed") {
        return shown(&said).map(|key| Look::Unknown { key }).ok_or_else(|| complaint(host, &said));
    }
    Err(complaint(host, &said))
}

/// Set up `host`: trust the key a person checked when it was not known, put the
/// daemon there, start it as a service, and pair with it.
pub async fn set_up(peers: &Peers, host: &str, checked: Option<&str>) -> Result<SetUp, String> {
    check(host)?;
    if let Look::Unknown { key } = look(host).await? {
        match checked {
            Some(checked) if checked == key => trust(host, &key).await?,
            Some(_) => return Err(format!("{host} now shows another key than the one you checked. Look at it again.")),
            None => return Err(format!("{host} is not known yet: its key has to be checked first.")),
        }
    }
    let remote = Remote::new(host);
    let done = install(&remote, &peers.id().to_string()).await;
    remote.close().await;
    let (there, note) = done?;
    let kept = peers.hosts.add(&there.host, &there.name, there.relay)
        .and_then(|machine| peers.hosts.set_up_over(&machine.id, host).map(|()| machine));
    let machine = kept.map_err(|e| format!("paired, but could not keep it ({e})"))?;
    Ok(SetUp { machine, note })
}

/// Take the daemon off a machine that was set up over SSH, and forget it. What it
/// kept there, conversations and working copies, stays where it is.
pub async fn remove(peers: &Peers, id: &str) -> Result<String, String> {
    let host = peers.hosts.ssh_of(id).ok_or("This machine was not set up over SSH here. Unpair it at the machine itself.")?;
    let remote = Remote::new(&host);
    let done = uninstall(&remote, &peers.id().to_string()).await;
    remote.close().await;
    done?;
    peers.hosts.remove(id).map_err(|e| format!("taken off, but could not be forgotten here ({e})"))?;
    Ok(format!("cowork-deckd is off {host}. What it kept is still in its config directory there."))
}

fn check(host: &str) -> Result<(), String> {
    if named(host) { Ok(()) } else { Err(format!("`{host}` is not a host's name")) }
}

/// `-v` as an option, so it is said before the host: makes ssh say which key it was shown.
const VERBOSE: (&str, &str) = ("LogLevel", "DEBUG1");

/// ssh, with nothing asked of a person and the given options, up to the destination.
fn ssh(host: &str, options: &[(&str, &str)]) -> Command {
    ssh_as(OsStr::new("ssh"), host, &[], options)
}

/// The same by the name of its program, which a test has another for, and with
/// `flags` that have no name as options.
pub(super) fn ssh_as(program: &OsStr, host: &str, flags: &[&str], options: &[(&str, &str)]) -> Command {
    let mut command = Command::new(program);
    command.args(flags).args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=15"]);
    for (name, value) in options {
        command.arg("-o").arg(format!("{name}={value}"));
    }
    command.arg("--").arg(host).stdin(Stdio::null()).kill_on_drop(true);
    command
}

pub(super) fn missing(e: std::io::Error) -> String {
    format!("could not run ssh ({e})")
}

/// The host key a verbose ssh says it was shown: the last, which is the host's own
/// where a jump host comes first.
fn shown(said: &str) -> Option<String> {
    said.lines().filter_map(|l| l.split_once("Server host key: ")).map(|(_, key)| key.trim().to_string()).next_back()
}

/// Why ssh did not get in, for a person.
pub(super) fn complaint(host: &str, said: &str) -> String {
    if said.contains("Permission denied") {
        return format!("ssh could not sign in to {host} with a key. Add one (`ssh-copy-id {host}`); if it has a \
            passphrase, it has to be in an ssh-agent the deck can see.");
    }
    let last = said.lines().rev().find(|l| !l.trim().is_empty() && !l.starts_with("debug")).unwrap_or("it said nothing");
    format!("ssh could not reach {host}: {}", last.trim())
}

/// Accept `key` for `host` and nothing else: connect once with a known hosts file of
/// its own, check that the key it got is the one, then add what was written there
/// to the person's own.
async fn trust(host: &str, key: &str) -> Result<(), String> {
    let file = std::env::temp_dir().join(format!("cowork-known-{}", ulid::Ulid::generate()));
    let trusted = trust_through(host, key, &file).await;
    let _ = std::fs::remove_file(&file);
    trusted
}

async fn trust_through(host: &str, key: &str, file: &Path) -> Result<(), String> {
    let out = ssh(host, &[
        ("StrictHostKeyChecking", "accept-new"),
        ("UserKnownHostsFile", &file.to_string_lossy()),
        ("GlobalKnownHostsFile", "/dev/null"),
        VERBOSE,
    ]).arg("true").output().await.map_err(missing)?;
    let said = String::from_utf8_lossy(&out.stderr);
    if shown(&said).as_deref() != Some(key) {
        return Err(format!("{host} showed another key the second time. Nothing was trusted."));
    }
    let lines = std::fs::read_to_string(file).map_err(|_| complaint(host, &said))?;
    let config = ssh_config(host).await?;
    let known = config.iter().find(|(k, _)| k == "userknownhostsfile")
        .and_then(|(_, v)| v.split_whitespace().next().map(str::to_string))
        .unwrap_or_else(|| "~/.ssh/known_hosts".into());
    let known = match known.strip_prefix("~/") {
        Some(rest) => home().ok_or("there is no home directory")?.join(rest),
        None => PathBuf::from(known),
    };
    append(&known, &lines).map_err(|e| format!("could not add {host} to {} ({e})", known.display()))
}

fn append(path: &Path, lines: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let before = std::fs::read(path).unwrap_or_default();
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    if !before.is_empty() && !before.ends_with(b"\n") {
        file.write_all(b"\n")?;
    }
    file.write_all(lines.trim_end().as_bytes())?;
    file.write_all(b"\n")
}

/// What ssh makes of its config for `host`, as `ssh -G` says it.
async fn ssh_config(host: &str) -> Result<Vec<(String, String)>, String> {
    let out = Command::new("ssh").arg("-G").arg("--").arg(host).output().await.map_err(missing)?;
    Ok(String::from_utf8_lossy(&out.stdout).lines()
        .filter_map(|l| l.split_once(' ').map(|(k, v)| (k.to_string(), v.to_string())))
        .collect())
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// Printed before a script's own output, since a shell profile may print first.
const BEGIN: &str = "cowork-deck-begins";

fn without_welcome(printed: &str) -> &str {
    printed.split_once(&format!("{BEGIN}\n")).map_or(printed, |(_, own)| own)
}

/// One host, with the connections of a setup sharing one sign-in.
struct Remote {
    host: String,
    control: PathBuf,
}

impl Remote {
    fn new(host: &str) -> Remote {
        // Short, because a socket's path is.
        let control = std::env::temp_dir().join(format!("cowork-ssh-{}", &ulid::Ulid::generate().to_string()[16..]));
        Remote { host: host.into(), control }
    }

    fn command(&self) -> Command {
        ssh(&self.host, &[
            ("StrictHostKeyChecking", "yes"),
            ("ControlMaster", "auto"),
            ("ControlPath", &self.control.to_string_lossy()),
            ("ControlPersist", "60"),
        ])
    }

    /// Run `script` there with `sh`, whatever the login shell, and what it printed.
    async fn run(&self, script: &str, input: Option<&[u8]>) -> Result<String, String> {
        let mut command = self.command();
        command.arg(format!("sh -c {}", quoted(&format!("echo {BEGIN}\n{script}")))).stdout(Stdio::piped()).stderr(Stdio::piped());
        if input.is_some() {
            command.stdin(Stdio::piped());
        }
        let mut child = command.spawn().map_err(missing)?;
        if let (Some(bytes), Some(mut stdin)) = (input, child.stdin.take()) {
            stdin.write_all(bytes).await.map_err(|e| format!("could not send to {} ({e})", self.host))?;
        }
        let out = child.wait_with_output().await.map_err(missing)?;
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        let printed = String::from_utf8_lossy(&out.stdout);
        let printed = without_welcome(&printed);
        if out.status.success() {
            Ok(printed.to_string())
        } else if out.status.code() == Some(255) {
            Err(complaint(&self.host, &said))
        } else {
            let text = [printed.trim(), said.trim()].join("\n");
            Err(text.trim().to_string())
        }
    }

    async fn close(&self) {
        let mut command = Command::new("ssh");
        command.arg("-o").arg(format!("ControlPath={}", self.control.to_string_lossy()))
            .args(["-O", "exit", "--", &self.host]).stdout(Stdio::null()).stderr(Stdio::null());
        let _ = command.status().await;
    }
}

/// For a POSIX shell, and for fish, which reads `'\''` the same way.
pub(super) fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// What kind of machine it is, the way this one says its own.
#[derive(Debug, PartialEq)]
struct Kind {
    os: &'static str,
    arch: &'static str,
    service: Service,
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Service {
    Systemd,
    Launchd,
    None,
}

const PROBE: &str = r#"uname -s; uname -m
if command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; then echo systemd
elif command -v launchctl >/dev/null 2>&1; then echo launchd
else echo none; fi"#;

fn kind(probe: &str) -> Kind {
    let mut lines = probe.lines().map(str::trim);
    let os = match lines.next() {
        Some("Linux") => "linux",
        Some("Darwin") => "macos",
        _ => "another system",
    };
    let arch = match lines.next() {
        Some("x86_64" | "amd64") => "x86_64",
        Some("aarch64" | "arm64") => "aarch64",
        _ => "another processor",
    };
    let service = match lines.next() {
        Some("systemd") => Service::Systemd,
        Some("launchd") => Service::Launchd,
        _ => Service::None,
    };
    Kind { os, arch, service }
}

fn named_kind(os: &str, arch: &str) -> String {
    let os = match os {
        "linux" => "Linux",
        "macos" => "macOS",
        other => other,
    };
    format!("{os} on {arch}")
}

/// Put the daemon in place, start it and have it let `me` in, and what it said of
/// itself. No code goes between the two: whoever is signed in there may let a machine
/// in, and this works where a network keeps the peer connection out.
async fn install(remote: &Remote, me: &str) -> Result<(LetIn, Option<String>), String> {
    let host = &remote.host;
    let there = kind(&remote.run(PROBE, None).await?);
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    if (there.os, there.arch) != (os, arch) {
        return Err(format!("{host} runs {}, and this machine {}. For now a machine is set up from one of its own \
            kind.", named_kind(there.os, there.arch), named_kind(os, arch)));
    }
    if there.service == Service::None {
        return Err(format!("{host} has neither systemd for its user nor launchd, so the deck cannot keep a \
            service running there."));
    }
    let from = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf))
        .ok_or("could not tell where this daemon runs from")?;
    for name in std::iter::once(PROGRAM).chain(HELPERS) {
        let Ok(bytes) = std::fs::read(from.join(name)) else {
            // As when the app puts it in place: sessions run without a helper.
            if name == PROGRAM {
                return Err(format!("{} is not there to copy", from.join(name).display()));
            }
            continue;
        };
        let script = format!("set -e; d=\"$HOME/{PLACE}\"; mkdir -p \"$d\"; cat > \"$d/.{name}.part\"; \
            chmod 755 \"$d/.{name}.part\"; mv -f \"$d/.{name}.part\" \"$d/{name}\"");
        remote.run(&script, Some(&bytes)).await.map_err(|e| format!("could not copy {name} to {host}: {e}"))?;
    }
    let program = format!("\"$HOME/{PLACE}/{PROGRAM}\"");
    remote.run(&format!("{program} --version"), None).await
        .map_err(|e| format!("cowork-deckd does not run on {host}: {e}"))?;
    let note = match there.service {
        // Without lingering, systemd stops the user's services with their last session,
        // which is the SSH connection this is done over.
        Service::Systemd => remote.run(SYSTEMD_START, None).await
            .map_err(|e| format!("could not start the service on {host}: {e}"))?
            .lines().find_map(|l| l.strip_prefix("no-linger "))
            .map(|user| format!("It stops as soon as nobody is logged in to {host}, and does not start when it \
                boots, until someone with sudo there runs `sudo loginctl enable-linger {}`.", user.trim())),
        _ => {
            remote.run(LAUNCHD_START, None).await.map_err(|e| format!("could not start the service on {host}: {e}"))?;
            Some(format!("On a Mac it runs while you are logged in to {host}: a Mac nobody logs in to has to \
                log in by itself after a restart."))
        }
    };
    let wait = format!("i=0; while [ $i -lt 40 ]; do {program} status >/dev/null 2>&1 && exit 0; sleep 0.5; \
        i=$((i+1)); done; exit 1");
    if remote.run(&wait, None).await.is_err() {
        let log = match there.service {
            Service::Systemd => "journalctl --user -u cowork-deckd -n 15 --no-pager 2>&1 || true",
            _ => "tail -n 15 \"$HOME/Library/Logs/cowork-deckd.log\" 2>&1 || true",
        };
        let said = remote.run(log, None).await.unwrap_or_default();
        return Err(format!("cowork-deckd did not start on {host}.\n{}", said.trim()));
    }
    let printed = remote.run(&format!("{program} --let-in {me} {}", quoted(&super::machine_name())), None).await
        .map_err(|e| format!("{host} did not let this machine in: {e}"))?;
    let there = serde_json::from_str(printed.trim()).map_err(|_| format!("{host} did not say who it is"))?;
    Ok((there, note))
}

const SYSTEMD_START: &str = r#"set -e
mkdir -p "$HOME/.config/systemd/user"
cat > "$HOME/.config/systemd/user/cowork-deckd.service" <<EOF
[Unit]
Description=cowork-deck core

[Service]
ExecStart=%h/.local/lib/cowork-deck/cowork-deckd
Restart=on-failure
RestartSec=5
KillMode=mixed
TimeoutStopSec=30

[Install]
WantedBy=default.target
EOF
systemctl --user daemon-reload
systemctl --user enable cowork-deckd >/dev/null 2>&1
systemctl --user restart cowork-deckd
u=$(id -un)
if [ "$(loginctl show-user "$u" -p Linger --value 2>/dev/null)" != yes ]; then
  loginctl enable-linger "$u" >/dev/null 2>&1 || sudo -n loginctl enable-linger "$u" >/dev/null 2>&1 || echo "no-linger $u"
fi"#;

const LAUNCHD_START: &str = r#"set -e
mkdir -p "$HOME/Library/LaunchAgents" "$HOME/Library/Logs"
cat > "$HOME/Library/LaunchAgents/dev.coworkdeck.deckd.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>dev.coworkdeck.deckd</string>
  <key>ProgramArguments</key>
  <array><string>$HOME/.local/lib/cowork-deck/cowork-deckd</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ExitTimeOut</key><integer>30</integer>
  <key>StandardOutPath</key><string>$HOME/Library/Logs/cowork-deckd.log</string>
  <key>StandardErrorPath</key><string>$HOME/Library/Logs/cowork-deckd.log</string>
</dict></plist>
EOF
uid=$(id -u)
launchctl bootout "gui/$uid/dev.coworkdeck.deckd" 2>/dev/null || launchctl bootout "user/$uid/dev.coworkdeck.deckd" 2>/dev/null || true
sleep 1
launchctl bootstrap "gui/$uid" "$HOME/Library/LaunchAgents/dev.coworkdeck.deckd.plist" 2>/dev/null \
  || launchctl bootstrap "user/$uid" "$HOME/Library/LaunchAgents/dev.coworkdeck.deckd.plist""#;

/// Stop and remove the service and the programs, after the daemon there has let go
/// of this machine.
async fn uninstall(remote: &Remote, me: &str) -> Result<(), String> {
    let files = std::iter::once(PROGRAM).chain(HELPERS).map(|n| format!("\"$d/{n}\"")).collect::<Vec<_>>().join(" ");
    let script = format!(r#"d="$HOME/{PLACE}"
"$d/{PROGRAM}" unpair {me} >/dev/null 2>&1 || true
if [ -f "$HOME/{UNIT}" ]; then
  systemctl --user disable --now cowork-deckd >/dev/null 2>&1 || true
  rm -f "$HOME/{UNIT}"
  systemctl --user daemon-reload >/dev/null 2>&1 || true
fi
if [ -f "$HOME/{AGENT}" ]; then
  launchctl bootout "gui/$(id -u)/{LABEL}" 2>/dev/null || launchctl bootout "user/$(id -u)/{LABEL}" 2>/dev/null || true
  rm -f "$HOME/{AGENT}"
fi
rm -f {files}
rmdir "$d" 2>/dev/null || true"#);
    remote.run(&script, None).await.map(drop).map_err(|e| format!("could not take cowork-deckd off {}: {e}", remote.host))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_come_from_the_config_and_what_it_includes_without_patterns() {
        let home = tempfile::tempdir().unwrap();
        let ssh = home.path().join(".ssh");
        std::fs::create_dir_all(ssh.join("config.d")).unwrap();
        std::fs::write(ssh.join("config"), "# mine\nHost desk server\n  HostName 10.0.0.2\nHost *.corp !x\n\
            Include config.d/*.conf\nHost=pi\nhost desk\nMatch host foo\n").unwrap();
        std::fs::write(ssh.join("config.d/a.conf"), "Host \"build-box\"\n").unwrap();
        std::fs::write(ssh.join("config.d/b.txt"), "Host ignored\n").unwrap();
        assert_eq!(hosts(home.path()), ["desk", "server", "build-box", "pi"]);
    }

    #[test]
    fn an_include_of_itself_ends() {
        let home = tempfile::tempdir().unwrap();
        let ssh = home.path().join(".ssh");
        std::fs::create_dir_all(&ssh).unwrap();
        std::fs::write(ssh.join("config"), "Include config\nHost one\n").unwrap();
        assert_eq!(hosts(home.path()), ["one"]);
    }

    #[test]
    fn a_name_that_ssh_would_take_for_an_option_is_not_a_host() {
        assert!(named("desk"));
        assert!(named("me@desk.example.com"));
        assert!(!named("-oProxyCommand=x"));
        assert!(!named("a b"));
        assert!(!named(""));
    }

    #[test]
    fn the_key_shown_is_the_last_one_the_hosts_own() {
        let said = "debug1: Server host key: ssh-ed25519 SHA256:jump\ndebug1: x\n\
            debug1: Server host key: ssh-ed25519 SHA256:target\nHost key verification failed.\n";
        assert_eq!(shown(said).as_deref(), Some("ssh-ed25519 SHA256:target"));
        assert_eq!(shown("nothing"), None);
    }

    #[test]
    fn a_refused_key_says_what_to_do() {
        assert!(complaint("desk", "Permission denied (publickey).").contains("ssh-copy-id desk"));
        assert_eq!(complaint("desk", "debug1: a\nssh: connect to host desk port 22: Connection refused\n"),
            "ssh could not reach desk: ssh: connect to host desk port 22: Connection refused");
    }

    #[test]
    fn a_machine_is_read_off_uname() {
        assert_eq!(kind("Linux\nx86_64\nsystemd\n"), Kind { os: "linux", arch: "x86_64", service: Service::Systemd });
        assert_eq!(kind("Darwin\narm64\nlaunchd\n"), Kind { os: "macos", arch: "aarch64", service: Service::Launchd });
        assert_eq!(kind("FreeBSD\nriscv64\nnone"), Kind { os: "another system", arch: "another processor", service: Service::None });
    }

    #[test]
    fn what_a_profile_prints_is_not_taken_for_an_answer() {
        assert_eq!(without_welcome("Welcome!\ncowork-deck-begins\nLinux\nx86_64\n"), "Linux\nx86_64\n");
        assert_eq!(without_welcome("Linux\n"), "Linux\n");
    }

    #[test]
    fn a_script_is_quoted_for_the_remote_shell() {
        assert_eq!(quoted("echo 'a' \"$HOME\""), r#"'echo '\''a'\'' "$HOME"'"#);
    }

    #[test]
    fn known_hosts_are_added_on_a_line_of_their_own() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("k");
        std::fs::write(&file, "old key").unwrap();
        append(&file, "new key\n").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "old key\nnew key\n");
    }

    #[test]
    fn the_glob_of_an_include() {
        assert!(glob("*.conf", "a.conf"));
        assert!(glob("h?st", "host"));
        assert!(!glob("*.conf", "a.txt"));
    }
}
