//! Deleting an object that was recorded, and no other one (`super::super`, Deleting).
//!
//! # A bucket that keeps versions
//! Backblaze B2 keeps every version of an object, in a bucket without lifecycle rules for good; Amazon
//! S3 and `MinIO` do on a bucket with versioning switched on. A `DeleteObject` by name frees nothing there: it puts a delete marker in
//! front of the versions, which stay and are paid for. Only one with a `versionId` removes bytes, and
//! it removes that version alone \[docs: <https://www.backblaze.com/apidocs/s3-delete-object>;
//! <https://www.backblaze.com/apidocs/introduction-to-the-s3-compatible-api>, Differences from
//! AWS S3\]. The id came with the answer to the upload (`x-amz-version-id`) and was recorded. So
//! whatever another PC put under the name before or after ours, or deleted there, stays as it is.
//!
//! # A record without a version
//! It is of a bucket that keeps none, or from before versions were recorded. `HeadObject` says what is
//! there now:
//! - **Under a name that was given once** that is the upload's, whatever is said of it, and it goes: by the
//!   version it has now, else by its name. So it does when a key that may not list the bucket is told
//!   nothing: a delete of what is not there does no harm.
//! - **Under any other name**, from before names were given once, only an object goes that is the recorded
//!   one in size, `ETag` and checksum, and only because the user deletes the clip there
//!   (`crate::target::Target::retires`).
//!
//! # What may still go wrong under an old name
//! Another PC with the same clip puts the same bytes there, and they pass for the recorded ones. And between
//! that look and the delete it can put others there. Amazon S3 takes the `ETag` that was seen as a condition
//! of the delete (`If-Match`) and refuses it then \[docs:
//! <https://docs.aws.amazon.com/AmazonS3/latest/userguide/conditional-deletes.html>\]. No other
//! service documents one: there the moment between the two calls remains. Both take somebody who writes to
//! that name after it was free, and no upload of this build does. A PC that still runs 0.7.3 does: it puts a
//! clip under the clip's own name, over what is there, and a delete there takes every version of the name it
//! remembers. It knows no name that was given once.
//!
//! The id `null` is what a bucket without versioning lists; it means the same as none.

use bsp_i18n::text;
use rusty_s3::S3Action as _;

use super::wire::Payload;
use super::{S3Target, over, replaced};
use crate::target::{Problem, Recorded, TargetError, names};

/// Deletes the object `own` recorded (module doc).
pub(super) fn delete(target: &S3Target, own: &Recorded) -> Result<(), TargetError> {
    if let Some(version) = &own.stat.version {
        return delete_one(target, &own.object, &By::Version(version));
    }
    let is_ours = names::is_once(&own.object);
    let now = match target.head(&own.object, !is_ours && own.stat.crc64nvme.is_some()) {
        Err(error) if is_ours && error.is(Problem::KeysRefused) => {
            return delete_one(target, &own.object, &By::Name);
        }
        now => now?,
    };
    if !is_ours && !own.stat.matches(&now) {
        return Err(replaced(text!("call.delete")));
    }
    let by = match &now.version {
        Some(version) => By::Version(version),
        None if !is_ours && over::is_amazon(&target.bucket) => By::Tag(&now.etag),
        None => By::Name,
    };
    delete_one(target, &own.object, &by)
}

/// What a `DeleteObject` names beside the object's name.
enum By<'a> {
    Version(&'a str),
    /// The `ETag` the object has to have.
    Tag(&'a str),
    Name,
}

fn delete_one(target: &S3Target, object: &str, by: &By<'_>) -> Result<(), TargetError> {
    let mut action = target.bucket.delete_object(Some(target.wire.credentials()), object);
    let mut headers = Vec::new();
    match by {
        By::Version(version) => {
            action.query_mut().insert("versionId", *version);
        }
        By::Tag(etag) => headers.push(("if-match", *etag)),
        By::Name => {}
    }
    target.call(text!("call.delete"), action, &headers, Payload::None).map(|_| ())
}

#[cfg(test)]
#[path = "versions_tests.rs"]
mod tests;
