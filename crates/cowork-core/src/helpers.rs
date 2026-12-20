//! Where the helper binaries that ship with the app are on this machine.
//!
//! One rule for three of them, `cowork_report`, `cowork_task` and
//! `cowork_memory`, and for every program built on this crate.

use std::path::{Path, PathBuf};

/// Probe an ordered list of candidate locations and return the first that
/// exists. Order: next to the current exe (bundled sidecar / release build), then
/// the sibling `release` dir (so `tauri dev`, whose exe lives in `target/debug`,
/// still finds a staged helper). Falls back to the exe-adjacent path, so what a
/// person reads in an error is the place the file ought to have been.
fn resolve(exe_dir: &Path, name: &str, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let candidates = [
        exe_dir.join(name),
        exe_dir.join("..").join("release").join(name),
    ];
    for c in &candidates {
        if exists(c) {
            return c.clone();
        }
    }
    candidates[0].clone()
}

/// The helper called `name`, as seen from the running executable.
pub fn path(name: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    resolve(&dir, &format!("{name}{}", std::env::consts::EXE_SUFFIX), |p| p.exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_the_helper_next_to_the_exe() {
        let got = resolve(Path::new("/app"), "cowork_report", |p| {
            p == Path::new("/app/cowork_report")
        });
        assert_eq!(got, Path::new("/app/cowork_report"));
    }

    #[test]
    fn falls_back_to_release_sibling_in_dev() {
        let dir = Path::new("/proj/target/debug");
        let release = dir.join("..").join("release").join("cowork_report");
        let got = resolve(dir, "cowork_report", |p| p == release);
        assert_eq!(got, release);
    }

    #[test]
    fn defaults_to_the_exe_dir_when_none_exist() {
        let got = resolve(Path::new("/app"), "cowork_report", |_| false);
        assert_eq!(got, Path::new("/app/cowork_report"));
    }
}
