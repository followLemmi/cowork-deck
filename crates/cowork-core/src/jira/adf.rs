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

/// Markdown as a document: headings, lists one level deep, code, quotes, and in a line
/// bold, code and links. Anything else goes in as it was written.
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
        } else if let Some((ordered, _)) = item(line) {
            let mut items = Vec::new();
            while let Some((_, words)) = lines.get(at).and_then(|l| item(l)).filter(|(o, _)| *o == ordered) {
                let mut words = words.to_string();
                at += 1;
                // The rest of an item that goes on in the next line.
                while let Some(more) = lines.get(at).filter(|l| l.starts_with(' ') && !l.trim().is_empty() && item(l).is_none()) {
                    words.push(' ');
                    words.push_str(more.trim());
                    at += 1;
                }
                items.push(json!({ "type": "listItem", "content": [paragraph(&words)] }));
            }
            out.push(json!({ "type": if ordered { "orderedList" } else { "bulletList" }, "content": items }));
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
    let all = [pair("`", json!({ "type": "code" })), pair("**", json!({ "type": "strong" })), link()];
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
            // A tracker is written in whatever language its people think in, and an
            // index into it must not fall inside a letter.
            "Итог **перекрыт** подвалом `счёт.ts`",
        ] {
            assert_eq!(to_markdown(&from_markdown(text)), text);
        }
    }

    #[test]
    fn marks_that_do_not_close_stay_as_they_were_written() {
        for text in ["2 ** 3", "a ` b", "[x](javascript:alert(1))", "**", "#hash", "-dash", "[a](b)"] {
            assert_eq!(to_markdown(&from_markdown(text)), text);
        }
        assert_eq!(from_markdown(""), json!({ "type": "doc", "version": 1, "content": [] }));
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
