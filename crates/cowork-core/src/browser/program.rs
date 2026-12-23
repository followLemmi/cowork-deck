//! Which Chromium runs, and starting it.
//!
//! The machine's own Chrome or Chromium where there is one, and else one the deck
//! downloads once a person says so: Google's build of Chrome for automation, which is
//! served for Linux and macOS on both processors.

use super::cdp::Cdp;
use serde::Serialize;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::unix::pipe;

/// How long it may take to start. A first start on a small server fills its profile.
const START: Duration = Duration::from_secs(40);

const LIST: &str = "https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json";
/// Where the files of that list are. One that is elsewhere is not taken.
const FROM: &str = "https://storage.googleapis.com/chrome-for-testing-public/";

/// Whether there is one to run, as the window is told.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "is", rename_all = "camelCase")]
pub enum Program {
    Ready,
    /// None is here, and one can be downloaded if a person wants that.
    Missing,
    Downloading { done: u64, total: u64 },
    Failed { why: String },
}

/// Where the downloaded one is, under the browser's own directory.
fn downloaded(dir: &Path) -> PathBuf {
    let program = if cfg!(target_os = "macos") { "Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing" } else { "chrome" };
    dir.join("chrome").join(program)
}

/// The one to run. The downloaded one first: a person asked for it.
pub fn find(dir: &Path) -> Option<PathBuf> {
    let own = downloaded(dir);
    if own.is_file() {
        return Some(own);
    }
    if cfg!(target_os = "macos") {
        let apps = [PathBuf::from("/Applications"), PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Applications")];
        return apps.iter().flat_map(|a| ["Google Chrome.app/Contents/MacOS/Google Chrome", "Chromium.app/Contents/MacOS/Chromium"].map(|p| a.join(p))).find(|p| p.is_file());
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).chain(["/usr/bin", "/usr/local/bin", "/opt/google/chrome"].map(PathBuf::from)).collect();
    ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "chrome"].iter()
        .flat_map(|name| dirs.iter().map(move |d| d.join(name))).find(|p| p.is_file() && !is_snap(p))
}

/// A snap sees no hidden directory of the home, and the profile is in one.
fn is_snap(program: &Path) -> bool {
    if program.starts_with("/snap") || program.canonicalize().is_ok_and(|p| p.starts_with("/snap") || p.ends_with("bin/snap")) {
        return true;
    }
    // Ubuntu's `chromium-browser` is a script that starts one.
    let mut head = Vec::new();
    let read = std::fs::File::open(program).and_then(|f| f.take(4096).read_to_end(&mut head));
    read.is_ok() && head.starts_with(b"#!") && String::from_utf8_lossy(&head).contains("/snap/")
}

pub struct Started {
    pub cdp: Arc<Cdp>,
    pub child: tokio::process::Child,
}

/// A descriptor well past those the child is to have, so that putting it at 3 or 4
/// does not close the other.
fn apart(fd: &impl AsRawFd) -> std::io::Result<OwnedFd> {
    // SAFETY: a descriptor that is open, and the new one is nobody else's yet.
    unsafe {
        match libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 10) {
            -1 => Err(std::io::Error::last_os_error()),
            new => Ok(OwnedFd::from_raw_fd(new)),
        }
    }
}

/// Start `program` with `profile`, at so many pixels to each of a page's. `capture`
/// is the title by which the encoder's page may take a picture of a tab.
///
/// Its sandbox stays on: it opens what is on the internet.
pub async fn start(program: &Path, profile: &Path, density: f64, capture: &str) -> Result<Started, String> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(profile).map_err(|e| format!("Could not make the browser's profile ({e})."))?;
    let plumbing = |e: std::io::Error| format!("Could not start the browser ({e}).");
    let (reads, to) = std::io::pipe().map_err(plumbing)?;
    let (from, writes) = std::io::pipe().map_err(plumbing)?;
    let (reads, writes) = (apart(&reads).map_err(plumbing)?, apart(&writes).map_err(plumbing)?);
    let (r, w) = (reads.as_raw_fd(), writes.as_raw_fd());
    let mut command = tokio::process::Command::new(program);
    command.args(["--headless=new", "--remote-debugging-pipe", "--no-first-run", "--no-default-browser-check", "--disable-sync", "--disable-background-networking",
        "--disable-component-update", "--disable-background-timer-throttling", "--disable-renderer-backgrounding", "--disable-backgrounding-occluded-windows",
        // Asking the keychain would put a window in front of whoever is at the machine,
        // or wait for ever where nobody is. The profile is this user's alone instead.
        "--password-store=basic", "--use-mock-keychain"])
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--force-device-scale-factor={density}"))
        .arg(format!("--auto-select-tab-capture-source-by-title={capture}"))
        .arg("about:blank")
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true).process_group(0);
    // SAFETY: only `dup2`, which may be called between a fork and an exec.
    unsafe {
        command.pre_exec(move || match (libc::dup2(r, 3), libc::dup2(w, 4)) {
            (-1, _) | (_, -1) => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    let mut child = command.spawn().map_err(|e| format!("Could not start {} ({e}).", program.display()))?;
    drop((reads, writes));
    let complaint = Arc::new(Mutex::new(String::new()));
    if let Some(mut stderr) = child.stderr.take() {
        let complaint = complaint.clone();
        tokio::spawn(async move {
            let mut some = [0; 2048];
            while let Ok(n @ 1..) = stderr.read(&mut some).await {
                let mut kept = complaint.lock().unwrap_or_else(PoisonError::into_inner);
                // What stopped it is among the first things it says.
                if kept.len() < 8000 {
                    kept.push_str(&String::from_utf8_lossy(&some[..n]));
                }
            }
        });
    }
    let cdp = Cdp::over(pipe::Sender::from_owned_fd(to.into()).map_err(plumbing)?, pipe::Receiver::from_owned_fd(from.into()).map_err(plumbing)?);
    let up = tokio::select! {
        up = tokio::time::timeout(START, async {
            // One answer can time out on a slow machine where the start does not.
            while let Err(why) = cdp.ask("", "Browser.getVersion", json!({})).await {
                if cdp.is_over() { return Err(why) }
            }
            Ok(())
        }) => up.is_ok_and(|r| r.is_ok()),
        _ = child.wait() => false,
    };
    if !up {
        let _ = child.start_kill();
        tokio::time::sleep(Duration::from_millis(50)).await;
        let said = complaint.lock().unwrap_or_else(PoisonError::into_inner).clone();
        return Err(why_not(&said));
    }
    Ok(Started { cdp, child })
}

/// What a person can do about a browser that did not start, from what it said.
fn why_not(said: &str) -> String {
    if let Some(library) = said.split("error while loading shared libraries: ").nth(1).and_then(|r| r.split(':').next()) {
        return format!("The browser needs {library}, which this machine does not have. Installing the packages Chrome asks for puts that right.");
    }
    if said.contains("No usable sandbox") || said.contains("--no-sandbox") {
        return "This machine does not let the browser keep its pages in a sandbox, and without one it is not started. Installing Chrome or Chromium from the system's packages usually puts that right.".into();
    }
    if said.contains("ProcessSingleton") || said.contains("SingletonLock") {
        return "The profile of this project is open in another browser.".into();
    }
    let last = said.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("it said nothing");
    format!("The browser did not start: {}", last.chars().take(300).collect::<String>())
}

/// What the list calls this machine.
fn platform() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("linux64"),
        ("linux", "aarch64") => Some("linux-arm64"),
        ("macos", "aarch64") => Some("mac-arm64"),
        ("macos", "x86_64") => Some("mac-x64"),
        _ => None,
    }
}

/// The address of this machine's build in the list.
fn build_in(list: &Value, platform: &str) -> Result<String, String> {
    let all = list["channels"]["Stable"]["downloads"]["chrome"].as_array();
    let url = all.into_iter().flatten().find(|d| d["platform"] == platform).and_then(|d| d["url"].as_str());
    match url {
        Some(url) if url.starts_with(FROM) && !url.contains("..") => Ok(url.into()),
        Some(_) => Err("The list of Chrome's builds names another place than it should.".into()),
        None => Err("Chrome is not built for this machine.".into()),
    }
}

/// Download and unpack it, telling `far` how many bytes of how many there are. What is
/// there already is only replaced by one that is whole.
pub fn download(dir: &Path, far: impl Fn(u64, u64)) -> Result<(), String> {
    let platform = platform().ok_or("Chrome is not built for this machine.")?;
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(20))).timeout_recv_body(Some(Duration::from_secs(1800))).build().into();
    let failed = |e: ureq::Error| format!("Chrome could not be downloaded ({e}).");
    let list = agent.get(LIST).call().map_err(failed)?.body_mut().read_to_string().map_err(failed)?;
    let list: Value = serde_json::from_str(&list).map_err(|e| format!("The list of Chrome's builds cannot be read ({e})."))?;
    let url = build_in(&list, platform)?;
    let mut answer = agent.get(&url).call().map_err(failed)?;
    let total = answer.body().content_length().unwrap_or(0);
    let wrote = |e: std::io::Error| format!("Chrome could not be kept ({e}).");
    std::fs::create_dir_all(dir).map_err(wrote)?;
    let (archive, unpacked) = (dir.join("chrome.zip"), dir.join("chrome.new"));
    let done = (|| {
        let mut file = std::fs::File::create(&archive).map_err(wrote)?;
        let (mut from, mut some, mut done, mut told) = (answer.body_mut().as_reader(), vec![0; 1 << 16], 0u64, 0u64);
        loop {
            let n = from.read(&mut some).map_err(|e| format!("The download of Chrome stopped ({e})."))?;
            if n == 0 {
                break;
            }
            file.write_all(&some[..n]).map_err(wrote)?;
            done += n as u64;
            if done - told > 1 << 20 {
                told = done;
                far(done, total);
            }
        }
        if total > 0 && done != total {
            return Err("The download of Chrome stopped before its end.".into());
        }
        unpack(&archive, &unpacked)?;
        let into = dir.join("chrome");
        let _ = std::fs::remove_dir_all(&into);
        std::fs::rename(&unpacked, &into).map_err(wrote)
    })();
    let _ = std::fs::remove_file(&archive);
    let _ = std::fs::remove_dir_all(&unpacked);
    done
}

/// Everything in the archive is in one directory, whose place `into` takes.
fn unpack(archive: &Path, into: &Path) -> Result<(), String> {
    let bad = |e: &dyn std::fmt::Display| format!("What was downloaded is not Chrome ({e}).");
    let _ = std::fs::remove_dir_all(into);
    let mut zip = zip::ZipArchive::new(std::fs::File::open(archive).map_err(|e| bad(&e))?).map_err(|e| bad(&e))?;
    zip.extract_unwrapped_root_dir(into, zip::read::root_dir_common_filter).map_err(|e| bad(&e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_kept_it_from_starting_is_said_as_something_to_do() {
        for (said, has) in [
            ("/x/chrome: error while loading shared libraries: libnss3.so: cannot open shared object file", "libnss3.so"),
            ("[1:1/FATAL] No usable sandbox! If you are running on Ubuntu 23.10+", "sandbox"),
            ("Failed to create /p/SingletonLock: File exists", "another browser"), ("\n  one\n two \n\n", "start: two"), ("", "said nothing"),
        ] {
            assert!(why_not(said).contains(has), "{}", why_not(said));
        }
    }

    #[test]
    fn a_build_is_taken_from_one_place_only() {
        let list = |url: &str| json!({ "channels": { "Stable": { "downloads": { "chrome": [{ "platform": "linux64", "url": url }] } } } });
        let good = format!("{FROM}159.0/linux64/chrome-linux64.zip");
        assert_eq!(build_in(&list(&good), "linux64"), Ok(good.clone()));
        assert!(build_in(&list(&good), "mac-x64").is_err());
        for bad in ["https://elsewhere.example/chrome.zip", "http://storage.googleapis.com/chrome-for-testing-public/x.zip", &format!("{FROM}../other/x.zip")] {
            assert!(build_in(&list(bad), "linux64").is_err(), "{bad}");
        }
    }

    #[test]
    fn an_archive_is_unpacked_without_the_directory_it_is_in() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let mut zip = zip::ZipWriter::new(std::fs::File::create(dir.path().join("a.zip")).unwrap());
        zip.start_file("chrome-linux64/chrome", zip::write::SimpleFileOptions::default().unix_permissions(0o755)).unwrap();
        zip.write_all(b"#!/bin/sh\n").unwrap();
        zip.finish().unwrap();
        unpack(&dir.path().join("a.zip"), &dir.path().join("chrome")).unwrap();
        assert_eq!(std::fs::metadata(dir.path().join("chrome/chrome")).unwrap().permissions().mode() & 0o777, 0o755);
        std::fs::write(dir.path().join("b.zip"), "not one").unwrap();
        assert!(unpack(&dir.path().join("b.zip"), &dir.path().join("x")).unwrap_err().contains("is not Chrome"));
    }

    #[test]
    fn a_snap_is_not_taken() {
        let dir = tempfile::tempdir().unwrap();
        let (snap, own) = (dir.path().join("chromium-browser"), dir.path().join("chromium"));
        std::fs::write(&snap, "#!/bin/sh\nexec /snap/bin/chromium \"$@\"\n").unwrap();
        std::fs::write(&own, "#!/bin/sh\nexec /usr/lib/chromium/chromium \"$@\"\n").unwrap();
        assert!(is_snap(&snap) && !is_snap(&own) && is_snap(Path::new("/snap/bin/chromium")));
    }
}
