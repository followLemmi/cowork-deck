//! The folders of 0.6 and before, under the name the app has now.
//!
//! The app's folders are named by its identifier, and the identifier changed after 0.6.
//! What a person has must not look lost, so the folder of an older version is found by how
//! its name ends and given the new one. A link stays where it was, for the paths that were
//! written down.

use std::path::{Path, PathBuf};

use crate::instance::{claim, Claim};

/// How the identifier ended before, whoever's it was.
const ENDED: &str = ".coworkdeck";

/// Every folder that is the app's own. Called before anything opens one of them.
pub fn take_over() {
    let data = if cfg!(target_os = "macos") { None } else { crate::data_dir() };
    for dir in crate::config_dir().into_iter().chain(data) {
        if let Err(why) = older(&dir) {
            eprintln!("the folder of an earlier version was not taken over: {why}");
        }
    }
}

/// Make `dir` the folder an older version has beside it, unless `dir` is there already.
fn older(dir: &Path) -> std::io::Result<()> {
    if dir.symlink_metadata().is_ok() {
        return Ok(());
    }
    let Some(parent) = dir.parent() else { return Ok(()) };
    let Ok(beside) = std::fs::read_dir(parent) else { return Ok(()) };
    let found: Vec<PathBuf> = beside
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(ENDED) && e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    let [was] = found.as_slice() else { return Ok(()) };
    // Somebody works in it: an older version, or its daemon. Then it is not pulled away
    // from under them, and both names lead to the one folder.
    if was.join("instance.lock").exists() && matches!(claim(was)?, Claim::Taken) {
        return link(was, dir);
    }
    std::fs::rename(was, dir)?;
    link(dir, was)
}

#[cfg(unix)]
fn link(to: &Path, at: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(to, at)
}

#[cfg(not(unix))]
fn link(_: &Path, _: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn with_older() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        let (was, now) = (home.path().join("com.example.coworkdeck"), home.path().join("dev.coworkdeck"));
        std::fs::create_dir(&was).unwrap();
        std::fs::write(was.join("instance.lock"), "").unwrap();
        std::fs::write(was.join("workspaces.json"), "[1]").unwrap();
        (home, was, now)
    }

    #[test]
    fn an_older_folder_gets_the_new_name_and_is_found_under_both() {
        let (_home, was, now) = with_older();
        older(&now).unwrap();
        assert!(now.symlink_metadata().unwrap().is_dir());
        for dir in [&now, &was] {
            assert_eq!(std::fs::read_to_string(dir.join("workspaces.json")).unwrap(), "[1]");
        }
        // And once is enough: the link is not taken for one more older folder.
        older(&now).unwrap();
        assert!(now.symlink_metadata().unwrap().is_dir());
    }

    #[test]
    fn a_folder_in_use_stays_where_it_is() {
        let (_home, was, now) = with_older();
        let _held = claim(&was).unwrap();
        older(&now).unwrap();
        assert!(was.symlink_metadata().unwrap().is_dir());
        assert!(now.symlink_metadata().unwrap().is_symlink());
        assert!(now.join("workspaces.json").exists());
    }

    #[test]
    fn what_is_there_already_is_left_alone() {
        let (_home, was, now) = with_older();
        std::fs::create_dir(&now).unwrap();
        older(&now).unwrap();
        assert!(!now.join("workspaces.json").exists() && was.join("workspaces.json").exists());
    }

    #[test]
    fn of_two_older_folders_neither_is_guessed() {
        let (home, _was, now) = with_older();
        std::fs::create_dir(home.path().join("org.example.coworkdeck")).unwrap();
        older(&now).unwrap();
        assert!(!now.exists());
    }
}
