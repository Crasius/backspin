//! What the live check against the user's Backblaze B2 bucket shares: the keys and the
//! endpoint ([`Live`]), the lines it reports, its budget and its cleanup.
//!
//! # Where the bucket is
//! `BSP_B2_LIVE_ENDPOINT` when set; otherwise `b2_authorize_account` names the S3 endpoint
//! (`raw`). The region a request is signed for is the one in the endpoint's host name,
//! `s3.<region>.backblazeb2.com`. The bucket is `BSP_B2_LIVE_BUCKET`, or `backspin`.
//!
//! # Lines
//! Everything the check reports goes through [`Live::say`], which holds the line against both
//! keys in memory and withholds a line that has one; [`Live::secret_check`] ends every test
//! with whether one was withheld. A failed call is reported the same way ([`Live::hold`]) and
//! the panic that follows names only the step, so no assertion text carries an error's text.
//! The lines are written to stdout directly, so they reach the job's log with or without
//! `--nocapture`.
//!
//! # Budget (our own, for B2's free tier)
//! [`UP_BUDGET`], [`DOWN_BUDGET`] and [`CALL_BUDGET`] per process. A call that would pass one
//! panics before it is sent. A call on the target counts as one request; the connection test
//! is counted as its five.
//!
//! # Cleanup
//! B2 keeps the versions of an object, and a delete by name hides the newest without freeing
//! its bytes \[docs: S3-compatible API, Differences from AWS S3\]. [`Live::sweep`] lists every
//! version under a prefix and deletes each by its id, and aborts the unfinished uploads there.

pub mod keys;
pub mod raw;
pub mod rig;

use std::fmt::Display;
use std::hash::{BuildHasher as _, RandomState};
use std::io::Write as _;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::{Addressing, S3Provider, S3Target as S3Settings};
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::{
    ByteRange, ObjectPlan, Piece, PieceDone, Probe, Recorded, RemoteRef, RemoteStat, Resume,
    Session, Target, TargetError, TargetTraits, Unfinished,
};

use raw::{Account, Raw};

pub const ENDPOINT: &str = "BSP_B2_LIVE_ENDPOINT";
pub const BUCKET: &str = "BSP_B2_LIVE_BUCKET";
/// The folder of the bucket every run works under.
pub const ROOT: &str = "backspin-e2e";

/// Bytes a process uploads and downloads at most, and the calls it makes (module doc, Budget).
pub const UP_BUDGET: u64 = 300_000_000;
pub const DOWN_BUDGET: u64 = 200_000_000;
pub const CALL_BUDGET: u64 = 500;

static UP: AtomicU64 = AtomicU64::new(0);
static DOWN: AtomicU64 = AtomicU64::new(0);
static CALLS: AtomicU64 = AtomicU64::new(0);
static LINES: AtomicU32 = AtomicU32::new(0);
static WITHHELD: AtomicU32 = AtomicU32::new(0);

/// Books `up` and `down` bytes and `calls` requests; panics when a budget would be passed.
pub fn spend(up: u64, down: u64, calls: u64) {
    let up = UP.fetch_add(up, Ordering::SeqCst) + up;
    let down = DOWN.fetch_add(down, Ordering::SeqCst) + down;
    let calls = CALLS.fetch_add(calls, Ordering::SeqCst) + calls;
    assert!(
        up <= UP_BUDGET && down <= DOWN_BUDGET && calls <= CALL_BUDGET,
        "the live check's budget is spent: {up} B up, {down} B down, {calls} calls"
    );
}

/// What the process used so far.
pub fn usage() -> String {
    let megabytes = |bytes: &AtomicU64| bytes.load(Ordering::SeqCst) / 1_000_000;
    format!(
        "used by this process so far: {} MB up, {} MB down, {} calls",
        megabytes(&UP),
        megabytes(&DOWN),
        CALLS.load(Ordering::SeqCst)
    )
}

/// What a sweep found and removed (module doc, Cleanup).
#[derive(Debug, Default)]
pub struct Swept {
    pub versions: usize,
    pub markers: usize,
    pub bytes: u64,
    pub uploads: usize,
    /// What could not be removed, with the answer.
    pub stays: Vec<String>,
}

/// The user's bucket and the keys of this run (module doc).
pub struct Live {
    pub keys: S3Keys,
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    /// `None` when the endpoint came from the environment.
    pub account: Option<Account>,
    /// This process's folder under [`ROOT`].
    pub run: String,
}

static LIVE: OnceLock<Live> = OnceLock::new();

/// The bucket of the live check, set up at the first call.
pub fn live() -> &'static Live {
    LIVE.get_or_init(Live::set_up)
}

impl Live {
    fn set_up() -> Self {
        // Both failures are texts without a value (`keys`, `raw`).
        let keys =
            keys::load().map_err(|error| error.to_string()).expect("the key file gives the keys");
        let (endpoint, account) = if let Ok(endpoint) = std::env::var(ENDPOINT) {
            (endpoint, None)
        } else {
            let account = raw::authorize(&keys).expect("B2 names the key's S3 endpoint");
            (account.s3_api_url.clone(), Some(account))
        };
        let region = endpoint
            .strip_prefix("https://s3.")
            .and_then(|host| host.strip_suffix(".backblazeb2.com"))
            .unwrap_or_default()
            .to_owned();
        let bucket = std::env::var(BUCKET).unwrap_or_else(|_| "backspin".to_owned());
        // Random, so no two runs share a folder of the bucket.
        let run = format!("{:016x}", RandomState::new().hash_one(std::process::id()));
        Self { keys, endpoint, region, bucket, account, run }
    }

    /// The bucket's folder `prefix` with `addressing`, signed for `region`.
    pub fn place(&self, prefix: &str, addressing: Addressing, region: &str) -> S3Settings {
        S3Settings {
            provider: S3Provider::BackblazeB2,
            endpoint: self.endpoint.clone(),
            region: region.to_owned(),
            bucket: self.bucket.clone(),
            prefix: prefix.to_owned(),
            addressing,
        }
    }

    /// The folder `prefix` as a target: path addressing, the endpoint's region.
    pub fn target(&self, prefix: &str, stores_crc64nvme: bool) -> S3Target {
        let place = self.place(prefix, Addressing::Path, &self.region);
        self.hold("setting up the target", S3Target::new(&place, &self.keys, stores_crc64nvme))
    }

    pub fn raw(&self) -> Raw {
        Raw::new(&self.place("", Addressing::Path, &self.region), &self.keys)
    }

    fn has_key(&self, text: &str) -> bool {
        [self.keys.access_key_id(), self.keys.secret_key()].iter().any(|key| text.contains(key))
    }

    /// Reports one line (module doc, Lines).
    pub fn say(&self, line: impl AsRef<str>) {
        let mut line = line.as_ref();
        if self.has_key(line) {
            WITHHELD.fetch_add(1, Ordering::SeqCst);
            line = "[a line that held a key was withheld]";
        }
        LINES.fetch_add(1, Ordering::SeqCst);
        writeln!(std::io::stdout().lock(), "b2: {line}").expect("stdout takes a line");
    }

    /// The value of a call that must pass; its failure is reported as a line.
    pub fn hold<T, E: Display>(&self, step: &str, result: Result<T, E>) -> T {
        self.seen(step, result).expect("a step of the live check failed; the line above says how")
    }

    /// Reports a call that may fail: the value, or the failure as a finding.
    pub fn seen<T, E: Display>(&self, step: &str, result: Result<T, E>) -> Option<T> {
        result.inspect_err(|error| self.say(format!("{step}: FAILED: {error}"))).ok()
    }

    /// Ends a test: whether a reported line held a key, and what the process used.
    pub fn secret_check(&self) {
        let withheld = WITHHELD.load(Ordering::SeqCst);
        let lines = LINES.load(Ordering::SeqCst);
        let verdict = if withheld == 0 { "pass" } else { "FAIL" };
        self.say(format!("secret check over {lines} reported lines: {verdict}; {}", usage()));
        assert_eq!(withheld, 0, "a reported line held a key");
    }

    /// Removes every version and every unfinished upload under `prefix` (module doc, Cleanup).
    pub fn sweep(&self, prefix: &str) -> Swept {
        let mut swept = Swept::default();
        let raw = self.raw();
        let folder = format!("{prefix}/");
        match raw.versions(&folder) {
            Ok(versions) => {
                for version in versions {
                    swept.versions += usize::from(!version.marker);
                    swept.markers += usize::from(version.marker);
                    swept.bytes += version.size;
                    let reply = raw.delete_version(&version.key, &version.id);
                    if !reply.ok() {
                        swept.stays.push(format!("{} ({})", version.key, reply.outcome()));
                    }
                }
            }
            Err(error) => swept.stays.push(error),
        }
        let target = self.target(prefix, false);
        spend(0, 0, 1);
        match target.unfinished(None) {
            Ok(uploads) => {
                for upload in uploads {
                    swept.uploads += 1;
                    spend(0, 0, 1);
                    if let Err(error) = target.abort(&upload.session) {
                        swept.stays.push(format!(
                            "unfinished upload of {}: {error}",
                            upload.session.object
                        ));
                    }
                }
            }
            Err(error) => swept.stays.push(format!("unfinished uploads: {error}")),
        }
        swept
    }
}

/// The target with its calls booked against the budget. It may end the process when a send
/// begins, as a kill between two parts does.
pub struct Metered<'a> {
    inner: &'a S3Target,
    pub sends: AtomicU32,
    die_at: Option<u32>,
}

impl<'a> Metered<'a> {
    pub fn new(inner: &'a S3Target) -> Self {
        Self { inner, sends: AtomicU32::new(0), die_at: None }
    }

    pub fn dying_at(inner: &'a S3Target, send: u32) -> Self {
        Self { inner, sends: AtomicU32::new(0), die_at: Some(send) }
    }
}

impl Target for Metered<'_> {
    fn traits(&self) -> TargetTraits {
        self.inner.traits()
    }
    fn check(&self) -> Result<Probe, TargetError> {
        spend(0, 0, 5);
        self.inner.check()
    }
    fn begin(&self, object: &ObjectPlan, resume: Option<&Resume>) -> Result<Session, TargetError> {
        spend(0, 0, u64::from(resume.is_some() || !object.is_single()));
        self.inner.begin(object, resume)
    }
    fn send(&self, session: &Session, piece: Piece<'_>) -> Result<PieceDone, TargetError> {
        let send = self.sends.fetch_add(1, Ordering::SeqCst) + 1;
        if self.die_at == Some(send) {
            std::process::abort();
        }
        spend(piece.len, 0, 1);
        self.inner.send(session, piece)
    }
    fn finish(
        &self,
        session: &Session,
        pieces: &[PieceDone],
        crc64nvme: Option<u64>,
    ) -> Result<RemoteRef, TargetError> {
        spend(0, 0, u64::from(session.upload_id.is_some()));
        self.inner.finish(session, pieces, crc64nvme)
    }
    fn abort(&self, session: &Session) -> Result<(), TargetError> {
        spend(0, 0, u64::from(session.upload_id.is_some()));
        self.inner.abort(session)
    }
    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Unfinished>, TargetError> {
        spend(0, 0, 1);
        self.inner.unfinished(object)
    }
    fn stat(&self, remote: &RemoteRef) -> Result<RemoteStat, TargetError> {
        spend(0, 0, 1);
        self.inner.stat(remote)
    }
    fn read(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut [u8],
    ) -> Result<usize, TargetError> {
        let wanted = range.len.min(u64::try_from(into.len()).unwrap_or(u64::MAX));
        spend(0, wanted, 1);
        self.inner.read(remote, range, into)
    }
    fn delete(&self, own: &Recorded) -> Result<(), TargetError> {
        spend(0, 0, 1);
        self.inner.delete(own)
    }
    fn free_name(&self, name: &str) -> Result<String, TargetError> {
        self.inner.free_name(name)
    }
    fn is_once(&self, object: &str) -> bool {
        self.inner.is_once(object)
    }
    fn may_go_on(&self, object: &str) -> bool {
        self.inner.may_go_on(object)
    }
    fn hang_up(&self) {
        self.inner.hang_up();
    }
}
