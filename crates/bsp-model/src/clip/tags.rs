//! The user's tags on a clip (`Sidecar::tags`): one word or a few joined by hyphens
//! ("clutch", "for-video"), set by an add-on (`organise`) and found by the library's search box.
//!
//! - **One spelling** ([`normalize_tag`]): trimmed, lower case, every run of white space and
//!   hyphens one `-`, no control characters, at most [`MAX_TAG_CHARS`] characters. "Ace Attempt"
//!   and "ace-attempt" are the same tag.
//! - **A short list** ([`cleaned`]): a clip holds each tag once, in the order the user added
//!   them, at most [`MAX_TAGS`].

/// The longest tag in characters (our own limit; a chip stays one short line).
pub const MAX_TAG_CHARS: usize = 32;
/// The most tags one clip holds (our own limit).
pub const MAX_TAGS: usize = 16;

/// `raw` in the one spelling of a tag (module doc); `None` when nothing of it is left.
pub fn normalize_tag(raw: &str) -> Option<String> {
    let mut tag = String::with_capacity(raw.len().min(MAX_TAG_CHARS * 4));
    let mut chars = 0_usize;
    let mut gap = false;
    // White space first: a tab or a line break is a gap like a space, other control characters go.
    for ch in raw.chars().filter(|ch| ch.is_whitespace() || !ch.is_control()) {
        if ch.is_whitespace() || ch == '-' {
            gap = true;
            continue;
        }
        let pending = usize::from(gap && !tag.is_empty());
        let lower = ch.to_lowercase();
        if chars + pending + lower.len() > MAX_TAG_CHARS {
            break;
        }
        if pending == 1 {
            tag.push('-');
        }
        chars += pending + lower.len();
        tag.extend(lower);
        gap = false;
    }
    (!tag.is_empty()).then_some(tag)
}

/// `tags` with `raw` added once, at the end; unchanged when `raw` normalises to nothing, is
/// already there or the clip holds [`MAX_TAGS`].
fn with_tag(mut tags: Vec<String>, raw: &str) -> Vec<String> {
    if let Some(tag) = normalize_tag(raw)
        && tags.len() < MAX_TAGS
        && !tags.contains(&tag)
    {
        tags.push(tag);
    }
    tags
}

/// `tags` in the one spelling, each once, in their first order, at most [`MAX_TAGS`]: what a
/// stored list becomes before it is written (a hand-edited sidecar may hold anything).
pub fn cleaned(tags: &[String]) -> Vec<String> {
    tags.iter().fold(Vec::new(), |list, tag| with_tag(list, tag))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(tags: &[&str]) -> Vec<String> {
        tags.iter().map(|tag| (*tag).to_owned()).collect()
    }

    #[test]
    fn a_tag_has_one_spelling_whatever_the_owner_typed() {
        let rows = [
            ("clutch", Some("clutch")),
            ("  Ace Attempt  ", Some("ace-attempt")),
            ("FOR - video", Some("for-video")),
            ("--a--b--", Some("a-b")),
            ("tab\tand\nline", Some("tab-and-line")),
            ("bell\u{7}", Some("bell")),
            ("Übung", Some("übung")),
            ("   ", None),
            ("---", None),
            ("", None),
        ];
        for (raw, expected) in rows {
            assert_eq!(normalize_tag(raw).as_deref(), expected, "{raw:?}");
        }
        let long = normalize_tag(&"x".repeat(100)).unwrap();
        assert_eq!(long.chars().count(), MAX_TAG_CHARS);
        let words = normalize_tag(&format!("{} tail", "y".repeat(MAX_TAG_CHARS - 1))).unwrap();
        assert!(!words.ends_with('-'), "a cut never leaves a hyphen: {words}");
        assert!(words.chars().count() <= MAX_TAG_CHARS);
    }

    #[test]
    fn a_clip_holds_each_tag_once_in_the_owners_order_and_at_most_the_cap() {
        let tags = with_tag(with_tag(Vec::new(), "Funny"), "clutch");
        let tags = with_tag(tags, " funny ");
        assert_eq!(tags, strings(&["funny", "clutch"]));
        assert_eq!(with_tag(tags.clone(), " "), tags, "nothing to add");
        let full = (0..40).fold(Vec::new(), |list, n| with_tag(list, &format!("tag {n}")));
        assert_eq!(full.len(), MAX_TAGS);
        let stored = strings(&["Ace", "ace", "", "For Video", "x".repeat(40).as_str()]);
        assert_eq!(cleaned(&stored), strings(&["ace", "for-video", &"x".repeat(MAX_TAG_CHARS)]));
    }
}
