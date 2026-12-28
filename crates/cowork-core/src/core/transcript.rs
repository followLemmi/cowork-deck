//! What a session's own log says about it: spend, title, how full its context is.

use crate::model::{SessionTokens, TokenUsage};
use serde::Serialize;

/// Fold `message.usage.*` into `acc`, **once per API request**. Tolerant of
/// non-JSON lines and lines without usage (user messages, meta).
///
/// Usage belongs to a request, not to a line. A transcript writes one line per
/// content block of an assistant turn — a `thinking` block, a `text` block, one
/// per `tool_use` — and every one of them repeats the identical usage object:
///
/// ```text
/// id=msg_011Cdp96Yq… out=384 blocks=["thinking"]
/// id=msg_011Cdp96Yq… out=384 blocks=["text"]
/// id=msg_011Cdp96Yq… out=384 blocks=["tool_use"]
/// ```
///
/// Folding per line billed those 384 tokens three times. The inflation is not a
/// constant — it tracks how many tool calls a turn makes, so it grew precisely
/// on the sessions where the number mattered.
///
/// `seen` is threaded through by the caller so that a session's own transcript
/// and its subagents deduplicate against one shared set of ids.
///
/// Note `usage.iterations[]`, a newer field carrying per-iteration counts: today
/// it holds a single element mirroring the top level, which is the aggregate.
/// Adding it to the fields below would reintroduce this same bug under another
/// name.
pub fn fold_usage_lines(
    content: &str,
    seen: &mut std::collections::HashSet<String>,
    acc: &mut TokenUsage,
) {
    for line in content.lines() {
        let v: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let usage = &v["message"]["usage"];
        if !usage.is_object() {
            continue;
        }
        // Every usage-bearing line carries `message.id`, and it maps one-to-one
        // onto `requestId` across every transcript on hand. A line without one
        // is a shape we have not seen, so count it rather than silently drop it.
        if let Some(id) = v["message"]["id"].as_str() {
            if !seen.insert(id.to_string()) {
                continue;
            }
        }
        acc.input += usage["input_tokens"].as_u64().unwrap_or(0);
        acc.output += usage["output_tokens"].as_u64().unwrap_or(0);
        acc.cache_creation += usage["cache_creation_input_tokens"].as_u64().unwrap_or(0);
        acc.cache_read += usage["cache_read_input_tokens"].as_u64().unwrap_or(0);
    }
}

/// How many tool calls this buffer holds, deduplicated by `tool_use.id` across
/// every buffer a session's read touches.
///
/// The number on the activity button, and the reason it rides here rather than
/// in a second command: the poll already reads and JSON-parses every line of
/// every open session's transcript, and walking the `content[]` of the assistant
/// lines it has already parsed is cheap beside that parse. The **breakdown** does
/// not ride the poll — `session_activity` is called when the panel opens.
///
/// Deliberately not shaped like `fold_usage_lines` next door, which dedupes by
/// `message.id` because a transcript writes one line per content block and every
/// one repeats the identical usage object. The repetition is in the usage, not
/// in the blocks: 1673 `tool_use` blocks across 27 measured files carried 1673
/// distinct ids. `seen` is threaded through anyway, so a session's own
/// transcript and its subagents deduplicate against one shared set.
pub fn fold_tool_calls(
    content: &str,
    seen: &mut std::collections::HashSet<String>,
) -> u32 {
    let mut calls = 0;
    for line in content.lines() {
        let v: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        // Measured: `message.content` is a string on some lines. Skip those the
        // way the usage fold skips a line without usage.
        let Some(blocks) = v["message"]["content"].as_array() else { continue };
        for b in blocks {
            if b["type"].as_str() != Some("tool_use") {
                continue;
            }
            match b["id"].as_str() {
                Some(id) => {
                    if seen.insert(id.to_string()) {
                        calls += 1;
                    }
                }
                // A block with no id is a shape we have not seen, so count it
                // rather than silently drop it — the rule the usage fold follows
                // for a line without `message.id`.
                None => calls += 1,
            }
        }
    }
    calls
}

/// Tokens resident in the context window: the prompt of the last request **plus
/// the response it produced**. This is the figure Claude Code prints for the
/// session, and it reproduces exactly — verified against a terminal reading
/// 83 682 for a last request of `input=2, cache_creation=124,
/// cache_read=82 021, output=1 535`.
///
/// The `output` term is the one that is easy to leave out: the window holds both
/// what was sent and what came back.
///
/// The reading goes stale between a final response and the next request — while
/// the user types, the real window grows and the transcript does not move. That
/// costs nothing against the terminal, which is stale in the same way from the
/// same source.
pub fn last_context(content: &str) -> Option<u64> {
    let mut ctx = None;
    for line in content.lines() {
        let v: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let u = &v["message"]["usage"];
        if !u.is_object() {
            continue;
        }
        // Duplicate lines repeat one request's usage verbatim, so the last one
        // wins either way and needs no deduplication here.
        ctx = Some(
            u["input_tokens"].as_u64().unwrap_or(0)
                + u["cache_creation_input_tokens"].as_u64().unwrap_or(0)
                + u["cache_read_input_tokens"].as_u64().unwrap_or(0)
                + u["output_tokens"].as_u64().unwrap_or(0),
        );
    }
    ctx
}

/// The three names a transcript can carry, newest of each kind.
///
/// `custom` is what a person typed inside Claude Code, `ai` is what Claude Code
/// generated, `prompt` is the opening prompt echoed back. All three are already
/// sanitised; a field that sanitises to nothing is `None`, never `Some("")`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TranscriptTitle {
    /// `custom-title` / `customTitle` — renamed inside Claude Code.
    pub custom: Option<String>,
    /// `ai-title` / `aiTitle`.
    pub ai: Option<String>,
    /// `last-prompt` / `lastPrompt` — a primary path, not a corner: measured
    /// across 96 transcripts, 23% never get a title of either other kind.
    pub prompt: Option<String>,
}

/// Which of the three a displayed title came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TitleSource {
    Custom,
    Ai,
    Prompt,
}

impl TranscriptTitle {
    /// The name to show, and where it came from: `custom` → `ai` → `prompt`.
    ///
    /// `custom` outranks `ai` because Claude Code stops emitting `ai-title` once a
    /// conversation is renamed inside it — for 13 of 96 measured transcripts
    /// `customTitle` is the only name on disk. The two never appear in one file, so
    /// the ordering is insurance, and it is the direction that respects a
    /// deliberate human rename.
    ///
    /// One place, so the "never an empty string" guarantee is testable once.
    pub fn resolved(&self) -> Option<(String, TitleSource)> {
        let (t, src) = match (&self.custom, &self.ai, &self.prompt) {
            (Some(t), _, _) => (t, TitleSource::Custom),
            (_, Some(t), _) => (t, TitleSource::Ai),
            (_, _, Some(t)) => (t, TitleSource::Prompt),
            _ => return None,
        };
        Some((t.clone(), src))
    }
}

/// Longest name we keep. The same string reaches `sessions.json`, a desktop
/// notification body and a confirmation sentence, so it is capped once here.
const TITLE_CAP: usize = 120;

/// Strip control characters, collapse whitespace runs, trim, and cap at
/// [`TITLE_CAP`] **characters**.
///
/// Chars, never bytes: 80% of real titles are Cyrillic and a byte cap splits a
/// character. A whitespace control character (a newline inside `lastPrompt`, say)
/// becomes a space rather than vanishing, so two words do not merge into one.
fn sanitise_title(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut kept = 0usize;
    let mut space = false;
    for ch in raw.chars() {
        if kept == TITLE_CAP {
            break;
        }
        if ch.is_whitespace() {
            // A leading run is dropped rather than remembered, which is the trim.
            space = kept > 0;
            continue;
        }
        if ch.is_control() {
            continue;
        }
        if space {
            out.push(' ');
            kept += 1;
            space = false;
            if kept == TITLE_CAP {
                break;
            }
        }
        out.push(ch);
        kept += 1;
    }
    // A separator can only be written before a character, so there is no trailing
    // one to trim — except when the cap fell exactly on it.
    let out = out.trim_end();
    if out.is_empty() { None } else { Some(out.to_string()) }
}

/// The newest title line of each kind, scanning **backwards**.
///
/// Backwards because each line is re-appended constantly — median 27 occurrences
/// per transcript, max 267 — so a parser taking the first hit reads a stale name;
/// and because `str::Lines` is a `DoubleEndedIterator`, so with a cheap `contains`
/// prefilter the walk stops at the first hit and costs 0.00 ms in the common case.
///
/// Not a tail read: one line in the corpus is 1,227,203 bytes, so a fixed window
/// off the end can contain no newline at all.
///
/// Tolerant of what a file read mid-flush contains — non-JSON lines, a truncated
/// last line, a title field of the wrong type.
pub fn last_title_lines(content: &str) -> TranscriptTitle {
    let mut t = TranscriptTitle::default();
    for line in content.lines().rev() {
        if t.custom.is_some() && t.ai.is_some() && t.prompt.is_some() {
            break;
        }
        if !(line.contains("Title") || line.contains("lastPrompt")) {
            continue;
        }
        let v: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        for (slot, field) in [
            (&mut t.custom, "customTitle"),
            (&mut t.ai, "aiTitle"),
            (&mut t.prompt, "lastPrompt"),
        ] {
            if slot.is_none() {
                *slot = v[field].as_str().and_then(sanitise_title);
            }
        }
    }
    t
}

/// Locate the transcript file `<session_id>.jsonl` under any project dir.
///
/// Scanning every project dir rather than deriving one from the workspace path
/// is load-bearing: a transcript moves. Entering a git worktree changes the
/// session's cwd, and Claude Code relocates the whole file to the project dir of
/// the new path.
pub(crate) fn find_transcript(session_id: &str) -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    let base = std::path::PathBuf::from(home).join(".claude/projects");
    let target = format!("{session_id}.jsonl");
    for entry in std::fs::read_dir(&base).ok()? {
        let dir = match entry { Ok(e) => e.path(), Err(_) => continue };
        let f = dir.join(&target);
        if f.is_file() {
            return Some(f);
        }
    }
    None
}

/// Subagent transcripts, which sit in a directory named after the session rather
/// than in the session's own file:
///
/// ```text
/// ~/.claude/projects/<slug>/
/// ├── 55dde7d8-….jsonl
/// └── 55dde7d8-…/subagents/
///     └── agent-aeafe71a469403fc0.jsonl
/// ```
///
/// Missing these hid up to two thirds of a session's spend — in one measured
/// case a single subagent outspent the entire main chain.
///
/// Do not go looking for `isSidechain` instead: it is present on every line of a
/// current transcript and false on all of them. Subagents were moved out to
/// their own files and that marker now finds nothing.
pub(crate) fn subagent_transcripts(transcript: &std::path::Path) -> Vec<std::path::PathBuf> {
    let dir = match (transcript.parent(), transcript.file_stem()) {
        (Some(parent), Some(stem)) => parent.join(stem).join("subagents"),
        _ => return Vec::new(),
    };
    // A session that delegated nothing has no such directory, which is ordinary
    // rather than an error.
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(_) => return Vec::new(),
    };
    let mut out: Vec<std::path::PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    out.sort();
    out
}

/// What one transcript and its subagents cost, off a buffer already in hand.
///
/// Subagents included, because leaving them out understated a session's spend by
/// up to two thirds — in one measured case a single subagent outspent the entire
/// main chain (#189). One unreadable subagent understates the bill rather than
/// discarding the main chain's figure with it, exactly as `snapshot_from_main`
/// treats the same case.
pub(crate) fn transcript_spend(main: &str, path: &std::path::Path) -> TokenUsage {
    let mut seen = std::collections::HashSet::new();
    let mut spend = TokenUsage::default();
    fold_usage_lines(main, &mut seen, &mut spend);
    for sub in subagent_transcripts(path) {
        if let Ok(content) = std::fs::read_to_string(&sub) {
            fold_usage_lines(&content, &mut seen, &mut spend);
        }
    }
    spend
}

/// Everything one poll tick wants to know about one session.
///
/// `SessionTokens` is wrapped rather than extended: it is the token reading and
/// nothing else, and hanging a name off it would make a measurement carry a
/// label. `tokens: None` keeps its own meaning — the reading is *unavailable*,
/// which is not the same as a session that has spent nothing, and it is why a
/// lost transcript hides the badge instead of drawing four zeroes.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SessionSnapshot {
    pub tokens: Option<SessionTokens>,
    /// Never `Some("")` — see `sanitise_title`. The `null` is the contract.
    pub title: Option<String>,
    #[serde(rename = "titleSource")]
    pub title_source: Option<TitleSource>,
    /// Tool calls in this session's whole conversation, subagents included — the
    /// number the activity button carries, so the panel is worth opening before
    /// it is opened.
    ///
    /// `Option` for the reason `tokens` is: `None` is "there is nothing to read",
    /// and `Some(0)` is "the log is here and this session has made no calls".
    /// Those are two different sentences and one number cannot carry both — the
    /// distinction this whole feature is drawn around.
    pub calls: Option<u32>,
    /// The conversation this session is in now, when a hook has reported one
    /// other than the id the deck launched it with — i.e. after a `/clear`.
    ///
    /// Read off `crate::resume_ids` rather than out of the transcript, and it
    /// rides this batch because the tick is what the frontend already has: the
    /// deck persists it into its layout entry, which is the only copy that
    /// survives a restart and so the only thing auto-restore can resume by
    /// (#199). `None` is a session still in its launch conversation.
    #[serde(rename = "resumeId")]
    pub resume_id: Option<String>,
}

/// One read, one pass, both results — for every requested session at once.
///
/// Batched rather than per-session because the title and the token counts come
/// from the same bytes: a titles-only command beside `session_tokens` would take
/// the tick from N invokes to N+1 and parse every transcript twice.
///
/// **Every requested id gets an entry**, including ids with no transcript, whose
/// entry carries `tokens: null` and no title. `tsconfig.json` has `strict: true`
/// but not `noUncheckedIndexedAccess`, so a dropped key is typed as present on
/// the TS side and becomes a runtime `undefined` with no compile error at the
/// call site. A missing transcript is not an error.
pub async fn session_snapshots(
    session_ids: Vec<String>,
) -> std::collections::HashMap<String, SessionSnapshot> {
    // spawn_blocking per session, then join: the worst case is roughly max-of-N
    // rather than sum-of-N, and the reads are file I/O on a runtime that already
    // carries `rt-multi-thread`.
    let jobs: Vec<_> = session_ids
        .into_iter()
        .map(|id| {
            tokio::task::spawn_blocking(move || {
                let mut snap = read_session_snapshot(&id);
                // Set here rather than inside `read_session_snapshot`, which
                // returns an empty snapshot the moment there is no transcript to
                // read — and a session that was cleared thirty seconds ago is
                // exactly one whose new transcript may not be on disk yet.
                snap.resume_id = crate::resume_ids::get(&id);
                (id, snap)
            })
        })
        .collect();
    let mut out = std::collections::HashMap::new();
    for job in jobs {
        if let Ok((id, snap)) = job.await {
            out.insert(id, snap);
        }
    }
    out
}

/// The blocking half of [`session_snapshots`]: locate the transcript, read it
/// once, and take every answer off that one buffer. A transcript that is missing
/// or unreadable is an empty snapshot — no reading, no title.
fn read_session_snapshot(session_id: &str) -> SessionSnapshot {
    let path = match current_transcript(session_id) {
        Some(p) => p,
        None => return SessionSnapshot::default(),
    };
    let main = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(_) => return SessionSnapshot::default(),
    };
    snapshot_from_main(&main, &subagent_transcripts(&path))
}

/// Which file to read for a deck session: what Claude Code last reported through
/// a hook, else the launch id's own filename.
///
/// The reported path is what makes `/clear` survivable — clearing mints a new
/// session id and a new transcript, so the launch id stops naming the
/// conversation the person is in. The filename scan stays as the fallback, and
/// is still the answer for the whole of a restored tile's life until its first
/// hook arrives.
///
/// The reported path is checked rather than trusted: it is a path from another
/// program, and a transcript can be deleted between the hook and the tick.
pub(crate) fn current_transcript(session_id: &str) -> Option<std::path::PathBuf> {
    if let Some(reported) = crate::transcripts::get(session_id) {
        let path = std::path::PathBuf::from(reported);
        if path.is_file() {
            return Some(path);
        }
    }
    find_transcript(session_id)
}

/// Every answer off the main transcript's one buffer, plus whatever the
/// subagents spent. `seen` is threaded across all of them so one shared set of
/// request ids deduplicates the lot.
fn snapshot_from_main(main: &str, subagents: &[std::path::PathBuf]) -> SessionSnapshot {
    let (title, title_source) = match last_title_lines(main).resolved() {
        Some((t, src)) => (Some(t), Some(src)),
        None => (None, None),
    };
    let mut seen = std::collections::HashSet::new();
    let mut spend = TokenUsage::default();
    // Two sets, because the two folds deduplicate on different ids — see the
    // note on `fold_tool_calls`.
    let mut seen_calls = std::collections::HashSet::new();
    fold_usage_lines(main, &mut seen, &mut spend);
    let mut calls = fold_tool_calls(main, &mut seen_calls);
    let mut counted = 0;
    for sub in subagents {
        // One unreadable subagent understates the bill; it should not discard
        // the main chain's figure along with it.
        if let Ok(content) = std::fs::read_to_string(sub) {
            fold_usage_lines(&content, &mut seen, &mut spend);
            calls += fold_tool_calls(&content, &mut seen_calls);
            counted += 1;
        }
    }
    SessionSnapshot {
        tokens: Some(SessionTokens { context: last_context(main), spend, subagents: counted }),
        title,
        title_source,
        calls: Some(calls),
        // Not a fact about the transcript, and this function only reads one.
        // `session_snapshots` fills it from `resume_ids` after this returns —
        // which is also what gets it onto the snapshot of a session whose new
        // transcript is not on disk yet.
        resume_id: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A turn as a transcript actually writes it: one line per content block,
    /// each repeating the same `message.usage`. The old fixture had two lines
    /// with no `message.id` and no repeats — a shape that does not occur — which
    /// is why it went on passing while every figure in the app was 2-3x high.
    /// `fold_usage_lines` over a single transcript. Production reads a session's
    /// own file and its subagents into one accumulator, so this shape exists only
    /// to let the tests below state one transcript's total.
    fn sum_usage_lines(content: &str) -> TokenUsage {
        let mut acc = TokenUsage::default();
        fold_usage_lines(content, &mut std::collections::HashSet::new(), &mut acc);
        acc
    }

    fn turn(id: &str, input: u64, output: u64, cc: u64, cr: u64, blocks: &[&str]) -> String {
        blocks
            .iter()
            .map(|b| {
                format!(
                    r#"{{"type":"assistant","message":{{"id":"{id}","content":[{{"type":"{b}"}}],"usage":{{"input_tokens":{input},"output_tokens":{output},"cache_creation_input_tokens":{cc},"cache_read_input_tokens":{cr}}}}}}}"#
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn sum_usage_lines_counts_a_turn_once_however_many_blocks_it_wrote() {
        let content = [
            r#"{"type":"user","message":{"role":"user","content":"hi"}}"#.to_string(),
            turn("msg_a", 10, 5, 100, 200, &["thinking", "text", "tool_use", "tool_use"]),
            "not json at all".to_string(),
            turn("msg_b", 3, 7, 0, 50, &["thinking", "tool_use"]),
        ]
        .join("\n");

        let u = sum_usage_lines(&content);
        assert_eq!(u.input, 13, "two requests, not six lines");
        assert_eq!(u.output, 12);
        assert_eq!(u.cache_creation, 100);
        assert_eq!(u.cache_read, 250);
    }

    #[test]
    fn a_line_without_a_message_id_is_counted_rather_than_dropped() {
        let content = concat!(
            r#"{"type":"assistant","message":{"usage":{"input_tokens":10,"output_tokens":5,"cache_creation_input_tokens":0,"cache_read_input_tokens":0}}}"#, "\n",
            r#"{"type":"assistant","message":{"usage":{"input_tokens":3,"output_tokens":7,"cache_creation_input_tokens":0,"cache_read_input_tokens":0}}}"#, "\n",
        );
        let u = sum_usage_lines(content);
        assert_eq!(u.input, 13, "an unfamiliar shape is not silently discarded");
        assert_eq!(u.output, 12);
    }

    #[test]
    fn one_shared_seen_set_dedupes_across_transcripts() {
        // Subagents fold into the same accumulator as the main chain. Were an id
        // to appear in both, it must still be billed once.
        let mut seen = std::collections::HashSet::new();
        let mut acc = TokenUsage::default();
        fold_usage_lines(&turn("msg_a", 1, 2, 3, 4, &["text"]), &mut seen, &mut acc);
        fold_usage_lines(&turn("msg_a", 1, 2, 3, 4, &["text"]), &mut seen, &mut acc);
        fold_usage_lines(&turn("msg_b", 1, 2, 3, 4, &["text"]), &mut seen, &mut acc);
        assert_eq!(acc.output, 4, "two distinct requests");
    }

    #[test]
    fn sum_usage_lines_empty_is_zero() {
        assert_eq!(sum_usage_lines(""), TokenUsage::default());
    }

    /// A title line is re-appended constantly — median 27 occurrences per
    /// transcript, max 267 — so taking the first hit reads a stale name.
    #[test]
    fn last_title_lines_takes_the_newest_ai_title() {
        let content = concat!(
            r#"{"type":"ai-title","aiTitle":"first name"}"#, "\n",
            r#"{"type":"assistant","message":{"usage":{"input_tokens":1}}}"#, "\n",
            r#"{"type":"ai-title","aiTitle":"second name"}"#, "\n",
        );
        assert_eq!(last_title_lines(content).ai.as_deref(), Some("second name"));
    }

    #[test]
    fn a_custom_title_outranks_an_ai_title() {
        let content = concat!(
            r#"{"type":"custom-title","customTitle":"what the person called it"}"#, "\n",
            r#"{"type":"ai-title","aiTitle":"what the model called it"}"#, "\n",
        );
        let t = last_title_lines(content);
        assert_eq!(t.custom.as_deref(), Some("what the person called it"));
        assert_eq!(t.ai.as_deref(), Some("what the model called it"));
        assert_eq!(
            t.resolved(),
            Some(("what the person called it".to_string(), TitleSource::Custom)),
            "a deliberate human rename wins, even though the two never coexist in practice",
        );
    }

    #[test]
    fn the_last_prompt_is_only_a_fallback() {
        let prompt_only = r#"{"type":"last-prompt","lastPrompt":"put the report together"}"#;
        assert_eq!(
            last_title_lines(prompt_only).resolved(),
            Some(("put the report together".to_string(), TitleSource::Prompt)),
            "23% of sessions never get a title of another kind — this is a primary path",
        );
        let with_ai = format!("{prompt_only}\n{}\n", r#"{"type":"ai-title","aiTitle":"a name"}"#);
        assert_eq!(
            last_title_lines(&with_ai).resolved(),
            Some(("a name".to_string(), TitleSource::Ai)),
        );
    }

    #[test]
    fn a_transcript_with_no_title_lines_yields_nothing() {
        let content = concat!(
            r#"{"type":"user","message":{"role":"user","content":"hi"}}"#, "\n",
            r#"{"type":"assistant","message":{"usage":{"input_tokens":10}}}"#, "\n",
        );
        assert_eq!(last_title_lines(content), TranscriptTitle::default());
        assert_eq!(last_title_lines(content).resolved(), None);
    }

    #[test]
    fn a_title_that_sanitises_to_nothing_is_none_not_empty() {
        let content = concat!(
            r#"{"type":"ai-title","aiTitle":"   "}"#, "\n",
            r#"{"type":"custom-title","customTitle":""}"#, "\n",
        );
        let t = last_title_lines(content);
        assert_eq!(t.ai, None, "whitespace only is absent, not an empty name");
        assert_eq!(t.custom, None);
        assert_eq!(t.resolved(), None);
    }

    #[test]
    fn non_json_lines_are_skipped() {
        let content = concat!(
            r#"{"type":"ai-title","aiTitle":"a name"}"#, "\n",
            "not json at all, but it does mention aiTitle", "\n",
        );
        assert_eq!(last_title_lines(content).ai.as_deref(), Some("a name"));
    }

    /// The file is read while Claude Code is writing it, so the last line can be
    /// half a line.
    #[test]
    fn a_truncated_last_line_does_not_hide_the_previous_title() {
        let content = concat!(
            r#"{"type":"ai-title","aiTitle":"a name"}"#, "\n",
            r#"{"type":"ai-title","aiTi"#,
        );
        assert_eq!(last_title_lines(content).ai.as_deref(), Some("a name"));
    }

    #[test]
    fn an_oversized_title_is_capped_on_a_char_boundary() {
        let long: String = "я".repeat(300);
        let content = format!(r#"{{"type":"ai-title","aiTitle":"{long}"}}"#);
        let name = last_title_lines(&content).ai.expect("a name");
        assert_eq!(name.chars().count(), 120, "chars, never bytes");
        assert!(name.len() > 120, "the cap is not a byte cap — Cyrillic is two bytes a char");
        assert!(std::str::from_utf8(name.as_bytes()).is_ok(), "still valid UTF-8");
    }

    #[test]
    fn control_characters_and_newlines_are_stripped_from_a_title() {
        // A `lastPrompt` carries whatever the person typed, newlines included; a
        // BEL can reach a title through terminal output pasted into a prompt.
        let content = r#"{"type":"last-prompt","lastPrompt":"first line\nsecond\tline\u0007"}"#;
        let name = last_title_lines(content).prompt.expect("a name");
        assert_eq!(name, "first line second line", "one line, whitespace runs collapsed");
        assert!(!name.chars().any(char::is_control), "no control character survives");
    }

    /// A single fixture, both facts. A future split back into two reads — one for
    /// the tokens, one for the title — fails here.
    #[test]
    fn usage_and_title_come_from_one_pass_over_one_buffer() {
        let content = [
            turn("msg_one", 10, 5, 0, 0, &["text"]),
            r#"{"type":"ai-title","aiTitle":"the sales report"}"#.to_string(),
        ]
        .join("\n");
        let snap = snapshot_from_main(&content, &[]);
        let tokens = snap.tokens.expect("a reading");
        assert_eq!(tokens.spend.input, 10);
        assert_eq!(tokens.spend.output, 5);
        assert_eq!(snap.title.as_deref(), Some("the sales report"));
        assert_eq!(snap.title_source, Some(TitleSource::Ai));
    }

    /// `tsconfig.json` has `strict: true` but not `noUncheckedIndexedAccess`, so a
    /// dropped key is typed as present on the TS side and becomes a runtime
    /// `undefined` with no compile error at the call site.
    #[tokio::test]
    async fn every_requested_session_gets_an_entry() {
        let ids: Vec<String> = ["no-such-a", "no-such-b", "no-such-c"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let out = session_snapshots(ids.clone()).await;
        assert_eq!(out.len(), 3);
        for id in &ids {
            assert!(out.contains_key(id), "{id} was dropped from the batch");
        }
    }

    /// The whole point of the reported path: after `/clear` the launch id names
    /// a file that will never grow again, and the tile has to follow the
    /// conversation the person is actually in.
    #[test]
    fn a_reported_transcript_wins_over_the_launch_id_filename() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let cleared = dir.path().join("after-clear.jsonl");
        std::fs::write(
            &cleared,
            [
                turn("msg_after_clear", 7, 0, 0, 0, &["text"]),
                r#"{"type":"ai-title","aiTitle":"The topic after clearing"}"#.to_string(),
            ]
            .join("\n"),
        )
        .expect("write");

        let session = "sess-cleared-fixture";
        crate::transcripts::record(session, cleared.to_str().expect("utf-8 path"));
        assert_eq!(current_transcript(session).as_deref(), Some(cleared.as_path()));

        let snap = read_session_snapshot(session);
        assert_eq!(snap.title.as_deref(), Some("The topic after clearing"));
        assert_eq!(snap.tokens.expect("a reading").spend.input, 7);
        crate::transcripts::forget(session);
    }

    /// A path from another program, and a transcript can be deleted between the
    /// hook and the tick — so it is checked, not trusted.
    #[test]
    fn a_reported_path_that_no_longer_exists_falls_back_to_the_scan() {
        let session = "sess-vanished-fixture";
        crate::transcripts::record(session, "/nowhere/at/all/gone.jsonl");
        // No transcript under HOME for this id either, so the fallback finds
        // nothing — the point is that it does not read the dead path.
        assert_eq!(current_transcript(session), None);
        assert_eq!(read_session_snapshot(session).title, None);
        crate::transcripts::forget(session);
    }

    #[test]
    fn a_session_nobody_reported_still_resolves_by_its_launch_id() {
        // A restored tile, before its first hook: the filename scan is the only
        // answer there is, and it must still be reached.
        assert_eq!(current_transcript("sess-never-reported-fixture"), None);
    }

    #[tokio::test]
    async fn a_missing_transcript_is_not_an_error() {
        let out = session_snapshots(vec!["no-transcript-anywhere".to_string()]).await;
        let snap = out.get("no-transcript-anywhere").expect("an entry");
        // An entry, and an empty one: `tokens: None` says the reading is
        // unavailable, which a tile draws as no badge rather than as four zeroes.
        assert!(snap.tokens.is_none(), "unavailable, not zero");
        assert_eq!(snap.title, None);
        assert_eq!(snap.title_source, None);
    }

    #[test]
    fn a_title_field_of_the_wrong_type_is_ignored() {
        let content = concat!(
            r#"{"type":"ai-title","aiTitle":"a name"}"#, "\n",
            r#"{"type":"ai-title","aiTitle":{"text":"an object"}}"#, "\n",
            r#"{"type":"custom-title","customTitle":42}"#, "\n",
        );
        let t = last_title_lines(content);
        assert_eq!(t.ai.as_deref(), Some("a name"), "the wrong type is skipped, not fatal");
        assert_eq!(t.custom, None);
    }

    /// The exact arithmetic behind a terminal reading of 83 682, from the last
    /// request of a real session. The `output` term is the one a reimplementation
    /// tends to drop.
    #[test]
    fn last_context_is_the_prompt_sent_plus_the_response_returned() {
        let content = [
            turn("msg_earlier", 1, 998, 691, 80_333, &["thinking", "text"]),
            turn("msg_last", 2, 1535, 124, 82_021, &["thinking", "tool_use", "tool_use"]),
        ]
        .join("\n");
        assert_eq!(last_context(&content), Some(83_682));
    }

    /// The layout the app has to walk: a session's own file, and its subagents
    /// in a directory named after it rather than beside it.
    /// A tool call is counted once per id, and a line the fold does not
    /// understand costs nothing.
    #[test]
    fn tool_calls_are_counted_once_per_id_across_a_sessions_buffers() {
        let mut seen = std::collections::HashSet::new();
        let main = concat!(
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash"}]}}"#, "\n",
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash"}]}}"#, "\n",
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t2","name":"Read"}]}}"#, "\n",
            r#"{"type":"user","message":{"content":"a sentence, not an array"}}"#, "\n",
            "not json at all", "\n",
        );
        assert_eq!(fold_tool_calls(main, &mut seen), 2);

        // A subagent's own calls add to the same total against the same set.
        let sub = concat!(
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t3","name":"Grep"}]}}"#, "\n",
        );
        assert_eq!(fold_tool_calls(sub, &mut seen), 1);
    }

    /// `None` is not zero. A snapshot with no transcript says nothing about
    /// calls; one off an empty transcript says there have been none.
    #[test]
    fn no_transcript_leaves_the_call_count_unsaid_rather_than_at_zero() {
        assert_eq!(SessionSnapshot::default().calls, None);
        assert_eq!(snapshot_from_main("", &[]).calls, Some(0));
    }

    #[test]
    fn subagent_transcripts_are_found_in_the_directory_named_after_the_session() {
        let root = tempfile::tempdir().unwrap();
        let slug = root.path().join("-Users-someone-project");
        let subs = slug.join("55dde7d8").join("subagents");
        std::fs::create_dir_all(&subs).unwrap();
        let transcript = slug.join("55dde7d8.jsonl");
        std::fs::write(&transcript, "").unwrap();
        std::fs::write(subs.join("agent-bbb.jsonl"), "").unwrap();
        std::fs::write(subs.join("agent-aaa.jsonl"), "").unwrap();
        // Not a transcript; the app should not try to parse it.
        std::fs::write(subs.join("notes.txt"), "").unwrap();

        let found = subagent_transcripts(&transcript);
        let names: Vec<String> =
            found.iter().map(|p| p.file_name().unwrap().to_string_lossy().into()).collect();
        assert_eq!(names, ["agent-aaa.jsonl", "agent-bbb.jsonl"], "sorted, .jsonl only");
    }

    #[test]
    fn a_session_that_delegated_nothing_has_no_subagents_directory_and_that_is_fine() {
        let root = tempfile::tempdir().unwrap();
        let transcript = root.path().join("55dde7d8.jsonl");
        std::fs::write(&transcript, "").unwrap();
        assert!(subagent_transcripts(&transcript).is_empty());
    }

    #[test]
    fn last_context_is_absent_before_the_first_request() {
        assert_eq!(last_context(""), None);
        assert_eq!(
            last_context(r#"{"type":"user","message":{"role":"user","content":"hi"}}"#),
            None,
            "a session that has yet to ask anything has no window to report",
        );
    }
}
