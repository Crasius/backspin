//! The connection test of an S3 target (`docs/architecture.md`, Cloud, Credentials and
//! settings, Connection test).
//!
//! One small object under the target's prefix, [`PROBE_NAME`], always the same name, so a key
//! without delete rights leaves one object behind and not one per test:
//! 1. it is written with its `Content-MD5` and its CRC64NVME. A target that does not take the
//!    checksum header gets the object again without it;
//! 2. a range of it is read back with `If-Match` on the `ETag` the write returned, and must be
//!    the bytes that were written;
//! 3. the target is asked what it holds: the size, and whether it returns the CRC64NVME it was
//!    given, which is what "stores a full-object CRC64NVME" means here. One that does not has to
//!    name the MD5 as `ETag`; with a KMS key as its default encryption a bucket never does
//!    (`crate::verify`, The proof);
//! 4. a target that does gets the object once more, as an upload in parts without any sum. One that
//!    returns the CRC64NVME of that object too sums up everything by itself, and proves uploads in
//!    parts by it ([`Proof::Checksum`]); any other gets each part's sums ahead, also when this step
//!    fails. Where the `ETag` was no MD5 nothing else could prove a part, so there the test fails too;
//! 5. what the test wrote is deleted, on a bucket that keeps versions each of them (`versions`). A
//!    refusal for lack of rights is no failure: the probe records that the key may not delete, and
//!    the app then offers only the local delete.
//!
//! Writing and reading must work; every other failure is the test's failure, in the words of
//! the call that failed.

use std::io::Cursor;

use bsp_i18n::text;

use super::{CHECKSUM_HEADER, S3Target, odd, place, takes_no_header, versions};
use crate::target::{
    ByteRange, ObjectPlan, Piece, Probe, Problem, Proof, Recorded, RemoteRef, RemoteStat,
    Target as _, TargetError,
};
use crate::verify::{Crc64Nvme, Md5, bare_etag};
use bsp_model::units::ByteSize;

/// The probe object's name under the prefix.
const PROBE_NAME: &str = ".backspin-connection-test";
pub(super) const PROBE_BYTES: &[u8] = b"Backspin connection test. This object may be deleted.\n";
const LEN: u64 = PROBE_BYTES.len() as u64;
/// The range step 2 reads back: `connection test.`.
const PROBE_RANGE: ByteRange = ByteRange { start: 9, len: 16 };

/// Runs the connection test (module doc).
pub(super) fn probe(target: &S3Target) -> Result<Probe, TargetError> {
    let object = place::full_name(&target.prefix, PROBE_NAME)?;
    let crc = Crc64Nvme::of(PROBE_BYTES);
    let (own, sent_checksum) = match put_probe(target, &object, Some(crc)) {
        Ok(own) => (own, true),
        Err(error) if takes_no_header(&error) => (put_probe(target, &object, None)?, false),
        Err(error) => return Err(error),
    };

    let remote = RemoteRef::of(&own);
    let mut read = [0_u8; PROBE_BYTES.len()];
    let got = target.get(&remote, PROBE_RANGE, &mut read)?;
    let from = usize::try_from(PROBE_RANGE.start).unwrap_or(usize::MAX);
    let expected = PROBE_BYTES.get(from..from.saturating_add(got));
    if got == 0 || read.get(..got) != expected {
        return Err(odd(text!("call.read_test"), text!("odd.other_bytes")));
    }

    let stat = match target.head(&object, sent_checksum) {
        Err(error) if sent_checksum && takes_no_header(&error) => target.head(&object, false)?,
        other => other?,
    };
    let stores_crc64nvme = sent_checksum && stat.crc64nvme == Some(crc);
    let is_md5 = bare_etag(&stat.etag) == Md5::of(PROBE_BYTES).to_string();
    let not_written = || odd(text!("call.ask_test"), text!("odd.not_written"));
    if stat.size.as_bytes() != LEN || !(stores_crc64nvme || is_md5) {
        return Err(not_written());
    }

    let mut made = vec![own];
    let mut proof = Proof::Ahead;
    if stores_crc64nvme {
        match made_of_parts(target, &object) {
            Ok(own) => {
                if own.stat.crc64nvme == Some(crc) {
                    proof = Proof::Checksum;
                }
                made.push(own);
            }
            Err(error) if !is_md5 => return Err(error),
            Err(error) => {
                tracing::info!("The target did not take the test's upload in parts: {error}");
            }
        }
    }
    if !is_md5 && proof != Proof::Checksum {
        return Err(not_written());
    }
    let can_delete = match clear(target, made) {
        Ok(()) => true,
        Err(error) if error.is(Problem::KeysRefused) => false,
        Err(error) => return Err(error),
    };
    tracing::info!(
        "Connection test passed: {CHECKSUM_HEADER} stored: {stores_crc64nvme}, parts are proven by {proof:?}, the key may delete: {can_delete}."
    );
    Ok(Probe { can_delete, stores_crc64nvme, proof })
}

/// Deletes the objects the test `made`, one after the other under one name: each where the bucket
/// keeps versions, else the last one, which took the place of the others.
fn clear(target: &S3Target, made: Vec<Recorded>) -> Result<(), TargetError> {
    let last = made.len().saturating_sub(1);
    let is_there = |(at, own): &(usize, Recorded)| *at == last || own.stat.version.is_some();
    made.into_iter()
        .enumerate()
        .filter(is_there)
        .try_for_each(|(_, own)| versions::delete(target, &own))
}

/// The object an upload in parts makes, with the checksum the target has of it by itself (module doc,
/// step 4).
fn made_of_parts(target: &S3Target, object: &str) -> Result<Recorded, TargetError> {
    let size = ByteSize::from_bytes(LEN);
    let plan = ObjectPlan {
        name: object.to_owned(),
        is_full_name: true,
        size,
        // One part, and still an upload in parts.
        part_size: ByteSize::from_bytes(LEN - 1),
        checksum: false,
        over: None,
    };
    let stat = target.begin(&plan, None).and_then(|session| {
        let mut body = Cursor::new(PROBE_BYTES);
        let piece =
            Piece { number: 1, len: LEN, md5: None, crc64nvme: None, body: &mut body, cut: None };
        let sent = target.send(&session, piece);
        // In the place of the object that is there, which is the test's own.
        if let Err(error) = sent.and_then(|done| target.finish(&session, &[done], None)) {
            if let Err(error) = target.abort(&session) {
                tracing::warn!("The test's unfinished upload stays on the target: {error}");
            }
            return Err(error);
        }
        target.head(object, true)
    })?;
    Ok(Recorded { object: object.to_owned(), stat })
}

fn put_probe(
    target: &S3Target,
    object: &str,
    crc64nvme: Option<u64>,
) -> Result<Recorded, TargetError> {
    let mut body = Cursor::new(PROBE_BYTES);
    let piece = Piece {
        number: 1,
        len: LEN,
        md5: Some(Md5::of(PROBE_BYTES)),
        crc64nvme,
        body: &mut body,
        cut: None,
    };
    let put = target.put(object, None, piece, (crc64nvme.is_some(), None))?;
    let size = ByteSize::from_bytes(LEN);
    let stat = RemoteStat { size, etag: put.etag, version: put.version, ..RemoteStat::default() };
    Ok(Recorded { object: object.to_owned(), stat })
}
