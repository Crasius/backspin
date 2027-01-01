//! A service on loopback that signs addresses, and its store in one.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use backspin_contract::clip::{ClipId, mins};
use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::storage::{
    Begin, Begun, HeldPart, ObjectAddress, PartAddress, ReadAddress, Stored, WhichParts,
};
use backspin_contract::{Blob, decode, encode};
use bsp_cloud::verify::{Md5, expected_etag};
use bsp_storage::storage::Signs;
use serde::de::DeserializeOwned;

use super::{OWN, lock};

#[derive(Default)]
#[expect(clippy::struct_excessive_bools, reason = "each is a trouble a test switches on alone")]
struct Inside {
    /// The uploads that began, by their id.
    begun: HashMap<String, Begin>,
    /// The parts that came of an upload that did not end yet, by its id.
    parts: HashMap<String, BTreeMap<u32, Vec<u8>>>,
    /// The files, by the id their upload had.
    held: HashMap<String, Vec<u8>>,
    is_full: bool,
    is_foreign: bool,
    is_signed_out: bool,
    /// Links cannot be ended, and no file can be deleted.
    is_busy: bool,
    /// The clips whose links were ended, each with its copy.
    unshared: Vec<(ClipId, String)>,
    /// The tries to delete a file.
    deletes: usize,
    /// How often its files were listed, and whether the next lists wait.
    lists: usize,
    holds_lists: bool,
    /// The files its lists do not name though it has them.
    unlisted: Vec<String>,
    /// How many uploads began.
    count: usize,
    /// How many parts came whole.
    puts: usize,
    /// The parts the store takes wait for its word.
    holds_parts: bool,
    /// The part the store takes without a word, and every one after it.
    stalls_from: Option<usize>,
    /// The connections that wait for such a word.
    stalled: usize,
}

/// A part's address is `/<id>/<number>?signature=..`, a file's `/<id>?signature=..`.
#[derive(Clone)]
pub(crate) struct Cloud {
    inside: Arc<Mutex<Inside>>,
    /// Tells of every file that comes or goes, and of every connection that stalls or ends.
    changed: Arc<Condvar>,
    at: String,
}

impl Cloud {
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

    /// Nobody is signed in: the add-on has nothing to ask the service with.
    pub(crate) fn is_signed_out(&self, is_signed_out: bool) {
        self.inside().is_signed_out = is_signed_out;
    }

    /// It cannot end a link or delete a file now.
    pub(crate) fn is_busy(&self, is_busy: bool) {
        self.inside().is_busy = is_busy;
    }

    /// The clips whose links were ended, each with its copy.
    pub(crate) fn unshared(&self) -> Vec<(ClipId, String)> {
        self.inside().unshared.clone()
    }

    /// Waits for the try `count` to delete a file.
    pub(crate) fn until_deletes(&self, count: usize) {
        self.until(|inside| inside.deletes >= count);
    }

    /// The labels of its files, by their ids.
    pub(crate) fn names(&self) -> BTreeMap<String, String> {
        let inside = self.inside();
        inside.held.keys().map(|id| (id.clone(), inside.begun[id].name.clone())).collect()
    }

    /// Another PC sent a file of `bytes` with the label `name`; its id.
    pub(crate) fn lays(&self, name: &str, bytes: &[u8]) -> String {
        let mut inside = self.inside();
        inside.count += 1;
        let id = format!("object-{:03}", inside.count);
        let size = u64::try_from(bytes.len()).expect(OWN);
        let file = Begin { name: name.to_owned(), bytes: size, part_bytes: size, is_test: false };
        inside.begun.insert(id.clone(), file);
        inside.held.insert(id.clone(), bytes.to_vec());
        id
    }

    /// Its lists do not name the file any more, and it does not give it out.
    pub(crate) fn loses(&self, object: &str) {
        self.inside().held.remove(object).expect("it has the file");
    }

    /// Its lists do not name the file any more, and it still gives it out.
    pub(crate) fn does_not_list(&self, object: &str) {
        self.inside().unlisted.push(object.to_owned());
    }

    /// Whoever asks for a list waits until it is let go.
    pub(crate) fn holds_lists(&self, holds: bool) {
        self.inside().holds_lists = holds;
        self.changed.notify_all();
    }

    pub(crate) fn lists(&self) -> usize {
        self.inside().lists
    }

    /// Waits for the list `count`.
    pub(crate) fn until_lists(&self, count: usize) {
        self.until(|inside| inside.lists >= count);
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
        self.until(|inside| inside.held.len() == files);
    }

    /// The store takes the parts from the one after the next `answered` without a word.
    pub(crate) fn stalls_after(&self, answered: usize) {
        let mut inside = self.inside();
        inside.stalls_from = Some(inside.puts + answered);
    }

    /// Whoever sends a part that the store takes waits for its word until it is let go.
    pub(crate) fn holds_parts(&self, holds: bool) {
        self.inside().holds_parts = holds;
        self.changed.notify_all();
    }

    pub(crate) fn answers_again(&self) {
        self.inside().stalls_from = None;
    }

    /// Waits until as many connections wait for a word of the store.
    pub(crate) fn until_stalled(&self, connections: usize) {
        self.until(|inside| inside.stalled == connections);
    }

    /// How many parts came whole.
    pub(crate) fn puts(&self) -> usize {
        self.inside().puts
    }

    /// The uploads that began for videos, in their order.
    pub(crate) fn videos(&self) -> Vec<String> {
        let inside = self.inside();
        let videos = inside.begun.iter().filter(|(_, file)| {
            Path::new(&file.name).extension().is_some_and(|extension| extension == "mp4")
        });
        let mut videos: Vec<_> = videos.map(|(id, _)| id.clone()).collect();
        videos.sort();
        videos
    }

    /// The time of `upload` ran out: the service knows nothing of it any more.
    pub(crate) fn forgets(&self, upload: &str) {
        let mut inside = self.inside();
        inside.parts.remove(upload);
        inside.begun.remove(upload);
    }

    /// Its addresses lead to a host the add-on may not reach.
    pub(crate) fn is_foreign(&self) {
        self.inside().is_foreign = true;
    }

    fn until(&self, right: impl Fn(&Inside) -> bool) {
        drop(self.changed.wait_while(self.inside(), |inside| !right(inside)).expect(OWN));
    }

    fn address(&self, path: &str, inside: &Inside) -> String {
        let at = if inside.is_foreign { "http://127.0.0.2:9" } else { &self.at };
        format!("{at}/{path}?signature=hidden")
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
            let mut more;
            let mut status = "200 Fine";
            let body = if head.first()?.starts_with("PUT") {
                let mut body = vec![0; of("content-length")?.parse().ok()?];
                lines.0.read_exact(&mut body).ok()?;
                more = format!("etag: \"{}\"\r\n", Md5::of(&body));
                if !self.takes(id, body)? {
                    // Only a client that hangs up ends this.
                    let _hung_up = lines.0.read(&mut [0]);
                    self.inside().stalled -= 1;
                    self.changed.notify_all();
                    return None;
                }
                self.until(|inside| !inside.holds_parts);
                Vec::new()
            } else {
                let file = self.held(id)?;
                more = format!("etag: \"{}\"\r\n", etag_of(&self.inside(), id, &file));
                match of("range") {
                    None => file,
                    Some(range) => {
                        let (from, to) = range.strip_prefix("bytes=")?.split_once('-')?;
                        let (from, to): (usize, usize) = (from.parse().ok()?, to.parse().ok()?);
                        let end = file.len().min(to + 1);
                        status = "206 Partial";
                        let (last, all) = (end - 1, file.len());
                        more = format!("{more}content-range: bytes {from}-{last}/{all}\r\n");
                        file.get(from..end)?.to_vec()
                    }
                }
            };
            let len = body.len();
            write!(out, "HTTP/1.1 {status}\r\n{more}content-length: {len}\r\n\r\n").ok()?;
            out.write_all(&body).ok()?;
        }
    }

    /// Takes the part `path` names; whether the store says so.
    fn takes(&self, path: &str, body: Vec<u8>) -> Option<bool> {
        let (id, number) = path.split_once('/')?;
        let mut inside = self.inside();
        let is_silent = inside.stalls_from.is_some_and(|from| inside.puts >= from);
        inside.puts += 1;
        if is_silent {
            inside.stalled += 1;
        } else {
            let parts = inside.parts.entry(id.to_owned()).or_default();
            parts.insert(number.parse().ok()?, body);
        }
        self.changed.notify_all();
        Some(!is_silent)
    }

    #[expect(clippy::too_many_lines, reason = "one arm per call of `backspin.signs/1`")]
    fn answer(&self, method: &str, args: &Blob) -> Result<Vec<u8>, Fault> {
        fn only<T: DeserializeOwned>(args: &Blob) -> T {
            let (own,): (T,) = decode(&args.0).expect(OWN);
            own
        }
        let busy = || Fault { kind: FaultKind::Busy, text: "The service is busy".into() };
        let missing = || Fault { kind: FaultKind::Missing, text: "It is gone".into() };
        let len = |bytes: &[u8]| u64::try_from(bytes.len()).expect(OWN);
        let mut inside = self.inside();
        if inside.is_signed_out {
            let text = "`account` is not set yet".into();
            return Err(Fault { kind: FaultKind::NotSetUp, text });
        }
        Ok(match method {
            "ended" => encode(&Vec::<String>::new()),
            "begin" if inside.is_full => {
                return Err(Fault { kind: FaultKind::Full, text: "Your plan is full".into() });
            }
            "begin" => {
                let file: Begin = only(args);
                let parts = u32::try_from(file.bytes.div_ceil(file.part_bytes)).expect(OWN);
                inside.count += 1;
                let upload = format!("object-{:03}", inside.count);
                inside.begun.insert(upload.clone(), file);
                encode(&Begun { upload, parts })
            }
            "parts" => {
                let which: WhichParts = only(args);
                let file = inside.begun.get(&which.upload).ok_or_else(missing)?;
                let given = which.numbers.into_iter().map(|number| {
                    let before = u64::from(number - 1) * file.part_bytes;
                    let bytes = file.part_bytes.min(file.bytes - before);
                    let url = self.address(&format!("{}/{number}", which.upload), &inside);
                    PartAddress { number, bytes, url, holds: mins(10) }
                });
                encode(&given.collect::<Vec<_>>())
            }
            "held" => {
                let upload: String = only(args);
                inside.begun.get(&upload).ok_or_else(missing)?;
                let parts = inside.parts.get(&upload).into_iter().flatten();
                let held = parts.map(|(number, part)| HeldPart {
                    number: *number,
                    bytes: len(part),
                    etag: Md5::of(part).to_string(),
                });
                encode(&held.collect::<Vec<_>>())
            }
            "finish" => {
                let object: String = only(args);
                if let Some(parts) = inside.parts.remove(&object) {
                    let whole = parts.into_values().flatten().collect();
                    inside.held.insert(object.clone(), whole);
                }
                let held = inside.held.get(&object).ok_or_else(missing)?;
                let (bytes, etag) = (len(held), etag_of(&inside, &object, held));
                self.changed.notify_all();
                encode(&Stored { object, bytes, etag, ..Stored::default() })
            }
            "look" => {
                let object: String = only(args);
                let held = inside.held.get(&object).ok_or_else(missing)?;
                let (bytes, etag) = (len(held), etag_of(&inside, &object, held));
                encode(&Stored { object, bytes, etag, ..Stored::default() })
            }
            "read" => {
                let object: String = only(args);
                let held = inside.held.get(&object).ok_or_else(missing)?;
                let (url, holds) = (self.address(&object, &inside), mins(10));
                let etag = etag_of(&inside, &object, held);
                encode(&ReadAddress { url, bytes: len(held), etag, holds })
            }
            "reads" => {
                let objects: Vec<String> = only(args);
                let given = objects.into_iter().filter_map(|object| {
                    let (url, bytes) =
                        (self.address(&object, &inside), len(inside.held.get(&object)?));
                    let address = ReadAddress { url, bytes, ..ReadAddress::default() };
                    Some(ObjectAddress { object, address })
                });
                encode(&given.collect::<Vec<_>>())
            }
            "list" => {
                let listed = inside.held.iter().filter(|own| !inside.unlisted.contains(own.0));
                let stored = listed.map(|(object, held)| Stored {
                    object: object.clone(),
                    name: inside.begun[object].name.clone(),
                    bytes: len(held),
                    etag: etag_of(&inside, object, held),
                    at: 0,
                });
                encode(&stored.collect::<Vec<_>>())
            }
            "give_up" => {
                let upload: String = only(args);
                inside.begun.get(&upload).ok_or_else(missing)?;
                inside.parts.remove(&upload);
                encode(&())
            }
            "delete" => {
                inside.deletes += 1;
                self.changed.notify_all();
                if inside.is_busy {
                    return Err(busy());
                }
                inside.held.remove(&only::<String>(args)).ok_or_else(missing)?;
                self.changed.notify_all();
                encode(&())
            }
            "unshare" if inside.is_busy => return Err(busy()),
            "unshare" => {
                inside.unshared.push(decode(&args.0).expect(OWN));
                encode(&())
            }
            other => {
                let text = format!("nobody expected `{other}`");
                return Err(Fault { kind: FaultKind::Failed, text });
            }
        })
    }
}

impl Signs for Cloud {
    fn call(&self, method: &str, args: Blob, answer: SyncSender<Result<Blob, Fault>>) {
        if method == "list" {
            self.inside().lists += 1;
            self.changed.notify_all();
            self.until(|inside| !inside.holds_lists);
        }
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

/// As a store names an object of parts.
fn etag_of(inside: &Inside, object: &str, bytes: &[u8]) -> String {
    let size = inside.begun[object].part_bytes;
    let parts: Vec<_> = bytes.chunks(usize::try_from(size).expect(OWN)).map(Md5::of).collect();
    expected_etag(&parts, false)
}
