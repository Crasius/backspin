//! Numbers as the language in use writes them.

use crate::language::{Language, language};

/// `value` with its thousands parted: "12,480", "12.480".
pub fn integer(value: i64) -> String {
    grouped(&value.to_string(), language())
}

/// `value` rounded to `places` decimals, with its thousands parted: "1,234.5", "1.234,5".
pub fn decimal(value: f64, places: usize) -> String {
    grouped(&format!("{value:.places$}"), language())
}

/// `digits` with the language's decimal sign and no parted thousands.
pub(crate) fn plain(digits: &str, language: &Language) -> String {
    digits.replace('.', language.decimal.encode_utf8(&mut [0; 4]))
}

pub(crate) fn grouped(digits: &str, language: &Language) -> String {
    let (sign, digits) = digits.strip_prefix('-').map_or(("", digits), |rest| ("-", rest));
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let mut written = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    written.push_str(sign);
    for (at, digit) in whole.chars().enumerate() {
        if at > 0 && (whole.len() - at).is_multiple_of(3) {
            written.push(language.group);
        }
        written.push(digit);
    }
    if !fraction.is_empty() {
        written.push(language.decimal);
        written.push_str(fraction);
    }
    written
}
