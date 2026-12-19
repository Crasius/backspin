//! The connection test of an S3 target (`docs/architecture.md`, Cloud, Credentials and
//! settings, Connection test).
//!
//! One small object under the target's prefix, [`PROBE_NAME`], always the same name, so a key
//! without delete rights leaves one object behind and not one per test:
//! 1. it is written with its `Content-MD5` and its CRC64NVME. A target that does not take the
//!    checksum header gets the object again without it;
//! 2. a range of it is read back with `If-Match` on the `ETag` the write returned, and must be
//!    the bytes that were written;
//! 3. the target is asked what it holds: the size and the MD5 as `ETag`, and whether it
//!    returns the CRC64NVME it was given, which is what "stores a full-object CRC64NVME"
//!    means here;
//! 4. it is deleted, every version of it (`versions`): on a bucket that keeps versions a
//!    delete by name would leave each test's bytes behind. A refusal for lack of rights is no
//!    failure: the probe records that the key may not delete, and the app then offers only the
//!    local delete.
//!
//! Writing and reading must work; every other failure is the test's failure, in the words of
//! the call that failed.

use std::io::Cursor;

use super::{CHECKSUM_HEADER, S3Target, odd, place, takes_no_header, versions};
use crate::target::{ByteRange, Piece, Probe, Problem, RemoteRef, TargetError};
use crate::verify::{Crc64Nvme, Md5, bare_etag};

/// The probe object's name under the prefix.
const PROBE_NAME: &str = ".backspin-connection-test";
pub(super) const PROBE_BYTES: &[u8] = b"Backspin connection test. This object may be deleted.\n";
/// The range step 2 reads back: `connection test.`.
const PROBE_RANGE: ByteRange = ByteRange { start: 9, len: 16 };

/// Runs the connection test (module doc).
pub(super) fn probe(target: &S3Target) -> Result<Probe, TargetError> {
    let object = place::full_name(&target.prefix, PROBE_NAME)?;
    let crc = Crc64Nvme::of(PROBE_BYTES);
    let (etag, sent_checksum) = match put_probe(target, &object, Some(crc)) {
        Ok(etag) => (etag, true),
        Err(error) if takes_no_header(&error) => (put_probe(target, &object, None)?, false),
        Err(error) => return Err(error),
    };

    let remote = RemoteRef { object: object.clone(), etag: Some(etag) };
    let mut read = [0_u8; PROBE_BYTES.len()];
    let got = target.get(&remote, PROBE_RANGE, &mut read)?;
    let from = usize::try_from(PROBE_RANGE.start).unwrap_or(usize::MAX);
    let expected = PROBE_BYTES.get(from..from.saturating_add(got));
    if got == 0 || read.get(..got) != expected {
        return Err(odd("Reading the test object", "a range read returned other bytes"));
    }

    let stat = match target.head(&object, sent_checksum) {
        Err(error) if sent_checksum && takes_no_header(&error) => target.head(&object, false)?,
        other => other?,
    };
    let whole = stat.size.as_bytes() == u64::try_from(PROBE_BYTES.len()).unwrap_or(u64::MAX)
        && bare_etag(&stat.etag) == Md5::of(PROBE_BYTES).to_string();
    if !whole {
        return Err(odd("Asking for the test object", "its size or ETag is not the one written"));
    }
    let stores_crc64nvme = sent_checksum && stat.crc64nvme == Some(crc);

    let can_delete = match versions::delete_all(target, &object) {
        Ok(()) => true,
        Err(error) if error.is(Problem::KeysRefused) => false,
        Err(error) => return Err(error),
    };
    tracing::info!(
        "Connection test passed: {CHECKSUM_HEADER} stored: {stores_crc64nvme}, the key may delete: {can_delete}."
    );
    Ok(Probe { can_delete, stores_crc64nvme })
}

fn put_probe(
    target: &S3Target,
    object: &str,
    crc64nvme: Option<u64>,
) -> Result<String, TargetError> {
    let mut body = Cursor::new(PROBE_BYTES);
    let piece = Piece {
        number: 1,
        len: u64::try_from(PROBE_BYTES.len()).unwrap_or(u64::MAX),
        md5: Md5::of(PROBE_BYTES),
        crc64nvme,
        body: &mut body,
    };
    target.put(object, None, piece, crc64nvme.is_some())
}
