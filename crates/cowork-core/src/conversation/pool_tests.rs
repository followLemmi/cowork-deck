//! Sessions with a pool, with the scripts of [`super::spawn_tests`] in place of agents.

use super::spawn_tests::{asked, read, two};
use super::tests::{open, rest, until, Deck};
use super::*;
use crate::work::pool::Stage;
use crate::work::rules::{Rules, Say};
use serde_json::json;

fn session(deck: &Deck, text: &str) -> Arc<Conversation> {
    let listed = deck.all.start_session(Some("a".into()), text.into(), None).unwrap();
    deck.all.get(&listed.session).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_is_led_by_the_model_chosen_for_it() {
    let (deck, _kept) = two();
    let led = |c: &Conversation| { let st = lock(&c.state); c.head(&st).led_by };
    let last = || read(&deck, "agent.args").lines().last().unwrap().to_string();
    assert_eq!(deck.all.leader(Some("a")).unwrap().as_deref(), Some("opus"));
    let begun = deck.all.start_session(Some("a".into()), "hello".into(), Some("sonnet".into())).unwrap();
    let c = deck.all.get(&begun.session).unwrap();
    rest(&c).await;
    assert!(last().contains("--model sonnet"), "{}", last());
    assert_eq!(led(&c).as_deref(), Some("sonnet"));

    // The process that is there is told, and keeps what was said.
    let started = || read(&deck, "agent.args").lines().count();
    let before = started();
    c.choose_model("haiku").unwrap();
    for _ in 0..200 {
        if !read(&deck, "agent.model").is_empty() { break; }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(read(&deck, "agent.model").contains(r#""model":"haiku""#));
    assert_eq!((led(&c).as_deref(), started()), (Some("haiku"), before));

    // One there is none of is said, and is not kept for the next process either.
    c.choose_model("none-such").unwrap();
    until(&c, "why not", |_, all| all.iter().any(|i| i.contains("It keeps the model it had"))).await;
    assert_eq!(led(&c).as_deref(), Some("haiku"));
    assert!(c.choose_model("--dangerous").is_err());

    // The others keep what Settings has for them.
    call(&c, "add_tasks", json!({ "tasks": [{ "title": "One", "brief": "do one" }] })).unwrap();
    rest(&child(&deck, &c, 1)).await;
    assert!(read(&deck, "agent.args").lines().any(|l| l.contains("--model sonnet") && !l.contains("You are the orchestrator")));
    assert_eq!(deck.all.leader(Some("a")).unwrap().as_deref(), Some("opus"));
}

/// As its agent would call it.
fn call(c: &Arc<Conversation>, tool: &str, input: Value) -> Result<Value, String> {
    c.use_pool(tool, &input).expect("it is a tool of the pool")
}

fn stage(deck: &Deck, c: &Conversation, n: u32) -> Stage {
    deck.all.shared.pools.get(&c.session()).unwrap().task(n).unwrap().stage
}

fn child(deck: &Deck, c: &Conversation, n: u32) -> Arc<Conversation> {
    let pool = deck.all.shared.pools.get(&c.session()).unwrap();
    deck.all.get(pool.task(n).unwrap().session.as_ref().expect("it was started")).unwrap()
}

/// Until its last words are about that, with nothing going on.
async fn told(c: &Conversation, what: &str) {
    until(c, what, |h, all| !h.busy && all.iter().any(|i| i.starts_with("> ") && i.contains(what))).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn clear_tasks_start_by_themselves_and_the_session_hears_how_they_end() {
    let (deck, _kept) = two();
    let c = session(&deck, "hello");
    rest(&c).await;
    let args = read(&deck, "agent.args");
    assert!(args.contains("You are the orchestrator") && args.contains("tools"), "{args}");
    let added = call(&c, "add_tasks", json!({ "tasks": [
        { "title": "One", "brief": "do one" }, { "title": "Two", "brief": "do two", "after": [1] }, { "title": "Mine", "brief": "small", "own": true },
    ] })).unwrap();
    assert_eq!(added["added"], json!([1, 2, 3]));
    assert_eq!((stage(&deck, &c, 1), stage(&deck, &c, 2), stage(&deck, &c, 3)), (Stage::Started, Stage::Ready, Stage::Started));
    let one = child(&deck, &c, 1);
    assert!(rest(&one).await[0].contains("Finish it with a pull request"));
    told(&c, "Task 1 has stopped (finished)").await;
    assert!(read(&deck, "agent.told").contains("the answer is 42"));

    // The next one waits for the work and not for the agent.
    assert_eq!(stage(&deck, &c, 2), Stage::Ready);
    let report = json!({ "n": 1, "changed": "It is there.", "checked": "The tests pass." });
    call(&c, "report_task", report).unwrap();
    assert_eq!((stage(&deck, &c, 1), stage(&deck, &c, 2)), (Stage::Done, Stage::Started));
    deck.all.accept_task(&c.session(), 1).unwrap();
    assert!(deck.all.accept_task(&c.session(), 2).is_err());
    let shown = serde_json::to_value(deck.all.pool(&c.session()).unwrap()).unwrap();
    assert_eq!((&shown["tasks"][0]["accepted"], &shown["tasks"][0]["stage"]), (&json!(true), &json!("done")));
    assert!(shown["tasks"][0]["copy"].is_string(), "{shown}");

    // It is a record, and there without the agent and the daemon.
    rest(&child(&deck, &c, 2)).await;
    let (again, _) = open(deck.dir.path());
    assert_eq!(again.shared.pools.get(&c.session()).unwrap().tasks.len(), 3);
    assert!(lock(&again.get(&c.session()).unwrap().state).meta.pool);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_holds_its_task_and_the_answer_goes_to_who_asked() {
    let (deck, _kept) = two();
    let c = session(&deck, "hello");
    rest(&c).await;
    let id = c.session();
    call(&c, "add_tasks", json!({ "tasks": [{ "title": "Mine", "brief": "b", "own": true }, { "title": "One", "brief": "b", "after": [1] }] })).unwrap();
    call(&c, "ask_person", json!({ "text": "Red or blue?", "task": 2 })).unwrap();
    call(&c, "report_task", json!({ "n": 1, "changed": "x", "checked": "y" })).unwrap();
    assert_eq!(stage(&deck, &c, 2), Stage::Ready, "the question holds it");
    assert!(deck.all.answer_question(&id, 1, None).is_err(), "there is nothing to agree with");
    deck.all.answer_question(&id, 1, Some("Blue")).unwrap();
    assert_eq!(stage(&deck, &c, 2), Stage::Started);
    told(&c, "My answer to question 1, “Red or blue?”: Blue").await;

    // The task's own agent asks about its own task, whatever it says, and has no other tool.
    let one = child(&deck, &c, 2);
    rest(&one).await;
    assert!(call(&one, "add_tasks", json!({ "tasks": [{ "title": "T", "brief": "b" }] })).is_err());
    call(&one, "ask_person", json!({ "text": "Keep the old name?", "task": 1, "chose": "Keep it", "dear": true })).unwrap();
    assert_eq!(deck.all.shared.pools.get(&id).unwrap().questions[1].task, Some(2));
    deck.all.answer_question(&id, 2, None).unwrap();
    told(&one, "Keep the old name?”: Keep it").await;

    // A yes to what is cheap to change wakes nobody.
    let before = rest(&one).await.len();
    call(&one, "ask_person", json!({ "text": "Tabs?", "chose": "Yes" })).unwrap();
    deck.all.answer_question(&id, 3, None).unwrap();
    assert_eq!(rest(&one).await.len(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_changes_the_project_and_asks_only_what_its_rules_ask() {
    let (deck, _kept) = two();
    deck.all.save_rules("a", Rules { push: Say::Allow, merge: Say::Allow, ..Rules::default() }).unwrap();
    let c = session(&deck, "push");
    assert_eq!(rest(&c).await.last().unwrap(), "straight");
    assert_eq!(lock(&c.state).said.as_ref().unwrap().mode, Mode::Edits);
    let may = |tool: &str, input: Value| { let st = lock(&c.state); c.may(&st, tool, &input) };
    assert_eq!(may("Write", json!({ "file_path": "a.txt" })), Verdict::Yes);
    assert_eq!(may("mcp__cowork__ask_person", json!({})), Verdict::Yes);
    deck.all.save_rules("a", Rules::default()).unwrap();
    c.send("push".into(), false).unwrap();
    assert_eq!(asked(&c).await.input["command"], "git push");

    // Rules that let it go ahead answer what is asked already.
    deck.all.save_rules("a", Rules { database: Say::Allow, ..Rules::default() }).unwrap();
    assert_eq!(lock(&c.state).asks.len(), 1);
    deck.all.save_rules("a", Rules { trusted: true, ..Rules::default() }).unwrap();
    assert!(lock(&c.state).asks.is_empty());
    rest(&c).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_dear_to_change_is_not_merged_before_the_answer() {
    let (deck, _kept) = two();
    deck.all.save_rules("a", Rules { merge: Say::Allow, ..Rules::default() }).unwrap();
    let c = session(&deck, "hello");
    rest(&c).await;
    call(&c, "add_tasks", json!({ "tasks": [{ "title": "One", "brief": "b" }] })).unwrap();
    let one = child(&deck, &c, 1);
    rest(&one).await;
    let task = lock(&one.state).meta.work.as_ref().unwrap().task.clone();
    let pull = r#"[{"number":12,"url":"u","state":"OPEN","headRefOid":"h"}]"#;
    deck.all.watch_pulls(&|t, _| Ok(if t.id == task { pull.into() } else { "[]".into() }));
    let merge = json!({ "command": "gh pr merge 12 --merge" });
    let barred = |c: &Conversation, line: &Value| { let st = lock(&c.state); c.barred(&st, "Bash", line) };
    assert_eq!(barred(&c, &merge), None);
    call(&c, "ask_person", json!({ "text": "Drop the column?", "task": 1, "chose": "Yes", "dear": true })).unwrap();
    assert!(barred(&c, &merge).unwrap().contains("Drop the column?"));
    assert!(barred(&one, &merge).is_some());
    assert_eq!(barred(&c, &json!({ "command": "gh pr merge 112" })), None, "another one");
    deck.all.answer_question(&c.session(), 1, None).unwrap();
    assert_eq!(barred(&c, &merge), None);

    // Its agent has stopped, so the session is told how the checks went, and once.
    rest(&one).await;
    let with = |check: &str| pull.replace('}', &format!(r#","statusCheckRollup":[{{"__typename":"CheckRun","name":"ci",{check}}}]}}"#));
    for check in [r#""status":"IN_PROGRESS""#, r#""status":"COMPLETED","conclusion":"SUCCESS""#, r#""status":"COMPLETED","conclusion":"SUCCESS""#] {
        let now = with(check);
        deck.all.watch_pulls(&|_, _| Ok(now.clone()));
    }
    told(&c, "The checks of pull request #12, of task 1, have passed").await;
    assert_eq!(read(&deck, "agent.told").matches("The checks of pull request #12").count(), 1);

    // Merged, by whomever, it is done.
    let merged = pull.replace("OPEN", "MERGED");
    deck.all.watch_pulls(&|_, _| Ok(merged.clone()));
    assert_eq!(stage(&deck, &c, 1), Stage::Done);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_sessions_do_not_change_one_folder_at_the_same_time() {
    let (deck, _kept) = two();
    let (first, second) = (session(&deck, "hang"), session(&deck, "hang"));
    let write = json!({ "file_path": "a.txt" });
    let barred = |c: &Conversation| { let st = lock(&c.state); c.barred(&st, "Write", &write) };
    assert_eq!(barred(&first), None);
    assert!(barred(&second).unwrap().contains("add_tasks"));
    first.stop();
    rest(&first).await;
    // It is still writing something down, which is not to be at work.
    let (held, holds) = std::sync::mpsc::channel();
    let writing = std::thread::spawn(move || {
        let _st = lock(&first.state);
        held.send(()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(25));
    });
    holds.recv().unwrap();
    assert_eq!(barred(&second), None);
    writing.join().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_person_is_told_of_what_waits_for_them_and_of_the_end_and_not_of_each_agent() {
    use crate::model::SessionState::*;
    let (deck, _kept) = two();
    let c = session(&deck, "hello");
    rest(&c).await;
    let id = c.session();
    // With nothing given out it is a conversation like any other.
    assert_eq!(deck.all.news_of_pool(&id, Done), None);
    call(&c, "add_tasks", json!({ "tasks": [{ "title": "One", "brief": "b" }] })).unwrap();
    let one = child(&deck, &c, 1);
    rest(&one).await;
    told(&c, "Task 1 has stopped").await;
    assert_eq!(deck.all.news_of_pool(&one.session(), Done), Some(None));
    assert_eq!(deck.all.news_of_pool(&one.session(), WaitingInput), None, "a command to be allowed is told of");
    assert_eq!(deck.all.news_of_pool(&id, Done), Some(None), "the task is not done");
    call(&c, "ask_person", json!({ "text": "Which name?", "chose": "The old one" })).unwrap();
    assert_eq!(deck.all.news_of_pool(&id, WaitingInput), Some(None), "it goes on meanwhile");
    call(&one, "ask_person", json!({ "text": "Red or blue?" })).unwrap();
    assert_eq!(deck.all.news_of_pool(&id, WaitingInput), Some(Some("Red or blue?".into())));
    deck.all.answer_question(&id, 2, Some("Blue")).unwrap();
    rest(&one).await;
    call(&c, "report_task", json!({ "n": 1, "changed": "x", "checked": "y" })).unwrap();
    rest(&c).await;
    assert_eq!(deck.all.news_of_pool(&id, Done), Some(Some("Finished, 1 to look at".into())));
    deck.all.accept_task(&id, 1).unwrap();
    assert_eq!(deck.all.news_of_pool(&id, Done), None);
}

/// The working copy of a task, and its project.
fn copy_of(deck: &Deck, c: &Conversation) -> (crate::work::Copy, std::path::PathBuf) {
    let task = lock(&c.state).meta.work.as_ref().unwrap().task.clone();
    let copy = deck.all.shared.tasks.get(&task).unwrap().copy;
    let path = std::path::PathBuf::from(&copy.path);
    (copy, path)
}

async fn gone(path: &std::path::Path) {
    for _ in 0..200 {
        if !path.exists() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("{} is still there", path.display());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_working_copy_goes_when_its_work_is_merged_and_is_asked_about_when_it_holds_more() {
    use crate::work::copy::tests::{commit, run};
    let (deck, _kept) = two();
    let c = session(&deck, "hello");
    rest(&c).await;
    let id = c.session();
    call(&c, "add_tasks", json!({ "tasks": [{ "title": "One", "brief": "b" }, { "title": "Two", "brief": "b" }] })).unwrap();
    let (one, two) = (child(&deck, &c, 1), child(&deck, &c, 2));
    rest(&one).await;
    rest(&two).await;
    let done = |n: u32| call(&c, "report_task", json!({ "n": n, "changed": "x", "checked": "y" })).unwrap();
    let branches = |copy: &crate::work::Copy| run(std::path::Path::new(&copy.project), &["branch", "--format=%(refname:short)"]);

    // Its agent gave the branch another name, and what is on it is merged nowhere.
    let (copy, path) = copy_of(&deck, &one);
    run(&path, &["branch", "-m", "better"]);
    std::fs::write(path.join("new.txt"), "x").unwrap();
    commit(&path, "work");
    assert!(done(1)["note"].as_str().unwrap().contains("better"));
    let shown = serde_json::to_value(deck.all.pool(&id).unwrap()).unwrap();
    assert_eq!(shown["tasks"][0]["branch"], "better");
    deck.all.tidy_pools();
    assert!(path.exists(), "it may still be put right there");
    let base = copy.base.clone().unwrap();
    run(std::path::Path::new(&copy.project), &["update-ref", &base, "better"]);
    assert_eq!(done(1)["note"], Value::Null);
    gone(&path).await;
    deck.all.tidy_pools();
    assert!(!branches(&copy).contains("better"));

    // What is saved nowhere is not deleted unasked, and asked about once.
    let (_, path) = copy_of(&deck, &two);
    std::fs::write(path.join("draft.txt"), "x").unwrap();
    done(2);
    deck.all.tidy_pools();
    deck.all.tidy_pools();
    let asked = deck.all.shared.pools.get(&id).unwrap().questions;
    assert_eq!(asked.len(), 1);
    assert!(asked[0].copy && asked[0].text.contains("a change that is") && path.exists());
    let before = rest(&c).await.len();
    deck.all.answer_question(&id, 1, Some("Delete it")).unwrap();
    assert!(!path.exists());
    assert_eq!(rest(&c).await.len(), before, "that was the deck's own to do");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_names_itself_until_the_person_does() {
    let (deck, _kept) = two();
    let c = session(&deck, "Could you please put the prices right everywhere and then some");
    rest(&c).await;
    let title = || lock(&c.state).meta.title.clone();
    call(&c, "name_session", json!({ "title": " Prices\nput right " })).unwrap();
    assert_eq!(title(), "Prices put right");
    deck.all.rename(&c.session(), "Shop").unwrap();
    assert!(call(&c, "name_session", json!({ "title": "Prices" })).unwrap_err().contains("Shop"));
    assert_eq!(title(), "Shop");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_risky_change_is_not_merged_before_another_agent_has_read_it() {
    use crate::work::roles::Role;
    let (deck, _kept) = two();
    deck.all.save_rules("a", Rules { merge: Say::Allow, ..Rules::default() }).unwrap();
    let c = session(&deck, "hello");
    rest(&c).await;
    assert!(read(&deck, "agent.args").contains("opus"));
    call(&c, "add_tasks", json!({ "tasks": [{ "title": "One", "brief": "b" }] })).unwrap();
    let one = child(&deck, &c, 1);
    rest(&one).await;
    told(&c, "Task 1 has stopped").await;
    assert_eq!(lock(&one.state).meta.role, Some(Role::Code));
    let (_, path) = copy_of(&deck, &one);
    std::fs::create_dir_all(path.join("auth")).unwrap();
    std::fs::write(path.join("auth/login.js"), "x").unwrap();
    one.send("go on".into(), false).unwrap();
    rest(&one).await;
    told(&c, "have it reviewed before it is merged, since it touches sign-in").await;
    let branch = crate::work::copy::branch_now(&copy_of(&deck, &one).0).unwrap();
    let barred = |line: String| { let st = lock(&c.state); c.barred(&st, "Bash", &json!({ "command": line })) };
    assert!(barred(format!("gh pr merge {branch}")).unwrap().contains("`review`"));

    let add = |task: Value| call(&c, "add_tasks", json!({ "tasks": [task] }));
    assert!(add(json!({ "title": "R", "brief": "b", "role": "review" })).is_err(), "of what?");
    add(json!({ "title": "Read it", "brief": "Is it safe?", "role": "review", "of": 1 })).unwrap();
    let reader = child(&deck, &c, 2);
    rest(&reader).await;
    { let st = lock(&reader.state); assert!(st.meta.work.is_none() && st.meta.cwd.starts_with(path.to_str().unwrap())); }
    told(&c, "The review 2 of task 1 is over (finished)").await;
    assert_eq!(stage(&deck, &c, 2), Stage::Done);
    assert_eq!(barred(format!("gh pr merge {branch}")), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_does_not_work_out_goes_to_a_stronger_model_and_then_aside() {
    use crate::work::roles::Role;
    let (deck, _kept) = two();
    let c = session(&deck, "hello");
    rest(&c).await;
    call(&c, "add_tasks", json!({ "tasks": [{ "title": "One", "brief": "b" }] })).unwrap();
    let one = child(&deck, &c, 1);
    rest(&one).await;
    let failed = || call(&c, "task_failed", json!({ "n": 1, "tried": "this" })).unwrap()["next"].as_str().unwrap().to_string();
    assert!(call(&c, "task_failed", json!({ "n": 1 })).is_err());
    assert!(failed().contains("differently"));
    assert!(failed().contains("stronger"));
    { let st = lock(&one.state); assert!(st.child.is_none() && st.meta.role == Some(Role::Hard)); }
    one.send("again".into(), false).unwrap();
    rest(&one).await;
    assert!(failed().contains("ask_person"));
    assert_eq!(stage(&deck, &c, 1), Stage::Aside);
    assert!(call(&c, "task_failed", json!({ "n": 1, "tried": "x" })).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_limits_cut_off_goes_on_by_itself_and_nothing_new_starts_before() {
    for words in ["use it up", "go on for money"] {
        let (deck, _kept) = two();
        let c = session(&deck, "hello");
        rest(&c).await;
        let resets = chrono::Utc::now().timestamp() + 5;
        std::fs::write(deck.dir.path().join("resets"), resets.to_string()).unwrap();
        call(&c, "add_tasks", json!({ "tasks": [{ "title": "One", "brief": words }] })).unwrap();
        let one = child(&deck, &c, 1);
        let all = until(&one, "it waits", |h, all| !h.busy && all.iter().any(|i| i.contains("It goes on by itself then"))).await;
        assert!(!all.iter().any(|i| i.contains("Stopped.")), "{all:?}");
        assert_eq!(lock(&one.state).listed().until, Some(resets * 1000));

        // Another one waits as well, and says so, and the session hears of no end.
        call(&c, "add_tasks", json!({ "tasks": [{ "title": "Two", "brief": "b" }] })).unwrap();
        assert_eq!(stage(&deck, &c, 2), Stage::Ready);
        let shown = serde_json::to_value(deck.all.pool(&c.session()).unwrap()).unwrap();
        assert_eq!((&shown["tasks"][0]["until"], &shown["tasks"][1]["until"]), (&json!(resets * 1000), &json!(resets * 1000)));
        assert!(deck.all.machine().hold.is_some_and(|h| h.out));
        assert!(!read(&deck, "agent.told").contains("Task 1 has stopped"));

        until(&one, "it goes on", |h, all| !h.busy && all.iter().any(|i| i.contains("the answer is 42"))).await;
        told(&c, "Task 1 has stopped (finished)").await;
        for _ in 0..100 {
            if stage(&deck, &c, 2) == Stage::Started { break }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        rest(&child(&deck, &c, 2)).await;
        assert_eq!(lock(&one.state).meta.until, None);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_session_runs_is_listed_under_it_and_stopped_one_by_one() {
    use super::running::What;
    let (deck, _kept) = two();
    let c = session(&deck, "leave a server");
    rest(&c).await;
    let runs = || deck.all.running().unwrap().sessions.into_iter().find(|s| s.session == c.session()).map(|s| s.items).unwrap_or_default();
    // Until it is that, it is the one that starts it.
    for _ in 0..400 {
        if runs().iter().any(|i| i.name == "sleep 345") { break }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let now = runs();
    assert_eq!(now.iter().map(|i| i.what).collect::<Vec<_>>(), [What::Agent, What::Command], "{now:?}");
    assert_eq!(now[1].name, "sleep 345");
    assert!(now[0].memory > 0);
    assert!(deck.all.stop_running("nobody", Some(&now[1].id)).is_err(), "it is not theirs");
    deck.all.stop_running(&c.session(), Some(&now[1].id)).unwrap();
    assert_eq!(runs().len(), 1);
    assert!(deck.all.stop_running(&c.session(), Some(&now[1].id)).unwrap_err().message.contains("any more"));

    // All of it, and the session is there to go on.
    deck.all.stop_running(&c.session(), None).unwrap();
    assert_eq!(runs(), []);
    c.send("hello".into(), false).unwrap();
    rest(&c).await;
    assert_eq!(runs().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_is_seen_where_it_is_shown_after_its_file_is_gone() {
    let (deck, _kept) = two();
    let c = session(&deck, "draw it");
    let said = rest(&c).await;
    let path = deck.dir.path().join("look.gif").to_str().unwrap().to_string();
    let item = lock(&c.state).log.as_ref().unwrap().all().find(|i| matches!(&i.body, Body::Text { text } if text.contains("Here"))).unwrap().id;
    let get = |path: &str| deck.all.shown(&c.session(), item, path, 0).map(|s| serde_json::to_value(s).unwrap());
    // Kept beside the turn, so it may take a moment.
    for _ in 0..50 {
        if deck.dir.path().join("files").join(c.session()).join("shown").is_dir() { break }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    call(&c, "add_tasks", json!({ "tasks": [{ "title": "Mine", "brief": "b", "own": true }] })).unwrap();
    let report = |path: &str| call(&c, "report_task", json!({ "n": 1, "changed": "It is blue.", "checked": "Looked at.", "pictures": [{ "path": path, "about": "After" }] }));
    assert!(report("/no/such.png").is_err() && report("/etc/passwd").is_err());
    report(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(get(&path).unwrap(), json!({ "kind": "image/gif", "size": 3, "data": "R0lG" }), "{said:?}");
    assert!(get("/etc/hosts.gif").is_err(), "nothing said so");
    let picture = deck.all.shared.pools.get(&c.session()).unwrap().task(1).unwrap().report.clone().unwrap().pictures.remove(0);
    assert_eq!(picture.about, "After");
    assert_eq!(deck.all.picture(&picture.file.id, Some(&c.session())).unwrap(), "data:image/gif;base64,R0lG");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_that_has_an_issue_names_it_in_its_pull_request() {
    let (deck, _kept) = two();
    let c = session(&deck, "hello");
    rest(&c).await;
    let one = |issue: &str| json!({ "tasks": [{ "title": "One", "brief": "do one", "issue": issue }] });
    for bad in ["#12", "https://github.com/o/r/pull/12", "https://github.com/o/r/milestone/2"] {
        assert!(call(&c, "add_tasks", one(bad)).unwrap_err().contains("whole address"), "{bad}");
    }
    call(&c, "add_tasks", one("https://github.com/o/r/issues/12")).unwrap();
    let agent = child(&deck, &c, 1);
    assert!(rest(&agent).await[0].contains("Write `Closes o/r#12`"));
    let task = lock(&agent.state).meta.work.as_ref().unwrap().task.clone();
    let issue = deck.all.shared.tasks.get(&task).unwrap().issue.unwrap();
    assert_eq!((issue.id.as_str(), issue.url.as_deref()), ("12", Some("https://github.com/o/r/issues/12")));
    // In Jira it is the branch that names it.
    call(&c, "add_tasks", one("https://acme.atlassian.net/browse/SHOP-7")).unwrap();
    let said = rest(&child(&deck, &c, 2)).await[0].clone();
    assert!(said.contains("Put SHOP-7 in the branch's name") && !said.contains("Closes"), "{said}");
}
