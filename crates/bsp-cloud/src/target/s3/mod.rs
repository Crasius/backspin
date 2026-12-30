//! The S3 target: any service that speaks the S3 protocol (Amazon S3, Backblaze B2,
//! Cloudflare R2, `MinIO`).
//!
//! # How a request is made
//! `rusty-s3` builds each call's URL and signs it into its query string (`SigV4`, a presigned
//! URL); `ureq` sends it (`wire`). The headers a call adds (`Content-MD5`, the checksum
//! headers, `Range`, `If-Match`) are signed with it and sent as signed. A URL is signed for
//! `SIGNED_FOR`; the service checks that when the request arrives, so a part that takes
//! longer to send is not cut off \[untested for B2 and R2\].
//!
//! # The calls
//! | Contract | S3 |
//! |---|---|
//! | `begin` | nothing for a file within one part; `CreateMultipartUpload`; `ListParts` for a resume |
//! | `send` | `PutObject` or `UploadPart`, with the length and `Content-MD5` |
//! | `finish` | `CompleteMultipartUpload` |
//! | `abort` | `AbortMultipartUpload` |
//! | `unfinished` | `ListMultipartUploads` under the prefix, or with an object's whole name as the prefix |
//! | `stat` | `HeadObject` |
//! | `read` | `GetObject` with `Range` and `If-Match` |
//! | `free_name` | `ListObjectsV2` of the names that begin as the wished one does (`guard`) |
//! | `S3Target::objects` | `ListObjectsV2` under the prefix (`list`) |
//! | `delete` | `DeleteObject` of the recorded version (`versions`) |
//! | `delete_many` | `DeleteObjects` of the recorded versions (`versions`) |
//! | `check` | the probe of `check` |
//!
//! `rusty-s3` has no `ListMultipartUploads`, and its `ListObjectsV2` asks for an encoding of the
//! names that not every service knows \[untested\]. Its `GetObject` on the empty key is a signed GET
//! on the bucket \[docs: `rusty_s3::Bucket`, Object keys\], which with the query `uploads`
//! or `list-type` is that call; `answer` reads its XML.
//!
//! # Checksums
//! A target whose connection test showed a stored full-object CRC64NVME gets
//! `x-amz-checksum-crc64nvme` with every piece and, for a multipart upload, the algorithm and the
//! type `FULL_OBJECT` at its begin, each part's checksum again in the list of parts at its finish
//! (`MinIO` refuses the list without them: `InvalidPart` \[seen in the end-to-end check\]) with the
//! whole object's checksum in a header, and `HeadObject` asks for it back (`x-amz-checksum-mode`)
//! \[docs\]. Every other target gets none of these headers: a service that does not know them may
//! refuse the request \[untested\]. Its copies are proven by size and `ETag`. The connection test
//! writes one object; a target that then refuses the headers at the begin of an upload in parts
//! gets that upload, and every one after it, without them.
//!
//! # A replaced object
//! A read sends the copy's `ETag` as `If-Match`. B2's page for `GetObject` does not name the
//! header \[docs, absence: <https://www.backblaze.com/apidocs/s3-get-object>\], so the `ETag` of
//! the answer is held against the copy's as well: a service that ignores the condition still
//! cannot hand out bytes of another object unseen.
//!
//! # Limits of the services
//! B2 takes parts of 5 MB to 5 GB, 10,000 at most \[docs:
//! <https://www.backblaze.com/docs/cloud-storage-large-files>,
//! <https://www.backblaze.com/apidocs/s3-upload-part>\]. Nothing here enforces them;
//! `crate::transfer::parts` cuts within them and the service says so itself.
//!
//! # What is untested here
//! Everything here runs against a local `MinIO` only. Backblaze B2 (addressing, the checksum
//! headers, `If-Match` on a ranged read, the listing of unfinished uploads) has a live check of
//! its own (`tests/b2_live.rs`); Cloudflare R2 is untested.

mod answer;
mod check;
pub mod endpoint;
mod guard;
pub mod list;
mod place;
mod versions;
mod wire;

use std::fmt;
use std::io::Read;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bsp_i18n::{Text, kept, text};
use rusty_s3::{Bucket, S3Action};

use crate::settings::{CloudTarget, S3Target as S3Settings, TargetKind};
use bsp_model::units::ByteSize;

use self::wire::{Answer, Call, Payload, Wire};
use super::{
    ByteRange, Guard, HeldPiece, ObjectPlan, Piece, PieceDone, Probe, Problem, Proof, Recorded,
    RemoteRef, RemoteStat, Resume, Session, Sink, Target, TargetError, TargetTraits, Unfinished,
    names,
};
use crate::http::Lines;
use crate::limit::Limits;
use crate::secret::S3Keys;
use crate::verify::{Md5, bare_etag, crc64_from_base64, crc64_to_base64};
use crate::word::Word;

/// How long a signed URL is taken (our own; module doc).
const SIGNED_FOR: Duration = Duration::from_secs(3600);

/// Connections kept for a bucket at most (our own): as many as its jobs have parts on their way, and some
/// for the small calls between them.
pub const LINES: usize = 112;

const CHECKSUM_HEADER: &str = "x-amz-checksum-crc64nvme";
/// The header a bucket that keeps versions names an object's version in.
const VERSION_HEADER: &str = "x-amz-version-id";
/// The id of the one version an object has in a bucket that keeps none.
const NO_VERSION: &str = "null";

/// An S3 bucket as a target (module doc).
pub struct S3Target {
    bucket: Bucket,
    prefix: String,
    wire: Wire,
    /// The connection test showed a stored full-object CRC64NVME, and no upload in parts was
    /// refused with it since (module doc, Checksums).
    checksum: AtomicBool,
    proof: Proof,
    guard: Guard,
    /// Many objects go with one call (`versions`, Many at once).
    takes_many: bool,
}

/// A header that makes a write only where it holds (`guard`).
type Condition<'a> = (&'static str, &'a str);

/// No key: the bucket and the prefix only.
impl fmt::Debug for S3Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3Target")
            .field("bucket", &self.bucket.name())
            .field("prefix", &self.prefix)
            .finish_non_exhaustive()
    }
}

impl S3Target {
    /// The target at `place`, signed for with `keys`. Fails for a place this module does not
    /// connect to (`place`); nothing is sent yet.
    pub fn new(
        place: &S3Settings,
        keys: &S3Keys,
        stores_crc64nvme: bool,
    ) -> Result<Self, TargetError> {
        let bucket = place::bucket_of(place)?;
        let guard = guard::documented(&bucket).unwrap_or_default();
        let https_only = bucket.base_url().scheme() == "https";
        let server = bucket.base_url().authority().to_owned();
        Ok(Self {
            takes_many: versions::is_proven(&bucket),
            bucket,
            prefix: place.prefix.trim_matches('/').to_owned(),
            wire: Wire::new(keys, server, &Lines::new(https_only, LINES, &Limits::default())),
            checksum: AtomicBool::new(stores_crc64nvme),
            proof: Proof::Ahead,
            guard,
        })
    }

    /// The same target, whose parts are proven by `proof` as its connection test found.
    #[must_use]
    pub fn proving(mut self, proof: Proof) -> Self {
        self.proof = proof;
        self
    }

    /// The same target, whose objects are guarded as its connection test found, unless its service
    /// documents how.
    #[must_use]
    pub fn guarded_by(mut self, found: Guard) -> Self {
        self.guard = guard::documented(&self.bucket).unwrap_or(found);
        self
    }

    /// The same target, which deletes many objects with one call though nobody proved its service
    /// (tests, and the live check that proves one).
    #[must_use]
    pub fn deleting_many(mut self) -> Self {
        self.takes_many = true;
        self
    }

    /// The configured target `target`, with what its last passing connection test found.
    pub fn of(target: &CloudTarget, keys: &S3Keys) -> Result<Self, TargetError> {
        let TargetKind::S3(place) = &target.kind;
        let check = target.last_check;
        let stores = check.is_some_and(|check| check.stores_crc64nvme);
        let guard = check.map(|check| check.guard).unwrap_or_default();
        Ok(Self::new(place, keys, stores)?.guarded_by(guard))
    }

    /// Every object under the target's folder, by name (`list`).
    pub fn objects(&self) -> Result<Vec<list::Listed>, TargetError> {
        list::all(self)
    }

    /// The same bucket over connections that are kept for its other jobs too. [`Target::hang_up`]
    /// ends the calls of this one alone.
    #[must_use]
    pub fn over(mut self, lines: &Lines) -> Self {
        self.wire = self.wire.over(lines);
        self
    }

    pub fn keeps_checksums(&self) -> bool {
        self.checksum.load(Ordering::Relaxed)
    }

    /// `CreateMultipartUpload`; the answer's text.
    fn create(&self, object: &str, checksum: bool) -> Result<String, TargetError> {
        const WHAT: Text = text!("call.begin");
        let headers: &[(&str, &str)] = if checksum {
            &[("x-amz-checksum-algorithm", "CRC64NVME"), ("x-amz-checksum-type", "FULL_OBJECT")]
        } else {
            &[]
        };
        let action = self.bucket.create_multipart_upload(Some(self.wire.credentials()), object);
        self.call(WHAT, action, headers, Payload::Bytes(&[]))?.text(WHAT)
    }

    /// One address of the target's host, for the route the quiet-line rule watches
    /// (`crate::LineCounters::to`). A name is asked of the system's resolver, so the call may
    /// take long and belongs on a thread that may wait; it is the uploader's first step past
    /// this PC and comes after every gate that needs none.
    pub fn address(&self) -> Result<IpAddr, TargetError> {
        place::address_of(&self.bucket)
    }

    /// Signs `action` with `headers` and sends it.
    fn call<'a, A: S3Action<'a>>(
        &self,
        what: Text,
        mut action: A,
        headers: &'a [(&'a str, &'a str)],
        payload: Payload<'a>,
    ) -> Result<Answer, TargetError> {
        for (name, value) in headers {
            action.headers_mut().insert(*name, *value);
        }
        let url = String::from(action.sign(SIGNED_FOR));
        self.wire.send(Call { what, method: method_of(A::METHOD), url, headers, payload })
    }

    /// `PutObject` or `UploadPart` of one piece; the `ETag` the target answers, the checksum of what
    /// it got when it says one, and the version an object became.
    fn put(
        &self,
        object: &str,
        part: Option<(&str, u16)>,
        piece: Piece<'_>,
        (checksum, condition): (bool, Option<Condition<'_>>),
    ) -> Result<Put, TargetError> {
        let Piece { len, md5, crc64nvme, body, .. } = piece;
        let md5 = md5.map(Md5::to_base64);
        let crc = crc64nvme.filter(|_| checksum).map(crc64_to_base64);
        let sums = [("content-md5", md5.as_deref()), (CHECKSUM_HEADER, crc.as_deref())];
        let sums = sums.iter().filter_map(|(name, sum)| sum.map(|sum| (*name, sum)));
        let headers: Vec<_> = sums.chain(condition).collect();
        let credentials = Some(self.wire.credentials());
        let payload = Payload::Stream(body, len);
        let answer = if let Some((upload_id, number)) = part {
            let action = self.bucket.upload_part(credentials, object, number, upload_id);
            self.call(text!("call.part"), action, &headers, payload)?
        } else {
            let action = self.bucket.put_object(credentials, object);
            self.call(text!("call.object"), action, &headers, payload)?
        };
        let etag = answer.header("etag").map(str::to_owned);
        let etag = etag.ok_or_else(|| odd(text!("call.part"), text!("odd.no_etag")))?;
        let crc64nvme = answer.header(CHECKSUM_HEADER).and_then(crc64_from_base64);
        Ok(Put { etag, crc64nvme, version: version_in(&answer) })
    }

    /// [`Target::send`], a whole object only where `condition` holds.
    fn send_if(
        &self,
        session: &Session,
        piece: Piece<'_>,
        condition: Option<Condition<'_>>,
    ) -> Result<PieceDone, TargetError> {
        let (number, len, md5) = (piece.number, piece.len, piece.md5);
        let crc64nvme = piece.crc64nvme.filter(|_| session.checksum);
        let part = match &session.upload_id {
            Some(upload_id) => {
                let number = u16::try_from(number)
                    .map_err(|_| TargetError::new(Problem::Rejected, text!("s3.too_many_parts")))?;
                Some((upload_id.as_str(), number))
            }
            None => None,
        };
        let condition = condition.filter(|_| part.is_none());
        let put = self.put(&session.object, part, piece, (session.checksum, condition))?;
        let crc64nvme = crc64nvme.or(put.crc64nvme);
        Ok(PieceDone { number, len, md5, etag: put.etag, crc64nvme, version: put.version })
    }

    /// [`Target::finish`], an object of parts only where `condition` holds.
    fn finish_if(
        &self,
        session: &Session,
        pieces: &[PieceDone],
        crc64nvme: Option<u64>,
        condition: Option<Condition<'_>>,
    ) -> Result<RemoteRef, TargetError> {
        const WHAT: Text = text!("call.finish");
        let Some(upload_id) = &session.upload_id else {
            let only = pieces.first();
            let etag = only.map(|piece| piece.etag.clone());
            let version = only.and_then(|piece| piece.version.clone());
            return Ok(RemoteRef { object: session.object.clone(), etag, version });
        };
        let crc = crc64nvme.filter(|_| session.checksum).map(crc64_to_base64);
        let mut headers: Vec<(&str, &str)> = condition.into_iter().collect();
        if let Some(crc) = &crc {
            headers.extend([(CHECKSUM_HEADER, &**crc), ("x-amz-checksum-type", "FULL_OBJECT")]);
        }
        let etags = pieces.iter().map(|piece| piece.etag.as_str());
        let credentials = Some(self.wire.credentials());
        let action =
            self.bucket.complete_multipart_upload(credentials, &session.object, upload_id, etags);
        let body = answer::complete_body(pieces, session.checksum);
        let answer = self.call(WHAT, action, &headers, Payload::Bytes(body.as_bytes()))?;
        let version = version_in(&answer);
        let text = answer.text(WHAT)?;
        // The service may answer 200 and name a failure in the body.
        if let Some(error) = answer::error_in(WHAT, 200, &text) {
            return Err(error);
        }
        let etag = answer::field(&text, "ETag").ok_or_else(|| odd(WHAT, text!("odd.no_etag")))?;
        Ok(RemoteRef { object: session.object.clone(), etag: Some(etag), version })
    }

    /// `ListParts`, every page.
    fn held(&self, object: &str, upload_id: &str) -> Result<Vec<HeldPiece>, TargetError> {
        const WHAT: Text = text!("call.parts");
        let mut held = Vec::new();
        let mut marker = None;
        loop {
            let mut action =
                self.bucket.list_parts(Some(self.wire.credentials()), object, upload_id);
            if let Some(marker) = marker {
                action.set_part_number_marker(marker);
            }
            let text = self.call(WHAT, action, &[], Payload::None)?.text(WHAT)?;
            let page =
                answer::held_page(&text).ok_or_else(|| odd(WHAT, text!("odd.no_part_list")))?;
            held.extend(page.held);
            marker = page.next;
            if marker.is_none() {
                return Ok(held);
            }
        }
    }

    /// `HeadObject`, asking for the stored checksum when `with_checksum`.
    fn head(&self, object: &str, with_checksum: bool) -> Result<RemoteStat, TargetError> {
        const WHAT: Text = text!("call.ask");
        let headers: &[(&str, &str)] =
            if with_checksum { &[("x-amz-checksum-mode", "ENABLED")] } else { &[] };
        let action = self.bucket.head_object(Some(self.wire.credentials()), object);
        let answer = self.call(WHAT, action, headers, Payload::None)?;
        let size = answer.header("content-length").and_then(|len| len.parse::<u64>().ok());
        let etag = answer.header("etag").map(str::to_owned);
        let (Some(size), Some(etag)) = (size, etag) else {
            return Err(odd(WHAT, text!("odd.no_length")));
        };
        let crc64nvme = answer.header(CHECKSUM_HEADER).and_then(crc64_from_base64);
        let version = version_in(&answer);
        let written = answer.header("last-modified").filter(|_| version.is_none());
        let written = written.map(str::to_owned);
        Ok(RemoteStat { size: ByteSize::from_bytes(size), etag, crc64nvme, version, written })
    }

    /// `GetObject` of a range into `into`.
    fn get(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut [u8],
    ) -> Result<usize, TargetError> {
        let len = range.len.min(u64::try_from(into.len()).unwrap_or(u64::MAX));
        if len == 0 {
            return Ok(0);
        }
        let answer = match self.range_of(remote, ByteRange { len, ..range }) {
            Ok(answer) => answer,
            // A range that starts at or past the object's end: nothing to read.
            Err(error) if error.is(Problem::PastEnd) => return Ok(0),
            Err(error) => return Err(error),
        };
        let wanted = usize::try_from(len).unwrap_or(usize::MAX);
        let into = into.get_mut(..wanted).unwrap_or_default();
        answer.read_range(text!("call.read"), range.start, into)
    }

    /// The answer to a request for `range`, which is not empty.
    fn range_of(&self, remote: &RemoteRef, range: ByteRange) -> Result<Answer, TargetError> {
        const WHAT: Text = text!("call.read");
        let last = range.start.saturating_add(range.len).saturating_sub(1);
        let bytes = format!("bytes={}-{last}", range.start);
        let mut headers = vec![("range", bytes.as_str())];
        if let Some(etag) = &remote.etag {
            headers.push(("if-match", etag.as_str()));
        }
        let action = self.bucket.get_object(Some(self.wire.credentials()), &remote.object);
        let answer = self.call(WHAT, action, &headers, Payload::None)?;
        // Module doc, A replaced object.
        if let (Some(stored), Some(found)) = (&remote.etag, answer.header("etag"))
            && bare_etag(stored) != bare_etag(found)
        {
            return Err(replaced(WHAT));
        }
        Ok(answer)
    }
}

/// What a `PutObject` or an `UploadPart` made.
struct Put {
    etag: String,
    crc64nvme: Option<u64>,
    version: Option<String>,
}

/// The version of the object an answer is of, in a bucket that keeps them.
fn version_in(answer: &Answer) -> Option<String> {
    answer.header(VERSION_HEADER).filter(|own| *own != NO_VERSION).map(str::to_owned)
}

/// Another object took the place of the one that is meant.
fn replaced(what: Text) -> TargetError {
    TargetError::of_call(Problem::Replaced, what, text!("s3.replaced"))
}

fn method_of(method: rusty_s3::Method) -> &'static str {
    method.to_str()
}

/// Whether a failure is the target's "I do not know this header": the request itself was
/// refused, not the keys and not for a passing reason.
fn takes_no_header(error: &TargetError) -> bool {
    error.is(Problem::Unsupported) || error.is(Problem::Rejected)
}

/// An answer this module does not understand: the target is not speaking S3 as expected.
fn odd(what: Text, why: Text) -> TargetError {
    TargetError::of_call(Problem::Unsupported, what, kept!("odd.answer", why))
}

impl Target for S3Target {
    fn traits(&self) -> TargetTraits {
        TargetTraits {
            reads_ranges: true,
            proves_copy: true,
            keeps_bytes: true,
            resumes: true,
            needs_sign_in: false,
            daily_count: false,
        }
    }

    fn check(&self) -> Result<Probe, TargetError> {
        check::probe(self)
    }

    fn proof(&self) -> Proof {
        self.proof
    }

    fn guard(&self) -> Guard {
        self.guard
    }

    fn begin(&self, object: &ObjectPlan, resume: Option<&Resume>) -> Result<Session, TargetError> {
        const WHAT: Text = text!("call.begin");
        let prefix = if object.is_full_name { "" } else { &self.prefix };
        let name = place::full_name(prefix, &object.name)?;
        // Where the target's own checksum is the proof, none is sent.
        let is_sent = object.is_single() || self.proof == Proof::Ahead;
        let checksum = object.checksum && is_sent && self.keeps_checksums();
        let over = object.over.clone();
        let session =
            |upload_id, held| Session { object: name.clone(), upload_id, held, checksum, over };
        if let Some(resume) = resume {
            let held = self.held(&name, &resume.upload_id)?;
            return Ok(session(Some(resume.upload_id.clone()), held));
        }
        if object.is_single() {
            return Ok(session(None, Vec::new()));
        }
        let (text, checksum) = match self.create(&name, checksum) {
            Err(error) if checksum && takes_no_header(&error) => {
                tracing::warn!(
                    "The target refuses the checksum of an upload in parts ({error}); its \
                     uploads go without one from here on."
                );
                self.checksum.store(false, Ordering::Relaxed);
                (self.create(&name, false)?, false)
            }
            other => (other?, checksum),
        };
        let over = object.over.clone();
        let upload_id = answer::field(&text, "UploadId").filter(|id| !id.is_empty());
        let upload_id = upload_id.ok_or_else(|| odd(WHAT, text!("odd.no_upload_id")))?;
        Ok(Session { object: name, upload_id: Some(upload_id), held: Vec::new(), checksum, over })
    }

    fn send(&self, session: &Session, piece: Piece<'_>) -> Result<PieceDone, TargetError> {
        const WHAT: Text = text!("call.object");
        if session.upload_id.is_some() {
            return self.send_if(session, piece, None);
        }
        let over = session.over.as_ref();
        let condition = guard::condition(self, over);
        if condition.is_none() && over.is_some() {
            guard::look(self, WHAT, (&session.object, over))?;
        }
        self.send_if(session, piece, condition).map_err(guard::refused(WHAT))
    }

    fn finish(
        &self,
        session: &Session,
        pieces: &[PieceDone],
        crc64nvme: Option<u64>,
    ) -> Result<RemoteRef, TargetError> {
        const WHAT: Text = text!("call.finish");
        if session.upload_id.is_none() {
            return self.finish_if(session, pieces, crc64nvme, None);
        }
        let over = session.over.as_ref();
        let condition = guard::condition(self, over);
        if condition.is_none() {
            guard::look(self, WHAT, (&session.object, over))?;
        }
        self.finish_if(session, pieces, crc64nvme, condition).map_err(guard::refused(WHAT))
    }

    fn abort(&self, session: &Session) -> Result<(), TargetError> {
        let Some(upload_id) = &session.upload_id else {
            return Ok(());
        };
        let credentials = Some(self.wire.credentials());
        let action = self.bucket.abort_multipart_upload(credentials, &session.object, upload_id);
        self.call(text!("call.abort"), action, &[], Payload::None).map(|_| ())
    }

    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Unfinished>, TargetError> {
        const WHAT: Text = text!("call.unfinished");
        let prefix = match object {
            Some(name) => place::full_name(&self.prefix, name)?,
            None if self.prefix.is_empty() => String::new(),
            None => format!("{}/", self.prefix),
        };
        let mut uploads = Vec::new();
        let mut markers: Option<(String, String)> = None;
        loop {
            // The empty key is the bucket itself (module doc, The calls).
            let mut action = self.bucket.get_object(Some(self.wire.credentials()), "");
            let query = action.query_mut();
            query.insert("uploads", "");
            query.insert("prefix", prefix.as_str());
            if let Some((key, upload_id)) = &markers {
                query.insert("key-marker", key.as_str());
                query.insert("upload-id-marker", upload_id.as_str());
            }
            let text = self.call(WHAT, action, &[], Payload::None)?.text(WHAT)?;
            let page = answer::unfinished_page(&text)
                .ok_or_else(|| odd(WHAT, text!("odd.no_upload_list")))?;
            // A prefix also matches longer names; an object's uploads are the ones of its name.
            let of_object =
                |upload: &Unfinished| object.is_none() || upload.session.object == prefix;
            uploads.extend(page.uploads.into_iter().filter(of_object));
            markers = page.next;
            if markers.is_none() {
                return Ok(uploads);
            }
        }
    }

    fn stat(&self, remote: &RemoteRef) -> Result<RemoteStat, TargetError> {
        let stat = self.head(&remote.object, self.keeps_checksums())?;
        let is_other = |(own, now): (&String, &String)| own != now;
        if remote.version.as_ref().zip(stat.version.as_ref()).is_some_and(is_other) {
            return Err(replaced(text!("call.ask")));
        }
        Ok(stat)
    }

    fn read(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut [u8],
    ) -> Result<usize, TargetError> {
        self.get(remote, range, into)
    }

    fn fetch(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut dyn Sink,
    ) -> Result<u64, TargetError> {
        if range.len == 0 {
            return Ok(0);
        }
        self.range_of(remote, range)?.fetch_range(text!("call.read"), range, into)
    }

    fn open<'a>(
        &'a self,
        remote: &'a RemoteRef,
        range: ByteRange,
    ) -> Result<Box<dyn Read + Send + 'a>, TargetError> {
        Ok(Box::new(self.range_of(remote, range)?.opened(text!("call.read"), range)?))
    }

    fn covers(&self, own: &RemoteRef) -> Result<bool, TargetError> {
        let version = own.version.as_ref().filter(|_| self.guard == Guard::Versions);
        version.map_or(Ok(false), |version| versions::covers(self, &own.object, version))
    }

    fn delete(&self, own: &Recorded) -> Result<(), TargetError> {
        versions::delete(self, own, |_now| false)
    }

    fn retire(&self, own: &Recorded) -> Result<(), TargetError> {
        versions::delete(self, own, |now| own.stat.is_another_write(now))
    }

    fn words(&self, start: &str) -> Result<Vec<Word>, TargetError> {
        let start = place::full_name(&self.prefix, start)?;
        let folder = start.rfind('/').map_or(0, |at| at + 1);
        let word = |own: list::Listed| {
            let name = own.object.get(folder..)?.to_owned();
            let written = answer::moment(&own.modified)?;
            Some(Word { name, object: own.object, written })
        };
        Ok(list::under(self, &start)?.into_iter().filter_map(word).collect())
    }

    fn deletes_many(&self) -> bool {
        self.takes_many
    }

    fn delete_many(&self, own: &[Recorded]) -> Vec<Result<(), TargetError>> {
        if self.takes_many {
            return versions::delete_many(self, own);
        }
        own.iter().map(|own| self.delete(own)).collect()
    }

    fn free_name(&self, name: &str) -> Result<String, TargetError> {
        let name = place::full_name(&self.prefix, name)?;
        if self.guard == Guard::OwnName {
            return Ok(names::own(&name));
        }
        match list::under(self, names::split(&name).0) {
            Ok(lying) => Ok(names::free_among(&name, |stem| {
                let own = format!("{stem}.");
                lying.iter().any(|listed| listed.object.starts_with(&own))
            })),
            // A key that may write and not list.
            Err(error) if matches!(error.problem, Problem::KeysRefused | Problem::Unsupported) => {
                Ok(names::own(&name))
            }
            Err(error) => Err(error),
        }
    }

    fn is_once(&self, object: &str) -> bool {
        names::is_once(object)
    }

    fn hang_up(&self) {
        self.wire.hang_up();
    }
}

#[cfg(test)]
mod connection_measure;
#[cfg(test)]
mod connection_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod hollow;
#[cfg(test)]
mod limit_measure;
#[cfg(any(test, feature = "test-support"))]
pub mod store;
#[cfg(test)]
#[path = "wire_tests.rs"]
mod wire_tests;
