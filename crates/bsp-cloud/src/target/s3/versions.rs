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
//!
//! # Many at once
//! `DeleteObjects` takes up to [`MANY`] versions with one call, and its answer names each that is gone
//! and each that is not, with the reason \[docs:
//! <https://docs.aws.amazon.com/AmazonS3/latest/API/API_DeleteObjects.html>,
//! <https://www.backblaze.com/apidocs/s3-delete-objects>\]. Only what it names as gone counts as gone. A
//! record without a version, an object the answer says nothing of, and every one at a service that
//! refuses the call go one by one as above.
//!
//! A wrong word about what is gone would cost clips, so the call goes only to the services in
//! [`PROVEN`], where `tests/b2_live.rs` held the answer against what the bucket had after it. Backblaze B2 on
//! 2026-12-31: one call took every version it named and said so of each. A newer version under one of the
//! names stayed, and so did an object whose version id stood beside another object's name.

use std::collections::{BTreeMap, BTreeSet};

use bsp_i18n::{Text, text};
use rusty_s3::actions::ObjectIdentifier;
use rusty_s3::{Bucket, S3Action as _};

use super::answer::{deleted_in, error_in};
use super::wire::Payload;
use super::{S3Target, over, replaced};
use crate::target::{ErrorClass, Problem, Recorded, TargetError, names};

/// Objects of one `DeleteObjects` (module doc, Many at once).
const MANY: usize = 1000;
/// The ends of the hosts of the services whose `DeleteObjects` was proven (module doc, Many at once).
const PROVEN: [&str; 1] = [".backblazeb2.com"];

/// Whether many objects of `bucket` go with one call (module doc, Many at once).
pub(super) fn is_proven(bucket: &Bucket) -> bool {
    PROVEN.iter().any(|end| over::host_of(bucket).ends_with(end))
}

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

/// [`delete`] of each of `own` (module doc, Many at once).
pub(super) fn delete_many(target: &S3Target, own: &[Recorded]) -> Vec<Result<(), TargetError>> {
    let versions = own.iter().filter_map(|own| {
        let version_id = Some(own.stat.version.clone()?);
        Some(ObjectIdentifier { key: own.object.clone(), version_id })
    });
    let versions: Vec<ObjectIdentifier> = versions.collect();
    let mut said = BTreeMap::new();
    for many in versions.chunks(MANY) {
        match delete_these(target, many) {
            // A word about an object nobody asked for says nothing of the one that was meant.
            Ok(own) => {
                let asked: BTreeSet<_> = many.iter().map(named).collect();
                said.extend(own.into_iter().filter(|(own, _)| asked.contains(own)));
            }
            // Asked for one by one it would be no better now.
            Err(error) if error.class() == ErrorClass::Later => {
                said.extend(many.iter().map(|own| (named(own), Err(error.clone()))));
            }
            Err(error) => {
                tracing::debug!("The objects go one by one: {error}");
                break;
            }
        }
    }
    let each = own.iter().map(|own| {
        let version = own.stat.version.clone();
        let said = version.and_then(|own_id| said.remove(&(own.object.clone(), own_id)));
        said.unwrap_or_else(|| delete(target, own))
    });
    each.collect()
}

fn named(own: &ObjectIdentifier) -> (String, String) {
    (own.key.clone(), own.version_id.clone().unwrap_or_default())
}

type Said = BTreeMap<(String, String), Result<(), TargetError>>;

/// One `DeleteObjects`; what its answer says of each version.
fn delete_these(target: &S3Target, many: &[ObjectIdentifier]) -> Result<Said, TargetError> {
    const WHAT: Text = text!("call.delete");
    let action = target.bucket.delete_objects(Some(target.wire.credentials()), many.iter());
    let (body, md5) = action.clone().body_with_md5();
    let headers = [("content-md5", md5.as_str())];
    let answer = target.call(WHAT, action, &headers, Payload::Bytes(body.as_bytes()))?;
    let text = answer.text(WHAT)?;
    match error_in(WHAT, 200, &text).filter(|_| !text.contains("<DeleteResult")) {
        Some(error) => Err(error),
        None => Ok(deleted_in(WHAT, &text).collect()),
    }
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
