//! A stand-in for an S3 server on loopback that answers nothing (`process.rs`): it reads every
//! request and holds it, so each request of the storage stays in flight, until the test lets it
//! speak: from then on it answers every request, the held ones first, that it has no such
//! object.

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

const OWN: &str = "the test's own loopback listener works";
const NOT_FOUND: &[u8] = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";

/// Whether the stand-in answers, and the word that it does now.
#[derive(Default)]
struct Speaks {
    now: Mutex<bool>,
    word: Condvar,
}

/// The stand-in (module doc).
pub(crate) struct Silent {
    pub(crate) endpoint: String,
    speaks: Arc<Speaks>,
}

impl Silent {
    pub(crate) fn listen() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect(OWN);
        let endpoint = format!("http://127.0.0.1:{}", listener.local_addr().expect(OWN).port());
        let speaks = Arc::new(Speaks::default());
        let shared = Arc::clone(&speaks);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let speaks = Arc::clone(&shared);
                std::thread::spawn(move || serve(stream, &speaks));
            }
        });
        Self { endpoint, speaks }
    }

    /// Answers every held request and each one still to come: no such object.
    pub(crate) fn speak(&self) {
        *self.speaks.now.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.speaks.word.notify_all();
    }
}

/// Reads to the end of the next request's head on `stream`; `false` when the connection ended.
fn head(stream: &mut TcpStream) -> bool {
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if !matches!(stream.read(&mut byte), Ok(1)) {
            return false;
        }
        head.push(byte[0]);
    }
    true
}

fn serve(mut stream: TcpStream, speaks: &Speaks) {
    while head(&mut stream) {
        let now = speaks.now.lock().unwrap_or_else(PoisonError::into_inner);
        drop(speaks.word.wait_while(now, |now| !*now).unwrap_or_else(PoisonError::into_inner));
        if stream.write_all(NOT_FOUND).is_err() {
            return;
        }
    }
}
