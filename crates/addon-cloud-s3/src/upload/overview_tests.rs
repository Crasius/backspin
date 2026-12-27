//! What the page's Uploads card shows while the rounds go on (`bsp_addon_kit::uploads::overview`):
//! the control thread itself, its rounds driven by the test on a clock it steps, against a bucket on
//! loopback that takes every upload, holds it or refuses it as the test says.

use std::cell::Cell;
use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use bsp_addon_kit::pacing::{Pacing, Steps};
use bsp_addon_kit::uploads::overview::{Overview, State};
use bsp_addon_kit::uploads::recorder::GameLink;
use bsp_cloud::gate::Connection;
use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::{LineMeasurement, NetworkLimits, S3Target, TargetCheck, TargetKind};
use bsp_cloud::verify::Md5;
use bsp_cloud::{KeyStore, LineCounters, TargetId};
use bsp_model::clip::Sidecar;
use bsp_model::game::GameId;
use bsp_model::stats::RecorderState;
use bsp_model::units::Bitrate;

use super::*;
use crate::ui::Ask;

const OWN: &str = "the test's own files and its loopback listener are sound";
const DAY_MS: i64 = 86_400_000;

/// What the bucket does with an upload.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Puts {
    Taken,
    /// Read, and not answered while this holds.
    Held,
    Refused,
}

/// The bucket (module doc).
struct Bucket {
    puts: Mutex<Puts>,
    word: Condvar,
    /// The size and the `ETag` of each object by its address.
    objects: Mutex<HashMap<String, (usize, String)>>,
}

impl Bucket {
    fn listen() -> (String, Arc<Self>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect(OWN);
        let endpoint = format!("http://127.0.0.1:{}", listener.local_addr().expect(OWN).port());
        let bucket = Arc::new(Self {
            puts: Mutex::new(Puts::Taken),
            word: Condvar::new(),
            objects: Mutex::default(),
        });
        let served = Arc::clone(&bucket);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let bucket = Arc::clone(&served);
                std::thread::spawn(move || bucket.serve(stream));
            }
        });
        (endpoint, bucket)
    }

    fn does(&self, puts: Puts) {
        *self.puts.lock().unwrap_or_else(PoisonError::into_inner) = puts;
        self.word.notify_all();
    }

    fn serve(&self, mut stream: TcpStream) {
        while let Some(head) = head(&mut stream) {
            let line = head.lines().next().unwrap_or_default().to_owned();
            let length = head.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse().ok())?
            });
            let mut body = Vec::new();
            let _gone = (&stream).take(length.unwrap_or(0)).read_to_end(&mut body);
            let mut words = line.split(' ');
            let (method, address) = (words.next().unwrap_or_default(), words.next());
            let address = address.unwrap_or_default().split('?').next().unwrap_or_default();
            let puts = self.puts.lock().unwrap_or_else(PoisonError::into_inner);
            let is_held = |puts: &mut Puts| method == "PUT" && *puts == Puts::Held;
            let puts = *self.word.wait_while(puts, is_held).unwrap_or_else(PoisonError::into_inner);
            let mut objects = self.objects.lock().unwrap_or_else(PoisonError::into_inner);
            if method == "PUT" && puts == Puts::Taken {
                objects.insert(address.to_owned(), (body.len(), Md5::of(&body).to_string()));
            }
            let (size, etag) = objects.get(address).cloned().unwrap_or_default();
            let status = match method {
                "PUT" if puts == Puts::Refused => "422 Unprocessable Content",
                "PUT" => "200 OK",
                "HEAD" if !etag.is_empty() => "200 OK",
                "DELETE" => "204 No Content",
                _ => "404 Not Found",
            };
            let size = if method == "HEAD" { size } else { 0 };
            let answer =
                format!("HTTP/1.1 {status}\r\nETag: \"{etag}\"\r\nContent-Length: {size}\r\n\r\n");
            drop(objects);
            if stream.write_all(answer.as_bytes()).is_err() {
                return;
            }
        }
    }
}

/// The head of the next request; `None` when the connection ended.
fn head(stream: &mut TcpStream) -> Option<String> {
    let (mut head, mut byte) = (Vec::new(), [0_u8; 1]);
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).ok()?;
        head.push(byte[0]);
    }
    String::from_utf8(head).ok()
}

/// The add-on's control thread in the test's hands.
struct Rounds {
    dir: PathBuf,
    clock: Arc<Steps>,
    control: Control,
    /// How often the open page was drawn anew.
    drawn: Rc<Cell<u32>>,
    recorder: RecorderState,
    /// The resolver found the way to the bucket.
    is_resolved: bool,
}

impl Rounds {
    /// Over an empty library, uploading to `endpoint` what is older than a month.
    fn new(tag: &str, endpoint: String) -> Self {
        bsp_model::scratch::declare();
        let name = format!("bsp-s3-overview-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(&name);
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        std::fs::create_dir_all(paths.config_dir()).expect(OWN);
        std::fs::create_dir_all(paths.clips_dir()).expect(OWN);
        let clock =
            Steps::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1_794_500_000_000));
        let id = TargetId::new("test").expect(OWN);
        let keys = KeyStore::in_memory();
        keys.store(&id, &S3Keys::new("access".to_owned(), "hush".to_owned()).expect(OWN))
            .expect(OWN);
        let mut settings = Settings::default();
        settings.addons.set_enabled(AddonId::cloud_s3(), true);
        let place = S3Target {
            endpoint,
            bucket: "clips".to_owned(),
            region: "eu-1".to_owned(),
            ..S3Target::default()
        };
        let check = TargetCheck { at: clock.wall_now(), can_delete: true, stores_crc64nvme: false };
        let target = CloudTarget {
            id,
            name: "Test".to_owned(),
            kind: TargetKind::S3(place),
            after_upload: bsp_cloud::settings::AfterUpload::Keep,
            last_check: Some(check),
        };
        let cloud = CloudSettings {
            targets: vec![target],
            network: quiet(&clock),
            ..CloudSettings::default()
        };
        let timing = Pacing::Stepped(Arc::clone(&clock)).timing();
        let (post, mailbox) = Mailbox::new(Pacing::Stepped(Arc::clone(&clock)));
        // No recorder serves this pipe: the test says what it would.
        let recorder = GameLink::new(format!(r"\\.\pipe\Backspin.test.{name}"), Arc::new(|_| ()));
        let resolved = post.clone();
        let told = Arc::new(move |round, address| resolved.send(Mail::Resolved { round, address }));
        let online = || Ok(Connection { internet: true, metered: false });
        let drawn = Rc::new(Cell::new(0));
        let counted = Rc::clone(&drawn);
        let time = Arc::clone(&clock) as Arc<dyn Clock>;
        let control = Control::new(ControlSetup {
            paths,
            clock: Arc::clone(&time),
            timing,
            keys,
            settings,
            cloud,
            mailbox,
            post,
            gates: Gates::new(time, recorder, online, told),
            board: Board::new(None),
            facts: Arc::default(),
            draw_again: Box::new(move || counted.set(counted.get() + 1)),
        });
        Self {
            dir,
            clock,
            control,
            drawn,
            recorder: RecorderState::WaitingForGame,
            is_resolved: false,
        }
    }

    /// A clip of `len` bytes, two months old.
    fn clip(&self, number: u128, len: usize) -> PathBuf {
        let folder = self.dir.join("clips").join("Test Game");
        std::fs::create_dir_all(&folder).expect(OWN);
        let video = folder.join(format!("clip {number}.mp4"));
        std::fs::write(&video, vec![7_u8; len]).expect(OWN);
        let created = self.clock.wall_now().as_unix_millis() - 60 * DAY_MS;
        let age = Duration::from_millis(u64::try_from(created).expect(OWN));
        let file = std::fs::File::options().write(true).open(&video).expect(OWN);
        file.set_modified(UNIX_EPOCH + age).expect(OWN);
        let mut sidecar: Sidecar = serde_json::from_str(
            r#"{"version":5,"id":"1","game":"test","game_name":"Test Game","kind":"auto",
            "created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
            "frame_rate":{"num":60,"den":1},"bitrate":1}}"#,
        )
        .expect(OWN);
        // The clip's lock is named by its id and shared by the whole session.
        sidecar.id = ClipId::from_u128(u128::from(std::process::id()) << 64 | number);
        sidecar.title = Some(format!("Clip {number}"));
        sidecar.created = WallTime::from_unix_millis(created);
        bsp_store::library::write_new(&sidecar, &video).expect(OWN);
        video
    }

    fn take(&mut self, mail: Mail) {
        self.is_resolved |= matches!(mail, Mail::Resolved { .. });
        self.control.handle(mail);
    }

    fn says(&mut self, mail: Mail) -> Overview {
        self.take(mail);
        self.round()
    }

    fn round(&mut self) -> Overview {
        assert!(matches!(self.control.round(), Flow::Wait(_)), "it goes on");
        self.control.facts.page().overview.clone()
    }

    fn recorder_says(&mut self, state: RecorderState) -> Overview {
        self.recorder = state.clone();
        self.says(Mail::Recorder(state))
    }

    /// Lets `seconds` pass, with the recorder's report in each.
    fn pass(&mut self, seconds: u32) -> Overview {
        for _ in 0..seconds {
            self.clock.advance(TimeSpan::from_secs(1));
            while let Some(mail) = self.control.mailbox.try_recv() {
                self.take(mail);
            }
            let state = self.recorder.clone();
            self.recorder_says(state);
        }
        self.round()
    }

    /// Takes the answers of the add-on's own threads until the page shows what `wanted` holds for.
    fn until(&mut self, wanted: impl Fn(&Overview) -> bool) -> Overview {
        loop {
            let page = self.round();
            if wanted(&page) {
                return page;
            }
            self.wait();
        }
    }

    /// Takes the next answer of the add-on's own threads.
    fn wait(&mut self) {
        let mail = self.control.mailbox.recv(None).expect("a thread is still to answer");
        self.take(mail);
    }

    /// Lets the gates of the automatic uploads open: the minute without a game, the target's route
    /// from the resolver's thread, the quiet line.
    fn open_the_gates(&mut self) {
        self.recorder_says(RecorderState::WaitingForGame);
        self.pass(61);
        while !self.is_resolved {
            self.wait();
        }
        self.pass(31);
    }
}

impl Drop for Rounds {
    fn drop(&mut self) {
        let _in_use = std::fs::remove_dir_all(&self.dir);
    }
}

/// Limits no traffic of the tests' own makes busy, with a line that was tested.
fn quiet(clock: &Steps) -> NetworkLimits {
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let sample = LineCounters::to(loopback).sample(clock.now());
    NetworkLimits {
        line: Some(NetworkLimits::LINE.1),
        quiet_line: NetworkLimits::LINE.1,
        measured: Some(LineMeasurement {
            at: clock.wall_now(),
            interface: sample.expect("Windows reads the loopback interface's counters").interface,
            upload: Bitrate::from_mbps(100),
            download: Some(Bitrate::from_mbps(100)),
        }),
        ..NetworkLimits::default()
    }
}

fn in_game() -> RecorderState {
    RecorderState::Buffering { game: GameId::new("test") }
}

/// The page that opens in a game has its figures at once and starts nothing; after the game eight
/// clips go with two behind them, a pause holds all of them and what is beside the videos, and at
/// the end everything is up. Nothing new draws no page.
#[test]
fn the_page_follows_the_queue_from_the_game_to_the_end() {
    let (endpoint, bucket) = Bucket::listen();
    let mut rounds = Rounds::new("queue", endpoint);
    let videos: Vec<PathBuf> = (1..=10).map(|number| rounds.clip(number, 50_000)).collect();
    let page = rounds.recorder_says(in_game());
    assert_eq!((page.queued, page.stored), (None, None), "nobody asked");
    let page = rounds.says(Mail::View(Ask::Opened));
    assert_eq!((page.queued, page.stored, page.going.len()), (Some(10), Some(0), 0));
    assert_eq!(page.state, State::Held(WaitReason::Game.text().to_owned()));
    let drawn = rounds.drawn.get();
    rounds.pass(20);
    assert_eq!(rounds.drawn.get(), drawn, "nothing changed");

    bucket.does(Puts::Held);
    rounds.open_the_gates();
    let page = rounds.until(|page| page.going.len() == 8);
    assert_eq!((&page.state, page.queued), (&State::Going(None), Some(2)));
    let titles: Vec<&str> = page.going.iter().map(|going| going.title.as_str()).collect();
    assert!(titles.iter().all(|title| title.starts_with("Clip ")), "{titles:?}");
    let run = page.run.expect("clips go");
    assert!(run.total >= 500_000 && run.sent < run.total, "all ten: {run:?}");
    let page = rounds.says(Mail::View(Ask::Pause(true)));
    assert_eq!((page.state, page.queued, page.run), (State::Paused, Some(10), None));

    bucket.does(Puts::Taken);
    rounds.says(Mail::View(Ask::Pause(false)));
    rounds.pass(31);
    let page = rounds.until(|page| page.stored == Some(10) && page.going.is_empty());
    assert_eq!((page.state, page.queued, page.details), (State::UpToDate, Some(0), None));

    for video in &videos[..3] {
        let entry = bsp_store::library::read_entry(video).expect(OWN);
        bsp_store::library::update_sidecar(&entry, |sidecar| {
            sidecar.tags = vec!["best".to_owned()];
        })
        .expect(OWN);
    }
    rounds.says(Mail::View(Ask::Pause(true)));
    let page = rounds.says(Mail::View(Ask::Opened));
    let far = |page: &Overview| page.details.map(|details| (details.done, details.total));
    assert_eq!((&page.state, far(&page)), (&State::Paused, Some((0, 3))));
    assert_eq!(far(&rounds.pass(60)), Some((0, 3)), "the pause holds them too");
    rounds.says(Mail::View(Ask::Pause(false)));
    rounds.pass(31);
    let one = rounds.until(|page| far(page).is_some_and(|(done, _)| done > 0));
    assert_eq!((&one.state, far(&one).map(|(_, total)| total)), (&State::Details, Some(3)));
    let page = rounds.until(|page| page.details.is_none());
    assert_eq!((page.state, page.stored), (State::UpToDate, Some(10)));
}

/// What the bucket did not take rests and is named; "Try again" sends it at once, in a game too.
#[test]
fn what_failed_goes_again_when_the_user_asks() {
    let (endpoint, bucket) = Bucket::listen();
    let mut rounds = Rounds::new("again", endpoint);
    let _videos = [1, 2].map(|number| rounds.clip(number, 50_000));
    bucket.does(Puts::Refused);
    rounds.says(Mail::View(Ask::Opened));
    rounds.open_the_gates();
    let page = rounds.until(|page| page.failed.as_ref().is_some_and(|failed| failed.clips == 2));
    assert_eq!((page.state, page.queued, page.stored), (State::Partly, Some(0), Some(0)));

    bucket.does(Puts::Taken);
    rounds.recorder_says(in_game());
    let page = rounds.says(Mail::View(Ask::TryAgain));
    assert_eq!((page.going.len(), page.tries, page.failed), (2, 1, None), "at once");
    let page = rounds.until(|page| page.stored == Some(2) && page.going.is_empty());
    assert_eq!((page.state, page.queued), (State::UpToDate, Some(0)));
}
