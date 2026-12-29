//! A service on loopback that signs addresses, and its store in one.

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use backspin_contract::clip::mins;
use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::storage::{
    Begin, Begun, ObjectAddress, PartAddress, ReadAddress, Stored, WhichParts,
};
use backspin_contract::{Blob, decode, encode};
use bsp_addon_kit::storage::Signs;
use bsp_cloud::verify::{Md5, expected_etag};
use serde::de::DeserializeOwned;

use super::{OWN, lock};

#[derive(Default)]
struct Inside {
    /// The uploads that began, by their id.
    begun: HashMap<String, Begin>,
    /// What came, by the upload's id.
    held: HashMap<String, Vec<u8>>,
    is_full: bool,
}

/// Every object is one part, and its address is `/<id>?signature=..`.
#[derive(Clone)]
pub(crate) struct Service {
    inside: Arc<Mutex<Inside>>,
    /// Tells of every file that comes or goes.
    changed: Arc<Condvar>,
    at: String,
}

impl Service {
    pub(crate) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect(OWN);
        let at = format!("http://{}", listener.local_addr().expect(OWN));
        let own = Self { inside: Arc::default(), changed: Arc::default(), at };
        let store = own.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let store = store.clone();
                std::thread::spawn(move || store.serve(stream));
            }
        });
        own
    }

    fn inside(&self) -> MutexGuard<'_, Inside> {
        lock(&self.inside)
    }

    pub(crate) fn is_full(&self, is_full: bool) {
        self.inside().is_full = is_full;
    }

    pub(crate) fn held(&self, object: &str) -> Option<Vec<u8>> {
        self.inside().held.get(object).cloned()
    }

    /// How many files lie there.
    pub(crate) fn files(&self) -> usize {
        self.inside().held.len()
    }

    /// Waits until as many files lie there.
    pub(crate) fn until_files(&self, files: usize) {
        let inside = self.changed.wait_while(self.inside(), |inside| inside.held.len() != files);
        drop(inside.expect(OWN));
    }

    fn address(&self, id: &str) -> String {
        format!("{}/{id}?signature=hidden", self.at)
    }

    /// Answers one connection of the store until its other end is done.
    fn serve(&self, stream: TcpStream) -> Option<()> {
        let mut out = stream.try_clone().ok()?;
        let mut lines = Heads(BufReader::new(stream));
        loop {
            let head = lines.head()?;
            let path = head.first()?.split(' ').nth(1)?;
            let id = path.strip_prefix('/')?.strip_suffix("?signature=hidden")?;
            let of = |name: &str| {
                head.iter().filter_map(|line| line.split_once(':')).find_map(|(own, value)| {
                    own.eq_ignore_ascii_case(name).then(|| value.trim().to_owned())
                })
            };
            let body = if head.first()?.starts_with("PUT") {
                let mut body = vec![0; of("content-length")?.parse().ok()?];
                lines.0.read_exact(&mut body).ok()?;
                self.inside().held.insert(id.to_owned(), body);
                Vec::new()
            } else {
                let held = self.held(id)?;
                let range = of("range").unwrap_or_else(|| format!("bytes=0-{}", held.len()));
                let (from, to) = range.strip_prefix("bytes=")?.split_once('-')?;
                let (from, to): (usize, usize) = (from.parse().ok()?, to.parse().ok()?);
                held.get(from..held.len().min(to + 1))?.to_vec()
            };
            let len = body.len();
            write!(out, "HTTP/1.1 206 Partial\r\ncontent-length: {len}\r\n\r\n").ok()?;
            out.write_all(&body).ok()?;
        }
    }

    fn answer(&self, method: &str, args: &Blob) -> Result<Vec<u8>, Fault> {
        fn only<T: DeserializeOwned>(args: &Blob) -> T {
            let (own,): (T,) = decode(&args.0).expect(OWN);
            own
        }
        let missing = || Fault { kind: FaultKind::Missing, text: "It is gone".into() };
        let etag = |bytes: &[u8]| expected_etag(&[Md5::of(bytes)], false);
        let len = |bytes: &[u8]| u64::try_from(bytes.len()).expect(OWN);
        let mut inside = self.inside();
        Ok(match method {
            "ended" => encode(&Vec::<String>::new()),
            "begin" if inside.is_full => {
                return Err(Fault { kind: FaultKind::Full, text: "Your plan is full".into() });
            }
            "begin" => {
                let file: Begin = only(args);
                assert!(file.bytes <= file.part_bytes, "one part is enough for the test's clip");
                let upload = format!("object-{:03}", inside.begun.len());
                inside.begun.insert(upload.clone(), file);
                encode(&Begun { upload, parts: 1 })
            }
            "parts" => {
                let which: WhichParts = only(args);
                let bytes = inside.begun.get(&which.upload).ok_or_else(missing)?.bytes;
                let url = self.address(&which.upload);
                encode(&vec![PartAddress { number: 1, bytes, url, holds: mins(10) }])
            }
            "finish" => {
                let object: String = only(args);
                let held = inside.held.get(&object).ok_or_else(missing)?;
                let (bytes, etag) = (len(held), etag(held));
                encode(&Stored { object, bytes, etag, ..Stored::default() })
            }
            "read" => {
                let object: String = only(args);
                let held = inside.held.get(&object).ok_or_else(missing)?;
                let (url, holds) = (self.address(&object), mins(10));
                encode(&ReadAddress { url, bytes: len(held), etag: etag(held), holds })
            }
            "reads" => {
                let objects: Vec<String> = only(args);
                let given = objects.into_iter().filter_map(|object| {
                    let (url, bytes) = (self.address(&object), len(inside.held.get(&object)?));
                    let address = ReadAddress { url, bytes, ..ReadAddress::default() };
                    Some(ObjectAddress { object, address })
                });
                encode(&given.collect::<Vec<_>>())
            }
            "list" => {
                let stored = inside.held.iter().map(|(object, held)| Stored {
                    object: object.clone(),
                    name: inside.begun[object].name.clone(),
                    bytes: len(held),
                    etag: etag(held),
                    at: 0,
                });
                encode(&stored.collect::<Vec<_>>())
            }
            "delete" => {
                inside.held.remove(&only::<String>(args)).ok_or_else(missing)?;
                self.changed.notify_all();
                encode(&())
            }
            other => {
                let text = format!("nobody expected `{other}`");
                return Err(Fault { kind: FaultKind::Failed, text });
            }
        })
    }
}

impl Signs for Service {
    fn call(&self, method: &str, args: Blob, answer: SyncSender<Result<Blob, Fault>>) {
        let _hung_up = answer.send(self.answer(method, &args).map(Blob));
    }

    fn may_reach(&self, host: &str) -> bool {
        host == "127.0.0.1"
    }

    fn home(&self) -> String {
        self.at.clone()
    }
}

/// The heads of the requests on a connection.
struct Heads(BufReader<TcpStream>);

impl Heads {
    /// The lines of the next head; `None` once the other end is done.
    fn head(&mut self) -> Option<Vec<String>> {
        let mut head = Vec::new();
        loop {
            let mut line = String::new();
            if self.0.read_line(&mut line).ok()? == 0 {
                return None;
            }
            match line.trim_end() {
                "" => return Some(head),
                line => head.push(line.to_owned()),
            }
        }
    }
}
