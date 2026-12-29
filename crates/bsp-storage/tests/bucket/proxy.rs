//! A loopback proxy in front of the local S3 server (`e2e.rs`): it counts what the
//! storage sends past it, and it holds the requests the test names: it reads them and answers
//! nothing, so an upload stays in flight until the storage hangs up. A test waits on each count.

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

/// What a [`Proxy`] counted: the connections opened, those still open, the bytes towards the
/// server and the first line of each request, held or passed on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) opened: u32,
    pub(crate) open: i32,
    pub(crate) sent: u64,
    pub(crate) held: Vec<String>,
    pub(crate) passed: Vec<String>,
}

/// Which requests a [`Proxy`] holds, by their first line.
type Holds = Arc<Mutex<Option<fn(&str) -> bool>>>;

/// The counts and their change, which a test waits on.
#[derive(Default)]
struct Counted {
    counts: Mutex<Counts>,
    changed: Condvar,
}

impl Counted {
    fn change(&self, change: impl FnOnce(&mut Counts)) {
        change(&mut self.counts.lock().unwrap_or_else(PoisonError::into_inner));
        self.changed.notify_all();
    }

    fn now(&self) -> Counts {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// The proxy (module doc).
pub(crate) struct Proxy {
    pub(crate) endpoint: String,
    counted: Arc<Counted>,
    holds: Holds,
}

impl Proxy {
    /// In front of `server`, holding the requests whose first line `holds` names.
    pub(crate) fn to(server: &str, holds: fn(&str) -> bool) -> Self {
        let port: u16 = server
            .trim_end_matches('/')
            .rsplit(':')
            .next()
            .and_then(|port| port.parse().ok())
            .expect("the server's endpoint names its port");
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a loopback port");
        let endpoint = format!("http://127.0.0.1:{}", listener.local_addr().expect("bound").port());
        let counted = Arc::new(Counted::default());
        let counts = Arc::clone(&counted);
        let holds: Holds = Arc::new(Mutex::new(Some(holds)));
        let held = Arc::clone(&holds);
        std::thread::spawn(move || {
            for client in listener.incoming().filter_map(Result::ok) {
                counts.change(|counts| counts.opened += 1);
                let Ok(upstream) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)) else {
                    continue;
                };
                counts.change(|counts| counts.open += 1);
                let ends = Arc::new(AtomicU32::new(0));
                for (from, to, holds) in [
                    (client.try_clone(), upstream.try_clone(), Some(Arc::clone(&held))),
                    (upstream.try_clone(), client.try_clone(), None),
                ] {
                    let (Ok(from), Ok(to)) = (from, to) else { continue };
                    let (ends, counts) = (Arc::clone(&ends), Arc::clone(&counts));
                    std::thread::spawn(move || pump(from, to, holds.as_ref(), &ends, &counts));
                }
            }
        });
        Self { endpoint, counted, holds }
    }

    /// From here on every request passes; a held one stays held until the storage hangs up.
    pub(crate) fn let_go(&self) {
        *self.holds.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    pub(crate) fn now(&self) -> Counts {
        self.counted.now()
    }

    /// Blocks until `wanted` holds for the counts.
    pub(crate) fn until(&self, wanted: impl Fn(&Counts) -> bool) {
        let counted = &self.counted;
        let held = counted.counts.lock().unwrap_or_else(PoisonError::into_inner);
        let held = counted.changed.wait_while(held, |now| !wanted(now));
        drop(held.unwrap_or_else(PoisonError::into_inner));
    }
}

/// The first line of the request that starts with `bytes`; `None` for more of a body.
fn request(bytes: &[u8]) -> Option<String> {
    let line = bytes.split(|byte| *byte == b'\r').next()?;
    let line = str::from_utf8(line).ok()?;
    line.ends_with(" HTTP/1.1").then(|| line.to_owned())
}

/// Copies `from` to `to` until either side ends, then closes both. Towards the server it knows
/// the requests it holds: it reads such a request and passes nothing of it on. The second of a
/// connection's two pumps to end counts it closed.
fn pump(
    mut from: TcpStream,
    mut to: TcpStream,
    holds: Option<&Holds>,
    ends: &AtomicU32,
    counted: &Counted,
) {
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut held = false;
    while let Ok(read @ 1..) = from.read(&mut buffer) {
        if let Some(holds) = holds
            && let Some(line) = request(&buffer[..read])
        {
            let holds = *holds.lock().unwrap_or_else(PoisonError::into_inner);
            held |= holds.is_some_and(|holds| holds(&line));
            counted.change(|counts| {
                let lines = if held { &mut counts.held } else { &mut counts.passed };
                lines.push(line);
            });
        }
        if held {
            continue;
        }
        if to.write_all(&buffer[..read]).is_err() {
            break;
        }
        if holds.is_some() {
            counted.change(|counts| counts.sent += read as u64);
        }
    }
    let _closed = from.shutdown(Shutdown::Both);
    let _closed = to.shutdown(Shutdown::Both);
    if ends.fetch_add(1, Ordering::SeqCst) == 1 {
        counted.change(|counts| counts.open -= 1);
    }
}
