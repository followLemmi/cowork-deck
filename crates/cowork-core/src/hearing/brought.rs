//! What a paired device recorded with its own microphone, piece by piece as it is said, and
//! what is recognised of it here (ADR-0037).
//!
//! A phone loses its connection all the time, so a piece or the end of it may be sent again
//! without harm, and the words stay a while for one who did not get to hear them.

use super::{heard, lock, loudness, Hearing, Shown, SILENCE};
use std::io::Write;
use std::process::Child;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// One of which nothing was heard for so long is thrown away. A phone in a pocket says
/// nothing for a while.
const UNHEARD: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 180 });
/// More than the ten minutes that are said in one go, in bytes.
const MOST: usize = 660 * 32_000;
/// How many there may be at once. Each has the model in memory.
const AT_ONCE: usize = 3;

pub(super) struct Brought {
    /// Taken by whoever writes it down.
    ear: Option<Child>,
    /// To the thread that gives it to `ear`, which reads only as fast as it can.
    to: Option<mpsc::Sender<Vec<u8>>>,
    /// The number of the piece that is next.
    next: u64,
    size: usize,
    loudest: f32,
    touched: Instant,
    said: Option<Result<String, String>>,
}

impl Drop for Brought {
    fn drop(&mut self) {
        if let Some(ear) = &mut self.ear {
            let _ = ear.kill();
            let _ = ear.wait();
        }
    }
}

const GONE: &str = "The recording is not here any more. It was left for too long.";

impl Hearing {
    /// How things are for one who brings what they recorded.
    pub fn look_for_brought(&self) -> Shown {
        Shown { recording: None, ..self.shown(self.deaf()) }
    }

    /// Begin one, and say what it is called.
    pub fn begin_brought(self: &Arc<Self>) -> Result<String, String> {
        if let Some(why) = self.deaf() {
            return Err(why);
        }
        self.ready()?;
        let mut st = lock(&self.state);
        if st.brought.values().filter(|b| b.said.is_none()).count() >= AT_ONCE {
            return Err("Too much is being dictated to this machine at once.".into());
        }
        let mut ear = self.ear()?;
        let mut into = ear.stdin.take().expect("it is piped");
        let (to, pieces) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            for piece in pieces {
                if into.write_all(&piece).is_err() {
                    return;
                }
            }
        });
        let id = ulid::Ulid::generate().to_string();
        let begun = Brought { ear: Some(ear), to: Some(to), next: 0, size: 0, loudest: 0.0, touched: Instant::now(), said: None };
        st.brought.insert(id.clone(), begun);
        drop(st);
        let (all, mine) = (Arc::downgrade(self), id.clone());
        std::thread::spawn(move || loop {
            std::thread::sleep(UNHEARD / 4);
            let Some(all) = all.upgrade() else { return };
            let mut st = lock(&all.state);
            let Some(b) = st.brought.get(&mine) else { return };
            let writing = b.ear.is_none() && b.said.is_none();
            if !writing && b.touched.elapsed() > UNHEARD {
                st.brought.remove(&mine);
                return;
            }
        });
        Ok(id)
    }

    /// The piece `n` of it, in 16-bit samples of one channel, 16 000 in a second.
    pub fn add_brought(&self, id: &str, n: u64, piece: Vec<u8>) -> Result<(), String> {
        let mut st = lock(&self.state);
        let b = st.brought.get_mut(id).ok_or(GONE)?;
        b.touched = Instant::now();
        if n < b.next {
            return Ok(());
        }
        if n > b.next || !piece.len().is_multiple_of(2) {
            return Err("A part of the recording did not come.".into());
        }
        if b.size + piece.len() > MOST {
            return Err("The recording is too long.".into());
        }
        let to = b.to.as_ref().ok_or("The recording has ended.")?;
        b.next += 1;
        b.size += piece.len();
        // Of a tenth of a second at a time, as the deck's own is: a second has pauses in it.
        b.loudest = piece.chunks(3_200).map(loudness).fold(b.loudest, f32::max);
        // Whether it still listens is told by what it says in the end.
        let _ = to.send(piece);
        Ok(())
    }

    pub fn drop_brought(&self, id: &str) {
        let gone = lock(&self.state).brought.remove(id);
        drop(gone);
    }

    /// That was all of it, in so many pieces. Gives what was said, with `names` in it as
    /// they are written, and gives it again to one who asks again.
    pub fn end_brought(&self, id: &str, pieces: u64, names: &[String]) -> Result<String, String> {
        let ear = {
            let mut st = lock(&self.state);
            let b = st.brought.get_mut(id).ok_or(GONE)?;
            if b.next != pieces {
                return Err("A part of the recording did not come.".into());
            }
            b.touched = Instant::now();
            b.to = None;
            if b.ear.is_some() && b.loudest < SILENCE {
                b.said = Some(Err("The microphone gave nothing but silence.".into()));
                let gone = b.ear.take();
                drop(st);
                if let Some(mut ear) = gone {
                    let _ = ear.kill();
                    let _ = ear.wait();
                }
                None
            } else {
                b.ear.take()
            }
        };
        if let Some(mut ear) = ear {
            let said = heard(&mut ear, names);
            let _ = ear.kill();
            let _ = ear.wait();
            if let Some(b) = lock(&self.state).brought.get_mut(id) {
                b.said = Some(said);
                b.touched = Instant::now();
            }
        }
        loop {
            match lock(&self.state).brought.get(id) {
                None => return Err(GONE.into()),
                Some(Brought { said: Some(said), .. }) => return said.clone(),
                Some(_) => {}
            }
            // Somebody asked before, and lost the connection that would have told them.
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{made, until, SPEAKS};
    use super::*;

    fn noise() -> Vec<u8> {
        (0..1_600i32).flat_map(|i| ((i * 7_919 % 20_000 - 10_000) as i16).to_le_bytes()).collect()
    }

    #[test]
    fn what_a_phone_sends_is_heard_once_however_often_it_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let h = made(dir.path(), "present", SPEAKS);
        let id = h.begin_brought().unwrap();
        for n in [0, 0, 1, 0, 1] {
            h.add_brought(&id, n, noise()).unwrap();
        }
        assert!(h.add_brought(&id, 3, noise()).is_err(), "one is missing");
        assert!(h.end_brought(&id, 3, &[]).is_err());
        let names = ["feature/login".to_string()];
        for _ in 0..2 {
            assert_eq!(h.end_brought(&id, 2, &names).unwrap(), "rebase ветки feature/login, 6400");
        }
        assert!(h.add_brought(&id, 2, noise()).is_err(), "it has ended");
        // It has nothing to do with the microphone here.
        assert!(h.look_for_brought().recording.is_none() && h.look().recording.is_none());
        until(|| lock(&h.state).brought.is_empty());
        assert_eq!(h.end_brought(&id, 2, &names).unwrap_err(), GONE);
    }

    #[test]
    fn it_needs_the_model_and_no_microphone() {
        let dir = tempfile::tempdir().unwrap();
        let h = made(dir.path(), "absent", SPEAKS);
        assert!(h.begin_brought().unwrap_err().contains("not here yet"));
        let without = Hearing::with(h.dir.clone(), h.helper.clone(), Err("no recorder".into()));
        assert!(without.look_for_brought().unable.is_none());
        without.fetch().unwrap();
        until(|| without.look_for_brought().fetching.is_none());
        let id = without.begin_brought().unwrap();
        without.add_brought(&id, 0, vec![0; 3_200]).unwrap();
        assert!(without.end_brought(&id, 1, &[]).unwrap_err().contains("silence"));
        let all: Vec<_> = (0..AT_ONCE).map(|_| without.begin_brought().unwrap()).collect();
        assert!(without.begin_brought().is_err());
        all.iter().for_each(|id| without.drop_brought(id));
        without.begin_brought().unwrap();
    }
}
