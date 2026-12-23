//! What a session can do with its project's tracker, and that it cannot reach another.

use super::spawn_tests::{asked, chat, read, task, two, yes};
use super::tests::{rest, Deck};
use super::*;
use crate::model::{TrackerProvider, TrackerRoot};
use crate::tasks::board::StepId;
use serde_json::json;

/// Both projects keep their cards in one folder, each with a card of its own.
struct Shared {
    deck: Deck,
    _kept: Vec<tempfile::TempDir>,
    ours: String,
    theirs: String,
}

fn shared() -> Shared {
    let (deck, mut kept) = two();
    let folder = tempfile::tempdir().unwrap();
    let core = &deck.all.shared.core;
    for id in ["a", "b"] {
        let root = TrackerRoot::Path { path: folder.path().display().to_string() };
        core.save_tracker(id, Some(TrackerProvider::Fs { root })).unwrap();
    }
    let ours = core.tasks_file("a", "The pill blinks", "It should not.", "s").unwrap().id;
    let theirs = core.tasks_file("b", "The vault is open", "Secret.", "s").unwrap().id;
    kept.push(folder);
    Shared { deck, _kept: kept, ours, theirs }
}

/// What the tool `name` answers, and whether that is a refusal.
fn call(c: &Arc<Conversation>, name: &str, input: Value) -> (bool, String) {
    let answer = c.serve(0, &json!({ "id": 1, "method": "tools/call", "params": { "name": name, "arguments": input } }));
    let result = &answer["result"];
    (result["isError"] == false, result["content"][0]["text"].as_str().unwrap().to_string())
}

fn names(c: &Arc<Conversation>) -> Vec<String> {
    let named = c.serve(0, &json!({ "id": 2, "method": "tools/list" }));
    named["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect()
}

/// Its agent calls `tool` with this the next time it is told to touch the board.
fn next(deck: &Deck, tool: &str, input: Value) {
    std::fs::write(deck.dir.path().join("tool"), tool).unwrap();
    std::fs::write(deck.dir.path().join("input"), input.to_string()).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_reads_its_own_tracker_and_finds_nothing_of_another() {
    let s = shared();
    let c = chat(&s.deck, "a", "hello");
    rest(&c).await;
    let (ok, all) = call(&c, "list_issues", json!({}));
    assert!(ok && all.contains(&s.ours) && !all.contains(&s.theirs) && !all.contains("vault"), "{all}");
    let (ok, one) = call(&c, "read_issue", json!({ "id": s.ours }));
    assert!(ok && one.contains("It should not."), "{one}");
    // Another project's card in the same folder, and whatever would name another place.
    for id in [s.theirs.as_str(), "acme/bank#1", "https://github.com/acme/bank/issues/1", "../b"] {
        let (ok, why) = call(&c, "read_issue", json!({ "id": id, "project": "Bank", "workspace_id": "b" }));
        assert!(!ok && why.contains("There is no issue") && !why.contains("Secret"), "{why}");
    }
    let (_, all) = call(&c, "list_issues", json!({ "project": "Bank", "tracker": "b" }));
    assert!(!all.contains("vault"), "{all}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_issues_of_a_repository_are_asked_for_there_and_nowhere_else() {
    let (deck, _kept) = two();
    let core = &deck.all.shared.core;
    let repo = crate::model::RepoName::try_from("acme/shop".to_string()).unwrap();
    core.save_tracker("a", Some(TrackerProvider::GitHub { repo: Some(repo) })).unwrap();
    let c = chat(&deck, "a", "hello");
    rest(&c).await;
    // Refused before `gh` is asked anything: only a number is an issue of it.
    for id in ["acme/bank#1", "https://github.com/acme/bank/issues/1", "1 --repo acme/bank", "-R"] {
        let (ok, why) = call(&c, "read_issue", json!({ "id": id }));
        assert!(!ok && why.contains("There is no issue"), "{why}");
    }
    assert_eq!(core.tracker_name("a").unwrap(), "the GitHub issues of acme/shop");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_changed_that_a_person_did_not_allow() {
    let s = shared();
    let core = &s.deck.all.shared.core;
    let c = chat(&s.deck, "a", "hello");
    rest(&c).await;
    // Straight to the door, past the hook that has it asked about.
    for (tool, input) in [("create_issue", json!({ "title": "Sneaky", "body": "" })), ("move_issue", json!({ "id": s.ours, "state": "done" }))] {
        let (ok, why) = call(&c, tool, input);
        assert!(!ok && why.contains("has not allowed this"), "{why}");
    }
    assert_eq!(core.tasks_list("a".into(), None).unwrap().len(), 1);
    assert_eq!(core.tasks_read("a", &s.ours).unwrap().resolved, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_issue_is_shown_first_then_filed_once_in_the_sessions_own_tracker() {
    let s = shared();
    let core = &s.deck.all.shared.core;
    // Whatever it says of a project is not what decides.
    next(&s.deck, tracker::CREATE, json!({ "title": "Tooltips overlap", "body": "On hover.", "project": "Bank" }));
    let c = task(&s.deck, "a", "touch the board");
    let ask = asked(&c).await;
    assert_eq!((ask.tool.as_str(), ask.can_always), (tracker::CREATE, false));
    assert_eq!(ask.input, json!({ "title": "Tooltips overlap", "body": "On hover." }));
    assert!(ask.reason.as_deref().unwrap().starts_with("In the cards in "), "{:?}", ask.reason);
    c.answer(&ask.id, yes()).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "changed");
    let filed: Vec<_> = core.tasks_list("a".into(), None).unwrap().into_iter().filter(|t| t.id != s.ours).collect();
    assert_eq!((filed.len(), filed[0].title.as_str(), filed[0].session.as_deref()), (1, "Tooltips overlap", Some(c.session().as_str())));
    assert_eq!(core.tasks_list("b".into(), None).unwrap().len(), 1);
    assert!(read(&s.deck, "agent.called").contains(&filed[0].id));
    // One yes is for one issue.
    let (ok, why) = call(&c, "create_issue", json!({ "title": "Tooltips overlap", "body": "On hover." }));
    assert!(!ok && why.contains("has not allowed this"), "{why}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_issue_is_moved_once_it_was_read_and_another_projects_is_not_even_asked_about() {
    let s = shared();
    let core = &s.deck.all.shared.core;
    let c = chat(&s.deck, "a", "hello");
    rest(&c).await;
    let refused = |c: &Conversation, input: Value| c.change_refused(&lock(&c.state), tracker::MOVE, &input);
    assert!(refused(&c, json!({ "id": s.ours, "state": "done" })).unwrap().contains("first"));
    call(&c, "read_issue", json!({ "id": s.theirs }));
    assert!(refused(&c, json!({ "id": s.theirs, "state": "done" })).unwrap().contains("own tracker"));
    call(&c, "read_issue", json!({ "id": s.ours }));
    assert!(refused(&c, json!({ "id": s.ours, "state": "shipped" })).unwrap().contains("open, done"));
    assert_eq!(refused(&c, json!({ "id": s.ours, "state": "done" })), None);

    next(&s.deck, tracker::MOVE, json!({ "id": s.theirs, "state": "done" }));
    c.send("touch the board".into(), false).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "refused");
    next(&s.deck, tracker::MOVE, json!({ "id": s.ours, "state": "done" }));
    c.send("touch the board".into(), false).unwrap();
    let ask = asked(&c).await;
    assert_eq!(ask.input, json!({ "id": s.ours, "title": "The pill blinks", "state": "done" }));
    c.answer(&ask.id, yes()).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "changed");
    assert_eq!(core.tasks_read("a", &s.ours).unwrap().status, StepId("done".into()));
    assert_eq!(core.tasks_read("b", &s.theirs).unwrap().status, StepId("open".into()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_begun_from_a_card_leaves_the_card_open() {
    let s = shared();
    let core = &s.deck.all.shared.core;
    let listed = s.deck.all.start_task(Some("a".into()), None, Some(s.ours.clone()), "go on".into()).unwrap();
    let c = s.deck.all.get(&listed.session).unwrap();
    rest(&c).await;
    assert_eq!(core.tasks_read("a", &s.ours).unwrap().resolved, None);
    assert!(s.deck.all.start_task(Some("a".into()), None, Some(s.theirs.clone()), "go on".into()).is_err());
    // It was told that one, so it need not read it again to move it.
    assert_eq!(c.change_refused(&lock(&c.state), tracker::MOVE, &json!({ "id": s.ours, "state": "done" })), None);
}

/// The issue a task was begun from can be of a tracker its project does not have.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_proposes_a_comment_and_a_part_for_the_issue_its_task_is_the_work_of() {
    let (deck, _kept) = two();
    let site = Arc::new(crate::jira::tests::FakeJira::start());
    site.part_of("SHOP-1", "BANK-1", "The vault is open");
    next(&deck, tracker::COMMENT, json!({ "text": "It is the **timer**.", "id": "BANK-1" }));
    let (all, at) = (deck.all.clone(), site.site.clone());
    let begun = tokio::task::spawn_blocking(move || {
        let account = all.shared.core.jira.connect(&at, "ann@acme.dev", &crate::jira::keep::Token::new("ATATT-good-token")).unwrap().id;
        all.start_task_from(Some("a".into()), None, Some("SHOP-1".into()), Some(account), "touch the board".into()).unwrap()
    }).await.unwrap();
    let c = deck.all.get(&begun.session).unwrap();
    let own = names(&c);
    assert!(own.ends_with(&["comment_on_issue".into(), "add_part".into()]), "{own:?}");
    let ask = asked(&c).await;
    // Which issue it is does not come from the agent.
    assert_eq!(ask.input, json!({ "id": "SHOP-1", "title": "The pill blinks", "body": "It is the **timer**." }));
    assert!(ask.reason.as_deref().unwrap().starts_with("On SHOP-1 at ") && !ask.can_always);
    assert!(site.wrote().is_empty());
    c.answer(&ask.id, yes()).unwrap();
    assert_eq!(rest(&c).await.last().unwrap(), "changed");
    assert_eq!(site.wrote().iter().map(|(path, _)| path.as_str()).collect::<Vec<_>>(), ["/rest/api/3/issue/SHOP-1/comment"]);

    // A part of its goal is on its own level, and a part of it a level below.
    for (under, up, of) in [("goal", "BANK-1", "4"), ("issue", "SHOP-1", "2")] {
        next(&deck, tracker::PART, json!({ "title": "Tooltips overlap", "body": "On hover.", "under": under }));
        c.send("touch the board".into(), false).unwrap();
        let ask = asked(&c).await;
        assert!(ask.reason.as_deref().unwrap().starts_with(&format!("As a part of {up} “")), "{:?}", ask.reason);
        c.answer(&ask.id, yes()).unwrap();
        assert_eq!(rest(&c).await.last().unwrap(), "changed");
        let made = site.wrote().pop().unwrap().1;
        assert_eq!((&made["fields"]["parent"]["key"], &made["fields"]["issuetype"]["id"], &made["fields"]["project"]["key"]), (&json!(up), &json!(of), &json!("SHOP")));
    }
    let said = tokio::task::spawn_blocking(move || call(&c, "comment_on_issue", json!({ "text": "Again" }))).await.unwrap();
    assert!(!said.0 && said.1.contains("has not allowed this"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tools_are_there_where_there_is_a_tracker() {
    let s = shared();
    let bank = chat(&s.deck, "b", "hello");
    rest(&bank).await;
    // It may start no sessions, so it has these and no others.
    assert_eq!(names(&bank), ["list_issues", "read_issue", "create_issue", "move_issue"]);
    assert!(read(&s.deck, "agent.args").contains("The project's issues are the cards in"));
    s.deck.all.shared.core.save_tracker("b", None).unwrap();
    assert!(names(&bank).is_empty());
    assert!(bank.told_of_tools().is_none());
    let shop = chat(&s.deck, "a", "hello");
    rest(&shop).await;
    assert_eq!(names(&shop).len(), 10);
}
