//! A release of the deck: the newest one, taken only with the project's signature, and
//! put in the place of the programs that run (ADR-0040).

use base64::{prelude::BASE64_STANDARD, Engine};
use minisign_verify::{PublicKey, Signature};
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::daemon::local::{HELPERS, PROGRAM};

/// More than any release is, so that what is not one does not fill the memory.
const MOST: u64 = 400 * 1024 * 1024;

/// Where releases are announced, and what they are signed with. Both are the updater's of
/// the window, in `tauri.conf.json`.
pub struct Source {
    pub at: String,
    pub key: String,
}

impl Default for Source {
    fn default() -> Self {
        let updater = &crate::about()["plugins"]["updater"];
        let text = |v: &Value| v.as_str().expect("tauri.conf.json says how it is updated").to_string();
        Source { at: text(&updater["endpoints"][0]), key: text(&updater["pubkey"]) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    url: String,
    signature: String,
}

/// `1.2.3`, as numbers. What has more to it is no release that anyone is offered.
fn numbers(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.trim().split('.').map(|p| p.parse().ok());
    let all = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(all)
}

/// Whether `one` is newer than `other`. Not if either cannot be told.
pub fn newer(one: &str, other: &str) -> bool {
    matches!((numbers(one), numbers(other)), (Some(a), Some(b)) if a > b)
}

/// The bundle that is opened for its programs on this kind of machine.
fn bundle() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("linux-x86_64-deb"),
        ("macos", "aarch64") => Some("darwin-aarch64"),
        ("macos", "x86_64") => Some("darwin-x86_64"),
        _ => None,
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(20))).timeout_recv_body(Some(Duration::from_secs(1800))).build().into()
}

impl Source {
    /// The newest release, as it is announced.
    pub fn newest(&self) -> Result<Release, String> {
        let bundle = bundle().ok_or("There are no releases for this kind of machine.")?;
        let failed = |e: ureq::Error| format!("The newest release could not be looked up ({e}).");
        let said = agent().get(&self.at).call().map_err(failed)?.body_mut().read_to_string().map_err(failed)?;
        let said: Value = serde_json::from_str(&said).map_err(|e| format!("What is said of the newest release cannot be read ({e})."))?;
        let of = &said["platforms"][bundle];
        match (said["version"].as_str(), of["url"].as_str(), of["signature"].as_str()) {
            (Some(version), Some(url), Some(signature)) => Ok(Release { version: version.trim_start_matches('v').into(), url: url.into(), signature: signature.into() }),
            _ => Err("The newest release has nothing for this kind of machine.".into()),
        }
    }

    /// Download `release` and put its programs into `into`, which is made.
    pub fn fetch(&self, release: &Release, into: &Path) -> Result<(), String> {
        let failed = |e: ureq::Error| format!("Version {} could not be downloaded ({e}).", release.version);
        let bytes = agent().get(&release.url).header("Accept", "application/octet-stream").call().map_err(failed)?
            .body_mut().with_config().limit(MOST).read_to_vec().map_err(failed)?;
        self.check(release, &bytes)?;
        let kept = unpack(&bytes, into).map_err(|e| format!("Version {} could not be unpacked ({e}).", release.version));
        kept.and_then(|()| runs(&into.join(PROGRAM), &release.version))
    }

    /// Whether it is signed, and as the version it was announced as: an old release with a
    /// new number on it is signed as well.
    fn check(&self, release: &Release, bytes: &[u8]) -> Result<(), String> {
        let bad = |what: &str| format!("Version {} is not taken: {what}.", release.version);
        let text = |s: &str| BASE64_STANDARD.decode(s.trim()).ok().and_then(|b| String::from_utf8(b).ok());
        let key = text(&self.key).and_then(|k| PublicKey::decode(&k).ok()).ok_or_else(|| bad("the key to check it with cannot be read"))?;
        let signature = text(&release.signature).and_then(|s| Signature::decode(&s).ok()).ok_or_else(|| bad("its signature cannot be read"))?;
        key.verify(bytes, &signature, false).map_err(|_| bad("it is not signed by the project"))?;
        let signed = signature.trusted_comment().split('\t').find_map(|part| part.strip_prefix("version:"));
        if signed != Some(release.version.as_str()) {
            return Err(bad("it is signed as another version"));
        }
        Ok(())
    }
}

/// Whether it starts here at all, asked before anything is given up for it: on an old
/// system it may miss a library.
fn runs(program: &Path, version: &str) -> Result<(), String> {
    let mut asked = Command::new(program);
    asked.arg("--version");
    match crate::which::output_with_deadline(asked, Duration::from_secs(20)) {
        Some(o) if o.status.success() && String::from_utf8_lossy(&o.stdout).trim().ends_with(version) => Ok(()),
        Some(o) => Err(format!("Version {version} does not run on this machine: {}", String::from_utf8_lossy(&o.stderr).trim())),
        None => Err(format!("Version {version} does not run on this machine.")),
    }
}

/// The programs of a bundle, which is a `.deb` or the `.tar.gz` of an app for macOS.
fn unpack(bytes: &[u8], into: &Path) -> std::io::Result<()> {
    let bad = |what: &str| std::io::Error::other(what.to_string());
    let archive = if bytes.starts_with(b"!<arch>\n") { part(bytes, "data.tar.gz").ok_or_else(|| bad("it has no data.tar.gz"))? } else { bytes };
    std::fs::create_dir_all(into)?;
    let mut found = 0;
    for entry in tar::Archive::new(flate2::read::GzDecoder::new(archive)).entries()? {
        let mut entry = entry?;
        // Only what is asked for, by its name alone: nothing in it says where it goes.
        let name = entry.path()?.file_name().and_then(|n| n.to_str()).map(String::from);
        let Some(name) = name.filter(|n| *n == PROGRAM || HELPERS.contains(&n.as_str())) else { continue };
        if !entry.header().entry_type().is_file() {
            continue;
        }
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::File::options().create(true).truncate(true).write(true).mode(0o755).open(into.join(&name))?;
        std::io::copy(&mut entry.by_ref(), &mut file)?;
        file.sync_all()?;
        found += 1;
    }
    if found != 1 + HELPERS.len() { Err(bad("a program is missing in it")) } else { Ok(()) }
}

/// A member of an `ar` archive, which a `.deb` is: 60 bytes that name each, and then it.
fn part<'a>(all: &'a [u8], name: &str) -> Option<&'a [u8]> {
    let mut rest = all.get(8..)?;
    loop {
        let head = rest.get(..60)?;
        let field = |r: std::ops::Range<usize>| std::str::from_utf8(&head[r]).ok().map(str::trim);
        let size: usize = field(48..58)?.parse().ok()?;
        let body = rest.get(60..60usize.checked_add(size)?)?;
        if field(0..16)?.trim_end_matches('/') == name {
            return Some(body);
        }
        rest = rest.get(60 + size + size % 2..)?;
    }
}

/// Where the programs of this daemon are, and where those of the next go.
pub struct Home {
    now: PathBuf,
    /// The app keeps each release in a directory of its own (`daemon::local`).
    of_app: bool,
}

impl Home {
    pub fn of(dir: &Path) -> Option<Home> {
        let now = std::env::current_exe().ok()?.parent()?.to_path_buf();
        let of_app = now.parent().is_some_and(|p| dir.join("bin").canonicalize().is_ok_and(|bin| bin == p));
        Some(Home { now, of_app })
    }

    fn beside(&self) -> &Path {
        if self.of_app { self.now.parent().unwrap_or(&self.now) } else { &self.now }
    }

    /// A place to unpack into, from where it can be put in place in one step. An error if
    /// this user may not change anything there.
    pub fn room(&self) -> Result<PathBuf, String> {
        let room = self.beside().join(".next");
        let _ = std::fs::remove_dir_all(&room);
        std::fs::create_dir(&room).map_err(|e| format!("It is installed in {}, which cannot be changed from here ({e}).", self.now.display()))?;
        Ok(room)
    }

    /// Put what is in `room` in place. Gives the program to go on as.
    pub fn take(&self, room: &Path, version: &str) -> Result<PathBuf, String> {
        let failed = |e: std::io::Error| format!("Version {version} could not be put in place ({e}).");
        if self.of_app {
            let new = self.beside().join(version);
            let _ = std::fs::remove_dir_all(&new);
            std::fs::rename(room, &new).map_err(failed)?;
            return Ok(new.join(PROGRAM));
        }
        // The daemon last: with its helpers new and itself old it still works, as they
        // are asked for one thing each.
        for name in HELPERS.iter().chain([&PROGRAM]) {
            std::fs::rename(room.join(name), self.now.join(name)).map_err(failed)?;
        }
        let _ = std::fs::remove_dir_all(room);
        Ok(self.now.join(PROGRAM))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blake2::{Blake2b512, Digest};
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn pair() -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap()
    }

    fn source() -> Source {
        let raw = [b"Ed".as_slice(), &[1; 8], pair().public_key().as_ref()].concat();
        let text = format!("untrusted comment: a key\n{}", BASE64_STANDARD.encode(raw));
        Source { at: String::new(), key: BASE64_STANDARD.encode(text) }
    }

    /// As `tauri signer` does it.
    fn signed(bytes: &[u8], announced: &str, as_version: &str) -> Release {
        let by_hash = pair().sign(&Blake2b512::digest(bytes));
        let comment = format!("timestamp:1\tfile:cowork-deck.deb\tversion:{as_version}");
        let over = pair().sign(&[by_hash.as_ref(), comment.as_bytes()].concat());
        let raw = [b"ED".as_slice(), &[1; 8], by_hash.as_ref()].concat();
        let text = format!("untrusted comment: x\n{}\ntrusted comment: {comment}\n{}\n", BASE64_STANDARD.encode(raw), BASE64_STANDARD.encode(over));
        Release { version: announced.into(), url: String::new(), signature: BASE64_STANDARD.encode(text) }
    }

    #[test]
    fn only_a_higher_number_is_newer() {
        assert!(newer("0.10.0", "0.9.9") && newer("1.0.0", "0.99.0"));
        assert!(!newer("0.7.2", "0.7.2") && !newer("0.7.1", "0.7.2"));
        assert!(!newer("0.8.0-rc.1", "0.7.2") && !newer("", "0.7.2") && !newer("0.8", "0.7.2"));
    }

    #[test]
    fn a_release_is_taken_only_with_the_signature_and_as_its_own_version() {
        let (s, bytes) = (source(), b"a bundle".as_slice());
        s.check(&signed(bytes, "0.8.0", "0.8.0"), bytes).unwrap();
        assert!(s.check(&signed(bytes, "0.8.0", "0.8.0"), b"another").unwrap_err().contains("not signed by the project"));
        assert!(s.check(&signed(bytes, "0.8.0", "0.6.0"), bytes).unwrap_err().contains("another version"));
        assert!(Source::default().check(&signed(bytes, "0.8.0", "0.8.0"), bytes).is_err());
        assert!(s.check(&Release { signature: "nonsense".into(), ..signed(bytes, "0.8.0", "0.8.0") }, bytes).is_err());
    }

    fn tarred(names: &[&str]) -> Vec<u8> {
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
        for name in names {
            let mut head = tar::Header::new_gnu();
            head.set_size(name.len() as u64);
            head.set_mode(0o644);
            tar.append_data(&mut head, name, name.as_bytes()).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    fn deb(data: &[u8]) -> Vec<u8> {
        let mut all = b"!<arch>\n".to_vec();
        for (name, body) in [("debian-binary", b"2.0".as_slice()), ("data.tar.gz", data)] {
            all.extend(format!("{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", 0, 0, 0, "100644", body.len()).bytes());
            all.extend(body);
            all.extend(vec![b'\n'; body.len() % 2]);
        }
        all
    }

    #[test]
    fn the_programs_come_out_of_either_bundle_and_nothing_else() {
        let there = tempfile::tempdir().unwrap();
        let linux = tarred(&["usr/bin/cowork-deck", "usr/bin/cowork-deckd", "usr/bin/cowork_report", "usr/bin/cowork_memory", "usr/share/x"]);
        let mac = tarred(&["cowork-deck.app/Contents/MacOS/cowork-deckd", "cowork-deck.app/Contents/MacOS/cowork_report", "cowork-deck.app/Contents/MacOS/cowork_memory"]);
        for (i, bundle) in [deb(&linux), mac].iter().enumerate() {
            let into = there.path().join(i.to_string());
            unpack(bundle, &into).unwrap();
            let mut names: Vec<_> = std::fs::read_dir(&into).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            assert_eq!(names, ["cowork-deckd", "cowork_memory", "cowork_report"]);
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(into.join("cowork-deckd")).unwrap().permissions().mode() & 0o777, 0o755);
        }
        assert!(unpack(&deb(&tarred(&["usr/bin/cowork-deckd"])), &there.path().join("less")).is_err());
        assert!(unpack(b"!<arch>\ncut", &there.path().join("cut")).is_err());
    }

    #[test]
    fn it_goes_where_the_one_before_it_was() {
        let there = tempfile::tempdir().unwrap();
        let fill = |room: &Path| for name in HELPERS.iter().chain([&PROGRAM]) { std::fs::write(room.join(name), "new").unwrap() };
        // One that a service manager starts, by a path that stays.
        let service = Home { now: there.path().join("lib"), of_app: false };
        std::fs::create_dir(&service.now).unwrap();
        std::fs::write(service.now.join(PROGRAM), "old").unwrap();
        let room = service.room().unwrap();
        fill(&room);
        assert_eq!(service.take(&room, "0.8.0").unwrap(), service.now.join(PROGRAM));
        assert_eq!(std::fs::read_to_string(service.now.join(PROGRAM)).unwrap(), "new");
        assert!(!room.exists());
        // One of the app's, which has a directory for each release.
        let app = Home { now: there.path().join("bin/0.7.2"), of_app: true };
        std::fs::create_dir_all(&app.now).unwrap();
        let room = app.room().unwrap();
        fill(&room);
        assert_eq!(app.take(&room, "0.8.0").unwrap(), there.path().join("bin/0.8.0").join(PROGRAM));
        assert!(app.now.exists(), "what still runs is left alone");
    }
}
