//! The door on this machine an agent's hook asks what memory has on a prompt through
//! (#388). `cowork_report memory` is what knocks: one line that says which project is
//! asked about, then the prompt to the end of the stream, and what comes back goes
//! into the turn.

use serde::Deserialize;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Next accept-retry backoff: 50ms first, then doubling up to a 1s cap.
fn next_backoff(current: Duration) -> Duration {
    if current.is_zero() {
        Duration::from_millis(50)
    } else {
        std::cmp::min(current * 2, Duration::from_secs(1))
    }
}

/// Most a single connection may send, header and payload together.
///
/// There was no bound at all (#463). The listener is bound to 127.0.0.1, so nothing remote can
/// reach it and this is not a hardening measure against an attacker — it is a
/// bound on what one broken hook can do to the app it is talking to. A hook that
/// pipes a log file into the memory client instead of a prompt would otherwise be
/// answered by an allocation the size of the log.
///
/// 1 MiB against a real payload: a `UserPromptSubmit` hook's JSON is the prompt
/// plus a few fields, and a prompt long enough to be worth a memory search is
/// still prose — the pasted-code case that motivates the size is measured in
/// tens of kilobytes.
const MAX_CONNECTION_BYTES: u64 = 1024 * 1024;

/// How long one connection may take from accept to close.
///
/// The other half of the same fault: a read has no deadline of its own, so a client
/// that connected and then never wrote and never closed held a task for the life of
/// the process. Nothing about a legitimate connection is slow: the client half-closes
/// as soon as it has written the prompt.
///
/// 12 seconds is deliberately longer than the reporter's own 8-second
/// `REPLY_TIMEOUT`, so the client gives up on a slow search before the server
/// drops the connection under it — the failure a person sees stays "a turn
/// without memory", which is where the feature started, rather than a broken
/// pipe. The search itself is what takes the time: it loads a 470 MB embedding
/// model on the first call.
const CONNECTION_DEADLINE: Duration = Duration::from_secs(12);

/// The two bounds above, together, so a test can assert the behaviour rather
/// than the constants.
///
/// Injected rather than read from the constants directly for one reason: a test
/// of the deadline that used the real one would take twelve seconds, and a
/// twelve-second test is a test somebody deletes. The production path passes
/// `Limits::default()` and nothing else ever passes anything else.
#[derive(Clone, Copy)]
pub struct Limits {
    /// Most one connection may send, header and payload together.
    pub max_bytes: u64,
    /// How long one connection may take, from accept to close.
    pub deadline: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_bytes: MAX_CONNECTION_BYTES, deadline: CONNECTION_DEADLINE }
    }
}

/// The line a question starts with. The reporter sends more in it, for the log of
/// whoever reads it on the wire.
#[derive(Deserialize)]
struct Header {
    kind: String,
    /// A dash is a session outside a project, which asks about everything.
    #[serde(default)]
    workspace: Option<String>,
}

/// The question in what a client sent: which project, and the hook's own payload. The
/// prompt is arbitrary text, so it is everything after the first line rather than a
/// length somebody had to count in bytes of UTF-8.
fn question(sent: &[u8]) -> Option<(Option<String>, String)> {
    let sent = String::from_utf8_lossy(sent);
    let (header, payload) = sent.split_once('\n')?;
    let header: Header = serde_json::from_str(header).ok().filter(|h: &Header| h.kind == "memory")?;
    let workspace = header.workspace.filter(|w| w != "-" && !w.trim().is_empty());
    Some((workspace, payload.to_string()))
}

/// What a question is answered with. Nothing is a turn without memory, which is where
/// this started rather than a fault.
pub trait Answer: Fn(Option<&str>, &str) -> Option<String> + Send + Sync + 'static {}
impl<F: Fn(Option<&str>, &str) -> Option<String> + Send + Sync + 'static> Answer for F {}

/// Listen on 127.0.0.1 and answer from the memory of this machine. Says which port.
pub async fn start() -> std::io::Result<u16> {
    start_with(crate::memory::prompt_context, Limits::default()).await
}

/// [`start`] with the answer and the bounds named. See `Limits`.
async fn start_with(answer: impl Answer, limits: Limits) -> std::io::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = listener.local_addr()?.port();
    let answer = std::sync::Arc::new(answer);
    tokio::spawn(async move {
        let mut backoff = Duration::ZERO;
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                backoff = next_backoff(backoff);
                tokio::time::sleep(backoff).await;
                continue;
            };
            backoff = Duration::ZERO;
            let answer = answer.clone();
            // Dropped mid-read when its time is up: nothing here holds a lock across an
            // await, and half a question is none.
            tokio::spawn(tokio::time::timeout(limits.deadline, async move {
                let (rd, mut wr) = stream.split();
                let mut sent = Vec::new();
                rd.take(limits.max_bytes).read_to_end(&mut sent).await.ok();
                let Some((workspace, payload)) = question(&sent) else { return };
                // Off the runtime: a search spawns the sidecar and loads the model, which
                // on a worker thread would stall everybody else behind one prompt.
                let said = tokio::task::spawn_blocking(move || answer(workspace.as_deref(), &payload)).await;
                if let Ok(Some(text)) = said {
                    let _ = wr.write_all(text.as_bytes()).await;
                }
                // Closed either way: the hook waits for the end of the stream.
                let _ = wr.shutdown().await;
            }));
        }
    });
    Ok(port)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpStream;

    /// Ask, and hear the whole answer.
    async fn ask(port: u16, sent: &[u8]) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        stream.write_all(sent).await.unwrap();
        stream.shutdown().await.unwrap();
        let mut said = String::new();
        stream.read_to_string(&mut said).await.unwrap();
        said
    }

    fn echo(workspace: Option<&str>, payload: &str) -> Option<String> {
        Some(format!("{workspace:?} {payload}"))
    }

    /// The prompt is the rest of the stream as it is, line breaks and all.
    #[tokio::test]
    async fn a_question_is_answered_with_its_project_and_the_whole_prompt() {
        let port = start_with(echo, Limits::default()).await.unwrap();
        let said = ask(port, b"{\"session\":\"s\",\"kind\":\"memory\",\"workspace\":\"ws-1\"}\none\ntwo\n").await;
        assert_eq!(said, "Some(\"ws-1\") one\ntwo\n");
    }

    /// Asked outside a project is asked about everything, however that is spelled.
    #[tokio::test]
    async fn a_dash_and_nothing_are_no_project() {
        let port = start_with(echo, Limits::default()).await.unwrap();
        assert_eq!(ask(port, b"{\"kind\":\"memory\",\"workspace\":\"-\"}\np").await, "None p");
        assert_eq!(ask(port, b"{\"kind\":\"memory\"}\np").await, "None p");
    }

    /// Nothing to say, and nothing that was a question: the connection closes, and the
    /// door stays open for the next.
    #[tokio::test]
    async fn no_answer_closes_the_connection_and_the_next_is_heard() {
        let nothing = |w: Option<&str>, _: &str| w.map(str::to_string);
        let port = start_with(nothing, Limits::default()).await.unwrap();
        assert_eq!(ask(port, b"{\"kind\":\"memory\"}\np").await, "");
        for junk in [&b""[..], b"not json\np", b"{\"kind\":\"working\",\"session\":\"s\"}\np", b"\xff\xfe\n"] {
            assert_eq!(ask(port, junk).await, "");
        }
        assert_eq!(ask(port, b"{\"kind\":\"memory\",\"workspace\":\"w\"}\np").await, "w");
    }

    /// A client that connects, says nothing, and never closes.
    ///
    /// Before the deadline this held a task for the life of the process
    /// (#463): a half-open TCP connection produces no error. The listener is on
    /// 127.0.0.1 so nothing remote can do it, but a hook that spawns and hangs is
    /// an ordinary local accident.
    ///
    /// Asserted through the close rather than through a leak count: the server
    /// dropping its end is the observable consequence, and it is the one a
    /// hung client would not produce.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_client_that_never_writes_is_dropped_at_the_deadline() {
        let limits = Limits { deadline: Duration::from_millis(200), ..Limits::default() };
        let port = start_with(echo, limits).await.unwrap();

        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        // Nothing written, nothing shut down: the client is simply gone.
        let mut body = Vec::new();
        let closed = tokio::time::timeout(
            Duration::from_secs(3),
            tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut body),
        )
        .await;
        assert!(
            matches!(closed, Ok(Ok(_))),
            "the connection must be dropped at its deadline; without one this waits forever",
        );
        assert!(body.is_empty(), "a silent client is answered with nothing");
    }

    /// A payload past the cap ends the connection instead of growing the allocation: a
    /// hook piping a log file where a prompt belongs would otherwise be answered with one
    /// the size of the log.
    #[tokio::test(flavor = "multi_thread")]
    async fn what_is_past_the_cap_is_not_read() {
        let limits = Limits { max_bytes: 4096, deadline: Duration::from_secs(3) };
        let port = start_with(echo, limits).await.unwrap();
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        // Ten times the cap, and never a newline. The write may block or be reset once
        // the server stops reading, and the read may end either way: what is ruled out
        // is that neither ever does.
        let _ = tokio::time::timeout(Duration::from_secs(3), stream.write_all(&vec![b'x'; 40_960])).await;
        let mut said = Vec::new();
        let ended = tokio::time::timeout(Duration::from_secs(2), stream.read_to_end(&mut said)).await;
        assert!(ended.is_ok(), "the connection must end at the cap");
        assert!(said.is_empty());
    }

    /// The reporter gives up before the server drops the connection under it.
    ///
    /// Both numbers are chosen against each other: `cowork_report`'s
    /// `REPLY_TIMEOUT` is 8 seconds, and a server deadline shorter than that
    /// would turn a slow search — the first one loads a 470 MB model — into a
    /// broken pipe in the hook instead of a turn without memory.
    #[test]
    fn the_deadline_outlasts_the_reporters_own_reply_timeout() {
        assert!(
            CONNECTION_DEADLINE > Duration::from_secs(8),
            "the client must time out first; see REPLY_TIMEOUT in bin/cowork_report.rs",
        );
    }

    #[test]
    fn backoff_grows_and_caps() {
        assert_eq!(next_backoff(Duration::ZERO), Duration::from_millis(50));
        assert_eq!(next_backoff(Duration::from_millis(50)), Duration::from_millis(100));
        assert_eq!(next_backoff(Duration::from_millis(800)), Duration::from_secs(1));
        assert_eq!(next_backoff(Duration::from_secs(1)), Duration::from_secs(1));
    }
}
