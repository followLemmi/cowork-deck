use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};

/// `cowork_report memory`, given a hook's payload, with `answer` from the deck. What the
/// deck was sent, and what it printed.
fn memory(payload: &'static [u8], answer: &'static str) -> (String, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let deck = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut sent = String::new();
        stream.read_to_string(&mut sent).unwrap();
        stream.write_all(answer.as_bytes()).unwrap();
        sent
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_cowork_report"))
        .args(["memory", &port, "sess-1", "ws-1"])
        .stdin(Stdio::piped()).stdout(Stdio::piped())
        .spawn().unwrap();
    child.stdin.take().unwrap().write_all(payload).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    (deck.join().unwrap(), String::from_utf8(out.stdout).unwrap())
}

/// The payload goes as it is, after one line that says who asks.
#[test]
fn the_memory_client_carries_the_payload_and_prints_the_answer() {
    let (sent, said) = memory(b"{\"prompt\":\"one\\ntwo\"}\nmore", "what is known\n");
    let (header, payload) = sent.split_once('\n').unwrap();
    let header: serde_json::Value = serde_json::from_str(header).unwrap();
    assert_eq!(header, serde_json::json!({ "session": "sess-1", "kind": "memory", "workspace": "ws-1" }));
    assert_eq!(payload, "{\"prompt\":\"one\\ntwo\"}\nmore");
    assert_eq!(said, "what is known\n");
    assert_eq!(memory(b"{}", "").1, "", "nothing known is nothing printed");
}

/// A deck that is gone costs a turn its memory and nothing else.
#[test]
fn the_memory_client_is_quiet_with_no_deck() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port().to_string();
    let mut child = Command::new(env!("CARGO_BIN_EXE_cowork_report"))
        .args(["memory", &port, "s", "-"])
        .stdin(Stdio::piped()).stdout(Stdio::piped())
        .spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"{}").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success() && out.stdout.is_empty());
}

/// `cowork_report gate`, asked about a call by a runtime, with `answer` from the deck.
fn gate(answer: Option<&'static str>) -> (Option<i32>, String, String) {
    use std::io::Write;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let deck = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
        let asked = format!("{} {}", lines.next().unwrap().unwrap(), lines.next().unwrap().unwrap());
        if let Some(answer) = answer {
            stream.write_all(answer.as_bytes()).unwrap();
        }
        asked
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_cowork_report"))
        .args(["gate", &port.to_string(), "word"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"{\n\"tool_name\": \"Bash\"}\n").unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.code(), String::from_utf8(out.stdout).unwrap(), deck.join().unwrap())
}

/// Codex takes 2 for a refusal, and the hook is what holds it to the deck's rules.
#[test]
fn the_gate_passes_the_answer_on_and_refuses_without_one() {
    let (code, said, asked) = gate(Some("{\"a\":1}"));
    assert_eq!((code, said.trim()), (Some(0), "{\"a\":1}"));
    assert_eq!(asked.split_whitespace().collect::<String>(), "word{\"tool_name\":\"Bash\"}");
    assert_eq!(gate(None).0, Some(2), "closed without an answer");
    let nobody = Command::new(env!("CARGO_BIN_EXE_cowork_report")).args(["gate", "1", "word"]).stdin(Stdio::null()).output().unwrap();
    assert_eq!(nobody.status.code(), Some(2), "nobody there");
}
