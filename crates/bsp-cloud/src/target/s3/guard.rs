//! What keeps an upload to a bucket from the place of an object that is there (`super::super`, A name
//! that is taken).
//!
//! | Service | What it does |
//! |---|---|
//! | Amazon S3 | `If-None-Match: *` on `PutObject` and `CompleteMultipartUpload` makes an object only where there is none, `If-Match` only in the place of the one with that `ETag` \[docs: <https://docs.aws.amazon.com/AmazonS3/latest/userguide/conditional-writes.html>\] |
//! | Cloudflare R2 | the same \[docs: <https://developers.cloudflare.com/r2/api/s3/api/>\] |
//! | Backblaze B2 | names neither header, and keeps every version of an object until the bucket's lifecycle rules delete it \[docs: <https://www.backblaze.com/apidocs/introduction-to-the-s3-compatible-api>, <https://www.backblaze.com/docs/cloud-storage-lifecycle-rules>\] |
//! | any other | what its connection test saw ([`seen`]) |
//!
//! - **Neither of the two:** objects get names that nobody else gives (`super::super::names`), because
//!   between a look and a write another PC may always come.
//! - **Without a condition** the name is looked at once more right before an object of parts is made:
//!   an upload that an earlier build began goes on under a name that anybody may give. One piece is the
//!   transfer's to look for (`crate::transfer::upload`). Where versions are kept, whoever comes between
//!   that look and the write is hidden, not destroyed. In a bucket that is set to keep the last version
//!   only, Backblaze B2 deletes the hidden one a day later. So the versions of a video's name are looked at
//!   right after, and a video that lies over somebody else's object is taken back (`super::versions`).
//! - **In the place of an object** a write goes with `If-Match` where a service documents it.
//!   Elsewhere the object is looked at right before. The moment between the two calls remains: only
//!   another PC with this very clip writes there then, because nobody else takes a name that is taken.

use std::io::Cursor;

use bsp_i18n::{Text, text};
use bsp_model::units::ByteSize;
use rusty_s3::Bucket;

use super::check::PROBE_BYTES;
use super::{Condition, S3Target};
use crate::target::{
    Guard, ObjectPlan, Piece, Problem, Recorded, RemoteStat, Target as _, TargetError,
};
use crate::verify::Md5;

/// Whether `bucket` is one of Amazon S3, which documents conditions for a delete too.
pub(super) fn is_amazon(bucket: &Bucket) -> bool {
    host_of(bucket).ends_with(".amazonaws.com")
}

/// Whether the service of `bucket` documents both conditions (module doc).
fn takes_conditions(bucket: &Bucket) -> bool {
    is_amazon(bucket) || host_of(bucket).ends_with(".r2.cloudflarestorage.com")
}

/// The guard the service of `bucket` documents; `None` for one that has to be tried.
pub(super) fn documented(bucket: &Bucket) -> Option<Guard> {
    if takes_conditions(bucket) {
        return Some(Guard::Condition);
    }
    host_of(bucket).ends_with(".backblazeb2.com").then_some(Guard::Versions)
}

pub(super) fn host_of(bucket: &Bucket) -> &str {
    bucket.base_url().host_str().unwrap_or_default()
}

/// The condition for a write in the place of `over`, or where nothing is; `None` where the service is
/// not known to take it.
pub(super) fn condition<'a>(
    target: &S3Target,
    over: Option<&'a RemoteStat>,
) -> Option<Condition<'a>> {
    match over {
        None => (target.guard == Guard::Condition).then_some(("if-none-match", "*")),
        Some(over) => takes_conditions(&target.bucket).then_some(("if-match", over.etag.as_str())),
    }
}

/// Looks whether `object` is still `over`, or not there, right before a write that has no condition;
/// `Err` when it is another one.
pub(super) fn look(
    target: &S3Target,
    what: Text,
    (object, over): (&str, Option<&RemoteStat>),
) -> Result<(), TargetError> {
    let has_sum = over.is_some_and(|over| over.crc64nvme.is_some());
    match (target.head(object, has_sum), over) {
        (Ok(now), Some(over)) if over.matches(&now) => Ok(()),
        (Ok(_), _) => Err(TargetError::taken(what)),
        (Err(error), None) if error.is(Problem::Missing) => Ok(()),
        (Err(error), _) => Err(error),
    }
}

/// A write that found another object there, in the words of a name that is taken.
pub(super) fn refused(what: Text) -> impl Fn(TargetError) -> TargetError {
    move |error| if error.is(Problem::Replaced) { TargetError::taken(what) } else { error }
}

/// What guards the objects of a service that documents nothing, tried on the test's own `object`,
/// which is there: whether it refuses to put another one in its place, in one piece and in parts. What
/// the test made of it goes into `made`.
pub(super) fn seen(
    target: &S3Target,
    object: &str,
    made: &mut Vec<Recorded>,
) -> Result<Guard, TargetError> {
    let mut is_refused = true;
    for part_size in [PROBE_BYTES.len(), PROBE_BYTES.len() - 1] {
        match again(target, object, part_size) {
            Ok(own) => {
                made.push(own);
                is_refused = false;
                break;
            }
            Err(error) if error.is(Problem::Taken) => {}
            // It does not know the header.
            Err(error) if matches!(error.problem, Problem::Unsupported | Problem::Rejected) => {
                is_refused = false;
                break;
            }
            Err(error) => return Err(error),
        }
    }
    let keeps = made.first().is_some_and(|own| own.stat.version.is_some());
    Ok(match (is_refused, keeps) {
        (true, _) => Guard::Condition,
        (false, true) => Guard::Versions,
        (false, false) => Guard::OwnName,
    })
}

/// Sends the test's bytes as `object` once more, only where nothing is.
fn again(target: &S3Target, object: &str, part_size: usize) -> Result<Recorded, TargetError> {
    let (size, len) = (ByteSize::from_bytes(super::check::LEN), super::check::LEN);
    let part_size = ByteSize::from_bytes(u64::try_from(part_size).unwrap_or(len));
    let plan = ObjectPlan {
        name: object.to_owned(),
        is_full_name: true,
        size,
        part_size,
        checksum: false,
        over: None,
    };
    let session = target.begin(&plan, None)?;
    let mut body = Cursor::new(PROBE_BYTES);
    let md5 = Some(Md5::of(PROBE_BYTES));
    let piece = Piece { number: 1, len, md5, crc64nvme: None, body: &mut body };
    let condition = Some(("if-none-match", "*"));
    let ended = target
        .send_if(&session, piece, condition)
        .and_then(|done| target.finish_if(&session, &[done], None, condition));
    match ended {
        Ok(own) => {
            let etag = own.etag.unwrap_or_default();
            let stat = RemoteStat { size, etag, version: own.version, ..RemoteStat::default() };
            Ok(Recorded { object: object.to_owned(), stat })
        }
        Err(error) => {
            if session.upload_id.is_some()
                && let Err(error) = target.abort(&session)
                && !error.is(Problem::Missing)
            {
                tracing::warn!("The test's unfinished upload stays on the target: {error}");
            }
            Err(refused(text!("call.object"))(error))
        }
    }
}

#[cfg(test)]
#[path = "guard_tests.rs"]
mod tests;
