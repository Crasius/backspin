//! Which amounts and ranks a language calls one, few or many, after Unicode's plural rules
//! (`cldr/common/supplemental/plurals.xml`), as code. The tables of all languages are larger than
//! most add-ons; the ones Backspin speaks are these lines. `bsp-i18n` compares them with Unicode's
//! own, so a language that is new there and not here fails its test.

use crate::message::By;

/// The form of the amount or rank `digits` (`3`, `1.5`) in the language `tag`.
pub fn form(tag: &str, by: By, digits: &str) -> &'static str {
    let digits = digits.trim_start_matches('-');
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    // The last six digits decide everything below.
    let end = whole.get(whole.len().saturating_sub(6)..).and_then(|end| end.parse::<u32>().ok());
    let end = end.unwrap_or(0);
    let is_one = whole.trim_start_matches('0') == "1";
    match (tag, by) {
        ("en" | "de", By::Amount) if is_one && fraction.is_empty() => "one",
        ("es", By::Amount) if is_one && fraction.bytes().all(|digit| digit == b'0') => "one",
        ("es", By::Amount) if end == 0 && whole.len() > 6 && fraction.is_empty() => "many",
        ("en", By::Rank) if fraction.bytes().all(|digit| digit == b'0') => {
            match (end % 10, end % 100) {
                (1, last) if last != 11 => "one",
                (2, last) if last != 12 => "two",
                (3, last) if last != 13 => "few",
                _ => "other",
            }
        }
        // `1.er`, `3.er`, `21.er`.
        ("es", By::Rank)
            if matches!(end % 10, 1 | 3)
                && end % 100 != 11
                && fraction.bytes().all(|digit| digit == b'0') =>
        {
            "one"
        }
        _ => "other",
    }
}

/// The forms `tag` has: what a translation into it has to give.
pub fn forms(tag: &str, by: By) -> &'static [&'static str] {
    match (tag, by) {
        (_, By::Word) => &[],
        ("en" | "de", By::Amount) | ("es", By::Rank) => &["one", "other"],
        ("es", By::Amount) => &["one", "many", "other"],
        ("en", By::Rank) => &["one", "two", "few", "other"],
        _ => &["other"],
    }
}

/// What parts a number's whole from its fraction, and its thousands, in the language `tag`.
pub const fn signs(tag: &str) -> (char, char) {
    match tag.as_bytes() {
        b"de" => (',', '.'),
        // The Spanish of Mexico, Central America and the Caribbean writes them as English does.
        _ => ('.', ','),
    }
}

/// The languages these rules know.
pub const KNOWN: [&str; 3] = ["en", "de", "es"];
