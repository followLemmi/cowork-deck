use super::*;
use std::cell::RefCell;

type Heard = RefCell<Vec<(Vec<String>, Value)>>;

/// GitHub that answers by what the question has in it, and keeps what it was asked.
fn hub<'a>(heard: &'a Heard, answers: &'a [(&'a str, Value)]) -> Hub<'a> {
    Hub { host: "github.com".into(), login: "ann".into(), run: Box::new(move |args, body| {
        let body: Value = body.map(|b| serde_json::from_str(b).unwrap()).unwrap_or_default();
        let whole = format!("{} {body}", args.join(" "));
        heard.borrow_mut().push((args.to_vec(), body));
        let said = answers.iter().find(|(has, _)| whole.contains(has)).unwrap_or_else(|| panic!("nobody answers {whole}")).1.clone();
        let ok = said["errors"].is_null() && said["message"].is_null();
        Ok(Said { ok, out: said.to_string(), err: String::new() })
    }) }
}

fn issue(n: u64, title: &str) -> Value {
    json!({ "number": n, "title": title, "url": format!("https://github.com/acme/shop/issues/{n}"), "state": "OPEN", "updatedAt": "2026-12-20T10:00:00Z",
        "repository": { "nameWithOwner": "acme/shop" }, "labels": { "nodes": [{ "name": "web" }] }, "assignees": { "nodes": [{ "login": "ann" }] },
        "subIssuesSummary": { "total": 0, "completed": 0 } })
}

fn milestone() -> Value {
    json!({ "number": 3, "title": "Spring", "url": "https://github.com/acme/shop/milestone/3", "state": "OPEN", "repository": { "nameWithOwner": "acme/shop" },
        "description": "All of it.", "open": { "totalCount": 2 }, "shut": { "totalCount": 1 } })
}

fn repository(inside: Value) -> Value {
    json!({ "data": { "repository": inside } })
}

fn given(id: &str, value: Value) -> Given {
    Given { id: id.into(), kind: Kind::Line, value }
}

#[test]
fn names_are_read_and_nothing_that_reaches_out_of_an_address() {
    assert_eq!(Which::read(" acme/shop#12 "), Ok(Which::Issue("acme/shop".into(), 12)));
    assert_eq!(Which::read("acme/shop/milestone/3").unwrap().key(), "acme/shop/milestone/3");
    for bad in ["SHOP-12", "acme/shop", "acme/shop#0", "acme/shop#x", "acme/../x#1", "../shop#1", "a/b/c#1", "acme/sh\"op#1", "#12"] {
        assert!(Which::read(bad).is_err(), "{bad}");
    }
    assert_eq!(who("github:ann@github.com"), Ok(("github.com".into(), "ann".into())));
    assert!(who("github:@github.com").is_err() && who("01ABC").is_err());
}

#[test]
fn a_copy_is_known_by_its_remote_however_that_is_written() {
    let shop = Some(("github.com".to_string(), "acme/shop".to_string()));
    for url in ["git@github.com:acme/shop.git", "https://github.com/acme/shop", "https://ann:secret@github.com/acme/shop.git", "ssh://git@github.com:22/acme/shop.git", "https://github.com/acme/shop/"] {
        assert_eq!(repo_of_remote(url), shop, "{url}");
    }
    assert_eq!(repo_of_remote("/srv/git/shop.git"), None);
}

#[test]
fn a_list_of_one_repository_has_its_milestones_first_and_issues_under_them() {
    let mut inside = issue(12, "Pay by card");
    inside["milestone"] = json!({ "number": 3, "title": "Spring" });
    let mut part = issue(13, "Say why");
    part["parent"] = json!({ "number": 12, "title": "Pay by card", "repository": { "nameWithOwner": "acme/shop" } });
    part["milestone"] = inside["milestone"].clone();
    let heard = Heard::default();
    let answers = [
        ("search(type", json!({ "data": { "search": { "pageInfo": { "hasNextPage": false }, "nodes": [inside, part, {}] }, "repository": { "milestones": { "nodes": [milestone()] } } } })),
    ];
    let got = hub(&heard, &answers).issues("repo:acme/shop is:open").unwrap();
    assert_eq!(got.cards.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(), ["acme/shop/milestone/3", "acme/shop#12", "acme/shop#13"]);
    assert_eq!(got.cards[0].parts, Some(Parts { done: 1, total: 3 }));
    assert_eq!(got.cards[1].parent.as_ref().unwrap().key, "acme/shop/milestone/3");
    // What it is a part of comes before the milestone both are in.
    assert_eq!(got.cards[2].parent.as_ref().unwrap().key, "acme/shop#12");
    assert_eq!(heard.borrow()[0].1["variables"]["q"], "is:issue repo:acme/shop is:open");

    // Of all repositories there is no one whose milestones they would be.
    assert_eq!(heard.borrow().len(), 1);
    heard.borrow_mut().clear();
    assert_eq!(hub(&heard, &answers).issues("involves:@me is:open").unwrap().cards.len(), 2);
    assert!(!heard.borrow()[0].1["query"].as_str().unwrap().contains("milestones("));
}

#[test]
fn a_long_list_is_read_to_its_end_and_no_further_than_is_shown() {
    let heard = Heard::default();
    let page = json!({ "data": { "search": { "pageInfo": { "hasNextPage": true, "endCursor": "next" }, "nodes": (1..=100).map(|n| issue(n, "One")).collect::<Vec<_>>() } } });
    let got = hub(&heard, &[("search(type", page)]).issues("involves:@me").unwrap();
    assert_eq!((got.cards.len(), got.more, heard.borrow().len()), (LISTED, true, 5));
    assert_eq!(heard.borrow()[1].1["variables"]["after"], "next");
}

#[test]
fn one_that_is_gone_does_not_cost_the_others() {
    let heard = Heard::default();
    let said = json!({ "data": { "a0": { "issue": issue(12, "Pay by card") }, "a1": { "issue": null }, "a2": { "milestone": milestone() } }, "errors": [{ "type": "NOT_FOUND", "message": "Could not resolve" }] });
    let keys: Vec<String> = ["acme/shop#12", "acme/shop#99", "acme/shop/milestone/3", "SHOP-1"].map(String::from).into();
    let answers = [("a0:", said)];
    let got = hub(&heard, &answers).these(&keys).unwrap();
    assert_eq!(got.keys().collect::<Vec<_>>(), ["acme/shop#12", "acme/shop/milestone/3"]);
    // Anything else that went wrong is said, though some of it came.
    let bad = [("a0:", json!({ "data": { "a0": null }, "errors": [{ "type": "FORBIDDEN", "message": "Resource protected by organization SAML enforcement" }] }))];
    assert_eq!(hub(&heard, &bad).these(&keys).unwrap_err(), "GitHub: Resource protected by organization SAML enforcement.");
}

#[test]
fn an_issue_opens_with_what_blocks_it_and_says_what_github_has_no_place_for() {
    let heard = Heard::default();
    let mut v = issue(12, "Pay by card");
    v["milestone"] = json!({ "number": 3, "title": "Spring" });
    v["body"] = json!("**Now**");
    v["comments"] = json!({ "totalCount": 130, "nodes": [{ "fullDatabaseId": "77", "viewerDidAuthor": true, "createdAt": "2026-12-20T10:00:00Z", "body": "Yes", "author": { "login": "ann" } }] });
    v["blockedBy"] = json!({ "nodes": [issue(9, "Keys")] });
    let answers = [("issue(number", repository(json!({ "issue": v })))];
    let got = hub(&heard, &answers).open_issue("acme/shop#12").unwrap();
    assert_eq!((got.earlier, got.comments[0].id.as_str(), got.comments[0].mine), (129, "77", true));
    assert_eq!((got.links[0].how.as_str(), got.links[0].id.as_str()), ("is blocked by", "acme/shop#12 acme/shop#9"));
    assert_eq!(got.moves.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["completed", "not_planned"]);
    assert!(got.card.parent.is_none(), "its milestone is a field of its own there");
    assert_eq!(got.lacks, ["files", "time"]);
}

#[test]
fn what_was_filled_in_is_sent_by_githubs_names() {
    let heard = Heard::default();
    let answers = [("PATCH", json!({})), ("id parent{id}", repository(json!({ "issue": { "id": "I12", "parent": { "id": "I1" } } }))), ("removeSubIssue", json!({ "data": {} }))];
    let hub = hub(&heard, &answers);
    hub.edit_issue("acme/shop#12", &[given("summary", json!("Pay")), given("assignees", json!(["ann", "ben"])), given("milestone", Value::Null), given("labels", Value::Null), given("parent", Value::Null)]).unwrap();
    let all = heard.borrow();
    assert_eq!(all[0].0[5], "repos/acme/shop/issues/12");
    assert_eq!(all[0].1, json!({ "title": "Pay", "assignees": ["ann", "ben"], "milestone": null, "labels": [] }));
    assert_eq!(all[2].1["variables"], json!({ "up": "I1", "it": "I12" }));
    drop(all);
    assert!(hub.edit_issue("acme/shop#12", &[given("summary", json!(" "))]).is_err());
    assert!(hub.edit_issue("acme/shop#12", &[given("priority", json!("1"))]).is_err());
}

#[test]
fn one_that_is_made_as_a_part_is_put_there_and_it_is_said_where_that_fails() {
    let heard = Heard::default();
    let made = json!({ "number": 14 });
    let answers = [("repos/acme/shop/issues --input", made.clone()), ("PATCH", json!({ "message": "Not Found" })), ("repos/acme/shop/milestones", json!({ "number": 4 }))];
    let hub = hub(&heard, &answers);
    let got = hub.make_issue("acme/shop", "Bug", &[given("summary", json!("Pay")), given("description", Value::Null), given("parent", json!("acme/shop/milestone/3"))]).unwrap();
    assert_eq!(got.key, "acme/shop#14");
    assert_eq!(got.astray.as_deref(), Some("It is not a part of acme/shop/milestone/3. GitHub: Not Found."));
    assert_eq!(heard.borrow()[0].1, json!({ "title": "Pay", "body": "", "type": "Bug" }));
    let got = hub.make_issue("acme/shop", "Milestone", &[given("summary", json!("Summer")), given("due", json!("2027-06-01"))]).unwrap();
    assert_eq!(got.key, "acme/shop/milestone/4");
    assert_eq!(heard.borrow()[2].1, json!({ "title": "Summer", "due_on": "2027-06-01T12:00:00Z" }));
}

#[test]
fn what_an_agent_proposed_goes_to_the_issue_it_works_on_and_beside_it() {
    let heard = Heard::default();
    let answers = [("repos/acme/shop/issues/12/comments", json!({ "id": 7 })), ("repos/acme/shop/issues --input", json!({ "number": 14 })), ("repos/acme/shop/issues/14", json!({ "number": 14 }))];
    let hub = hub(&heard, &answers);
    hub.comment("acme/shop#12", "It is the **timer**.").unwrap();
    assert_eq!(heard.borrow()[0].1, json!({ "body": "It is the **timer**." }));
    let part = [given("summary", json!("Tooltips overlap")), given("description", json!("On hover.")), given("parent", json!("acme/shop/milestone/3"))];
    let made = hub.add_part("acme/shop#12", &part).unwrap();
    assert_eq!((made.key.as_str(), made.astray), ("acme/shop#14", None));
    assert_eq!(heard.borrow()[1].1, json!({ "title": "Tooltips overlap", "body": "On hover." }));
    assert_eq!(heard.borrow()[2].1, json!({ "milestone": 3 }));
    assert!(hub.add_part("acme/shop/milestone/3", &part).is_err());
}

#[test]
fn a_number_alone_is_an_issue_of_the_repository_that_is_looked_at() {
    let heard = Heard::default();
    let answers = [
        ("a0:", json!({ "data": { "a0": { "issue": issue(12, "Pay by card") } } })),
        ("organizations", json!({ "data": { "viewer": { "organizations": { "nodes": [{ "login": "acme" }] } } } })),
        ("search(type", json!({ "data": { "search": { "nodes": [] } } })),
    ];
    let hub = hub(&heard, &answers);
    assert_eq!(hub.find("#12", Some("acme/shop")).unwrap().cards[0].key, "acme/shop#12");
    heard.borrow_mut().clear();
    // Everywhere is where their work is, and a sign of the search is only a word.
    hub.find("author:bob \"pay", None).unwrap();
    assert_eq!(heard.borrow()[1].1["variables"]["q"], "is:issue (user:ann OR org:acme) author bob pay");
}

#[test]
fn news_is_what_others_did_since() {
    let heard = Heard::default();
    let event = |kind: &str, by: &str, at: &str| json!({ "__typename": kind, "actor": { "login": by }, "createdAt": at, "label": { "name": "web" } });
    let answers = [("timelineItems", repository(json!({ "issue": {
        "comments": { "nodes": [{ "createdAt": "2026-12-21T10:00:00Z", "viewerDidAuthor": false }, { "createdAt": "2026-12-21T11:00:00Z", "viewerDidAuthor": true }, { "createdAt": "2026-12-19T10:00:00Z", "viewerDidAuthor": false }] },
        "timelineItems": { "nodes": [event("LabeledEvent", "ben", "2026-12-21T10:00:00Z"), event("LabeledEvent", "ann", "2026-12-21T10:00:00Z"), event("ClosedEvent", "ben", "2026-12-21T12:00:00Z")] } } })))];
    let got = hub(&heard, &answers).news("acme/shop#12", "2026-12-20T10:00:00Z").unwrap();
    assert_eq!(got, News { comments: 1, changes: 1, state: Some("Closed".into()) });
}

#[test]
fn a_milestone_as_work_is_told_with_the_issues_in_it() {
    let heard = Heard::default();
    let mut done = issue(9, "Keys");
    done["state"] = json!("CLOSED");
    let answers = [("parts:issues", repository(json!({ "one": { "parts": { "nodes": [done, issue(12, "Pay by card")] } } }))), ("milestone(number", repository(json!({ "milestone": milestone() })))];
    let got = hub(&heard, &answers).as_work("acme/shop/milestone/3").unwrap();
    assert_eq!((got.id.as_str(), got.title.as_str()), ("milestone 3", "Spring"));
    assert_eq!(got.body, "All of it.\n\nIts parts:\n- [x] acme/shop#9 Keys\n- [ ] acme/shop#12 Pay by card");
}

#[test]
fn the_window_asks_by_the_names_it_asks_jira_by() {
    let heard = Heard::default();
    let answers = [("PATCH", json!({}))];
    let hub = hub(&heard, &answers);
    assert_eq!(answer(&hub, "move_jira_issue", &json!({ "key": "acme/shop#12", "transition": "not_planned" })), Ok(Value::Null));
    assert_eq!(heard.borrow()[0].1, json!({ "state": "closed", "state_reason": "not_planned" }));
    assert_eq!(answer(&hub, "list_jira_boards", &json!({})), Ok(json!([])));
    assert!(answer(&hub, "log_jira_time", &json!({})).is_err());
}

#[test]
fn the_fields_of_an_issue_come_in_one_answer() {
    let heard = Heard::default();
    let mut v = issue(12, "Pay by card");
    v["milestone"] = json!({ "number": 3, "title": "Spring" });
    v["issueType"] = json!({ "name": "Bug" });
    let labels = json!({ "pageInfo": { "hasNextPage": false }, "nodes": [{ "name": "api" }, { "name": "web" }] });
    let answers = [("issue(number", repository(json!({ "issue": v, "labels": labels, "issueTypes": { "nodes": [{ "name": "Bug" }, { "name": "Task" }] }, "milestones": { "nodes": [{ "number": 3, "title": "Spring" }] } })))];
    let got = hub(&heard, &answers).issue_fields("acme/shop#12").unwrap();
    assert_eq!(heard.borrow().len(), 1);
    let of = |id: &str| got.iter().find(|f| f.id == id).unwrap();
    assert_eq!(of("labels").value, json!([{ "id": "web", "name": "web" }]));
    assert_eq!(of("labels").options.len(), 2);
    assert_eq!(of("milestone").value, json!({ "id": "3", "name": "Spring" }));
    assert_eq!(of("issuetype").value, json!({ "id": "Bug", "name": "Bug" }));
    assert!(of("summary").required && !of("description").required);
}

#[test]
fn a_page_of_github_names_what_it_is_of() {
    let of = |url: &str| page_of(url).map(|(host, w)| (host, w.key()));
    assert_eq!(of("https://github.com/acme/relay/issues/12"), Some(("github.com".into(), "acme/relay#12".into())));
    assert_eq!(of("https://git.acme.dev/acme/relay/milestone/3"), Some(("git.acme.dev".into(), "acme/relay/milestone/3".into())));
    for no in ["https://github.com/acme/relay/pull/12", "https://github.com/acme/relay", "http://github.com/acme/relay/issues/1", "/home/ann/cards/one.md"] {
        assert_eq!(of(no), None, "{no}");
    }
    let (host, which) = page_of("https://github.com/acme/relay/milestone/3").unwrap();
    assert_eq!(which.page(&host), "https://github.com/acme/relay/milestone/3");
}
