//! What goes under a name that others may have had (`super::super`, A name that is taken): a file beside a
//! video that an earlier build sent. Everything else has a name that is given once, and nothing is looked at
//! for it.
//!
//! | Service | What it does |
//! |---|---|
//! | Amazon S3 | on `PutObject` and `CompleteMultipartUpload`, `If-Match` puts an object only in the place of the one with that `ETag`, `If-None-Match: *` only where there is none \[docs: <https://docs.aws.amazon.com/AmazonS3/latest/userguide/conditional-writes.html>\] |
//! | Cloudflare R2 | the same \[docs: <https://developers.cloudflare.com/r2/api/s3/api/>\] |
//! | any other | documents nothing. One that takes the place of another looks at it right before, and the moment between the two calls remains. A new one does not go: two PCs with a clip of one name would both find nothing there |

use bsp_i18n::Text;
use rusty_s3::Bucket;

use super::{Condition, S3Target};
use crate::target::{Over, Problem, TargetError};

/// Whether `bucket` is one of Amazon S3, which documents conditions for a delete too.
pub(super) fn is_amazon(bucket: &Bucket) -> bool {
    host_of(bucket).ends_with(".amazonaws.com")
}

/// Whether the service of `bucket` documents conditions for a write (module doc).
pub(super) fn is_documented(bucket: &Bucket) -> bool {
    is_amazon(bucket) || host_of(bucket).ends_with(".r2.cloudflarestorage.com")
}

pub(super) fn host_of(bucket: &Bucket) -> &str {
    bucket.base_url().host_str().unwrap_or_default()
}

/// The condition for the write `what` over `over` under `object`. `None` where the service documents none
/// and the object was looked at instead; `Err` when that is another one, and [`Problem::Unsupported`] when
/// there is none and has to be none (module doc).
pub(super) fn condition<'a>(
    target: &S3Target,
    what: Text,
    (object, over): (&str, &'a Over),
) -> Result<Option<Condition<'a>>, TargetError> {
    let own = match over {
        Over::Nothing if target.takes_conditions => return Ok(Some(("if-none-match", "*"))),
        Over::One(own) if target.takes_conditions => {
            return Ok(Some(("if-match", own.etag.as_str())));
        }
        Over::Nothing => None,
        Over::One(own) => Some(own),
    };
    match (target.head(object, own.is_some_and(|own| own.crc64nvme.is_some())), own) {
        (Ok(now), Some(own)) if own.matches(&now) => Ok(None),
        (Ok(_), _) => Err(TargetError::taken(what)),
        (Err(error), None) if error.is(Problem::Missing) => {
            Err(TargetError::new(Problem::Unsupported, what))
        }
        (Err(error), _) => Err(error),
    }
}

/// A write that found another object there, in the words of a name that is taken.
pub(super) fn refused(what: Text) -> impl Fn(TargetError) -> TargetError {
    move |error| if error.is(Problem::Replaced) { TargetError::taken(what) } else { error }
}

#[cfg(test)]
#[path = "over_tests.rs"]
mod tests;
