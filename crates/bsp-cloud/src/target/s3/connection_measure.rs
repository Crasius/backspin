//! What one clip costs and how fast it goes, up and down, through the whole of this crate and over
//! real sockets with TLS: the time, the CPU per gigabyte, the connections and handshakes.
//!
//! The store is a process of its own (this program again, [`serves`]), so its CPU is not counted. It
//! can stand for a line ([`Line`]): so much on one connection, so much on all, a round trip before
//! each answer and two before a new connection. A connection does not have its rate at once ([`Grows`]).
//! What is on its way over a connection is what its share of the line carries in a round trip, so one that
//! ends in the middle of an answer costs the line that much.
//! What this store needs itself for an answer is part of that round trip. What goes beyond it is said, added
//! up over all answers. It stays in the time: the answers go side by side, so nobody can tell how much of it
//! the clip waited for, and a time without it was shorter than the line allows.
//! The loopback itself has none of that; without a line the numbers are what the machine can do. Nothing
//! here leaves this PC.
//!
//! `BSP_LINE=<Mbit/s of all>,<of one connection>,<round trip in ms>` measures one line alone; with
//! `,<Mbit/s>,<more each second>` behind it a connection begins with that and gets that much more, and
//! with 0 for one connection each has another rate ([`DRAWN`]).
//! `BSP_THINK=<ms>` lets the store think before each answer, `BSP_CLIP=<MB>` is another clip,
//! `BSP_WAYS=crc` a store that keeps checksums of its own, `BSP_LANES=<n>` another number of connections,
//! `BSP_PART=<MiB>` parts of another size, and `BSP_CPU=1` says what each thread used. `BSP_CALLS=1` has the store say when each call was there whole,
//! in milliseconds, and over which connection, and how much of the line was used in each tenth of a second.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bsp_media::ByteSource;
use bsp_model::time::QpcClock;
use bsp_model::units::{Bitrate, ByteSize};
use bsp_testkit::cpu::{self, mark, report};
use rustls::pki_types::CertificateDer;

use super::connection_tests::{job_at, lines_with, server, trusting};
use super::store::{Act, Reply, Shape, Store, Ways};
use super::*;
use crate::CloudCopy;
use crate::pace::{Pace, Progress};
use crate::source::{Cache, Near, Stream, StreamEnv, StreamSetup, StreamedClip};
use crate::transfer::test_support::Bench;
use crate::transfer::{Bringing, ClipUpload, Lanes, Transfer};
use crate::wait::{StopSignal, Timing};

/// Where the store tells what it counted.
const COUNTS: &str = "counts";
const MB: usize = 1_000_000;
/// Bytes after which a connection has another rate ([`Grows`]).
const GROWS_BY: usize = 4 << 10;

fn number(name: &str, usual: usize) -> usize {
    std::env::var(name).ok().map_or(usual, |own| own.parse().expect("a number"))
}

fn ways() -> String {
    std::env::var("BSP_WAYS").unwrap_or_else(|_| "md5".to_owned())
}

/// What the connections of a line to a store have at most that is not the same for all, in Mbit/s and
/// in the order they are opened: 20 to 90, as a move of 107 clips to Backblaze B2 looked. Drawn once.
const DRAWN: [u64; 24] = [
    64, 31, 88, 45, 72, 24, 57, 83, 39, 90, 28, 51, 76, 20, 68, 42, 86, 35, 60, 79, 26, 54, 48, 70,
];

/// How a new connection comes to its rate, which it keeps over a pause.
#[derive(Clone, Copy, Debug)]
enum Grows {
    /// As TCP begins: ten packets in the first round trip, and in each one after it twice as many.
    Doubling,
    /// From so many bits a second by so many more in each second it is used: a line on which its first
    /// packets were lost.
    Slowly { from: u64, by: u64 },
}

/// A line: bits a second of all connections and of one, and a round trip.
#[derive(Clone, Copy, Debug)]
struct Line {
    all: u64,
    /// 0 for a rate of its own for each ([`DRAWN`]).
    one: u64,
    round_trip: Duration,
    grows: Grows,
}

impl Line {
    const fn new(all_mbps: u64, one_mbps: u64, round_trip_ms: u64) -> Self {
        let round_trip = Duration::from_millis(round_trip_ms);
        let (all, one) = (all_mbps * 1_000_000, one_mbps * 1_000_000);
        Self { all, one, round_trip, grows: Grows::Doubling }
    }

    fn read(text: &str) -> Self {
        let own: Vec<u64> = text.split(',').map(|own| own.parse().expect("a number")).collect();
        let line = Self::new(own[0], own[1], own[2]);
        match own[3..] {
            [from, by] => {
                let grows = Grows::Slowly { from: from * 1_000_000, by: by * 1_000_000 };
                Self { grows, ..line }
            }
            _ => line,
        }
    }

    fn written(self) -> String {
        let (all, one) = (self.all / 1_000_000, self.one / 1_000_000);
        let line = format!("{all},{one},{}", self.round_trip.as_millis());
        match self.grows {
            Grows::Doubling => line,
            Grows::Slowly { from, by } => {
                format!("{line},{},{}", from / 1_000_000, by / 1_000_000)
            }
        }
    }

    /// The most `connection` gets, in bits a second.
    fn most(&self, connection: usize) -> u64 {
        if self.one > 0 { self.one } else { DRAWN[connection % DRAWN.len()] * 1_000_000 }
    }

    /// What `connection` begins with, in bits a second.
    fn first(&self, connection: usize) -> u64 {
        match self.grows {
            Grows::Doubling => self.a_round_trip(10 * 1_460),
            Grows::Slowly { from, .. } => from,
        }
        .clamp(1, self.most(connection))
    }

    /// `bytes` in each round trip, in bits a second.
    fn a_round_trip(&self, bytes: usize) -> u64 {
        let bits = u64::try_from(bytes).unwrap_or(0).saturating_mul(8_000_000);
        bits / u64::try_from(self.round_trip.as_micros()).unwrap_or(1).max(1)
    }

    /// What `connection` has after `bytes` that took `took` at `rate`.
    fn then(&self, connection: usize, rate: u64, (bytes, took): (usize, Duration)) -> u64 {
        let more = match self.grows {
            // Each byte that arrived makes the window a byte larger.
            Grows::Doubling => self.a_round_trip(bytes),
            Grows::Slowly { by, .. } => {
                by.saturating_mul(u64::try_from(took.as_micros()).unwrap_or(0)) / 1_000_000
            }
        };
        rate.saturating_add(more).min(self.most(connection))
    }
}

/// When the bytes so far have crossed the line: of all connections, and of each with its rate.
struct Busy {
    line: Line,
    /// How long the store thinks before each answer.
    thinks: Duration,
    until: Mutex<Until>,
    began: Instant,
    /// The bytes that crossed in each tenth of a second since then.
    crossed: Arc<Mutex<Vec<usize>>>,
    /// When the last bytes came over each connection.
    came: Mutex<HashMap<usize, Instant>>,
    /// Milliseconds the store needed beyond its round trips.
    own: Arc<AtomicUsize>,
}

#[derive(Default)]
struct Until {
    all: Option<Instant>,
    each: HashMap<usize, (Instant, u64)>,
}

#[expect(clippy::disallowed_methods, reason = "the line of a measurement runs on real time")]
impl Busy {
    fn crosses(&self, connection: usize, bytes: usize) {
        // What the system's timer wakes late is caught up with.
        let (now, late) = (Instant::now(), Duration::from_millis(20));
        let since = now.checked_sub(late).unwrap_or(now);
        let takes = |bytes: usize, rate: u64| {
            Duration::from_nanos(u64::try_from(bytes).unwrap_or(0) * 8_000_000_000 / rate.max(1))
        };
        let end = {
            let mut until = self.until.lock().unwrap_or_else(PoisonError::into_inner);
            let all = until.all.unwrap_or(since).max(since) + takes(bytes, self.line.all);
            until.all = Some(all);
            let (one, rate) = until
                .each
                .entry(connection)
                .or_insert_with(|| (since, self.line.first(connection)));
            let mut took = Duration::ZERO;
            // It grows with every packet, not with every write of the store.
            for step in (0..bytes).step_by(GROWS_BY).map(|at| GROWS_BY.min(bytes - at)) {
                let own = takes(step, *rate);
                took += own;
                *rate = self.line.then(connection, *rate, (step, own));
            }
            *one = (*one).max(since) + took;
            all.max(*one)
        };
        let tenth = usize::try_from(now.duration_since(self.began).as_millis() / 100).unwrap_or(0);
        let mut crossed = self.crossed.lock().unwrap_or_else(PoisonError::into_inner);
        let len = crossed.len().max(tenth + 1);
        crossed.resize(len, 0);
        crossed[tenth] += bytes;
        drop(crossed);
        // Shorter waits than the system's timer add up in `until` and are made up later.
        if end.saturating_duration_since(now) > Duration::from_millis(2) {
            std::thread::sleep(end - now);
        }
    }
}

impl Shape for Busy {
    /// One round trip for TCP and one for TLS.
    #[expect(clippy::disallowed_methods, reason = "the round trips of a measurement's line")]
    fn opens(&self) {
        std::thread::sleep(self.line.round_trip * 2);
    }

    #[expect(clippy::disallowed_methods, reason = "a measurement reads the clock")]
    fn came(&self, connection: usize, bytes: usize) {
        self.crosses(connection, bytes);
        let mut came = self.came.lock().unwrap_or_else(PoisonError::into_inner);
        came.insert(connection, Instant::now());
    }

    fn goes(&self, connection: usize, bytes: usize) {
        self.crosses(connection, bytes);
    }

    #[expect(clippy::disallowed_methods, reason = "a measurement reads the clock")]
    fn at_once(&self, connection: usize) -> usize {
        let since = Instant::now().checked_sub(self.line.round_trip);
        let until = self.until.lock().unwrap_or_else(PoisonError::into_inner);
        let is_used = |own: &&(Instant, u64)| since.is_none_or(|since| own.0 > since);
        let used = until.each.values().filter(is_used).count().max(1);
        let share = self.line.all / u64::try_from(used).unwrap_or(1);
        let rate = share.min(self.line.most(connection));
        let round_trip = u64::try_from(self.line.round_trip.as_micros()).unwrap_or(0);
        let bytes = rate / 8 * round_trip / 1_000_000;
        usize::try_from(bytes).unwrap_or(usize::MAX).clamp(16 << 10, 256 << 10)
    }

    #[expect(clippy::disallowed_methods, reason = "the round trip of a measurement's line")]
    fn answers(&self, connection: usize) {
        // Of this call alone: one without a body has none.
        let came = self.came.lock().unwrap_or_else(PoisonError::into_inner).remove(&connection);
        let (own, takes) =
            (came.map_or(Duration::ZERO, |own| own.elapsed()), self.line.round_trip + self.thinks);
        std::thread::sleep(takes.saturating_sub(own));
        let beyond = usize::try_from(own.saturating_sub(takes).as_millis()).unwrap_or(0);
        self.own.fetch_add(beyond, Ordering::SeqCst);
    }
}

/// The store in a process of its own; it ends with this.
struct Other {
    process: Child,
    endpoint: String,
    lines: Lines,
    /// What proves an upload to it.
    proof: Proof,
}

impl Other {
    fn start(ways: &str, line: Option<Line>) -> Self {
        let own = std::env::current_exe().unwrap();
        let mut process = Command::new(own)
            .args(["--ignored", "--exact", "--nocapture", "target::s3::connection_measure::serves"])
            .env("BSP_STORE_WAYS", ways)
            .env("BSP_STORE_LINE", line.map(Line::written).unwrap_or_default())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let said = BufReader::new(process.stdout.take().unwrap());
        let said = said.lines().map(Result::unwrap).find_map(|line| {
            let (_, own) = line.split_once("store at ")?;
            own.split_once(' ').map(|(at, der)| (at.to_owned(), der.trim().to_owned()))
        });
        let (endpoint, der) = said.unwrap();
        let der: Vec<u8> = (0..der.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&der[at..at + 2], 16).unwrap())
            .collect();
        let lines = lines_with(&trusting(CertificateDer::from(der)), LINES);
        let proof = if ways == "crc" { Proof::Checksum } else { Proof::Ahead };
        Self { process, endpoint, lines, proof }
    }

    fn job(&self) -> S3Target {
        job_at(self.endpoint.clone(), &self.lines, self.proof)
    }

    /// The connections, those among them that resumed a session, the requests, and the milliseconds the
    /// store needed itself, so far.
    fn counts(&self) -> [usize; 4] {
        let mut into = [0; 64];
        let range = ByteRange { start: 0, len: 64 };
        let named = RemoteRef::named(format!("clips/{COUNTS}"));
        let read = self.job().read(&named, range, &mut into).unwrap();
        let text = String::from_utf8(into[..read].to_vec()).unwrap();
        let mut own = text.split(' ').map(|own| own.parse().unwrap());
        [(); 4].map(|()| own.next().unwrap())
    }
}

impl Drop for Other {
    fn drop(&mut self) {
        drop(self.process.stdin.take());
        let _ended = self.process.wait();
    }
}

#[test]
#[ignore = "measure: the store of the measurements beside it; they start it"]
#[expect(clippy::disallowed_methods, reason = "a measurement reads the clock")]
fn serves() {
    let ways = match std::env::var("BSP_STORE_WAYS").as_deref() {
        Ok("crc") => Ways::Crc,
        Ok("md5") => Ways::Md5,
        _ => return,
    };
    let line = std::env::var("BSP_STORE_LINE").ok().filter(|own| !own.is_empty());
    let (began, crossed) = (Instant::now(), Arc::new(Mutex::new(Vec::new())));
    let (all, needed) = (Arc::clone(&crossed), Arc::new(AtomicUsize::new(0)));
    let own_time = Arc::clone(&needed);
    let shape = line.map(|own| {
        let thinks = u64::try_from(number("BSP_THINK", 0)).unwrap();
        let (line, thinks) = (Line::read(&own), Duration::from_millis(thinks));
        let (until, came) = (Mutex::default(), Mutex::default());
        let own = Arc::clone(&own_time);
        Box::new(Busy { line, thinks, until, began, crossed, came, own }) as Box<dyn Shape>
    });
    let (server, der) = server();
    let der = der.iter().fold(String::new(), |hex, byte| format!("{hex}{byte:02x}"));
    let store = Store::over(ways, Some(server), shape);
    let own = store.clone();
    let requests = AtomicUsize::new(0);
    let says = number("BSP_CALLS", 0) > 0;
    store.meets(move |asked| {
        let requests = requests.fetch_add(1, Ordering::SeqCst);
        if says {
            let (at, keys) = (began.elapsed().as_millis(), asked.query.keys().map(String::as_str));
            let keys: Vec<_> = keys.filter(|own| !own.starts_with("X-Amz")).collect();
            let (part, len) = (asked.part().unwrap_or(0), asked.body.len());
            let (method, object, line) = (&asked.method, &asked.object, asked.connection);
            eprintln!("{at:>6} {method} {object} {keys:?} part {part} of {len} over {line}");
        }
        if !asked.object.ends_with(COUNTS) {
            return Act::Serve;
        }
        if says {
            let crossed = std::mem::take(&mut *all.lock().unwrap_or_else(PoisonError::into_inner));
            let mbps: Vec<_> = crossed.iter().map(|own| own * 80 / MB).collect();
            eprintln!("the line until {} ms, in Mbit/s: {mbps:?}", began.elapsed().as_millis());
        }
        let (accepted, resumed) = own.connections();
        let needed = needed.load(Ordering::SeqCst);
        let text = format!("{accepted} {resumed} {requests} {needed}");
        let range = format!("bytes 0-{}/{}", text.len() - 1, text.len());
        Act::Answer(Reply::new("206 Partial").header("content-range", range).with(text))
    });
    println!("store at {} {der}", store.endpoint());
    let _ended = std::io::stdin().read_to_end(&mut Vec::new());
}

/// The numbers of one way: how long, how fast, the CPU, and what it cost the store.
fn told(what: &str, bytes: u64, before: ([usize; 4], cpu::Mark), store: &Other) {
    let (counts, began) = before;
    let used = report(&began, &mark().unwrap());
    let after = store.counts();
    let [connections, resumed, requests, own] = [0, 1, 2, 3].map(|at| after[at] - counts[at]);
    #[expect(clippy::cast_precision_loss, reason = "a clip's size is far below 2^52")]
    let gigabytes = bytes as f64 / 1e9;
    let seconds = used.span_seconds();
    println!(
        "  {what}: {seconds:.2} s, {:.2} Gbit/s, {:.2} CPU s/GB, {connections} connections \
         ({resumed} resumed), {} requests, {own} ms of the store's own",
        gigabytes * 8.0 / seconds,
        used.process_seconds() / gigabytes,
        requests.saturating_sub(1)
    );
    if number("BSP_CPU", 0) > 0 {
        println!("{used}");
    }
}

/// The clip of `BSP_CLIP` megabytes in `bench`, with a sidecar, a picture and an input track.
fn clip_in(bench: &Bench, usual: usize) -> (PathBuf, usize) {
    let video = bench.path("clip.mp4");
    let len = number("BSP_CLIP", usual) * MB;
    fs::write(&video, crate::transfer::test_support::bytes(len)).unwrap();
    fs::write(video.with_extension("json"), Bench::sidecar()).unwrap();
    for (extension, len) in [("jpg", 60_000), ("bspinput", 300_000)] {
        let own = crate::transfer::test_support::bytes(len);
        fs::write(video.with_extension(extension), own).unwrap();
    }
    (video, len)
}

fn up_and_down(what: &str, ways: &str, line: Option<Line>) {
    let store = Other::start(ways, line);
    let bench = Bench::new("connection");
    let (back, (video, len)) = (bench.path("back.mp4"), clip_in(&bench, 400));
    let lanes = Arc::new(Lanes::new(number("BSP_LANES", crate::transfer::CONNECTIONS)));
    println!("{what}, {ways}, {} MB, {} lanes", len / MB, lanes.cap());
    let bytes = u64::try_from(len).unwrap();
    let before = (store.counts(), mark().unwrap());
    let copy = uploaded(&store.job(), &bench, &video, &lanes);
    assert!(copy.verified);
    told("up", bytes, before, &store);
    let before = (store.counts(), mark().unwrap());
    let (stop, progress, target) = (StopSignal::new(), Progress::new(), store.job());
    let pace = Pace::new(&QpcClock, &stop);
    let transfer = Transfer::new(&target, &pace, &progress).sharing(lanes, true);
    let bringing = Bringing { copy: &copy, dest: &back, map: None, held: None };
    transfer.download(bringing, &|_, _| {}).unwrap();
    told("down", bytes, before, &store);
}

pub(super) fn uploaded(
    target: &S3Target,
    bench: &Bench,
    video: &Path,
    lanes: &Arc<Lanes>,
) -> CloudCopy {
    let (stop, progress) = (StopSignal::new(), Progress::new());
    let pace = Pace::new(&QpcClock, &stop);
    let mut transfer = Transfer::new(target, &pace, &progress).sharing(Arc::clone(lanes), true);
    if let Some(mib) = Some(number("BSP_PART", 0)).filter(|mib| *mib > 0) {
        transfer.part_size = ByteSize::from_bytes(u64::try_from(mib).unwrap() << 20);
    }
    let copy = transfer.upload_clip(&ClipUpload {
        clip: Bench::clip(),
        target: &Bench::target_id(),
        video,
        recording: false,
        journal: &bench.journal(),
        checksum: false,
    });
    copy.unwrap()
}

#[test]
#[ignore = "measure: one clip up and down over the loopback, as fast as this PC can"]
fn a_clip_over_the_loopback() {
    for ways in ["md5", "crc"] {
        up_and_down("loopback", ways, None);
    }
}

#[test]
#[ignore = "measure: one clip up and down over lines of 1 and 2.5 Gbit/s; some minutes"]
fn a_clip_over_a_line() {
    if let Ok(own) = std::env::var("BSP_LINE") {
        return up_and_down(&format!("line {own}"), &ways(), Some(Line::read(&own)));
    }
    for all in [1000, 2500] {
        for round_trip in [20, 40, 80] {
            // One connection carries what a home line's to a bucket did (`transfer::lanes`).
            let line = Line::new(all, 121, round_trip);
            up_and_down(&format!("{all} Mbit/s, {round_trip} ms"), &ways(), Some(line));
        }
    }
}

/// How the app reads a clip that is only at the store.
fn plays(store: &Other, cache: &Arc<Cache>, copy: &CloudCopy) -> Near {
    let clip = StreamedClip { clip: Bench::clip(), copy, bitrate: Bitrate::from_mbps(50) };
    let env = StreamEnv {
        clock: Arc::new(QpcClock),
        timing: Timing::real(),
        placement: Arc::new(|| {}),
        setup: StreamSetup::default(),
    };
    let stream = Stream::open(Arc::new(store.job()), cache, &clip, env).unwrap();
    Near::of(stream, &clip, Path::new("clip.mp4")).unwrap()
}

/// Reads `len` bytes from `at` as a player does, in reads of a picture's size.
fn read(source: &dyn ByteSource, mut at: u64, len: u64) {
    let (end, mut into) = ((at + len).min(source.len()), vec![0; 64 << 10]);
    while at < end {
        at += u64::try_from(source.read_at(at, &mut into).unwrap()).unwrap();
    }
}

/// A clip played over `line`: read to its end as fast as it comes, and then, fetched anew, sought
/// into twenty times while the rest of it comes.
#[expect(clippy::disallowed_methods, reason = "a measurement reads the clock")]
fn played(what: &str, line: Option<Line>) {
    let store = Other::start("md5", line);
    let bench = Bench::new("played");
    let (video, len) = clip_in(&bench, 400);
    let lanes = Arc::new(Lanes::new(crate::transfer::CONNECTIONS));
    let copy = uploaded(&store.job(), &bench, &video, &lanes);
    println!("{what}, {} MB", len / MB);
    let bytes = u64::try_from(len).unwrap();
    let cache = |name: &str| Cache::open(bench.path(name), ByteSize::from_gib(4));
    let before = (store.counts(), mark().unwrap());
    let own = cache("first");
    let source = plays(&store, &own, &copy);
    read(&source, 0, 64 << 10);
    source.handle().wait_held().unwrap();
    told("all of it here", bytes, before, &store);
    let before = (store.counts(), mark().unwrap());
    read(&source, 0, bytes);
    told("read to its end", bytes, before, &store);
    drop((source, own));
    // The first picture, 2 MB of the clip and 8 MB, at its start and after each seek.
    let steps = |source: &dyn ByteSource, at: u64, began: Instant| {
        source.will_read(at);
        [64 << 10, 2 << 20, 8 << 20].map(|len| {
            read(source, at, len);
            began.elapsed()
        })
    };
    let own = cache("again");
    let began = Instant::now();
    let source = plays(&store, &own, &copy);
    println!("  its start {:.0?}", steps(&source, 0, began));
    let mut seeks: Vec<[Duration; 3]> = (1..=20_u64)
        .map(|seek| steps(&source, bytes / 1000 * (seek * 618 % 1000), Instant::now()))
        .collect();
    for (at, what) in ["the picture", "2 MB", "8 MB"].into_iter().enumerate() {
        seeks.sort_by_key(|own| own[at]);
        println!("  a seek to {what}: p50 {:.0?}, p90 {:.0?}", seeks[10][at], seeks[18][at]);
    }
}

#[test]
#[ignore = "measure: a clip that plays from the store, over the loopback and over lines"]
fn a_clip_that_plays() {
    if let Ok(own) = std::env::var("BSP_LINE") {
        return played(&format!("line {own}"), Some(Line::read(&own)));
    }
    played("loopback", None);
    for (all, round_trip) in [(100, 40), (250, 40), (1000, 20)] {
        let line = Line::new(all, 121, round_trip);
        played(&format!("{all} Mbit/s, {round_trip} ms"), Some(line));
    }
}
