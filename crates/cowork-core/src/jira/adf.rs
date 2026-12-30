//! Jira keeps text as a tree, the Atlassian Document Format. An agent and a person
//! read and write Markdown, so it is turned into that and back. What has no place in
//! Markdown keeps its words and loses its looks.

use serde_json::{json, Value};

/// A document as Markdown.
pub fn to_markdown(doc: &Value) -> String {
    let mut out = String::new();
    blocks(doc, "", &mut out);
    let lines: Vec<&str> = out.trim().lines().map(str::trim_end).collect();
    lines.join("\n")
}

fn children(node: &Value) -> impl Iterator<Item = &Value> {
    node["content"].as_array().into_iter().flatten()
}

fn blocks(node: &Value, indent: &str, out: &mut String) {
    for (n, block) in children(node).enumerate() {
        if n > 0 {
            out.push('\n');
        }
        self::block(block, indent, out);
    }
}

fn block(node: &Value, indent: &str, out: &mut String) {
    let line = |text: &str, out: &mut String| {
        for l in text.lines() {
            out.push_str(&format!("{indent}{l}\n"));
        }
    };
    match node["type"].as_str().unwrap_or_default() {
        "paragraph" => line(&inline(node), out),
        "heading" => line(&format!("{} {}", "#".repeat(node["attrs"]["level"].as_u64().unwrap_or(1).clamp(1, 6) as usize), inline(node)), out),
        "codeBlock" => line(&format!("```{}\n{}\n```", node["attrs"]["language"].as_str().unwrap_or_default(), inline(node)), out),
        "rule" => line("---", out),
        kind @ ("bulletList" | "orderedList" | "taskList" | "decisionList") => {
            let from = node["attrs"]["order"].as_u64().unwrap_or(1);
            for (n, item) in children(node).enumerate() {
                let mark = match (kind, item["attrs"]["state"].as_str()) {
                    ("orderedList", _) => format!("{}. ", from + n as u64),
                    ("taskList", Some("DONE")) => "- [x] ".into(),
                    ("taskList", _) => "- [ ] ".into(),
                    _ => "- ".into(),
                };
                let mut inner = String::new();
                // A task's words stand in it without a paragraph around them.
                if children(item).any(|c| c["type"] == "text") {
                    inner = inline(item) + "\n";
                } else {
                    let within = " ".repeat(mark.len());
                    for part in children(item) {
                        block(part, &within, &mut inner);
                    }
                }
                out.push_str(&format!("{indent}{mark}"));
                for (i, l) in inner.trim().lines().enumerate() {
                    if i > 0 {
                        out.push_str(indent);
                    }
                    out.push_str(l);
                    out.push('\n');
                }
                if inner.trim().is_empty() {
                    out.push('\n');
                }
            }
        }
        "blockquote" | "panel" => {
            let mut inner = String::new();
            blocks(node, "", &mut inner);
            let quoted: Vec<String> = inner.trim_end().lines().map(|l| format!("> {l}")).collect();
            line(&quoted.join("\n"), out);
        }
        "table" => {
            for (n, row) in children(node).enumerate() {
                let cells: Vec<String> = children(row).map(|c| {
                    let mut inner = String::new();
                    blocks(c, "", &mut inner);
                    inner.split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "\\|")
                }).collect();
                line(&format!("| {} |", cells.join(" | ")), out);
                if n == 0 {
                    line(&format!("|{}", " --- |".repeat(cells.len())), out);
                }
            }
        }
        "mediaSingle" | "mediaGroup" => line("(an attachment)", out),
        _ if children(node).any(|c| c["type"] == "text") => line(&inline(node), out),
        _ => blocks(node, indent, out),
    }
}

fn inline(node: &Value) -> String {
    let mut out = String::new();
    for part in children(node) {
        match part["type"].as_str().unwrap_or_default() {
            "hardBreak" => out.push('\n'),
            "text" => {
                let mut text = part["text"].as_str().unwrap_or_default().to_string();
                for mark in part["marks"].as_array().into_iter().flatten() {
                    text = match mark["type"].as_str().unwrap_or_default() {
                        "code" => format!("`{text}`"),
                        "strong" => format!("**{text}**"),
                        "em" => format!("*{text}*"),
                        "strike" => format!("~~{text}~~"),
                        "link" => format!("[{text}]({})", mark["attrs"]["href"].as_str().unwrap_or_default()),
                        _ => text,
                    };
                }
                out.push_str(&text);
            }
            "mention" | "emoji" | "status" | "date" | "inlineCard" => {
                let attrs = &part["attrs"];
                let said = ["text", "url", "shortName", "timestamp"].iter().find_map(|k| attrs[*k].as_str());
                out.push_str(said.unwrap_or_default());
            }
            _ => out.push_str(&inline(part)),
        }
    }
    out
}

/// Markdown as a document: headings, lists, code, quotes, and in a line bold, italics,
/// what is struck out, code and links. Anything else goes in as it was written.
pub fn from_markdown(text: &str) -> Value {
    let mut out: Vec<Value> = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at].trim_end();
        if line.trim().is_empty() {
            at += 1;
        } else if let Some(language) = line.trim_start().strip_prefix("```") {
            let end = lines[at + 1..].iter().position(|l| l.trim_start().starts_with("```")).map_or(lines.len(), |n| at + 1 + n);
            let code = lines[at + 1..end].join("\n");
            let mut block = json!({ "type": "codeBlock", "content": if code.is_empty() { json!([]) } else { json!([{ "type": "text", "text": code }]) } });
            if !language.trim().is_empty() {
                block["attrs"] = json!({ "language": language.trim() });
            }
            out.push(block);
            at = end + 1;
        } else if let Some((level, words)) = heading(line) {
            out.push(json!({ "type": "heading", "attrs": { "level": level }, "content": spans(words) }));
            at += 1;
        } else if item(line).is_some() {
            out.push(list(&lines, &mut at));
        } else if line.starts_with('>') {
            let mut words = Vec::new();
            while let Some(l) = lines.get(at).and_then(|l| l.strip_prefix('>')) {
                words.push(l.trim());
                at += 1;
            }
            out.push(json!({ "type": "blockquote", "content": [paragraph(&words.join("\n"))] }));
        } else {
            let mut words = Vec::new();
            while let Some(l) = lines.get(at).filter(|l| !l.trim().is_empty()) {
                if !words.is_empty() && (heading(l).is_some() || item(l).is_some() || l.starts_with('>') || l.trim_start().starts_with("```")) {
                    break;
                }
                words.push(l.trim());
                at += 1;
            }
            out.push(paragraph(&words.join("\n")));
        }
    }
    json!({ "type": "doc", "version": 1, "content": out })
}

/// Whether a document is the same after it was Markdown, so that it can be edited here
/// and nothing in it is lost.
pub fn comes_back(doc: &Value) -> bool {
    bare(doc) == bare(&from_markdown(&to_markdown(doc)))
}

/// A document without what makes no difference to who reads it.
fn bare(node: &Value) -> Value {
    let mut content: Vec<Value> = Vec::new();
    for part in children(node).map(bare) {
        // An empty line between two others is what Markdown has there anyway.
        if part["type"] == "paragraph" && part["content"].as_array().is_none_or(Vec::is_empty) {
            continue;
        }
        match content.last_mut().filter(|l| l["type"] == "text" && part["type"] == "text" && l["marks"] == part["marks"]) {
            Some(last) => last["text"] = json!(format!("{}{}", last["text"].as_str().unwrap_or_default(), part["text"].as_str().unwrap_or_default())),
            None => content.push(part),
        }
    }
    let mut said = json!({ "type": node["type"], "content": content });
    if node["type"] == "text" {
        let marks: Vec<Value> = node["marks"].as_array().into_iter().flatten().map(|m| json!([m["type"], m["attrs"]["href"]])).collect();
        said["text"] = node["text"].clone();
        said["marks"] = json!(marks);
    } else if !matches!(node["type"].as_str(), Some("doc" | "paragraph" | "listItem" | "bulletList" | "hardBreak" | "blockquote")) {
        let mut attrs = node["attrs"].clone();
        if let Some(attrs) = attrs.as_object_mut() {
            attrs.retain(|k, v| k != "localId" && !v.is_null() && !(k == "order" && *v == 1));
        }
        said["attrs"] = if attrs.as_object().is_some_and(|a| a.is_empty()) { Value::Null } else { attrs };
    }
    said
}

/// The list that begins here, with those inside it.
fn list(lines: &[&str], at: &mut usize) -> Value {
    let depth = |l: &str| l.len() - l.trim_start().len();
    let base = depth(lines[*at]);
    let ordered = item(lines[*at]).is_some_and(|(o, _)| o);
    let mut items: Vec<Value> = Vec::new();
    while let Some((o, words)) = lines.get(*at).and_then(|l| item(l)) {
        let deep = depth(lines[*at]);
        if deep > base + 1 {
            let inner = list(lines, at);
            if let Some(content) = items.last_mut().and_then(|i| i["content"].as_array_mut()) {
                content.push(inner);
            }
            continue;
        }
        if deep + 1 < base || o != ordered {
            break;
        }
        let mut words = words.to_string();
        *at += 1;
        // The rest of an item that goes on in the next line.
        while let Some(more) = lines.get(*at).filter(|l| l.starts_with(' ') && !l.trim().is_empty() && item(l).is_none()) {
            words.push(' ');
            words.push_str(more.trim());
            *at += 1;
        }
        items.push(json!({ "type": "listItem", "content": [paragraph(&words)] }));
    }
    json!({ "type": if ordered { "orderedList" } else { "bulletList" }, "content": items })
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.chars().take_while(|c| *c == '#').count();
    let words = line[level..].strip_prefix(' ')?;
    ((1..=6).contains(&level) && !words.trim().is_empty()).then(|| (level, words.trim()))
}

/// An item of a list, and whether the list counts.
fn item(line: &str) -> Option<(bool, &str)> {
    let line = line.trim_start();
    let words = ["- ", "* ", "+ "].iter().find_map(|m| line.strip_prefix(m));
    if let Some(words) = words {
        return (!words.trim().is_empty()).then(|| (false, words.trim()));
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let words = line[digits..].strip_prefix(". ")?;
    (digits > 0 && !words.trim().is_empty()).then(|| (true, words.trim()))
}

fn paragraph(words: &str) -> Value {
    json!({ "type": "paragraph", "content": spans(words) })
}

/// The first of what may stand in a line: where it begins, its words, its mark, and
/// how much of the line it takes.
fn next(text: &str) -> Option<(usize, &str, Value, usize)> {
    let pair = |mark: &'static str, kind: Value| {
        let at = text.find(mark)?;
        let rest = &text[at + mark.len()..];
        let end = rest.find(mark).filter(|e| *e > 0)?;
        Some((at, &rest[..end], kind, 2 * mark.len() + end))
    };
    let link = || {
        let at = text.find('[')?;
        let (words, rest) = text[at + 1..].split_once("](")?;
        let (href, _) = rest.split_once(')')?;
        let web = href.starts_with("https://") || href.starts_with("http://");
        (web && !words.is_empty() && !words.contains(['[', ']'])).then(|| {
            (at, words, json!({ "type": "link", "attrs": { "href": href } }), words.len() + href.len() + 4)
        })
    };
    // One star is also a times sign and the mark of a list, so it has to stand at words.
    let leans = || {
        let (at, words, kind, length) = pair("*", json!({ "type": "em" }))?;
        let after = text[at + length..].chars().next();
        let apart = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '*');
        (words.trim() == words && apart(text[..at].chars().last()) && apart(after)).then_some((at, words, kind, length))
    };
    let all = [pair("`", json!({ "type": "code" })), pair("**", json!({ "type": "strong" })), pair("~~", json!({ "type": "strike" })), link(), leans()];
    all.into_iter().flatten().min_by_key(|(at, ..)| *at)
}

fn spans(mut text: &str) -> Value {
    let mut out: Vec<Value> = Vec::new();
    let plain = |text: &str, out: &mut Vec<Value>| {
        for (n, line) in text.split('\n').enumerate() {
            if n > 0 {
                out.push(json!({ "type": "hardBreak" }));
            }
            if !line.is_empty() {
                out.push(json!({ "type": "text", "text": line }));
            }
        }
    };
    while let Some((at, words, mark, length)) = next(text) {
        plain(&text[..at], &mut out);
        out.push(json!({ "type": "text", "text": words.replace('\n', " "), "marks": [mark] }));
        text = &text[at + length..];
    }
    plain(text, &mut out);
    Value::Array(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_markdown_can_say_comes_back_as_it_was() {
        for text in [
            "One line.",
            "# Refunds\n\nThe **bank** says `409` twice.\nSee [the guide](https://example.com/a).",
            "Done when:\n\n- the total can be read\n- a test draws it",
            "1. first\n2. second",
            "```rust\nlet a = 1;\n\nlet b = \"**\";\n```",
            "> as they wrote it",
            "- outer\n  - inner\n    1. deep\n  - inner still\n- outer again",
            "It is *not* so, ~~never~~ was.",
            // A tracker is written in whatever language its people think in, and an
            // index into it must not fall inside a letter.
            "Итог **перекрыт** подвалом `счёт.ts`",
        ] {
            assert_eq!(to_markdown(&from_markdown(text)), text);
        }
    }

    #[test]
    fn marks_that_do_not_close_stay_as_they_were_written() {
        for text in ["2 ** 3", "2*3*4", "a * b * c", "a ` b", "[x](javascript:alert(1))", "**", "#hash", "-dash", "[a](b)"] {
            assert_eq!(to_markdown(&from_markdown(text)), text);
        }
        assert_eq!(from_markdown(""), json!({ "type": "doc", "version": 1, "content": [] }));
    }

    #[test]
    fn a_text_is_known_to_lose_something_before_it_is_lost() {
        let text = |t: &str, marks: Value| json!({ "type": "text", "text": t, "marks": marks });
        let doc = |content: Value| json!({ "type": "doc", "version": 1, "content": content });
        let par = |content: Value| json!({ "type": "paragraph", "attrs": { "localId": "x" }, "content": content });
        assert!(comes_back(&doc(json!([par(json!([text("One ", json!([])), text("line", json!([])), text("bold", json!([{ "type": "strong" }]))])), par(json!([])), par(json!([text("Two", json!([]))]))]))));
        for lost in [
            json!({ "type": "panel", "attrs": { "panelType": "info" }, "content": [par(json!([text("a", json!([]))]))] }),
            json!({ "type": "mediaSingle", "content": [{ "type": "media", "attrs": { "id": "1" } }] }),
            json!({ "type": "table", "content": [{ "type": "tableRow", "content": [{ "type": "tableCell", "content": [par(json!([text("a", json!([]))]))] }] }] }),
            par(json!([{ "type": "mention", "attrs": { "id": "5b", "text": "@Ann" } }])),
            par(json!([text("red", json!([{ "type": "textColor", "attrs": { "color": "#f00" } }]))])),
            par(json!([text("# no heading", json!([]))])),
            json!({ "type": "orderedList", "attrs": { "order": 3 }, "content": [{ "type": "listItem", "content": [par(json!([text("c", json!([]))]))] }] }),
        ] {
            assert!(!comes_back(&doc(json!([lost]))), "{lost}");
        }
    }

    #[test]
    fn what_markdown_cannot_say_keeps_its_words() {
        let text = |t: &str| json!({ "type": "text", "text": t });
        let par = |t: &str| json!({ "type": "paragraph", "content": [text(t)] });
        let doc = json!({ "type": "doc", "content": [
            { "type": "panel", "attrs": { "panelType": "info" }, "content": [par("Mind this")] },
            { "type": "bulletList", "content": [{ "type": "listItem", "content": [par("outer"), { "type": "bulletList", "content": [{ "type": "listItem", "content": [par("inner")] }] }] }] },
            { "type": "taskList", "content": [{ "type": "taskItem", "attrs": { "state": "DONE" }, "content": [text("done")] }] },
            { "type": "table", "content": [
                { "type": "tableRow", "content": [{ "type": "tableHeader", "content": [par("Field")] }] },
                { "type": "tableRow", "content": [{ "type": "tableCell", "content": [par("a|b")] }] },
            ] },
            { "type": "paragraph", "content": [{ "type": "mention", "attrs": { "text": "@Ann" } }, text(" knows")] },
            { "type": "somethingNew", "content": [par("Still said")] },
        ] });
        assert_eq!(to_markdown(&doc), "> Mind this\n\n- outer\n  - inner\n\n- [x] done\n\n| Field |\n| --- |\n| a\\|b |\n\n@Ann knows\n\nStill said");
        assert_eq!(to_markdown(&Value::Null), "");
    }
}
