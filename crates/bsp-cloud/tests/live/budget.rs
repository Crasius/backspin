//! What the whole live check may use, over all the programs it starts: [`UP`], [`DOWN`] and [`CALLS`] (our own;
//! the bucket is the user's).
//!
//! **Every request counts where it leaves.** Each agent of the check, the targets' ([`lines`]) and the raw
//! requests' ([`agent`]), books a request before it goes. So one that is tried again counts again, and so
//! does what a removal takes. What goes up is the length of the body, what comes down the range that is asked
//! for, or the length of an answer without one.
//!
//! **One sum.** A request is a line in the file that [`LEDGER`] names, and before one goes all lines are added
//! up. The programs run one after another.
//!
//! **Nothing goes past it.** A request that would ends the program at once: a panic would end one thread, and
//! those of the product go on. [`KEPT`] calls are only for removals ([`removing`]), so the last program can
//! still take away what such an end left in the bucket.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bsp_cloud::http::connection::{Dial, Trust};
use bsp_cloud::http::{ANSWER, CONNECT, Ipv4First, KEPT_FOR, Lines, PER_IO, RESOLVE};
use bsp_cloud::limit::Limits;
use ureq::http::{HeaderMap, Method, Request, Response};
use ureq::middleware::MiddlewareNext;
use ureq::{Agent, Body, Error, SendBody};

/// The variable with the path of the file every request is a line in.
pub const LEDGER: &str = "BSP_B2_LIVE_LEDGER";
const UP: u64 = 300_000_000;
const DOWN: u64 = 200_000_000;
const CALLS: u64 = 500;
/// The calls that only a removal takes.
const KEPT: u64 = 60;
/// Connections of a target at most.
const AT_ONCE: usize = 32;
/// How a program ends that would go past the budget.
const SPENT: i32 = 3;

static TURN: Mutex<()> = Mutex::new(());
static REMOVES: AtomicBool = AtomicBool::new(false);

/// What the check used so far.
#[derive(Default)]
pub struct Used {
    pub up: u64,
    pub down: u64,
    pub calls: u64,
}

pub fn used() -> Used {
    let text = fs::read_to_string(ledger()).unwrap_or_default();
    text.lines().fold(Used::default(), |all, line| {
        let mut own = line.split(' ').map(|own| own.parse().unwrap_or(0));
        let mut more = |before: u64| before + own.next().unwrap_or(0);
        Used { up: more(all.up), down: more(all.down), calls: more(all.calls) }
    })
}

fn ledger() -> PathBuf {
    std::env::var_os(LEDGER)
        .expect("BSP_B2_LIVE_LEDGER names the file the calls are counted in")
        .into()
}

/// Runs `does`, whose calls may take what is kept for removals.
pub fn removing<T>(does: impl FnOnce() -> T) -> T {
    let before = REMOVES.swap(true, Ordering::SeqCst);
    let done = does();
    REMOVES.store(before, Ordering::SeqCst);
    done
}

/// Books what goes next, or ends the program (module doc).
fn book(up: u64, down: u64, calls: u64) {
    let _turn = TURN.lock().expect("nothing panics in a turn");
    let before = used();
    let most = if REMOVES.load(Ordering::SeqCst) { CALLS } else { CALLS - KEPT };
    if before.up + up > UP || before.down + down > DOWN || before.calls + calls > most {
        let Used { up, down, calls } = before;
        let said = format!("b2: the budget is SPENT: {up} B up, {down} B down, {calls} calls\n");
        // The program ends either way.
        let _heard = std::io::stdout().lock().write_all(said.as_bytes());
        std::process::exit(SPENT);
    }
    let file = OpenOptions::new().create(true).append(true).open(ledger());
    let line = format!("{up} {down} {calls}\n");
    file.and_then(|mut file| file.write_all(line.as_bytes())).expect("the ledger takes a line");
}

/// The connections of a target of the check. `https_only` but on this PC's loopback, where it is tried out.
pub fn lines(https_only: bool) -> Lines {
    Lines::made(move || agent(https_only), AT_ONCE)
}

/// An agent set up as the product's, whose requests are counted (module doc).
pub fn agent(https_only: bool) -> Agent {
    let config = Agent::config_builder()
        .http_status_as_error(false)
        .https_only(https_only)
        .proxy(None)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent("Backspin")
        .timeout_resolve(Some(RESOLVE))
        .timeout_connect(Some(CONNECT))
        .timeout_recv_response(Some(ANSWER))
        .timeout_send_body(Some(PER_IO + Duration::from_secs(90)))
        .max_idle_age(KEPT_FOR)
        .middleware(counts)
        .build();
    Agent::with_parts(config, Dial::new(Trust::Windows, &Limits::default()), <Ipv4First>::default())
}

fn counts(
    request: Request<SendBody<'_>>,
    next: MiddlewareNext<'_>,
) -> Result<Response<Body>, Error> {
    let range = range_of(request.headers()).filter(|_| request.method() == Method::GET);
    let is_open = request.method() == Method::GET && range.is_none();
    book(length_of(request.headers()), range.unwrap_or(0), 1);
    let answer = next.handle(request)?;
    if is_open {
        book(0, length_of(answer.headers()), 0);
    }
    Ok(answer)
}

fn length_of(headers: &HeaderMap) -> u64 {
    let own = headers.get("content-length").and_then(|own| own.to_str().ok());
    own.and_then(|own| own.parse().ok()).unwrap_or(0)
}

/// How many bytes a `Range` asks for.
fn range_of(headers: &HeaderMap) -> Option<u64> {
    let own = headers.get("range")?.to_str().ok()?.strip_prefix("bytes=")?;
    let (first, last) = own.split_once('-')?;
    Some(last.parse::<u64>().ok()? + 1 - first.parse::<u64>().ok()?)
}
