//! The user's key, read by the test process alone: from a file they made for the check, or, when
//! [`KEYS_PATH`] says [`STORED`], the one their S3 storage has in Windows' Credential Manager.
//!
//! # The stored key
//! Read through our own [`KeyStore`], as the add-on's host reads it, and never written: the two secrets of
//! the add-on, else the pair from before the storages were add-ons. It is the one of the profile the test
//! runs in (`bsp_model::profile`): without one the installed Backspin's.
//!
//! # The key file
//! The file is the text Backblaze shows once when an application key is made: a line
//! `keyID: <value>` and a line `applicationKey: <value>`. The name is taken without regard to
//! case, the separator is `:` or `=`, and a value may stand on the line under its name, which
//! is how a copy of that page comes out. A byte order mark and UTF-16 (a file PowerShell wrote)
//! are read too.
//!
//! A file without any of these names that holds exactly two values, on one line or on two, is
//! read as the pair itself: the key id, then the application key, parted by a line break,
//! white space, `:`, `,` or `;`. A value of hexadecimal digits alone is the id wherever it
//! stands \[untested: B2's ids are said to be that and its keys not; no documented rule, so
//! the order decides when both or neither are\].
//!
//! # Nothing leaves this module but the keys
//! The values go straight into [`S3Keys`], which has no `Debug` and zeroes itself on drop; the
//! file's text is zeroed when the parse ends. A failure says which field names were found, and
//! only names from [`KNOWN`]: the text left of a separator in a line this module does not know
//! may be the start of a key, so such lines are counted, never shown.

use std::fmt;
use std::io;

use bsp_cloud::secret::{S3Keys, Secret};
use bsp_cloud::{KeyStore, TargetId};
use bsp_store::packages::file_name;

/// The variable that holds the key file's path, or [`STORED`]. The only place either is taken from.
pub const KEYS_PATH: &str = "BSP_B2_LIVE_KEYS";
/// The word for the key of the user's S3 storage (module doc, The stored key).
pub const STORED: &str = "stored";
/// The add-on that key belongs to, and the target it was kept for before there were add-ons.
const ADDON: &str = "s3-storage";
const BEFORE: &str = "main";

/// The field names this module shows in an error: lower case without separators, and the
/// spelling Backblaze uses.
const KNOWN: [(&str, &str); 9] = [
    ("keyid", "keyID"),
    ("applicationkeyid", "applicationKeyId"),
    ("applicationkey", "applicationKey"),
    ("keyname", "keyName"),
    ("bucketname", "bucketName"),
    ("bucket", "bucket"),
    ("endpoint", "endpoint"),
    ("capabilities", "capabilities"),
    ("nameprefix", "namePrefix"),
];

/// Why no keys came. Holds no byte of a value.
#[derive(Debug, PartialEq, Eq)]
pub enum KeyFileError {
    /// The variable is not set.
    NoPath,
    Unreadable(io::ErrorKind),
    /// Windows' Credential Manager gives no answer.
    Store(io::ErrorKind),
    /// The S3 storage has no key there.
    NotStored,
    /// The text is neither UTF-8 nor UTF-16.
    NotText,
    /// `keyID` or `applicationKey` is missing: the known names that were found, how many
    /// other lines there were, and how many values those lines hold.
    Fields {
        found: Vec<&'static str>,
        other_lines: usize,
        values: usize,
        /// How many of those values have a `=` inside: a name this module does not know.
        with_equals: usize,
    },
    /// Both halves are there, and one is empty or too long to be a key.
    Unusable,
}

impl fmt::Display for KeyFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPath => write!(f, "{KEYS_PATH} is not set to the key file's path"),
            Self::Unreadable(kind) => write!(f, "the key file cannot be read ({kind})"),
            Self::Store(kind) => write!(f, "the Credential Manager cannot be read ({kind})"),
            Self::NotStored => f.write_str("the S3 storage has no key in the Credential Manager"),
            Self::NotText => f.write_str("the key file is not text"),
            Self::Fields { found, other_lines, values, with_equals } => write!(
                f,
                "the key file needs the lines `keyID: <value>` and `applicationKey: <value>`, or \
                 the two values alone; found the fields [{}] and {other_lines} other lines \
                 holding {values} values, {with_equals} of them with a `=` inside",
                found.join(", ")
            ),
            Self::Unusable => f.write_str("a half of the key is empty or too long"),
        }
    }
}

/// The keys [`KEYS_PATH`] leads to.
pub fn load() -> Result<S3Keys, KeyFileError> {
    let path = std::env::var_os(KEYS_PATH).ok_or(KeyFileError::NoPath)?;
    if path == STORED {
        return stored(&KeyStore::of_addon(ADDON));
    }
    let bytes = std::fs::read(path).map_err(|error| KeyFileError::Unreadable(error.kind()))?;
    let text = Secret::new(decoded(&bytes).ok_or(KeyFileError::NotText)?);
    let mut bytes = bytes;
    bytes.fill(0);
    parse(text.expose())
}

/// The key the S3 storage has in `own` (module doc, The stored key).
pub fn stored(own: &KeyStore) -> Result<S3Keys, KeyFileError> {
    let failed = |error: io::Error| KeyFileError::Store(error.kind());
    let half = |name: &str| own.load_secret(&file_name(name)).map_err(failed);
    if let (Some(id), Some(key)) = (half("key_id")?, half("key")?) {
        let [id, key] = [id, key].map(|half| half.expose().trim().to_owned());
        return S3Keys::new(id, key).ok_or(KeyFileError::Unusable);
    }
    let before = TargetId::new(BEFORE).ok_or(KeyFileError::NotStored)?;
    own.before().load(&before).map_err(failed)?.ok_or(KeyFileError::NotStored)
}

/// The file's bytes as text: UTF-16 with a byte order mark, else UTF-8.
fn decoded(bytes: &[u8]) -> Option<String> {
    let utf16 = |unit: fn([u8; 2]) -> u16, rest: &[u8]| {
        let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|pair| unit(*pair)).collect();
        String::from_utf16(&units).ok()
    };
    match bytes {
        [0xff, 0xfe, rest @ ..] => utf16(u16::from_le_bytes, rest),
        [0xfe, 0xff, rest @ ..] => utf16(u16::from_be_bytes, rest),
        _ => std::str::from_utf8(bytes).ok().map(str::to_owned),
    }
}

/// The keys in `text` (module doc).
pub fn parse(text: &str) -> Result<S3Keys, KeyFileError> {
    let (mut id, mut secret) = (None, None);
    let (mut found, mut other) = (Vec::new(), Vec::new());
    let mut lines =
        text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|line| !line.is_empty());
    while let Some(line) = lines.next() {
        let field = line.split_once([':', '=']).and_then(|(name, value)| {
            let name: String =
                name.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase();
            let (_, label) = KNOWN.iter().find(|(known, _)| *known == name)?;
            Some((*label, value.trim()))
        });
        let Some((label, value)) = field else {
            other.push(line);
            continue;
        };
        found.push(label);
        let slot = match label {
            "keyID" | "applicationKeyId" => &mut id,
            "applicationKey" => &mut secret,
            _ => continue,
        };
        // A copy of Backblaze's page puts the value on the line under its name.
        let value = if value.is_empty() { lines.next().unwrap_or_default() } else { value };
        *slot = Some(value.to_owned());
    }
    // The two values alone (module doc).
    let values: Vec<&str> = other
        .iter()
        .flat_map(|line| line.split(|ch: char| ch.is_whitespace() || [':', ',', ';'].contains(&ch)))
        .map(|value| value.trim_matches(['"', '\'']))
        .filter(|value| !value.is_empty())
        .collect();
    if let ([], [first, second]) = (found.as_slice(), values.as_slice()) {
        let is_id = |value: &str| value.chars().all(|ch| ch.is_ascii_hexdigit());
        let (first, second) =
            if is_id(second) && !is_id(first) { (second, first) } else { (first, second) };
        (id, secret) = (Some((*first).to_owned()), Some((*second).to_owned()));
    }
    match (id, secret) {
        (Some(id), Some(secret)) => S3Keys::new(id, secret).ok_or(KeyFileError::Unusable),
        _ => Err(KeyFileError::Fields {
            found,
            other_lines: other.len(),
            values: values.len(),
            with_equals: values.iter().filter(|value| value.contains('=')).count(),
        }),
    }
}
