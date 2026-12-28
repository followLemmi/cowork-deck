//! Workspaces, scenarios and the settings beside them.

use super::Core;
use crate::model::{Skill, UiState, UiStatePatch, Workspace};

impl Core {
    /// The workspace list, refusing rather than answering "none" for a file it
    /// cannot read.
    ///
    /// It answered `Vec` until #369, on `read_vec`'s best-effort terms: an
    /// unparseable `workspaces.json` read as an empty list, which cost a stale
    /// sidebar and nothing else. It costs more now. A window pinned to a workspace
    /// closes itself when this call stops listing it, so an empty answer is a
    /// decision to hand the window's sessions back and go — and a fault has to be
    /// unable to make that decision. `try_workspaces` carries the difference; the
    /// frontend's `listWorkspaces` rejects, and every reader of it already has to
    /// survive an invoke that fails.
    pub fn workspaces(&self) -> Result<Vec<Workspace>, String> {
        self.store().try_workspaces().map_err(|e| e.to_string())
    }

    /// Add a workspace, or replace the one with its id. Returns the whole list.
    pub fn save_workspace(&self, ws: Workspace) -> Result<Vec<Workspace>, String> {
        // The binding may have just changed; a stale cached token would keep this
        // workspace talking as the old account. The map holds a handful of entries,
        // so clearing all of it costs nothing and precision buys nothing.
        self.gh_tokens().clear();
        // The resolved environment is the same binding one step further on: a
        // workspace that now points at another account would otherwise keep handing
        // new sessions the old account's token. This is the invalidation point the
        // fork-time resolution never had.
        self.session_envs().clear();
        // A re-pointed folder is a different repository, and a re-sourced tracker is
        // a different count. Both caches are keyed by workspace, so both would
        // otherwise keep answering for the workspace this one used to be.
        self.gh_repos().clear();
        self.gh_accounts().clear();
        self.issue_open_counts().clear();
        let store = self.store();
        // Seeded the same way the tracker reads them, so a version 1 config's
        // cards are not forgotten by the very save that bumps it to version 2.
        let old = store
            .workspaces()
            .into_iter()
            .map(crate::core::tracker::seed_previous_location)
            .find(|w| w.id == ws.id);
        let ws = crate::core::tracker::with_previous_location(old.as_ref(), ws);
        store.upsert_workspace(ws).map_err(|e| e.to_string())
    }

    pub fn remove_workspace(&self, id: &str) -> Result<Vec<Workspace>, String> {
        let (left, dir) = {
            let store = self.store();
            (store.delete_workspace(id).map_err(|e| e.to_string())?, store.dir.clone())
        };
        // Deletion is an event, and this is the moment it happens. Sync cannot work
        // it out later by comparing the repository against the store: a record that
        // arrived in a pull and has not been merged yet is indistinguishable from
        // one deleted here, and guessing wrong deletes another machine's workspace.
        // Its memory is deliberately left where it is.
        crate::sync::publish::forget_workspace(&dir, id);
        Ok(left)
    }

    pub fn skills(&self) -> Vec<Skill> {
        self.store().skills()
    }

    /// Add a scenario, or replace the one with its id. Returns the whole list.
    pub fn save_skill(&self, sk: Skill) -> Result<Vec<Skill>, String> {
        self.store().upsert_skill(sk).map_err(|e| e.to_string())
    }

    pub fn remove_skill(&self, id: &str) -> Result<Vec<Skill>, String> {
        let (left, dir) = {
            let store = self.store();
            (store.delete_skill(id).map_err(|e| e.to_string())?, store.dir.clone())
        };
        crate::sync::publish::forget_scenario(&dir, id);
        Ok(left)
    }

    pub fn ui_state(&self) -> UiState {
        self.store().ui_state()
    }

    pub fn save_ui_state(&self, ui: &UiStatePatch) -> Result<(), String> {
        // Applied to the live flag as well as written to the file, and in that order
        // of importance: the registry holds this `Arc` and the providers read it on
        // every fetch, so a person turning the reported source off has it off before
        // the next poll rather than after the next launch.
        if let Some(on) = ui.usage_reported {
            self.usage_reported.store(on, std::sync::atomic::Ordering::Relaxed);
            self.usage.invalidate("claude");
        }
        self.store().save_ui_state(ui).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use crate::core::tests::bare;
    use crate::model::{UiStatePatch, Workspace};
    use std::sync::atomic::Ordering;

    fn ws(id: &str, path: &str) -> Workspace {
        Workspace {
            id: id.into(), name: id.into(), path: path.into(), color: "#61afef".into(),
            github: None, tracker: None, repo: None,
        }
    }

    #[test]
    fn a_saved_workspace_is_listed_and_a_removed_one_is_not() {
        let (core, _, _dir) = bare();
        core.save_workspace(ws("a", "/tmp/a")).unwrap();
        core.save_workspace(ws("b", "/tmp/b")).unwrap();
        let left = core.remove_workspace("a").unwrap();
        assert_eq!(left.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["b"]);
        assert_eq!(core.workspaces().unwrap().len(), 1);
    }

    /// A file that cannot be read is not an empty list: a window pinned to a
    /// workspace closes itself when the list stops naming it (#369).
    #[test]
    fn an_unreadable_list_is_refused_rather_than_empty() {
        let (core, _, dir) = bare();
        std::fs::write(dir.path().join("workspaces.json"), "{ not json").unwrap();
        assert!(core.workspaces().is_err());
    }

    /// A workspace can be pointed at another folder and another account, so
    /// nothing remembered about the old ones may outlive the save.
    #[test]
    fn saving_a_workspace_forgets_what_was_cached_about_it() {
        let (core, _, _dir) = bare();
        core.gh_tokens().insert(("github.com".into(), "me".into()), "t".into());
        core.issue_open_counts().insert("a".into(), 3);
        core.save_workspace(ws("a", "/tmp/elsewhere")).unwrap();
        assert!(core.gh_tokens().is_empty());
        assert!(core.issue_open_counts().is_empty());
    }

    #[test]
    fn turning_the_reported_usage_off_reaches_the_live_flag() {
        let (core, _, _dir) = bare();
        core.save_ui_state(&UiStatePatch { usage_reported: Some(false), ..Default::default() }).unwrap();
        assert!(!core.usage_reported.load(Ordering::Relaxed));
        assert!(!core.ui_state().usage_reported);
        core.save_ui_state(&UiStatePatch { usage_reported: Some(true), ..Default::default() }).unwrap();
        assert!(core.usage_reported.load(Ordering::Relaxed));
    }
}
