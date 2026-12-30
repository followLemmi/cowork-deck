//! The code editors on this machine, and opening a file of this machine in one. For the
//! page, whose own editing is for small changes only.
//!
//! The system is not asked to open the file: it would open a page in the browser, and
//! some would run a script. What it is asked is which editor it has for plain text.

use cowork_core::which;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// How an editor is told of the folder, the file and the line.
#[derive(Debug, Clone, Copy)]
enum How {
    /// `code folder -g file:line`
    Code,
    /// `zed folder file:line`
    Plain,
    /// `idea --line line file`
    JetBrains,
}

/// By name, what to call it, what it may be called on the disk, and where a Mac has it.
const EDITORS: &[(&str, &str, &[&str], &str, How)] = &[
    ("cursor", "Cursor", &["cursor"], "Cursor.app/Contents/Resources/app/bin/cursor", How::Code),
    ("code", "VS Code", &["code"], "Visual Studio Code.app/Contents/Resources/app/bin/code", How::Code),
    ("windsurf", "Windsurf", &["windsurf"], "Windsurf.app/Contents/Resources/app/bin/windsurf", How::Code),
    ("codium", "VSCodium", &["codium"], "VSCodium.app/Contents/Resources/app/bin/codium", How::Code),
    ("zed", "Zed", &["zed", "zeditor"], "Zed.app/Contents/MacOS/cli", How::Plain),
    ("subl", "Sublime Text", &["subl"], "Sublime Text.app/Contents/SharedSupport/bin/subl", How::Plain),
    ("idea", "IntelliJ IDEA", &["idea", "intellij-idea-ultimate", "intellij-idea-community"], "IntelliJ IDEA.app/Contents/MacOS/idea", How::JetBrains),
    ("webstorm", "WebStorm", &["webstorm"], "WebStorm.app/Contents/MacOS/webstorm", How::JetBrains),
    ("rustrover", "RustRover", &["rustrover"], "RustRover.app/Contents/MacOS/rustrover", How::JetBrains),
    ("pycharm", "PyCharm", &["pycharm", "pycharm-professional", "pycharm-community"], "PyCharm.app/Contents/MacOS/pycharm", How::JetBrains),
    ("goland", "GoLand", &["goland"], "GoLand.app/Contents/MacOS/goland", How::JetBrains),
    ("clion", "CLion", &["clion"], "CLion.app/Contents/MacOS/clion", How::JetBrains),
    ("phpstorm", "PhpStorm", &["phpstorm"], "PhpStorm.app/Contents/MacOS/phpstorm", How::JetBrains),
];

/// What the system opens plain text with. It is told no line.
const SYSTEM: &str = "system";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Editor {
    id: &'static str,
    name: &'static str,
}

/// Where programs are, for a person's shell as well as for whoever started the app.
fn folders() -> Vec<PathBuf> {
    let paths = [std::env::var("PATH").ok(), which::login_path()];
    let more = which::under_home(&[".local/bin", ".local/share/JetBrains/Toolbox/scripts", "Library/Application Support/JetBrains/Toolbox/scripts"]);
    let mut all: Vec<PathBuf> = paths.iter().flatten().flat_map(std::env::split_paths)
        .chain(more.into_iter().chain(["/usr/local/bin", "/opt/homebrew/bin", "/snap/bin"].map(String::from)).map(PathBuf::from)).collect();
    let mut seen = std::collections::HashSet::new();
    all.retain(|p| p.is_absolute() && seen.insert(p.clone()));
    all
}

fn runs(at: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(at).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn found(names: &[&str], bundle: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    let apps = cfg!(target_os = "macos").then(|| [vec!["/Applications".to_string()], which::under_home(&["Applications"])].concat()).unwrap_or_default();
    folders.iter().flat_map(|f| names.iter().map(move |n| f.join(n)))
        .chain(apps.iter().map(|a| Path::new(a).join(bundle)))
        .find(|at| runs(at))
}

fn in_folders(folders: &[PathBuf]) -> Vec<Editor> {
    EDITORS.iter().filter(|(_, _, names, bundle, _)| found(names, bundle, folders).is_some())
        .map(|(id, name, ..)| Editor { id, name }).collect()
}

/// Those there are, and what the system has for text if there is none.
pub fn all() -> Vec<Editor> {
    let mut all = in_folders(&folders());
    if all.is_empty() && system(Path::new("/")).is_some() {
        all.push(Editor { id: SYSTEM, name: "the text editor" });
    }
    all
}

#[cfg(target_os = "macos")]
fn system(path: &Path) -> Option<Command> {
    let mut cmd = Command::new("open");
    cmd.arg("-t").arg(path);
    Some(cmd)
}

#[cfg(not(target_os = "macos"))]
fn system(path: &Path) -> Option<Command> {
    let out = Command::new("xdg-mime").args(["query", "default", "text/plain"]).stdin(Stdio::null()).output().ok()?;
    let app = String::from_utf8(out.stdout).ok()?.trim().to_string();
    if app.is_empty() || !folders().iter().any(|f| runs(&f.join("gtk-launch"))) {
        return None;
    }
    let mut cmd = Command::new("gtk-launch");
    cmd.arg(app).arg(path);
    Some(cmd)
}

fn arguments(how: How, folder: &str, path: &str, line: u32) -> Vec<String> {
    let at = format!("{path}:{line}");
    match how {
        How::Code => vec![folder.into(), "-g".into(), at],
        How::Plain => vec![folder.into(), at],
        How::JetBrains => vec!["--line".into(), line.to_string(), path.into()],
    }
}

/// Open the file at `path` in the editor called `id`, with `folder` around it.
pub fn open(id: &str, folder: &str, path: &str, line: u32) -> Result<(), String> {
    // Neither can then be taken for an option.
    if !Path::new(path).is_absolute() || !Path::new(folder).is_absolute() || !Path::new(path).is_file() {
        return Err(format!("{path} is not a file on this machine."));
    }
    let gone = || "That editor is not here any more.".to_string();
    let mut cmd = if id == SYSTEM {
        system(Path::new(path)).ok_or_else(gone)?
    } else {
        let (_, _, names, bundle, how) = EDITORS.iter().find(|e| e.0 == id).ok_or_else(gone)?;
        let mut cmd = Command::new(found(names, bundle, &folders()).ok_or_else(gone)?);
        cmd.args(arguments(*how, folder, path, line));
        cmd
    };
    cowork_core::appimage::leave_out(&mut cmd);
    if let Some(path) = which::login_path() {
        cmd.env("PATH", path);
    }
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
        .map_err(|e| format!("The editor could not be started: {e}."))?;
    // Some stay for as long as their window does.
    std::thread::spawn(move || { let _ = child.wait(); });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_editors_that_are_there_are_found() {
        let dir = tempfile::tempdir().unwrap();
        for (name, mode) in [("code", 0o755), ("zeditor", 0o755), ("subl", 0o644)] {
            std::fs::write(dir.path().join(name), "").unwrap();
            std::fs::set_permissions(dir.path().join(name), std::fs::Permissions::from_mode(mode)).unwrap();
        }
        let found = in_folders(&[dir.path().into()]);
        let ids: Vec<_> = found.iter().map(|e| e.id).collect();
        assert!(ids.contains(&"code") && ids.contains(&"zed"), "{ids:?}");
        if !cfg!(target_os = "macos") {
            assert_eq!(ids, ["code", "zed"]);
        }
    }

    #[test]
    fn each_is_told_the_line_in_its_own_way() {
        assert_eq!(arguments(How::Code, "/p", "/p/a b.rs", 3), ["/p", "-g", "/p/a b.rs:3"]);
        assert_eq!(arguments(How::Plain, "/p", "/p/a.rs", 3), ["/p", "/p/a.rs:3"]);
        assert_eq!(arguments(How::JetBrains, "/p", "/p/a.rs", 3), ["--line", "3", "/p/a.rs"]);
        assert!(open("code", "/", "--help", 1).is_err());
        assert!(open("code", "/", "/no/such/file", 1).is_err());
        assert!(open("sh", "/", "/etc/hosts", 1).unwrap_err().contains("not here"));
    }
}
