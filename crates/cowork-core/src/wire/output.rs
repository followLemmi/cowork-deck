//! What a session printed, kept by offset.
//!
//! One buffer per session and none per client: see the backpressure section of
//! [`crate::wire`]. The same buffer is what a client that was away reads on its
//! return (#289), since a position that is behind is a position that is behind,
//! whatever made it so.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, Weak};
use tokio::sync::Notify;

/// How much of a session's output is kept. At 2 MB it is roughly ten thousand
/// lines of an ordinary log, or an agent's screen redrawn some hundreds of times.
pub const KEEP: usize = 2 * 1024 * 1024;

/// A session's output: the last of it, and how much there has been.
pub struct OutputLog {
    kept: Mutex<Kept>,
    keep: usize,
}

#[derive(Default)]
struct Kept {
    bytes: VecDeque<u8>,
    /// How much was ever written, which is the offset of the next byte.
    end: u64,
    ended: bool,
    /// Whoever is sending this somewhere. Weak, so a connection that has gone
    /// leaves nothing behind but an entry the next write sweeps out.
    readers: Vec<Weak<Notify>>,
}

/// What [`OutputLog::read`] found at a position.
#[derive(Debug, PartialEq)]
pub enum Chunk {
    /// Bytes, and the offset of the first. Later than what was asked for when the
    /// bytes in between are no longer kept.
    Bytes(u64, Vec<u8>),
    /// Nothing yet.
    Wait,
    /// There will be nothing more. The offset is where the output ended.
    End(u64),
}

impl Default for OutputLog {
    fn default() -> OutputLog {
        OutputLog::keeping(KEEP)
    }
}

impl OutputLog {
    pub fn keeping(keep: usize) -> OutputLog {
        OutputLog { kept: Default::default(), keep }
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Add to it. Called from the thread that drains the pty, and waits for
    /// nobody: the lock is only ever held for a copy.
    pub fn write(&self, bytes: &[u8]) {
        let mut k = self.kept();
        k.end += bytes.len() as u64;
        let bytes = &bytes[bytes.len().saturating_sub(self.keep)..];
        let over = (k.bytes.len() + bytes.len()).saturating_sub(self.keep);
        k.bytes.drain(..over);
        k.bytes.extend(bytes);
        k.wake();
    }

    /// Say that there will be no more.
    pub fn end(&self) {
        let mut k = self.kept();
        k.ended = true;
        k.wake();
    }

    /// Up to `most` bytes from `offset` on.
    pub fn read(&self, offset: u64, most: usize) -> Chunk {
        let k = self.kept();
        let oldest = k.end - k.bytes.len() as u64;
        // Past the end is a position from another life of this session, before the
        // core restarted. It says nothing about what the reader has seen of this
        // one, so it starts over.
        let from = if offset > k.end { oldest } else { offset.max(oldest) };
        if from == k.end {
            return if k.ended { Chunk::End(k.end) } else { Chunk::Wait };
        }
        let skip = (from - oldest) as usize;
        let take = most.min(k.bytes.len() - skip);
        Chunk::Bytes(from, k.bytes.range(skip..skip + take).copied().collect())
    }

    /// Wake `reader` whenever there is something new.
    pub(super) fn watch(&self, reader: &Arc<Notify>) {
        let mut k = self.kept();
        let reader = Arc::downgrade(reader);
        // Once each: a client may attach to one session many times over.
        if !k.readers.iter().any(|r| r.ptr_eq(&reader)) {
            k.readers.push(reader);
        }
    }
}

impl Kept {
    fn wake(&mut self) {
        self.readers.retain(|r| match r.upgrade() {
            Some(r) => {
                r.notify_one();
                true
            }
            None => false,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(log: &OutputLog, from: u64) -> Chunk {
        log.read(from, usize::MAX)
    }

    #[test]
    fn what_was_written_is_read_from_where_the_reader_is() {
        let log = OutputLog::keeping(8);
        assert_eq!(all(&log, 0), Chunk::Wait);
        log.write(b"abcdef");
        assert_eq!(log.read(0, 4), Chunk::Bytes(0, b"abcd".to_vec()));
        assert_eq!(all(&log, 4), Chunk::Bytes(4, b"ef".to_vec()));
        assert_eq!(all(&log, 6), Chunk::Wait);
    }

    /// The offset moving is the whole of how a reader learns that it missed
    /// something, so it has to be the offset of the first byte it is given.
    #[test]
    fn a_reader_left_behind_is_moved_to_the_oldest_byte_kept() {
        let log = OutputLog::keeping(8);
        log.write(b"abcdef");
        log.write(b"ghijkl");
        assert_eq!(all(&log, 0), Chunk::Bytes(4, b"efghijkl".to_vec()));
        log.write(b"0123456789ABCDEF");
        assert_eq!(all(&log, 12), Chunk::Bytes(20, b"89ABCDEF".to_vec()));
    }

    /// The buffer is a ring, so a read can begin and end on either side of the
    /// place where it wraps. Checked against the plain answer at every position.
    #[test]
    fn a_read_is_right_wherever_the_ring_wraps() {
        let log = OutputLog::keeping(10);
        let mut plain: Vec<u8> = Vec::new();
        for i in 0..60u8 {
            let piece = vec![i; (i % 4) as usize + 1];
            plain.extend(&piece);
            log.write(&piece);
            let oldest = plain.len().saturating_sub(10);
            for from in oldest..plain.len() {
                for most in 1..=11 {
                    let to = (from + most).min(plain.len());
                    assert_eq!(
                        log.read(from as u64, most),
                        Chunk::Bytes(from as u64, plain[from..to].to_vec()),
                    );
                }
            }
        }
    }

    #[test]
    fn the_end_comes_after_everything_that_was_written() {
        let log = OutputLog::keeping(8);
        log.write(b"abc");
        log.end();
        assert_eq!(all(&log, 0), Chunk::Bytes(0, b"abc".to_vec()));
        assert_eq!(all(&log, 3), Chunk::End(3));
    }

    /// A client that was attached before the core restarted holds an offset from
    /// another life of the session. Waiting for the count to reach it would leave
    /// the tile blank for as long as that took.
    #[test]
    fn a_position_past_the_end_starts_over() {
        let log = OutputLog::keeping(8);
        log.write(b"abc");
        assert_eq!(all(&log, 900), Chunk::Bytes(0, b"abc".to_vec()));
    }

    #[test]
    fn a_reader_that_has_gone_is_forgotten() {
        let log = OutputLog::keeping(8);
        let reader = Arc::new(Notify::new());
        log.watch(&reader);
        log.watch(&reader);
        log.write(b"a");
        assert_eq!(log.kept().readers.len(), 1);
        drop(reader);
        log.write(b"b");
        assert_eq!(log.kept().readers.len(), 0);
    }
}
