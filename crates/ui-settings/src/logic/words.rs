//! Parts of a sentence that a message takes as a value: a name as it reads inside a sentence, a
//! list of names and a size.

use bsp_i18n::{Kept, Value, inside, kept, t};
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
