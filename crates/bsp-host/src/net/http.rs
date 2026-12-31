//! Requests of add-ons. The host sends them, so an add-on has no socket, never sees a secret and
//! never holds a clip's video in its memory.
//!
//! # What goes where
//! - **A secret** (`{name}` in the address or a header) is put in at the moment of sending. Then
//!   the address is whole, and where it leads is checked against the package's permissions and what
//!   the user entered ([`Hosts::check`]); so is each one a server sends the request on to. On the way to another place the headers that held a
//!   secret stay behind.
//! - **A sign-in** (`sign_in`) is such a secret, whose value is the token of the hour. One the
//!   server refuses with 401 is renewed and the request sent once more.
//! - **`https` only**, but for this PC itself (`127.0.0.1`, `localhost`) and for an address at home
//!   the user entered (`Permission::Entered`): that its name leads home is checked when it is dialled
//!   (`bsp_cloud::http`), and no server there sends the request on to another. A program on this PC that
//!   signs its own certificate is reached through the root the add-on names, for that alone.
//! - **Where clips go.** A clip leaves this PC only for a place the user said yes to, once per
//!   add-on and place ([`Places`]). A place is the origin with a fingerprint of the path and of the
//!   secrets that were really put into the request: the webhook of another channel is another
//!   place, and the user is asked again; after a no only when they click. A sign-in counts as its
//!   service. A copy an add-on had made is the clip it was made of.
//! - **An add-on that knows something of the user** (`Keep::knows_user`) asks for every request the
//!   same way, since nobody can say what is in it; and so it does for an address it opens in the
//!   browser and for a sign-in, whose addresses can hold it as well ([`Own::may_tell`]).
//!
//! # What an add-on hears
//! - Every status is an answer. A fault is a request without one, in words without the address,
//!   which may hold a secret.
//! - **Nothing is sent twice.** A request that changes something and broke off after it was on its
//!   way may have arrived: that fault is [`FaultKind::Lost`], and whether to try again is the
//!   user's to say.
//! - **A request has a time of its own** (`HttpRequest::timeout`): so long the server may take to
//!   begin its answer once it has everything. The request ends with its add-on before that.
//! - A body tells how far it is, from 0 to 1.
//!
//! The rules of the connection (timeouts, certificates, no proxy, IPv4 first) are
//! `bsp_cloud::http`'s. A cancelled request is hung up alone; at most [`KEPT_LINES`] connections stay
//! open for the next requests, those that change something included: whether the server closed one
//! is looked at right before it is used, and a request that broke off is never sent again by itself.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Cursor, ErrorKind, Read};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use backspin_contract::clip::ClipId;
use backspin_contract::op::{Body, Fault, FaultKind, FormFile, HttpReply, HttpRequest, Media};
use backspin_contract::package::is_this_pc;
use backspin_contract::{Blob, answer};
use bsp_cloud::http::{self, PER_IO, Shut};
use bsp_cloud::secret::Secret;
use bsp_events::poll::GetError;
use bsp_i18n::t;
use ring::digest;
use ureq::http::{Request, Uri};
use ureq::{SendBody, Timeout};

use crate::core::Event;
use crate::keep::Keep;
use crate::library::fault;
use crate::net::places::Places;
use crate::permission::Hosts;
use crate::runner::code::hex;
use crate::seams::MediaWork;
use crate::work::Work;
use crate::world::World;

const MOST_REDIRECTS: usize = 5;
/// Who asks, unless the add-on names itself.
const USER_AGENT: &str = concat!("Backspin/", env!("CARGO_PKG_VERSION"));
/// The largest answer: it goes into the add-on's memory as a whole.
const MOST_BYTES: u64 = 32 << 20;
/// Our own: pictures of a page come from one server, a few at a time.
const KEPT_LINES: usize = 4;

/// What a request needs of the add-on that asks.
pub(crate) struct Own {
    pub(crate) keep: Arc<Keep>,
    pub(crate) hosts: Hosts,
    /// Where it may send clips (module doc).
    pub(crate) places: Arc<Places>,
    /// Whether a click is behind it, which may bring up a question after a no.
    pub(crate) is_waited_for: bool,
}

impl Own {
    pub(crate) fn check(&self, address: &Address) -> Result<(), Fault> {
        self.hosts.check(&self.keep.entered(), &address.uri.to_string())
    }

    /// Has the user say yes before an add-on that knows something of them says something to
    /// `address`, which is no request of its own (module doc). One yes holds for all of `what`.
    pub(crate) fn may_tell(&self, address: &str, what: &str, work: &Work) -> Result<(), Fault> {
        if !self.keep.knows_user() {
            return Ok(());
        }
        self.ask_once(&Address::read(address)?, &print_of([what].into_iter()), (&[], 0), work)
    }

    /// Asks the user about the place `print` at `address`, unless they said yes to it before.
    fn ask_once(
        &self,
        address: &Address,
        print: &str,
        (clips, bytes): (&[ClipId], u64),
        work: &Work,
    ) -> Result<(), Fault> {
        let place = format!("{}#{print}", address.origin());
        self.places.may_go(&place, (work, self.is_waited_for), || {
            work.ask_to_send(clips.to_vec(), bytes, address.host.clone())?;
            work.send(Event::Destination { addon: work.addon().to_owned(), place: place.clone() });
            Ok(())
        })
    }

    pub(crate) fn may_dial(&self, url: &str) -> Result<(), Fault> {
        self.check(&Address::read(url)?)
    }

    /// Whether the server at `from` may send a request on to `to`, another origin.
    fn goes_on(&self, from: &Address, to: &Address) -> Result<(), Fault> {
        if !from.is_plain() && self.check(to).is_ok() {
            return Ok(());
        }
        let text = t!("net.sent_on", host = &from.host, to = &to.host);
        Err(fault(FaultKind::NotAllowed, text))
    }
}

/// The connections of all add-ons (module doc).
pub(crate) struct Lines {
    kept: http::Lines,
    world: World,
}

impl Lines {
    pub(crate) fn new(world: World) -> Self {
        Self { kept: http::Lines::new(false, KEPT_LINES, &world.limits), world }
    }
}

/// A request with its secrets in it.
struct Filled {
    method: String,
    url: String,
    /// Name, value, and whether it holds a secret.
    headers: Vec<(String, String, bool)>,
    /// The fingerprint of the secrets that are in it.
    print: String,
}

/// The fingerprint of secrets, for a place that is known by them.
pub(crate) fn print_of<'a>(secrets: impl Iterator<Item = &'a str>) -> String {
    let mut sum = digest::Context::new(&digest::SHA256);
    for value in secrets {
        sum.update(value.trim().as_bytes());
        sum.update(&[0]);
    }
    hex(sum.finish().as_ref().get(..16).unwrap_or_default())
}

fn filled(request: &HttpRequest, own: &Own, work: &Work) -> Result<Filled, Fault> {
    let keep = &own.keep;
    let mut url = request.url.clone();
    let headers = request.headers.iter();
    let headers = headers.map(|(name, value)| (name.clone(), value.clone(), false));
    let mut headers: Vec<_> = headers.collect();
    let mut put_in = Vec::new();
    for name in &request.secrets {
        let ended = || work.send(Event::SecretChanged(work.addon().to_owned()));
        let secret = keep.for_request(name, &|url| own.may_dial(url), ended)?;
        let secret =
            secret.ok_or_else(|| fault(FaultKind::NotSetUp, format!("`{name}` is not set yet")))?;
        let (hole, value) = (format!("{{{name}}}"), secret.expose().trim());
        let is_in = url.contains(&hole) || headers.iter().any(|(_, own, _)| own.contains(&hole));
        url = url.replace(&hole, value);
        for (_, own, is_secret) in headers.iter_mut().filter(|(_, own, _)| own.contains(&hole)) {
            *own = own.replace(&hole, value);
            *is_secret = true;
        }
        if is_in {
            // The token of a sign-in is another one every hour: it is known by its service.
            let service =
                keep.sign_ins().service(name).map(|own| Secret::new(format!("{name} {own}")));
            put_in.push(service.unwrap_or(secret));
        }
    }
    let print = print_of(put_in.iter().map(Secret::expose));
    Ok(Filled { method: request.method.to_ascii_uppercase(), url, headers, print })
}

/// A whole address. Whether the add-on may go there says [`Own::check`].
pub(crate) struct Address {
    uri: Uri,
    pub(crate) host: String,
    is_here: bool,
}

impl Address {
    /// The text of an address may hold a secret, so no fault repeats it.
    pub(crate) fn read(url: &str) -> Result<Self, Fault> {
        let refused = |why: &str| fault(FaultKind::NotAllowed, why.to_owned());
        let uri: Uri = url.parse().map_err(|_| refused("The address is none"))?;
        let host = uri.host().filter(|host| !host.is_empty());
        let host = host.ok_or_else(|| refused("The address has no host"))?.to_ascii_lowercase();
        if uri.authority().is_some_and(|own| own.as_str().contains('@')) {
            return Err(refused("An address with a name before an @ is not dialled"));
        }
        if !matches!(uri.scheme_str(), Some("https" | "http")) {
            return Err(refused("An address begins with https://"));
        }
        Ok(Self { uri, is_here: is_this_pc(&host), host })
    }

    /// Whether what goes there can be read on the way.
    fn is_plain(&self) -> bool {
        self.uri.scheme_str() == Some("http") && !self.is_here
    }

    fn origin(&self) -> String {
        let scheme = self.uri.scheme_str().unwrap_or("https");
        format!("{scheme}://{}", self.uri.authority().map_or("", |own| own.as_str()))
    }

    /// Where `location`, an answer of this address, leads.
    fn on(&self, location: &str) -> String {
        if location.contains("://") {
            return location.to_owned();
        }
        if let Some(rest) = location.strip_prefix("//") {
            return format!("{}://{rest}", self.uri.scheme_str().unwrap_or("https"));
        }
        if location.starts_with('/') {
            return format!("{}{location}", self.origin());
        }
        let path = self.uri.path();
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        format!("{}{folder}/{location}", self.origin())
    }
}

/// A body with the files behind it, for as often as a server sends it on.
struct Content {
    pieces: Vec<Piece>,
    length: u64,
    /// Its content type, where it has one of its own.
    kind: Option<String>,
    /// The clips in it, and how many bytes of them.
    clips: Vec<ClipId>,
    of_clips: u64,
}

enum Piece {
    Bytes(Vec<u8>),
    File(PathBuf, u64),
}

impl Content {
    fn of(body: Body, media: &dyn MediaWork, work: &Work) -> Result<Self, Fault> {
        let mut own =
            Self { pieces: Vec::new(), length: 0, kind: None, clips: Vec::new(), of_clips: 0 };
        match body {
            Body::None => {}
            Body::Bytes(Blob(bytes)) => own.bytes(bytes),
            Body::File(file) => own.file(&file, media, work)?,
            Body::Form { fields, files } => own.form(fields, files, media, work)?,
        }
        Ok(own)
    }

    fn bytes(&mut self, bytes: Vec<u8>) {
        self.length += bytes.len() as u64;
        self.pieces.push(Piece::Bytes(bytes));
    }

    fn file(&mut self, file: &Media, media: &dyn MediaWork, work: &Work) -> Result<(), Fault> {
        let (path, clips) = source_of(file, media, work)?;
        let gone = |_| fault(FaultKind::Missing, t!("clip.not_here"));
        let length = std::fs::metadata(&path).map_err(gone)?.len();
        for clip in clips {
            if !self.clips.contains(&clip) {
                self.clips.push(clip);
            }
        }
        self.length += length;
        self.of_clips += length;
        self.pieces.push(Piece::File(path, length));
        Ok(())
    }

    fn form(
        &mut self,
        fields: Vec<(String, String)>,
        files: Vec<FormFile>,
        media: &dyn MediaWork,
        work: &Work,
    ) -> Result<(), Fault> {
        // Its name is unknown outside this request, so no field can hold it by intention.
        let border = format!("backspin-{}", unguessable());
        for (name, value) in fields {
            let name = quoted(&name);
            self.bytes(
                format!(
                    "--{border}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
                )
                .into_bytes(),
            );
        }
        for FormFile { field, name, file } in files {
            let (field, name, kind) = (quoted(&field), quoted(&name), kind_of(&name));
            self.bytes(
                format!(
                    "--{border}\r\nContent-Disposition: form-data; name=\"{field}\"; \
                     filename=\"{name}\"\r\nContent-Type: {kind}\r\n\r\n"
                )
                .into_bytes(),
            );
            self.file(&file, media, work)?;
            self.bytes(b"\r\n".to_vec());
        }
        self.bytes(format!("--{border}--\r\n").into_bytes());
        self.kind = Some(format!("multipart/form-data; boundary={border}"));
        Ok(())
    }
}

/// Random letters nobody can guess.
pub(crate) fn unguessable() -> String {
    use ring::rand::SecureRandom as _;
    let mut bytes = [0; 16];
    // Windows' generator does not fail; if it did, a form or an offer with this name would be
    // read by nobody else either, since both also need the exact request.
    if ring::rand::SystemRandom::new().fill(&mut bytes).is_err() {
        tracing::error!("Windows gave no random bytes");
    }
    hex(&bytes)
}

/// A name inside the quotes of a form's head (WHATWG, multipart/form-data encoding).
fn quoted(name: &str) -> String {
    name.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A")
}

fn kind_of(file_name: &str) -> &'static str {
    let ending = file_name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    match ending.as_str() {
        "mp4" => "video/mp4",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        _ => "application/octet-stream",
    }
}

/// The file on this PC.
pub(crate) fn path_of(file: &Media, media: &dyn MediaWork, work: &Work) -> Result<PathBuf, Fault> {
    source_of(file, media, work).map(|(path, _)| path)
}

/// The file on this PC, and the clips it shows.
fn source_of(
    file: &Media,
    media: &dyn MediaWork,
    work: &Work,
) -> Result<(PathBuf, Vec<ClipId>), Fault> {
    let held = |clip: ClipId| {
        let gone = || fault(FaultKind::Missing, t!("clip.gone"));
        work.library.get(clip).ok_or_else(gone)
    };
    match file {
        Media::Clip(clip) => Ok((held(*clip)?.video.clone(), vec![*clip])),
        Media::Picture(clip) => {
            let video = &held(*clip)?.video;
            Ok((bsp_store::library::picture::picture_path(video), vec![*clip]))
        }
        Media::Temp(name) => media
            .temp_file(work.addon(), name)
            .ok_or_else(|| fault(FaultKind::Missing, "The file is gone")),
    }
}

/// Reads the pieces one after another, says how far it is, and ends when nobody wants it.
struct Reader<'a> {
    pieces: VecDeque<&'a Piece>,
    now: Option<Box<dyn Read>>,
    length: u64,
    read: u64,
    /// The hundredth that was told last.
    told: u64,
    work: &'a Work,
}

impl<'a> Reader<'a> {
    fn new(content: &'a Content, work: &'a Work) -> Self {
        let pieces = content.pieces.iter().collect();
        Self { pieces, now: None, length: content.length, read: 0, told: 0, work }
    }

    fn tell(&mut self) {
        let hundredth = self.read * 100 / self.length.max(1);
        if hundredth > self.told {
            self.told = hundredth;
            #[expect(clippy::cast_precision_loss, reason = "at most 100")]
            self.work.progress(answer::PART, &(hundredth as f32 / 100.0));
        }
    }
}

impl Read for Reader<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.work.is_cancelled() {
                return Err(io::Error::from(ErrorKind::ConnectionAborted));
            }
            if let Some(now) = &mut self.now {
                let read = now.read(into)?;
                if read > 0 {
                    self.read += read as u64;
                    self.tell();
                    return Ok(read);
                }
            }
            let Some(next) = self.pieces.pop_front() else { return Ok(0) };
            self.now = Some(match next {
                Piece::Bytes(bytes) => Box::new(Cursor::new(bytes.clone())),
                // A file that grows meanwhile is sent as long as it was.
                Piece::File(path, length) => Box::new(File::open(path)?.take(*length)),
            });
        }
    }
}

/// Sends a request of an add-on and gives its answer, an encoded [`HttpReply`].
pub(crate) fn send(
    mut request: HttpRequest,
    own: &Own,
    lines: &Lines,
    media: &dyn MediaWork,
    work: &Work,
) -> Result<Blob, Fault> {
    let mut filled = filled(&request, own, work)?;
    let wait = u64::try_from(request.timeout.unwrap_or(HttpRequest::WAIT).millis());
    let wait = Duration::from_millis(wait.unwrap_or_default().max(1));
    if let Some(root) = &request.root {
        return on_this_pc(&filled, (root, wait), own, work);
    }
    let mut content = Content::of(std::mem::take(&mut request.body), media, work)?;
    // The token of a sign-in may end before its time: a new one, once, where it was refused.
    let mut may_renew = true;
    for _ in 0..=MOST_REDIRECTS {
        let address = Address::read(&filled.url)?;
        own.check(&address)?;
        may_go(&address, &filled, (&content.clips, content.of_clips), own, work)?;
        let reply = once(&filled, &address, &content, (lines, wait), work)?;
        let refused = |name: &String| own.keep.sign_ins().refused(name);
        if reply.status == 401
            && std::mem::take(&mut may_renew)
            && request.secrets.iter().any(refused)
        {
            filled = self::filled(&request, own, work)?;
            continue;
        }
        may_renew = false;
        let location = reply.headers.iter().find(|(name, _)| name == "location");
        let Some((_, location)) =
            location.filter(|_| matches!(reply.status, 301..=303 | 307 | 308))
        else {
            return Ok(answer::REPLY.write(&reply));
        };
        let next = Address::read(&address.on(location))?;
        if next.origin() != address.origin() {
            own.goes_on(&address, &next)?;
            filled.headers.retain(|(_, _, is_secret)| !is_secret);
            filled.print.clear();
        }
        if reply.status <= 303 && filled.method != "HEAD" {
            "GET".clone_into(&mut filled.method);
            content = Content::of(Body::None, media, work)?;
            filled.headers.retain(|(name, ..)| !name.eq_ignore_ascii_case("content-type"));
        }
        filled.url = next.uri.to_string();
    }
    Err(fault(FaultKind::Failed, "The server sends the request on and on"))
}

/// Has the user say yes to a place nothing of theirs has gone to yet (module doc, Where clips go).
/// `clips` are those in the request, with their bytes; without one it is the add-on itself that may
/// know too much.
fn may_go(
    address: &Address,
    filled: &Filled,
    (clips, bytes): (&[ClipId], u64),
    own: &Own,
    work: &Work,
) -> Result<(), Fault> {
    if bytes == 0 && !own.keep.knows_user() {
        return Ok(());
    }
    let print = print_of([address.uri.path(), &filled.print].into_iter());
    own.ask_once(address, &print, (clips, bytes), work)
}

fn once(
    filled: &Filled,
    address: &Address,
    content: &Content,
    (lines, wait): (&Lines, Duration),
    work: &Work,
) -> Result<HttpReply, Fault> {
    let changes = !matches!(filled.method.as_str(), "GET" | "HEAD" | "OPTIONS");
    let dialled = lines.world.dialled(&address.uri);
    let calls = Arc::new(lines.kept.calls());
    let line = calls.line(dialled.authority().map_or("", |own| own.as_str()));
    work.on_cancel(move || calls.hang_up());
    let mut head = Request::builder().method(filled.method.as_str()).uri(dialled);
    let names_itself = filled.headers.iter().any(|own| own.0.eq_ignore_ascii_case("user-agent"));
    if !names_itself {
        head = head.header("user-agent", USER_AGENT);
    }
    for (name, value, _) in &filled.headers {
        head = head.header(name.as_str(), value.as_str());
    }
    if let Some(kind) = &content.kind {
        head = head.header("content-type", kind.as_str());
    }
    let bad = |_| fault(FaultKind::Failed, "The request has a header that is none");
    let agent = line.agent();
    // Also of a request that could have a body and has none: `ureq` would send one of no pieces.
    if !content.pieces.is_empty() || matches!(filled.method.as_str(), "POST" | "PUT" | "PATCH") {
        head = head.header("content-length", content.length);
    }
    let head = agent.configure_request(head.body(()).map_err(bad)?);
    // The wait for the answer is one read, which may take as long.
    let head = head.timeout_recv_response(Some(wait)).timeout_per_read(Some(wait.max(PER_IO)));
    let (head, ()) = head.build().into_parts();
    let run = if content.pieces.is_empty() {
        agent.run(Request::from_parts(head, SendBody::none()))
    } else {
        let mut reader = Reader::new(content, work);
        agent.run(Request::from_parts(head, SendBody::from_reader(&mut reader)))
    };
    let failed = |error: ureq::Error| {
        work.check()?;
        Err(broken(&error, &address.host, changes))
    };
    let answer = match run {
        Ok(answer) => answer,
        Err(error) => return failed(error),
    };
    let (head, body) = answer.into_parts();
    let headers = head.headers.iter().map(|(name, value)| {
        (name.as_str().to_owned(), String::from_utf8_lossy(value.as_bytes()).into_owned())
    });
    let (status, headers) = (head.status.as_u16(), headers.collect());
    match body.into_with_config().limit(MOST_BYTES).read_to_vec() {
        Ok(body) => Ok(HttpReply { status, headers, body: Blob(body) }),
        Err(ureq::Error::BodyExceedsLimit(_)) => {
            Err(fault(FaultKind::Failed, format!("{} answered with more than 32 MB", address.host)))
        }
        Err(error) => failed(error),
    }
}

/// A request without an answer, in words without its address (module doc).
fn broken(error: &ureq::Error, host: &str, changes: bool) -> Fault {
    let never_left = |text: String| fault(FaultKind::Unreachable, text);
    match error {
        ureq::Error::HostNotFound | ureq::Error::Timeout(Timeout::Resolve) => {
            never_left(t!("net.not_found", host))
        }
        ureq::Error::ConnectionFailed | ureq::Error::Timeout(Timeout::Connect) => {
            never_left(t!("net.silent", host))
        }
        ureq::Error::Rustls(_) | ureq::Error::Tls(_) => never_left(t!("net.no_trust", host)),
        ureq::Error::Io(error)
            if matches!(
                error.kind(),
                ErrorKind::ConnectionRefused
                    | ErrorKind::HostUnreachable
                    | ErrorKind::NetworkUnreachable
            ) =>
        {
            never_left(t!("net.silent", host))
        }
        ureq::Error::Other(why) if why.is::<Shut>() => {
            fault(FaultKind::NotAllowed, t!("net.not_at_home", host))
        }
        ureq::Error::BadUri(_) | ureq::Error::Http(_) | ureq::Error::RequireHttpsOnly(_) => {
            fault(FaultKind::Failed, "The request is not one that can be sent")
        }
        _ if changes => fault(FaultKind::Lost, t!("net.unsure", host)),
        ureq::Error::Timeout(_) => never_left(t!("net.late", host)),
        _ => never_left(t!("net.broke_off", host)),
    }
}

/// A question to a program on this PC whose certificate comes from its own root.
fn on_this_pc(
    filled: &Filled,
    (root, wait): (&str, Duration),
    own: &Own,
    work: &Work,
) -> Result<Blob, Fault> {
    let address = Address::read(&filled.url)?;
    own.check(&address)?;
    may_go(&address, filled, (&[], 0), own, work)?;
    let port = address.uri.port_u16();
    let (true, true, Some(port)) = (address.is_here, filled.method == "GET", port) else {
        let text = "A root of its own is for a GET of https://127.0.0.1 with a port";
        return Err(fault(FaultKind::NotAllowed, text));
    };
    let path = address.uri.path_and_query().map_or("/", |own| own.as_str());
    let headers: Vec<(&str, &str)> =
        filled.headers.iter().map(|(name, value, _)| (name.as_str(), value.as_str())).collect();
    let got = bsp_events::poll::get_pinned((port, root), path, &headers, wait, |socket| {
        work.on_cancel(move || bsp_cloud::http::hang_up(&socket));
    });
    work.check()?;
    let (status, body) = match got {
        Ok(body) => (200, body),
        Err(GetError::Status(status)) => (status, Vec::new()),
        Err(GetError::Unreachable) => {
            return Err(fault(FaultKind::Unreachable, t!("net.this_pc")));
        }
        Err(GetError::Late) => {
            return Err(fault(FaultKind::Unreachable, t!("net.this_pc_late")));
        }
        Err(error) => return Err(fault(FaultKind::Failed, error.to_string())),
    };
    Ok(answer::REPLY.write(&HttpReply { status, headers: Vec::new(), body: Blob(body) }))
}

#[cfg(test)]
#[path = "http_tests.rs"]
mod against_a_server;
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_no_address_is_never_repeated_in_a_fault() {
        assert!(Address::read("https://discord.com/api/x?y").is_ok());
        assert!(Address::read("http://127.0.0.1:8080/x").unwrap().is_here);
        for url in [
            "https://discord.com@evil.net/secret",
            "file:///secret",
            "ftp://discord.com/secret",
            "secret",
            "",
        ] {
            let Err(fault) = Address::read(url) else { panic!("{url}") };
            assert!(!fault.text.contains("secret"), "{}", fault.text);
        }
    }

    /// Regression: a name this PC could not look up read as a server that does not answer, and a request
    /// that changes something as one that may have arrived.
    #[test]
    fn a_name_without_an_address_is_not_the_servers_fault_and_nothing_was_sent() {
        for changes in [false, true] {
            for error in [ureq::Error::HostNotFound, ureq::Error::Timeout(Timeout::Resolve)] {
                let fault = broken(&error, "cloud.example", changes);
                assert_eq!(fault.kind, FaultKind::Unreachable, "{error}");
                assert_eq!(fault.text, "This PC does not find the address of cloud.example");
            }
        }
    }

    #[test]
    fn a_server_sends_on_from_where_it_is() {
        let from = Address::read("https://a.net:8443/api/old?x=1").unwrap();
        assert_eq!(from.on("https://b.net/new"), "https://b.net/new");
        assert_eq!(from.on("//b.net/new"), "https://b.net/new");
        assert_eq!(from.on("/new"), "https://a.net:8443/new");
        assert_eq!(from.on("new"), "https://a.net:8443/api/new");
    }

    #[test]
    fn a_name_cannot_end_the_head_of_a_form() {
        assert_eq!(quoted("a\"; x=\"b\r\nc"), "a%22; x=%22b%0D%0Ac");
    }
}
