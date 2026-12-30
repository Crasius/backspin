//! What goes in the place of an object under a name that others may have had (`super::super`, A name that
//! is taken): a changed file beside a video that an earlier build sent. Everything else has a name that is
//! given once, and nothing is looked at for it.
//!
//! | Service | What it does |
//! |---|---|
//! | Amazon S3 | `If-Match` on `PutObject` and `CompleteMultipartUpload` puts an object only in the place of the one with that `ETag` \[docs: <https://docs.aws.amazon.com/AmazonS3/latest/userguide/conditional-writes.html>\] |
//! | Cloudflare R2 | the same \[docs: <https://developers.cloudflare.com/r2/api/s3/api/>\] |
//! | any other | documents nothing, so the object is looked at right before. The moment between the two calls remains |

use bsp_i18n::Text;
use rusty_s3::Bucket;

use super::{Condition, S3Target};
use crate::target::{Problem, RemoteStat, TargetError};

/// Whether `bucket` is one of Amazon S3, which documents conditions for a delete too.
pub(super) fn is_amazon(bucket: &Bucket) -> bool {
    host_of(bucket).ends_with(".amazonaws.com")
}

pub(super) fn host_of(bucket: &Bucket) -> &str {
    bucket.base_url().host_str().unwrap_or_default()
}

/// The condition for the write `what` in the place of `over` under `object`. `None` where the service
/// documents none and the object was looked at instead; `Err` when that is another one.
pub(super) fn condition<'a>(
    target: &S3Target,
    what: Text,
    (object, over): (&str, &'a RemoteStat),
) -> Result<Option<Condition<'a>>, TargetError> {
    let bucket = &target.bucket;
    if is_amazon(bucket) || host_of(bucket).ends_with(".r2.cloudflarestorage.com") {
        return Ok(Some(("if-match", over.etag.as_str())));
    }
    let now = target.head(object, over.crc64nvme.is_some())?;
    if over.matches(&now) { Ok(None) } else { Err(TargetError::taken(what)) }
}

/// A write that found another object there, in the words of a name that is taken.
pub(super) fn refused(what: Text) -> impl Fn(TargetError) -> TargetError {
    move |error| if error.is(Problem::Replaced) { TargetError::taken(what) } else { error }
}

#[cfg(test)]
#[path = "over_tests.rs"]
mod tests;
