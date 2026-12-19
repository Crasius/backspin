//! What brings a waiting preview its bytes ([`Feed`]): a thread of its own that reads through
//! the stretch the gate waits for (`super::gate`), one byte of every block of the copy's
//! stream, so the add-on fetches the stretch whole and in order.
//!
//! - **Why a reader.** A preview's stream fetches near what is read and no further
//!   (`bsp_cloud::source`, A preview's stream), and a play that holds reads nothing: without a
//!   reader a piece larger than that read-ahead would never be held whole, and the wait for it
//!   never end.
//! - **Only while the play holds.** The feed reads the player's own source
//!   (`addons::stream::open::Again`), and a read there moves the source's block window like a
//!   seek of the player's. So the gate asks for a stretch only while the play waits, and takes
//!   the ask back the moment it plays ([`Feed::want`] with `None`): the feed then stops after
//!   the block it reads. The next piece is therefore not fetched while the current one plays;
//!   it waits its turn once, in the first pass of the loop.
//! - **Bounded.** One stretch is asked for at a time, a new one replaces it; a read waits in
//!   the source, which fails it when the stream closes or is lost, and the thread ends.
//! - **A stretch read through once** is not read again while the ask stands: the held map
//!   follows a moment later (`addons::stream::held`, at most 150 ms apart).
//! - **A pass belongs to the ask it began for.** Every change of the ask has a number
//!   (`Asked::turn`), and a pass counts as read through only when the number is still its own.
//!   Compared by the stretch alone, an ask taken back and made again while the pass's last
//!   read was under way looked unchanged: the pass marked the new ask as read through, and
//!   the stretch was never read again while the play waited for it.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use bsp_addon::block::BLOCK;
use bsp_media::ByteSource;

/// Bytes from and to which a stretch is read.
type Stretch = (u64, u64);

#[derive(Default)]
struct Asked {
    want: Option<Stretch>,
    /// The number of changes of `want` (module doc, A pass belongs to the ask it began for).
    turn: u64,
    /// The stretch read through to its end.
    fed: Option<Stretch>,
    closed: bool,
}

#[derive(Default)]
struct Ask {
    asked: Mutex<Asked>,
    changed: Condvar,
}

impl Ask {
    fn asked(&self) -> MutexGuard<'_, Asked> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The reader of one copy's stream (module doc).
pub(super) struct Feed {
    ask: Arc<Ask>,
    len: u64,
}

impl Feed {
    /// Starts the reader of `source`; `None` when its thread did not start, and the preview
    /// then plays as its bytes come.
    pub fn start(source: Box<dyn ByteSource>) -> Option<Self> {
        let ask = Arc::new(Ask::default());
        let (theirs, len) = (Arc::clone(&ask), source.len());
        let thread = std::thread::Builder::new().name("hover-feed".to_owned());
        match thread.spawn(move || run(source.as_ref(), &theirs)) {
            Ok(_) => Some(Self { ask, len }),
            Err(error) => {
                tracing::info!("hover preview: no reader for the copy: {error}");
                None
            }
        }
    }

    /// Asks for the stretch between two shares of the copy's bytes, or takes the ask back.
    pub fn want(&self, shares: Option<(f32, f32)>) {
        let want = shares.map(|(from, to)| {
            let from = self.offset(from) / BLOCK * BLOCK;
            (from, self.offset(to).div_ceil(BLOCK).saturating_mul(BLOCK).min(self.len))
        });
        let mut asked = self.ask.asked();
        if asked.want == want {
            return;
        }
        asked.want = want;
        asked.turn += 1;
        if want.is_none() {
            asked.fed = None;
        }
        drop(asked);
        self.ask.changed.notify_all();
    }

    /// The byte at `share` of the copy.
    fn offset(&self, share: f32) -> u64 {
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a share from 0 to 1 of the length, rounded out to whole blocks by the caller"
        )]
        let offset = (f64::from(share.clamp(0.0, 1.0)) * self.len as f64) as u64;
        offset.min(self.len)
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.ask.asked().closed = true;
        self.ask.changed.notify_all();
    }
}

/// Reads every stretch asked for until the feed drops or a read fails (module doc).
fn run(source: &dyn ByteSource, ask: &Ask) {
    let mut byte = [0_u8; 1];
    loop {
        let mut asked = ask.asked();
        let (from, to) = loop {
            if asked.closed {
                return;
            }
            if let Some(want) = asked.want.filter(|want| asked.fed != Some(*want)) {
                break want;
            }
            asked = ask.changed.wait(asked).unwrap_or_else(PoisonError::into_inner);
        };
        let turn = asked.turn;
        drop(asked);
        let mut at = from;
        while at < to {
            if let Err(error) = source.read_at(at, &mut byte) {
                tracing::debug!("hover preview: the copy's reader ended: {error}");
                return;
            }
            at = (at / BLOCK + 1).saturating_mul(BLOCK);
            let asked = ask.asked();
            if asked.closed {
                return;
            }
            if asked.turn != turn {
                break;
            }
        }
        let mut asked = ask.asked();
        if at >= to && asked.turn == turn {
            asked.fed = Some((from, to));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::Path;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::time::Duration;

    use bsp_media::SourceIdentity;

    use super::*;

    /// A copy of `len` bytes that tells the test every read and, with `go`, ends each read
    /// only once the test says so.
    struct Told {
        len: u64,
        reads: Mutex<Sender<u64>>,
        go: Option<Mutex<Receiver<()>>>,
        identity: SourceIdentity,
    }

    impl ByteSource for Told {
        fn len(&self) -> u64 {
            self.len
        }
        fn read_at(&self, offset: u64, _buf: &mut [u8]) -> io::Result<usize> {
            let over = || io::Error::other("the test is over");
            self.reads.lock().map_err(|_| over())?.send(offset).map_err(|_| over())?;
            if let Some(go) = &self.go {
                go.lock().map_err(|_| over())?.recv().map_err(|_| over())?;
            }
            Ok(1)
        }
        fn identity(&self) -> &SourceIdentity {
            &self.identity
        }
        fn path(&self) -> &Path {
            Path::new("told.mp4")
        }
    }

    #[test]
    fn a_stretch_is_read_once_block_by_block_and_again_only_after_the_ask_was_taken_back() {
        let (reads, read) = mpsc::channel();
        let identity = SourceIdentity::new(b"told").unwrap();
        let len = 10 * BLOCK + 5;
        let source = Told { len, reads: Mutex::new(reads), go: None, identity };
        let feed = Feed::start(Box::new(source)).expect("the reader's thread");
        let next = || read.recv_timeout(Duration::from_secs(10)).expect("a read");
        // From inside the third block to inside the fifth: the blocks 2, 3 and 4.
        feed.want(Some((0.25, 0.45)));
        assert_eq!([next(), next(), next()], [2 * BLOCK, 3 * BLOCK, 4 * BLOCK]);
        // The same ask while the held map follows: nothing is read twice.
        feed.want(Some((0.25, 0.45)));
        // To the copy's end: the last block is short.
        feed.want(Some((0.9, 1.0)));
        assert_eq!([next(), next()], [9 * BLOCK, 10 * BLOCK], "no read of the old ask between");
        // The play began and held again: the stretch is read anew.
        feed.want(None);
        feed.want(Some((0.9, 1.0)));
        assert_eq!([next(), next()], [9 * BLOCK, 10 * BLOCK]);
        drop(feed);
        assert!(read.recv_timeout(Duration::from_secs(10)).is_err(), "the thread ended");
    }

    /// Regression: the ask is taken back and made again while the last read of its pass is
    /// under way. The pass was for the ask before, so the stretch is read anew; it was marked
    /// as read through instead and never read again (module doc, A pass belongs to the ask it
    /// began for), which the test above met whenever its two asks fell into that read.
    #[test]
    fn an_ask_made_again_during_a_pass_last_read_is_read_anew() {
        let (reads, read) = mpsc::channel();
        let (go, gone) = mpsc::channel();
        let identity = SourceIdentity::new(b"told").unwrap();
        let source =
            Told { len: 2 * BLOCK, reads: Mutex::new(reads), go: Some(Mutex::new(gone)), identity };
        let feed = Feed::start(Box::new(source)).expect("the reader's thread");
        let next = || read.recv_timeout(Duration::from_secs(60)).expect("a read");
        feed.want(Some((0.0, 1.0)));
        assert_eq!(next(), 0);
        go.send(()).unwrap();
        assert_eq!(next(), BLOCK, "the pass's last read, which waits for the test");
        feed.want(None);
        feed.want(Some((0.0, 1.0)));
        go.send(()).unwrap();
        assert_eq!(next(), 0, "the new ask is read from its start");
        go.send(()).unwrap();
        assert_eq!(next(), BLOCK);
        go.send(()).unwrap();
        drop(feed);
        assert!(read.recv_timeout(Duration::from_secs(60)).is_err(), "the thread ended");
    }
}
