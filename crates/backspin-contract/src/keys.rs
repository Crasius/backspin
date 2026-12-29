//! Keys as an add-on writes them: `Ctrl+Shift+D`, in English whatever the user's language.

/// The keys that have a name of more than one letter, besides `F1` to `F24`.
const NAMED: &[&str] = &[
    "Enter",
    "Escape",
    "Space",
    "Tab",
    "Backspace",
    "Insert",
    "Delete",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "Comma",
    "Period",
    "Minus",
    "Plus",
];

/// Every key there is, each alone.
pub fn all() -> impl Iterator<Item = String> {
    let letters = ('A'..='Z').chain('0'..='9').map(String::from);
    let numbered = (1..=24).map(|number| format!("F{number}"));
    letters.chain(numbered).chain(NAMED.iter().map(|own| (*own).to_owned()))
}

/// `text` in the one form two that mean the same share; `None` for words that name no key.
pub fn normal(text: &str) -> Option<String> {
    let mut held = [("Ctrl", false), ("Alt", false), ("Shift", false)];
    let mut key = None;
    for part in text.split('+').map(str::trim) {
        if let Some((_, is_held)) = held.iter_mut().find(|own| own.0.eq_ignore_ascii_case(part)) {
            *is_held = true;
        } else if key.is_none() {
            key = Some(all().find(|own| own.eq_ignore_ascii_case(part))?);
        } else {
            return None;
        }
    }
    let held = held.into_iter().filter(|own| own.1).map(|own| own.0.to_owned());
    Some(held.chain([key?]).collect::<Vec<_>>().join("+"))
}

#[cfg(test)]
mod tests {
    use super::normal;

    #[test]
    fn two_ways_to_write_a_key_are_the_same_and_words_are_none() {
        assert_eq!(normal("shift + ctrl+m").as_deref(), Some("Ctrl+Shift+M"));
        assert_eq!(normal("F9").as_deref(), Some("F9"));
        for text in ["", "Ctrl", "Ctrl+NotARealKey", "Ctrl+A+B"] {
            assert_eq!(normal(text), None, "{text}");
        }
    }
}
