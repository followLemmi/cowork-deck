//! Files a person puts into a conversation.
//!
//! They come over the wire and are kept on this machine, because the window may be on
//! another: a path there means nothing to the agent here. The agent is told where they
//! are and reads them as it reads any file, so nothing here depends on what it runs in.
//!
//! A file is in a folder of its own, which its id names, under `unsent` until the
//! message it belongs to is sent, and then under the conversation, with which it goes.
//!
//! What an agent shows in its words, a picture, a video or a page, is kept the same way
//! under `shown`. It often lies in a working copy that is deleted, or is written over by
//! the next one of the same name.

use super::model::Attached;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The largest file taken.
const LIMIT: u64 = 50 << 20;
/// The largest picture sent back to be looked at. A frame on the wire holds 8 MB.
const SHOWN: u64 = 5 << 20;
/// How much of what is shown goes in one answer. Other calls get through in between.
const PIECE: u64 = 1 << 20;
/// How long one is kept that was never sent.
const UNSENT: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// A file's name in bytes, well below what file systems take.
const NAME: usize = 200;

pub struct Files(PathBuf);

impl Files {
    pub fn within(dir: &Path) -> Files {
        Files(dir.join("files"))
    }

    fn unsent(&self) -> PathBuf {
        self.0.join("unsent")
    }

    /// Take the piece of a file that begins at `at`. The first one makes the file and
    /// has no `id`.
    pub fn add(&self, id: Option<&str>, name: &str, at: u64, data: &[u8]) -> Result<Attached, String> {
        let file = match id {
            Some(id) => self.find(id, None)?,
            None => {
                self.sweep(UNSENT);
                let id = ulid::Ulid::generate().to_string();
                let dir = self.unsent().join(&id);
                let path = dir.join(safe(name));
                std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, [])).map_err(|e| format!("could not keep it ({e})"))?;
                attached(id, &path).map_err(|e| e.to_string())?
            }
        };
        if file.size != at {
            return Err("a part of it was lost on the way".into());
        }
        if at + data.len() as u64 > LIMIT {
            let _ = std::fs::remove_dir_all(self.unsent().join(&file.id));
            return Err(format!("it is larger than {} MB", LIMIT >> 20));
        }
        std::fs::OpenOptions::new().append(true).open(&file.path).and_then(|mut f| f.write_all(data))
            .map_err(|e| format!("could not keep it ({e})"))?;
        attached(file.id, Path::new(&file.path)).map_err(|e| e.to_string())
    }

    /// One that was not sent yet, or was in `session`.
    pub fn find(&self, id: &str, session: Option<&str>) -> Result<Attached, String> {
        // It becomes a part of a path.
        let id = ulid::Ulid::from_string(id).map_err(|_| "there is no such file")?.to_string();
        let places = [Some(self.unsent()), session.map(|s| self.0.join(s))];
        places.into_iter().flatten()
            .find_map(|p| attached(id.clone(), &std::fs::read_dir(p.join(&id)).ok()?.next()?.ok()?.path()).ok())
            .ok_or_else(|| "an attached file is not there any more. Attach it again.".into())
    }

    /// Make those that are sent now `session`'s.
    pub fn keep(&self, session: &str, ids: &[String]) -> Result<Vec<Attached>, String> {
        ids.iter().map(|id| {
            let file = self.find(id, Some(session))?;
            let (from, to) = (self.unsent().join(&file.id), self.0.join(session).join(&file.id));
            if from.exists() {
                std::fs::create_dir_all(self.0.join(session)).and_then(|_| std::fs::rename(&from, &to))
                    .map_err(|e| format!("could not keep {} ({e})", file.name))?;
            }
            self.find(id, Some(session))
        }).collect()
    }

    /// Whether `path` is of a file that was sent in `session`.
    pub fn sent(&self, session: &str, path: &str) -> bool {
        let of = |p: PathBuf| p.canonicalize().ok();
        of(self.0.join(session)).zip(of(path.into())).is_some_and(|(dir, file)| file.starts_with(dir))
    }

    /// The name of one that was not sent, and what is in it. It is not kept any longer.
    pub fn take(&self, id: &str) -> Result<(String, Vec<u8>), String> {
        let file = self.find(id, None)?;
        let data = std::fs::read(&file.path).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_dir_all(self.unsent().join(&file.id));
        Ok((file.name, data))
    }

    /// A picture's type and what is in it.
    pub fn picture(&self, id: &str, session: Option<&str>) -> Result<(&'static str, Vec<u8>), String> {
        let file = self.find(id, session)?;
        let kind = kind(&file.name).filter(|_| file.image).ok_or("this is not a picture that can be shown")?;
        std::fs::read(&file.path).map(|data| (kind, data)).map_err(|e| e.to_string())
    }

    /// Keep a copy of a picture an agent made, as one that was sent in `session`.
    pub fn copy(&self, session: &str, from: &Path) -> Result<Attached, String> {
        let name = safe(&from.file_name().unwrap_or_default().to_string_lossy());
        let size = std::fs::metadata(from).map_err(|e| format!("{} could not be opened ({e})", from.display()))?.len();
        if size > SHOWN || kind(&name).is_none() {
            return Err(format!("{} is not a picture that can be shown: a PNG, JPEG, GIF or WebP of 5 MB at most.", from.display()));
        }
        let id = ulid::Ulid::generate().to_string();
        let to = self.0.join(session).join(&id).join(name);
        std::fs::create_dir_all(to.parent().expect("it was just joined")).and_then(|_| std::fs::copy(from, &to))
            .and_then(|_| attached(id, &to)).map_err(|e| format!("could not keep {} ({e})", from.display()))
    }

    /// Keep what the words `item` of `session` show, if it is not kept yet, and say where.
    pub fn show(&self, session: &str, item: u64, path: &str, from: &Path) -> Result<(&'static str, PathBuf), String> {
        let kind = shown(path).ok_or("this cannot be shown here")?;
        let ending = Path::new(path).extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        let dir = self.0.join(session).join("shown");
        let kept = dir.join(format!("{item}-{:016x}.{ending}", super::heavy::fnv(path)));
        if !kept.exists() {
            let about = std::fs::metadata(from).map_err(|_| "It is not there any more.")?;
            if !about.is_file() || about.len() > LIMIT {
                return Err("It is larger than 50 MB.".into());
            }
            // Whole or not at all, for whoever asks at the same time.
            let half = dir.join(ulid::Ulid::generate().to_string());
            std::fs::create_dir_all(&dir).and_then(|_| std::fs::copy(from, &half)).and_then(|_| std::fs::rename(&half, &kept))
                .map_err(|e| format!("It could not be kept ({e})."))?;
        }
        Ok((kind, kept))
    }

    /// Forget all that were sent in `session`.
    pub fn remove(&self, session: &str) -> io::Result<()> {
        match std::fs::remove_dir_all(self.0.join(session)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    fn sweep(&self, older: Duration) {
        for dir in std::fs::read_dir(self.unsent()).into_iter().flatten().flatten() {
            let age = dir.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
            if age.is_some_and(|a| a > older) {
                let _ = std::fs::remove_dir_all(dir.path());
            }
        }
    }
}

fn attached(id: String, path: &Path) -> io::Result<Attached> {
    let size = std::fs::metadata(path)?.len();
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    Ok(Attached { id, image: size <= SHOWN && kind(&name).is_some(), name, path: path.to_string_lossy().into_owned(), size })
}

/// The type of a picture that a window can show.
fn kind(name: &str) -> Option<&'static str> {
    Some(match Path::new(name).extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => return None,
    })
}

/// The type of what an agent may show in its words, if `path` is of such.
pub fn shown(path: &str) -> Option<&'static str> {
    kind(path).or_else(|| Some(match Path::new(path).extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "svg" => "image/svg+xml",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "html" | "htm" => "text/html",
        _ => return None,
    }))
}

/// What a text shows: the paths in its Markdown images that are no web address.
pub fn shown_in(text: &str) -> Vec<String> {
    text.match_indices("![").filter_map(|(at, _)| {
        let (_, rest) = text[at..].split_once("](")?;
        let path = match rest.strip_prefix('<') {
            Some(rest) => rest.split_once('>')?.0,
            None => &rest[..rest.find([')', ' ', '\n'])?],
        };
        (!path.contains("://") && shown(path).is_some()).then(|| path.to_string())
    }).collect()
}

/// A piece of a file from `at` on, and how long the whole is.
pub fn piece(path: &Path, at: u64) -> io::Result<(u64, Vec<u8>)> {
    use std::io::{Read, Seek};
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    file.seek(io::SeekFrom::Start(at))?;
    let mut data = Vec::new();
    file.take(PIECE).read_to_end(&mut data)?;
    Ok((size, data))
}

/// A name as it can stand in one folder and on one line. The ending is kept.
fn safe(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control() && *c != '/').collect();
    let name = name.trim();
    if matches!(name, "" | "." | "..") {
        return "file".into();
    }
    if name.len() <= NAME {
        return name.into();
    }
    let ending = name.rfind('.').map(|at| &name[at..]).filter(|e| e.len() <= 20).unwrap_or_default();
    let mut end = NAME - ending.len();
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ending}", &name[..end])
}

/// What the agent is told: what was written, and where what came with it is.
pub fn told(text: &str, files: &[Attached]) -> String {
    if files.is_empty() {
        return text.into();
    }
    let list: Vec<String> = files.iter().map(|f| format!("- {}", f.path)).collect();
    let list = format!("Attached files, to be read where they are:\n{}", list.join("\n"));
    if text.trim().is_empty() { list } else { format!("{text}\n\n{list}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_words_show_is_kept_as_it_was_then() {
        let text = "Look: ![before](/tmp/a.png) ![x](<my page.html>)\n![web](https://x.dev/a.png) ![no](notes.txt) [link](b.png) ![half](/tmp/c";
        assert_eq!(shown_in(text), ["/tmp/a.png", "my page.html"]);
        let dir = tempfile::tempdir().unwrap();
        let (files, from) = (Files::within(dir.path()), dir.path().join("look.png"));
        std::fs::write(&from, "first").unwrap();
        let (kind, kept) = files.show("S", 4, "look.png", &from).unwrap();
        std::fs::write(&from, "second").unwrap();
        assert_eq!((kind, files.show("S", 4, "look.png", &from).unwrap().1), ("image/png", kept.clone()));
        assert_eq!(piece(&kept, 0).unwrap(), (5, b"first".to_vec()));
        assert_eq!(piece(&kept, 3).unwrap(), (5, b"st".to_vec()));
        std::fs::remove_file(&from).unwrap();
        assert!(files.show("S", 4, "look.png", &from).is_ok() && files.show("S", 5, "look.png", &from).is_err());
        assert!(files.show("S", 4, "/etc/passwd", Path::new("/etc/passwd")).is_err());
        files.remove("S").unwrap();
        assert!(!kept.exists());
    }

    #[test]
    fn a_file_comes_in_pieces_and_goes_with_its_conversation() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::within(dir.path());
        let first = files.add(None, "shot.PNG", 0, b"ab").unwrap();
        assert!(files.add(Some(&first.id), "", 1, b"c").is_err(), "a piece is missing");
        let whole = files.add(Some(&first.id), "", 2, b"cd").unwrap();
        assert_eq!((whole.size, whole.image), (4, true));
        assert_eq!(files.picture(&whole.id, None).unwrap(), ("image/png", b"abcd".to_vec()));

        let ids = [whole.id.clone()];
        let sent = files.keep("s", &ids).unwrap();
        assert_eq!(std::fs::read(&sent[0].path).unwrap(), b"abcd");
        assert!(files.find(&whole.id, None).is_err(), "it is the conversation's now");
        assert_eq!(files.keep("s", &ids).unwrap(), sent, "sent again after it waited");
        let path = &sent[0].path;
        assert!(files.sent("s", path) && !files.sent("t", path) && !files.sent("s", &format!("{path}/../../../x")));
        std::fs::write(dir.path().join("own"), "").unwrap();
        assert!(!files.sent("s", &format!("{}/../../../../own", dir.path().join("files/s/x/y").display())));
        assert!(!files.sent("s", &dir.path().join("own").to_string_lossy()));
        files.remove("s").unwrap();
        files.remove("s").unwrap();
        assert!(files.find(&whole.id, Some("s")).is_err());
    }

    #[test]
    fn an_id_is_no_path() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Files::within(dir.path()).find("../..", Some("s")).is_err());
    }

    #[test]
    fn what_is_too_large_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::within(dir.path());
        let taken = files.add(None, "a.txt", 0, b"x").unwrap();
        assert_eq!(files.take(&taken.id).unwrap(), ("a.txt".to_string(), b"x".to_vec()));
        assert!(files.take(&taken.id).is_err());
        let first = files.add(None, "a", 0, b"").unwrap();
        std::fs::File::options().write(true).open(&first.path).unwrap().set_len(LIMIT).unwrap();
        assert!(files.add(Some(&first.id), "", LIMIT, b"x").unwrap_err().contains("50 MB"));
        assert!(files.find(&first.id, None).is_err());
    }

    #[test]
    fn what_was_never_sent_goes_in_time() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::within(dir.path());
        let left = files.add(None, "a", 0, b"x").unwrap();
        files.sweep(UNSENT);
        assert!(files.find(&left.id, None).is_ok());
        std::thread::sleep(Duration::from_millis(20));
        files.sweep(Duration::from_millis(1));
        assert!(files.find(&left.id, None).is_err());
    }

    #[test]
    fn a_name_stays_in_its_folder_and_on_its_line() {
        assert_eq!(safe("../../etc/passwd"), "....etcpasswd");
        assert_eq!(safe(".."), "file");
        assert_eq!(safe("a\nb.png"), "ab.png");
        // Counted in bytes and cut between characters, which ASCII cannot show.
        let long = safe(&format!("{}.png", "я".repeat(300)));
        assert!(long.len() <= NAME && long.ends_with("я.png"), "{long}");
    }
}
