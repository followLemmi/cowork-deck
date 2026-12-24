//! Finding one's way in a project's folder or a task's copy: what is in a folder, a file
//! by a part of its name, a text, and where a name is declared (ADR-0018).
//!
//! Nothing is indexed and nothing is held between two questions, but for the names of
//! the last folder asked about, for a few seconds. Whoever types a name asks at every
//! letter, and in a large repository git takes half a second to say what is not ignored.

use super::copy::{command, git};
use super::files::within;
use serde::Serialize;
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How much of a folder is listed, and how many names and places are found at most.
const LISTED: usize = 2000;
const NAMES: usize = 60;
const PLACES: usize = 300;
/// How many files are named to git one by one.
const FEW: usize = 500;
/// How much of a line is shown, in characters.
const SHOWN: usize = 240;
/// How long the names of a folder are good for.
const FRESH: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    pub name: String,
    pub folder: bool,
    pub ignored: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// There are more than these.
    pub more: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Names {
    pub names: Vec<String>,
    pub more: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Place {
    pub path: String,
    pub line: u32,
    /// The line, without what it is indented by. Of a long one, the part around what was sought.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Places {
    pub places: Vec<Place>,
    pub more: bool,
}

/// Where a name seems to be declared.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Declared {
    #[serde(flatten)]
    pub found: Places,
    /// Whether it is known what a declaration looks like in this kind of file. If not,
    /// these are all the places the name is in.
    pub known: bool,
}

fn in_git(root: &Path) -> bool {
    git(root, &["rev-parse", "--is-inside-work-tree"]).is_ok_and(|s| s == "true")
}

/// What is in one folder, folders first. Only this one is read, so it takes no longer in
/// a large repository.
pub fn list(root: &Path, path: &str) -> Result<Listing, String> {
    let at = within(root, path)?;
    let failed = |e: std::io::Error| format!("{} could not be read: {e}.", if path.is_empty() { "The folder" } else { path });
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(&at).map_err(failed)?.filter_map(Result::ok) {
        let Ok(name) = entry.file_name().into_string() else { continue };
        if name.eq_ignore_ascii_case(".git") {
            continue;
        }
        // What a link points to is what it is opened as.
        let folder = std::fs::metadata(entry.path()).is_ok_and(|m| m.is_dir());
        entries.push(Entry { name, folder, ignored: false });
    }
    entries.sort_by_cached_key(|e| (!e.folder, e.name.to_lowercase(), e.name.clone()));
    let more = entries.len() > LISTED;
    entries.truncate(LISTED);
    let ignored = ignored(&at, &entries);
    for entry in &mut entries {
        entry.ignored = ignored.contains(&entry.name);
    }
    Ok(Listing { entries, more })
}

/// Those that git ignores. None where there is no git.
fn ignored(at: &Path, entries: &[Entry]) -> HashSet<String> {
    let asked = (|| {
        let mut child = command(at, &["check-ignore", "-z", "--stdin"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let mut to = child.stdin.take()?;
        let names: Vec<u8> = entries.iter().flat_map(|e| e.name.bytes().chain(if e.folder { "/\0" } else { "\0" }.bytes())).collect();
        // It answers while it is told, and both ends would wait if nobody read.
        let telling = std::thread::spawn(move || to.write_all(&names));
        let out = child.wait_with_output().ok()?;
        let _ = telling.join();
        String::from_utf8(out.stdout).ok()
    })();
    asked.unwrap_or_default().split('\0').filter(|n| !n.is_empty()).map(|n| n.trim_end_matches('/').to_string()).collect()
}

/// The last folder whose names were asked for.
static LAST: Mutex<Option<Held>> = Mutex::new(None);
/// Which folder, when, and its names.
type Held = (PathBuf, Instant, Arc<Vec<String>>);

/// Every file that git does not ignore.
fn names(root: &Path) -> Result<Arc<Vec<String>>, String> {
    let last = || LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((of, at, names)) = &*last() {
        if of == root && at.elapsed() < FRESH {
            return Ok(names.clone());
        }
    }
    let names = Arc::new(if in_git(root) {
        git(root, &["ls-files", "--cached", "--others", "--exclude-standard", "--deduplicate", "-z"])?
            .split('\0').filter(|n| !n.is_empty() && !n.ends_with('/')).map(String::from).collect()
    } else {
        walked(root)
    });
    *last() = Some((root.to_path_buf(), Instant::now(), names.clone()));
    Ok(names)
}

/// The files of a folder that git knows nothing of, nearest first.
fn walked(root: &Path) -> Vec<String> {
    const MOST: usize = 50_000;
    let mut found = Vec::new();
    let mut folders = std::collections::VecDeque::from([(root.to_path_buf(), String::new())]);
    while let Some((at, before)) = folders.pop_front() {
        for entry in std::fs::read_dir(&at).into_iter().flatten().filter_map(Result::ok) {
            let (Ok(name), Ok(kind)) = (entry.file_name().into_string(), entry.file_type()) else { continue };
            // What is linked to may be above, and would never end.
            if kind.is_dir() && !name.starts_with('.') && name != "node_modules" {
                folders.push_back((entry.path(), format!("{before}{name}/")));
            } else if kind.is_file() {
                found.push(format!("{before}{name}"));
            }
            if found.len() + folders.len() >= MOST {
                return found;
            }
        }
    }
    found
}

/// The files with every word of `sought` in their path. Those called so come first, then
/// those with the last word in the name itself, and of these the shortest.
pub fn find(root: &Path, sought: &str) -> Result<Names, String> {
    let sought = sought.trim().to_lowercase();
    let words: Vec<&str> = sought.split_whitespace().collect();
    let Some(last) = words.last() else { return Ok(Names { names: vec![], more: false }) };
    let all = names(root)?;
    let mut found: Vec<(u8, usize, &String)> = all.iter().filter_map(|path| {
        let low = path.to_lowercase();
        if !words.iter().all(|w| low.contains(w)) {
            return None;
        }
        let name = low.rsplit('/').next().unwrap_or(&low);
        let stem = name.split('.').next().unwrap_or(name);
        // `deck.ts` as well as `src/next/deck.ts`: an agent names a file either way.
        let whole = low == *last || low.ends_with(&format!("/{last}"));
        let near = if whole { 0 } else if stem == *last { 1 } else if name.starts_with(last) { 2 } else if name.contains(last) { 3 } else { 4 };
        Some((near, path.len(), path))
    }).collect();
    found.sort();
    let more = found.len() > NAMES;
    Ok(Names { names: found.into_iter().take(NAMES).map(|(_, _, p)| p.clone()).collect(), more })
}

/// The lines with `sought` in them, as it is written. Capitals count if there are any in
/// it. `word`: only where it is a word by itself.
pub fn search(root: &Path, sought: &str, word: bool) -> Result<Places, String> {
    if sought.trim().is_empty() || sought.contains(['\n', '\0']) {
        return Ok(Places { places: vec![], more: false });
    }
    let any_case = !word && !sought.chars().any(char::is_uppercase);
    let mut how = vec!["-F"];
    if any_case {
        how.push("-i");
    }
    if word {
        how.push("-w");
    }
    grep(root, &how, &[sought.to_string()], &[], sought)
}

/// Where `name` is declared, by what a declaration looks like in the language of the file
/// at `path`. It is a search: it follows no import and knows no scope.
pub fn declared(root: &Path, path: &str, name: &str) -> Result<Declared, String> {
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '-');
    if name.is_empty() || name.chars().count() > 200 || !name.chars().all(plain) {
        return Err(format!("{name} is not a name."));
    }
    let end = path.rsplit('/').next().and_then(|n| n.rsplit_once('.')).map(|(_, end)| end.to_lowercase());
    let Some(language) = end.and_then(|end| LANGUAGES.iter().find(|l| l.0.contains(&end.as_str()))) else {
        return Ok(Declared { found: search(root, name, true)?, known: false });
    };
    let (ends, patterns) = language;
    let patterns: Vec<String> = patterns.iter().map(|p| pattern(p, name)).collect();
    let paths: Vec<String> = ends.iter().map(|end| format!("*.{end}")).collect();
    // Which files have the name in them at all is known several times sooner than which
    // lines fit an expression.
    let within = files_with(root, name, &paths)?;
    if within.is_empty() {
        return Ok(Declared { found: Places { places: vec![], more: false }, known: true });
    }
    let few = within.len() <= FEW;
    let mut found = grep(root, &["-E"], &patterns, if few { &within } else { &paths }, name)?;
    // `return name(` looks like a method of the type `return`.
    found.places.retain(|p| {
        let before = p.text.find(name).map_or("", |at| p.text[..at].trim_end());
        !["return", "throw", "new", "else", "await", "yield", "case", "in"].iter().any(|w| before == *w || before.ends_with(&format!(" {w}")))
    });
    Ok(Declared { found, known: true })
}

type Language = (&'static [&'static str], &'static [&'static str]);

/// What a declaration looks like, by the ends of files. A language is added by a row.
///
/// These are POSIX expressions, for which git needs nothing it may not have been built
/// with. There is no `\b` in them, and no `\w` or `\s`: git finds nothing at all then,
/// and says nothing. In their place: `NAME`, `<` where a word begins, `>` where it ends,
/// `~` for some space and `_` for perhaps some.
const LANGUAGES: &[Language] = &[
    (&["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs", "vue", "svelte"], &[
        "<(function[*]?|class|interface|type|enum|namespace|const|let|var)~NAME>",
        "^_((public|private|protected|static|readonly|async|get|set|override|abstract|declare)~)*[*#]?NAME_[(]([^=]|=[^>])*[{]_$",
        "^_((public|private|protected|static|readonly|override|declare)~)*#?NAME[?!]?_[:=]_(async~)?([(].*=>|function>|[A-Za-z0-9$]+_=>)",
    ]),
    (&["rs"], &["<(fn|struct|enum|union|trait|type|const|static|mod)~(mut~)?NAME>", "<macro_rules!~NAME>"]),
    (&["py", "pyi"], &["^_(async~)?(def|class)~NAME>", "^_NAME_(:[^=]*)?=([^=]|$)"]),
    (&["go"], &["^func_([(][^)]*[)])?_NAME_[[(]", "^_(type|var|const)~NAME>", "^_NAME~(struct|interface)_[{]"]),
    (&["java", "kt", "kts", "scala", "groovy", "cs"], &[
        "<(class|interface|enum|record|object|trait|struct|namespace|fun|def|typealias|val|var|const)~([A-Za-z0-9<>]+[.])?NAME>",
        "^_([][A-Za-z0-9@<>,.?]+~)+NAME_[(][^;]*$",
    ]),
    (&["swift"], &["<(class|struct|enum|protocol|extension|actor|func|typealias|let|var|case)~NAME>"]),
    (&["php"], &["<(class|interface|trait|enum|function|const)~&?NAME>"]),
    (&["dart"], &["<(class|mixin|enum|extension|typedef)~NAME>", "^_([][A-Za-z0-9<>,.?]+~)+NAME_[(][^;]*$"]),
    (&["c", "h", "cc", "cpp", "cxx", "hh", "hpp", "m", "mm"], &[
        "^_#_define~NAME>", "<(struct|class|enum|union|namespace)~NAME_([:{]|$)", "^typedef>.*<NAME_;", "^[A-Za-z][A-Za-z0-9:<>,*& ]*[ *&:]NAME_[(][^;]*$",
    ]),
    (&["rb"], &["^_(def|class|module)~(self[.])?NAME>", "^_NAME_=([^=]|$)"]),
    (&["css", "scss", "sass", "less"], &["[.#]NAME([^A-Za-z0-9-][^;]*)?[{,]_$", "[.#]NAME([^A-Za-z0-9-][^;{]*)?[{].*[}]", "^_NAME_:", "@(keyframes|mixin|function|layer)~NAME>", "[$]?NAME_:.*;"]),
    (&["sh", "bash", "zsh"], &["^_(function~)?NAME_[(][)]", "^_((export|local|readonly|declare)~)?NAME="]),
    (&["sql"], &["<([Cc][Rr][Ee][Aa][Tt][Ee])~.*<NAME>"]),
    (&["md", "mdx"], &["^#+~.*<NAME>"]),
];

/// `with` as git takes it.
fn pattern(with: &str, name: &str) -> String {
    let mut out = String::new();
    let mut rest = with;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("NAME") {
            // The only one of a name's characters that means something.
            out += &name.replace('$', "[$]");
            rest = after;
            continue;
        }
        // Within a set the rest are themselves.
        if c == '[' {
            let end = rest[2..].find(']').map_or(rest.len(), |n| n + 3);
            let (set, after) = rest.split_at(end);
            // `_` is a letter of names, and stands for space everywhere else here.
            out += &set.replace("A-Za-z0-9", "A-Za-z0-9_").replace("[A-Za-z]", "[A-Za-z_]");
            rest = after;
            continue;
        }
        match c {
            '<' => out += "(^|[^A-Za-z0-9_$.])",
            '>' if !out.ends_with('=') => out += "([^A-Za-z0-9_$]|$)",
            '~' => out += "[[:space:]]+",
            '_' if !out.ends_with("macro") => out += "[[:space:]]*",
            c => out.push(c),
        }
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// The files called as one of `paths` that have `name` in them, as git takes them.
fn files_with(root: &Path, name: &str, paths: &[String]) -> Result<Vec<String>, String> {
    let mut args = vec!["grep", "-l", "-I", "-z", "-F", if in_git(root) { "--untracked" } else { "--no-index" }, "-e", name, "--"];
    args.extend(paths.iter().map(String::as_str));
    let out = command(root, &args).output().map_err(|e| format!("The search failed: {e}."))?;
    if !matches!(out.status.code(), Some(0 | 1)) {
        return Err(format!("The search failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).split('\0').filter(|p| !p.is_empty()).map(|p| format!(":(literal){p}")).collect())
}

/// Ask `git grep` for lines with any of `patterns`, in files called as one of `paths`. It
/// is ended when enough is found.
fn grep(root: &Path, how: &[&str], patterns: &[String], paths: &[String], sought: &str) -> Result<Places, String> {
    let mut args = vec!["grep", "-n", "-I", "-z", "--no-color"];
    // What is new and not ignored too. Without git the same command goes through the folder.
    args.push(if in_git(root) { "--untracked" } else { "--no-index" });
    args.extend(how);
    for p in patterns {
        args.extend(["-e", p.as_str()]);
    }
    args.push("--");
    args.extend(paths.iter().map(String::as_str));
    let failed = |e: std::io::Error| format!("The search failed: {e}.");
    let mut child = command(root, &args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(failed)?;
    let mut from = BufReader::new(child.stdout.take().expect("piped"));
    let mut places = Vec::new();
    let mut line = Vec::new();
    let mut more = false;
    loop {
        line.clear();
        if from.read_until(b'\n', &mut line).map_err(failed)? == 0 {
            break;
        }
        if places.len() == PLACES {
            more = true;
            let _ = child.kill();
            break;
        }
        if let Some(place) = place_in(&line, sought) {
            places.push(place);
        }
    }
    drop(from);
    let mut said = String::new();
    let _ = child.stderr.take().expect("piped").read_to_string(&mut said);
    let status = child.wait().map_err(failed)?;
    // 1 is that nothing was found.
    if !more && !matches!(status.code(), Some(0 | 1)) {
        return Err(format!("The search failed: {}", said.trim()));
    }
    Ok(Places { places, more })
}

/// `path NUL number NUL text`, where an older git has a colon after the number.
fn place_in(line: &[u8], sought: &str) -> Option<Place> {
    let end = line.iter().position(|b| *b == 0)?;
    let path = std::str::from_utf8(&line[..end]).ok()?.to_string();
    let rest = &line[end + 1..];
    let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    let number = std::str::from_utf8(&rest[..digits]).ok()?.parse().ok()?;
    let text = String::from_utf8_lossy(rest.get(digits + 1..)?);
    Some(Place { path, line: number, text: around(text.trim(), sought) })
}

/// `text`, or if it is long the part of it with `sought` in it.
fn around(text: &str, sought: &str) -> String {
    if text.chars().count() <= SHOWN {
        return text.to_string();
    }
    let at = text.find(sought).or_else(|| text.to_lowercase().find(&sought.to_lowercase())).unwrap_or(0);
    let before = text.char_indices().take_while(|(i, _)| *i < at).count();
    let from = if before + sought.chars().count() < SHOWN { 0 } else { before - before.min(40) };
    let part: String = text.chars().skip(from).take(SHOWN).collect();
    format!("{}{part}…", if from > 0 { "…" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::super::copy::tests::project;
    use super::*;

    fn write(root: &Path, files: &[(&str, &str)]) {
        for (path, text) in files {
            let at = root.join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }
    }

    fn at(found: &Places) -> Vec<String> {
        found.places.iter().map(|p| format!("{}:{}", p.path, p.line)).collect()
    }

    #[test]
    fn a_folder_is_listed_with_what_git_ignores_marked() {
        let (_dir, root) = project();
        write(&root, &[(".gitignore", "out/\n*.log\n"), ("out/a", ""), ("B.txt", ""), ("x.log", ""), ("src/deep/one.rs", "")]);
        let all = list(&root, "").unwrap();
        let said: Vec<_> = all.entries.iter().map(|e| (e.name.as_str(), e.folder, e.ignored)).collect();
        assert_eq!(said, [
            ("api", true, false), ("out", true, true), ("src", true, false),
            (".gitignore", false, false), ("B.txt", false, false), ("x.log", false, true),
        ]);
        assert_eq!(list(&root, "src/deep").unwrap().entries[0].name, "one.rs");
        for no in ["..", ".git", "none", "B.txt", "/"] {
            assert!(list(&root, no).is_err(), "{no}");
        }
    }

    #[test]
    fn a_file_is_found_by_parts_of_its_path() {
        let (_dir, root) = project();
        write(&root, &[("src/next/deck.ts", ""), ("src/deck/list.ts", ""), ("src/deck.ts", ""), ("tests/my-deck.test.ts", "")]);
        let found = |sought| find(&root, sought).unwrap().names;
        assert_eq!(found("deck.ts"), ["src/deck.ts", "src/next/deck.ts"]);
        assert_eq!(found("deck"), ["src/deck.ts", "src/next/deck.ts", "tests/my-deck.test.ts", "src/deck/list.ts"]);
        assert_eq!(found("next DECK"), ["src/next/deck.ts"]);
        assert!(found("  ").is_empty() && found("nowhere").is_empty());
    }

    #[test]
    fn a_text_is_found_as_it_is_written() {
        let (_dir, root) = project();
        let long = format!("{}needle{}", "a".repeat(5000), "я".repeat(5000));
        write(&root, &[(".gitignore", "out/\n"), ("out/a.txt", "a.b"), ("one.txt", "x\n  A.B here\naxb\n"), ("two words.txt", "a.b"), ("long.txt", &long), ("bin", "a.b\0")]);
        assert_eq!(at(&search(&root, "a.b", false).unwrap()), ["one.txt:2", "two words.txt:1"]);
        assert_eq!(at(&search(&root, "A.B", false).unwrap()), ["one.txt:2"]);
        assert_eq!(search(&root, "A.B", false).unwrap().places[0].text, "A.B here");
        assert!(search(&root, "-e", false).unwrap().places.is_empty());
        let part = &search(&root, "needle", false).unwrap().places[0].text;
        assert!(part.contains("needle") && part.chars().count() <= SHOWN + 2, "{part}");
        assert_eq!(at(&search(&root, "her", true).unwrap()), [""; 0]);

        write(&root, &[("many.txt", &"again\n".repeat(PLACES + 5))]);
        let many = search(&root, "again", false).unwrap();
        assert!(many.more && many.places.len() == PLACES);
    }

    #[test]
    fn a_folder_without_git_is_looked_through_too() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &[("a/one.py", "def go():\n    pass\n"), ("node_modules/x.py", "def other(): pass")]);
        assert_eq!(find(dir.path(), "py").unwrap().names, ["a/one.py"]);
        assert_eq!(at(&declared(dir.path(), "b.py", "go").unwrap().found), ["a/one.py:1"]);
        assert!(list(dir.path(), "a").unwrap().entries.iter().all(|e| !e.ignored));
    }

    #[test]
    fn a_declaration_is_found_by_what_it_looks_like() {
        let (_dir, root) = project();
        write(&root, &[
            ("a.ts", "import { go } from './b';\ngo(() => {\n  return go(1, {\n});\nconst gone = 1;\nx.go = 2;"),
            ("b.ts", "export async function go(n: number) {\n}\nclass Car {\n  private async start(at = 1): Promise<void> {\n  }\n  readonly stop = async (a) => a;\n  $end() {\n  }\n}\n"),
            ("c.tsx", "export const go = 1;\n"),
            ("a.rs", "pub(crate) fn go() {}\nlet go = 1;\nmacro_rules! go { }\npub static mut CAR: u8 = 1;\n"),
            ("a.go", "func (c *Car) Go(a int) {\nfunc Go[T any]() {\ntype Car struct {\n"),
            ("A.java", "  public static List<String> go(int a,\n    return go(a,\n  go(1);\nclass Car {\n"),
            ("a.kt", "fun Car.go() = 1\n"),
            ("a.c", "static int go(void)\nint go(void);\n  go(1)\n#define CAR 1\n"),
            ("a.css", ".car {\n.car, .bus {\n.car-door {\n.x { color: car; }\n.car:hover { color: red; }\n"),
            ("a.py", "class Car:\n    def go(self):\ngo = 1\nif go == 1:\n"),
            ("a.sh", "go() {\n  go\nCAR=1\n"),
            ("a.md", "# How to go\ngo\n"),
        ]);
        let found = |path: &str, name: &str| { let d = declared(&root, path, name).unwrap(); assert!(d.known); at(&d.found) };
        assert_eq!(found("a.ts", "go"), ["b.ts:1", "c.tsx:1"]);
        assert_eq!(found("a.ts", "start"), ["b.ts:4"]);
        assert_eq!(found("a.ts", "stop"), ["b.ts:6"]);
        assert_eq!(found("a.ts", "$end"), ["b.ts:7"]);
        assert_eq!(found("a.ts", "Car"), ["b.ts:3"]);
        assert_eq!(found("x/y.rs", "go"), ["a.rs:1", "a.rs:3"]);
        assert_eq!(found("y.rs", "CAR"), ["a.rs:4"]);
        assert_eq!(found("b.go", "Go"), ["a.go:1", "a.go:2"]);
        assert_eq!(found("b.go", "Car"), ["a.go:3"]);
        assert_eq!(found("b.java", "go"), ["A.java:1", "a.kt:1"]);
        assert_eq!(found("b.h", "go"), ["a.c:1"]);
        assert_eq!(found("b.h", "CAR"), ["a.c:4"]);
        assert_eq!(found("b.scss", "car"), ["a.css:1", "a.css:2", "a.css:5"]);
        assert_eq!(found("b.py", "go"), ["a.py:2", "a.py:3"]);
        assert_eq!(found("b.sh", "go"), ["a.sh:1"]);
        assert_eq!(found("b.sh", "CAR"), ["a.sh:3"]);
        assert_eq!(found("b.md", "go"), ["a.md:1"]);
        assert!(found("a.ts", "nothing").is_empty());

        // One of a kind that is not known gets every place the name is in.
        write(&root, &[("a.zig", "const go = 1;")]);
        let zig = declared(&root, "a.zig", "gone").unwrap();
        assert!(!zig.known && at(&zig.found) == ["a.ts:5"]);
        for no in ["", "a b", ".*", "a("] {
            assert!(declared(&root, "a.ts", no).is_err(), "{no}");
        }
    }

    /// `cargo test -p cowork-core --lib -- --ignored --nocapture a_large_repository`
    #[test]
    #[ignore = "makes 60 000 files, and is for reading how long each answer takes"]
    fn a_large_repository() {
        let (_dir, root) = project();
        for d in 0..600 {
            let at = root.join(format!("packages/part-{}/src/area-{d}", d % 40));
            std::fs::create_dir_all(&at).unwrap();
            for f in 0..100 {
                std::fs::write(at.join(format!("file-{f}.ts")), format!("export function made{d}x{f}(n: number) {{\n  return n;\n}}\n").repeat(20)).unwrap();
            }
        }
        git(&root, &["add", "-A"]).unwrap();
        git(&root, &["-c", "user.name=a", "-c", "user.email=a@example.com", "commit", "-qm", "all"]).unwrap();
        let took = |what: &str, does: &dyn Fn() -> usize| { let at = Instant::now(); let n = does(); println!("{what}: {n}, {:?}", at.elapsed()); };
        for _ in 0..2 {
            took("a folder", &|| list(&root, "packages").unwrap().entries.len());
            took("a file", &|| super::super::files::read(&root, "packages/part-1/src/area-1/file-1.ts", None).unwrap().text.unwrap().len());
            took("names", &|| find(&root, "file-42.ts").unwrap().names.len());
            took("a text", &|| search(&root, "made599x99", false).unwrap().places.len());
            took("a declaration", &|| declared(&root, "a.ts", "made599x99").unwrap().found.places.len());
        }
    }

    /// git takes these, finds nothing, and does not say why.
    #[test]
    fn no_pattern_has_what_posix_has_not() {
        for (ends, patterns) in LANGUAGES {
            for p in *patterns {
                let p = pattern(p, "x");
                assert!(!p.contains('\\') && !p.contains("NAME"), "{ends:?}: {p}");
            }
        }
    }
}
