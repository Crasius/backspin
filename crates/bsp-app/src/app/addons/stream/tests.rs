//! The stream source against the tests' data pipe server: every byte of a clip read across one
//! pipe and across two (requirement a), an add-on that hangs (the deadline), one whose pipe
//! breaks (the lost state) and a seek's hint. The track's clock stands until the test moves it.

use std::sync::{Arc, mpsc};

use bsp_ipc::storage::block::BLOCK_LEN;
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};

use super::super::fake::{Serve, pipe_name, serve_track};
use super::*;

/// `len` bytes without a short period.
fn pattern(len: usize) -> Arc<[u8]> {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let mut bytes = Vec::with_capacity(len + 8);
    while bytes.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        bytes.extend_from_slice(&state.to_le_bytes());
    }
    bytes.truncate(len);
    bytes.into()
}

const DEADLINE: TimeSpan = TimeSpan::from_secs(30);

fn clock() -> ManualClock {
    ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1))
}

fn setup(pipes: Vec<String>, len: usize, clock: &ManualClock) -> Setup {
    Setup {
        pipes,
        stream: 1,
        track: 0,
        len: u64::try_from(len).unwrap(),
        identity: SourceIdentity::new(b"etag").unwrap(),
        path: PathBuf::from("clip.mp4"),
        blocks: 3,
        deadline: DEADLINE,
        clock: Arc::new(clock.clone()),
        wake: Arc::new(|| {}),
    }
}

/// Serves `bytes` on `count` fresh pipes and opens a source on them and on `clock`.
fn served(bytes: &Arc<[u8]>, count: usize, clock: &ManualClock) -> (PipeSource, PipeStream) {
    let pipes: Vec<String> = (0..count).map(|_| pipe_name("stream")).collect();
    for pipe in &pipes {
        serve_track(pipe, Arc::clone(bytes), Serve::Blocks);
    }
    PipeSource::open(setup(pipes, bytes.len(), clock)).unwrap()
}

/// Reads `source` from `offset` to its end in pieces of `piece` bytes.
fn read_from(source: &PipeSource, mut offset: u64, piece: usize) -> Vec<u8> {
    let (mut out, mut buf) = (Vec::new(), vec![0; piece]);
    loop {
        let n = source.read_at(offset, &mut buf).unwrap();
        if n == 0 {
            return out;
        }
        out.extend_from_slice(&buf[..n]);
        offset += u64::try_from(n).unwrap();
    }
}

#[test]
fn every_byte_crosses_one_pipe_or_two_and_a_seek_reads_from_its_place() {
    let bytes = pattern(5 * BLOCK_LEN + 12_345);
    for pipes in [1, 2] {
        let clock = clock();
        let (source, stream) = served(&bytes, pipes, &clock);
        assert_eq!(source.read_at(0, &mut [0; 8]).unwrap(), 8);
        // The first read counts as a seek; once it is old, the next block comes by itself.
        clock.advance(STALE);
        stream.clock_moved();
        source.wait_for_block(1);
        assert_eq!(read_from(&source, 0, 300_000), &bytes[..], "{pipes} pipe(s)");
        let far = 4 * BLOCK_LEN + 17;
        assert_eq!(read_from(&source, u64::try_from(far).unwrap(), 65_536), &bytes[far..]);
        assert_eq!(read_from(&source, 1, 7_000), &bytes[1..], "back to the start");
        assert_eq!(stream.state(), PipeState::Ready);
        assert!(stream.stats().fetched >= 6, "{:?}", stream.stats());
        stream.close();
        assert!(source.read_at(0, &mut [0; 4]).is_err(), "a closed source reads nothing");
    }
}

/// An add-on that holds its pipe open and never answers costs the deadline, never a hang: the
/// read waits while the deadline has not come, and returns, timed out, once it has. The UI is woken
/// for both states, or "Buffering" would stand until something else drew a frame.
#[test]
fn an_addon_that_never_answers_loses_the_stream_after_the_deadline() {
    let bytes = pattern(BLOCK_LEN);
    let pipe = pipe_name("hang");
    let (asked, asks) = mpsc::channel();
    let hang = Serve::Hang(Arc::new(move || asked.send(()).unwrap()));
    serve_track(&pipe, Arc::clone(&bytes), hang);
    let clock = clock();
    let (wake, wakes) = mpsc::channel();
    let wake: Wake = Arc::new(move || wake.send(()).unwrap());
    let setup = Setup { wake, ..setup(vec![pipe], bytes.len(), &clock) };
    let (source, stream) = PipeSource::open(setup).unwrap();
    let reader = std::thread::spawn(move || source.read_at(0, &mut [0; 16]).unwrap_err());
    wakes.recv().unwrap();
    assert_eq!(stream.state(), PipeState::Buffering, "the deadline has not come");
    asks.recv().unwrap();
    clock.advance(DEADLINE);
    stream.clock_moved();
    let failed = reader.join().unwrap();
    assert_eq!(failed.kind(), io::ErrorKind::TimedOut, "{failed}");
    wakes.recv().unwrap();
    assert_eq!(stream.state(), PipeState::Lost);
}

/// The add-on ended: its pipe breaks, the waiting read fails at once and the state says lost.
///
/// The stream's clock stands, so the read of the first block stays a fresh seek and nothing is
/// fetched ahead of it ([`STALE`]): the second block is one it does not hold. On the host's clock a
/// test slower than `STALE` let the single pipe read it ahead before the loss, and the read of it
/// passed.
#[test]
fn a_broken_pipe_or_a_lost_link_fails_the_read() {
    let bytes = pattern(2 * BLOCK_LEN);
    let pipe = pipe_name("stream");
    serve_track(&pipe, Arc::clone(&bytes), Serve::Blocks);
    let (source, stream) = PipeSource::open(setup(vec![pipe], bytes.len(), &clock())).unwrap();
    assert_eq!(source.read_at(0, &mut [0; 8]).unwrap(), 8);
    stream.lose(None);
    assert_eq!(stream.state(), PipeState::Lost);
    let far = u64::try_from(BLOCK_LEN).unwrap();
    assert!(source.read_at(far, &mut [0; 8]).is_err(), "a block it does not hold");
    assert_eq!(source.read_at(0, &mut [0; 8]).unwrap(), 8, "what it holds still reads");
}

/// A seek's hint (module doc, Hints) fetches its block before the read, which then finds it
/// without waiting.
#[test]
fn a_hint_fetches_a_seeks_block_before_its_read() {
    let bytes = pattern(6 * BLOCK_LEN);
    let (source, stream) = served(&bytes, 2, &clock());
    let far = 5 * BLOCK + 3;
    source.will_read(far);
    source.wait_for_block(5);
    let mut buf = [0; 8];
    assert_eq!(source.read_at(far, &mut buf).unwrap(), 8);
    let at = usize::try_from(far).unwrap();
    assert_eq!(buf, bytes[at..at + 8]);
    assert_eq!(stream.stats().waits, 0, "the read found its block: {:?}", stream.stats());
}
