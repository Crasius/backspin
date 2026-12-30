//! The layout object beside a long recording (`docs/architecture.md`, Cloud, Playing from the
//! bucket, Clips and long recordings).
//!
//! A fragmented recording opens by a read per fragment, which over ranged requests would fetch
//! most of the file. So the walk's result (`bsp_media::Layout`) lies beside the video as an
//! object of its own, `<video stem>.bsplayout` ([`layout_object`]), and the app opens the
//! recording from it without reading the video.
//!
//! - **The uploader's half:** [`layout_to_store`] walks the local file and binds the layout to
//!   the copy's identity ([`identity_of`]: the `ETag` without its quotes), which is the
//!   identity a reader of its [`Stream`](super::Stream) gives the source. It runs after the copy is
//!   verified, since the binding says "the object holds these bytes", and the bytes go up as the
//!   object [`layout_object`] names.
//! - **The app's half:** [`fetch_layout`] reads that object, whole, with ranged requests under
//!   the `ETag` its own `stat` returned. No layout object, or one that is not of this copy (an
//!   older upload's), is `None`: the recording then opens by its walk, slower and still right.
//!   A layout that does not decode is `None` too, with a line in the log.

use std::path::Path;

use crate::CloudCopy;
use bsp_media::{FileSource, Layout, MediaError, SourceIdentity};

use crate::target::{Target, TargetError, read_whole};
use crate::verify::bare_etag;

/// The extension of a layout object and of nothing else in a bucket.
pub const LAYOUT_EXTENSION: &str = "bsplayout";
/// The largest layout object the app reads (our own): `bsp_media::Layout` puts an hour of
/// recording at about 9 MB, so this is a day of it.
const LARGEST: u64 = 256 << 20;

/// The name of the layout object of `copy`, beside its video.
pub fn layout_object(copy: &CloudCopy) -> Option<String> {
    copy.sibling(LAYOUT_EXTENSION)
}

/// The identity of the object `copy` records, as the source of its stream has it.
pub fn identity_of(copy: &CloudCopy) -> Option<SourceIdentity> {
    SourceIdentity::new(bare_etag(&copy.etag).as_bytes())
}

/// The bytes of the layout object for the verified `copy` of the file at `video` (module doc,
/// The uploader's half).
pub fn layout_to_store(video: &Path, copy: &CloudCopy) -> Result<Vec<u8>, MediaError> {
    layout_from(Layout::walk(&FileSource::open(video)?)?, copy)
}

/// The same from the `layout` of another copy of that video ([`fetch_layout`]).
pub fn layout_from(layout: Layout, copy: &CloudCopy) -> Result<Vec<u8>, MediaError> {
    let identity = identity_of(copy).ok_or(MediaError::TooLarge("layout identity"))?;
    layout.bound_to(identity).encode()
}

/// The stored layout of `copy`, when there is one of this copy (module doc, The app's half).
pub fn fetch_layout(target: &dyn Target, copy: &CloudCopy) -> Result<Option<Layout>, TargetError> {
    let (Some(object), Some(identity)) = (layout_object(copy), identity_of(copy)) else {
        return Ok(None);
    };
    let Some(bytes) = read_whole(target, &object, LARGEST)? else { return Ok(None) };
    let layout = match Layout::decode(&bytes) {
        Ok(layout) => layout,
        Err(error) => {
            tracing::warn!("cloud: the layout object {} does not read: {error}", object);
            return Ok(None);
        }
    };
    let of_this_copy =
        layout.object_len() == copy.size.as_bytes() && *layout.identity() == identity;
    Ok(of_this_copy.then_some(layout))
}
