//! Several machines on one server. The server is [`super::fake`], or the real one of
//! `cloud/` where `COWORK_SYNC_TEST_URL` and `COWORK_SYNC_TEST_TOKEN` say where it runs.

use super::fake::Fake;
use super::http::{Http, Where};
use super::*;
use std::sync::atomic::Ordering;

struct Desk {
    dir: tempfile::TempDir,
    member: Member,
}

impl Desk {
    fn first(server: &dyn Server, name: &str) -> (Desk, Door) {
        let dir = tempfile::tempdir().unwrap();
        let (member, door) = Member::create(dir.path(), server, name).unwrap();
        (Desk { dir, member }, door)
    }

    fn next(server: &dyn Server, door: &Door, name: &str) -> Desk {
        let dir = tempfile::tempdir().unwrap();
        let member = Member::join(dir.path(), server, door, name).unwrap();
        Desk { dir, member }
    }

    fn put(&self, path: &str, text: &str) -> &Desk {
        let at = self.dir.path().join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
        self
    }

    fn get(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.dir.path().join(path)).ok()
    }

    fn del(&self, path: &str) {
        std::fs::remove_file(self.dir.path().join(path)).unwrap();
    }

    fn sync(&mut self, server: &dyn Server) -> Moved {
        self.member.exchange(server, &BTreeSet::new()).unwrap()
    }

    fn all(&self) -> BTreeMap<String, String> {
        files::scan(self.dir.path()).unwrap().texts
    }
}

fn real() -> Option<Http> {
    let of = |name: &str| std::env::var(name).ok();
    Some(Http::new(Where { url: of("COWORK_SYNC_TEST_URL")?, token: of("COWORK_SYNC_TEST_TOKEN")? }))
}

/// Against both servers, where there are two.
fn on_each(test: impl Fn(&dyn Server)) {
    test(&Fake::default());
    if let Some(server) = real() {
        test(&server);
    }
}

fn two(server: &dyn Server) -> (Desk, Desk) {
    let (mut a, _) = Desk::first(server, "desktop");
    a.put("shop/workspace.json", "{\"id\":\"shop\",\"name\":\"Shop\"}").put("shop/Facts.md", "- one\n");
    a.member.choose("shop", true).unwrap();
    a.sync(server);
    let code = a.member.code(server).unwrap();
    let mut b = Desk::next(server, &code, "laptop");
    b.sync(server);
    a.sync(server);
    (a, b)
}

#[test]
fn a_second_machine_gets_everything_and_both_go_on() {
    on_each(|server| {
        let (mut a, mut b) = two(server);
        assert_eq!(a.all(), b.all());
        assert_eq!(b.get("shop/Facts.md").as_deref(), Some("- one\n"));
        assert!(b.member.chosen().contains("shop"), "what comes, travels on");
        for m in [&a, &b] {
            let names: Vec<_> = m.member.machines().values().map(|m| m.name.as_str()).collect::<BTreeSet<_>>().into_iter().collect();
            assert_eq!(names, ["desktop", "laptop"]);
        }

        b.put("shop/Sessions/2026-12/28 a.md", "# A\n");
        b.del("shop/Facts.md");
        assert_eq!(b.sync(server).sent, 2);
        let got = a.sync(server);
        assert_eq!(got.received.len(), 2);
        assert!(a.member.pending());
        a.member.taken_in().unwrap();
        assert_eq!(a.get("shop/Facts.md"), None, "deleted there");
        assert_eq!(a.all(), b.all());
        for m in [&mut a, &mut b] {
            assert_eq!(m.sync(server), Moved::default(), "and then there is quiet");
        }
        assert!(!Member::load(a.dir.path()).unwrap().unwrap().pending());
    });
}

#[test]
fn more_records_than_one_answer_holds() {
    on_each(|server| {
        let (mut a, mut b) = two(server);
        for i in 0..230 {
            a.put(&format!("shop/Sessions/2026-12/{i:03}.md"), &format!("note {i}\n"));
        }
        a.put("shop/Sessions/2026-12/large.md", &"long line\n".repeat(90_000)).put("shop/Sessions/2026-12/too large.md", &"x".repeat(files::LARGEST + 1));
        let sent = a.sync(server);
        assert_eq!((sent.sent, sent.odd.len()), (231, 1));
        b.sync(server);
        assert_eq!(a.all(), b.all());
    });
}

#[test]
fn both_changed_the_same_things_apart() {
    on_each(|server| {
        let (mut a, mut b) = two(server);
        a.put("shop/Sessions/x.md", "first\n").put("shop/workspace.json", "{\"id\":\"shop\",\"name\":\"Shop\",\"color\":\"red\"}");
        a.sync(server);
        b.sync(server);

        a.put("shop/Facts.md", "- one\n- a's\n").put("shop/Sessions/x.md", "a's version\n").put("shop/workspace.json", "{\"id\":\"shop\",\"name\":\"Store\",\"color\":\"red\"}");
        b.put("shop/Facts.md", "- one\n- b's\n").put("shop/Sessions/x.md", "b's version\n").put("shop/workspace.json", "{\"id\":\"shop\",\"name\":\"Shop\",\"color\":\"blue\"}");
        a.sync(server);
        b.sync(server);
        a.sync(server);
        assert_eq!(a.all(), b.all());
        let facts = a.get("shop/Facts.md").unwrap();
        assert!(["- one", "- a's", "- b's"].iter().all(|l| facts.lines().filter(|x| x == l).count() == 1), "{facts}");
        assert_eq!(a.get("shop/Sessions/x.md").as_deref(), Some("a's version\n"));
        assert_eq!(a.get("shop/Sessions/x (2).md").as_deref(), Some("b's version\n"), "both are kept");
        assert!(merge::same_json(&a.get("shop/workspace.json").unwrap(), "{\"id\":\"shop\",\"name\":\"Store\",\"color\":\"blue\"}"));

        // Deleted on one and changed on the other: it stays, whoever comes first.
        a.del("shop/Sessions/x.md");
        b.put("shop/Sessions/x.md", "better\n");
        a.sync(server);
        b.sync(server);
        a.sync(server);
        assert_eq!((a.get("shop/Sessions/x.md").as_deref(), a.all() == b.all()), (Some("better\n"), true));
        a.del("shop/Sessions/x.md");
        b.put("shop/Sessions/x.md", "best\n");
        b.sync(server);
        a.sync(server);
        b.sync(server);
        assert_eq!((a.get("shop/Sessions/x.md").as_deref(), a.all() == b.all()), (Some("best\n"), true));
    });
}

/// Three machines, each doing something at random between rounds in a random order.
#[test]
fn whatever_the_order_they_agree_in_the_end_and_lose_no_line() {
    let server = Fake::default();
    for seed in 1..13u64 {
        let mut n = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut dice = |of: u64| { n ^= n << 13; n ^= n >> 7; n ^= n << 17; n % of };
        let (a, b) = two(&server);
        let code = a.member.code(&server).unwrap();
        let mut all = [a, b, Desk::next(&server, &code, "third")];
        all[2].sync(&server);
        let mut said = Vec::new();
        for step in 0..40 {
            let m = &mut all[dice(3) as usize];
            match dice(5) {
                0 | 1 => { m.sync(&server); }
                2 => {
                    let line = format!("- fact {step}");
                    let was = m.get("shop/Facts.md").unwrap_or_default();
                    m.put("shop/Facts.md", &if dice(2) == 0 { format!("{was}{line}\n") } else { format!("{line}\n{was}") });
                    said.push(line);
                }
                3 => { m.put(&format!("shop/Sessions/{}.md", dice(3)), &format!("text {step}\n")); }
                _ => {
                    let path = format!("shop/Sessions/{}.md", dice(3));
                    if m.get(&path).is_some() { m.del(&path); }
                }
            }
        }
        for _ in 0..2 {
            for m in &mut all { m.sync(&server); }
        }
        assert_eq!(all[0].all(), all[1].all(), "seed {seed}");
        assert_eq!(all[1].all(), all[2].all(), "seed {seed}");
        let facts = all[0].get("shop/Facts.md").unwrap();
        for line in &said {
            assert_eq!(facts.lines().filter(|l| l == line).count(), 1, "seed {seed}: {line} in\n{facts}");
        }
        for m in &mut all {
            assert_eq!(m.sync(&server), Moved::default(), "seed {seed}");
        }
    }
}

#[test]
fn only_a_chosen_project_leaves_and_it_can_be_taken_back() {
    on_each(|server| {
        let (mut a, mut b) = two(server);
        let off: BTreeSet<String> = ["Secret".to_string()].into();
        let lesson = |of: &str| format!("- 2026-12-28 | {of} | low | c | what | avoid\n");
        a.put("hidden/workspace.json", "{\"id\":\"hidden\"}").put("hidden/Facts.md", "- private\n")
            .put("Diaries/r/2026-12.md", &format!("# 2026-12\n\n{}{}", lesson("Secret"), lesson("Shop")));
        a.member.exchange(server, &off).unwrap();
        b.sync(server);
        assert_eq!(b.get("hidden/Facts.md"), None);
        assert_eq!(b.get("Diaries/r/2026-12.md"), Some(format!("# 2026-12\n\n{}", lesson("Shop"))));
        // The line that stays is not lost when the other machine writes to the file.
        b.put("Diaries/r/2026-12.md", &format!("# 2026-12\n\n{}{}", lesson("Shop"), lesson("Laptop")));
        b.sync(server);
        a.member.exchange(server, &off).unwrap();
        assert_eq!(a.get("Diaries/r/2026-12.md").unwrap().lines().count(), 5);

        b.member.choose("shop", false).unwrap();
        // What the other one writes before it hears of it does not turn it on again.
        a.put("shop/Facts.md", "- one\n- late\n");
        a.member.exchange(server, &off).unwrap();
        b.sync(server);
        a.member.exchange(server, &off).unwrap();
        assert!(!a.member.chosen().contains("shop") && !b.member.chosen().contains("shop"));
        assert_eq!(a.get("shop/Facts.md").as_deref(), Some("- one\n- late\n"), "each keeps its own");
        assert_eq!(b.get("shop/Facts.md").as_deref(), Some("- one\n"));

        a.member.choose("shop", true).unwrap();
        a.member.exchange(server, &off).unwrap();
        b.sync(server);
        assert_eq!(b.get("shop/Facts.md").as_deref(), Some("- one\n- late\n"));
        assert!(b.member.chosen().contains("shop"), "and it is back on both");
    });
}

#[test]
fn a_removed_machine_hears_nothing_new_and_the_rest_go_on() {
    on_each(|server| {
        let (mut a, mut b) = two(server);
        let mut c = Desk::next(server, &a.member.code(server).unwrap(), "lost");
        c.sync(server);
        let lost = c.member.me().to_string();
        // It joined after the last round of the one that removes it.
        a.member.remove(server, &lost).unwrap();
        a.put("shop/Facts.md", "- one\n- new\n");
        a.sync(server);
        b.sync(server);
        assert_eq!(b.get("shop/Facts.md").as_deref(), Some("- one\n- new\n"), "with the new key");
        assert!(!b.member.machines().contains_key(&lost));
        c.put("shop/Facts.md", "- one\n- from the lost one\n");
        assert_eq!(c.member.exchange(server, &BTreeSet::new()), Err(Refusal::Out));
        assert_eq!(c.member.state.vault.epoch() + 1, b.member.state.vault.epoch());
        b.put("shop/Facts.md", "- one\n- new\n- b\n");
        b.sync(server);
        a.sync(server);
        assert_eq!(a.all(), b.all());
        let me = a.member.me().to_string();
        assert!(a.member.remove(server, &me).is_err());
    });
}

#[test]
fn a_code_is_for_one_machine_and_the_recovery_key_for_whoever_lost_all() {
    on_each(|server| {
        let (mut a, recovery) = Desk::first(server, "desktop");
        a.member.set_every(true).unwrap();
        a.put("plans.json", "[]");
        a.sync(server);
        let code = a.member.code(server).unwrap();
        let mut b = Desk::next(server, &code, "laptop");
        b.sync(server);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Member::join(dir.path(), server, &code, "again").err(), Some(Refusal::NoDoor), "it was used");
        assert!(!dir.path().join(DIR).exists(), "and nothing is left behind");
        assert_eq!(Member::join(dir.path(), server, &Door::fresh(), "guess").err(), Some(Refusal::NoDoor));

        // It opens after a machine was removed as well, with the new key behind it.
        let gone = b.member.me().to_string();
        a.member.remove(server, &gone).unwrap();
        a.put("plans.json", "[1]");
        a.sync(server);
        let mut back = Desk::next(server, &Door::read(&recovery.to_string()).unwrap(), "new");
        back.member.set_every(true).unwrap();
        back.sync(server);
        assert_eq!(back.get("plans.json").as_deref(), Some("[1]"));

        let other = back.member.new_recovery(server).unwrap();
        back.sync(server);
        a.sync(server);
        assert_eq!(Member::join(dir.path(), server, &recovery, "old key").err(), Some(Refusal::NoDoor));
        assert!(Member::join(dir.path(), server, &other, "new key").is_ok());

        a.member.erase(server).unwrap();
        assert_eq!(back.member.exchange(server, &BTreeSet::new()), Err(Refusal::Out));
        assert_eq!(back.get("plans.json").as_deref(), Some("[1]"), "the files stay");
    });
}

#[test]
fn nothing_readable_leaves_the_machine() {
    let server = Fake::default();
    let (a, _) = two(&server);
    let mut a = a;
    a.put("shop/Sessions/2026-12/Renaming invoices.md", "The customer is Umbrella\n").put("device.key", "PRIVATE").put("workspaces.json", "{\"path\":\"/home/me\"}");
    a.sync(&server);
    let heard = server.heard.lock().unwrap().clone();
    for word in ["shop", "Shop", "Facts", "one", "invoices", "Umbrella", "PRIVATE", "/home/me", "desktop", "laptop"] {
        assert!(!heard.contains(word), "{word} was sent");
    }
    let state = &a.member.state;
    for key in [text(&state.box_key), text(&state.token), text(&state.vault)] {
        assert!(!heard.contains(key.trim_matches('"')));
    }
}

#[test]
fn a_server_that_is_not_honest_changes_nothing() {
    let server = Fake::default();
    let (mut a, mut b) = two(&server);
    let vault = a.member.state.vault.id.clone();
    let facts = a.member.state.vault.record("shop/Facts.md");
    let old = std::sync::Mutex::new(None);
    server.tamper(&vault, |r| *old.lock().unwrap() = r.iter().find(|r| r.id == facts).cloned());
    a.put("shop/Facts.md", "- one\n- two\n");
    a.sync(&server);
    b.sync(&server);
    // What it said before, as if it were new.
    a.put("shop/Facts.md", "- one\n- two\n- three\n");
    a.sync(&server);
    let old = old.into_inner().unwrap().unwrap();
    server.tamper(&vault, |r| { let at = r.iter_mut().find(|r| r.id == facts).unwrap(); *at = Record { version: at.version, ..old.clone() }; });
    b.sync(&server);
    assert_eq!(b.get("shop/Facts.md").as_deref(), Some("- one\n- two\n"), "an old text under a new number is not read");
    server.tamper(&vault, |r| *r.iter_mut().find(|r| r.id == facts).unwrap() = old);
    b.member.state.cursor = 0;
    let why = b.member.exchange(&server, &BTreeSet::new()).unwrap_err().to_string();
    assert!(why.contains("older version"), "{why}");
    assert_eq!(b.get("shop/Facts.md").as_deref(), Some("- one\n- two\n"));
}

use super::wire::Record;

#[test]
fn a_round_that_was_cut_short_is_finished_by_the_next() {
    let server = Fake::default();
    let (mut a, mut b) = two(&server);
    a.put("shop/Facts.md", "- one\n- two\n").put("shop/Sessions/n.md", "a note\n");
    a.sync(&server);
    // It wrote the files and died before it knew that it had.
    let before = b.member.state.clone();
    b.sync(&server);
    b.member.state = before;
    b.member.save().unwrap();
    b.sync(&server);
    a.sync(&server);
    assert_eq!(a.all(), b.all());
    assert_eq!(b.all().keys().filter(|k| k.contains("Sessions")).count(), 1, "and made no second copy");
    // The server took it and the answer was lost.
    let before = b.member.state.clone();
    b.put("shop/Facts.md", "- one\n- two\n- three\n");
    b.sync(&server);
    b.member.state = before;
    b.sync(&server);
    a.sync(&server);
    assert_eq!(a.get("shop/Facts.md").as_deref(), Some("- one\n- two\n- three\n"));
}

#[test]
fn nothing_is_deleted_elsewhere_for_a_disk_that_was_emptied() {
    let server = Fake::default();
    let (mut a, mut b) = two(&server);
    b.del("shop/Facts.md");
    b.del("shop/workspace.json");
    assert!(b.member.exchange(&server, &BTreeSet::new()).unwrap_err().to_string().contains("gone from this machine"));
    a.sync(&server);
    assert!(a.get("shop/Facts.md").is_some());
}

#[test]
fn without_a_network_nothing_is_lost() {
    let server = Fake::default();
    let (mut a, mut b) = two(&server);
    server.down.store(true, Ordering::SeqCst);
    a.put("shop/Facts.md", "- one\n- offline\n");
    assert!(matches!(a.member.exchange(&server, &BTreeSet::new()), Err(Refusal::Unreachable(_))));
    server.down.store(false, Ordering::SeqCst);
    a.sync(&server);
    b.sync(&server);
    assert_eq!(b.get("shop/Facts.md").as_deref(), Some("- one\n- offline\n"));
    let asked = server.asked.load(Ordering::SeqCst);
    b.sync(&server);
    assert_eq!(server.asked.load(Ordering::SeqCst), asked + 1, "a round with nothing new is one request");
}

#[test]
fn the_keys_are_for_the_person_only() {
    use std::os::unix::fs::PermissionsExt;
    let (a, _) = two(&Fake::default());
    let mode = std::fs::metadata(a.dir.path().join(DIR)).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    assert_eq!(files::kind(".sync/state.json"), None);
    assert!(!crate::sync::manifest::gitignore().contains(".sync"), "and the git sync does not take them");
}
