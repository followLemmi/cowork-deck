//! Reading a checkout, and showing one of its files, for paths the core has
//! reason to touch.

use super::Core;
use crate::model::{ConfigFile, ConfigPaths};

/// Every file this app writes for itself, by name, in the directory it writes them
/// to.
///
/// Named rather than listed off the disk with `read_dir`, and that is the whole
/// design: `read_dir` answers "what is there", and the question a person opening
/// Settings has is "what does this app keep about me" — which includes the file
/// that does not exist yet because they have never saved a scenario. A directory
/// listing would quietly leave that one out.
const CONFIG_FILES: [&str; 7] = [
    "workspaces.json",
    "skills.json",
    "sessions.json",
    "terminals.json",
    "ui_state.json",
    "schedule_state.json",
    "runs.jsonl",
];

/// Split from the command so it can be tested against a real directory: the rule
/// with something to get wrong is "a missing file is reported, not dropped".
fn config_files(dir: &std::path::Path) -> Vec<ConfigFile> {
    CONFIG_FILES
        .iter()
        .map(|name| ConfigFile {
            name: (*name).to_string(),
            exists: dir.join(name).exists(),
        })
        .collect()
}

impl Core {
    pub fn config_paths(&self) -> ConfigPaths {
        // The lock is taken and released around the reads rather than held across
        // them, which is the rule the note at the top of this file states.
        let dir = { self.store().dir.clone() };
        ConfigPaths {
            dir: dir.to_string_lossy().to_string(),
            files: config_files(&dir),
        }
    }
}

#[cfg(test)]
mod config_path_tests {
    use super::{config_files, CONFIG_FILES};

    /// A file that has never been written is reported as absent rather than left
    /// out of the list. The list is what this app keeps ABOUT you, and a person
    /// looking for a file they have not created yet needs to be told it is not
    /// there — not shown a shorter list.
    #[test]
    fn reports_a_missing_file_rather_than_dropping_it() {
        let dir = std::env::temp_dir().join(format!("cowork-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ui_state.json"), "{}").unwrap();

        let files = config_files(&dir);
        assert_eq!(files.len(), CONFIG_FILES.len());
        assert!(files.iter().find(|f| f.name == "ui_state.json").unwrap().exists);
        assert!(!files.iter().find(|f| f.name == "skills.json").unwrap().exists);

        std::fs::remove_dir_all(&dir).ok();
    }

    /// Every name is a plain JSON or JSONL file, which is the promise the window
    /// makes when it lists them: a person can read, diff and back one up without
    /// this app's help.
    #[test]
    fn every_file_is_plain_text() {
        for name in CONFIG_FILES {
            assert!(
                name.ends_with(".json") || name.ends_with(".jsonl"),
                "{name} is neither JSON nor JSONL",
            );
        }
    }
}
