//! The two ends of a pty's master: one reads, one writes, and neither can be stuck.
//!
//! A plain blocking write is stuck for good when the process stops reading its
//! input and is then killed: Linux does not wake a writer that waits on a master
//! whose last slave has closed. The thread, and the descriptors it holds, stayed for
//! the life of the app, and where that thread was the one painting the window, so did
//! the freeze. So the master is put in non-blocking mode, and what waits here waits
//! for a moment at a time and looks whether the session is still there.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, BorrowedFd, RawFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// How long to wait before looking again whether the session is still there.
const LOOK: Duration = Duration::from_millis(200);

pub struct Reader(Arc<File>);

pub struct Writer {
    tty: Arc<File>,
    live: Arc<AtomicBool>,
}

/// Both ends of the pty whose master is `master`, which has to be open. `live` goes
/// false when the session is over, and ends a write that is waiting.
pub fn ends(master: RawFd, live: Arc<AtomicBool>) -> io::Result<(Reader, Writer)> {
    // Safety: the caller holds the master open for the length of this call.
    let tty = unsafe { BorrowedFd::borrow_raw(master) }.try_clone_to_owned()?;
    // Safety: plain calls on a descriptor this function owns. The mode belongs to
    // the open file, so it holds for every copy of the descriptor.
    let set = unsafe {
        let flags = libc::fcntl(tty.as_raw_fd(), libc::F_GETFL);
        flags >= 0 && libc::fcntl(tty.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) >= 0
    };
    if !set {
        return Err(io::Error::last_os_error());
    }
    let tty = Arc::new(File::from(tty));
    Ok((Reader(tty.clone()), Writer { tty, live }))
}

/// Wait for one of `events`, or [`LOOK`], and say what was found.
fn wait(tty: &File, events: libc::c_short) -> libc::c_short {
    let mut fd = libc::pollfd { fd: tty.as_raw_fd(), events, revents: 0 };
    // Safety: one descriptor, and it is open for as long as `tty` is.
    let found = unsafe { libc::poll(&mut fd, 1, LOOK.as_millis() as libc::c_int) };
    if found < 0 || fd.revents & libc::POLLNVAL != 0 {
        // Nothing to learn from asking, so the asking itself must not spin.
        std::thread::sleep(Duration::from_millis(5));
        return 0;
    }
    fd.revents
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            match (&*self.0).read(buf) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    wait(&self.0, libc::POLLIN);
                }
                done => return done,
            }
        }
    }
}

impl Write for Writer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        loop {
            if !self.live.load(Ordering::SeqCst) {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            match (&*self.tty).write(buf) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                done => return done,
            }
            if wait(&self.tty, libc::POLLOUT) & libc::POLLHUP != 0 {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            // A tty may call itself writable and still have no room.
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
