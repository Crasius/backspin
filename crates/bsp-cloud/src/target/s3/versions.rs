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
//! there now, and only an object that is the recorded one in size, `ETag` and checksum goes: by the
//! version it names, if it names one, else by its name. One that goes by itself, because another came in
//! its place, has to have the recorded time too (`Last-Modified`): a program that died after such a delete
//! asks for it again, and by then another PC may have put the very same bytes under the free name.
//!
//! Between that look and the delete another PC can put its own object there. Amazon S3 takes the
//! `ETag` that was seen as a condition of the delete (`If-Match`) and refuses it then \[docs:
//! <https://docs.aws.amazon.com/AmazonS3/latest/userguide/conditional-deletes.html>\]. No other
//! service documents one: there the moment between the two calls remains. An upload of ours takes no
//! name that is taken, so it comes into that moment only when another PC deleted the same object in it.
//!
//! # A version over somebody else's
//! Where nothing keeps a write from a name that was taken since it was found free, the object under it is
//! only hidden, and a lifecycle rule may delete it soon. So the versions of the name are listed right after
//! \[docs: <https://www.backblaze.com/apidocs/s3-list-object-versions>\]. The new one has to be the only one
//! that no delete marker lies on; else it is somebody else's that was there, and the new one goes again
//! ([`covers`]).
//!
//! The id `null` is what a bucket without versioning lists; it means the same as none.

use bsp_i18n::{Text, text};
use rusty_s3::S3Action as _;

use super::wire::Payload;
use super::{S3Target, answer, guard, odd, replaced};
use crate::target::{Recorded, RemoteStat, TargetError};

/// Whether another object than `version` was the one that `object` named (module doc, A version over
/// somebody else's).
pub(super) fn covers(target: &S3Target, object: &str, version: &str) -> Result<bool, TargetError> {
    const WHAT: Text = text!("call.objects");
    let mut action = target.bucket.get_object(Some(target.wire.credentials()), "");
    let query = action.query_mut();
    query.insert("versions", "");
    query.insert("prefix", object.to_owned());
    let text = target.call(WHAT, action, &[], Payload::None)?.text(WHAT)?;
    // The newest thousand; a prefix also matches longer names.
    let all = answer::versions_in(&text).ok_or_else(|| odd(WHAT, text!("odd.no_object_list")))?;
    let others = all.iter().filter(|own| own.object == object && own.id != version);
    let (markers, objects): (Vec<_>, Vec<_>) = others.partition(|own| own.is_marker);
    let is_deleted = |at: &str| markers.iter().any(|marker| *marker.modified >= *at);
    Ok(objects.iter().any(|own| !is_deleted(&own.modified)))
}

/// Deletes the object `own` recorded (module doc), unless what is there now `is_another`.
pub(super) fn delete(
    target: &S3Target,
    own: &Recorded,
    is_another: impl Fn(&RemoteStat) -> bool,
) -> Result<(), TargetError> {
    if let Some(version) = &own.stat.version {
        return delete_one(target, &own.object, &By::Version(version));
    }
    let now = target.head(&own.object, own.stat.crc64nvme.is_some())?;
    if !own.stat.matches(&now) || is_another(&now) {
        return Err(replaced(text!("call.delete")));
    }
    let by = match &now.version {
        Some(version) => By::Version(version),
        None if guard::is_amazon(&target.bucket) => By::Tag(&now.etag),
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
