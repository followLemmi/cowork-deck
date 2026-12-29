use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{json, Value};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // args: [prog, kind, port, session]
    if args.len() < 4 {
        return;
    }
    // `memory <port> <session> <workspace>`: the same binary, the same port, and
    // a reply. Everything about whether a search is worth running lives in the
    // app — this only carries the prompt there and prints what comes back, so
    // that no embedding model is ever loaded on the path of a message (#388).
    if args[1] == "memory" {
        memory(&args[2], &args[3], args.get(4).map(String::as_str).unwrap_or("-"));
        return;
    }
    // `gate <port> <word>`: a runtime's hook before a tool, which waits for the
    // deck's answer and refuses without one.
    if args[1] == "gate" {
        std::process::exit(gate(&args[2], &args[3]));
    }
    // `tools <port> <word>`: a server of the deck's own tools, for a runtime.
    if args[1] == "tools" {
        tools(&args[2], &args[3]);
    }
}

/// How long the app is given to answer before the prompt goes on without it.
///
/// A search spawns the sidecar and loads the model, which is seconds on a cold
/// one. This is generous enough for that and short enough that a wedged app
/// costs a pause rather than a session: nothing printed is a turn without
/// memory, which is exactly where this feature started.
const REPLY_TIMEOUT: Duration = Duration::from_secs(8);

/// Ask the app for what memory has on this prompt, and print it.
///
/// The payload is forwarded **untouched**: a prompt is arbitrary text with
/// newlines and quotes in it, and the app is the side with a reason to look
/// inside it.
///
/// The framing is one header line and then the payload to end-of-stream, which
/// is what lets the listener keep reading lines for every other kind.
fn memory(port: &str, session: &str, workspace: &str) {
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut buf = String::new();
        let _ = std::io::stdin().read_to_string(&mut buf);
        let _ = tx.send(buf);
    });
    let payload = rx.recv_timeout(Duration::from_millis(500)).unwrap_or_default();
    if payload.trim().is_empty() {
        return;
    }

    let addr = format!("127.0.0.1:{port}");
    let Ok(sock) = addr.parse() else { return };
    let Ok(mut stream) = TcpStream::connect_timeout(&sock, Duration::from_millis(300)) else {
        return;
    };
    let header = format!(
        "{}\n",
        json!({ "session": session, "kind": "memory", "workspace": workspace }),
    );
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    if stream.write_all(header.as_bytes()).is_err() {
        return;
    }
    if stream.write_all(payload.as_bytes()).is_err() {
        return;
    }
    let _ = stream.flush();
    // Half-close, so the app knows the payload is complete without needing a
    // length in the header — a length this binary would have to count in bytes
    // of somebody's UTF-8 prompt.
    let _ = stream.shutdown(std::net::Shutdown::Write);

    let _ = stream.set_read_timeout(Some(REPLY_TIMEOUT));
    let mut reply = String::new();
    if stream.read_to_string(&mut reply).is_err() {
        return;
    }
    let reply = reply.trim();
    if reply.is_empty() {
        return;
    }
    // Exit 0 with this on stdout is what folds it into the turn's context.
    println!("{reply}");
}

/// Bring what the hook was asked to the deck (`conversation/door.rs`) and print the
/// answer. It waits for as long as the deck does, which may be for a person.
///
/// **Everything that goes wrong is a no.** The hook is what keeps an agent to the
/// deck's rules, and 2 is the exit code that refuses the call, with what is on stderr
/// as the reason.
fn gate(port: &str, word: &str) -> i32 {
    let answer = (|| -> std::io::Result<String> {
        let mut asked = String::new();
        std::io::stdin().read_to_string(&mut asked)?;
        // One line of it: a line break in JSON is a space, and one in a text is escaped.
        let asked = asked.replace(['\n', '\r'], " ");
        carry(port, word, &asked)
    })();
    match answer {
        Ok(answer) if !answer.trim().is_empty() => {
            println!("{answer}");
            0
        }
        _ => {
            eprintln!("cowork-deck could not be asked about this, so it was not run.");
            2
        }
    }
}

/// Serve the deck's tools over stdin and stdout, the way the Model Context Protocol
/// has it, by carrying each request to the deck (`conversation/spawn.rs`) and its
/// answer back. One may take as long as another session's work does, so each has a
/// thread of its own. Nothing is known here of what they are.
fn tools(port: &str, word: &str) {
    let stdout = std::sync::Arc::new(std::sync::Mutex::new(std::io::stdout()));
    let mut at_it = Vec::new();
    for line in std::io::stdin().lines() {
        let Ok(line) = line else { break };
        // What has no id is a notice, and none of them changes anything here.
        let Some(id) = serde_json::from_str::<Value>(&line).ok().and_then(|m| m.get("id").cloned()) else { continue };
        let (port, word, stdout) = (port.to_string(), word.to_string(), stdout.clone());
        at_it.retain(|t: &std::thread::JoinHandle<()>| !t.is_finished());
        at_it.push(std::thread::spawn(move || {
            let answer = carry(&port, &word, &line).ok().filter(|a| !a.trim().is_empty()).unwrap_or_else(|| {
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": "cowork-deck could not be asked." } }).to_string()
            });
            if let Ok(mut out) = stdout.lock() {
                let _ = writeln!(out, "{answer}").and_then(|()| out.flush());
            }
        }));
    }
    // It wants nothing more, but may still read what it asked for.
    for t in at_it {
        let _ = t.join();
    }
}

/// Say the word and a line to the deck, and hear its answer.
fn carry(port: &str, word: &str, line: &str) -> std::io::Result<String> {
    let port = port.parse().map_err(std::io::Error::other)?;
    let mut stream = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(5))?;
    stream.write_all(format!("{word}\n{line}\n").as_bytes())?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(answer)
}
