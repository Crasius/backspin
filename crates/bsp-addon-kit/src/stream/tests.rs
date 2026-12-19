use std::sync::mpsc;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use bsp_addon::block::{ANSWER_HEAD, BlockAnswer};
use bsp_model::time::{Clock as _, QpcClock, Timestamp};
use bsp_testkit::Watchdog;

use super::*;

static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// An add-on id of the test's own, so no pipe meets the user's add-on.
fn addon() -> String {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("kit-test-{}-{n}", std::process::id())
}

/// Real time since `at`, from the QPC clock (RS-ENG-01).
fn since(at: Timestamp) -> Duration {
    let hns = u64::try_from(QpcClock.now().since(at).as_hns()).unwrap();
    Duration::from_nanos(hns * 100)
}

fn nowhere() -> Placement {
    Arc::new(|| {})
}

fn connect(name: &str) -> File {
    OpenOptions::new().read(true).write(true).open(name).unwrap()
}

fn ask(mut pipe: &File, request: BlockRequest, into: &mut [u8]) -> BlockAnswer {
    data::write_request(&mut pipe, request).unwrap();
    data::read_answer_into(&mut pipe, into).unwrap()
}

fn bytes(len: usize) -> Arc<[u8]> {
    (0..len).map(|n| u8::try_from(n % 251).unwrap()).collect()
}

fn track(source: Arc<[u8]>, layout: Option<Arc<[u8]>>) -> TrackSource {
    let source: Arc<dyn BlockSource> = Arc::new(Bytes(source));
    TrackSource { source, identity: "etag".to_owned(), layout }
}

#[test]
fn a_track_serves_its_blocks_and_its_layout_and_refuses_what_it_does_not_hold() {
    let _watchdog = Watchdog::new("serve", Duration::from_secs(30));
    let video = bytes(BLOCK_LEN + 1000);
    let layout = bytes(300);
    let served =
        serve(&addon(), 4, vec![track(Arc::clone(&video), Some(Arc::clone(&layout)))], &nowhere())
            .unwrap();
    let [track] = served.tracks() else { panic!("one track") };
    assert_eq!((track.len, track.pipes.len()), (video.len() as u64, 2));
    let mut buffer = vec![0; ANSWER_HEAD + BLOCK_LEN];

    let now = connect(&track.pipes[0]);
    let answer = ask(&now, BlockRequest { stream: 4, track: 0, block: 0 }, &mut buffer);
    assert_eq!(
        (answer.status, &buffer[ANSWER_HEAD..][..BLOCK_LEN]),
        (BlockStatus::Ok, &video[..BLOCK_LEN])
    );
    let answer = ask(&now, BlockRequest { stream: 4, track: 0, block: 1 }, &mut buffer);
    assert_eq!(
        (answer.status, &buffer[ANSWER_HEAD..][..1000]),
        (BlockStatus::Ok, &video[BLOCK_LEN..])
    );
    for wrong in [
        BlockRequest { stream: 4, track: 0, block: 2 },
        BlockRequest { stream: 4, track: 1, block: 0 },
        BlockRequest { stream: 5, track: 0, block: 0 },
    ] {
        assert_eq!(ask(&now, wrong, &mut buffer).status, BlockStatus::Refused, "{wrong:?}");
    }
    let layout_pipe = connect(track.layout_pipe.as_deref().unwrap());
    let answer = ask(&layout_pipe, BlockRequest { stream: 4, track: 0, block: 0 }, &mut buffer);
    assert_eq!((answer.status, &buffer[ANSWER_HEAD..][..300]), (BlockStatus::Ok, &layout[..]));
    drop((now, layout_pipe));
    served.close();
}

/// A platform's clip of two files (`Playback::TwoTracks`): each track serves its own blocks and
/// its own layout under its own index, and refuses a request that names the other.
#[test]
fn two_tracks_serve_their_own_blocks_and_layouts_under_their_own_indices() {
    let _watchdog = Watchdog::new("two tracks", Duration::from_secs(30));
    let (video, audio) = (bytes(BLOCK_LEN + 10), bytes(700));
    let (video_layout, audio_layout) = (bytes(40), bytes(30));
    let sources = vec![
        track(Arc::clone(&video), Some(Arc::clone(&video_layout))),
        track(Arc::clone(&audio), Some(Arc::clone(&audio_layout))),
    ];
    let served = serve(&addon(), 6, sources, &nowhere()).unwrap();
    let [first, second] = served.tracks() else { panic!("two tracks") };
    assert_eq!((first.len, second.len), (video.len() as u64, audio.len() as u64));
    let mut buffer = vec![0; ANSWER_HEAD + BLOCK_LEN];
    let cases = [
        (&first.pipes[0], 0, 1, &video[BLOCK_LEN..]),
        (&second.pipes[1], 1, 0, &audio[..]),
        (first.layout_pipe.as_ref().unwrap(), 0, 0, &video_layout[..]),
        (second.layout_pipe.as_ref().unwrap(), 1, 0, &audio_layout[..]),
    ];
    let mut opened = Vec::new();
    for (name, index, block, expected) in cases {
        let pipe = connect(name);
        let answer = ask(&pipe, BlockRequest { stream: 6, track: index, block }, &mut buffer);
        assert_eq!(answer.status, BlockStatus::Ok, "{name}");
        assert_eq!(&buffer[ANSWER_HEAD..][..expected.len()], expected, "{name}");
        let other = BlockRequest { stream: 6, track: 1 - index, block: 0 };
        assert_eq!(ask(&pipe, other, &mut buffer).status, BlockStatus::Refused, "{name}");
        opened.push(pipe);
    }
    drop(opened);
    served.close();
}

/// A source whose read-ahead waits until the test lets it go, and whose wanted reads do not.
struct Held {
    bytes: Arc<[u8]>,
    /// (a read-ahead waits in the source, the test let it go)
    state: Mutex<(bool, bool)>,
    changed: Condvar,
}

impl BlockSource for Held {
    fn len(&self) -> u64 {
        BlockSource::len(&*self.bytes)
    }

    fn read(&self, offset: u64, into: &mut [u8], want: Want) -> io::Result<usize> {
        if want == Want::Ahead {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.0 = true;
            self.changed.notify_all();
            let state = self.changed.wait_while(state, |state| !state.1);
            drop(state.unwrap_or_else(PoisonError::into_inner));
        }
        self.bytes.read(offset, into, want)
    }
}

/// A wanted block comes first: with a read-ahead request still waiting for its bytes, a
/// wanted block on the same track is served at once.
#[test]
fn a_wanted_block_never_waits_behind_a_speculative_one() {
    let _watchdog = Watchdog::new("wanted first", Duration::from_secs(30));
    let held = Arc::new(Held {
        bytes: bytes(BLOCK_LEN * 4),
        state: Mutex::new((false, false)),
        changed: Condvar::new(),
    });
    let source: Arc<dyn BlockSource> = Arc::clone(&held) as Arc<dyn BlockSource>;
    let sources = vec![TrackSource { source, identity: "etag".to_owned(), layout: None }];
    let served = serve(&addon(), 1, sources, &nowhere()).unwrap();
    let names = served.tracks()[0].pipes.clone();
    let (sent, ahead_done) = mpsc::channel();
    let ahead_name = names[1].clone();
    let ahead = std::thread::spawn(move || {
        let pipe = connect(&ahead_name);
        let mut buffer = vec![0; ANSWER_HEAD + BLOCK_LEN];
        let answer = ask(&pipe, BlockRequest { stream: 1, track: 0, block: 1 }, &mut buffer);
        sent.send(answer.status).unwrap();
    });
    // The read-ahead request is in the source's wait before the wanted one is sent.
    let state = held.state.lock().unwrap();
    drop(held.changed.wait_while(state, |state| !state.0).unwrap());
    let now = connect(&names[0]);
    let mut buffer = vec![0; ANSWER_HEAD + BLOCK_LEN];
    let started = QpcClock.now();
    let answer = ask(&now, BlockRequest { stream: 1, track: 0, block: 3 }, &mut buffer);
    let took = since(started);
    assert_eq!(answer.status, BlockStatus::Ok);
    assert!(ahead_done.try_recv().is_err(), "the read-ahead still waits");
    println!("observed: a wanted block beside a waiting read-ahead took {took:?}");
    held.state.lock().unwrap().1 = true;
    held.changed.notify_all();
    assert_eq!(ahead_done.recv().unwrap(), BlockStatus::Ok);
    ahead.join().unwrap();
    drop(now);
    served.close();
}

/// A stream the app never opened ends its threads at the close.
#[test]
fn a_closed_stream_ends_the_threads_of_pipes_nobody_opened() {
    let _watchdog = Watchdog::new("close", Duration::from_secs(30));
    let served = serve(&addon(), 2, vec![track(bytes(10), None)], &nowhere()).unwrap();
    let names = served.tracks()[0].pipes.clone();
    let mut served = served;
    let handles: Vec<JoinHandle<()>> =
        served.pipes.iter_mut().filter_map(|pipe| pipe.thread.take()).collect();
    served.close();
    for handle in handles {
        handle.join().unwrap();
    }
    for name in names {
        assert!(OpenOptions::new().read(true).write(true).open(&name).is_err(), "{name} is gone");
    }
}

/// The kit's server: the data pipe's throughput and a 2 MiB block's round trip (a measurement
/// before the kit: 4,139 to 4,738 MiB/s, p99 0.60 to 0.67 ms).
#[test]
#[ignore = "perf: prints the data pipe's throughput and round trip; run with --nocapture"]
fn perf_the_data_pipes_throughput_and_a_blocks_round_trip() {
    let served = serve(&addon(), 3, vec![track(bytes(BLOCK_LEN * 64), None)], &nowhere()).unwrap();
    let now = connect(&served.tracks()[0].pipes[0]);
    let mut buffer = vec![0; ANSWER_HEAD + BLOCK_LEN];
    let mut trips = Vec::new();
    let started = QpcClock.now();
    for round in 0..1000_u64 {
        let at = QpcClock.now();
        let request = BlockRequest { stream: 3, track: 0, block: round % 64 };
        assert_eq!(ask(&now, request, &mut buffer).status, BlockStatus::Ok);
        trips.push(since(at));
    }
    let total = since(started);
    trips.sort();
    let mib = 1000.0 * 2.0 / total.as_secs_f64();
    let (p50, p99, max) = (trips[500], trips[990], trips[999]);
    println!("observed: {mib:.0} MiB/s; round trip p50 {p50:?}, p99 {p99:?}, max {max:?}");
    drop(now);
    served.close();
}

/// A source that keeps a map: its version rises when the test says so.
struct Mapped {
    version: Mutex<u64>,
    changed: Condvar,
}

impl BlockSource for Mapped {
    fn len(&self) -> u64 {
        1000
    }

    fn read(&self, _offset: u64, _into: &mut [u8], _want: Want) -> io::Result<usize> {
        Ok(0)
    }

    fn has_map(&self) -> bool {
        true
    }

    fn map_after(&self, seen: u64) -> Option<Vec<u8>> {
        let mut version = self.version.lock().unwrap_or_else(PoisonError::into_inner);
        while *version == seen {
            version = self.changed.wait(version).unwrap_or_else(PoisonError::into_inner);
        }
        // Version 0 ends the source.
        (*version != 0).then(|| version.to_le_bytes().to_vec())
    }
}

#[test]
fn a_source_with_a_map_serves_it_on_a_third_pipe_when_it_changed() {
    let _watchdog = Watchdog::new("serve-map", Duration::from_secs(30));
    let source = Arc::new(Mapped { version: Mutex::new(1), changed: Condvar::new() });
    let track = TrackSource {
        source: Arc::clone(&source) as Arc<dyn BlockSource>,
        identity: "etag".to_owned(),
        layout: None,
    };
    let served = serve(&addon(), 9, vec![track], &nowhere()).unwrap();
    let [track] = served.tracks() else { panic!("one track") };
    assert_eq!(track.pipes.len(), 3, "now, ahead and the map");
    assert!(track.is_well_formed());
    let pipe = connect(&track.pipes[2]);
    let ask_after = |seen: u64| {
        let mut buffer = vec![0; ANSWER_HEAD + BLOCK_LEN];
        let request = BlockRequest { stream: 9, track: 0, block: seen };
        let answer = ask(&pipe, request, &mut buffer);
        let len = usize::try_from(answer.len).unwrap();
        (answer.status, buffer[ANSWER_HEAD..ANSWER_HEAD + len].to_vec())
    };
    assert_eq!(ask_after(0), (BlockStatus::Ok, 1_u64.to_le_bytes().to_vec()));
    // The same version again: the answer waits for the change.
    let set = |to: u64| {
        *source.version.lock().unwrap() = to;
        source.changed.notify_all();
    };
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| ask_after(1));
        set(2);
        assert_eq!(waiting.join().unwrap(), (BlockStatus::Ok, 2_u64.to_le_bytes().to_vec()));
        let waiting = scope.spawn(|| ask_after(2));
        set(0);
        assert_eq!(waiting.join().unwrap(), (BlockStatus::Lost, Vec::new()), "the source ended");
    });
    served.close();
}
