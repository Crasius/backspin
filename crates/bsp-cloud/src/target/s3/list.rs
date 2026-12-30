//! The objects a bucket holds under the target's folder ([`S3Target::objects`]): what a library that
//! lost its clips is filled from.
//!
//! `ListObjectsV2` \[docs: <https://docs.aws.amazon.com/AmazonS3/latest/API/API_ListObjectsV2.html>,
//! <https://www.backblaze.com/apidocs/s3-list-objects-v2>\], a signed GET on the bucket with
//! `list-type=2` as the other listings are (`super`, The calls), up to 1,000 objects a page. The
//! key needs the right to list the bucket.

use bsp_i18n::text;
use bsp_model::units::ByteSize;
use rusty_s3::S3Action as _;

use super::wire::Payload;
use super::{S3Target, answer, odd};
use crate::target::TargetError;

/// One object of the listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// Its whole name, the target's folder included.
    pub object: String,
    pub size: ByteSize,
    pub etag: String,
    /// When it was written, as the service spells it (ISO 8601 in UTC, so the text sorts by time).
    pub modified: String,
}

/// The objects under the target's folder.
pub(super) fn all(target: &S3Target) -> Result<Vec<Listed>, TargetError> {
    let folder =
        if target.prefix.is_empty() { String::new() } else { format!("{}/", target.prefix) };
    under(target, &folder)
}

/// Every page of the objects whose name begins with `prefix`.
pub(super) fn under(target: &S3Target, prefix: &str) -> Result<Vec<Listed>, TargetError> {
    let what = text!("call.objects");
    let mut objects = Vec::new();
    let mut next: Option<String> = None;
    loop {
        let mut action = target.bucket.get_object(Some(target.wire.credentials()), "");
        let query = action.query_mut();
        query.insert("list-type", "2");
        if !prefix.is_empty() {
            query.insert("prefix", prefix.to_owned());
        }
        if let Some(token) = next {
            query.insert("continuation-token", token);
        }
        let text = target.call(what, action, &[], Payload::None)?.text(what)?;
        let page =
            answer::objects_page(&text).ok_or_else(|| odd(what, text!("odd.no_object_list")))?;
        objects.extend(page.objects);
        next = page.next;
        if next.is_none() {
            return Ok(objects);
        }
    }
}
