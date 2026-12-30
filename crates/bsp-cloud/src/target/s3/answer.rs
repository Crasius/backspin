//! Reading what an S3 service answers: which failure a status and an error code are, and the
//! few XML fields the calls need that `rusty-s3` does not parse.
//!
//! # Failures
//! [`problem_of`] sorts an answer by its S3 error code first and its HTTP status second
//! \[docs: Amazon S3 API Reference, Error responses, for the codes; the compatible services
//! use the same names as far as their pages say\]. An unknown code falls to its
//! status, so a service with codes of its own is still sorted.
//!
//! [`describe`] makes the error's text from our own words for the problem, the status, the code,
//! reduced to letters and digits, and the service's own message ([`said`]): the code alone does not
//! tell a wrong key from a cap that was reached, since a service answers both with `AccessDenied`
//! (a storage refused a clip's reads and the log could not say why). Only the `<Message>` field is
//! taken, never the fields beside it: a `SignatureDoesNotMatch` answer echoes the access key id and
//! the string that was signed there. A message is cut to plain text of [`MESSAGE_MOST`] characters,
//! and a word of it that is as long as a key id and holds a digit is left out, should a service
//! write one into its sentence.
//!
//! # XML
//! The fields are read by tag ([`field`], [`elements`]) without a parser: the answers are
//! flat, the tags have no attributes besides the root's namespace, and a field that is not
//! found is an answer this module does not understand, which the caller reports. Entities
//! are resolved for the five XML names and numeric references ([`unescape`]); S3 object names
//! and `ETag`s need no others.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use bsp_i18n::{Kept, Text, kept, text};
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

use super::list::Listed;
use crate::target::{HeldPiece, PieceDone, Problem, Session, TargetError, Unfinished};

/// Which failure an answer with `status` and the S3 error `code` is (module doc, Failures).
pub(super) fn problem_of(status: u16, code: Option<&str>) -> Problem {
    let by_code = code.and_then(|code| match code {
        "SlowDown"
        | "ServiceUnavailable"
        | "InternalError"
        | "RequestTimeout"
        | "OperationAborted"
        | "Throttling"
        | "TooManyRequests"
        | "RequestTimeTooSkewed" => Some(Problem::Busy),
        "BadDigest"
        | "IncompleteBody"
        | "XAmzContentSHA256Mismatch"
        | "XAmzContentChecksumMismatch" => Some(Problem::Damaged),
        "InvalidAccessKeyId"
        | "SignatureDoesNotMatch"
        | "AccessDenied"
        | "AccountProblem"
        | "AllAccessDisabled"
        | "InvalidSecurity"
        | "ExpiredToken"
        | "InvalidToken"
        | "NotSignedUp" => Some(Problem::KeysRefused),
        "NoSuchBucket"
        | "PermanentRedirect"
        | "TemporaryRedirect"
        | "AuthorizationHeaderMalformed"
        | "IllegalLocationConstraintException" => Some(Problem::NoBucket),
        "NoSuchKey" | "NoSuchUpload" | "NoSuchVersion" => Some(Problem::Missing),
        // The second: somebody else writes the name at this very moment. The parts are gone then, and
        // the upload has to begin again [docs: Amazon S3, CompleteMultipartUpload].
        "PreconditionFailed" | "ConditionalRequestConflict" => Some(Problem::Replaced),
        "InvalidRange" => Some(Problem::PastEnd),
        "NotImplemented" | "MethodNotAllowed" => Some(Problem::Unsupported),
        _ => None,
    });
    by_code.unwrap_or(match status {
        401 | 403 => Problem::KeysRefused,
        404 => Problem::Missing,
        412 => Problem::Replaced,
        416 => Problem::PastEnd,
        405 | 501 => Problem::Unsupported,
        301 | 302 | 307 | 308 => Problem::NoBucket,
        408 | 429 | 500..=599 => Problem::Busy,
        _ => Problem::Rejected,
    })
}

/// The most characters taken of a service's message (our own).
const MESSAGE_MOST: usize = 160;
/// A word of a message this long that holds a digit may be a key id (our own: an access key
/// id of AWS has 20 characters, one of Backblaze B2 has 25 \[docs: their pages on keys\]).
const KEY_LIKE: usize = 16;

/// A service's message as plain text (module doc, Failures); `None` when nothing of it is left.
pub(super) fn said(message: &str) -> Option<String> {
    let plain = |ch: &char| ch.is_ascii_alphanumeric() || " .,:;'()%/_-".contains(*ch);
    let is_key_like =
        |word: &str| word.chars().count() >= KEY_LIKE && word.chars().any(|ch| ch.is_ascii_digit());
    let text: String =
        message.chars().map(|ch| if ch.is_whitespace() { ' ' } else { ch }).collect();
    let words: Vec<String> = text
        .split(' ')
        .map(|word| word.chars().filter(plain).collect::<String>())
        .filter(|word| !word.is_empty())
        .map(|word| if is_key_like(&word) { "(left out)".to_owned() } else { word })
        .collect();
    let said: String = words.join(" ").chars().take(MESSAGE_MOST).collect();
    Some(said).filter(|said| !said.is_empty())
}

/// The text of a failed call (module doc, Failures); `message` is the service's own.
pub(super) fn describe(
    what: Text,
    problem: Problem,
    status: u16,
    (code, message): (Option<&str>, Option<&str>),
) -> Kept {
    let why = match problem {
        Problem::Busy => text!("s3.busy"),
        Problem::Damaged => text!("s3.damaged"),
        Problem::KeysRefused => text!("s3.keys_refused"),
        Problem::NoBucket => text!("s3.no_bucket"),
        Problem::Missing => text!("s3.missing"),
        Problem::Replaced => text!("s3.replaced"),
        Problem::Taken => text!("why.taken"),
        Problem::Unsupported => text!("s3.lacks_call"),
        Problem::Rejected => text!("s3.rejected"),
        Problem::PastEnd => text!("s3.past_end"),
        Problem::Unreachable | Problem::Stopped | Problem::BadSetup | Problem::Full => {
            text!("s3.failed")
        }
    };
    let code: String =
        code.unwrap_or_default().chars().filter(char::is_ascii_alphanumeric).take(48).collect();
    let code = if code.is_empty() { status.to_string() } else { format!("{status}, {code}") };
    let named = kept!("s3.answered", what, why, code);
    match message.and_then(said) {
        Some(said) => kept!("s3.says", named, said),
        None => named,
    }
}

/// The text between the first `<tag>` and its end tag in `xml`, entities resolved.
pub(super) fn field(xml: &str, tag: &str) -> Option<String> {
    elements(xml, tag).next().map(unescape)
}

/// The raw text of every `<tag>…</tag>` in `xml`, in order (module doc, XML).
pub(super) fn elements<'a>(xml: &'a str, tag: &str) -> impl Iterator<Item = &'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut rest = xml;
    std::iter::from_fn(move || {
        let (_, after_open) = rest.split_once(&open)?;
        let (inner, after_close) = after_open.split_once(&close)?;
        rest = after_close;
        Some(inner)
    })
}

/// `text` with its XML entities resolved; an entity this module does not know stays as it is.
pub(super) fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        out.push_str(before);
        let resolved = after.split_once(';').and_then(|(name, tail)| Some((entity(name)?, tail)));
        if let Some((ch, tail)) = resolved {
            out.push(ch);
            rest = tail;
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)
        }
    }
}

/// One page of a `ListMultipartUploads` answer.
pub(super) struct UnfinishedPage {
    pub uploads: Vec<Unfinished>,
    /// Where the next page starts: the key and the upload id markers; `None` on the last page.
    pub next: Option<(String, String)>,
}

/// Reads a `ListMultipartUploads` answer; `None` when it is not one.
pub(super) fn unfinished_page(xml: &str) -> Option<UnfinishedPage> {
    if !xml.contains("<ListMultipartUploadsResult") {
        return None;
    }
    let uploads = elements(xml, "Upload")
        .filter_map(|upload| {
            let session = Session {
                object: field(upload, "Key")?,
                upload_id: Some(field(upload, "UploadId")?),
                held: Vec::new(),
                checksum: false,
                over: None,
            };
            let since = field(upload, "Initiated").and_then(|text| moment(&text));
            Some(Unfinished { session, since })
        })
        .collect();
    let truncated = field(xml, "IsTruncated").is_some_and(|value| value.trim() == "true");
    let next = if truncated {
        Some((field(xml, "NextKeyMarker")?, field(xml, "NextUploadIdMarker").unwrap_or_default()))
    } else {
        None
    };
    Some(UnfinishedPage { uploads, next })
}

/// The moment of `2026-12-30T04:35:08.000Z`; `None` for anything else.
pub(super) fn moment(text: &str) -> Option<WallTime> {
    let (date, time) = text.trim().strip_suffix('Z')?.split_once('T')?;
    let numbers = |text: &str, between| -> Option<[i64; 3]> {
        let own = text.split(between).map(|own| own.parse().ok()).collect::<Option<Vec<i64>>>()?;
        own.try_into().ok()
    };
    let [year, month, day] = numbers(date, '-')?;
    let [hour, minute, second] = numbers(time.split('.').next()?, ':')?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Howard Hinnant's `days_from_civil`: a year that begins in March has its leap day at its end.
    let year = if month <= 2 { year - 1 } else { year };
    let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second;
    Some(WallTime::from_unix_millis(seconds * 1000))
}

/// One page of a `ListObjectsV2` answer.
pub(super) struct ObjectsPage {
    pub objects: Vec<Listed>,
    /// What the next page is asked with; `None` on the last page.
    pub next: Option<String>,
}

/// Reads a `ListObjectsV2` answer; `None` when it is not one.
pub(super) fn objects_page(xml: &str) -> Option<ObjectsPage> {
    if !xml.contains("<ListBucketResult") {
        return None;
    }
    let objects = elements(xml, "Contents")
        .map(|entry| {
            Some(Listed {
                object: field(entry, "Key")?,
                size: ByteSize::from_bytes(field(entry, "Size")?.trim().parse().ok()?),
                etag: field(entry, "ETag")?,
                modified: field(entry, "LastModified")?.trim().to_owned(),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let truncated = field(xml, "IsTruncated").is_some_and(|value| value.trim() == "true");
    let next = if truncated { Some(field(xml, "NextContinuationToken")?) } else { None };
    Some(ObjectsPage { objects, next })
}

/// One version of an object, or a delete marker.
pub(super) struct Version {
    pub object: String,
    pub id: String,
    /// As the service spells it (ISO 8601 in UTC, so the text sorts by time).
    pub modified: String,
    pub is_marker: bool,
}

/// The versions of a `ListObjectVersions` answer; `None` when it is not one.
pub(super) fn versions_in(xml: &str) -> Option<Vec<Version>> {
    if !xml.contains("<ListVersionsResult") {
        return None;
    }
    let of = |tag: &str, is_marker: bool| {
        let read = |own: &str| {
            Some(Version {
                object: field(own, "Key")?,
                id: field(own, "VersionId")?,
                modified: field(own, "LastModified")?.trim().to_owned(),
                is_marker,
            })
        };
        elements(xml, tag).map(read).collect::<Option<Vec<_>>>()
    };
    Some([of("Version", false)?, of("DeleteMarker", true)?].into_iter().flatten().collect())
}

/// One page of a `ListParts` answer.
pub(super) struct HeldPage {
    pub held: Vec<HeldPiece>,
    /// The part number the next page starts after; `None` on the last page.
    pub next: Option<u16>,
}

/// Reads a `ListParts` answer; `None` when it is not one. A part without its number, size or
/// `ETag` makes the answer one this module does not understand: a part left out would be sent
/// again over the one the target holds.
pub(super) fn held_page(xml: &str) -> Option<HeldPage> {
    if !xml.contains("<ListPartsResult") {
        return None;
    }
    let held = elements(xml, "Part")
        .map(|part| {
            Some(HeldPiece {
                number: field(part, "PartNumber")?.trim().parse().ok()?,
                len: field(part, "Size")?.trim().parse().ok()?,
                etag: field(part, "ETag")?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let truncated = field(xml, "IsTruncated").is_some_and(|value| value.trim() == "true");
    let next = if truncated {
        Some(field(xml, "NextPartNumberMarker")?.trim().parse().ok()?)
    } else {
        None
    };
    Some(HeldPage { held, next })
}

/// What a `DeleteObjects` answer says of each object, by its name and the version that was asked for: that
/// it is gone, or why it is not.
pub(super) fn deleted_in(
    what: Text,
    xml: &str,
) -> impl Iterator<Item = ((String, String), Result<(), TargetError>)> {
    const OK: u16 = 200;
    let named = |own: &str| Some((field(own, "Key")?, field(own, "VersionId").unwrap_or_default()));
    let gone = elements(xml, "Deleted").filter_map(move |own| Some((named(own)?, Ok(()))));
    let stays = elements(xml, "Error").filter_map(move |own| {
        let (code, message) = (field(own, "Code"), field(own, "Message"));
        let problem = problem_of(OK, code.as_deref());
        let said = describe(what, problem, OK, (code.as_deref(), message.as_deref()));
        Some((named(own)?, Err(TargetError::new(problem, said))))
    });
    gone.chain(stays)
}

/// The body of a `CompleteMultipartUpload`: every part's number and `ETag`, and with
/// `checksums` the CRC64NVME it was sent with.
pub(super) fn complete_body(pieces: &[PieceDone], checksums: bool) -> String {
    let mut body = String::from("<CompleteMultipartUpload>");
    for piece in pieces {
        body.push_str("<Part>");
        element(&mut body, "PartNumber", &piece.number.to_string());
        element(&mut body, "ETag", &escape(&piece.etag));
        if let Some(crc) = piece.crc64nvme.filter(|_| checksums) {
            element(&mut body, "ChecksumCRC64NVME", &crate::verify::crc64_to_base64(crc));
        }
        body.push_str("</Part>");
    }
    body.push_str("</CompleteMultipartUpload>");
    body
}

/// Appends `<tag>text</tag>`; `text` is XML already.
fn element(out: &mut String, tag: &str, text: &str) {
    for part in ["<", tag, ">", text, "</", tag, ">"] {
        out.push_str(part);
    }
}

/// `text` as XML character data.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            other => out.push(other),
        }
    }
    out
}

/// The failure an answer's body names, when the body is an S3 error document.
pub(super) fn error_in(what: Text, status: u16, body: &str) -> Option<TargetError> {
    if !body.contains("<Error>") {
        return None;
    }
    let code = field(body, "Code");
    let message = field(body, "Message");
    let problem = problem_of(status, code.as_deref());
    let named = (code.as_deref(), message.as_deref());
    Some(TargetError::new(problem, describe(what, problem, status, named)))
}

#[cfg(test)]
#[path = "answer_tests.rs"]
mod tests;
