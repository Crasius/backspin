//! A bucket for measurements that keeps no video: a program of its own that speaks S3 over plain
//! HTTP on this PC's loopback, behind a line of a set speed ([`Line`]), so thousands of clips and
//! terabytes need no memory and no disk.
//!
//! An object is laid by its length alone ([`Apart::lay`]) and gives the same bytes wherever it is
//! read; what is uploaded is summed as it comes and dropped, but for what is small. So `ETag`s,
//! versions, ranges and refusals are those of a real bucket that keeps versions (Backblaze B2), and
//! a copy of a copy is proven as there. It counts what a client costs it ([`Counts`]), and holds the
//! answer to one request on demand ([`Hold`]), for a test that ends its client right then.
//!
//! Whoever measures starts it with a test of its own that does nothing but [`serves`].

mod line;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{self, BufRead as _, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use serde::{Deserialize, Serialize};

pub use self::line::Line;
use self::line::{Flow, Way};
use super::answer::{elements, field};
use super::store::{Asked, asked_in};
use crate::transfer::PART_SIZE;
use crate::verify::{Md5, PartHasher, expected_etag};

const OWN: &str = "the measurement's own store is sound";
/// Bytes of a request or an answer at once.
const PIECE: usize = 256 << 10;
/// Objects up to this keep their bytes: what lies beside a video.
const SMALL: usize = 1 << 20;
/// Names in one page of a listing.
const PAGE: usize = 1000;
const LENGTH: &str = "x-hollow-length";
const COUNTS: &str = "hollow-counts";
const SAID: &str = "hollow at ";
const SETUP: &str = "BSP_HOLLOW";
const HELD: &str = "hollow holds";
const PART: &str = "x-hollow-part";

/// The bytes of every object, again and again.
static BYTES: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let words = (0..PART_SIZE / 8).flat_map(|_| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state.to_le_bytes()
    });
    words.collect()
});

/// One request that gets no answer while others do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hold {
    /// What it asks for, as [`Counts::requests`] says it, and the end of the name it is about.
    pub kind: String,
    pub name: String,
    /// The how manieth of its kind, from 1.
    pub at: u64,
    /// It is done first.
    pub is_done: bool,
}

/// How the store is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    /// None: as fast as this PC can.
    pub line: Option<Line>,
    /// Every so many requests one fails, in turns: refused as busy, and done without an answer. None
    /// for 0.
    pub fails_every: u64,
    pub holds: Option<Hold>,
}

impl Setup {
    fn written(&self) -> String {
        let line = self.line.map(Line::written).unwrap_or_default();
        let holds = self.holds.as_ref().map(|own| {
            let Hold { kind, name, at, is_done } = own;
            format!("{kind},{name},{at},{is_done}")
        });
        format!("{}/{line}/{}", self.fails_every, holds.unwrap_or_default())
    }

    fn read(text: &str) -> Option<Self> {
        let mut own = text.splitn(3, '/');
        let (fails, line, holds) = (own.next()?, own.next()?, own.next()?);
        let holds: Vec<&str> = holds.split(',').collect();
        let holds = match *holds {
            [kind, name, at, is_done] => Some(Hold {
                kind: kind.to_owned(),
                name: name.to_owned(),
                at: at.parse().ok()?,
                is_done: is_done == "true",
            }),
            _ => None,
        };
        Some(Self { line: Line::read(line), fails_every: fails.parse().ok()?, holds })
    }
}

/// What the store saw since it began.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Counts {
    pub connections: u64,
    /// By what they ask for.
    pub requests: BTreeMap<String, u64>,
    /// Bytes of bodies that came and that went, in each tenth of a second.
    pub came: Vec<u64>,
    pub went: Vec<u64>,
    /// Uploads in parts that are neither finished nor aborted now.
    pub unfinished: u64,
}

struct Upload {
    object: String,
    parts: BTreeMap<u32, (Md5, u64)>,
}

struct Kept {
    len: u64,
    etag: String,
    version: String,
    bytes: Option<Arc<Vec<u8>>>,
}

#[derive(Default)]
struct Inside {
    objects: BTreeMap<String, Kept>,
    uploads: BTreeMap<String, Upload>,
    versions: u64,
    counts: Counts,
}

struct Shared {
    setup: Setup,
    inside: Mutex<Inside>,
    requests: AtomicU64,
    /// Requests so far that [`Setup::holds`] is about.
    held: AtomicU64,
    up: Way,
    down: Way,
    began: Instant,
}

/// What came with a request: its length and MD5, and its bytes when they are few.
struct Body {
    len: u64,
    md5: Md5,
    bytes: Option<Vec<u8>>,
}

/// What goes back.
struct Reply {
    status: &'static str,
    headers: Vec<(&'static str, String)>,
    /// The object the bytes are of, from where on and how many.
    of: Option<Range>,
    body: Vec<u8>,
}

struct Range {
    /// None: those of every object.
    bytes: Option<Arc<Vec<u8>>>,
    start: u64,
    len: u64,
}

impl Reply {
    const fn new(status: &'static str) -> Self {
        Self { status, headers: Vec::new(), of: None, body: Vec::new() }
    }

    fn error(status: &'static str, code: &str) -> Self {
        Self::new(status).with(format!("<Error><Code>{code}</Code></Error>"))
    }

    fn with(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self
    }

    fn header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    fn of(self, own: &Kept) -> Self {
        self.header("etag", own.etag.clone()).header("x-amz-version-id", own.version.clone())
    }
}

/// Runs the store until this program's input ends; the one line of a test somebody else starts
/// ([`Apart::start`]). Nothing happens when nobody asked for it.
pub fn serves() {
    let Some(setup) = std::env::var(SETUP).ok().and_then(|own| Setup::read(&own)) else { return };
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect(OWN);
    let mut out = io::stdout().lock();
    writeln!(out, "{SAID}http://{}", listener.local_addr().expect(OWN)).expect(OWN);
    out.flush().expect(OWN);
    drop(out);
    #[expect(clippy::disallowed_methods, reason = "a measurement's store runs on real time")]
    let began = Instant::now();
    let shared = Arc::new(Shared {
        setup,
        inside: Mutex::default(),
        requests: AtomicU64::new(0),
        held: AtomicU64::new(0),
        up: Way::default(),
        down: Way::default(),
        began,
    });
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || {
                let number = {
                    let counts = &mut shared.inside().counts;
                    counts.connections += 1;
                    counts.connections
                };
                // A connection ends with its client.
                let _ended = shared.serve(stream, number);
            });
        }
    });
    let _ended = io::stdin().read_to_end(&mut Vec::new());
}

impl Shared {
    fn inside(&self) -> MutexGuard<'_, Inside> {
        self.inside.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn serve(&self, mut stream: TcpStream, number: u64) -> io::Result<()> {
        stream.set_nodelay(true)?;
        if let Some(line) = self.setup.line {
            // One round trip for TCP and one for TLS.
            waits(line.round_trip() * 2);
        }
        let (mut piece, mut rest) = (vec![0; PIECE], Vec::new());
        let (mut up, mut down) = (Flow::of(number), Flow::of(number));
        while let Some(asked) = read_head(&mut stream, &mut rest, &mut piece)? {
            let body = self.body(&mut stream, &asked, (&mut rest, &mut piece), &mut up)?;
            let number = self.requests.fetch_add(1, Ordering::Relaxed) + 1;
            let fails = self.setup.fails_every;
            let turn = number.checked_div(fails).filter(|_| number.is_multiple_of(fails.max(1)));
            let is_own = asked.object == COUNTS || asked.header(LENGTH).is_some();
            let reply = match turn.filter(|_| !is_own) {
                Some(turn) if turn.is_multiple_of(2) => {
                    self.does(&asked, body);
                    return Ok(());
                }
                Some(_) => Reply::error("503 Slow Down", "SlowDown"),
                None => match self.holds(&asked) {
                    Some(own) => {
                        if own.is_done {
                            self.does(&asked, body);
                        }
                        writeln!(io::stdout(), "{HELD}")?;
                        // Until its client hangs up.
                        stream.read_to_end(&mut Vec::new())?;
                        return Ok(());
                    }
                    None => self.does(&asked, body),
                },
            };
            if let Some(line) = self.setup.line.filter(|_| !is_own) {
                waits(line.answers());
            }
            self.say(&mut stream, &reply, asked.method == "HEAD", &mut down)?;
        }
        Ok(())
    }

    /// Whether `asked` is the request that gets no answer.
    fn holds(&self, asked: &Asked) -> Option<&Hold> {
        let own = self.setup.holds.as_ref()?;
        let is_it = own.kind == kind(asked) && asked.object.ends_with(&own.name);
        (is_it && self.held.fetch_add(1, Ordering::Relaxed) + 1 == own.at).then_some(own)
    }

    /// Counts `bytes` that crossed the line in this tenth of a second.
    fn crossed(&self, bytes: usize, is_up: bool) {
        let at = usize::try_from(self.began.elapsed().as_millis() / 100).unwrap_or(0);
        let mut inside = self.inside();
        let slots = if is_up { &mut inside.counts.came } else { &mut inside.counts.went };
        if slots.len() <= at {
            slots.resize(at + 1, 0);
        }
        if let Some(slot) = slots.get_mut(at) {
            *slot += u64::try_from(bytes).unwrap_or(0);
        }
    }

    fn body(
        &self,
        stream: &mut TcpStream,
        asked: &Asked,
        (rest, piece): (&mut Vec<u8>, &mut [u8]),
        flow: &mut Flow,
    ) -> io::Result<Body> {
        let length = asked.header("content-length").and_then(|own| own.parse().ok()).unwrap_or(0);
        let mut sum = PartHasher::new();
        let mut bytes = (length <= SMALL).then(|| Vec::with_capacity(length));
        let mut came = rest.len().min(length);
        let first: Vec<u8> = rest.drain(..came).collect();
        let mut takes = |own: &[u8]| {
            sum.update(own);
            if let Some(bytes) = &mut bytes {
                bytes.extend_from_slice(own);
            }
        };
        takes(&first);
        while came < length {
            let room = (length - came).min(piece.len());
            let read = stream.read(&mut piece[..room])?;
            if read == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            takes(&piece[..read]);
            came += read;
            if let Some(line) = self.setup.line {
                self.up.crosses(line, flow, read);
            }
            self.crossed(read, true);
        }
        Ok(Body { len: size(length), md5: sum.finish(), bytes })
    }

    fn say(
        &self,
        stream: &mut TcpStream,
        reply: &Reply,
        is_head: bool,
        flow: &mut Flow,
    ) -> io::Result<()> {
        let own = size(reply.body.len());
        let len = reply.of.as_ref().map_or(own, |of| of.len);
        let named = reply.headers.iter().map(|(name, value)| format!("{name}: {value}\r\n"));
        let head = format!("HTTP/1.1 {}\r\n{}", reply.status, named.collect::<String>());
        stream.write_all(format!("{head}content-length: {len}\r\n\r\n").as_bytes())?;
        if is_head {
            return Ok(());
        }
        stream.write_all(&reply.body)?;
        let Some(Range { bytes, start, len }) = &reply.of else { return Ok(()) };
        let (all, start) = (bytes.as_deref().unwrap_or(&BYTES), at_once(*start));
        let (mut at, end) = (start, start + at_once(*len));
        while at < end {
            let from = at % all.len();
            let count = (end - at).min(PIECE).min(all.len() - from);
            if let Some(line) = self.setup.line {
                self.down.crosses(line, flow, count);
            }
            stream.write_all(&all[from..from + count])?;
            self.crossed(count, false);
            at += count;
        }
        Ok(())
    }

    fn does(&self, asked: &Asked, body: Body) -> Reply {
        if asked.object == COUNTS {
            let mut inside = self.inside();
            inside.counts.unfinished = size(inside.uploads.len());
            return Reply::new("200 OK").with(serde_json::to_vec(&inside.counts).expect(OWN));
        }
        let what = kind(asked);
        *self.inside().counts.requests.entry(what.to_owned()).or_default() += 1;
        if asked.header("content-md5").is_some_and(|told| told != body.md5.to_base64()) {
            return Reply::error("400 Bad Request", "BadDigest");
        }
        let id = asked.query.get("uploadId").map(String::as_str);
        match what {
            "begin" => self.begin(asked),
            "part" => self.part(id.unwrap_or_default(), asked, &body),
            "finish" => self.finish(id.unwrap_or_default()),
            "held" => self.held(id.unwrap_or_default()),
            "abort" => {
                self.inside().uploads.remove(id.unwrap_or_default());
                Reply::new("204 No Content")
            }
            "put" => self.put(asked, body),
            "delete" => {
                let version = asked.query.get("versionId").cloned();
                self.inside().goes(&asked.object, version.as_ref());
                Reply::new("204 No Content")
            }
            "deletes" => self.delete_many(&body.bytes.unwrap_or_default()),
            "uploads" => Reply::new("200 OK").with(
                "<ListMultipartUploadsResult><IsTruncated>false</IsTruncated>\
                 </ListMultipartUploadsResult>",
            ),
            "list" => self.list(asked),
            _ => self.reads(asked),
        }
    }

    fn begin(&self, asked: &Asked) -> Reply {
        let mut inside = self.inside();
        inside.versions += 1;
        let id = format!("upload-{}", inside.versions);
        let upload = Upload { object: asked.object.clone(), parts: BTreeMap::new() };
        inside.uploads.insert(id.clone(), upload);
        Reply::new("200 OK").with(format!(
            "<InitiateMultipartUploadResult><UploadId>{id}</UploadId></InitiateMultipartUploadResult>"
        ))
    }

    fn part(&self, id: &str, asked: &Asked, body: &Body) -> Reply {
        let mut inside = self.inside();
        let Some(upload) = inside.uploads.get_mut(id) else {
            return Reply::error("404 Not Found", "NoSuchUpload");
        };
        upload.parts.insert(asked.part().expect(OWN), (body.md5, body.len));
        Reply::new("200 OK").header("etag", format!("\"{}\"", body.md5))
    }

    fn finish(&self, id: &str) -> Reply {
        let mut inside = self.inside();
        let Some(upload) = inside.uploads.remove(id) else {
            return Reply::error("404 Not Found", "NoSuchUpload");
        };
        let sums: Vec<Md5> = upload.parts.values().map(|(md5, _)| *md5).collect();
        let len = upload.parts.values().map(|(_, len)| len).sum();
        let etag = format!("\"{}\"", expected_etag(&sums, false));
        let version = inside.lay(&upload.object, len, etag.clone(), None);
        let etag = etag.replace('"', "&quot;");
        Reply::new("200 OK").header("x-amz-version-id", version).with(format!(
            "<CompleteMultipartUploadResult><ETag>{etag}</ETag></CompleteMultipartUploadResult>"
        ))
    }

    fn held(&self, id: &str) -> Reply {
        let inside = self.inside();
        let Some(upload) = inside.uploads.get(id) else {
            return Reply::error("404 Not Found", "NoSuchUpload");
        };
        let mut body = String::from("<ListPartsResult><IsTruncated>false</IsTruncated>");
        for (number, (md5, len)) in &upload.parts {
            write!(
                body,
                "<Part><PartNumber>{number}</PartNumber><ETag>&quot;{md5}&quot;</ETag>\
                 <Size>{len}</Size></Part>"
            )
            .expect(OWN);
        }
        Reply::new("200 OK").with(body + "</ListPartsResult>")
    }

    /// A `PutObject`, or an object by its length alone.
    fn put(&self, asked: &Asked, body: Body) -> Reply {
        let length = asked.header(LENGTH).and_then(|own| own.parse().ok());
        let (len, etag, bytes) = match length {
            Some(len) => {
                let part = asked.header(PART).and_then(|own| own.parse().ok());
                (len, etag_of(len, part.unwrap_or(PART_SIZE)), None)
            }
            None => (body.len, body.md5.to_string(), body.bytes.map(Arc::new)),
        };
        let etag = format!("\"{etag}\"");
        let version = self.inside().lay(&asked.object, len, etag.clone(), bytes);
        Reply::new("200 OK").header("etag", etag).header("x-amz-version-id", version)
    }

    fn delete_many(&self, body: &[u8]) -> Reply {
        let mut said = String::from("<DeleteResult>");
        for own in elements(&String::from_utf8_lossy(body), "Object") {
            let version = field(own, "VersionId");
            self.inside().goes(&field(own, "Key").expect(OWN), version.as_ref());
            write!(said, "<Deleted>{own}</Deleted>").expect(OWN);
        }
        Reply::new("200 OK").with(said + "</DeleteResult>")
    }

    fn list(&self, asked: &Asked) -> Reply {
        let prefix = asked.query.get("prefix").cloned().unwrap_or_default();
        let after = asked.query.get("continuation-token").cloned().unwrap_or_default();
        let inside = self.inside();
        let from = prefix.clone().max(after.clone());
        let own = inside.objects.range(from..).filter(|(name, _)| **name != after);
        let own = own.take_while(|(name, _)| name.starts_with(&prefix));
        let page: Vec<_> = own.take(PAGE + 1).collect();
        let is_cut = page.len() > PAGE;
        let mut body = format!("<ListBucketResult><IsTruncated>{is_cut}</IsTruncated>");
        for (name, own) in page.iter().take(PAGE) {
            let (len, etag) = (own.len, own.etag.replace('"', "&quot;"));
            write!(
                body,
                "<Contents><Key>{name}</Key><LastModified>2026-12-30T00:00:00.000Z</LastModified>\
                 <ETag>{etag}</ETag><Size>{len}</Size></Contents>"
            )
            .expect(OWN);
        }
        if let Some((name, _)) = page.get(PAGE - 1).filter(|_| is_cut) {
            write!(body, "<NextContinuationToken>{name}</NextContinuationToken>").expect(OWN);
        }
        Reply::new("200 OK").with(body + "</ListBucketResult>")
    }

    fn reads(&self, asked: &Asked) -> Reply {
        let inside = self.inside();
        let Some(own) = inside.objects.get(&asked.object) else {
            return Reply::error("404 Not Found", "NoSuchKey");
        };
        let bare = |etag: &str| etag.trim_matches('"').to_owned();
        if asked.header("if-match").is_some_and(|told| bare(told) != bare(&own.etag)) {
            return Reply::error("412 Precondition Failed", "PreconditionFailed");
        }
        let range = asked.header("range").and_then(|own| own.strip_prefix("bytes="));
        let Some((from, to)) = range.and_then(|own| own.split_once('-')) else {
            let mut reply = Reply::new("200 OK").of(own);
            reply.of = Some(Range { bytes: own.bytes.clone(), start: 0, len: own.len });
            return reply;
        };
        let (from, to): (u64, u64) = (from.parse().expect(OWN), to.parse().expect(OWN));
        if from >= own.len {
            return Reply::error("416 Range Not Satisfiable", "InvalidRange");
        }
        let to = to.min(own.len - 1);
        let range = format!("bytes {from}-{to}/{}", own.len);
        let mut reply = Reply::new("206 Partial Content").of(own).header("content-range", range);
        reply.of = Some(Range { bytes: own.bytes.clone(), start: from, len: to + 1 - from });
        reply
    }
}

impl Inside {
    /// Deletes what lies under `name`, if it is the `version`.
    fn goes(&mut self, name: &str, version: Option<&String>) {
        let is_meant = |own: &Kept| version.is_none_or(|version| *version == own.version);
        if self.objects.get(name).is_some_and(is_meant) {
            self.objects.remove(name);
        }
    }

    /// Puts an object under `name`; its version.
    fn lay(&mut self, name: &str, len: u64, etag: String, bytes: Option<Arc<Vec<u8>>>) -> String {
        self.versions += 1;
        let version = format!("v{}", self.versions);
        let own = Kept { len, etag, version: version.clone(), bytes };
        self.objects.insert(name.to_owned(), own);
        version
    }
}

fn size(len: usize) -> u64 {
    u64::try_from(len).expect(OWN)
}

fn at_once(len: u64) -> usize {
    usize::try_from(len).expect(OWN)
}

/// What a request is, in one word.
fn kind(asked: &Asked) -> &'static str {
    let has = |name: &str| asked.query.contains_key(name);
    match asked.method.as_str() {
        "POST" if has("uploadId") => "finish",
        "POST" if has("delete") => "deletes",
        "POST" => "begin",
        "PUT" if has("uploadId") => "part",
        "PUT" => "put",
        "DELETE" if has("uploadId") => "abort",
        "DELETE" => "delete",
        "HEAD" => "ask",
        _ if has("uploadId") => "held",
        _ if has("uploads") => "uploads",
        _ if has("list-type") => "list",
        _ => "read",
    }
}

/// The `ETag` of an object of `len` of the store's bytes, uploaded in parts of `part` bytes.
fn etag_of(len: u64, part: u64) -> String {
    static WHOLE: LazyLock<Md5> = LazyLock::new(|| Md5::of(&BYTES));
    let sum = |start: u64| {
        let own = part.min(len - start);
        if own == PART_SIZE {
            return *WHOLE;
        }
        let at = at_once(start % PART_SIZE);
        // The bytes begin again behind their end.
        Md5::of(&BYTES[at..].iter().chain(&*BYTES).take(at_once(own)).copied().collect::<Vec<_>>())
    };
    let sums: Vec<Md5> = (0..len.div_ceil(part).max(1)).map(|number| sum(number * part)).collect();
    expected_etag(&sums, len <= part)
}

fn read_head(
    stream: &mut impl Read,
    rest: &mut Vec<u8>,
    piece: &mut [u8],
) -> io::Result<Option<Asked>> {
    let end = loop {
        if let Some(at) = rest.windows(4).position(|own| own == b"\r\n\r\n") {
            break at + 4;
        }
        let read = stream.read(piece)?;
        if read == 0 {
            return Ok(None);
        }
        rest.extend_from_slice(&piece[..read]);
    };
    let head: Vec<u8> = rest.drain(..end).collect();
    Ok(Some(asked_in(&String::from_utf8_lossy(&head), 0)))
}

#[expect(clippy::disallowed_methods, reason = "the round trips of a measurement's line")]
fn waits(span: std::time::Duration) {
    if !span.is_zero() {
        std::thread::sleep(span);
    }
}

/// The store in a program of its own, so what it uses is not counted; it ends with this.
pub struct Apart {
    process: Child,
    endpoint: String,
    /// Hears when it holds an answer.
    held: Mutex<Receiver<()>>,
}

impl Apart {
    /// Starts it: this program again with its ignored test `serves` alone, which calls [`serves`].
    pub fn start(test: &str, setup: &Setup) -> Self {
        let own = std::env::current_exe().expect(OWN);
        let mut process = Command::new(own)
            .args(["--ignored", "--exact", "--nocapture", test])
            .env(SETUP, setup.written())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect(OWN);
        let mut said = BufReader::new(process.stdout.take().expect(OWN)).lines();
        let endpoint = said.find_map(|line| {
            let line = line.expect(OWN);
            line.split_once(SAID).map(|(_, own)| own.trim().to_owned())
        });
        let (holds, held) = channel();
        std::thread::spawn(move || {
            for _ in said.filter(|line| line.as_ref().is_ok_and(|line| line.contains(HELD))) {
                let _nobody_waits = holds.send(());
            }
        });
        Self { process, endpoint: endpoint.expect(OWN), held: Mutex::new(held) }
    }

    /// Blocks until it holds the answer of [`Setup::holds`].
    pub fn holds(&self) {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).recv().expect(OWN);
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Lays an object of `len` bytes under `name` in `bucket`, which was sent in parts of `part` bytes;
    /// its `ETag` and its version.
    pub fn lay(&self, bucket: &str, name: &str, (len, part): (u64, u64)) -> (String, String) {
        let name: String = name.replace(' ', "%20");
        let head = format!("PUT /{bucket}/{name} HTTP/1.1\r\n{LENGTH}: {len}\r\n");
        let head = format!("{head}{PART}: {part}\r\n\r\n");
        let (head, _) = self.call(&head);
        let told = |name: &str| {
            let own = head.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(": "));
            own.expect(OWN).to_owned()
        };
        (told("etag"), told("x-amz-version-id"))
    }

    pub fn counts(&self) -> Counts {
        let (_, body) = self.call(&format!("GET /own/{COUNTS} HTTP/1.1\r\n\r\n"));
        serde_json::from_slice(&body).expect(OWN)
    }

    fn call(&self, head: &str) -> (String, Vec<u8>) {
        let mut stream =
            TcpStream::connect(self.endpoint.trim_start_matches("http://")).expect(OWN);
        stream.write_all(head.as_bytes()).expect(OWN);
        stream.shutdown(std::net::Shutdown::Write).expect(OWN);
        let mut all = Vec::new();
        stream.read_to_end(&mut all).expect(OWN);
        let end = all.windows(4).position(|own| own == b"\r\n\r\n").expect(OWN) + 4;
        let body = all.split_off(end);
        (String::from_utf8_lossy(&all).into_owned(), body)
    }
}

impl Drop for Apart {
    fn drop(&mut self) {
        drop(self.process.stdin.take());
        let _ended = self.process.wait();
    }
}
