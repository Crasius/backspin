//! What was sent against what the target holds (`docs/architecture.md`, Cloud, Verify, then
//! keep or remove).
//!
//! # The proof
//! What proves the parts of a file is the target's to show ([`crate::target::Proof`]). One that keeps
//! the CRC64NVME of every object is asked for it, and no MD5 is made. For any other every part is
//! hashed with MD5 and sent with `Content-MD5`, so the target refuses a part that arrived damaged. From the MD5s that were sent follows the `ETag`
//! an S3 target must report ([`expected_etag`]): the MD5 itself for one `PutObject`, the MD5 of the
//! parts' binary MD5s, a dash and the part count for a multipart upload \[docs\]. A copy is
//! **verified** when the target reports the file's size and that `ETag`, and, for a target whose
//! connection test showed that it stores a full-object CRC64NVME, that checksum too ([`judge`]).
//!
//! A target that answers with another kind of `ETag` (server-side encryption with its own
//! keys, a gateway) gives an **unverified** copy: recorded, shown as such, never a reason to
//! remove anything. A size that differs, or an `ETag` of the expected kind with another value,
//! is no copy at all ([`Verdict::Wrong`]); the upload failed.
//!
//! # Removal
//! [`removal`] is the one home of the rule that lets a video leave this PC: the target proves
//! an unchanged copy and reads ranges, the user set it to remove, the copy is verified, the
//! local file still has the length and time it was read with, and the target still reports
//! what the copy records. Anything else keeps the file, with the reason.
//!
//! # CRC64NVME
//! [`Crc64Nvme`] is the CRC-64/NVME of the checksum headers (`x-amz-checksum-crc64nvme`):
//! reflected polynomial `0x9A6C9329AC4BC9B5`, initial value and final xor all ones \[docs: the
//! catalogue of parametrised CRC algorithms; its check value is this module's test\]. Eight
//! tables of 256 entries, built at compile time, take eight bytes a step. A crate for it would
//! bring SIMD kernels for a rate the line never reaches (RS-AGENT-07).
//!
//! # Joining
//! Parts go up side by side, so each is summed alone and the whole object's checksum is joined
//! from the parts' own ([`crc64_of_parts`]): the checksum of bytes `A` followed by `B` is the
//! one of `A`, moved on by the length of `B` in zero bytes, xor the one of `B`. Moving a
//! register on by `n` zero bytes is a multiplication by `x^(8n)` modulo the polynomial, found
//! by squaring, so a part of any length joins in about a hundred steps \[docs: zlib's
//! `crc32_combine`, the same rule for another polynomial; this module's test holds it against
//! the checksum of the joined bytes\].

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bsp_i18n::{Text, text};
use md5::{Digest as _, Md5 as Md5State};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::CloudCopy;
use crate::settings::AfterUpload;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

use crate::target::{RemoteStat, TargetTraits};

/// An MD5 digest; hex in the journal and in an `ETag`, base64 in `Content-MD5`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Md5([u8; 16]);

impl Md5 {
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// The digest of `bytes`.
    pub fn of(bytes: &[u8]) -> Self {
        Self(Md5State::digest(bytes).into())
    }

    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// The value of a `Content-MD5` header.
    pub fn to_base64(self) -> String {
        BASE64.encode(self.0)
    }

    /// The digest from 32 hex digits.
    pub fn from_hex(text: &str) -> Option<Self> {
        if text.len() != 32 || !text.is_ascii() {
            return None;
        }
        let mut bytes = [0_u8; 16];
        for (byte, pair) in bytes.iter_mut().zip(text.as_bytes().as_chunks::<2>().0) {
            let pair = std::str::from_utf8(pair).ok()?;
            *byte = u8::from_str_radix(pair, 16).ok()?;
        }
        Some(Self(bytes))
    }
}

/// 32 lowercase hex digits.
impl fmt::Display for Md5 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for Md5 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Md5({self})")
    }
}

impl Serialize for Md5 {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Md5 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        Self::from_hex(&text).ok_or_else(|| serde::de::Error::custom("not 32 hex digits"))
    }
}

/// The `ETag` of the parts' own MD5s, for an object of several; `None` when one has none.
pub fn etag_of_parts(parts: &[Option<Md5>], single: bool) -> Option<String> {
    let parts: Option<Vec<Md5>> = parts.iter().copied().collect();
    parts.map(|parts| expected_etag(&parts, single))
}

/// The MD5 of a part while it is read.
#[derive(Default)]
pub struct PartHasher(Md5State);

impl PartHasher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    pub fn finish(self) -> Md5 {
        Md5(self.0.finalize().into())
    }
}

/// The `ETag` an S3 target reports for an object made of `parts`, without quotes (module doc,
/// The proof). `single` is one `PutObject`, whose `ETag` is the MD5 of its one part.
pub fn expected_etag(parts: &[Md5], single: bool) -> String {
    match parts {
        [only] if single => only.to_string(),
        parts => {
            let mut of_parts = PartHasher::new();
            for part in parts {
                of_parts.update(part.as_bytes());
            }
            format!("{}-{}", of_parts.finish(), parts.len())
        }
    }
}

/// Whether `etag` is one of an object made of parts, also of a single one (`...-1`): a target may
/// take every object as a multipart upload.
pub fn is_of_parts(etag: &str) -> bool {
    etag.contains('-')
}

/// An `ETag` as targets and the sidecar spell it, reduced to what is compared: without the
/// weak mark, the quotes and upper case.
pub fn bare_etag(etag: &str) -> String {
    let etag = etag.trim();
    let etag = etag.strip_prefix("W/").unwrap_or(etag);
    etag.trim_matches('"').to_ascii_lowercase()
}

/// Whether a bare `ETag` has the form an MD5 or a multipart `ETag` has, so a differing value
/// means differing bytes, not another kind of `ETag`.
fn md5_kind(bare: &str) -> bool {
    let (digest, count) = bare.split_once('-').map_or((bare, None), |(d, c)| (d, Some(c)));
    let counted = count.is_none_or(|count| count.parse::<u32>().is_ok_and(|count| count > 0));
    Md5::from_hex(digest).is_some() && counted
}

/// What an upload sent, to hold against the target's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    pub size: ByteSize,
    /// [`expected_etag`] of the parts; none where the checksum is the proof.
    pub etag: Option<String>,
    /// The full-object CRC64NVME, when the target stores one.
    pub crc64nvme: Option<u64>,
}

/// What a finished upload is worth (module doc, The proof).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Verified,
    /// The target holds an object of the right size but cannot prove its bytes.
    Unverified(Doubt),
    /// The target holds something else than what was sent.
    Wrong(Mismatch),
}

/// Why a copy is unverified.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// The `ETag` is not an MD5 of the bytes (encryption with the target's keys, a gateway).
    OtherKindOfEtag,
    /// The target's connection test showed a stored CRC64NVME, and this object has none.
    ChecksumMissing,
}

/// How a copy differs from what was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mismatch {
    Size,
    Etag,
    Checksum,
}

impl Mismatch {
    pub const fn words(self) -> Text {
        match self {
            Self::Size => text!("copy.size"),
            Self::Etag => text!("copy.etag"),
            Self::Checksum => text!("copy.checksum"),
        }
    }
}

/// Holds what the target reports against what was sent.
pub fn judge(sent: &Sent, stat: &RemoteStat) -> Verdict {
    if stat.size != sent.size {
        return Verdict::Wrong(Mismatch::Size);
    }
    let reported = bare_etag(&stat.etag);
    if let Some(etag) = &sent.etag
        && reported != bare_etag(etag)
    {
        let kind = if md5_kind(&reported) {
            Verdict::Wrong(Mismatch::Etag)
        } else {
            Verdict::Unverified(Doubt::OtherKindOfEtag)
        };
        return kind;
    }
    match (sent.crc64nvme, stat.crc64nvme) {
        (Some(sent), Some(stored)) if sent != stored => Verdict::Wrong(Mismatch::Checksum),
        (Some(_), None) => Verdict::Unverified(Doubt::ChecksumMissing),
        // Neither an `ETag` nor a checksum to hold it against.
        (None, _) if sent.etag.is_none() => Verdict::Unverified(Doubt::ChecksumMissing),
        _ => Verdict::Verified,
    }
}

/// Why a video stays on this PC (module doc, Removal).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// The target cannot prove an unchanged copy or cannot read ranges.
    TargetCannotProve,
    /// The user set the target to keep the local file.
    OwnerKeeps,
    /// The copy is not verified.
    NotVerified,
    /// The local file is not the one that was read: its length or time changed.
    FileChanged,
    /// The target no longer reports what the copy records.
    TargetChanged,
}

impl Keep {
    pub const fn words(self) -> Text {
        match self {
            Self::TargetCannotProve => text!("keep.no_proof"),
            Self::OwnerKeeps => text!("keep.set_so"),
            Self::NotVerified => text!("keep.not_verified"),
            Self::FileChanged => text!("keep.file_changed"),
            Self::TargetChanged => text!("keep.target_changed"),
        }
    }
}

/// The local file as it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub size: ByteSize,
    pub modified: WallTime,
}

/// Whether the video of `copy` may leave this PC (module doc, Removal): `Ok` only when every
/// condition holds. `now` is the local file as it is, `stat` what the target reports now.
pub fn removal(
    traits: TargetTraits,
    after: AfterUpload,
    copy: &CloudCopy,
    now: FileStamp,
    stat: &RemoteStat,
) -> Result<(), Keep> {
    if !traits.lets_local_file_go() {
        return Err(Keep::TargetCannotProve);
    }
    if after != AfterUpload::Remove {
        return Err(Keep::OwnerKeeps);
    }
    if !copy.verified {
        return Err(Keep::NotVerified);
    }
    if !copy.matches_video(now.size, now.modified) {
        return Err(Keep::FileChanged);
    }
    if is_same_object(copy, stat) { Ok(()) } else { Err(Keep::TargetChanged) }
}

/// Whether the target reports the object `copy` records.
pub fn is_same_object(copy: &CloudCopy, stat: &RemoteStat) -> bool {
    stat.size == copy.size
        && bare_etag(&stat.etag) == bare_etag(&copy.etag)
        && (copy.crc64nvme.is_none() || stat.crc64nvme == copy.crc64nvme)
}

/// The running CRC-64/NVME of a byte stream (module doc, CRC64NVME).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crc64Nvme(u64);

impl Default for Crc64Nvme {
    fn default() -> Self {
        Self(!0)
    }
}

impl Crc64Nvme {
    pub fn new() -> Self {
        Self::default()
    }

    /// The checksum of `bytes`.
    pub fn of(bytes: &[u8]) -> u64 {
        let mut crc = Self::new();
        crc.update(bytes);
        crc.value()
    }

    pub fn update(&mut self, bytes: &[u8]) {
        let mut crc = self.0;
        let (eights, rest) = bytes.as_chunks::<8>();
        for eight in eights {
            let mixed = (crc ^ u64::from_le_bytes(*eight)).to_le_bytes();
            crc = TABLES
                .iter()
                .rev()
                .zip(mixed)
                .fold(0, |acc, (table, byte)| acc ^ entry(table, byte));
        }
        for &byte in rest {
            let low = crc.to_le_bytes()[0];
            crc = entry(&TABLES[0], low ^ byte) ^ (crc >> 8);
        }
        self.0 = crc;
    }

    /// The checksum of everything so far.
    pub const fn value(self) -> u64 {
        !self.0
    }

    /// The checksum of some bytes followed by `second_len` more, from the checksum of each
    /// (module doc, Joining).
    pub const fn joined(first: u64, second: u64, second_len: u64) -> u64 {
        times(x_to_the_bytes(second_len), first) ^ second
    }
}

/// The checksum of an object from its parts in order, each with its own checksum and length
/// (module doc, Joining); `None` without a part or when a part has no checksum.
pub fn crc64_of_parts(parts: impl IntoIterator<Item = (Option<u64>, u64)>) -> Option<u64> {
    let mut whole = None;
    for (crc, len) in parts {
        let crc = crc?;
        whole = Some(whole.map_or(crc, |before| Crc64Nvme::joined(before, crc, len)));
    }
    whole
}

/// `a` times `b` modulo the polynomial, both reflected: bit 63 is the power 0.
const fn times(a: u64, mut b: u64) -> u64 {
    let mut product = 0;
    let mut power = 1_u64 << 63;
    while power != 0 {
        if a & power != 0 {
            product ^= b;
        }
        power >>= 1;
        b = if b & 1 == 1 { (b >> 1) ^ POLY } else { b >> 1 };
    }
    product
}

/// `x` to the power of the bits in `len` bytes, modulo the polynomial: what `len` more bytes
/// move a register by.
const fn x_to_the_bytes(len: u64) -> u64 {
    let mut power = 1_u64 << 63;
    let mut square = 1_u64 << 62;
    let mut bits = len as u128 * 8;
    while bits != 0 {
        if bits & 1 == 1 {
            power = times(square, power);
        }
        square = times(square, square);
        bits >>= 1;
    }
    power
}

/// The value of an `x-amz-checksum-crc64nvme` header: base64 of the eight bytes, high first.
pub fn crc64_to_base64(crc: u64) -> String {
    BASE64.encode(crc.to_be_bytes())
}

/// The checksum of an `x-amz-checksum-crc64nvme` header; `None` for anything else.
pub fn crc64_from_base64(text: &str) -> Option<u64> {
    let bytes = BASE64.decode(text.trim()).ok()?;
    Some(u64::from_be_bytes(bytes.try_into().ok()?))
}

fn entry(table: &[u64; 256], byte: u8) -> u64 {
    table[usize::from(byte)]
}

/// CRC-64/NVME, reflected.
const POLY: u64 = 0x9A6C_9329_AC4B_C9B5;

/// `TABLES[k][b]` is the register after byte `b` and `k` zero bytes.
static TABLES: [[u64; 256]; 8] = tables();

const fn tables() -> [[u64; 256]; 8] {
    let mut tables = [[0_u64; 256]; 8];
    let mut byte = 0;
    while byte < 256 {
        let mut crc = byte as u64;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ POLY } else { crc >> 1 };
            bit += 1;
        }
        tables[0][byte] = crc;
        byte += 1;
    }
    let mut k = 1;
    while k < 8 {
        let mut byte = 0;
        while byte < 256 {
            let before = tables[k - 1][byte];
            tables[k][byte] = (before >> 8) ^ tables[0][(before & 0xff) as usize];
            byte += 1;
        }
        k += 1;
    }
    tables
}

#[cfg(test)]
#[path = "verify_tests.rs"]
mod tests;
