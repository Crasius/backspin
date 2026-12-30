//! A stand-in for an S3 server on loopback that takes uploads and never finishes one
//! (`process.rs`): it holds a listing of unfinished uploads until the test lets it answer, then
//! answers it with none, so the storage's sweep ends when the test says; and it holds every
//! `PUT`: it reads what it is sent and answers nothing, so each upload stays in flight until the
//! storage hangs up. It holds no object, and says so at once. It counts the listings it was asked for, the `PUT`s it took and the held
//! ones whose connection the storage closed, and a test waits on each count.

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use crate::rig::Tally;
use crate::taking::NO_OBJECTS;

const OWN: &str = "the test's own loopback listener works";
/// A `ListMultipartUploads` answer without an upload.
const NO_UPLOADS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
    <ListMultipartUploadsResult><IsTruncated>false</IsTruncated></ListMultipartUploadsResult>";

#[derive(Default)]
struct Counts {
    listed: Tally,
    taken: Tally,
    dropped: Tally,
    /// Whether the listings are answered, and the word that they are now.
    lists: Mutex<bool>,
    word: Condvar,
}

/// The stand-in (module doc).
pub(crate) struct Holding {
    pub(crate) endpoint: String,
    counts: Arc<Counts>,
}

impl Holding {
    pub(crate) fn listen() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect(OWN);
        let endpoint = format!("http://127.0.0.1:{}", listener.local_addr().expect(OWN).port());
        let counts = Arc::new(Counts::default());
        let shared = Arc::clone(&counts);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let counts = Arc::clone(&shared);
                std::thread::spawn(move || serve(stream, &counts));
            }
        });
        Self { endpoint, counts }
    }

    /// Answers the held listings and each one still to come.
    pub(crate) fn answer_listings(&self) {
        *self.counts.lists.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.counts.word.notify_all();
    }

    /// Listings of unfinished uploads asked for so far: the sweep's.
    pub(crate) fn listed(&self) -> &Tally {
        &self.counts.listed
    }

    /// `PUT`s that are held now: uploads in flight.
    pub(crate) fn held(&self) -> u32 {
        self.counts.taken.get() - self.counts.dropped.get()
    }

    /// `PUT`s taken so far, held or dropped since.
    pub(crate) fn taken(&self) -> &Tally {
        &self.counts.taken
    }

    /// Held `PUT`s whose connection the storage closed.
    pub(crate) fn dropped(&self) -> &Tally {
        &self.counts.dropped
    }
}

/// The head of the next request on `stream`; `None` when the connection ended.
fn head(stream: &mut TcpStream) -> Option<String> {
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).ok()? == 0 {
            return None;
        }
        head.push(byte[0]);
    }
    String::from_utf8(head).ok()
}

fn serve(mut stream: TcpStream, counts: &Counts) {
    while let Some(head) = head(&mut stream) {
        let request = head.lines().next().unwrap_or_default();
        if request.starts_with("PUT ") {
            counts.taken.add();
            let mut sink = [0_u8; 4096];
            // The body, then nothing: until the storage closes the connection.
            while matches!(stream.read(&mut sink), Ok(count) if count > 0) {}
            counts.dropped.add();
            return;
        }
        let listing = request.starts_with("GET ") && request.contains("uploads");
        if listing {
            counts.listed.add();
            let lists = counts.lists.lock().unwrap_or_else(PoisonError::into_inner);
            drop(
                counts
                    .word
                    .wait_while(lists, |lists| !*lists)
                    .unwrap_or_else(PoisonError::into_inner),
            );
        }
        let (status, body) = if listing {
            ("200 OK", NO_UPLOADS)
        } else if request.starts_with("GET ") && request.contains("list-type=2") {
            ("200 OK", NO_OBJECTS)
        } else {
            ("404 Not Found", "")
        };
        let answer = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/xml\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        if stream.write_all(answer.as_bytes()).is_err() {
            return;
        }
    }
}
