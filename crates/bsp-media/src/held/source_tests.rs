//! The source of a clip that comes in parts, with the test as the one who brings them: what a read
//! waits for and is told once, parts that lie in two files, a file deleted for room, the deadline,
//! a stream that is lost or closed, and what wakes the UI.

use std::fs;
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;

use bsp_model::time::{ManualClock, WallTime};

use super::super::set;
use super::*;
use crate::test_support::TempDir;

const PIECE: u64 = 100;
const STRETCH: u64 = 300;
const LEN: usize = 950;
const DEADLINE: TimeSpan = TimeSpan::from_secs(15);

/// The test as the one who brings the parts of a clip of [`LEN`] bytes.
struct Rig {
    dir: TempDir,
    bytes: Vec<u8>,
    clock: ManualClock,
    map: HeldMap,
    source: Arc<HeldSource>,
    stream: HeldStream,
    wants: Receiver<Want>,
    wakes: Receiver<()>,
}

fn rig(name: &str) -> Rig {
    let dir = TempDir::new(name);
    let clock = ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1));
    let ((wanted, wants), (woken, wakes)) = (mpsc::channel(), mpsc::channel());
    let len = u64::try_from(LEN).unwrap();
    let (source, stream) = HeldSource::open(HeldSetup {
        folder: dir.join(""),
        len,
        identity: SourceIdentity::new(b"etag").unwrap(),
        path: PathBuf::from("clip.mp4"),
        deadline: DEADLINE,
        clock: Arc::new(clock.clone()),
        want: Arc::new(move |want| wanted.send(want).unwrap()),
        wake: Arc::new(move || woken.send(()).unwrap()),
    });
    let bytes = (0..LEN).map(|at| u8::try_from(at % 251).unwrap()).collect();
    let map = HeldMap::none((len, PIECE, STRETCH));
    Rig { dir, bytes, clock, map, source: Arc::new(source), stream, wants, wakes }
}

impl Rig {
    /// Puts `pieces` into file `number` of their stretch.
    fn put(&mut self, pieces: &[u64], number: u32) {
        for &piece in pieces {
            let stretch = piece * PIECE / STRETCH;
            let path = self.dir.join(&file_name(stretch, number));
            let file = File::options().create(true).truncate(false).write(true).open(path);
            let start = piece * PIECE;
            let at = usize::try_from(start).unwrap();
            let bytes = &self.bytes[at..LEN.min(at + usize::try_from(PIECE).unwrap())];
            file.unwrap().seek_write(bytes, start - stretch * STRETCH).unwrap();
            self.map.files[usize::try_from(stretch).unwrap()] = number;
            set(&mut self.map.bits, piece);
            set(&mut self.map.shown, piece);
        }
    }

    /// Hands the map over as it is now.
    fn tell(&mut self) {
        self.map.version += 1;
        self.stream.came(self.map.clone());
    }

    /// Reads `len` bytes from `offset` on a thread of its own.
    fn reading(&self, offset: u64, len: usize) -> JoinHandle<io::Result<Vec<u8>>> {
        let source = Arc::clone(&self.source);
        std::thread::spawn(move || {
            let mut buf = vec![0; len];
            source.read_at(offset, &mut buf).map(|read| buf[..read].to_vec())
        })
    }

    fn read(&self, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        self.reading(offset, len).join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    }
}

#[test]
fn a_read_waits_for_its_part_and_reads_it_from_its_file() {
    let mut rig = rig("held-read");
    rig.tell();
    let waiting = rig.reading(250, 200);
    assert_eq!(rig.wants.recv(), Ok(Want::Waits { offset: 250, len: 200 }));
    assert_eq!(rig.stream.state(), HeldState::Buffering);
    // Another part comes first: it is still told what the read waits for.
    rig.put(&[8], 1);
    rig.tell();
    assert_eq!(rig.wants.recv(), Ok(Want::Waits { offset: 250, len: 200 }));
    rig.put(&[0, 1, 2, 3], 1);
    rig.tell();
    assert_eq!(waiting.join().unwrap().unwrap(), rig.bytes[250..300], "up to its file's end");
    assert_eq!(rig.stream.state(), HeldState::Ready);
    assert_eq!(rig.read(300, 200).unwrap(), rig.bytes[300..400], "up to the first that is missing");
    assert_eq!(rig.read(40, 20).unwrap(), rig.bytes[40..60]);
    // Two places are read in turn: the other side hears of a piece once.
    for offset in [320, 60, 350, 80] {
        rig.read(offset, 10).unwrap();
    }
    rig.put(&[4, 5, 6, 7, 9], 1);
    rig.tell();
    assert_eq!(rig.read(700, 900).unwrap(), rig.bytes[700..900]);
    assert_eq!(rig.read(900, 900).unwrap(), rig.bytes[900..], "the clip's end");
    assert_eq!(rig.read(950, 10).unwrap(), b"");
    assert_eq!(rig.stream.wait_held(), Ok(()));
    let heard: Vec<Want> = rig.wants.try_iter().collect();
    let at = |offset| Want::At { offset };
    assert_eq!(heard, [at(399), at(59)], "and of none once the clip is whole");
    assert_eq!(rig.stream.waits(), 1);
}

/// A file deleted for room between the map and the read: the read says so and waits until the part
/// comes again, in a file with a new number. One that is open reads to its end.
#[test]
fn a_part_whose_file_was_deleted_comes_again() {
    let mut rig = rig("held-gone");
    rig.put(&[0, 1, 2, 3], 1);
    rig.tell();
    assert_eq!(rig.read(0, 10).unwrap(), rig.bytes[..10]);
    for stretch in 0..2 {
        fs::remove_file(rig.dir.join(&file_name(stretch, 1))).unwrap();
    }
    assert_eq!(rig.read(110, 10).unwrap(), rig.bytes[110..120], "the open file");
    let waiting = rig.reading(300, 100);
    let gone = Want::Gone { stretch: 1, number: 1 };
    let waits = Want::Waits { offset: 300, len: 100 };
    let heard: Vec<Want> = rig.wants.iter().take_while(|want| *want != waits).collect();
    assert_eq!(heard.last(), Some(&gone), "{heard:?}");
    rig.put(&[3], 2);
    rig.tell();
    assert_eq!(waiting.join().unwrap().unwrap(), rig.bytes[300..400]);
}

/// The one who brings the parts hangs: the read fails once the deadline came, and not before. Every
/// map is a sign of life. The UI is woken for both states.
#[test]
fn a_read_without_a_sign_of_life_loses_the_stream_after_the_deadline() {
    let mut rig = rig("held-deadline");
    let waiting = rig.reading(0, 16);
    let waits = Want::Waits { offset: 0, len: 16 };
    assert_eq!(rig.wants.recv(), Ok(waits));
    rig.wakes.recv().unwrap();
    rig.clock.advance(TimeSpan::from_secs(14));
    rig.tell();
    assert_eq!(rig.wants.recv(), Ok(waits), "it waits on");
    rig.clock.advance(TimeSpan::from_secs(14));
    rig.tell();
    assert_eq!(rig.wants.recv(), Ok(waits), "a map came every time");
    assert_eq!(rig.stream.state(), HeldState::Buffering);
    rig.clock.advance(DEADLINE);
    rig.stream.clock_moved();
    let failed = waiting.join().unwrap().unwrap_err();
    assert_eq!(failed.kind(), io::ErrorKind::TimedOut, "{failed}");
    assert_eq!(rig.stream.state(), HeldState::Lost);
}

#[test]
fn a_lost_stream_reads_what_is_here_and_a_closed_one_nothing() {
    let mut rig = rig("held-lost");
    rig.put(&[0], 1);
    rig.tell();
    let waiting = rig.reading(100, 8);
    assert_eq!(rig.wants.recv(), Ok(Want::Waits { offset: 100, len: 8 }));
    rig.stream.lose(Some("The storage refused."));
    assert!(waiting.join().unwrap().is_err(), "the read that waited");
    assert_eq!(rig.stream.state(), HeldState::Lost);
    assert_eq!(rig.stream.why_lost().as_deref(), Some("The storage refused."));
    assert!(rig.read(500, 8).is_err(), "a part that is not here");
    assert_eq!(rig.read(0, 8).unwrap(), rig.bytes[..8], "what is here still reads");
    assert!(rig.stream.wait_held().is_err());
    rig.stream.close();
    assert!(rig.read(0, 8).is_err(), "a closed one reads nothing");
}

/// The player's hint asks for a seek's first part before the read, once; a part that is here is no
/// wait.
#[test]
fn a_hint_asks_for_a_seeks_part_before_its_read() {
    let mut rig = rig("held-hint");
    rig.tell();
    rig.source.will_read(720);
    rig.source.will_read(730);
    assert_eq!(rig.wants.recv(), Ok(Want::Waits { offset: 720, len: 1 }));
    rig.put(&[7, 1], 1);
    rig.tell();
    assert_eq!(rig.read(720, 8).unwrap(), rig.bytes[720..728]);
    rig.source.will_read(100);
    assert_eq!(rig.wants.recv(), Ok(Want::At { offset: 100 }), "the hint was said once");
    assert_eq!(rig.stream.waits(), 0, "the read found its part");
}

/// The timeline is drawn again only when it shows another part.
#[test]
fn a_map_wakes_the_ui_when_the_timeline_shows_another() {
    let mut rig = rig("held-spans");
    assert_eq!(rig.stream.held(), None);
    rig.tell();
    assert_eq!(rig.stream.held(), Some((1, Spans::from([]))));
    rig.tell();
    rig.put(&[8, 9], 1);
    rig.tell();
    let (changes, spans) = rig.stream.held().unwrap();
    assert_eq!((changes, spans.len()), (2, 1));
    let other = HeldMap::none((LEN as u64 + 1, PIECE, STRETCH));
    rig.stream.came(other);
    assert_eq!(rig.stream.held().unwrap().0, 2, "another clip's map");
    assert_eq!(rig.wakes.try_iter().count(), 2);
}
