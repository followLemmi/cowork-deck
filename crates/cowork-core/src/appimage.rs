//! What an AppImage puts into its own environment, kept from everything it starts.
//!
//! An AppImage is a disk that is there while the app runs. Its start script leads Python,
//! Perl, GTK and the loader of libraries to that disk. A daemon started so hands this on
//! to every agent, whose `python3` then does not start at all, and which looks for its
//! libraries on a disk that is gone once the window is closed.

use std::ffi::OsString;
use std::process::Command;

/// Those of the start script that name no place on the disk.
const ITS_OWN: [&str; 4] = ["APPIMAGE", "ARGV0", "OWD", "GTK_THEME"];

/// How NVIDIA's driver waits for the card. The window sets it for itself (`quiet_driver`).
const YIELD: (&str, &str) = ("__GL_YIELD", "USLEEP");

/// Let NVIDIA's driver sleep while the card draws. It asks over and over otherwise: at
/// 2560x1440 a single small thing that moved in the window took most of a core, and
/// scrolling a whole one. Measured with WebKitGTK 2.52 and driver 595, 87% became 28%,
/// with as many frames. Other drivers do not read it. To be called before any thread
/// is there and anything is drawn.
pub fn quiet_driver() {
    if cfg!(target_os = "linux") && std::env::var_os(YIELD.0).is_none() {
        std::env::set_var(YIELD.0, YIELD.1);
    }
}

/// Give `command` the environment the person had: without what the window set for itself,
/// and without what an AppImage did, if this runs from one.
pub fn leave_out(command: &mut Command) {
    if std::env::var(YIELD.0).is_ok_and(|v| v == YIELD.1) {
        command.env_remove(YIELD.0);
    }
    let Some(disk) = std::env::var("APPDIR").ok().filter(|d| !d.is_empty()) else { return };
    for (name, value) in changes(&disk, std::env::vars_os()) {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
}

/// What starts the AppImage this runs from anew, or None if it is no AppImage. With the
/// environment of the running one, its start script loads the libraries of that one's
/// disk into the system's own tools, and they may refuse them.
pub fn anew() -> Option<Command> {
    std::env::var_os("APPDIR").filter(|d| !d.is_empty())?;
    let mut command = Command::new(std::env::var_os("APPIMAGE")?);
    leave_out(&mut command);
    Some(command)
}

/// The variables that lead to `disk`, each with what is left of it.
fn changes(disk: &str, all: impl Iterator<Item = (OsString, OsString)>) -> Vec<(String, Option<String>)> {
    all.filter_map(|(name, value)| {
        // One that is not text is none of the script's.
        let (name, value) = (name.into_string().ok()?, value.into_string().ok()?);
        if ITS_OWN.contains(&name.as_str()) {
            return Some((name, None));
        }
        if !value.contains(disk) {
            return None;
        }
        // An empty part of a list is the folder one is in, and here only what was joined to nothing.
        let left: Vec<&str> = value.split(':').filter(|part| !part.is_empty() && !part.starts_with(disk)).collect();
        Some((name, (!left.is_empty()).then(|| left.join(":"))))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_leads_to_the_disk_is_left_out() {
        let disk = "/tmp/.mount_cowork1";
        let all = [
            ("APPDIR", disk),
            ("APPIMAGE", "/home/me/cowork.AppImage"),
            ("PYTHONHOME", "/tmp/.mount_cowork1/usr/"),
            ("LD_LIBRARY_PATH", "/tmp/.mount_cowork1/usr/lib/:/tmp/.mount_cowork1/lib/:"),
            ("PATH", "/tmp/.mount_cowork1/usr/bin/:/home/me/.local/bin:/usr/bin"),
            ("XDG_DATA_DIRS", "/tmp/.mount_cowork1/usr/share:/usr/share:"),
            ("HOME", "/home/me"),
            ("EMPTY", ""),
        ].map(|(n, v)| (n.into(), v.into()));
        let s = |v: &str| Some(v.to_string());
        assert_eq!(changes(disk, all.into_iter()), [
            ("APPDIR", None),
            ("APPIMAGE", None),
            ("PYTHONHOME", None),
            ("LD_LIBRARY_PATH", None),
            ("PATH", s("/home/me/.local/bin:/usr/bin")),
            ("XDG_DATA_DIRS", s("/usr/share")),
        ].map(|(n, v)| (n.to_string(), v)));
    }
}
