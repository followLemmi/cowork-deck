//! Reading and writing one file in a task's copy, for a person who edits it by hand
//! while an agent may be at work in the same place.
//!
//! A path comes from a window, so it is held to the copy: git's own files are not in
//! it, and neither is what a link points to outside. This is about what a window can
//! name, not about what the agent can do. What cannot be shown as text and written
//! back as it was is refused, with the reason.

use super::copy::{command, git};
use super::Copy;
use serde::Serialize;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

/// The longest file that is opened.
const LONGEST: u64 = 1024 * 1024;
/// How many names are listed.
const LISTED: usize = 20_000;

/// What became of a person's text.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Written {
    /// Not if the file was changed meanwhile in the same lines. Nothing is written then.
    pub saved: bool,
    /// Somebody's changes in other lines are in it too.
    pub merged: bool,
    /// What is in the file now.
    pub text: String,
}

/// Where `path` really is, and nothing that is not a file of the copy.
fn place(copy: &Copy, path: &str) -> Result<PathBuf, String> {
    let root = Path::new(&copy.path);
    if !root.join(".git").exists() {
        return Err("The task's copy is gone, so there is no file to open.".into());
    }
    let outside = || format!("{path} is not in the task's copy.");
    let plain = Path::new(path).components().all(|c| matches!(c, Component::Normal(_)));
    if path.is_empty() || !plain {
        return Err(outside());
    }
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let real = root.join(path).canonicalize().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("{path} is not there."),
        _ => format!("{path} could not be opened: {e}."),
    })?;
    let inside = real.strip_prefix(&root).map_err(|_| outside())?;
    // In any case, since some disks do not tell them apart.
    if inside.components().any(|c| c.as_os_str().eq_ignore_ascii_case(".git")) {
        return Err(format!("{path} belongs to git and is not for editing."));
    }
    let about = std::fs::metadata(&real).map_err(|e| format!("{path} could not be opened: {e}."))?;
    if !about.is_file() {
        return Err(format!("{path} is not a file."));
    }
    if about.len() > LONGEST {
        return Err(format!("{path} is longer than 1 MB, which is too much to open here."));
    }
    Ok(real)
}

/// The text with plain line breaks, and whether the file has the other kind. An editor
/// knows one kind only, so a file with both could not be written back as it was.
fn text_in(at: &Path, path: &str) -> Result<(String, bool), String> {
    let bytes = std::fs::read(at).map_err(|e| format!("{path} could not be read: {e}."))?;
    // As git tells them apart.
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return Err(format!("{path} is not text."));
    }
    let text = String::from_utf8(bytes).map_err(|_| format!("{path} is not in UTF-8, and saving it would change what it says."))?;
    if !text.contains('\r') {
        return Ok((text, false));
    }
    let plain = text.replace("\r\n", "\n");
    if plain.contains('\r') || plain.replace('\n', "\r\n") != text {
        return Err(format!("{path} has more than one kind of line break, and saving it would change them."));
    }
    Ok((plain, true))
}

pub fn read(copy: &Copy, path: &str) -> Result<String, String> {
    text_in(&place(copy, path)?, path).map(|(text, _)| text)
}

/// Write `text`, which a person made of `from`. If the file is not `from` any more, both
/// changes are kept where git can put them together; otherwise nothing is written.
pub fn write(copy: &Copy, path: &str, text: &str, from: &str) -> Result<Written, String> {
    let at = place(copy, path)?;
    // Again if it changes while two changes are put together, but not for ever.
    for _ in 0..3 {
        let (now, crlf) = text_in(&at, path)?;
        let merged = now != from && now != text;
        let to = if merged {
            match put_together(copy, text, from, &now)? {
                Some(both) => both,
                None => return Ok(Written { saved: false, merged: false, text: now }),
            }
        } else {
            text.to_string()
        };
        let body = if crlf { to.replace('\n', "\r\n") } else { to.clone() };
        if replace(&at, body.as_bytes(), || text_in(&at, path).is_ok_and(|(then, _)| then == now))
            .map_err(|e| format!("{path} could not be saved: {e}."))?
        {
            return Ok(Written { saved: true, merged, text: to });
        }
    }
    Err(format!("{path} keeps changing, so it is not saved. Try again when the agent is done with it."))
}

/// Both changes to `from`, or `None` if they are about the same lines.
fn put_together(copy: &Copy, mine: &str, from: &str, theirs: &str) -> Result<Option<String>, String> {
    let failed = |e: std::io::Error| format!("The two changes could not be compared: {e}.");
    let dir = std::env::temp_dir().join(format!("cowork-merge-{}", ulid::Ulid::generate()));
    std::fs::create_dir(&dir).map_err(failed)?;
    let done = (|| {
        for (name, text) in [("mine", mine), ("from", from), ("theirs", theirs)] {
            std::fs::write(dir.join(name), text)?;
        }
        let names = ["mine", "from", "theirs"].map(|n| dir.join(n).to_string_lossy().into_owned());
        command(Path::new(&copy.path), &["merge-file", "-p", "-q", &names[0], &names[1], &names[2]]).output()
    })();
    let _ = std::fs::remove_dir_all(&dir);
    let out = done.map_err(failed)?;
    // Otherwise it is how many places they disagree in, or that it failed.
    if !out.status.success() {
        return Ok(None);
    }
    Ok(String::from_utf8(out.stdout).ok())
}

/// Put `body` in the place of what is at `at` in one step, with the same permissions,
/// so that nobody ever reads half of it. Not if `still` says no at the last moment.
fn replace(at: &Path, body: &[u8], still: impl FnOnce() -> bool) -> std::io::Result<bool> {
    let beside = at.with_file_name(format!(".cowork-{}", ulid::Ulid::generate()));
    let done = (|| {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&beside)?;
        file.write_all(body)?;
        file.set_permissions(std::fs::metadata(at)?.permissions())?;
        file.sync_all()?;
        drop(file);
        if !still() {
            return Ok(false);
        }
        std::fs::rename(&beside, at).map(|()| true)
    })();
    if !matches!(done, Ok(true)) {
        let _ = std::fs::remove_file(&beside);
    }
    done
}

/// The files of the copy that git does not ignore.
pub fn list(copy: &Copy) -> Result<Vec<String>, String> {
    let at = Path::new(&copy.path);
    if !at.join(".git").exists() {
        return Err("The task's copy is gone.".into());
    }
    let mut names: Vec<String> = git(at, &["ls-files", "--cached", "--others", "--exclude-standard", "--deduplicate", "-z"])?
        .split('\0').filter(|n| !n.is_empty() && !n.ends_with('/')).map(String::from).collect();
    names.sort();
    names.truncate(LISTED);
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::super::copy::{make, plan, tests::project};
    use super::*;

    fn task() -> (tempfile::TempDir, Copy, PathBuf) {
        let (dir, shop) = project();
        let mut copy = plan(&shop, None, "Fix the cart", "01ABCDEF", &[]).unwrap();
        make(&mut copy, &[]).unwrap();
        let at = PathBuf::from(&copy.path);
        std::fs::write(at.join("b.txt"), "1\n2\n3\n4\n5\n6\n7\n").unwrap();
        (dir, copy, at)
    }

    #[test]
    fn a_file_is_read_and_written_as_it_was() {
        let (_dir, copy, at) = task();
        let from = read(&copy, "b.txt").unwrap();
        let saved = write(&copy, "b.txt", "я\n", &from).unwrap();
        assert_eq!(saved, Written { saved: true, merged: false, text: "я\n".into() });
        assert_eq!(read(&copy, "b.txt").unwrap(), "я\n");
        std::fs::write(at.join("crlf.txt"), "a\r\nb\r\n").unwrap();
        assert_eq!(read(&copy, "crlf.txt").unwrap(), "a\nb\n");
        write(&copy, "crlf.txt", "a\nc\n", "a\nb\n").unwrap();
        assert_eq!(std::fs::read_to_string(at.join("crlf.txt")).unwrap(), "a\r\nc\r\n");
        assert_eq!(list(&copy).unwrap(), ["api/a.txt", "b.txt", "crlf.txt"]);
        assert!(std::fs::read_dir(&at).unwrap().all(|f| !f.unwrap().file_name().to_string_lossy().starts_with(".cowork")));
    }

    /// What #567 asks: a change of the agent's is never silently overwritten.
    #[test]
    fn what_the_agent_wrote_meanwhile_is_kept() {
        let (_dir, copy, at) = task();
        let from = read(&copy, "b.txt").unwrap();
        std::fs::write(at.join("b.txt"), from.replace('7', "seven")).unwrap();
        let w = write(&copy, "b.txt", &from.replace('1', "one"), &from).unwrap();
        assert_eq!(w, Written { saved: true, merged: true, text: "one\n2\n3\n4\n5\n6\nseven\n".into() });
        assert_eq!(read(&copy, "b.txt").unwrap(), w.text);

        let theirs = w.text.replace("one", "uno");
        std::fs::write(at.join("b.txt"), &theirs).unwrap();
        let refused = write(&copy, "b.txt", &w.text.replace("one", "eins"), &w.text).unwrap();
        assert_eq!(refused, Written { saved: false, merged: false, text: theirs.clone() });
        assert_eq!(read(&copy, "b.txt").unwrap(), theirs);
        // Having seen it, a person may still say so.
        assert!(write(&copy, "b.txt", "mine\n", &theirs).unwrap().saved);
    }

    #[test]
    fn one_that_changes_at_the_last_moment_is_left() {
        let (_dir, _copy, at) = task();
        assert!(!replace(&at.join("b.txt"), b"mine", || false).unwrap());
        assert!(std::fs::read_to_string(at.join("b.txt")).unwrap().starts_with("1\n"));
        assert_eq!(std::fs::read_dir(&at).unwrap().filter(|f| f.as_ref().unwrap().file_name().to_string_lossy().starts_with(".cowork")).count(), 0);
    }

    #[test]
    fn nothing_outside_the_copy_can_be_named() {
        let (dir, copy, at) = task();
        std::fs::write(dir.path().join("secret"), "s").unwrap();
        let outside = dir.path().join("secret").to_string_lossy().into_owned();
        for path in ["../../secret", &outside, "", ".", "api/../../../secret", ".git", ".git/config", "api", "none.txt"] {
            assert!(read(&copy, path).is_err(), "{path}");
            assert!(write(&copy, path, "x", "s").is_err(), "{path}");
        }
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "s");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, at.join("out")).unwrap();
            std::os::unix::fs::symlink(dir.path(), at.join("up")).unwrap();
            std::os::unix::fs::symlink("b.txt", at.join("in")).unwrap();
            assert!(read(&copy, "out").unwrap_err().contains("not in the task's copy"));
            assert!(read(&copy, "up/secret").is_err());
            // One that stays inside is followed, and stays a link.
            let from = read(&copy, "in").unwrap();
            assert!(write(&copy, "in", "new\n", &from).unwrap().saved);
            assert!(at.join("in").symlink_metadata().unwrap().is_symlink());
            assert_eq!(read(&copy, "b.txt").unwrap(), "new\n");
        }
    }

    #[test]
    fn what_could_not_be_written_back_as_it_was_is_refused() {
        let (_dir, copy, at) = task();
        for (name, body, why) in [
            ("bin", &b"a\0b"[..], "not text"), ("latin", &b"caf\xe9"[..], "UTF-8"), ("mixed", &b"a\r\nb\n"[..], "line break"),
            ("mac", &b"a\rb"[..], "line break"),
        ] {
            std::fs::write(at.join(name), body).unwrap();
            let said = read(&copy, name).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
        std::fs::write(at.join("full"), vec![b'a'; LONGEST as usize]).unwrap();
        assert!(read(&copy, "full").is_ok());
        std::fs::write(at.join("over"), vec![b'a'; LONGEST as usize + 1]).unwrap();
        assert!(read(&copy, "over").unwrap_err().contains("1 MB"));
    }

    #[cfg(unix)]
    #[test]
    fn a_script_stays_one() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, copy, at) = task();
        std::fs::set_permissions(at.join("b.txt"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let from = read(&copy, "b.txt").unwrap();
        write(&copy, "b.txt", "x\n", &from).unwrap();
        assert_eq!(std::fs::metadata(at.join("b.txt")).unwrap().permissions().mode() & 0o777, 0o755);
    }
}
