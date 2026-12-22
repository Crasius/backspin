//! The signed addresses the service hands out, each kept as long as it may be used: those of the
//! running upload's parts ([`Parts`]) and those of the objects that are read ([`Reads`]).
//!
//! An address is a secret for as long as it holds, so it is never in a log line or an error, and
//! these types have no `Debug`. It is taken only when it points at a host of the manifest
//! (`crate::hosts`). How long it holds is counted on this PC's own clock from the moment it came
//! ([`PART_HOLDS`], [`READ_HOLDS`]), so a wrong wall clock changes nothing.
//!
//! **Bounds.** The parts are those of one upload, at most [`BATCH`] addresses. [`Reads`] holds at
//! most [`KEPT`] objects; at idle it holds what the last streams left, until the next one asks.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bsp_cloud::target::{Problem, TargetError};
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use serde_json::json;

use crate::service::answers::{PartAddress, PartAddresses, ReadAddress};
use crate::service::{Api, Ask};

/// How long a part's address is used (our own; the service signs it for an hour at most).
const PART_HOLDS: TimeSpan = TimeSpan::from_secs(50 * 60);
/// How long a read address is used (our own; the service signs it for 15 minutes).
const READ_HOLDS: TimeSpan = TimeSpan::from_secs(14 * 60);
/// Part addresses asked for at once (our own; the service gives up to 1000).
const BATCH: u32 = 64;
/// Objects whose read address is kept (our own).
const KEPT: usize = 64;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `url` when it points at a host of the manifest.
fn checked(api: &Api, url: &str) -> Result<(), TargetError> {
    if api.tokens().hosts().may_fetch(url) {
        return Ok(());
    }
    let what = "the service named an address that is not Backspin Cloud's";
    Err(TargetError::new(Problem::BadSetup, what))
}

/// The upload whose parts go.
struct Open {
    upload: String,
    count: u32,
    until: Timestamp,
    addresses: BTreeMap<u32, PartAddress>,
}

/// The part addresses of the running upload (module doc).
pub(super) struct Parts {
    clock: Arc<dyn Clock>,
    open: Mutex<Option<Open>>,
}

impl Parts {
    pub(super) fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock, open: Mutex::new(None) }
    }

    /// `upload` with `count` parts goes from now on.
    pub(super) fn open(&self, upload: &str, count: u32) {
        let (until, addresses) = (self.clock.now(), BTreeMap::new());
        *lock(&self.open) = Some(Open { upload: upload.to_owned(), count, until, addresses });
    }

    /// The addresses at hand ran out before their time.
    pub(super) fn forget(&self) {
        if let Some(open) = &mut *lock(&self.open) {
            open.addresses.clear();
        }
    }

    /// The address of part `number` of `upload`: one at hand, or the first of a new batch. The
    /// parts that go side by side wait for one batch together.
    pub(super) fn address(
        &self,
        api: &Api,
        upload: &str,
        number: u32,
    ) -> Result<PartAddress, TargetError> {
        let mut held = lock(&self.open);
        let gone = || TargetError::new(Problem::Missing, "the upload is not open any more");
        let open = held.as_mut().filter(|open| open.upload == upload).ok_or_else(gone)?;
        let now = self.clock.now();
        if now >= open.until {
            open.addresses.clear();
        }
        if let Some(address) = open.addresses.get(&number) {
            return Ok(address.clone());
        }
        let last = number.saturating_add(BATCH - 1).min(open.count.max(number));
        let numbers: Vec<u32> = (number..=last).collect();
        let path = format!("/api/v1/storage/uploads/{upload}/part-urls");
        let ask = Ask::new("Asking where the parts go", "POST", path)
            .with(json!({ "partNumbers": numbers }));
        let answer: PartAddresses = api.ask(&ask)?;
        for part in &answer.parts {
            checked(api, &part.url)?;
        }
        open.until = now + PART_HOLDS;
        open.addresses = answer.parts.into_iter().map(|part| (part.part_number, part)).collect();
        open.addresses.get(&number).cloned().ok_or_else(|| {
            TargetError::new(Problem::Busy, "the service left out the address of a part")
        })
    }
}

/// One object's address and until when it is used. Its lock is held while a new one is asked for,
/// so the reads of a stream that run side by side ask once.
#[derive(Default)]
struct Slot(Mutex<Option<(ReadAddress, Timestamp)>>);

/// The read addresses of the objects that play (module doc), shared by every stream.
pub(crate) struct Reads {
    clock: Arc<dyn Clock>,
    slots: Mutex<HashMap<String, Arc<Slot>>>,
}

impl Reads {
    pub(crate) fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock, slots: Mutex::new(HashMap::new()) }
    }

    fn slot(&self, object: &str) -> Arc<Slot> {
        let mut slots = lock(&self.slots);
        if slots.len() >= KEPT && !slots.contains_key(object) {
            // A stream whose address goes asks for a new one.
            slots.clear();
        }
        Arc::clone(slots.entry(object.to_owned()).or_default())
    }

    /// The address of `object`: the one at hand while it holds, or a new one.
    pub(super) fn address(&self, api: &Api, object: &str) -> Result<ReadAddress, TargetError> {
        let slot = self.slot(object);
        let mut held = lock(&slot.0);
        if let Some((address, until)) = &*held
            && self.clock.now() < *until
        {
            return Ok(address.clone());
        }
        self.fill(api, object, &mut held)
    }

    /// A new address of `object`, with what the service says of the object now.
    pub(super) fn ask(&self, api: &Api, object: &str) -> Result<ReadAddress, TargetError> {
        self.fill(api, object, &mut lock(&self.slot(object).0))
    }

    fn fill(
        &self,
        api: &Api,
        object: &str,
        held: &mut Option<(ReadAddress, Timestamp)>,
    ) -> Result<ReadAddress, TargetError> {
        let until = self.clock.now() + READ_HOLDS;
        let path = format!("/api/v1/storage/objects/{object}/read-url");
        let address: ReadAddress = api.ask(&Ask::new("Asking for the clip", "GET", path))?;
        checked(api, &address.url)?;
        *held = Some((address.clone(), until));
        Ok(address)
    }

    /// The address of `object` does not hold any more.
    pub(super) fn forget(&self, object: &str) {
        lock(&self.slots).remove(object);
    }
}
