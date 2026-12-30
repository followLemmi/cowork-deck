//! Two versions of a file that began as one. Each function takes what both began from,
//! this machine's and the other's, and `mine` is the later of the two to be written.

use serde_json::{Map, Value};

/// Lines, each of which is a thing of its own: facts and lessons. What either added is
/// there and what either took away is not, unless `keep` says it was never the other's
/// to take.
pub fn lines(base: &str, mine: &str, theirs: &str, keep: impl Fn(&str) -> bool) -> String {
    let has = |text: &str, line: &str| text.lines().any(|l| l == line);
    let mut out: Vec<&str> = mine.lines()
        .filter(|l| l.trim().is_empty() || !has(base, l) || has(theirs, l) || keep(l))
        .collect();
    let (mut after, mut gap) = (None::<usize>, false);
    for line in theirs.lines() {
        if line.trim().is_empty() {
            gap = true;
            continue;
        }
        if let Some(at) = out.iter().position(|l| *l == line) {
            after = Some(at);
        } else if !has(base, line) {
            // Behind the line it follows over there, so the order means the same.
            let mut at = after.map_or(0, |a| a + 1);
            while gap && out.get(at).is_some_and(|l| l.trim().is_empty()) {
                at += 1;
            }
            out.insert(at, line);
            after = Some(at);
        }
        gap = false;
    }
    // Of empty lines nobody can say whose they are, and two machines that each held to
    // their own would write the file over and over.
    if same_lines(&out.join("\n"), theirs) {
        return theirs.into();
    }
    let mut text = out.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    text
}

/// Whether two texts are the same but for their empty lines.
pub fn same_lines(a: &str, b: &str) -> bool {
    let full = |text: &str| text.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect::<Vec<_>>();
    full(a) == full(b)
}

/// A record in JSON, field by field. Of a field both changed, `mine` stays.
pub fn json(base: &str, mine: &str, theirs: &str) -> Option<String> {
    let read = |text: &str| serde_json::from_str::<Value>(text).ok();
    let mine = read(mine)?;
    let Some(theirs) = read(theirs) else { return serde_json::to_string_pretty(&mine).ok() };
    serde_json::to_string_pretty(&value(read(base).as_ref(), &mine, &theirs)).ok()
}

/// Whether two texts are the same JSON.
pub fn same_json(a: &str, b: &str) -> bool {
    match (serde_json::from_str::<Value>(a), serde_json::from_str::<Value>(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn value(base: Option<&Value>, mine: &Value, theirs: &Value) -> Value {
    if mine == theirs || base == Some(theirs) {
        return mine.clone();
    }
    if base == Some(mine) {
        return theirs.clone();
    }
    match (mine, theirs) {
        (Value::Object(m), Value::Object(t)) => {
            let empty = Map::new();
            let b = base.and_then(Value::as_object).unwrap_or(&empty);
            let mut out = Map::new();
            for key in m.keys().chain(t.keys().filter(|k| !m.contains_key(*k))) {
                if let Some(v) = side(b.get(key), m.get(key), t.get(key)) {
                    out.insert(key.clone(), v);
                }
            }
            Value::Object(out)
        }
        (Value::Array(m), Value::Array(t)) => {
            let empty = Vec::new();
            Value::Array(list(base.and_then(Value::as_array).unwrap_or(&empty), m, t))
        }
        _ => mine.clone(),
    }
}

/// One field, or one thing in a list, where it may be missing. What one side changed and
/// the other took away stays.
fn side(base: Option<&Value>, mine: Option<&Value>, theirs: Option<&Value>) -> Option<Value> {
    match (mine, theirs) {
        (Some(m), Some(t)) => Some(value(base, m, t)),
        (Some(only), None) | (None, Some(only)) => (base != Some(only)).then(|| only.clone()),
        (None, None) => None,
    }
}

/// What says that two things in two lists are one: an `id`, or the site and key of an
/// issue. Anything else is only the same as its equal.
fn name(v: &Value) -> Value {
    match v {
        Value::Object(o) if o.contains_key("id") => o["id"].clone(),
        Value::Object(o) if o.contains_key("key") => Value::Array(vec![o.get("site").cloned().unwrap_or_default(), o["key"].clone()]),
        other => other.clone(),
    }
}

fn list(base: &[Value], mine: &[Value], theirs: &[Value]) -> Vec<Value> {
    let find = |all: &[Value], n: &Value| all.iter().find(|v| name(v) == *n).cloned();
    let order = |all: &[Value]| all.iter().map(name).collect::<Vec<_>>();
    // Whoever moved things about since says how they stand. Both, and it is `mine`.
    let common = |a: &[Value], b: &[Value]| order(a).into_iter().filter(|n| find(b, n).is_some()).collect::<Vec<_>>();
    let (first, second) = if common(mine, base) == common(base, mine) { (theirs, mine) } else { (mine, theirs) };
    let mut out: Vec<Value> = Vec::new();
    for n in order(first) {
        out.extend(side(find(base, &n).as_ref(), find(mine, &n).as_ref(), find(theirs, &n).as_ref()));
    }
    let mut after: Option<Value> = None;
    for n in order(second) {
        if find(first, &n).is_none() {
            if let Some(v) = side(find(base, &n).as_ref(), find(mine, &n).as_ref(), find(theirs, &n).as_ref()) {
                let at = after.as_ref().and_then(|a| out.iter().position(|v| name(v) == *a)).map_or(0, |i| i + 1);
                out.insert(at, v);
            }
        }
        after = Some(n);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_that_differ_in_empty_lines_only_do_not_go_back_and_forth() {
        assert_eq!(lines("", "- a\n\n- b\n", "- a\n- b\n", |_| false), "- a\n- b\n");
        assert_eq!(lines("- a\n- b\n", "- a\n- b\n", "- a\n\n- b\n", |_| false), "- a\n\n- b\n");
    }
    use serde_json::json;

    const NO: fn(&str) -> bool = |_| false;

    #[test]
    fn lines_from_both_sides_are_kept_in_their_places() {
        let base = "# Facts\n\n- c\n- b\n- a\n";
        let mine = "# Facts\n\n- mine\n- c\n- b\n- a\n";
        let theirs = "# Facts\n\n- theirs\n- c\n- b (changed)\n- a\n";
        assert_eq!(lines(base, mine, theirs, NO), "# Facts\n\n- theirs\n- mine\n- c\n- b (changed)\n- a\n");
        assert_eq!(lines("", "", "# F\n- a\n", NO), "# F\n- a\n");
        assert_eq!(lines(base, base, base, NO), base);
        assert_eq!(lines("- a\n- b\n", "- a\n- b\n", "- b\n", |l| l == "- a"), "- a\n- b\n", "it was never theirs to take");
    }

    fn merged(base: Value, mine: Value, theirs: Value) -> Value {
        serde_json::from_str(&json(&base.to_string(), &mine.to_string(), &theirs.to_string()).unwrap()).unwrap()
    }

    #[test]
    fn fields_changed_apart_are_both_there() {
        assert_eq!(
            merged(json!({"n":"a","c":"red","x":1}), json!({"n":"b","c":"red","x":1}), json!({"n":"a","c":"blue"})),
            json!({"n":"b","c":"blue"}));
        assert_eq!(merged(json!({"n":"a"}), json!({"n":"b"}), json!({"n":"c"})), json!({"n":"b"}), "the later writer wins");
        assert_eq!(merged(json!({"n":{"a":1}}), json!({}), json!({"n":{"a":2}})), json!({"n":{"a":2}}), "changed beats taken away");
    }

    #[test]
    fn lists_take_what_each_added_and_lose_what_each_took() {
        let i = |k: &str| json!({ "site": "s", "key": k });
        let l = |items: Vec<Value>| json!([{ "id": "p", "name": "Plan", "items": items }]);
        let base = l(vec![i("1"), i("2"), i("3")]);
        assert_eq!(merged(base.clone(), l(vec![i("1"), i("2"), i("4"), i("3")]), l(vec![i("2"), i("3"), i("5")])), l(vec![i("2"), i("4"), i("3"), i("5")]));
        assert_eq!(merged(base.clone(), l(vec![i("3"), i("1"), i("2")]), l(vec![i("1"), i("2"), i("3"), i("9")])), l(vec![i("3"), i("9"), i("1"), i("2")]), "an order that was changed stays");
        assert_eq!(merged(base, l(vec![i("1")]), json!([])), l(vec![i("1")]), "a plan deleted there and changed here");
    }

    #[test]
    fn what_cannot_be_read_does_not_replace_what_can() {
        assert_eq!(json("{}", "{\"a\":1}", "nonsense").map(|t| t.contains("\"a\"")), Some(true));
        assert_eq!(json("{}", "nonsense", "{}"), None);
        assert!(same_json("{\"a\":1,\"b\":2}", "{ \"b\": 2, \"a\": 1 }") && !same_json("x", "x"));
    }
}
