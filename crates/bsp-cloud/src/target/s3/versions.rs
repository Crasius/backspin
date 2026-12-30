//! Deleting an object on a bucket that keeps versions.
//!
//! Backblaze B2 keeps every version of an object, always. A `DeleteObject` by name frees
//! nothing there: it puts a delete marker in front of the versions, which stay and are paid
//! for; only a `DeleteObject` with a `versionId` removes bytes \[docs:
//! <https://www.backblaze.com/apidocs/s3-delete-object>;
//! <https://www.backblaze.com/apidocs/introduction-to-the-s3-compatible-api>, Differences from
//! AWS S3\]. Amazon S3 and `MinIO` do the same on a bucket with versioning switched on.
//!
//! So a delete here removes all there is of the name ([`delete_all`]), and with the object's `ETag` no
//! more than that object and what it replaced (below):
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
//! # Another PC's object under the same name
//! Several PCs may write to one bucket. With the `ETag` of the object that is meant, a delete takes
//! that version and those before it, which it replaced; what came after it is not ours and stays, with
//! the markers ([`Problem::Replaced`]). Where the versions are not listed, the object's own `ETag` is
//! looked at right before.
//!
//! An object that is not there is deleted. Measured against `MinIO`, the end-to-end check
//! on a bucket without versioning and on one with it: after the run the versioned bucket lists
//! no version and no marker. Measured against a B2 bucket (`tests/b2_live.rs`): after
//! `Target::delete` the object lists 0 versions and 0
//! delete markers, and no run leaves anything under `backspin-e2e/`.

use bsp_i18n::{Text, text};
use rusty_s3::S3Action as _;

use super::answer::Version;
use super::wire::Payload;
use super::{S3Target, answer, odd};
use crate::target::{Problem, TargetError};
use crate::verify::bare_etag;

/// The header a target that keeps versions names an object's version in.
const VERSION_HEADER: &str = "x-amz-version-id";
/// The id of the one version an object has in a bucket without versioning.
const NO_VERSION: &str = "null";

/// Deletes `object`: every version of it, or with `etag` the one that has it and those before (module
/// doc).
pub(super) fn delete_all(
    target: &S3Target,
    object: &str,
    etag: Option<&str>,
) -> Result<(), TargetError> {
    let is_ours = |found: &str| etag.is_none_or(|own| bare_etag(own) == bare_etag(found));
    let replaced = || Err(TargetError::new(Problem::Replaced, text!("s3.replaced")));
    let all = match versions_of(target, object) {
        Ok(all) => all,
        Err(error) if not_listed(&error) => {
            return match current_version(target, object)? {
                Some((found, _)) if !is_ours(&found) => replaced(),
                Some((_, id)) => delete(target, object, id.as_deref()),
                None => delete(target, object, None),
            };
        }
        Err(error) => return Err(error),
    };
    let (versions, markers): (Vec<_>, Vec<_>) = all.iter().partition(|own| own.etag.is_some());
    let newer = versions.iter().position(|own| own.etag.as_deref().is_some_and(is_ours));
    let newer = newer.unwrap_or(versions.len());
    let markers = if newer == 0 { markers } else { Vec::new() };
    for own in versions.iter().skip(newer).chain(&markers) {
        delete(target, object, Some(own.id.as_str()).filter(|id| *id != NO_VERSION))?;
    }
    if newer > 0 {
        return replaced();
    }
    // Where neither is listed, the name itself (module doc, step 3).
    if all.is_empty() { delete(target, object, None) } else { Ok(()) }
}

/// Whether a failed listing means "ask the object instead" (module doc, step 2).
fn not_listed(error: &TargetError) -> bool {
    matches!(error.problem, Problem::Unsupported | Problem::Rejected | Problem::KeysRefused)
}

/// `ListObjectVersions` of the name `object`, every page: its versions, newest first,
/// and its markers.
fn versions_of(target: &S3Target, object: &str) -> Result<Vec<Version>, TargetError> {
    const WHAT: Text = text!("call.versions");
    let mut all = Vec::new();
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
        all.extend(page.versions.into_iter().filter(|own| own.key == object));
        markers = page.next;
        if markers.is_none() {
            return Ok(all);
        }
    }
}

/// The `ETag` of `object` and the version `HeadObject` names for it, if it names one; `None` when
/// the object is not there.
fn current_version(
    target: &S3Target,
    object: &str,
) -> Result<Option<(String, Option<String>)>, TargetError> {
    let action = target.bucket.head_object(Some(target.wire.credentials()), object);
    match target.call(text!("call.ask"), action, &[], Payload::None) {
        Ok(answer) => {
            let etag = answer.header("etag").unwrap_or_default().to_owned();
            Ok(Some((etag, answer.header(VERSION_HEADER).map(str::to_owned))))
        }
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
