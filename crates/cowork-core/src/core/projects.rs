//! Projects begun, found and taken off from a window that may be on another machine,
//! so that nothing here can lean on that window's own file dialog (#287).
//!
//! All paths are of this machine, and a client says them whole or from `~`, because
//! its home is not this one's.

use super::Core;
use crate::model::{Workspace, WorkspaceGithub};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// How many folders of one are listed.
const LISTED: usize = 2000;
/// A large repository over a slow line. Whoever asked may leave meanwhile.
const CLONING: Duration = Duration::from_secs(3600);

/// Whom a project goes to GitHub as, as a person chooses it.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub host: String,
    pub login: String,
    #[serde(default)]
    pub git_name: Option<String>,
    #[serde(default)]
    pub git_email: Option<String>,
}

/// Told apart at the size of a dot, in either theme.
const COLORS: [&str; 10] = [
    "#6ea0ff", "#62c490", "#f0b04a", "#c58af9", "#f47c70", "#7fb7be", "#d7a98c", "#9aa4b2", "#e58fb1", "#b5c26a",
];

#[derive(Debug, PartialEq, Serialize)]
pub struct Inside {
    pub name: String,
    /// It is a repository.
    pub git: bool,
}

/// A folder, and what a person choosing one wants to know of it.
#[derive(Debug, PartialEq, Serialize)]
pub struct Folder {
    pub path: String,
    /// The one it is in, unless it is the root of the disk.
    pub parent: Option<String>,
    /// The repository it is, or is somewhere in.
    pub repository: Option<String>,
    /// The project it already is.
    pub project: Option<String>,
    /// Hidden ones are left out, and can be gone to by name.
    pub folders: Vec<Inside>,
    /// There are more than are listed.
    pub more: bool,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// The folder `said` names, which has to be there.
fn folder(said: &str) -> Result<PathBuf, String> {
    let said = said.trim();
    let home = || home().ok_or("This machine does not say where home is. Write the whole path.");
    let path = match said.strip_prefix('~') {
        _ if said.is_empty() => home()?,
        Some("") => home()?,
        Some(rest) if rest.starts_with('/') => home()?.join(rest.trim_start_matches('/')),
        _ if said.starts_with('/') => PathBuf::from(said),
        _ => return Err("Write the whole path, from / or from ~.".into()),
    };
    let path = path.canonicalize().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("There is no folder {said}."),
        _ => format!("{said} cannot be opened: {e}"),
    })?;
    if path.is_dir() { Ok(path) } else { Err(format!("{said} is not a folder.")) }
}

/// One name, that stays in the folder it is given to.
fn name(said: &str) -> Result<&str, String> {
    let said = said.trim();
    if said.is_empty() || said.starts_with('.') || said.contains(['/', '\0']) {
        return Err("A folder's name has no slash in it and does not begin with a dot.".into());
    }
    Ok(said)
}

fn text(path: &Path) -> Result<String, String> {
    path.to_str().map(String::from).ok_or_else(|| "The name of this folder is not UTF-8, so it cannot be a project.".into())
}

fn called(path: &Path) -> String {
    path.file_name().map_or_else(|| "project".into(), |n| n.to_string_lossy().into_owned())
}

/// The name a clone of `url` gets, where `url` is one git fetches over a network.
/// Others are refused: `ext::` runs a command, and a dash begins an option.
fn cloned_as(url: &str) -> Result<String, String> {
    let bad = || "That is not the address of a repository. It begins with https:// or ssh://, or is like git@host:owner/name.".to_string();
    if url.contains(char::is_whitespace) || url.starts_with('-') || url.contains("::") {
        return Err(bad());
    }
    let path = match url.split_once("://") {
        Some(("https" | "ssh", rest)) => rest.split_once('/').ok_or_else(bad)?.1,
        Some(_) => return Err(bad()),
        None => match url.split_once(':') {
            Some((host, path)) if !host.contains('/') && host.contains('@') => path,
            _ => return Err(bad()),
        },
    };
    let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    name(last.strip_suffix(".git").unwrap_or(last)).map(String::from).map_err(|_| bad())
}

/// Where git finds the token of the account a repository is fetched as.
const TOKEN: &str = "COWORK_CLONE_TOKEN";

/// So that two that ask at once do not both add the same folder.
static ADDING: Mutex<()> = Mutex::new(());

impl Core {
    /// What is in a folder of this machine; in home, where none is said.
    pub fn look_in_folder(&self, said: &str) -> Result<Folder, String> {
        let at = folder(said)?;
        let read = std::fs::read_dir(&at).map_err(|e| format!("{} cannot be opened: {e}", at.display()))?;
        let mut folders: Vec<Inside> = read.flatten()
            .filter_map(|f| f.file_name().into_string().ok().filter(|n| !n.starts_with('.')).map(|n| (n, f.path())))
            .filter(|(_, path)| path.is_dir())
            .map(|(name, path)| Inside { name, git: path.join(".git").exists() })
            .collect();
        folders.sort_by_cached_key(|f| (f.name.to_lowercase(), f.name.clone()));
        let more = folders.len() > LISTED;
        folders.truncate(LISTED);
        Ok(Folder {
            path: text(&at)?,
            parent: at.parent().map(text).transpose()?,
            repository: at.ancestors().find(|a| a.join(".git").exists()).map(text).transpose()?,
            project: self.project_at(&at)?.map(|w| w.name),
            folders,
            more,
        })
    }

    fn project_at(&self, at: &Path) -> Result<Option<Workspace>, String> {
        Ok(self.workspaces()?.into_iter().find(|w| !w.path.is_empty() && Path::new(&w.path).canonicalize().is_ok_and(|p| p == at)))
    }

    /// Make a folder in another, and say where it is.
    pub fn make_folder(&self, within: &str, called: &str) -> Result<String, String> {
        let at = folder(within)?.join(name(called)?);
        std::fs::create_dir(&at).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!("There is a {} here already.", called.trim()),
            _ => format!("The folder could not be made: {e}"),
        })?;
        text(&at)
    }

    /// What a project is called, its colour, and the account it goes to GitHub as:
    /// without one, whoever `gh` is signed in as.
    pub fn describe_project(&self, id: &str, name: &str, color: &str, github: Option<Account>) -> Result<Workspace, String> {
        let _one = super::taken(&ADDING);
        let name = name.trim();
        if name.is_empty() {
            return Err("A project needs a name.".into());
        }
        if !(color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|b| b.is_ascii_hexdigit())) {
            return Err(format!("{color} is not a colour."));
        }
        let was = self.workspaces()?.into_iter().find(|w| w.id == id).ok_or("There is no such project.")?;
        let said = |s: Option<String>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let github = match github.map(|g| (said(g.git_name), said(g.git_email), g.host, g.login)) {
            Some((name, email, ..)) if name.is_some() != email.is_some() => return Err("Commits need a name and an email address together.".into()),
            Some((git_name, git_email, host, login)) => {
                // The key is not asked for here, and one that was set stays with its account.
                let ssh_key = was.github.as_ref().filter(|g| g.host == host && g.login == login).and_then(|g| g.ssh_key.clone());
                Some(WorkspaceGithub { host, login, git_name, git_email, ssh_key })
            }
            None => None,
        };
        let ws = Workspace { name: name.to_string(), color: color.to_lowercase(), github, ..was };
        self.save_workspace(ws.clone())?;
        Ok(ws)
    }

    /// Put a project before another in the list, or last. The order is this machine's own.
    pub fn place_project(&self, id: &str, before: Option<&str>) -> Result<(), String> {
        let _one = super::taken(&ADDING);
        self.store().place_workspace(id, before).map_err(|e| e.to_string())
    }

    /// Make a project of a folder. With `known`, one that came from another machine
    /// without a folder is given this one.
    pub fn add_project(&self, said: &str, known: Option<&str>) -> Result<Workspace, String> {
        let _one = super::taken(&ADDING);
        let at = folder(said)?;
        if at.parent().is_none() || home().and_then(|h| h.canonicalize().ok()).is_some_and(|h| h == at) {
            return Err("A project is one folder with its code, not all of the machine or of your home.".into());
        }
        if let Some(was) = self.project_at(&at)? {
            return Err(format!("This folder is already the project {}.", was.name));
        }
        let all = self.workspaces()?;
        let ws = match known {
            Some(id) => {
                let known = all.into_iter().find(|w| w.id == id).ok_or("There is no such project.")?;
                if !known.path.is_empty() {
                    return Err(format!("{} already has a folder here.", known.name));
                }
                Workspace { path: text(&at)?, ..known }
            }
            None => {
                let used = |c: &str| all.iter().filter(|w| w.color.eq_ignore_ascii_case(c)).count();
                Workspace {
                    id: ulid::Ulid::generate().to_string(),
                    name: called(&at),
                    path: text(&at)?,
                    color: COLORS.iter().min_by_key(|c| used(c)).expect("there are colours").to_string(),
                    github: None,
                    tracker: None,
                    repo: None,
                }
            }
        };
        self.save_workspace(ws.clone())?;
        Ok(ws)
    }

    /// Fetch a repository into a folder of its own in `within`, with whatever git on
    /// this machine signs in by, and make a project of it. With `account`, one of GitHub's
    /// accounts here, it is fetched as that one, and the project goes on as it.
    pub fn clone_project(&self, url: &str, within: &str, known: Option<&str>, account: Option<&str>) -> Result<Workspace, String> {
        let url = url.trim();
        let called = cloned_as(url)?;
        let within = folder(within)?;
        let to = within.join(&called);
        if to.exists() {
            return Err(format!("There is a {called} in {} already.", within.display()));
        }
        let who = account.map(crate::hub::who).transpose()?;
        let token = match &who {
            // It is told to nobody but that host.
            Some((host, _)) if !url.starts_with(&format!("https://{host}/")) => return Err(format!("This repository is not on {host}.")),
            Some((host, login)) => Some(crate::gh::token(host, login, Duration::from_secs(10))
                .map_err(|why| format!("GitHub's command line has no sign-in for {login}. {why}"))?),
            None => None,
        };
        self.fetch(url, &within, &to, token.as_deref())?;
        let made = self.add_project(&text(&to)?, known)?;
        match who.filter(|_| made.github.is_none()) {
            Some((host, login)) => {
                let made = Workspace { github: Some(WorkspaceGithub { host, login, git_name: None, git_email: None, ssh_key: None }), ..made };
                self.save_workspace(made.clone())?;
                Ok(made)
            }
            None => Ok(made),
        }
    }

    fn fetch(&self, url: &str, within: &Path, to: &Path, token: Option<&str>) -> Result<(), String> {
        let to_text = text(to)?;
        // For this one call, and not in the settings of what is made. The helper reads the
        // token from its environment, since arguments can be seen by others.
        let helper = format!("credential.helper=!f() {{ echo username=x-access-token; echo \"password=${TOKEN}\"; }}; f");
        let signed: &[&str] = if token.is_some() { &["-c", "credential.helper=", "-c", &helper] } else { &[] };
        let mut git = crate::work::copy::command(within, &[signed, &["clone", "--quiet", "--", url, &to_text]].concat());
        if let Some(token) = token {
            git.env(TOKEN, token);
        }
        git.env("GIT_ALLOW_PROTOCOL", "https:ssh:file");
        let done = crate::which::output_with_deadline(git, CLONING);
        let why = match done {
            Some(out) if out.status.success() => return Ok(()),
            Some(out) => crate::gh::redact(String::from_utf8_lossy(&out.stderr).trim()),
            None => "git did not start, or was not done in an hour.".into(),
        };
        // git takes away what it began, unless it was killed. It was not there before.
        let _ = std::fs::remove_dir_all(to);
        Err(format!("It could not be fetched. {why}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core() -> (tempfile::TempDir, Core, PathBuf) {
        let (core, _, dir) = crate::core::tests::bare();
        let code = dir.path().canonicalize().unwrap().join("code");
        for made in ["Zebra", "api/.git", "api/web", ".cache"] {
            std::fs::create_dir_all(code.join(made)).unwrap();
        }
        std::fs::write(code.join("notes.txt"), "").unwrap();
        (dir, core, code)
    }

    #[test]
    fn a_folder_is_looked_into() {
        let (_dir, core, code) = core();
        let seen = core.look_in_folder(code.to_str().unwrap()).unwrap();
        assert_eq!(seen.folders, [Inside { name: "api".into(), git: true }, Inside { name: "Zebra".into(), git: false }]);
        assert_eq!((seen.parent.as_deref(), seen.repository, seen.project), (code.parent().unwrap().to_str(), None, None));
        let web = core.look_in_folder(code.join("api/web").to_str().unwrap()).unwrap();
        assert_eq!(web.repository.as_deref(), code.join("api").to_str());
        for (said, why) in [("code", "whole path"), ("/no/such/place", "no folder"), (code.join("notes.txt").to_str().unwrap(), "not a folder")] {
            let refused = core.look_in_folder(said).unwrap_err();
            assert!(refused.contains(why), "{refused}");
        }
        assert_eq!(core.look_in_folder("").unwrap().path, core.look_in_folder("~").unwrap().path);
    }

    #[test]
    fn a_folder_becomes_a_project_once() {
        let (_dir, core, code) = core();
        let api = core.add_project(code.join("api").to_str().unwrap(), None).unwrap();
        assert_eq!((api.name.as_str(), api.path.as_str()), ("api", code.join("api").to_str().unwrap()));
        assert_eq!(core.look_in_folder(&api.path).unwrap().project.as_deref(), Some("api"));
        // By another way to the same place.
        let again = core.add_project(code.join("Zebra/../api").to_str().unwrap(), None).unwrap_err();
        assert!(again.contains("already the project api"), "{again}");
        let other = core.add_project(code.join("Zebra").to_str().unwrap(), None).unwrap();
        assert_ne!(other.color, api.color);
        assert_eq!(core.workspaces().unwrap().len(), 2);
        assert!(core.add_project("/", None).is_err());
        assert!(core.add_project("~", None).is_err());
    }

    #[test]
    fn a_project_is_put_where_one_says() {
        let (_dir, core, code) = core();
        let ids: Vec<String> = ["api", "Zebra", "api/web"].iter().map(|f| core.add_project(code.join(f).to_str().unwrap(), None).unwrap().id).collect();
        let order = || core.workspaces().unwrap().iter().map(|w| ids.iter().position(|i| *i == w.id).unwrap()).collect::<Vec<_>>();
        for (id, before, is) in [(2, Some(0), [2, 0, 1]), (2, None, [0, 1, 2]), (0, Some(2), [1, 0, 2]), (0, Some(0), [1, 2, 0])] {
            core.place_project(&ids[id], before.map(|b: usize| ids[b].as_str())).unwrap();
            assert_eq!(order(), is);
        }
        core.place_project("gone", None).unwrap();
        assert_eq!(order(), [1, 2, 0]);
    }

    #[test]
    fn a_project_is_called_and_goes_out_as_one_says() {
        let (_dir, core, code) = core();
        let made = core.add_project(code.join("api").to_str().unwrap(), None).unwrap();
        let bound = WorkspaceGithub { host: "github.com".into(), login: "me".into(), git_name: None, git_email: None, ssh_key: Some("/k".into()) };
        core.save_workspace(Workspace { github: Some(bound), ..made.clone() }).unwrap();
        let me = |login: &str, name: &str, email: &str| Some(Account { host: "github.com".into(), login: login.into(), git_name: Some(name.into()), git_email: Some(email.into()) });
        let now = core.describe_project(&made.id, " Касса ", "#F0B04A", me("me", "Me", "me@x.test")).unwrap();
        assert_eq!((now.name.as_str(), now.color.as_str(), now.path), ("Касса", "#f0b04a", made.path.clone()));
        let github = now.github.unwrap();
        assert_eq!((github.git_name.as_deref(), github.ssh_key.as_deref()), (Some("Me"), Some("/k")));
        // Another account has another key.
        assert_eq!(core.describe_project(&made.id, "a", "#f0b04a", me("you", " ", "")).unwrap().github.unwrap().ssh_key, None);
        assert_eq!(core.describe_project(&made.id, "a", "#f0b04a", None).unwrap().github, None);
        for (id, name, color, by) in [("none", "a", "#f0b04a", None), (&made.id, " ", "#f0b04a", None), (&made.id, "a", "red", None), (&made.id, "a", "#f0b04a", me("me", "Me", ""))] {
            assert!(core.describe_project(id, name, color, by).is_err(), "{id} {name} {color}");
        }
        assert_eq!(core.workspaces().unwrap()[0].name, "a");
    }

    #[test]
    fn one_from_another_machine_is_given_a_folder() {
        let (_dir, core, code) = core();
        let made = core.add_project(code.join("api").to_str().unwrap(), None).unwrap();
        core.save_workspace(Workspace { path: String::new(), ..made.clone() }).unwrap();
        let given = core.add_project(code.join("Zebra").to_str().unwrap(), Some(&made.id)).unwrap();
        assert_eq!((given.id, given.name.as_str()), (made.id.clone(), "api"));
        assert_eq!(core.workspaces().unwrap().len(), 1);
        assert!(core.add_project(code.join("api").to_str().unwrap(), Some(&made.id)).unwrap_err().contains("already has a folder"));
    }

    #[test]
    fn a_folder_is_made_in_the_one_shown_and_nowhere_else() {
        let (_dir, core, code) = core();
        let within = code.to_str().unwrap();
        assert_eq!(core.make_folder(within, " Новый ").unwrap(), code.join("Новый").to_str().unwrap());
        assert!(core.make_folder(within, "api").unwrap_err().contains("already"));
        for bad in ["", "..", "../out", "a/b", ".hidden"] {
            assert!(core.make_folder(within, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_what_git_fetches_over_a_network_is_cloned() {
        for (url, called) in [
            ("https://github.com/acme/shop.git", "shop"), ("https://git.example.com:8443/a/b/shop/", "shop"),
            ("git@github.com:acme/shop.git", "shop"), ("ssh://git@host/shop", "shop"),
        ] {
            assert_eq!(cloned_as(url).as_deref(), Ok(called), "{url}");
        }
        for url in ["", "shop", "/tmp/shop", "file:///tmp/shop", "http://host/shop", "--upload-pack=x", "ext::sh -c x", "https://host", "https://host/..", "git@host:.git", "C:/shop"] {
            assert!(cloned_as(url).is_err(), "{url}");
        }
    }

    #[test]
    fn what_could_not_be_fetched_leaves_nothing() {
        let (_dir, core, code) = core();
        let to = code.join("shop");
        let from = format!("file://{}", code.join("none").display());
        assert!(core.fetch(&from, &code, &to, None).unwrap_err().contains("could not be fetched"));
        assert!(!to.exists());
        let (_there, shop) = crate::work::copy::tests::project();
        core.fetch(&format!("file://{}", shop.display()), &code, &to, Some("gho_secret")).unwrap();
        assert!(to.join(".git").exists());
        let kept = std::fs::read_to_string(to.join(".git/config")).unwrap();
        assert!(!kept.contains("gho_secret") && !kept.contains("credential"), "{kept}");
        // A token goes to no other host than the one it is of.
        let other = core.clone_project("https://host.invalid/new", code.to_str().unwrap(), None, Some("github:me@github.com")).unwrap_err();
        assert!(other.contains("not on github.com"), "{other}");
        // What is there already is never cloned over, and so never cleared away.
        let taken = core.clone_project("https://host.invalid/api", code.to_str().unwrap(), None, None).unwrap_err();
        assert!(taken.contains("already") && code.join("api").exists(), "{taken}");
    }
}
