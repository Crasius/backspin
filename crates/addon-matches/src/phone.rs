//! Sends a clip to a phone on the same network, only while the user has the sheet open: the phone
//! reads the address from a QR code and gets one page with the video and a button that saves it.
//!
//! - **What it gets.** A copy for phones, made by the recorder's export worker: H.264 that every
//!   phone plays, with the sounds mixed (a phone plays only the first of a clip's tracks). The copy
//!   goes when the sheet closes.
//! - **Who can get it.** The server stands on this PC's own address in a home network, on a port of
//!   Windows' choice, and answers only below a path of 128 random bits. Any other path is not
//!   found. It only gives this one file, takes nothing, and ends with the sheet or after
//!   [`LASTS`]. The address is never logged. Nothing leaves the network.

use bsp_i18n::{language, t};
use std::cell::Cell;
use std::fs::File;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bsp_ipc::VideoAsk;
use bsp_model::clip::VideoCodec;
use bsp_model::settings::{Limit, Picture, RateCap};
use bsp_model::time::{Clock, QpcClock, TimeSpan};
use bsp_model::units::Bitrate;
use qrcodegen::{QrCode, QrCodeEcc};

use crate::export;

/// The picture of the copy: about 90 MB a minute.
pub const FITTED: VideoAsk = VideoAsk::Preset {
    codec: VideoCodec::H264,
    limit: Limit::Bitrate(Bitrate::from_kbps(12_000)),
    picture: Picture::P1080,
    frame_rate: RateCap::Fps60,
};
/// How long the address answers at most.
const LASTS: TimeSpan = TimeSpan::from_secs(30 * 60);
/// How long a phone may take none of an answer.
const PATIENCE: Duration = Duration::from_secs(20);
/// How long a request's head may take, however it comes.
const HEARS: TimeSpan = TimeSpan::from_secs(4);
/// Requests answered at a time, and of one device: a phone's player opens a few.
const AT_ONCE: usize = 8;
const EACH: usize = 4;
/// The bytes of the video sent between two looks whether the sheet closed.
const BLOCK: u64 = 256 * 1024;
/// The most bytes of a request's head.
const HEAD: usize = 8 * 1024;
/// The names of the copies, which a program that was cut off leaves behind.
const COPY: &str = "phone-";

/// Where a clip on its way to a phone stands.
#[derive(Clone)]
pub enum Stage {
    /// The copy is being made, in percent.
    Preparing(u8),
    /// The phone can read the address.
    Waiting(Arc<QrCode>),
    /// The phone has saved the whole video.
    Saved(Arc<QrCode>),
    Failed(String),
}

/// What the server waits for.
enum Event {
    Phone(TcpStream, IpAddr),
    /// A phone has saved the whole video.
    Saved,
    /// The sheet closed.
    Closed,
    /// The door takes no phone any more.
    Broken(io::Error),
}

/// A clip offered to a phone until this goes.
pub struct Offer {
    stage: Arc<Mutex<Stage>>,
    post: Sender<Event>,
}

impl Drop for Offer {
    fn drop(&mut self) {
        // A server that ended by itself hears nothing.
        let _over = self.post.send(Event::Closed);
    }
}

impl Offer {
    /// Offers the clip at `video`, called `title`; `folder` takes the copy.
    pub fn start(video: PathBuf, title: String, folder: PathBuf) -> Self {
        let (post, events) = mpsc::channel();
        let offer = Self { stage: Arc::new(Mutex::new(Stage::Preparing(0))), post: post.clone() };
        let stage = Arc::clone(&offer.stage);
        let run = move || {
            if let Err(sentence) = give(&video, &title, &folder, &stage, (&post, &events)) {
                tracing::warn!("{sentence}");
                set(&stage, Stage::Failed(sentence));
            }
        };
        if let Err(error) = std::thread::Builder::new().name("phone".to_owned()).spawn(run) {
            set(&offer.stage, Stage::Failed(t!("jobs.not_started", error = error.to_string())));
        }
        offer
    }

    pub fn stage(&self) -> Stage {
        self.stage.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

fn set(stage: &Mutex<Stage>, to: Stage) {
    *stage.lock().unwrap_or_else(PoisonError::into_inner) = to;
}

/// Removes the copies in `folder` that a program cut off left behind.
pub fn clean(folder: &Path) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(COPY) {
            export::remove(&entry.path());
        }
    }
}

/// Makes the copy and serves it until [`Event::Closed`].
fn give(
    video: &Path,
    title: &str,
    folder: &Path,
    stage: &Mutex<Stage>,
    (post, events): (&Sender<Event>, &Receiver<Event>),
) -> Result<(), String> {
    let secret = bsp_events::gsi_config::new_token()
        .map_err(|error| t!("phone.no_random", error = error.to_string()))?;
    let home = home().ok_or(t!("phone.no_network"))?;
    let copy = folder.join(format!("{COPY}{}.mp4", bsp_model::ids::ClipId::new(&QpcClock)));
    // Before the server runs nothing else is said.
    let is_closed = Cell::new(false);
    let is_wanted = || {
        is_closed.set(is_closed.get() || matches!(events.try_recv(), Ok(Event::Closed)));
        !is_closed.get()
    };
    let mut progress = |done: u64, of: u64| {
        let percent = done.saturating_mul(100) / of.max(1);
        set(stage, Stage::Preparing(u8::try_from(percent).unwrap_or(100)));
    };
    let made = export::copy((video, &copy), FITTED, "phone", &mut progress, &is_wanted);
    let served = made.and_then(|()| {
        if !is_wanted() {
            return Ok(());
        }
        let listener = TcpListener::bind((home, 0));
        let listener = listener.map_err(|error| t!("phone.no_port", error = error.to_string()))?;
        serve(&listener, &Shared::new(copy.clone(), title, &secret), stage, (post, events))
    });
    export::remove(&copy);
    served
}

/// This PC's address in its home network. Nothing is sent: the socket only asks Windows which way
/// out it would take.
fn home() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(own) if own.is_private() => Some(own),
        _ => None,
    }
}

/// What every request is answered from.
struct Shared {
    file: PathBuf,
    page: String,
    /// `/<secret>`
    path: String,
    /// The server ends: no answer goes on.
    is_over: AtomicBool,
    /// The devices whose requests are being answered, once for each request.
    open: Mutex<Vec<IpAddr>>,
}

impl Shared {
    fn new(file: PathBuf, title: &str, secret: &str) -> Arc<Self> {
        let title = title.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let page = include_str!("phone.html").replace("{path}", secret);
        let page = page.replace("{lang}", language().tag).replace("{save}", t!("phone.page_save"));
        let page = page.replace("{hint}", t!("phone.page_hint"));
        let page = page.replace("{title}", &title);
        let path = format!("/{secret}");
        let (is_over, open) = Default::default();
        Arc::new(Self { file, page, path, is_over, open })
    }

    /// Whether a request of `device` has a place, which it then takes.
    fn takes(&self, device: IpAddr) -> bool {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let own = open.iter().filter(|other| **other == device).count();
        let has_place = own < EACH && open.len() < AT_ONCE;
        if has_place {
            open.push(device);
        }
        has_place
    }

    fn leaves(&self, device: IpAddr) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = open.iter().position(|other| *other == device) {
            open.swap_remove(at);
        }
    }
}

/// Takes phones at `listener` and hands them to `post` until the server is over, which a last
/// connection of its own tells it ([`serve`]).
fn take_phones(listener: &TcpListener, shared: &Shared, post: &Sender<Event>) {
    loop {
        let event = match listener.accept() {
            _ if shared.is_over.load(Ordering::Acquire) => return,
            Ok((stream, device)) => Event::Phone(stream, device.ip()),
            // A phone that went away before it was taken.
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::ConnectionReset
                        | ErrorKind::ConnectionAborted
                        | ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(error) => Event::Broken(error),
        };
        let is_last = matches!(event, Event::Broken(_));
        if post.send(event).is_err() || is_last {
            return;
        }
    }
}

/// Answers phones at `listener` until [`Event::Closed`] or [`LASTS`], then cuts off what is still
/// being sent and waits for that.
fn serve(
    listener: &TcpListener,
    shared: &Arc<Shared>,
    stage: &Mutex<Stage>,
    (post, events): (&Sender<Event>, &Receiver<Event>),
) -> Result<(), String> {
    let no_answer = |error: io::Error| t!("phone.no_answer", error = error.to_string());
    let address = listener.local_addr().map_err(no_answer)?;
    let code = QrCode::encode_text(&format!("http://{address}{}", shared.path), QrCodeEcc::Medium);
    let code = Arc::new(code.map_err(|_| t!("phone.no_code").to_owned())?);
    set(stage, Stage::Waiting(Arc::clone(&code)));
    let (answers, all_done) = mpsc::channel();
    let ended = std::thread::scope(|scope| {
        let take = || take_phones(listener, shared, post);
        std::thread::Builder::new()
            .name("phone door".to_owned())
            .spawn_scoped(scope, take)
            .map_err(no_answer)?;
        let ended = answer_all(shared, (stage, &code), (post, events), &answers);
        shared.is_over.store(true, Ordering::Release);
        // Wakes the door; where it fails, a phone waits there already and does the same.
        let _woken = TcpStream::connect(address);
        ended
    });
    drop(answers);
    // Every answer holds the other end, and none outlasts the patience with a phone.
    let _over = all_done.recv_timeout(PATIENCE);
    ended
}

/// Answers each phone on a thread of its own until the sheet closed or the time is up.
fn answer_all(
    shared: &Arc<Shared>,
    (stage, code): (&Mutex<Stage>, &Arc<QrCode>),
    (post, events): (&Sender<Event>, &Receiver<Event>),
    answers: &Sender<()>,
) -> Result<(), String> {
    let until = QpcClock.now() + LASTS;
    loop {
        let left = u64::try_from((until - QpcClock.now()).as_millis()).unwrap_or(0);
        let (stream, device) = match events.recv_timeout(Duration::from_millis(left)) {
            Ok(Event::Phone(stream, device)) => (stream, device),
            Ok(Event::Saved) => {
                set(stage, Stage::Saved(Arc::clone(code)));
                continue;
            }
            Ok(Event::Closed) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Ok(Event::Broken(error)) => {
                return Err(t!("phone.no_answer", error = error.to_string()));
            }
            Err(RecvTimeoutError::Timeout) => return Err(t!("phone.expired").to_owned()),
        };
        if !shared.takes(device) {
            continue;
        }
        let (of_request, post, done) = (Arc::clone(shared), post.clone(), answers.clone());
        let run = move || {
            // A phone that goes away in the middle is no fault.
            if let Err(error) = answer(stream, &of_request, &post) {
                tracing::debug!("A phone's request ended: {error}");
            }
            of_request.leaves(device);
            drop(done);
        };
        if std::thread::Builder::new().name("phone request".to_owned()).spawn(run).is_err() {
            shared.leaves(device);
        }
    }
}

/// Reads one request and answers it.
fn answer(mut stream: TcpStream, shared: &Shared, post: &Sender<Event>) -> io::Result<()> {
    stream.set_write_timeout(Some(PATIENCE))?;
    let mut read = |patience, some: &mut [u8]| {
        stream.set_read_timeout(Some(patience))?;
        stream.read(some)
    };
    let Some(head) = head(&mut read, &QpcClock)? else { return Ok(()) };
    let mut words = head.lines().next().unwrap_or_default().split(' ');
    let (method, target) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
    let has_body = match method {
        "GET" => true,
        "HEAD" => false,
        _ => return say(&mut stream, "405 Method Not Allowed", "Allow: GET, HEAD\r\n", b""),
    };
    let below = target.strip_prefix(shared.path.as_str());
    let saves = below == Some("/clip.mp4?save");
    match below {
        Some("") => {
            let kind = "Content-Type: text/html; charset=utf-8\r\nContent-Security-Policy: \
                        default-src 'none'; media-src 'self'; style-src 'unsafe-inline'\r\n";
            say(&mut stream, "200 OK", kind, if has_body { shared.page.as_bytes() } else { b"" })
        }
        Some("/clip.mp4" | "/clip.mp4?save") => {
            let mut file = File::open(&shared.file)?;
            let length = file.metadata()?.len();
            let asked = head.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("range").then(|| value.trim())
            });
            let Some((from, to)) = part(asked, length) else {
                let whole = format!("Content-Range: bytes */{length}\r\n");
                return say(&mut stream, "416 Range Not Satisfiable", &whole, b"");
            };
            let status = if asked.is_some() { "206 Partial Content" } else { "200 OK" };
            let range = asked.map(|_| {
                format!("Content-Range: bytes {from}-{}/{length}\r\n", to.saturating_sub(1))
            });
            let name =
                saves.then_some("Content-Disposition: attachment; filename=\"clip.mp4\"\r\n");
            write!(
                stream,
                "HTTP/1.1 {status}\r\n{COMMON}Content-Type: video/mp4\r\nAccept-Ranges: bytes\r\n\
                 Content-Length: {}\r\n{}{}\r\n",
                to - from,
                range.unwrap_or_default(),
                name.unwrap_or_default()
            )?;
            if has_body {
                file.seek(SeekFrom::Start(from))?;
                let mut at = from;
                while at < to && !shared.is_over.load(Ordering::Acquire) {
                    let sent = io::copy(&mut (&file).take(BLOCK.min(to - at)), &mut stream)?;
                    if sent == 0 {
                        break;
                    }
                    at += sent;
                }
                if saves && at == length {
                    // Before the phone sees the end of it.
                    let _over = post.send(Event::Saved);
                }
            }
            Ok(())
        }
        _ => say(&mut stream, "404 Not Found", "", b""),
    }
}

/// The headers of every answer: nothing is kept or guessed, and no other page hears the address.
const COMMON: &str = "Connection: close\r\nCache-Control: no-store\r\n\
                      Referrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n";

fn say(stream: &mut TcpStream, status: &str, more: &str, body: &[u8]) -> io::Result<()> {
    write!(stream, "HTTP/1.1 {status}\r\n{COMMON}{more}Content-Length: {}\r\n\r\n", body.len())?;
    stream.write_all(body)
}

/// Reads into the buffer for at most the time given.
type ReadFor<'a> = dyn FnMut(Duration, &mut [u8]) -> io::Result<usize> + 'a;

/// A request's head; `None` when it is no text, too long, too slow by `clock` or cut off.
fn head(read: &mut ReadFor<'_>, clock: &dyn Clock) -> io::Result<Option<String>> {
    let (mut head, mut some) = (Vec::new(), [0; 1024]);
    let until = clock.now() + HEARS;
    while !head.windows(4).any(|end| end == b"\r\n\r\n") {
        let left = u64::try_from((until - clock.now()).as_millis()).unwrap_or(0);
        if left == 0 {
            return Ok(None);
        }
        let read = read(Duration::from_millis(left), &mut some)?;
        if read == 0 || head.len() + read > HEAD {
            return Ok(None);
        }
        head.extend_from_slice(some.get(..read).unwrap_or_default());
    }
    Ok(String::from_utf8(head).ok())
}

/// The bytes `from` up to `to` of a file of `length` that a Range header asks for, the whole
/// without one; `None` when it holds none of them.
fn part(asked: Option<&str>, length: u64) -> Option<(u64, u64)> {
    let Some(asked) = asked else { return Some((0, length)) };
    let (from, to) = asked.strip_prefix("bytes=")?.split_once('-')?;
    let (from, to) = match (from, to) {
        ("", last) => (length.saturating_sub(last.parse().ok()?), length),
        (from, "") => (from.parse().ok()?, length),
        (from, to) => (from.parse().ok()?, to.parse::<u64>().ok()?.saturating_add(1).min(length)),
    };
    (from < to).then_some((from, to))
}

#[cfg(test)]
mod tests {
    use bsp_model::time::{ManualClock, Timestamp, WallTime};

    use super::*;

    /// A server of a file "0123456789" on this PC alone, and what it answers to `requests`.
    fn asked(requests: &[&str]) -> (Vec<String>, Stage) {
        let name = format!("bsp-phone-{:?}.mp4", std::thread::current().id());
        let file = std::env::temp_dir().join(name);
        std::fs::write(&file, "0123456789").unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let shared = Shared::new(file.clone(), "Ahri <5/1/7> & co", "secret");
        let stage = Arc::new(Mutex::new(Stage::Preparing(0)));
        let (post, events) = mpsc::channel();
        let (told, open) = (Arc::clone(&stage), post.clone());
        let server = std::thread::spawn(move || serve(&listener, &shared, &told, (&post, &events)));
        let answers = requests.iter().map(|request| {
            let mut stream = TcpStream::connect(address).unwrap();
            write!(stream, "{request}\r\nHost: x\r\n\r\n").unwrap();
            let mut all = String::new();
            stream.read_to_string(&mut all).unwrap();
            all
        });
        let answers = answers.collect();
        open.send(Event::Closed).unwrap();
        server.join().unwrap().unwrap();
        std::fs::remove_file(file).unwrap();
        let stage = stage.lock().unwrap().clone();
        (answers, stage)
    }

    #[test]
    fn only_who_has_the_address_gets_the_clip() {
        let (answers, stage) = asked(&[
            "GET /secret HTTP/1.1",
            "GET /secret/clip.mp4 HTTP/1.1",
            "GET / HTTP/1.1",
            "GET /clip.mp4 HTTP/1.1",
            "GET /other/clip.mp4 HTTP/1.1",
            "GET /secret/../../clip.mp4 HTTP/1.1",
            "GET /secret/C:/Windows/win.ini HTTP/1.1",
            "POST /secret HTTP/1.1",
            "HEAD /secret/clip.mp4 HTTP/1.1",
        ]);
        assert!(answers[0].starts_with("HTTP/1.1 200 OK"));
        assert!(answers[0].contains("Ahri &lt;5/1/7&gt; &amp; co"), "a title is no markup");
        assert!(answers[0].contains("/secret/clip.mp4?save"));
        assert!(answers[1].ends_with("\r\n\r\n0123456789"));
        for refused in &answers[2..7] {
            assert!(refused.starts_with("HTTP/1.1 404"), "{refused}");
            assert!(!refused.contains("0123") && !refused.contains("secret"), "{refused}");
        }
        assert!(answers[7].starts_with("HTTP/1.1 405"));
        assert!(answers[8].contains("Content-Length: 10\r\n") && answers[8].ends_with("\r\n\r\n"));
        assert!(matches!(stage, Stage::Waiting(_)), "watching it is not saving it");
    }

    #[test]
    fn a_player_reads_parts_and_a_whole_save_is_told() {
        let (answers, stage) = asked(&[
            "GET /secret/clip.mp4 HTTP/1.1\r\nrange: bytes=2-4",
            "GET /secret/clip.mp4 HTTP/1.1\r\nRange: bytes=99-",
            "GET /secret/clip.mp4?save HTTP/1.1",
        ]);
        assert!(answers[0].starts_with("HTTP/1.1 206"));
        assert!(answers[0].contains("Content-Range: bytes 2-4/10\r\n"));
        assert!(answers[0].ends_with("\r\n\r\n234"));
        assert!(answers[1].starts_with("HTTP/1.1 416"));
        assert!(answers[2].contains("attachment"));
        assert!(matches!(stage, Stage::Saved(_)));
    }

    /// A server of `length` zeros at its address, until the first of the ends says that the sheet
    /// closed; the second hears that it ended.
    fn server(name: &str, length: u64) -> (std::net::SocketAddr, Sender<Event>, Receiver<()>) {
        let file = std::env::temp_dir().join(format!("bsp-{name}-{}.mp4", std::process::id()));
        File::create(&file).unwrap().set_len(length).unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let ((post, events), (ends, ended)) = (mpsc::channel(), mpsc::channel());
        let open = post.clone();
        std::thread::spawn(move || {
            let shared = Shared::new(file.clone(), "", "secret");
            serve(&listener, &shared, &Mutex::new(Stage::Preparing(0)), (&post, &events)).unwrap();
            std::fs::remove_file(file).unwrap();
            drop(ends);
        });
        (address, open, ended)
    }

    #[test]
    fn closing_the_sheet_cuts_a_save_off() {
        let (address, open, ended) = server("cut", 256 * 1024 * 1024);
        let mut stream = TcpStream::connect(address).unwrap();
        write!(stream, "GET /secret/clip.mp4?save HTTP/1.1\r\n\r\n").unwrap();
        stream.read_exact(&mut [0; 4096]).unwrap();
        open.send(Event::Closed).unwrap();
        let rest = io::copy(&mut stream, &mut io::sink()).unwrap_or(0);
        assert!(rest < 200 * 1024 * 1024, "{rest} more bytes came");
        assert!(ended.recv().is_err(), "and the copy is gone");
    }

    #[test]
    fn one_device_has_its_places_and_no_more() {
        let (address, open, ended) = server("silent", 10);
        let silent: Vec<_> = (0..EACH).map(|_| TcpStream::connect(address).unwrap()).collect();
        let mut stream = TcpStream::connect(address).unwrap();
        let mut all = String::new();
        // One the server turned away may fail to send already.
        let _turned_away = write!(stream, "HEAD /secret HTTP/1.1\r\n\r\n")
            .and_then(|()| stream.read_to_string(&mut all));
        assert_eq!(all, "");
        drop(silent);
        open.send(Event::Closed).unwrap();
        assert!(ended.recv().is_err());
    }

    #[test]
    fn a_place_is_free_again_after_its_request() {
        let shared = Shared::new(PathBuf::new(), "", "secret");
        let device = |last| IpAddr::V4(Ipv4Addr::new(192, 168, 1, last));
        assert!((0..EACH).all(|_| shared.takes(device(1))) && !shared.takes(device(1)));
        assert!((EACH..AT_ONCE).all(|_| shared.takes(device(2))) && !shared.takes(device(3)));
        shared.leaves(device(1));
        assert!(shared.takes(device(1)));
    }

    #[test]
    fn a_device_that_sends_letter_by_letter_does_not_last_longer() {
        let clock = ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0));
        let mut waits = Vec::new();
        let mut read = |patience: Duration, some: &mut [u8]| {
            waits.push(patience.as_secs());
            clock.advance(TimeSpan::from_secs(1));
            some[0] = b'x';
            Ok(1)
        };
        assert_eq!(head(&mut read, &clock).unwrap(), None);
        assert_eq!(waits, [4, 3, 2, 1], "each letter has what is left of the whole");
    }

    #[test]
    fn a_range_is_held_to_the_file() {
        assert_eq!(part(None, 10), Some((0, 10)));
        for (asked, found) in [
            ("bytes=0-1", Some((0, 2))),
            ("bytes=4-", Some((4, 10))),
            ("bytes=-3", Some((7, 10))),
            ("bytes=-30", Some((0, 10))),
            ("bytes=5-18446744073709551615", Some((5, 10))),
            ("bytes=5-4", None),
            ("bytes=10-", None),
            ("bytes=-0", None),
            ("bytes=a-b", None),
            ("lines=1-2", None),
        ] {
            assert_eq!(part(Some(asked), 10), found, "{asked}");
        }
    }

    #[test]
    fn copies_left_behind_are_removed_and_nothing_else() {
        let folder = std::env::temp_dir().join(format!("bsp-phone-left-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["phone-1.mp4", "tagged.ledger"] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        clean(&folder);
        assert!(!folder.join("phone-1.mp4").exists() && folder.join("tagged.ledger").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
