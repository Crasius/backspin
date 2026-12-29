//! A clip on offer in the home network, for a phone that reads the address from the screen.
//!
//! - **One file under one path nobody can guess**, at a port Windows picks, for as long as the
//!   add-on holds its ticket or until the file was fetched whole. Any other path is not found, and
//!   nothing says that there would be another.
//! - **Only for the home network**: it listens on this PC's own address there, and a caller from
//!   any other than a private address is not answered ([`is_at_home`]).
//! - It speaks as much HTTP as a phone's browser needs to save a file: `GET` and `HEAD`, whole or
//!   from a place on. The clip is saved, not played in the page, so one fetch is the whole file.

use std::fs::File;
use std::io::{self, BufRead as _, BufReader, Read as _, Seek as _, SeekFrom, Write as _};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use backspin_contract::op::{Fault, FaultKind, Offer};
use backspin_contract::{Blob, answer};

use crate::library::fault;
use crate::net::http::unguessable;
use crate::work::Work;

/// A request's head is a few hundred bytes; a caller that sends more is no browser.
const MOST_HEAD: u64 = 16 << 10;
/// A phone that fell asleep half way frees its thread after this.
const PER_IO: Duration = Duration::from_secs(30);
/// Callers served at once; a browser asks with a few connections.
const MOST_CALLERS: usize = 8;

/// Offers `file` until it was fetched or nobody wants it any more; the first progress is the
/// [`Offer`].
pub(crate) fn serve(file: &Path, title: &str, work: &Work) -> Result<Blob, Fault> {
    let failed = |error: io::Error| fault(FaultKind::Failed, format!("No offer: {error}"));
    let address = address_at_home()
        .ok_or_else(|| fault(FaultKind::Unreachable, "This PC is in no home network"))?;
    let listener = TcpListener::bind((address, 0)).map_err(failed)?;
    let desk = Desk::new(file, title, listener.local_addr().map_err(failed)?).map_err(failed)?;
    let desk = Arc::new(desk);
    let own = Arc::clone(&desk);
    work.on_cancel(move || own.close());
    work.progress(answer::OFFER, &Offer { url: desk.url() });
    desk.run(&listener);
    work.check()?;
    Ok(Blob::default())
}

/// This PC's address in the home network. Asking Windows for the way to an address outside (it is
/// reserved for documents, and nothing is sent) names the network card the PC uses.
fn address_at_home() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(own) if is_at_home(IpAddr::V4(own)) && !own.is_loopback() => Some(own),
        _ => None,
    }
}

fn is_at_home(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(own) => own.is_link_local() || bsp_cloud::http::is_at_home(address),
        IpAddr::V6(_) => false,
    }
}

struct Desk {
    file: PathBuf,
    length: u64,
    address: SocketAddr,
    /// `/<unguessable>/clip.mp4`
    path: String,
    /// The name the phone saves it under, for the answer's head.
    name: String,
    is_over: AtomicBool,
    sent: AtomicU64,
    /// The callers' lines, to end them with the offer.
    lines: Mutex<Vec<TcpStream>>,
    callers: AtomicU64,
}

impl Desk {
    fn new(file: &Path, title: &str, address: SocketAddr) -> io::Result<Self> {
        let ending = file.extension().map_or("mp4".into(), |own| own.to_string_lossy());
        let name = format!("{title}.{ending}");
        Ok(Self {
            length: file.metadata()?.len(),
            file: file.to_owned(),
            address,
            path: format!("/{}/clip.{ending}", unguessable()),
            name: name.bytes().fold(String::new(), spelled),
            is_over: AtomicBool::new(false),
            sent: AtomicU64::new(0),
            lines: Mutex::default(),
            callers: AtomicU64::new(0),
        })
    }

    fn url(&self) -> String {
        format!("http://{}{}", self.address, self.path)
    }

    /// Takes callers until it is over.
    fn run(self: &Arc<Self>, listener: &TcpListener) {
        while !self.is_over.load(Ordering::SeqCst) {
            let Ok((line, from)) = listener.accept() else { break };
            let is_full = self.callers.load(Ordering::SeqCst) >= MOST_CALLERS as u64;
            if self.is_over.load(Ordering::SeqCst) || is_full || !is_at_home(from.ip()) {
                continue;
            }
            if let Ok(own) = line.try_clone() {
                let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
                lines.retain(|line| line.peer_addr().is_ok());
                lines.push(own);
            }
            self.callers.fetch_add(1, Ordering::SeqCst);
            let own = Arc::clone(self);
            let called = thread::Builder::new().name("bsp-host-offer".into()).spawn(move || {
                if let Err(error) = own.answer(&line) {
                    tracing::debug!("a caller of an offer left: {error}");
                }
                let _gone = line.shutdown(Shutdown::Both);
                own.callers.fetch_sub(1, Ordering::SeqCst);
                if own.sent.load(Ordering::SeqCst) >= own.length {
                    own.close();
                }
            });
            if called.is_err() {
                self.callers.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }

    fn close(&self) {
        if self.is_over.swap(true, Ordering::SeqCst) {
            return;
        }
        for line in self.lines.lock().unwrap_or_else(PoisonError::into_inner).drain(..) {
            let _gone = line.shutdown(Shutdown::Both);
        }
        // Wakes the thread that waits for a caller.
        let _woken = TcpStream::connect(self.address);
    }

    fn answer(&self, mut line: &TcpStream) -> io::Result<()> {
        line.set_read_timeout(Some(PER_IO))?;
        line.set_write_timeout(Some(PER_IO))?;
        let (mut first, mut range) = (String::new(), None);
        let mut head = BufReader::new(line.take(MOST_HEAD));
        head.read_line(&mut first)?;
        loop {
            let mut next = String::new();
            if head.read_line(&mut next)? == 0 {
                return Ok(());
            }
            if next.trim().is_empty() {
                break;
            }
            if let Some((name, value)) = next.split_once(':')
                && name.eq_ignore_ascii_case("range")
            {
                range = Some(value.trim().to_owned());
            }
        }
        let mut words = first.split_whitespace();
        let (method, path) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
        if path != self.path || !matches!(method, "GET" | "HEAD") {
            return line.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
        let (status, from, to) = match range.as_deref().map(|own| part(own, self.length)) {
            None => ("200 OK", 0, self.length),
            Some(Some((from, to))) => ("206 Partial Content", from, to),
            Some(None) => {
                let length = self.length;
                return write!(
                    line,
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{length}\r\n\
                     Content-Length: 0\r\nConnection: close\r\n\r\n"
                );
            }
        };
        let part = match range {
            Some(_) => format!("Content-Range: bytes {from}-{}/{}\r\n", to - 1, self.length),
            None => String::new(),
        };
        let said = format!(
            "HTTP/1.1 {status}\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\n\
             Accept-Ranges: bytes\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
             Content-Disposition: attachment; filename*=UTF-8''{}\r\nConnection: close\r\n{part}\r\n",
            to - from,
            self.name,
        );
        line.write_all(said.as_bytes())?;
        if method == "HEAD" {
            return Ok(());
        }
        self.send(line, from, to)
    }

    fn send(&self, mut line: &TcpStream, from: u64, to: u64) -> io::Result<()> {
        // Every caller reads from its own place.
        let mut file = File::open(&self.file)?;
        file.seek(SeekFrom::Start(from))?;
        let mut left = to - from;
        let mut bytes = vec![0; 64 << 10];
        while left > 0 {
            let most = usize::try_from(left).unwrap_or(usize::MAX).min(bytes.len());
            let part = bytes.get_mut(..most).unwrap_or_default();
            let read = file.read(part)?;
            if read == 0 {
                break;
            }
            line.write_all(part.get(..read).unwrap_or_default())?;
            left -= read as u64;
            self.sent.fetch_add(read as u64, Ordering::SeqCst);
        }
        Ok(())
    }
}

/// The bytes a `Range` header asks for, from and up to (not with); `None` for one that asks for
/// nothing there is, or for several parts.
fn part(range: &str, length: u64) -> Option<(u64, u64)> {
    let (from, to) = range.strip_prefix("bytes=")?.split_once('-')?;
    let (from, to) = match (from.trim(), to.trim()) {
        ("", last) => (length.saturating_sub(last.parse().ok()?), length),
        (from, "") => (from.parse().ok()?, length),
        (from, to) => (from.parse().ok()?, to.parse::<u64>().ok()?.checked_add(1)?.min(length)),
    };
    (from < to).then_some((from, to))
}

/// Adds a byte to a name as RFC 8187 spells it.
fn spelled(mut text: String, byte: u8) -> String {
    use std::fmt::Write as _;
    if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_') {
        text.push(char::from(byte));
    } else {
        // Writing into a String cannot fail.
        let _written = write!(text, "%{byte:02X}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn fetch(address: SocketAddr, request: &str) -> String {
        let mut line = TcpStream::connect(address).unwrap();
        line.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        line.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn the_file_is_there_under_its_own_path_until_it_was_fetched_whole() {
        let scratch = Scratch::new("offer");
        let file = scratch.paths.local_dir().join("a.mp4");
        std::fs::write(&file, "0123456789").unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let desk = Arc::new(Desk::new(&file, "Ace \"é\"", address).unwrap());
        let own = Arc::clone(&desk);
        let serving = thread::spawn(move || own.run(&listener));

        assert!(fetch(address, "GET / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"));
        let path = &desk.path;
        let part = fetch(address, &format!("GET {path} HTTP/1.1\r\nRange: bytes=2-3\r\n\r\n"));
        assert!(part.contains("bytes 2-3/10") && part.ends_with("\r\n\r\n23"), "{part}");
        let head = fetch(address, &format!("HEAD {path} HTTP/1.1\r\n\r\n"));
        assert!(head.contains("filename*=UTF-8''Ace%20%22%C3%A9%22.mp4"), "{head}");
        let whole = fetch(address, &format!("GET {path} HTTP/1.1\r\n\r\n"));
        assert!(whole.ends_with("\r\n\r\n0123456789"), "{whole}");

        serving.join().unwrap();
        assert!(TcpStream::connect(address).is_err());
    }

    #[test]
    fn only_an_address_at_home_is_answered() {
        let own = |text: &str| is_at_home(text.parse().unwrap());
        assert!(own("192.168.1.7") && own("10.0.0.2") && own("172.20.1.1"));
        assert!(!own("8.8.8.8") && !own("172.40.1.1") && !own("::1"));
    }
}
