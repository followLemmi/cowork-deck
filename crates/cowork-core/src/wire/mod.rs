//! The wire protocol between the core and whoever is attached to it (#280).
//!
//! It needs one ordered duplex stream of bytes and nothing else from what
//! carries it: a Unix socket for the window on this machine, an `iroh` stream for
//! another one, the two pipes of an `ssh` (ADR-0023). Who may connect is settled
//! below it, before the first byte; by the time [`server::accept`] is called the
//! far end is already trusted to run commands here.
//!
//! # The stream
//!
//! Each side first sends a **greeting**: the twelve bytes `cowork-deck\n`, then a
//! length and that much JSON. See [`hello`]; its shape can never change, because
//! it is how two versions that share nothing else find that out.
//!
//! After it, frames, in both directions:
//!
//! ```text
//! length  u32, big-endian, counting what follows it
//! kind    u8
//! body    length - 1 bytes
//! ```
//!
//! | kind | body | who sends it |
//! |---|---|---|
//! | 1, control | one JSON object | both |
//! | 2, output | session, offset, bytes | the core |
//! | 3, end of output | session, offset | the core |
//!
//! A control body is one of:
//!
//! ```json
//! {"id": 7, "method": "write_session", "params": {"session": "s", "data": "ls\n"}}
//! {"id": 7, "ok": null}
//! {"id": 7, "error": {"code": "not-owner", "message": "..."}}
//! {"event": "session://state", "data": {"session": "s", "state": "working"}}
//! {"refused": "a frame of 9000000 bytes, and the most is 8388608"}
//! ```
//!
//! The session's tools of ADR-0026 are to speak this too, as a client with fewer
//! methods. The reporter's hooks (`listener`) stay a separate line of JSON: they are
//! a process per event that must never hold up an agent, and they expect no answer.
//!
//! # Order
//!
//! - Requests **begin** in the order they were sent, and may finish in any. Two
//!   keystrokes cannot swap, and a slow `gh` does not hold up either. What
//!   "begin" covers is on [`server::Service`].
//! - One session's output arrives in order.
//! - Control overtakes output, so that an answer or a "needs you" does not stand
//!   behind a build log. An exit can therefore arrive before the last of what the
//!   process printed. Kind 3 is what says the output itself is complete.
//!
//! # When the link is slower than the work
//!
//! **An agent is never slowed down by somebody watching it.** The alternative,
//! letting a full queue block the thread that drains the pty, would stop a build
//! on one machine because a phone on another went into a tunnel. So a queue has to
//! give, and each kind of traffic gives differently:
//!
//! - **Output skips.** It is not queued per client at all. A session keeps its last
//!   [`output::KEEP`] bytes, every client has a position in them, and the connection
//!   reads from there when it has room. A client that falls further behind than that
//!   is moved forward to the oldest byte still kept. Frames carry their offset, so
//!   the jump is visible: an offset that is not where the last frame ended is
//!   exactly that many bytes missed, and the terminal should be cleared before
//!   drawing on. However many clients there are and however slow, a session costs
//!   one buffer.
//! - **Events are never dropped in silence.** A client whose unsent events pass
//!   [`server::MAX_UNSENT_EVENTS`] is disconnected. It reconnects and reads the
//!   state afresh, which is correct; going on without one "needs you" would not be.
//! - **Answers wait.** They are held to one frame's worth at a time, and at
//!   most [`server::MAX_IN_FLIGHT`] requests run at once. Past that the core stops
//!   reading, and the client that is asking too fast is the one that waits.
//!
//! # A bad frame
//!
//! Every frame carries its length, so a frame that makes no sense can be stepped
//! over: the sender is told with `refused`, or with an `error` when the request's id
//! could be read, and the connection goes on. An oversized one is discarded as it
//! arrives, never held. Only a greeting that is wrong, or a stream that ends
//! half-way through a frame, ends a connection.
//!
//! # What this does not do yet
//!
//! One stream means a large answer delays whatever is behind it, for as long as it
//! takes to send. That is bounded by [`frame::MAX`], and it is why files and the
//! remote browser are to get streams of their own rather than a method here.

pub mod client;
pub mod frame;
pub mod hello;
pub mod hub;
pub mod message;
pub mod output;
pub mod server;

#[cfg(test)]
mod tests;
