//! [`Layout`]: what a walk of a file found, kept so that the file opens without a second walk.
//!
//! Opening a fragmented recording reads the header of every top-level box and the body of every
//! `moof`, spread over the whole file. From a disk that is cheap; over ranged reads from a bucket
//! it would fetch a block per fragment, most of the file (`docs/architecture.md`, Playing from
//! the bucket). So the uploader walks the recording once on this PC, stores the layout beside the
//! object, and the remote source opens from it: [`Mp4File::from_layout`](super::Mp4File) reads no
//! byte of the object.
//!
//! - **What it holds:** the offset and the body of `moov` and of every `moof` the walk took, in
//!   file order, and whether the walk dropped a torn tail. The bodies go through the same parser
//!   as in a walk, so a file opened from its layout equals the file opened from its bytes. Sample
//!   bytes are not in it.
//! - **Size:** the file's index. A `moof` of this crate holds 12 bytes per video sample and 8 per
//!   audio sample (`write::moof`), so a recording at 144 fps with two audio tracks costs about
//!   2.6 KB of layout per second, 9 MB per hour (computed from those sizes, not measured on a
//!   long recording); the fixture's `moov` and three fragments make 4 KB (`layout_tests`).
//! - **Bound to one object:** the layout carries the length and the [`SourceIdentity`] of the
//!   source it was walked from, and opens only a source with both. The uploader walks the local
//!   file and the player reads the remote object, whose identity is another one (an entity tag
//!   against file times), so the uploader re-binds the layout with [`Layout::bound_to`] once it
//!   has verified that the object holds the file's bytes.
//! - **Stored form** ([`Layout::encode`], [`Layout::decode`]): big-endian, a magic and a version,
//!   then the fields in order. It is data from outside the process (RS-DONT-04): every length is
//!   checked against the bytes left and against the reader's own limits, and nothing is reserved
//!   from a count alone.
//!
//! ```text
//! "BSPL" | version u32 | length u64 | truncated u8 | identity: u32 length, bytes
//!        | count u32 | count x ( kind u8 (0 moov, 1 moof) | offset u64 | u32 length, body )
//! ```

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use crate::boxes::Reader;
use crate::error::{MediaError, Result};
use crate::read::source::{ByteSource, SourceIdentity};
use crate::read::walk::{Assembly, BoxKind, LaidBox, walk};

const MAGIC: &[u8; 4] = b"BSPL";
const VERSION: u32 = 1;
/// The bytes of a stored box before its body: kind, offset, body length.
const BOX_HEAD: usize = 13;

/// The index boxes of one file, with where they stand (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    len: u64,
    identity: SourceIdentity,
    truncated: bool,
    boxes: Vec<LaidBox>,
}

impl Layout {
    /// Walks `source` as [`Mp4File::from_source`](super::Mp4File::from_source) does and keeps
    /// what the walk used. A file that does not open has no layout: the error is the open's.
    pub fn walk(source: &dyn ByteSource) -> Result<Self> {
        let mut assembly = Assembly::new(source.len());
        let mut boxes = Vec::new();
        walk(source, &mut assembly, Some(&mut boxes))?;
        let truncated = assembly.finish()?.truncated;
        Ok(Self { len: source.len(), identity: source.identity().clone(), truncated, boxes })
    }

    /// The length of the object this layout describes.
    pub fn object_len(&self) -> u64 {
        self.len
    }

    /// The identity of the object this layout describes.
    pub fn identity(&self) -> &SourceIdentity {
        &self.identity
    }

    /// This layout for an object with the same bytes under another identity (module doc, Bound
    /// to one object). The caller has verified that the bytes are the same.
    #[must_use]
    pub fn bound_to(self, identity: SourceIdentity) -> Self {
        Self { identity, ..self }
    }

    /// Whether `source` is the object this layout was made for.
    pub fn describes(&self, source: &dyn ByteSource) -> bool {
        self.len == source.len() && self.identity == *source.identity()
    }

    /// Hands the kept boxes to `assembly`, as the walk did.
    pub(super) fn replay(&self, assembly: &mut Assembly) -> Result<()> {
        if self.truncated {
            assembly.mark_truncated();
        }
        for laid in &self.boxes {
            if !assembly.take(laid.kind, laid.offset, &laid.body)? {
                assembly.mark_truncated();
                break;
            }
        }
        Ok(())
    }

    /// The stored form (module doc). `TooLarge` for a layout whose counts do not fit it, which
    /// no file below 32 GiB of index boxes makes.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let bodies: usize = self.boxes.iter().map(|laid| BOX_HEAD + laid.body.len()).sum();
        let mut out = Vec::with_capacity(29 + self.identity.as_bytes().len() + bodies);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&VERSION.to_be_bytes());
        out.extend_from_slice(&self.len.to_be_bytes());
        out.push(u8::from(self.truncated));
        put_bytes(&mut out, self.identity.as_bytes())?;
        put_len(&mut out, self.boxes.len())?;
        for laid in &self.boxes {
            out.push(match laid.kind {
                BoxKind::Moov => 0,
                BoxKind::Moof => 1,
            });
            out.extend_from_slice(&laid.offset.to_be_bytes());
            put_bytes(&mut out, &laid.body)?;
        }
        Ok(out)
    }

    /// Reads a stored layout; anything but a whole layout of this version is an error.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        if r.bytes(MAGIC.len()).map_err(|_| MediaError::Truncated("layout"))? != MAGIC {
            return Err(MediaError::Malformed("layout magic"));
        }
        if r.u32()? != VERSION {
            return Err(MediaError::Unsupported("layout version"));
        }
        let len = r.u64()?;
        let truncated = match r.u8()? {
            0 => false,
            1 => true,
            _ => return Err(MediaError::Malformed("layout flag")),
        };
        let identity = r.count(1)?;
        let identity = SourceIdentity::new(r.bytes(identity)?)
            .ok_or(MediaError::TooLarge("layout identity"))?;
        let count = r.count(BOX_HEAD)?;
        let mut boxes = Vec::with_capacity(count);
        for _ in 0..count {
            let kind = match r.u8()? {
                0 => BoxKind::Moov,
                1 => BoxKind::Moof,
                _ => return Err(MediaError::Malformed("layout box kind")),
            };
            let offset = r.u64()?;
            let body = r.count(1)?;
            if u64::try_from(body).unwrap_or(u64::MAX) > kind.limit() {
                return Err(MediaError::TooLarge("layout box"));
            }
            boxes.push(LaidBox { kind, offset, body: r.bytes(body)?.to_vec() });
        }
        if r.remaining() != 0 {
            return Err(MediaError::Malformed("bytes after the layout"));
        }
        Ok(Self { len, identity, truncated, boxes })
    }
}

/// A count or a length as the stored form's `u32`.
fn put_len(out: &mut Vec<u8>, len: usize) -> Result<()> {
    let len = u32::try_from(len).map_err(|_| MediaError::TooLarge("layout"))?;
    out.extend_from_slice(&len.to_be_bytes());
    Ok(())
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) -> Result<()> {
    put_len(out, bytes.len())?;
    out.extend_from_slice(bytes);
    Ok(())
}
