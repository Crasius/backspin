//! Parts of a sentence that a message takes as a value: a name as it reads inside a sentence, a
//! list of names, a span and a size.

use bsp_i18n::{Kept, Value, inside, kept, t};
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;

/// `words` as they read inside a sentence: a lower-case first letter where the language in use
/// writes nouns so, unless their first word is all capitals ("HUD").
pub(crate) fn lower(words: &str) -> String {
    let first = words.split(' ').next().unwrap_or_default();
    let is_acronym = first.len() > 1 && first.chars().all(|c| !c.is_lowercase());
    let mut chars = words.chars();
    match chars.next() {
        Some(c) if !is_acronym => inside(c.encode_utf8(&mut [0; 4])) + chars.as_str(),
        _ => words.to_owned(),
    }
}

/// `words` with a capital first letter.
pub(crate) fn capital(words: &str) -> String {
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// "a", "a and b", "a, b and c".
pub(crate) fn all_of(parts: &[impl AsRef<str>]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.as_ref().to_owned(),
        [rest @ .., last] => {
            let some: Vec<&str> = rest.iter().map(AsRef::as_ref).collect();
            t!("list.and", some = some.join(", "), last = last.as_ref())
        }
    }
}

/// "English", "English or German", "English, German or French".
pub(crate) fn one_of(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => t!("list.or", some = rest.join(", "), last = *last),
    }
}

/// `size` as its `Display` writes it, with the decimals of the language the words are said in:
/// "1.5 GB".
#[expect(clippy::cast_precision_loss, reason = "a value shown with one decimal")]
pub(crate) fn size(size: ByteSize) -> Kept {
    const GB: u64 = 1_000_000_000;
    if size.as_bytes() < GB {
        // Whole megabytes and less, which every language writes alike.
        return size.to_string().into();
    }
    kept!("size.gb", gb = Value::decimal(size.as_bytes() as f64 / 1e9, 1))
}

/// "45 s", "2 min", "2 min 30 s", "1 h 5 min": a span in words, to the second.
pub(crate) fn span_words(span: TimeSpan) -> String {
    let secs = super::limits::secs(span);
    let (hours, minutes, seconds) = (secs / 3600, secs / 60 % 60, secs % 60);
    match (hours, minutes, seconds) {
        (0, 0, s) => format!("{s}\u{a0}s"),
        (0, m, 0) => format!("{m}\u{a0}min"),
        (0, m, s) => format!("{m}\u{a0}min {s}\u{a0}s"),
        (h, 0, _) => format!("{h}\u{a0}h"),
        (h, m, _) => format!("{h}\u{a0}h {m}\u{a0}min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_read_as_words() {
        let words = |secs| span_words(TimeSpan::from_secs(secs));
        assert_eq!(words(0), "0\u{a0}s");
        assert_eq!(words(45), "45\u{a0}s");
        assert_eq!(words(120), "2\u{a0}min");
        assert_eq!(words(150), "2\u{a0}min 30\u{a0}s");
        assert_eq!(words(3600), "1\u{a0}h");
        assert_eq!(words(3900), "1\u{a0}h 5\u{a0}min");
    }
}
