//! A bucket on loopback that takes every upload, holds it or refuses it as the test says, and says
//! of each object how large it is. It lists none: each clip of these tests has a name of its own.

use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use bsp_cloud::verify::Md5;

const OWN: &str = "the test's own loopback listener is sound";

/// A `ListObjectsV2` answer without an object.
pub(crate) const NO_OBJECTS: &str =
    "<ListBucketResult><IsTruncated>false</IsTruncated></ListBucketResult>";

/// What the bucket does with an upload.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Puts {
    Taken,
    /// Taken once, and held after that.
    TakenOnce,
    /// Read, and not answered while this holds.
    Held,
    Refused,
}

/// The bucket (module doc).
pub(crate) struct Bucket {
    puts: Mutex<Puts>,
    word: Condvar,
    /// The size and the `ETag` of each object by its address.
    objects: Mutex<HashMap<String, (usize, String)>>,
}

impl Bucket {
    pub(crate) fn listen() -> (String, Arc<Self>) {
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

    pub(crate) fn does(&self, puts: Puts) {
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
            let mut now =
                self.word.wait_while(puts, is_held).unwrap_or_else(PoisonError::into_inner);
            if method == "PUT" && *now == Puts::TakenOnce {
                *now = Puts::Held;
            }
            let puts = *now;
            drop(now);
            let mut objects = self.objects.lock().unwrap_or_else(PoisonError::into_inner);
            if method == "PUT" && puts != Puts::Refused {
                objects.insert(address.to_owned(), (body.len(), Md5::of(&body).to_string()));
            }
            let (size, etag) = objects.get(address).cloned().unwrap_or_default();
            let is_listed = method == "GET" && line.contains("list-type=2");
            let body = if is_listed { NO_OBJECTS } else { "" };
            let status = match method {
                "GET" if is_listed => "200 OK",
                "PUT" if puts == Puts::Refused => "422 Unprocessable Content",
                "PUT" => "200 OK",
                "HEAD" if !etag.is_empty() => "200 OK",
                "DELETE" => "204 No Content",
                _ => "404 Not Found",
            };
            let size = if method == "HEAD" { size } else { body.len() };
            let answer = format!(
                "HTTP/1.1 {status}\r\nETag: \"{etag}\"\r\nContent-Length: {size}\r\n\r\n{body}"
            );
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
