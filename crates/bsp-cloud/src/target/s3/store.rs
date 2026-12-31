//! A bucket on this PC's loopback for tests and measurements: the calls of S3 this crate makes, over
//! plain HTTP or TLS, with its objects in memory ([`Store`]).
//!
//! It answers as a target of its [`Ways`] does, and a test puts trouble in the way of single
//! requests ([`Store::meets`]). It counts what a client costs it: connections, the handshakes among
//! them that resumed an earlier session, and requests. It checks no signature: what is signed is
//! `wire_tests`' matter.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use rustls::{HandshakeKind, ServerConfig, ServerConnection, StreamOwned};

use super::answer::{elements, field};
use crate::verify::{Crc64Nvme, Md5, crc64_from_base64, crc64_to_base64, expected_etag};

const OWN: &str = "the test's own store is sound";
const CRC: &str = "x-amz-checksum-crc64nvme";
/// Bytes of a request or an answer at once.
const PIECE: usize = 256 << 10;

/// What kind of target the store is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ways {
    /// It keeps a CRC64NVME of every object, also of one whose parts came without (Amazon S3).
    Crc,
    /// It keeps one, but wants each part's with the part and in the list at the end (`MinIO`).
    CrcOfParts,
    /// It refuses the checksum headers, and a part's `ETag` is its MD5 (Backblaze B2).
    Md5,
    /// The same with an `ETag` that says nothing (keys of the user's own on the server).
    Opaque,
    /// It keeps the checksum too, and seals every object with a key of its own service: an `ETag` has the
    /// form of a sum and is none (Amazon S3 with KMS).
    Keys,
}

/// A request as the store got it.
#[derive(Clone, Debug, Default)]
pub struct Asked {
    pub method: String,
    /// The object's name.
    pub object: String,
    pub query: BTreeMap<String, String>,
    /// By their names in small letters.
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
    /// Which connection it came on, from 1.
    pub connection: usize,
}

impl Asked {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    /// The part it brings, from 1; none for another call.
    pub fn part(&self) -> Option<u32> {
        (self.method == "PUT").then(|| self.query.get("partNumber")?.parse().ok()).flatten()
    }

    pub fn finishes(&self) -> bool {
        self.method == "POST" && self.query.contains_key("uploadId")
    }
}

/// An answer: the status line's rest, more headers, the body.
#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub status: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn new(status: &str) -> Self {
        Self { status: status.to_owned(), ..Self::default() }
    }

    /// A failure as S3 words it.
    pub fn error(status: &str, code: &str) -> Self {
        Self::new(status).with(format!("<Error><Code>{code}</Code></Error>"))
    }

    #[must_use]
    pub fn with(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self
    }

    #[must_use]
    pub fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.to_owned(), value.into()));
        self
    }

    fn of_version(self, version: Option<String>) -> Self {
        match version {
            Some(version) => self.header("x-amz-version-id", version),
            None => self,
        }
    }
}

/// What the store does with a request.
pub enum Act {
    /// What it always does.
    Serve,
    /// Does it, and closes the connection without a word.
    ServeAndHangUp,
    /// Answers this and does nothing.
    Answer(Reply),
    /// Closes the connection.
    HangUp,
    /// Says nothing until the client hangs up.
    Hold,
}

type Meets = Box<dyn Fn(&mut Asked) -> Act + Send + Sync>;

/// Hears how the bytes move, to slow them down to a line's speed (`measure`).
pub trait Shape: Send + Sync {
    /// A connection was accepted.
    fn opens(&self);
    /// `bytes` came over `connection`.
    fn came(&self, connection: usize, bytes: usize);
    /// `bytes` are about to go.
    fn goes(&self, connection: usize, bytes: usize);
    /// Bytes of an answer that are on their way at once over `connection`: lost when it ends in the middle.
    fn at_once(&self, _connection: usize) -> usize {
        PIECE
    }
    /// A request was read, and its answer is about to go.
    fn answers(&self, connection: usize);
}

#[derive(Default)]
struct Upload {
    object: String,
    /// Each with the MD5 of its bytes.
    parts: BTreeMap<u32, (Md5, Vec<u8>)>,
    asks_for_crc: bool,
}

struct Object {
    /// None for a delete marker.
    bytes: Option<Arc<Vec<u8>>>,
    etag: String,
    crc: Option<u64>,
    version: Option<String>,
}

#[derive(Default)]
struct Inside {
    /// The objects under each name, the newest last; more than one where versions are kept.
    objects: BTreeMap<String, Vec<Object>>,
    /// The versions so far, where they are kept.
    versions: Option<usize>,
    uploads: BTreeMap<String, Upload>,
    begun: usize,
    asked: Vec<Asked>,
    /// Connections whose request is held.
    held: usize,
    meets: Option<Arc<Meets>>,
}

impl Inside {
    /// Puts `object` under `name`; the version it became.
    fn store(&mut self, name: &str, mut object: Object) -> Option<String> {
        object.version = self.versions.as_mut().map(|versions| {
            *versions += 1;
            format!("v{versions}")
        });
        let version = object.version.clone();
        let under = self.objects.entry(name.to_owned()).or_default();
        if version.is_none() {
            under.clear();
        }
        under.push(object);
        version
    }

    /// The object `asked` is about: the version it names, or what has the name now.
    fn meant(&self, asked: &Asked) -> Option<(usize, &Object)> {
        let under = self.objects.get(&asked.object)?;
        let at = match asked.query.get("versionId") {
            Some(id) => under.iter().position(|own| own.version.as_ref() == Some(id))?,
            None => under.len().checked_sub(1)?,
        };
        let object = under.get(at)?;
        (object.bytes.is_some() || asked.query.contains_key("versionId")).then_some((at, object))
    }
}

/// The store (module doc); cheap to clone.
#[derive(Clone)]
pub struct Store(Arc<Shared>);

struct Shared {
    inside: Mutex<Inside>,
    /// Notified after every request that was done or held.
    changed: Condvar,
    ways: Ways,
    tls: Option<Arc<ServerConfig>>,
    shape: Option<Box<dyn Shape>>,
    accepted: AtomicUsize,
    resumed: AtomicUsize,
    port: u16,
}

impl Store {
    pub fn start(ways: Ways) -> Self {
        Self::over(ways, None, None)
    }

    /// The same over TLS, its bytes slowed down by `shape`.
    pub fn over(ways: Ways, tls: Option<Arc<ServerConfig>>, shape: Option<Box<dyn Shape>>) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect(OWN);
        let own = Self(Arc::new(Shared {
            inside: Mutex::default(),
            changed: Condvar::new(),
            ways,
            tls,
            shape,
            accepted: AtomicUsize::new(0),
            resumed: AtomicUsize::new(0),
            port: listener.local_addr().expect(OWN).port(),
        }));
        let store = own.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let store = store.clone();
                let connection = store.0.accepted.fetch_add(1, Ordering::SeqCst) + 1;
                std::thread::spawn(move || store.take(stream, connection));
            }
        });
        own
    }

    /// Where it is.
    pub fn endpoint(&self) -> String {
        let scheme = if self.0.tls.is_some() { "https" } else { "http" };
        format!("{scheme}://127.0.0.1:{}", self.0.port)
    }

    /// What happens to each request from now on; it may change what the store gets to see.
    pub fn meets(&self, act: impl Fn(&mut Asked) -> Act + Send + Sync + 'static) {
        self.inside().meets = Some(Arc::new(Box::new(act)));
    }

    /// Has `does` done once, when it is asked for the first time what `is_meant` means. The store stays until
    /// the program ends, and what `does` has goes with it once it is done.
    pub fn at_first(
        &self,
        is_meant: impl Fn(&Asked) -> bool + Send + Sync + 'static,
        does: impl FnOnce() + Send + 'static,
    ) {
        let does = Mutex::new(Some(does));
        self.meets(move |asked| {
            let first = if is_meant(asked) { does.lock().expect(OWN).take() } else { None };
            if let Some(does) = first {
                does();
            }
            Act::Serve
        });
    }

    /// The connections it accepted, and how many of them resumed a session.
    pub fn connections(&self) -> (usize, usize) {
        (self.0.accepted.load(Ordering::SeqCst), self.0.resumed.load(Ordering::SeqCst))
    }

    /// Every request so far, without the bytes of the parts.
    pub fn asked(&self) -> Vec<Asked> {
        self.inside().asked.clone()
    }

    pub fn object(&self, name: &str) -> Option<Arc<Vec<u8>>> {
        self.inside().objects.get(name)?.last()?.bytes.clone()
    }

    /// It keeps every version of an object from now on.
    pub fn keep_versions(&self) {
        self.inside().versions.get_or_insert(0);
    }

    /// The versions under `name`, the oldest first; a delete marker is one.
    pub fn versions(&self, name: &str) -> Vec<String> {
        let inside = self.inside();
        let under = inside.objects.get(name).map(Vec::as_slice).unwrap_or_default();
        under.iter().filter_map(|own| own.version.clone()).collect()
    }

    /// Lays an object there, as if it came in one piece.
    pub fn put(&self, name: &str, bytes: Vec<u8>) -> String {
        self.lay(name, bytes).0
    }

    /// Takes every version of an object away, as another PC does.
    pub fn remove(&self, name: &str) {
        self.inside().objects.remove(name);
    }

    /// Its `ETag` and its version.
    fn lay(&self, name: &str, bytes: Vec<u8>) -> (String, Option<String>) {
        let object = self.whole(bytes);
        let etag = object.etag.clone();
        (etag, self.inside().store(name, object))
    }

    /// Puts a delete marker in front of the versions of `name`.
    fn hide(&self, name: &str) {
        let marker = Object { bytes: None, etag: String::new(), crc: None, version: None };
        self.inside().store(name, marker);
    }

    /// Deletes what `asked` means: the version it names, else what has the name, in front of which a
    /// store that keeps versions puts a marker.
    fn delete(&self, asked: &Asked) -> Reply {
        let mut inside = self.inside();
        let meant = inside.meant(asked).map(|(at, own)| (at, own.etag.clone()));
        let bare = |etag: &str| etag.trim_matches('"').to_owned();
        if let (Some(wanted), Some((_, etag))) = (asked.header("if-match"), &meant)
            && bare(wanted) != bare(etag)
        {
            return Reply::error("412 Precondition Failed", "PreconditionFailed");
        }
        if inside.versions.is_some() && !asked.query.contains_key("versionId") {
            drop(inside);
            self.hide(&asked.object);
        } else if let Some((at, _)) = meant
            && let Some(under) = inside.objects.get_mut(&asked.object)
        {
            under.remove(at);
        }
        Reply::new("204 No Content")
    }

    /// [`Self::delete`] of each object the body names.
    fn delete_many(&self, asked: &Asked) -> Reply {
        if asked.header("content-md5").is_none() {
            return Reply::error("400 Bad Request", "InvalidRequest");
        }
        let body = String::from_utf8_lossy(&asked.body);
        let mut said = String::from("<DeleteResult>");
        for own in elements(&body, "Object") {
            let version = field(own, "VersionId").map(|id| ("versionId".to_owned(), id));
            let one = Asked {
                object: field(own, "Key").expect(OWN),
                query: version.into_iter().collect(),
                headers: BTreeMap::new(),
                body: Vec::new(),
                ..asked.clone()
            };
            self.delete(&one);
            write!(said, "<Deleted>{own}</Deleted>").expect(OWN);
        }
        Reply::new("200 OK").with(said + "</DeleteResult>")
    }

    /// The uploads that neither ended nor were given up.
    pub fn unfinished(&self) -> usize {
        self.inside().uploads.len()
    }

    /// Waits until `count` requests are held ([`Act::Hold`]).
    pub fn until_held(&self, count: usize) {
        let held = self.0.changed.wait_while(self.inside(), |inside| inside.held < count);
        drop(held.expect(OWN));
    }

    fn inside(&self) -> MutexGuard<'_, Inside> {
        self.0.inside.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn whole(&self, bytes: Vec<u8>) -> Object {
        let etag = match self.0.ways {
            Ways::Opaque => format!("\"opaque-{}\"", bytes.len()),
            _ => format!("\"{}\"", self.sealed(Md5::of(&bytes).to_string())),
        };
        let crc = matches!(self.0.ways, Ways::Crc | Ways::CrcOfParts | Ways::Keys);
        let crc = crc.then(|| Crc64Nvme::of(&bytes));
        Object { bytes: Some(Arc::new(bytes)), etag, crc, version: None }
    }

    /// What it says for the sum `bare`.
    fn sealed(&self, bare: String) -> String {
        if self.0.ways != Ways::Keys {
            return bare;
        }
        let count = bare.split_once('-').map_or_else(String::new, |(_, count)| format!("-{count}"));
        format!("{}{count}", Md5::of(bare.as_bytes()))
    }

    fn take(&self, stream: TcpStream, connection: usize) {
        let _no_delay = stream.set_nodelay(true);
        if let Some(shape) = &self.0.shape {
            shape.opens();
        }
        // A connection ends with its client; how is the client's to say.
        let _ended = match &self.0.tls {
            None => self.serve(stream, connection),
            Some(config) => {
                let mut tls = ServerConnection::new(Arc::clone(config)).expect(OWN);
                tls.set_buffer_limit(Some(PIECE));
                let mut stream = StreamOwned::new(tls, stream);
                while stream.conn.is_handshaking() {
                    if stream.conn.complete_io(&mut stream.sock).is_err() {
                        return;
                    }
                }
                if stream.conn.handshake_kind() == Some(HandshakeKind::Resumed) {
                    self.0.resumed.fetch_add(1, Ordering::SeqCst);
                }
                self.serve(stream, connection)
            }
        };
    }

    /// Answers one connection until its other end is done.
    fn serve(&self, mut stream: impl Read + Write, connection: usize) -> io::Result<()> {
        let mut piece = vec![0; PIECE];
        let mut rest = Vec::new();
        loop {
            let Some(mut asked) = self.read(&mut stream, (&mut rest, &mut piece), connection)?
            else {
                return Ok(());
            };
            let meets = self.inside().meets.clone();
            let act = meets.map_or(Act::Serve, |meets| meets(&mut asked));
            let noted = Asked { body: Vec::new(), ..asked.clone() };
            let is_head = asked.method == "HEAD";
            let (reply, is_last) = match act {
                Act::Serve => (Some(self.does(asked)), false),
                Act::ServeAndHangUp => {
                    self.does(asked);
                    (None, true)
                }
                Act::Answer(reply) => (Some(reply), false),
                Act::HangUp => (None, true),
                Act::Hold => {
                    self.note(noted, 1);
                    let _hung_up = stream.read(&mut piece);
                    return Ok(());
                }
            };
            self.note(noted, 0);
            if let Some(reply) = reply {
                self.say(&mut stream, &reply, is_head, connection)?;
            }
            if is_last {
                return Ok(());
            }
        }
    }

    fn note(&self, asked: Asked, held: usize) {
        let mut inside = self.inside();
        inside.asked.push(asked);
        inside.held += held;
        self.0.changed.notify_all();
    }

    fn read(
        &self,
        stream: &mut impl Read,
        (rest, piece): (&mut Vec<u8>, &mut [u8]),
        connection: usize,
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
        let head = String::from_utf8_lossy(&rest[..end]).into_owned();
        let mut asked = asked_in(&head, connection);
        let length = asked.header("content-length").map_or(0, |own| own.parse().expect(OWN));
        let mut body = Vec::with_capacity(length);
        let first = length.min(rest.len() - end);
        body.extend_from_slice(&rest[end..end + first]);
        rest.drain(..end + first);
        while body.len() < length {
            let room = (length - body.len()).min(piece.len());
            let read = stream.read(&mut piece[..room])?;
            if read == 0 {
                return Ok(None);
            }
            body.extend_from_slice(&piece[..read]);
            if let Some(shape) = &self.0.shape {
                shape.came(connection, read);
            }
        }
        asked.body = body;
        Ok(Some(asked))
    }

    fn say(
        &self,
        stream: &mut impl Write,
        reply: &Reply,
        is_head: bool,
        connection: usize,
    ) -> io::Result<()> {
        if let Some(shape) = &self.0.shape {
            shape.answers(connection);
        }
        let mut head = format!("HTTP/1.1 {}\r\n", reply.status).into_bytes();
        for (name, value) in &reply.headers {
            write!(head, "{name}: {value}\r\n")?;
        }
        let says_its_length = |(name, _): &(String, _)| {
            matches!(name.as_str(), "content-length" | "transfer-encoding")
        };
        if !reply.headers.iter().any(says_its_length) {
            write!(head, "content-length: {}\r\n", reply.body.len())?;
        }
        head.extend_from_slice(b"\r\n");
        stream.write_all(&head)?;
        let mut rest = if is_head { &[][..] } else { &reply.body[..] };
        while !rest.is_empty() {
            let shape = self.0.shape.as_ref();
            let at_once = shape.map_or(PIECE, |shape| shape.at_once(connection)).max(1);
            let (piece, more) = rest.split_at(at_once.min(rest.len()));
            if let Some(shape) = shape {
                shape.goes(connection, piece.len());
            }
            stream.write_all(piece)?;
            rest = more;
        }
        stream.flush()
    }

    fn does(&self, asked: Asked) -> Reply {
        let refuses_sums = matches!(self.0.ways, Ways::Md5 | Ways::Opaque);
        if refuses_sums && asked.headers.keys().any(|name| name.starts_with("x-amz-checksum")) {
            return Reply::error("400 Bad Request", "InvalidArgument");
        }
        let is_damaged = asked
            .header("content-md5")
            .is_some_and(|told| told != Md5::of(&asked.body).to_base64())
            || asked.header(CRC).is_some_and(|told| {
                asked.method == "PUT" && crc64_from_base64(told) != Some(Crc64Nvme::of(&asked.body))
            });
        if is_damaged {
            return Reply::error("400 Bad Request", "BadDigest");
        }
        let id = asked.query.get("uploadId").cloned();
        match (asked.method.as_str(), id) {
            ("POST", None) if asked.query.contains_key("delete") => self.delete_many(&asked),
            ("POST", None) => self.begin(&asked),
            ("PUT", Some(id)) => self.part(&id, asked),
            ("POST", Some(id)) => self.finish(&id, &asked),
            ("GET", Some(id)) => self.parts(&id),
            ("DELETE", Some(id)) => match self.inside().uploads.remove(&id) {
                Some(_) => Reply::new("204 No Content"),
                None => Reply::error("404 Not Found", "NoSuchUpload"),
            },
            ("PUT", None) => {
                if let Some(refused) = self.refuses(&asked) {
                    return refused;
                }
                let (etag, version) = self.lay(&asked.object, asked.body);
                Reply::new("200 OK").header("etag", etag).of_version(version)
            }
            ("DELETE", None) => self.delete(&asked),
            _ if asked.query.contains_key("uploads") => self.uploads(&asked),
            _ if asked.query.contains_key("list-type") => self.list(&asked),
            _ => self.reads(&asked),
        }
    }

    /// The answer to a write whose condition does not hold.
    fn refuses(&self, asked: &Asked) -> Option<Reply> {
        let bare = |etag: &str| etag.trim_matches('"').to_owned();
        let inside = self.inside();
        let now = inside.meant(asked).map(|(_, own)| bare(&own.etag));
        let is_refused = match (asked.header("if-match"), &now) {
            (Some(_), None) => return Some(Reply::error("404 Not Found", "NoSuchKey")),
            (Some(wanted), Some(now)) => bare(wanted) != *now,
            (None, now) => asked.header("if-none-match").is_some() && now.is_some(),
        };
        is_refused.then(|| Reply::error("412 Precondition Failed", "PreconditionFailed"))
    }

    fn begin(&self, asked: &Asked) -> Reply {
        let mut inside = self.inside();
        inside.begun += 1;
        let id = format!("upload-{}", inside.begun);
        let asks_for_crc = asked.header("x-amz-checksum-algorithm") == Some("CRC64NVME");
        let upload = Upload { object: asked.object.clone(), parts: BTreeMap::new(), asks_for_crc };
        inside.uploads.insert(id.clone(), upload);
        let body = format!(
            "<InitiateMultipartUploadResult><UploadId>{id}</UploadId></InitiateMultipartUploadResult>"
        );
        Reply::new("200 OK").with(body)
    }

    fn part(&self, id: &str, asked: Asked) -> Reply {
        let number = asked.part().expect(OWN);
        let md5 = Md5::of(&asked.body);
        let etag = match self.0.ways {
            Ways::Opaque => format!("\"part-{number}\""),
            _ => format!("\"{}\"", self.sealed(md5.to_string())),
        };
        let mut inside = self.inside();
        let Some(upload) = inside.uploads.get_mut(id) else {
            return Reply::error("404 Not Found", "NoSuchUpload");
        };
        let lacks = self.0.ways == Ways::CrcOfParts && upload.asks_for_crc;
        if lacks && asked.header(CRC).is_none() {
            return Reply::error("400 Bad Request", "InvalidRequest");
        }
        upload.parts.insert(number, (md5, asked.body));
        Reply::new("200 OK").header("etag", etag)
    }

    fn finish(&self, id: &str, asked: &Asked) -> Reply {
        if let Some(refused) = self.refuses(asked) {
            return refused;
        }
        let mut inside = self.inside();
        let Some(upload) = inside.uploads.remove(id) else {
            return Reply::error("404 Not Found", "NoSuchUpload");
        };
        let named = String::from_utf8_lossy(&asked.body).into_owned();
        let named: Vec<u32> = elements(&named, "Part")
            .map(|part| field(part, "PartNumber").expect(OWN).parse().expect(OWN))
            .collect();
        if !named.iter().eq(upload.parts.keys()) {
            inside.uploads.insert(id.to_owned(), upload);
            return Reply::error("400 Bad Request", "InvalidPart");
        }
        let sums: Vec<Md5> = upload.parts.values().map(|(md5, _)| *md5).collect();
        let bytes: Vec<&[u8]> = upload.parts.values().map(|(_, own)| own.as_slice()).collect();
        let bytes = bytes.concat();
        let etag = match self.0.ways {
            Ways::Opaque => format!("\"opaque-{}\"", bytes.len()),
            _ => format!("\"{}\"", self.sealed(expected_etag(&sums, false))),
        };
        let has_crc = match self.0.ways {
            Ways::Crc | Ways::Keys => true,
            Ways::CrcOfParts => upload.asks_for_crc,
            Ways::Md5 | Ways::Opaque => false,
        };
        let crc = has_crc.then(|| Crc64Nvme::of(&bytes));
        let object = Object { bytes: Some(Arc::new(bytes)), etag, crc, version: None };
        if let (Some(told), Some(own)) = (asked.header(CRC).and_then(crc64_from_base64), object.crc)
            && told != own
        {
            return Reply::error("400 Bad Request", "BadDigest");
        }
        let body = format!(
            "<CompleteMultipartUploadResult><ETag>{}</ETag></CompleteMultipartUploadResult>",
            object.etag.replace('"', "&quot;")
        );
        let version = inside.store(&upload.object, object);
        Reply::new("200 OK").with(body).of_version(version)
    }

    fn parts(&self, id: &str) -> Reply {
        let inside = self.inside();
        let Some(upload) = inside.uploads.get(id) else {
            return Reply::error("404 Not Found", "NoSuchUpload");
        };
        let mut body = String::from("<ListPartsResult><IsTruncated>false</IsTruncated>");
        for (number, (md5, part)) in &upload.parts {
            let etag = match self.0.ways {
                Ways::Opaque => format!("part-{number}"),
                _ => self.sealed(md5.to_string()),
            };
            write!(
                body,
                "<Part><PartNumber>{number}</PartNumber><ETag>&quot;{etag}&quot;</ETag>\
                 <Size>{}</Size></Part>",
                part.len()
            )
            .expect(OWN);
        }
        Reply::new("200 OK").with(body + "</ListPartsResult>")
    }

    fn uploads(&self, asked: &Asked) -> Reply {
        let prefix = asked.query.get("prefix").cloned().unwrap_or_default();
        let mut body = String::from("<ListMultipartUploadsResult><IsTruncated>false</IsTruncated>");
        let inside = self.inside();
        for (id, upload) in inside.uploads.iter().filter(|(_, own)| own.object.starts_with(&prefix))
        {
            let object = &upload.object;
            write!(
                body,
                "<Upload><Key>{object}</Key><UploadId>{id}</UploadId>\
                 <Initiated>2026-11-12T00:00:00.000Z</Initiated></Upload>"
            )
            .expect(OWN);
        }
        Reply::new("200 OK").with(body + "</ListMultipartUploadsResult>")
    }

    fn list(&self, asked: &Asked) -> Reply {
        let prefix = asked.query.get("prefix").cloned().unwrap_or_default();
        let mut body = String::from("<ListBucketResult><IsTruncated>false</IsTruncated>");
        for (name, under) in
            self.inside().objects.iter().filter(|(own, _)| own.starts_with(&prefix))
        {
            let Some(own) = under.last() else { continue };
            let Some(bytes) = &own.bytes else { continue };
            write!(
                body,
                "<Contents><Key>{name}</Key><LastModified>2026-11-01T00:00:00.000Z</LastModified>\
                 <ETag>{}</ETag><Size>{}</Size></Contents>",
                own.etag.replace('"', "&quot;"),
                bytes.len()
            )
            .expect(OWN);
        }
        Reply::new("200 OK").with(body + "</ListBucketResult>")
    }

    fn reads(&self, asked: &Asked) -> Reply {
        let inside = self.inside();
        let meant = inside.meant(asked).and_then(|(_, own)| Some((own, own.bytes.clone()?)));
        let Some((object, bytes)) = meant else {
            return Reply::error("404 Not Found", "NoSuchKey");
        };
        let bare = |etag: &str| etag.trim_matches('"').to_owned();
        if asked.header("if-match").is_some_and(|own| bare(own) != bare(&object.etag)) {
            return Reply::error("412 Precondition Failed", "PreconditionFailed");
        }
        let (etag, crc, version) = (object.etag.clone(), object.crc, object.version.clone());
        drop(inside);
        let mut reply = Reply::new("200 OK").header("etag", etag).of_version(version);
        if let Some(crc) = crc.filter(|_| asked.header("x-amz-checksum-mode").is_some()) {
            reply = reply.header(CRC, crc64_to_base64(crc));
        }
        if self.0.ways == Ways::Keys {
            reply = reply.header("x-amz-server-side-encryption", "aws:kms");
        }
        if asked.method == "HEAD" {
            return reply.header("content-length", bytes.len().to_string());
        }
        let range = asked.header("range").and_then(|own| own.strip_prefix("bytes="));
        let Some((from, to)) = range.and_then(|own| own.split_once('-')) else {
            return reply.with(bytes.to_vec());
        };
        let (from, to): (usize, usize) = (from.parse().expect(OWN), to.parse().expect(OWN));
        if from >= bytes.len() {
            return Reply::error("416 Range Not Satisfiable", "InvalidRange");
        }
        let to = to.min(bytes.len() - 1);
        "206 Partial Content".clone_into(&mut reply.status);
        let range = format!("bytes {from}-{to}/{}", bytes.len());
        reply.header("content-range", range).with(bytes[from..=to].to_vec())
    }
}

/// What the head of a request says; its first folder is the bucket.
pub(super) fn asked_in(head: &str, connection: usize) -> Asked {
    let mut lines = head.lines();
    let mut first = lines.next().unwrap_or_default().split(' ');
    let method = first.next().unwrap_or_default().to_owned();
    let address = first.next().unwrap_or_default();
    let (path, query) = address.split_once('?').unwrap_or((address, ""));
    let object = path.trim_start_matches('/').split_once('/').map_or("", |(_, own)| own);
    let query = query.split('&').filter(|own| !own.is_empty()).map(|own| {
        let (name, value) = own.split_once('=').unwrap_or((own, ""));
        (plain(name), plain(value))
    });
    let headers = lines.filter_map(|line| line.split_once(':'));
    let headers = headers.map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()));
    Asked {
        method,
        object: plain(object),
        query: query.collect(),
        headers: headers.collect(),
        body: Vec::new(),
        connection,
    }
}

/// `text` without its percent signs.
fn plain(text: &str) -> String {
    let mut out = Vec::new();
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        let hex = |own: Option<u8>| char::from(own.unwrap_or(b'0')).to_digit(16).unwrap_or(0);
        if byte == b'%' {
            let (high, low) = (hex(bytes.next()), hex(bytes.next()));
            out.push(u8::try_from(high * 16 + low).unwrap_or(b'?'));
        } else {
            out.push(byte);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
