//! Numbers as the language in use writes them.

use backspin_words::grouped;

use crate::language::language;

/// `value` with its thousands parted: "12,480", "12.480".
pub fn integer(value: i64) -> String {
    grouped(&value.to_string(), language())
}

/// `value` rounded to `places` decimals, with its thousands parted: "1,234.5", "1.234,5".
pub fn decimal(value: f64, places: usize) -> String {
    grouped(&format!("{value:.places$}"), language())
}
