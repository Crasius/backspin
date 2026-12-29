//! Backspin Cloud as a target of the transfers (`bsp_cloud::target::Target`): the service makes
//! the calls that control an upload and signs the addresses, and the bytes go straight between
//! this PC and the store.
//!
//! # An upload
//! Every object is an upload in parts, also a picture of one part. The service names it: the
//! upload's id is the object's id once it is finished, and that id is what a sidecar records
//! (`bsp_cloud::CloudCopy::object`, `beside`).
//! - `begin` reserves the space. A part is at least [`LEAST_PART`], the service's own bound.
//! - `send` puts one part to its signed address with exactly its length and its MD5, and no other
//!   header of the store's (`addresses`).
//! - `finish` has the service complete the upload from the store's own list.
//!
//! **A reservation lasts 72 hours.** An upload the service gave up by then, and one whose parts it
//! cannot list, is asked for its completion once, because the last run may have asked and never
//! heard; else it is cleared and the clip starts over ([`Problem::Missing`]).
//!
//! # Ended uploads
//! An upload whose time ran out holds space until it is cleared. [`sweep`] clears them at the
//! add-on's start and `begin` when an object does not fit, before it asks once more
//! ([`clear_ended`]): one after the other, each `503` or `429` waited out once and the rest left
//! for the next time. An upload whose journal holds every part is completed instead. One that has
//! not ended is never touched: it may be another PC's, or its own journal resumes it.
//!
//! Several uploads that do not fit at once clear one after the other ([`Ways::clearing`]): two that
//! ask for the completion of the same ended upload would take the second's answer, that it is not
//! there any more, for an object to give up.
//!
//! # Full or held
//! An object that does not fit even without the ended uploads that are still there finds the
//! storage **full**. Otherwise the space is only **held** by them, and the user is not asked to
//! delete clips or to buy more ([`News::NoRoom`]).
//!
//! # The speed test
//! It is an upload like any other that is given up instead of finished, so no object comes of it and
//! its space is free again (`speed_test`).
//!
//! # Reading
//! An object is read in ranges at an address the service signs for 15 minutes; the address is kept
//! until shortly before that (`addresses`), because the service counts and limits them.

pub(crate) mod addresses;
mod speed_test;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bsp_cloud::TargetId;
use bsp_cloud::http::{Line, read_into, retry_after, transport_error};
use bsp_cloud::journal::{self, Journal};
use bsp_cloud::measure;
use bsp_cloud::target::{
    ByteRange, HeldPiece, ObjectPlan, Piece, PieceDone, Probe, Problem, RemoteRef, RemoteStat,
    Resume, Session, Target, TargetError, TargetTraits,
};
use bsp_cloud::verify::bare_etag;
use bsp_cloud::wait::{StopSignal, Timing, Wait as _};
use bsp_i18n::{Text, kept, text};
use bsp_model::time::{Clock, TimeSpan, WallTime};
use bsp_model::units::ByteSize;
use serde_json::json;
use ureq::SendBody;
use ureq::http::{Request, Response, StatusCode};

use self::addresses::{Parts, Reads, checked};
use crate::restore::Known;
use crate::service::answers::{
    Begun, HeldParts, ObjectAddress, ObjectAddresses, Stored, StoredPage, Unfinished,
    UnfinishedList, counted,
};
use crate::service::tokens::Tokens;
use crate::service::{Api, Ask, News, NoRoom, Refused, Tell, Why, id_of};
use crate::settings::account_id;

/// The smallest part the service takes, but for an upload's last.
const LEAST_PART: u64 = 5 * 1024 * 1024;
/// The largest object the service gives out as one of many.
pub(crate) const LARGEST_SMALL: u64 = 1024 * 1024;
/// The longest a clearing waits for a store that is busy (our own; the service asks for 30 s).
const LONGEST_PAUSE: TimeSpan = TimeSpan::from_secs(60);

/// What a clip that does not fit says.
pub(crate) const FULL: Text = text!("space.full");
pub(crate) const HELD: Text = text!("space.held");

/// What the targets of one program share: the sign-in, the read addresses, the way for news.
#[derive(Clone)]
pub(crate) struct Ways {
    pub(crate) tokens: Arc<Tokens>,
    pub(crate) reads: Arc<Reads>,
    pub(crate) clock: Arc<dyn Clock>,
    /// How the waits follow `clock`.
    pub(crate) timing: Timing,
    /// The journals of the uploads on their way (`bsp_addon_kit::copies::Files`).
    pub(crate) journals: PathBuf,
    /// Names the speed test's upload while there is one (`speed_test`).
    pub(crate) speed_test: PathBuf,
    /// Held while ended uploads are cleared (module doc, Ended uploads).
    pub(crate) clearing: Arc<Mutex<()>>,
    /// The clips this PC has known (`crate::restore`); an upload that ends here is one, and each
    /// that begins is noted.
    pub(crate) known: Arc<Known>,
    pub(crate) tell: Tell,
}

/// Backspin Cloud for one job or one stream (module doc): hanging it up ends its calls alone.
pub(crate) struct CloudTarget {
    ways: Ways,
    api: Api,
    /// The line to the store.
    store: Line,
    parts: Parts,
    /// The object the last `finish` made, for the look at it that follows.
    finished: Mutex<Option<Stored>>,
    /// The last upload whose completion was asked for here: giving it up takes its object too,
    /// should the store have made it.
    asked: Mutex<Option<String>>,
    /// Ends the waits of a clearing.
    stop: StopSignal,
}

impl CloudTarget {
    pub(crate) fn new(ways: Ways) -> Self {
        Self {
            api: Api::new(Arc::clone(&ways.tokens)),
            store: Line::new(ways.tokens.hosts().https_only(), ways.tokens.hosts().timeouts()),
            parts: Parts::new(Arc::clone(&ways.clock)),
            finished: Mutex::new(None),
            asked: Mutex::new(None),
            stop: StopSignal::on(ways.timing.clone()),
            ways,
        }
    }

    /// The account the calls are made for, as its copies are recorded (`crate::settings`).
    pub(crate) fn account(&self) -> Result<TargetId, TargetError> {
        Ok(account_id(&self.api.account()?.email))
    }

    /// Every stored object of the account.
    pub(crate) fn objects(&self) -> Result<Vec<Stored>, TargetError> {
        let mut all = Vec::new();
        let mut path = "/api/v1/storage/objects".to_owned();
        loop {
            let page: StoredPage = self.api.ask(&Ask::new(text!("call.list"), "GET", &*path))?;
            all.extend(page.objects);
            let Some(next) = page.next else { return Ok(all) };
            path = format!("/api/v1/storage/objects?after={}", id_of(&next)?);
        }
    }

    /// Where each of the small objects `ids` is read from, by its id; one that is not there, or is
    /// larger than the service gives out this way, is left out.
    pub(crate) fn addresses(
        &self,
        ids: &[String],
    ) -> Result<HashMap<String, ObjectAddress>, TargetError> {
        let ask = Ask::new(text!("call.ask"), "POST", "/api/v1/storage/read-urls");
        let answer: ObjectAddresses = self.api.ask(&ask.with(json!({ "ids": ids })))?;
        for object in &answer.objects {
            checked(&self.api, &object.url)?;
        }
        Ok(answer.objects.into_iter().map(|object| (object.id.clone(), object)).collect())
    }

    /// The bytes of the small object at `address`.
    pub(crate) fn fetch(&self, address: &ObjectAddress) -> Result<Vec<u8>, TargetError> {
        const WHAT: Text = text!("call.read");
        let answer = self.store(WHAT, Request::get(&address.url), SendBody::none());
        let answer = answer.map_err(|(_status, error)| error)?;
        let size = usize::try_from(address.size.min(LARGEST_SMALL)).unwrap_or(0);
        // One more than it holds: the read meets the end, and the connection serves the next.
        let mut bytes = vec![0; size + 1];
        let read = read_into(WHAT, answer.into_body(), &mut bytes)?;
        bytes.truncate(read);
        Ok(bytes)
    }

    fn start(&self, object: &ObjectPlan) -> Result<Begun, Refused> {
        self.api.ask(&Ask::new(text!("call.start"), "POST", "/api/v1/storage/uploads").with(
            json!({
                "name": object.name,
                "size": object.size.as_bytes(),
                "partSize": object.part_size.as_bytes().max(LEAST_PART),
            }),
        ))
    }

    fn complete(&self, upload: &str) -> Result<Stored, Refused> {
        let path = format!("/api/v1/storage/uploads/{upload}/complete");
        let stored: Stored = self.api.ask(&Ask::new(text!("call.finish"), "POST", path))?;
        self.ways.known.uploaded(&stored.id);
        *lock(&self.finished) = Some(stored.clone());
        Ok(stored)
    }

    /// The uploads whose time ran out.
    fn ended(&self) -> Result<Vec<Unfinished>, TargetError> {
        let ask = Ask::new(text!("call.unfinished"), "GET", "/api/v1/storage/uploads");
        let list: UnfinishedList = self.api.ask(&ask)?;
        Ok(list.uploads.into_iter().filter(|upload| upload.ended).collect())
    }

    /// An object that did not fit (module doc, Ended uploads; Full or held).
    fn start_after_clearing(&self, object: &ObjectPlan) -> Result<Begun, TargetError> {
        {
            let _one_at_a_time = lock(&self.ways.clearing);
            clear_ended(self, &self.ways.journals)?;
        }
        let refused = match self.start(object) {
            Ok(begun) => return Ok(begun),
            Err(refused) => refused,
        };
        let Why::NoSpace { used, limit } = refused.why else { return Err(refused.error) };
        let held: u64 = self.ended()?.iter().map(|upload| counted(upload.size)).sum();
        let needs = counted(object.size.as_bytes());
        let is_held = used.saturating_sub(held).saturating_add(needs) <= limit;
        (self.ways.tell)(News::NoRoom(NoRoom { needs, is_held }));
        let words = if is_held { HELD } else { FULL };
        Err(TargetError::new(Problem::Full, words))
    }

    /// The upload `resume` names, which the service gave up (module doc, A reservation).
    fn given_up(&self, upload: &str, refused: Refused) -> TargetError {
        if self.complete(upload).is_ok() {
            return TargetError::new(Problem::Missing, text!("why.finished_before"));
        }
        if refused.why != Why::Missing
            && let Err(error) = self.clear(upload)
        {
            tracing::debug!("An upload that was given up stays for the next clearing: {error}");
        }
        TargetError::new(Problem::Missing, refused.error.what)
    }

    /// Clears an unfinished upload; a store that is busy is waited out once (module doc).
    fn clear(&self, upload: &str) -> Result<(), TargetError> {
        let path = format!("/api/v1/storage/uploads/{upload}");
        let ask = Ask::new(text!("call.clear"), "DELETE", path);
        let busy = match self.api.ask(&ask) {
            Err(refused) if refused.error.is(Problem::Busy) => refused.error,
            cleared => return cleared.map_err(TargetError::from),
        };
        let pause = busy.retry_after.unwrap_or(TimeSpan::from_secs(1)).min(LONGEST_PAUSE);
        if self.stop.wait(self.ways.clock.now(), pause) {
            return Err(TargetError::new(Problem::Stopped, text!("why.stopped")));
        }
        self.api.ask(&ask).map_err(TargetError::from)
    }

    fn remove(&self, object: &str) -> Result<(), TargetError> {
        self.ways.reads.forget(object);
        self.api.delete_object(object).map_err(TargetError::from)
    }

    /// Sends `request` to the store with `body`; an answer of 300 or above is the failure it
    /// names, with its status.
    fn store(
        &self,
        what: Text,
        request: ureq::http::request::Builder,
        body: SendBody<'_>,
    ) -> Result<Response<ureq::Body>, (u16, TargetError)> {
        let request = request.body(body).map_err(|_error| {
            (0, TargetError::of_call(Problem::BadSetup, what, text!("why.no_call")))
        })?;
        let answer = self.store.agent().run(request);
        let answer = answer.map_err(|error| (0, transport_error(what, &error)))?;
        let status = answer.status();
        if status.is_success() {
            return Ok(answer);
        }
        let (problem, words) = match status.as_u16() {
            400 => (Problem::Damaged, text!("why.bytes_not_taken")),
            // The address ran out, 401 or 403 by the store; the caller asks for a new one.
            401 | 403 => (Problem::Busy, text!("why.address_not_taken")),
            404 => (Problem::Missing, text!("why.missing")),
            412 => (Problem::Replaced, text!("why.replaced")),
            416 => (Problem::PastEnd, text!("why.ends_before")),
            408 | 429 | 500.. => (Problem::Busy, text!("why.store_busy")),
            _ => (Problem::Rejected, text!("why.store_refused")),
        };
        let answered = kept!("why.answered", what, why = words, status = status.as_u16());
        let mut error = TargetError::new(problem, answered);
        let wait = answer.headers().get("retry-after").and_then(|value| value.to_str().ok());
        error.retry_after = retry_after(wait);
        Err((status.as_u16(), error))
    }
}

impl Target for CloudTarget {
    fn traits(&self) -> TargetTraits {
        TargetTraits {
            reads_ranges: true,
            proves_copy: true,
            keeps_bytes: true,
            resumes: true,
            needs_sign_in: true,
            daily_count: false,
        }
    }

    fn check(&self) -> Result<Probe, TargetError> {
        self.api.storage()?;
        Ok(Probe { can_delete: true, stores_crc64nvme: false })
    }

    fn begin(&self, object: &ObjectPlan, resume: Option<&Resume>) -> Result<Session, TargetError> {
        let (upload, count, held) = if let Some(resume) = resume {
            let upload = id_of(&resume.upload_id)?;
            let path = format!("/api/v1/storage/uploads/{upload}/parts");
            let list = match self.api.ask(&Ask::new(text!("call.resume"), "GET", path)) {
                Ok(HeldParts { parts }) => parts,
                Err(refused)
                    if matches!(refused.why, Why::Expired | Why::Missing | Why::StoreRefused) =>
                {
                    return Err(self.given_up(upload, refused));
                }
                Err(refused) => return Err(refused.error),
            };
            let held = list.into_iter().map(|part| HeldPiece {
                number: part.part_number,
                len: part.size,
                etag: part.etag,
            });
            let parts = object.size.as_bytes().div_ceil(object.part_size.as_bytes().max(1));
            let count = u32::try_from(parts).unwrap_or(u32::MAX);
            (upload.to_owned(), count, held.collect())
        } else {
            let is_test = object.name == measure::OBJECT;
            let begun = match self.start(object) {
                // A test makes no room and tells of none: the clips may fit all the same.
                Err(refused) if matches!(refused.why, Why::NoSpace { .. }) && !is_test => {
                    self.start_after_clearing(object)?
                }
                begun => begun?,
            };
            if is_test {
                speed_test::began(&self.ways.speed_test, &begun.id);
            }
            (id_of(&begun.id)?.to_owned(), begun.part_count, Vec::new())
        };
        // Before a byte goes: no list of the cloud can have the object yet.
        self.ways.known.began(&upload);
        self.parts.open(&upload, count);
        Ok(Session {
            object: upload.clone(),
            upload_id: Some(upload),
            held,
            checksum: false,
            clip: None,
        })
    }

    fn send(&self, session: &Session, piece: Piece<'_>) -> Result<PieceDone, TargetError> {
        const WHAT: Text = text!("call.part");
        let address = self.parts.address(&self.api, &session.object, piece.number)?;
        if address.length != piece.len {
            return Err(TargetError::of_call(Problem::Rejected, WHAT, text!("why.other_length")));
        }
        let request = Request::builder()
            .method("PUT")
            .uri(&address.url)
            .header("content-length", piece.len)
            .header("content-md5", piece.md5.to_base64());
        let sent = self.store(WHAT, request, SendBody::from_reader(piece.body));
        let answer = sent.map_err(|(status, error)| {
            if matches!(status, 401 | 403) {
                self.parts.forget();
            }
            error
        })?;
        let etag = answer.headers().get("etag").and_then(|value| value.to_str().ok());
        let etag = etag.unwrap_or_default().to_owned();
        Ok(PieceDone {
            number: piece.number,
            len: piece.len,
            md5: piece.md5,
            etag,
            crc64nvme: None,
        })
    }

    fn finish(
        &self,
        session: &Session,
        _pieces: &[PieceDone],
        _crc64nvme: Option<u64>,
    ) -> Result<RemoteRef, TargetError> {
        let id = id_of(&session.object)?;
        *lock(&self.asked) = Some(id.to_owned());
        let stored = self.complete(id)?;
        Ok(RemoteRef { object: stored.id, etag: Some(bare_etag(&stored.etag)) })
    }

    fn abort(&self, session: &Session) -> Result<(), TargetError> {
        let id = id_of(&session.object)?;
        let cleared = self.clear(id);
        if cleared.as_ref().err().is_none_or(|error| error.is(Problem::Missing)) {
            speed_test::ended(&self.ways.speed_test, id);
        }
        match cleared {
            Err(error)
                if error.is(Problem::Missing)
                    && lock(&self.asked).take_if(|asked| asked == id).is_some() =>
            {
                self.remove(id)
            }
            cleared => cleared,
        }
    }

    /// The uploads whose time ran out (module doc, Ended uploads). Those of one object it cannot
    /// tell, but for this PC's speed test: a name is a label here, and another PC may be sending
    /// one of the same name.
    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Session>, TargetError> {
        if object == Some(measure::OBJECT) {
            return Ok(speed_test::left(&self.ways.speed_test).into_iter().collect());
        }
        if object.is_some() {
            let what = text!("why.not_by_name");
            return Err(TargetError::new(Problem::Unsupported, what));
        }
        Ok(self.ended()?.into_iter().map(|upload| session_of(upload.id)).collect())
    }

    fn stat(&self, remote: &RemoteRef) -> Result<RemoteStat, TargetError> {
        let id = id_of(&remote.object)?;
        let just_made = lock(&self.finished).take_if(|stored| stored.id == id);
        let (size, etag) = if let Some(stored) = just_made {
            (stored.size, stored.etag)
        } else {
            let address = self.ways.reads.ask(&self.api, id)?;
            (address.size, address.etag)
        };
        let (size, etag) = (ByteSize::from_bytes(size), bare_etag(&etag));
        Ok(RemoteStat { size, etag, crc64nvme: None })
    }

    fn read(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut [u8],
    ) -> Result<usize, TargetError> {
        const WHAT: Text = text!("call.read");
        let id = id_of(&remote.object)?;
        let gone = |error: TargetError| {
            if error.is(Problem::Missing) {
                (self.ways.tell)(News::Gone);
            }
            error
        };
        let room = usize::try_from(range.len).unwrap_or(usize::MAX).min(into.len());
        let Some(into) = into.get_mut(..room).filter(|into| !into.is_empty()) else {
            return Ok(0);
        };
        let last = range.start.saturating_add(u64::try_from(room).unwrap_or(u64::MAX)) - 1;
        let get = |url: &str| {
            let mut request =
                Request::get(url).header("range", format!("bytes={}-{last}", range.start));
            if let Some(etag) = &remote.etag {
                request = request.header("if-match", format!("\"{}\"", bare_etag(etag)));
            }
            self.store(WHAT, request, SendBody::none())
        };
        let address = self.ways.reads.address(&self.api, id).map_err(gone)?;
        let answer = match get(&address.url) {
            // The address ran out before its time: a new one, once.
            Err((401 | 403, _refused)) => {
                self.ways.reads.forget(id);
                get(&self.ways.reads.address(&self.api, id).map_err(gone)?.url)
            }
            answer => answer,
        };
        let answer = answer.map_err(|(_status, error)| gone(error))?;
        if answer.status() != StatusCode::PARTIAL_CONTENT && range.start > 0 {
            return Err(TargetError::of_call(Problem::Unsupported, WHAT, text!("why.whole_clip")));
        }
        read_into(WHAT, answer.into_body(), into)
    }

    fn delete(&self, remote: &RemoteRef) -> Result<(), TargetError> {
        self.remove(id_of(&remote.object)?)?;
        (self.ways.tell)(News::Changed);
        Ok(())
    }

    fn hang_up(&self) {
        self.stop.stop();
        self.api.hang_up();
        self.store.hang_up();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The upload `id` as it can be given up.
fn session_of(id: String) -> Session {
    Session {
        object: id.clone(),
        upload_id: Some(id),
        held: Vec::new(),
        checksum: false,
        clip: None,
    }
}

/// What the add-on clears at its start (`bsp_addon_kit::copies::Sweep`): the journals too old to
/// resume, what a stopped speed test left, then the ended uploads; how many uploads went.
pub(crate) fn sweep(
    target: &dyn Target,
    journals: &Path,
    now: WallTime,
) -> Result<u32, TargetError> {
    let expired = journal::remove_expired(journals, now);
    if expired > 0 {
        tracing::info!("Removed {expired} upload journals too old to resume.");
    }
    Ok(measure::clear_leftovers(target)? + clear_ended(target, journals)?)
}

/// Clears the ended uploads of `target` (module doc, Ended uploads); how many went.
fn clear_ended(target: &dyn Target, journals: &Path) -> Result<u32, TargetError> {
    let mut cleared = 0;
    for upload in target.unfinished(None)? {
        // Its completion may have been asked for and never answered: only a clear no clears it.
        if is_whole(journals, &upload.object)
            && !matches!(target.finish(&upload, &[], None), Err(error) if error.is(Problem::Missing))
        {
            continue;
        }
        match target.abort(&upload) {
            Ok(()) => cleared += 1,
            Err(error) if error.is(Problem::Missing) => cleared += 1,
            // This one stays until the next start; the others may still go.
            Err(error) if error.is(Problem::Rejected) => {}
            Err(error) => {
                tracing::info!("The ended uploads stay for the next time: {error}");
                break;
            }
        }
    }
    Ok(cleared)
}

/// Whether a journal in `journals` names `upload` and holds every part of its file.
fn is_whole(journals: &Path, upload: &str) -> bool {
    let Ok(files) = std::fs::read_dir(journals) else { return false };
    files.flatten().filter_map(|file| Journal::load(&file.path())).any(|journal| {
        journal.upload_id.as_deref() == Some(upload) && journal.bytes_done() == journal.file_size
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_id_of_the_service_becomes_a_path() {
        assert!(id_of("0197c1f6-1b7a-7c9e-8f00-0123456789ab").is_ok());
        for other in ["", "Test Game/clip.mp4", "../../connect/revoke", &"a/".repeat(18)] {
            assert!(id_of(other).is_err(), "{other}");
        }
    }
}
