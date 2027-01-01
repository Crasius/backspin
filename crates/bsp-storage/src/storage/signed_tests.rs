//! How long a signed address is used, against a store on loopback that takes one no more when the
//! test says.

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};

use backspin_contract::clip::mins;
use bsp_cloud::limit::Limits;
use bsp_cloud::target::Cut;
use bsp_cloud::verify::Md5;
use bsp_model::addon::AddonId;
use bsp_model::time::ManualClock;
use bsp_store::AppPaths;

use super::calls::Wanted;
use super::*;

const OWN: &str = "the test's own loopback listener is sound";

#[derive(Default)]
struct Inside {
    /// The addresses signed so far; each names its count.
    signed: u32,
    /// The addresses up to this one ran out, and the store answers them with that status.
    ran_out: (u32, u16),
    /// The addresses asked for to read.
    reads: u32,
    /// The questions what lies there.
    looks: u32,
    /// The one file is not there any more.
    is_gone: bool,
    /// The store answers everything with a status of 200 and the text of an error.
    is_ill: bool,
}

/// The service and its store in one: one file, and uploads that nobody finishes.
struct SigningStore {
    inside: Mutex<Inside>,
    at: String,
    bytes: Vec<u8>,
}

impl SigningStore {
    fn start(bytes: Vec<u8>) -> Arc<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").expect(OWN);
        let at = format!("http://{}", listener.local_addr().expect(OWN));
        let own = Arc::new(Self { inside: Mutex::default(), at, bytes });
        let store = Arc::clone(&own);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let store = Arc::clone(&store);
                std::thread::spawn(move || store.serve(stream));
            }
        });
        own
    }

    /// Every address it signed ran out now.
    fn all_ran_out(&self, status: u16) {
        let mut inside = lock(&self.inside);
        inside.ran_out = (inside.signed, status);
    }

    fn address(&self) -> String {
        let mut inside = lock(&self.inside);
        inside.signed += 1;
        format!("{}/{}", self.at, inside.signed)
    }

    /// Answers one connection of the store until its other end is done.
    fn serve(&self, stream: TcpStream) -> Option<()> {
        let mut out = stream.try_clone().ok()?;
        let mut stream = BufReader::new(stream);
        loop {
            let mut head = Vec::new();
            loop {
                let mut line = String::new();
                if stream.read_line(&mut line).ok()? == 0 {
                    return None;
                }
                match line.trim_end() {
                    "" => break,
                    line => head.push(line.to_ascii_lowercase()),
                }
            }
            let of = |name: &str| {
                head.iter().find_map(|line| Some(line.strip_prefix(name)?.trim().to_owned()))
            };
            let mut body = vec![0; of("content-length:").map_or(0, |own| own.parse().unwrap())];
            stream.read_exact(&mut body).ok()?;
            let count: u32 = head[0].split(' ').nth(1)?.strip_prefix('/')?.parse().ok()?;
            let (last, status) = lock(&self.inside).ran_out;
            let is_ill = lock(&self.inside).is_ill;
            let (status, more, body) = if count <= last {
                (status, String::new(), &[][..])
            } else if is_ill {
                (200, String::new(), &b"<Error><Code>InternalError</Code></Error>"[..])
            } else if let Some(range) = of("range: bytes=") {
                let (from, to) = range.split_once('-')?;
                let whole = self.bytes.len();
                let named = format!("etag: \"e\"\r\ncontent-range: bytes {range}/{whole}\r\n");
                (206, named, self.bytes.get(from.parse().ok()?..=to.parse().ok()?)?)
            } else if head[0].starts_with("get ") {
                (200, "etag: \"e\"\r\n".to_owned(), &self.bytes[..])
            } else {
                (200, format!("etag: \"{}\"\r\n", Md5::of(&body)), &[][..])
            };
            let length = body.len();
            write!(out, "HTTP/1.1 {status} Said\r\n{more}content-length: {length}\r\n\r\n").ok()?;
            out.write_all(body).ok()?;
        }
    }
}

impl Signs for SigningStore {
    fn call(&self, method: &str, args: Blob, answer: SyncSender<Result<Blob, Fault>>) {
        let own = match method {
            "begin" => encode(&Begun { upload: "upload".to_owned(), parts: 1 }),
            "parts" => {
                let (which,): (WhichParts,) = decode(&args.0).unwrap();
                let part = |number| {
                    let url = self.address();
                    PartAddress { number, bytes: 1000, url, holds: mins(15) }
                };
                encode(&which.numbers.into_iter().map(part).collect::<Vec<_>>())
            }
            "finish" => {
                let (object, name) = ("upload".to_owned(), "clip".to_owned());
                let (bytes, etag) = (self.bytes.len() as u64, "e".to_owned());
                encode(&Stored { object, name, bytes, etag, at: 0 })
            }
            "read" => {
                lock(&self.inside).reads += 1;
                let (url, bytes) = (self.address(), self.bytes.len() as u64);
                encode(&ReadAddress { url, bytes, etag: "e".to_owned(), holds: mins(15) })
            }
            "look" => {
                let mut inside = lock(&self.inside);
                inside.looks += 1;
                if inside.is_gone {
                    let gone = Fault { kind: FaultKind::Missing, text: "it is gone".to_owned() };
                    return answer.send(Err(gone)).unwrap();
                }
                drop(inside);
                let bytes = self.bytes.len() as u64;
                encode(&Stored { bytes, etag: "e".to_owned(), ..Stored::default() })
            }
            other => panic!("nobody expected `{other}`"),
        };
        answer.send(Ok(Blob(own))).unwrap();
    }

    fn may_reach(&self, host: &str) -> bool {
        host == "127.0.0.1"
    }

    fn home(&self) -> String {
        self.at.clone()
    }
}

/// The way to the files of `service`, on a clock the test moves.
fn target_of(service: &Arc<SigningStore>, tag: &str) -> (SignedTarget, Arc<ManualClock>) {
    let wall = WallTime::from_unix_millis(1_794_500_000_000);
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(1), wall));
    let dir = std::env::temp_dir().join(format!("bsp-signed-{tag}-{}", std::process::id()));
    let _absent = std::fs::remove_dir_all(&dir);
    let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
    let known = Arc::new(Known::load(&paths, &AddonId::new("test").unwrap()));
    let (signs, time) = (Arc::clone(service) as _, Arc::clone(&clock) as _);
    let notes = (dir.join("journals"), dir.join("speed-test.json"));
    (
        SignedTarget::new(
            Shared::new(signs, time, notes, (known, Box::new(|| {}))),
            "Backspin Cloud".to_owned(),
            &Lines::new(false, 4, &Limits::default()),
        ),
        clock,
    )
}

/// One signed address serves every range of a clip until shortly before it runs out, or until the
/// store takes it no more; the service counts them.
#[test]
fn net_a_read_address_is_kept_until_it_runs_out() {
    let bytes: Vec<u8> = (0..=255).cycle().take(4000).collect();
    let service = SigningStore::start(bytes.clone());
    let (target, clock) = target_of(&service, "read");
    let remote = RemoteRef { etag: Some("e".to_owned()), ..RemoteRef::named("clip".to_owned()) };
    let reads = |times: usize| {
        for from in 0..times {
            let mut into = vec![0; 1000];
            let range = ByteRange { start: from as u64, len: 1000 };
            let read = target.read(&remote, range, &mut into).expect("it reads");
            assert_eq!((read, &into[..]), (1000, &bytes[from..from + 1000]));
        }
        lock(&service.inside).reads
    };
    assert_eq!(reads(5), 1, "one address serves every range");
    clock.advance(TimeSpan::from_secs(13 * 60));
    assert_eq!(reads(1), 1);
    clock.advance(TimeSpan::from_secs(61));
    assert_eq!(reads(2), 2, "a new one before the last runs out");
    for (status, asked) in [(403, 3), (401, 4)] {
        service.all_ran_out(status);
        assert_eq!(reads(2), asked, "the store took the last one no more ({status})");
    }
}

/// Takes the bytes of a range that another connection brought.
struct Over(Cut, Vec<u8>);

impl Sink for Over {
    fn room(&mut self) -> &mut [u8] {
        &mut self.1
    }

    fn came(&mut self, _count: usize) -> std::io::Result<()> {
        Ok(())
    }

    fn cut(&self) -> Option<&Cut> {
        Some(&self.0)
    }
}

/// A range that another connection brought meanwhile ends its call.
#[test]
fn net_a_range_that_is_over_is_not_read() {
    let service = SigningStore::start(vec![7; 1000]);
    let (target, _clock) = target_of(&service, "over");
    let remote = RemoteRef { etag: Some("e".to_owned()), ..RemoteRef::named("clip".to_owned()) };
    let range = ByteRange { start: 0, len: 1000 };
    let mut into = Over(Cut::default(), vec![0; 1000]);
    assert_eq!(Target::fetch(&target, &remote, range, &mut into), Ok(1000));
    into.0.end();
    Target::fetch(&target, &remote, range, &mut into).expect_err("it is over");
}

/// An upload of 1000 bytes.
fn begun(target: &SignedTarget) -> Session {
    let plan = ObjectPlan {
        name: "clip".to_owned(),
        is_full_name: false,
        size: ByteSize::from_bytes(1000),
        part_size: ByteSize::from_bytes(5_242_880),
        checksum: false,
        over: None,
    };
    target.begin(&plan, None).expect("it begins")
}

/// Regression: a store that answers 200 with the text of an error had its text read as the file, and a part it
/// never took written down as one that is there.
#[test]
fn net_an_error_under_a_good_status_is_no_file_and_no_part() {
    let bytes: Vec<u8> = (0..=255).cycle().take(1000).collect();
    let service = SigningStore::start(bytes.clone());
    let (target, _clock) = target_of(&service, "ill");
    let stat = RemoteStat {
        size: ByteSize::from_bytes(1000),
        etag: "e".to_owned(),
        ..RemoteStat::default()
    };
    let remote = RemoteRef::of(&Recorded { object: "clip".to_owned(), stat });
    let address = target.read_address("clip", Wanted::Held).expect("the service answers");
    let (range, session) = (ByteRange { start: 0, len: 1000 }, begun(&target));
    for is_ill in [true, false] {
        lock(&service.inside).is_ill = is_ill;
        let (mut read, mut fetched) = (vec![0; 1000], Over(Cut::default(), vec![0; 1000]));
        let (md5, mut body) = (Some(Md5::of(&bytes)), &bytes[..]);
        let piece =
            Piece { number: 1, len: 1000, md5, crc64nvme: None, body: &mut body, cut: None };
        let calls = [
            ("read", target.read(&remote, range, &mut read).map(drop)),
            ("fetch", Target::fetch(&target, &remote, range, &mut fetched).map(drop)),
            ("open", target.open(&remote, range).map(drop)),
            ("a small file", target.fetch(&address, &remote).map(|own| assert_eq!(own, bytes))),
            ("a part", target.send(&session, piece).map(drop)),
        ];
        for (name, came_to) in calls {
            let is_so = if is_ill {
                came_to.as_ref().is_err_and(|error| error.is(Problem::Busy))
            } else {
                came_to.is_ok()
            };
            assert!(is_so, "{name}, ill: {is_ill}: {came_to:?}");
        }
        assert_eq!(read == bytes, !is_ill);
    }
    // Regression: nobody asked whether a small file is the one the list named.
    let other = RemoteRef { etag: Some("another".to_owned()), ..remote };
    let replaced = target.fetch(&address, &other).expect_err("it is another file");
    assert_eq!(replaced.problem, Problem::Replaced);
}

/// A part whose address ran out goes up with a new one at the next try, whichever status the store
/// answers: Backblaze B2 says 401, others 403.
#[test]
fn net_a_part_address_that_ran_out_is_asked_for_again() {
    let service = SigningStore::start(Vec::new());
    let (target, _clock) = target_of(&service, "part");
    let bytes = vec![7; 1000];
    for status in [401, 403] {
        let session = begun(&target);
        let send_until = |cut: Option<&Cut>| {
            let (md5, mut body) = (Some(Md5::of(&bytes)), &bytes[..]);
            let piece = Piece { number: 1, len: 1000, md5, crc64nvme: None, body: &mut body, cut };
            target.send(&session, piece)
        };
        let send = || send_until(None);
        // One that another connection brought goes nowhere.
        let over = Cut::default();
        over.end();
        send_until(Some(&over)).expect_err("it is over");
        // The first send keeps the address, which then runs out.
        send().expect("the first address holds");
        service.all_ran_out(status);
        assert_eq!(send().expect_err("it ran out").problem, Problem::Busy, "{status}");
        send().expect("a new address");
    }
}

/// Regression: the look that another copy's delete rests on took the answer to the upload for the service's word
/// of now, and the file was gone already.
#[test]
fn net_what_was_just_made_is_asked_for_before_anything_rests_on_it() {
    let service = SigningStore::start(vec![7; 1000]);
    let (target, _clock) = target_of(&service, "made");
    let session = Session {
        object: "upload".to_owned(),
        upload_id: Some("upload".to_owned()),
        held: Vec::new(),
        checksum: false,
        over: None,
    };
    for is_gone in [false, true] {
        lock(&service.inside).is_gone = is_gone;
        let made = target.finish(&session, &[], None).expect("it is made");
        let stat = target.stat(&made).expect("the upload ends with this look");
        assert_eq!(lock(&service.inside).looks, 2 * u32::from(is_gone), "the answer says it");
        target.finish(&session, &[], None).expect("it is made");
        let own = Recorded { object: made.object, stat };
        for _look in 0..2 {
            let held = target.prove(&own).expect("the service answers");
            assert_eq!(held.is_some(), !is_gone);
        }
        assert_eq!(lock(&service.inside).looks, 2 * u32::from(is_gone) + 2, "each look asks");
    }
    // Regression: a look took an address to read from, which the service counts as a clip watched.
    assert_eq!(lock(&service.inside).reads, 0, "a look reads nothing");
}
