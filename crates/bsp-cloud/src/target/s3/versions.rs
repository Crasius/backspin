//! Deleting an object on a bucket that keeps versions.
//!
//! Backblaze B2 keeps every version of an object, always. A `DeleteObject` by name frees
//! nothing there: it puts a delete marker in front of the versions, which stay and are paid
//! for; only a `DeleteObject` with a `versionId` removes bytes \[docs:
//! <https://www.backblaze.com/apidocs/s3-delete-object>;
//! <https://www.backblaze.com/apidocs/introduction-to-the-s3-compatible-api>, Differences from
//! AWS S3\]. Amazon S3 and `MinIO` do the same on a bucket with versioning switched on.
//!
//! So a delete here removes all there is of the name ([`delete_all`]):
//! 1. `ListObjectVersions` with the object's name as the prefix names its versions and delete
//!    markers \[docs: <https://www.backblaze.com/apidocs/s3-list-object-versions>\]; each is
//!    deleted by its id. That also frees what an earlier upload of the same name left.
//! 2. A target without that listing, or a key that may not list, is asked for the object
//!    itself: `HeadObject` names the current version in `x-amz-version-id` \[docs:
//!    <https://www.backblaze.com/apidocs/s3-head-object>, example response\], and that one is
//!    deleted.
//! 3. Where neither names a version, the bucket keeps none, and the object is deleted by its
//!    name. The id `null` is what a bucket without versioning lists; it means the same.
//!
//! An object that is not there is deleted. Measured against `MinIO`, the end-to-end check
//! on a bucket without versioning and on one with it: after the run the versioned bucket lists
//! no version and no marker. Measured against a B2 bucket (`tests/b2_live.rs`): after
//! `Target::delete` the object lists 0 versions and 0
//! delete markers, and no run leaves anything under `backspin-e2e/`.

use bsp_i18n::{Text, text};
use rusty_s3::S3Action as _;

use super::wire::Payload;
use super::{S3Target, answer, odd};
use crate::target::{Problem, TargetError};

/// The header a target that keeps versions names an object's version in.
const VERSION_HEADER: &str = "x-amz-version-id";
/// The id of the one version an object has in a bucket without versioning.
const NO_VERSION: &str = "null";

/// Deletes every version of `object` (module doc).
pub(super) fn delete_all(target: &S3Target, object: &str) -> Result<(), TargetError> {
    let ids = match versions_of(target, object) {
        Ok(ids) => ids,
        Err(error) if not_listed(&error) => current_version(target, object)?.into_iter().collect(),
        Err(error) => return Err(error),
    };
    if ids.is_empty() {
        return delete(target, object, None);
    }
    for id in &ids {
        delete(target, object, Some(id.as_str()).filter(|id| *id != NO_VERSION))?;
    }
    Ok(())
}

/// Whether a failed listing means "ask the object instead" (module doc, step 2).
fn not_listed(error: &TargetError) -> bool {
    matches!(error.problem, Problem::Unsupported | Problem::Rejected | Problem::KeysRefused)
}

/// `ListObjectVersions` of the name `object`, every page: the ids of its versions and markers.
fn versions_of(target: &S3Target, object: &str) -> Result<Vec<String>, TargetError> {
    const WHAT: Text = text!("call.versions");
    let mut ids = Vec::new();
    let mut markers: Option<(String, String)> = None;
    loop {
        // The empty key is the bucket itself (`super`, The calls).
        let mut action = target.bucket.get_object(Some(target.wire.credentials()), "");
        let query = action.query_mut();
        query.insert("versions", "");
        query.insert("prefix", object);
        if let Some((key, id)) = &markers {
            query.insert("key-marker", key.as_str());
            query.insert("version-id-marker", id.as_str());
        }
        let text = target.call(WHAT, action, &[], Payload::None)?.text(WHAT)?;
        let page =
            answer::versions_page(&text).ok_or_else(|| odd(WHAT, text!("odd.no_version_list")))?;
        // A prefix also matches longer names; the object's versions are the ones of its name.
        ids.extend(page.versions.into_iter().filter(|(key, _)| key == object).map(|(_, id)| id));
        markers = page.next;
        if markers.is_none() {
            return Ok(ids);
        }
    }
}

/// The version `HeadObject` names for `object`; `None` when the object is not there or the
/// target names none.
fn current_version(target: &S3Target, object: &str) -> Result<Option<String>, TargetError> {
    let action = target.bucket.head_object(Some(target.wire.credentials()), object);
    match target.call(text!("call.ask"), action, &[], Payload::None) {
        Ok(answer) => Ok(answer.header(VERSION_HEADER).map(str::to_owned)),
        Err(error) if error.is(Problem::Missing) => Ok(None),
        Err(error) => Err(error),
    }
}

/// `DeleteObject` of one version, or by name alone.
fn delete(target: &S3Target, object: &str, version: Option<&str>) -> Result<(), TargetError> {
    let mut action = target.bucket.delete_object(Some(target.wire.credentials()), object);
    if let Some(version) = version {
        action.query_mut().insert("versionId", version);
    }
    match target.call(text!("call.delete"), action, &[], Payload::None) {
        Err(error) if error.is(Problem::Missing) => Ok(()),
        other => other.map(|_| ()),
    }
}
