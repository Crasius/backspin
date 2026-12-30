//! Deleting an object that was recorded, and no other one (`super::super`, Deleting).
//!
//! # A bucket that keeps versions
//! Backblaze B2 keeps every version of an object, always; Amazon S3 and `MinIO` do on a bucket with
//! versioning switched on. A `DeleteObject` by name frees nothing there: it puts a delete marker in
//! front of the versions, which stay and are paid for. Only one with a `versionId` removes bytes, and
//! it removes that version alone \[docs: <https://www.backblaze.com/apidocs/s3-delete-object>;
//! <https://www.backblaze.com/apidocs/introduction-to-the-s3-compatible-api>, Differences from
//! AWS S3\]. The id came with the answer to the upload (`x-amz-version-id`) and was recorded. So
//! whatever another PC put under the name before or after ours, or deleted there, stays as it is.
//!
//! # A record without a version
//! It is of a bucket that keeps none, or from before versions were recorded. `HeadObject` says what is
//! there now, and only an object that is the recorded one in size, `ETag` and checksum goes: by the
//! version it names, if it names one, else by its name.
//!
//! Between that look and the delete another PC can put its own object there. Amazon S3 takes the
//! `ETag` that was seen as a condition of the delete (`If-Match`) and refuses it then \[docs:
//! <https://docs.aws.amazon.com/AmazonS3/latest/userguide/conditional-deletes.html>\]. No other
//! service documents one: there the moment between the two calls remains. Nothing of ours writes into
//! it, because an upload takes no name that is taken.
//!
//! The id `null` is what a bucket without versioning lists; it means the same as none.

use bsp_i18n::text;
use rusty_s3::S3Action as _;

use super::wire::Payload;
use super::{S3Target, replaced};
use crate::target::{Recorded, TargetError};

/// Where Amazon S3 answers.
const AMAZON: &str = ".amazonaws.com";

/// Deletes the object `own` recorded (module doc).
pub(super) fn delete(target: &S3Target, own: &Recorded) -> Result<(), TargetError> {
    if let Some(version) = &own.stat.version {
        return delete_one(target, &own.object, &By::Version(version));
    }
    let now = target.head(&own.object, own.stat.crc64nvme.is_some())?;
    if !own.stat.matches(&now) {
        return Err(replaced(text!("call.delete")));
    }
    let host = target.bucket.base_url().host_str().unwrap_or_default();
    let by = match &now.version {
        Some(version) => By::Version(version),
        None if host.ends_with(AMAZON) => By::Tag(&now.etag),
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
