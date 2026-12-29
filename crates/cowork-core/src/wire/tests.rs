//! The protocol driven end to end over an in-memory pipe.

use super::client::{self, Arrival, Arrivals, Client};
use super::frame::{self, Frame, Read};
use super::hello::{Hello, Refused, PROTOCOL};
use super::hub::Hub;
use super::message::{Code, WireError};
use super::output::OutputLog;
use super::server::{self, Answer, Closed, Peer, Service};
use crate::events::{EventSink, StatePayload};
use crate::model::SessionState;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

/// A service whose methods are the cases the protocol has to carry.
#[derive(Default)]
struct Fixture {
    begun: Mutex<Vec<Value>>,
    gate: Arc<Notify>,
    log: Arc<OutputLog>,
}

impl Service for Fixture {
    fn call(&self, peer: &Peer, method: &str, params: Value) -> Answer {
        self.begun.lock().unwrap().push(params.clone());
        let now = |r: Result<Value, WireError>| -> Answer { Box::pin(async move { r }) };
        match method {
            "echo" => now(Ok(params)),
            "stale" => now(Err(crate::ownership::NOT_OWNER.to_string().into())),
            "slow" => {
                let gate = self.gate.clone();
                Box::pin(async move {
                    gate.notified().await;
                    Ok(json!("at last"))
                })
            }
            "huge" => now(Ok(json!("x".repeat(frame::MAX)))),
            "panics" => panic!("as asked"),
            "panics later" => Box::pin(async { panic!("as asked") }),
            "attach" => {
                let ok = peer.attach("s", self.log.clone(), params["from"].as_u64().unwrap_or(0));
                now(Ok(json!(ok)))
            }
            other => now(Err(WireError::new(Code::UnknownMethod, other))),
        }
    }
}

struct Pair {
    client: Client,
    arrivals: Arrivals,
    peer: Peer,
    service: Arc<Fixture>,
    served: JoinHandle<Closed>,
}

/// A client and a core joined by a pipe that holds `room` bytes.
async fn joined(room: usize) -> Pair {
    let (near, far) = tokio::io::duplex(room);
    let service = Arc::new(Fixture::default());
    let (me, core) = (Hello::client("1.0.0"), Hello::core("1.0.0"));
    let (conn, connected) = tokio::join!(server::accept(far, &core), client::connect(near, &me));
    let (conn, (client, arrivals, _)) = (conn.unwrap(), connected.unwrap());
    let peer = conn.peer();
    let served = tokio::spawn(conn.serve(service.clone()));
    Pair { client, arrivals, peer, service, served }
}

/// A core being served, and the bare stream of somebody who writes frames by hand.
async fn by_hand() -> (DuplexStream, JoinHandle<Closed>) {
    let (mut near, far) = tokio::io::duplex(64 * 1024);
    let (me, core) = (Hello::client("1.0.0"), Hello::core("1.0.0"));
    let (conn, greeted) = tokio::join!(server::accept(far, &core), super::hello::exchange(&mut near, &me));
    greeted.unwrap();
    let served = tokio::spawn(conn.unwrap().serve(Arc::new(Fixture::default())));
    (near, served)
}

async fn control(from: &mut DuplexStream) -> Value {
    match frame::read(from).await.unwrap() {
        Read::Frame(Frame::Control(json)) => serde_json::from_slice(&json).unwrap(),
        other => panic!("expected control, got {other:?}"),
    }
}

fn request(id: u64, method: &str) -> Vec<u8> {
    Frame::Control(json!({ "id": id, "method": method, "params": id }).to_string().into_bytes()).encode()
}

/* --- The greeting --------------------------------------------------------- */

#[tokio::test]
async fn a_client_learns_what_machine_the_core_is_on() {
    let (near, far) = tokio::io::duplex(1024);
    let (me, core) = (Hello::client("0.6.0"), Hello::core("0.6.1"));
    let (conn, connected) = tokio::join!(server::accept(far, &core), client::connect(near, &me));
    // Different releases, one protocol: that is a pair that works.
    assert_eq!(conn.unwrap().client, me);
    assert_eq!(connected.unwrap().2.platform, Some(crate::core::platform::host_platform()));
}

#[tokio::test]
async fn two_versions_refuse_each_other_and_say_which_to_update() {
    let (near, far) = tokio::io::duplex(1024);
    let me = Hello::client("0.6.0");
    let mut newer = Hello::core("0.9.0");
    newer.protocol = PROTOCOL + 1;
    let (conn, connected) = tokio::join!(server::accept(far, &newer), client::connect(near, &me));

    let here = connected.err().unwrap().to_string();
    assert!(here.contains("0.6.0 here") && here.contains("0.9.0 there"), "{here}");
    assert!(here.ends_with("Update this side."), "{here}");
    let there = conn.err().unwrap().to_string();
    assert!(there.ends_with("Update the other side."), "{there}");
}

/// The greeting of a version nobody has written yet. Whatever it has become, the
/// answer has to be "update" and not "that is not a deck".
#[tokio::test]
async fn a_greeting_from_the_future_is_still_understood_as_one() {
    let (near, mut far) = tokio::io::duplex(1024);
    let json = br#"{"protocol":99,"version":"9.0","platform":["changed"],"more":{}}"#;
    far.write_all(b"cowork-deck\n").await.unwrap();
    far.write_all(&(json.len() as u32).to_be_bytes()).await.unwrap();
    far.write_all(json).await.unwrap();
    let refused = client::connect(near, &Hello::client("0.6.0")).await.err().unwrap();
    assert_eq!(refused, Refused::Version {
        ours: (PROTOCOL, "0.6.0".into()), theirs: (99, "9.0".into()),
    });
}

/// What a shell profile does to a connection over ssh.
#[tokio::test]
async fn a_banner_is_not_mistaken_for_a_deck() {
    let (near, mut far) = tokio::io::duplex(1024);
    far.write_all(b"Welcome to Ubuntu").await.unwrap();
    let refused = client::connect(near, &Hello::client("0.6.0")).await.err().unwrap();
    assert_eq!(refused, Refused::NotADeck);
}

#[tokio::test(start_paused = true)]
async fn a_stranger_that_says_nothing_is_not_waited_for_for_ever() {
    let (near, _far) = tokio::io::duplex(1024);
    let refused = server::accept(near, &Hello::core("0.6.0")).await.err().unwrap();
    assert_eq!(refused, Refused::Silent);
}

#[tokio::test]
async fn a_far_end_that_hangs_up_is_told_apart_from_a_silent_one() {
    let (near, far) = tokio::io::duplex(1024);
    drop(far);
    let refused = client::connect(near, &Hello::client("0.6.0")).await.err().unwrap();
    assert!(matches!(refused, Refused::Gone(_)), "{refused:?}");
}

/* --- Requests and events -------------------------------------------------- */

#[tokio::test]
async fn a_call_returns_what_the_core_returned() {
    let p = joined(1024).await;
    assert_eq!(p.client.call("echo", json!({"a": [1, null, "я"]})).await, Ok(json!({"a": [1, null, "я"]})));
    assert_eq!(p.client.call("echo", Value::Null).await, Ok(Value::Null));
}

#[tokio::test]
async fn a_refusal_arrives_as_something_to_branch_on() {
    let p = joined(1024).await;
    assert_eq!(p.client.call("stale", Value::Null).await.unwrap_err().code, Code::NotOwner);
    assert_eq!(p.client.call("nope", Value::Null).await.unwrap_err().code, Code::UnknownMethod);
}

/// Typing and a `gh` that hangs go over one connection.
#[tokio::test]
async fn requests_begin_in_order_and_a_slow_one_holds_up_nobody() {
    let p = joined(1024).await;
    let slow = p.client.call("slow", json!(0));
    let quick = async {
        for i in 1..50 {
            assert_eq!(p.client.call("echo", json!(i)).await, Ok(json!(i)));
        }
        p.service.gate.notify_one();
    };
    // `join` polls in the order given, which is the order they are sent in.
    let (slow, ()) = tokio::join!(slow, quick);
    assert_eq!(slow, Ok(json!("at last")));
    assert_eq!(*p.service.begun.lock().unwrap(), (0..50).map(|i| json!(i)).collect::<Vec<_>>());
}

#[tokio::test]
async fn a_method_that_panics_is_one_failed_call() {
    let p = joined(1024).await;
    for method in ["panics", "panics later"] {
        let e = p.client.call(method, Value::Null).await.unwrap_err();
        assert_eq!(e.code, Code::Failed);
        assert!(e.message.contains(method), "{e}");
    }
    assert_eq!(p.client.call("echo", json!(1)).await, Ok(json!(1)));
}

#[tokio::test]
async fn what_is_too_long_to_send_is_an_error_and_not_a_silence() {
    let p = joined(1024 * 1024).await;
    assert_eq!(p.client.call("huge", Value::Null).await.unwrap_err().code, Code::TooLarge);
    let long = json!("x".repeat(frame::MAX));
    assert_eq!(p.client.call("echo", long).await.unwrap_err().code, Code::TooLarge);
    assert_eq!(p.client.call("echo", json!(1)).await, Ok(json!(1)));
}

#[tokio::test]
async fn an_event_reaches_every_client_that_is_attached() {
    let hub = Hub::default();
    let (mut a, mut b, gone) = (joined(1024).await, joined(1024).await, joined(1024).await);
    for p in [&a, &b, &gone] {
        hub.join(p.peer.clone());
    }
    drop(gone.client);
    assert_eq!(gone.served.await.unwrap(), Closed::Ended);

    hub.session_state(StatePayload { session: "s".into(), state: SessionState::Working });
    hub.memory_changed();
    for p in [&mut a, &mut b] {
        assert_eq!(p.arrivals.recv().await, Some(Arrival::Event {
            event: "session://state".into(),
            data: json!({"session": "s", "state": SessionState::Working}),
        }));
        assert_eq!(p.arrivals.recv().await, Some(Arrival::Event {
            event: "memory://changed".into(), data: Value::Null,
        }));
    }
}

#[tokio::test]
async fn a_call_without_an_answer_fails_when_the_connection_goes() {
    let p = joined(1024).await;
    let asked = tokio::join!(p.client.call("slow", Value::Null), async {
        tokio::task::yield_now().await;
        p.served.abort();
    });
    assert_eq!(asked.0.unwrap_err().code, Code::Closed);
    assert_eq!(p.client.call("echo", Value::Null).await.unwrap_err().code, Code::Closed);
}

/* --- Frames that make no sense -------------------------------------------- */

#[tokio::test]
async fn a_bad_frame_is_refused_and_the_next_one_is_served() {
    let (mut near, served) = by_hand().await;
    let control_frame = |body: &str| Frame::Control(body.as_bytes().to_vec()).encode();
    let oversized = {
        let mut f = ((frame::MAX + 2) as u32).to_be_bytes().to_vec();
        f.push(1);
        f.resize(4 + frame::MAX + 2, b'x');
        f
    };
    let output = Frame::Output { session: "s".into(), offset: 0, bytes: vec![1] }.encode();
    let cases: [(&str, Vec<u8>, &str); 7] = [
        ("not JSON", control_frame("{oh"), "not JSON"),
        ("not a request", control_frame("[1, 2]"), "not a request"),
        ("no kind", vec![0, 0, 0, 0], "empty frame"),
        ("unknown kind", vec![0, 0, 0, 3, 77, 1, 2], "unknown kind 77"),
        ("output with no header", vec![0, 0, 0, 2, 2, 9], "its own header"),
        ("output the wrong way", output, "only the core"),
        ("oversized", oversized, "the most is"),
    ];
    for (i, (name, bytes, why)) in cases.into_iter().enumerate() {
        near.write_all(&bytes).await.unwrap();
        let said = control(&mut near).await;
        assert!(said["refused"].as_str().unwrap().contains(why), "{name}: {said}");
        near.write_all(&request(i as u64, "echo")).await.unwrap();
        assert_eq!(control(&mut near).await, json!({"id": i, "ok": i}), "after {name}");
    }
    // An id that could be read is answered, so that its caller is not left waiting.
    near.write_all(&control_frame(r#"{"id": 9, "method": 5}"#)).await.unwrap();
    let said = control(&mut near).await;
    assert_eq!((&said["id"], &said["error"]["code"]), (&json!(9), &json!("bad-params")));

    drop(near);
    assert_eq!(served.await.unwrap(), Closed::Ended);
}

#[tokio::test]
async fn a_stream_that_ends_inside_a_frame_was_cut() {
    let (mut near, served) = by_hand().await;
    near.write_all(&request(1, "echo")[..9]).await.unwrap();
    drop(near);
    assert_eq!(served.await.unwrap(), Closed::Cut);
}

/// Whatever arrives, reading it ends in a frame, a refusal or an error.
#[tokio::test]
async fn noise_is_survived() {
    let mut n = 0x2545_F491u32;
    for _ in 0..2000 {
        let noise: Vec<u8> = (0..64)
            .map(|i| {
                n ^= n << 13;
                n ^= n >> 17;
                n ^= n << 5;
                // Lengths mostly small, or every frame would run past the end.
                if i % 8 < 3 { 0 } else { n as u8 }
            })
            .collect();
        let mut from = &noise[..];
        while let Ok(Read::Frame(_) | Read::Refused(_)) = frame::read(&mut from).await {}
    }
}

/* --- A link slower than the work ------------------------------------------ */

/// Read a session's output to its end, checking the bytes against `expect`, and
/// return how many were missed.
async fn read_to_end(arrivals: &mut Arrivals, expect: impl Fn(u64) -> u8) -> (u64, u64) {
    let (mut at, mut missed) = (0, 0);
    loop {
        match arrivals.recv().await.expect("the connection went before the output ended") {
            Arrival::Output { offset, bytes, .. } => {
                assert!(offset >= at, "output went backwards, from {at} to {offset}");
                missed += offset - at;
                for (i, b) in bytes.iter().enumerate() {
                    assert_eq!(*b, expect(offset + i as u64), "at {}", offset + i as u64);
                }
                at = offset + bytes.len() as u64;
            }
            Arrival::OutputEnd { offset, .. } => {
                missed += offset - at;
                return (offset, missed);
            }
            _ => {}
        }
    }
}

/// The policy, with a real process: it prints thirty megabytes to a client that
/// reads nothing, and finishes as if nobody were there.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_does_not_read_never_holds_up_the_session() {
    use crate::events::recording::Heard;
    const TOTAL: u64 = 30_000_000;
    let mut p = joined(4096).await;
    let (core, heard, dir) = crate::core::tests::bare();
    p.client.call("attach", Value::Null).await.unwrap();

    let log = p.service.log.clone();
    core.start_command_session(
        "laptop", "s".into(), dir.path().display().to_string(),
        format!("yes 1234567 | tr '\\n' ' ' | head -c {TOTAL}"), 80, 24, move |b| log.write(&b),
    ).unwrap();
    // Nothing is taken from `arrivals` in here.
    let finished = async {
        while !heard.heard().iter().any(|h| matches!(h, Heard::SessionExit(_))) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        while p.service.log.read(TOTAL, 1) != super::output::Chunk::Wait
            || p.service.log.read(TOTAL - 1, 1) == super::output::Chunk::Wait {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(60), finished).await.expect("the session was held up");
    p.service.log.end();

    let (end, missed) = read_to_end(&mut p.arrivals, |at| b"1234567 "[(at % 8) as usize]).await;
    assert_eq!(end, TOTAL);
    let kept = super::output::KEEP as u64;
    assert!(missed > 0 && missed < TOTAL - kept / 2, "missed {missed} of {TOTAL}");
}

#[tokio::test]
async fn a_client_that_keeps_up_misses_nothing() {
    let mut p = joined(4096).await;
    p.client.call("attach", Value::Null).await.unwrap();
    let log = p.service.log.clone();
    let write = async {
        for i in 0..500u64 {
            log.write(&(0..4000).map(|j| ((i * 4000 + j) % 251) as u8).collect::<Vec<_>>());
            tokio::task::yield_now().await;
        }
        log.end();
    };
    let ((), read) = tokio::join!(write, read_to_end(&mut p.arrivals, |at| (at % 251) as u8));
    assert_eq!(read, (2_000_000, 0));
}

/// Coming back after the connection was lost: the client says where it was.
#[tokio::test]
async fn a_client_that_returns_goes_on_from_where_it_was() {
    let mut p = joined(4096).await;
    p.service.log.write(b"before after");
    p.client.call("attach", json!({"from": 7})).await.unwrap();
    assert_eq!(p.arrivals.recv().await, Some(Arrival::Output {
        session: "s".into(), offset: 7, bytes: b"after".to_vec(),
    }));
}

/// An answer does not stand behind the backlog, which is what makes typing into a
/// session usable while it prints.
#[tokio::test]
async fn control_overtakes_output() {
    let mut p = joined(4096).await;
    p.service.log.write(&vec![b'x'; 1_000_000]);
    p.client.call("attach", Value::Null).await.unwrap();
    let answered = p.client.call("echo", json!(1));
    let mut before = 0;
    tokio::pin!(answered);
    loop {
        tokio::select! {
            biased;
            a = &mut answered => { assert_eq!(a, Ok(json!(1))); break }
            Some(Arrival::Output { bytes, .. }) = p.arrivals.recv() => before += bytes.len(),
        }
    }
    assert!(before <= 8 * 16 * 1024, "the answer waited behind {before} bytes");
}

#[tokio::test]
async fn one_loud_session_does_not_silence_another() {
    let mut p = joined(4096).await;
    let quiet = Arc::new(OutputLog::default());
    p.service.log.write(&vec![b'x'; 1_000_000]);
    quiet.write(b"hello");
    p.client.call("attach", Value::Null).await.unwrap();
    assert!(p.peer.attach("quiet", quiet, 0));
    let mut before = 0;
    while let Some(Arrival::Output { session, bytes, .. }) = p.arrivals.recv().await {
        if session == "quiet" {
            break;
        }
        before += bytes.len();
    }
    assert!(before < 200_000, "a quiet session waited behind {before} bytes");
}

/// Losing one event in silence is worse than losing the connection.
#[tokio::test]
async fn a_client_whose_events_pile_up_is_disconnected() {
    let p = joined(4096).await;
    let hub = Hub::default();
    hub.join(p.peer.clone());
    let data = "x".repeat(1000);
    let mut sent = 0;
    while p.peer.is_open() {
        hub.schedule_broken(data.clone());
        sent += 1;
        assert!(sent < 10_000, "nothing limits what is queued for it");
    }
    assert_eq!(p.served.await.unwrap(), Closed::TooSlow);
    // And the peer goes on being safe to hold.
    hub.schedule_broken(data.clone());
    assert!(p.peer.attach("s", p.service.log.clone(), 0));
}
