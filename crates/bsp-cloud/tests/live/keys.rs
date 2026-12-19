//! The user's key file, read by the test process alone.
//!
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
//! # Nothing of the file leaves this module but the keys
//! The values go straight into [`S3Keys`], which has no `Debug` and zeroes itself on drop; the
//! file's text is zeroed when the parse ends. A failure says which field names were found, and
//! only names from [`KNOWN`]: the text left of a separator in a line this module does not know
//! may be the start of a key, so such lines are counted, never shown.

use std::fmt;
use std::io;

use bsp_cloud::secret::{S3Keys, Secret};

/// The variable that holds the key file's path. The only place the path is taken from.
pub const KEYS_PATH: &str = "BSP_B2_LIVE_KEYS";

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

/// Why no keys came out of the file. Holds no byte of a value.
#[derive(Debug, PartialEq, Eq)]
pub enum KeyFileError {
    /// The variable is not set.
    NoPath,
    Unreadable(io::ErrorKind),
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
    /// Both fields are there, and one is empty or too long to be a key.
    Unusable,
}

impl fmt::Display for KeyFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPath => write!(f, "{KEYS_PATH} is not set to the key file's path"),
            Self::Unreadable(kind) => write!(f, "the key file cannot be read ({kind})"),
            Self::NotText => f.write_str("the key file is not text"),
            Self::Fields { found, other_lines, values, with_equals } => write!(
                f,
                "the key file needs the lines `keyID: <value>` and `applicationKey: <value>`, or \
                 the two values alone; found the fields [{}] and {other_lines} other lines \
                 holding {values} values, {with_equals} of them with a `=` inside",
                found.join(", ")
            ),
            Self::Unusable => f.write_str("a key in the key file is empty or too long"),
        }
    }
}

/// The keys of the file [`KEYS_PATH`] names.
pub fn load() -> Result<S3Keys, KeyFileError> {
    let path = std::env::var_os(KEYS_PATH).ok_or(KeyFileError::NoPath)?;
    let bytes = std::fs::read(path).map_err(|error| KeyFileError::Unreadable(error.kind()))?;
    let text = Secret::new(decoded(&bytes).ok_or(KeyFileError::NotText)?);
    let mut bytes = bytes;
    bytes.fill(0);
    parse(text.expose())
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

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0031234567890ab0000000042";
    const KEY: &str = "K003notAKey/with+signs=andMore";

    fn pair(text: &str) -> (String, String) {
        let keys = parse(text).ok().unwrap();
        (keys.access_key_id().to_owned(), keys.secret_key().to_owned())
    }

    #[test]
    fn the_page_backblaze_shows_is_read_in_its_spellings() {
        let same_line = format!("keyID: {ID}\nkeyName: clips\napplicationKey: {KEY}\n");
        let other_case = format!("\u{feff}KEYID = {ID}\r\n\r\n  ApplicationKey={KEY}  \r\n");
        let next_line = format!("keyID:\n{ID}\nkeyName:\nclips\napplicationKey:\n  {KEY}\n");
        let bare = [
            format!("{ID}\n{KEY}\n"),
            format!("{ID}:{KEY}"),
            format!(" {KEY} , \"{ID}\"\r\n"),
            format!("{ID}\t{KEY}"),
        ];
        for text in [same_line, other_case, next_line].into_iter().chain(bare) {
            assert_eq!(pair(&text), (ID.to_owned(), KEY.to_owned()));
        }
        let utf16: Vec<u8> = [0xff, 0xfe]
            .into_iter()
            .chain(
                format!("keyID: {ID}\napplicationKey: {KEY}")
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes),
            )
            .collect();
        assert_eq!(pair(&decoded(&utf16).unwrap()), (ID.to_owned(), KEY.to_owned()));
    }

    #[test]
    fn a_failure_names_known_fields_and_never_a_value_or_a_line() {
        let no_secret = format!("keyID: {ID}\nkeyName: {KEY}\n{KEY}\n{ID}: {KEY}\nK003x={KEY}\n");
        let empty = format!("keyID: {ID}\napplicationKey:\n");
        let three = format!("{ID} {KEY} {ID}");
        let texts = [no_secret.as_str(), empty.as_str(), KEY, "", "applicationKey\n", &three];
        let mut shown = Vec::new();
        for text in texts {
            let error = parse(text).err().unwrap();
            shown.push(format!("{error} / {error:?}"));
        }
        shown.push(KeyFileError::Unreadable(io::ErrorKind::NotFound).to_string());
        // Compared in memory; what is printed is only whether a value was found.
        let leaked = shown
            .iter()
            .any(|text| [ID, KEY, "K003", "clips"].iter().any(|value| text.contains(value)));
        assert!(!leaked, "an error text holds a part of a key or a line");
        assert!(shown[0].contains("[keyID, keyName]") && shown[0].contains("3 other lines"));
        assert_eq!(parse(&empty).err(), Some(KeyFileError::Unusable));
        assert_eq!(
            parse(KEY).err(),
            Some(KeyFileError::Fields {
                found: Vec::new(),
                other_lines: 1,
                values: 1,
                with_equals: 1
            })
        );
        assert_eq!(
            parse("keyName: x").err(),
            Some(KeyFileError::Fields {
                found: vec!["keyName"],
                other_lines: 0,
                values: 0,
                with_equals: 0
            })
        );
    }
}
