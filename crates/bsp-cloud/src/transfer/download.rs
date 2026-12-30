//! Bringing a clip's video back to this PC (`docs/architecture.md`, Cloud, The library's view:
//! the user's "bring back to this PC").
//!
//! [`Transfer::download`] reads the copy's object in ranges, each with the copy's `ETag`, so a
//! replaced object is an error and never a mix of two files. The bytes go to a temp file
//! beside the target path (`bsp_store::atomic` names it, so the library's scan skips one a
//! crash left), are hashed part by part with the cut an upload of that size uses
//! ([`PartPlan::cut`] with the transfer's part size), and the file takes its place only when its size and the `ETag`
//! that follows from the hashes equal the copy's, and its CRC64NVME where the copy records
//! one. Then it gets the modified time the copy records, so the library still sees the video
//! the copy is of (`CloudCopy::matches_video`) and does not upload it again.
//!
//! A copy that is not verified has an `ETag` of another kind; its download is checked by size
//! only and reported as [`Downloaded::proven`] `false`.
//!
//! The caller's `told` hears the bytes done of the copy's size after every read, on the
//! downloading thread: the job's progress for the app (`Transfer::download_told`).

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use crate::CloudCopy;
use bsp_i18n::text;
use bsp_model::units::ByteSize;

use super::{PartPlan, Transfer, TransferError};
use crate::target::{ByteRange, RemoteRef};
use crate::verify::{Crc64Nvme, Md5, Mismatch, PartHasher, bare_etag, expected_etag, is_of_parts};

/// Bytes one ranged read asks for at most (our own).
const BLOCK: u64 = 4 << 20;

/// A finished download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Downloaded {
    pub size: ByteSize,
    /// The bytes were checked against the copy's `ETag` (module doc).
    pub proven: bool,
}

/// The downloads of a transfer: this module's half of what a [`Transfer`] does.
pub(super) struct Downloading<'t, 'a>(pub(super) &'t Transfer<'a>);

impl<'a> std::ops::Deref for Downloading<'_, 'a> {
    type Target = Transfer<'a>;

    fn deref(&self) -> &Transfer<'a> {
        self.0
    }
}

impl Downloading<'_, '_> {
    /// Downloads the video of `copy` to `dest` (module doc). On any failure `dest` is as it
    /// was and no temp file stays. `told` hears how far it is (module doc).
    pub(super) fn download(
        &self,
        copy: &CloudCopy,
        dest: &Path,
        told: &dyn Fn(u64, u64),
    ) -> Result<Downloaded, TransferError> {
        let temp =
            bsp_store::atomic::temp_path(dest).map_err(TransferError::file(text!("file.name")))?;
        if let Some(folder) = dest.parent() {
            fs::create_dir_all(folder).map_err(TransferError::file(text!("file.make_folder")))?;
        }
        let fetched = self.fetch(copy, &temp, told).and_then(|proven| {
            fs::rename(&temp, dest).map_err(TransferError::file(text!("file.place")))?;
            Ok(Downloaded { size: copy.size, proven })
        });
        if fetched.is_err() {
            // The download already failed; a temp file that stays is skipped by every reader.
            let _left_behind = fs::remove_file(&temp);
        }
        fetched
    }

    /// Reads the object into `temp` and checks it; whether the bytes are proven.
    fn fetch(
        &self,
        copy: &CloudCopy,
        temp: &Path,
        told: &dyn Fn(u64, u64),
    ) -> Result<bool, TransferError> {
        let remote = RemoteRef::of_copy(copy);
        let plan = PartPlan::cut(copy.size, self.part_size.as_bytes());
        let mut file = File::create_new(temp).map_err(TransferError::file(text!("file.create")))?;
        let mut buffer = vec![0_u8; usize::try_from(BLOCK).unwrap_or(usize::MAX)];
        let mut backoff = self.backoff();
        let mut md5s = Vec::new();
        let mut crc = Crc64Nvme::new();
        let total = copy.size.as_bytes();
        self.progress.begin(0, total);
        told(0, total);
        for number in 1..=plan.count() {
            let Some(part) = plan.part(number) else { break };
            let mut hasher = PartHasher::new();
            let mut at = part.start;
            let end = part.start + part.len;
            while at < end {
                let want = (end - at).min(BLOCK);
                let into = buffer.get_mut(..usize::try_from(want).unwrap_or(0)).unwrap_or_default();
                let range = ByteRange { start: at, len: want };
                let read = self.attempt(&mut backoff, text!("call.read"), || {
                    self.target.read(&remote, range, &mut *into)
                })?;
                let bytes = into.get(..read).filter(|bytes| !bytes.is_empty());
                let bytes = bytes.ok_or(TransferError::WrongCopy(Mismatch::Size))?;
                hasher.update(bytes);
                crc.update(bytes);
                file.write_all(bytes).map_err(TransferError::file(text!("file.write")))?;
                self.progress.add(u64::try_from(read).unwrap_or(0));
                at += u64::try_from(read).unwrap_or(0);
                told(at.min(total), total);
            }
            md5s.push(hasher.finish());
        }
        let proven = check(copy, &md5s, &plan, crc.value())?;
        let modified = UNIX_EPOCH
            + Duration::from_millis(
                u64::try_from(copy.file_modified.as_unix_millis()).unwrap_or(0),
            );
        file.sync_all()
            .and_then(|()| file.set_modified(modified))
            .map_err(TransferError::file(text!("file.finish")))?;
        Ok(proven)
    }
}

/// Holds the downloaded bytes against the copy (module doc); whether they are proven.
fn check(copy: &CloudCopy, md5s: &[Md5], plan: &PartPlan, crc: u64) -> Result<bool, TransferError> {
    if copy.crc64nvme.is_some_and(|recorded| recorded != crc) {
        return Err(TransferError::WrongCopy(Mismatch::Checksum));
    }
    let single = plan.is_single() && !is_of_parts(&copy.etag);
    // Its checksum proves a copy whose `ETag` says nothing about its bytes.
    let proven = copy.crc64nvme.is_some() || expected_etag(md5s, single) == bare_etag(&copy.etag);
    if !proven && copy.verified {
        return Err(TransferError::WrongCopy(Mismatch::Etag));
    }
    Ok(proven)
}
