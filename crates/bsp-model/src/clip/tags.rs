//! The user's tags on a clip (`Sidecar::tags`): one word or a few joined by hyphens
//! ("clutch", "for-video"), set in the library's details panel and the viewer, searched by the
//! library's search box and listed by the "All tags" filter.
//!
//! - **One spelling** ([`normalize_tag`]): trimmed, lower case, every run of white space and
//!   hyphens one `-`, no control characters, at most [`MAX_TAG_CHARS`] characters. "Ace Attempt"
//!   and "ace-attempt" are the same tag, so the filter and the counts never split one.
//! - **A short list** ([`with_tag`], [`without_tag`]): a clip holds each tag once, in the order
//!   the user added them, at most [`MAX_TAGS`] (our own cap: the panel shows them as chips).
//! - **The index** ([`TagIndex`]): every tag of a library with its number of clips, most used
//!   first, for the filter list and the "+ tag" suggestions of the details panel.

use std::collections::BTreeMap;

/// The longest tag in characters (our own limit; a chip stays one short line).
pub const MAX_TAG_CHARS: usize = 32;
/// The most tags one clip holds (our own limit).
pub const MAX_TAGS: usize = 16;
/// The tag of a match's best moment behind a title, which an add-on made: the library lists those
/// clips by it and stands each first among its match's.
pub const PLAY: &str = "play-of-the-game";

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
#[must_use]
pub fn with_tag(mut tags: Vec<String>, raw: &str) -> Vec<String> {
    if let Some(tag) = normalize_tag(raw)
        && tags.len() < MAX_TAGS
        && !tags.contains(&tag)
    {
        tags.push(tag);
    }
    tags
}

/// `tags` without the tag `raw` names (in any spelling).
#[must_use]
pub fn without_tag(mut tags: Vec<String>, raw: &str) -> Vec<String> {
    if let Some(tag) = normalize_tag(raw) {
        tags.retain(|held| *held != tag);
    }
    tags
}

/// `tags` in the one spelling, each once, in their first order, at most [`MAX_TAGS`]: what a
/// stored list becomes before it is written (a hand-edited sidecar may hold anything).
pub fn cleaned(tags: &[String]) -> Vec<String> {
    tags.iter().fold(Vec::new(), |list, tag| with_tag(list, tag))
}

/// One tag of the library and how many clips hold it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagUse {
    pub tag: String,
    pub clips: usize,
}

/// Every tag of a library, most used first, then by name (module doc, The index).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagIndex {
    by_use: Vec<TagUse>,
}

impl TagIndex {
    /// The index of the clips whose tag lists `clips` yields. A tag counts once per clip.
    pub fn new<'a>(clips: impl IntoIterator<Item = &'a [String]>) -> Self {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for tags in clips {
            for (index, tag) in tags.iter().enumerate() {
                let first = tags.iter().take(index).all(|earlier| earlier != tag);
                if first {
                    *counts.entry(tag.as_str()).or_default() += 1;
                }
            }
        }
        let mut by_use: Vec<TagUse> =
            counts.into_iter().map(|(tag, clips)| TagUse { tag: tag.to_owned(), clips }).collect();
        // The map gave name order; a stable sort by count keeps it among equal counts.
        by_use.sort_by_key(|entry| std::cmp::Reverse(entry.clips));
        Self { by_use }
    }

    /// Most used first, then by name: the "All tags" list after "All tags" and "Favourites".
    pub fn by_use(&self) -> &[TagUse] {
        &self.by_use
    }

    /// Up to `limit` of the most used tags that `own` (a clip's tags) does not hold: the
    /// "+ tag" suggestions of the details panel.
    pub fn suggestions<'a>(
        &'a self,
        own: &'a [String],
        limit: usize,
    ) -> impl Iterator<Item = &'a str> {
        self.by_use
            .iter()
            .filter(move |entry| !own.contains(&entry.tag))
            .map(|entry| entry.tag.as_str())
            .take(limit)
    }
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
        assert_eq!(without_tag(tags, "FUNNY"), strings(&["clutch"]));
        let full = (0..40).fold(Vec::new(), |list, n| with_tag(list, &format!("tag {n}")));
        assert_eq!(full.len(), MAX_TAGS);
        let stored = strings(&["Ace", "ace", "", "For Video", "x".repeat(40).as_str()]);
        assert_eq!(cleaned(&stored), strings(&["ace", "for-video", &"x".repeat(MAX_TAG_CHARS)]));
    }

    #[test]
    fn the_index_counts_clips_per_tag_most_used_first_and_suggests_what_a_clip_lacks() {
        let clips = [
            strings(&["funny", "clutch"]),
            strings(&["clutch"]),
            strings(&["for-video", "clutch", "clutch"]),
            strings(&["funny"]),
            Vec::new(),
        ];
        let index = TagIndex::new(clips.iter().map(Vec::as_slice));
        let listed: Vec<(&str, usize)> =
            index.by_use().iter().map(|entry| (entry.tag.as_str(), entry.clips)).collect();
        assert_eq!(listed, [("clutch", 3), ("funny", 2), ("for-video", 1)], "once per clip");
        let own = strings(&["funny"]);
        assert_eq!(index.suggestions(&own, 5).collect::<Vec<_>>(), ["clutch", "for-video"]);
        assert_eq!(index.suggestions(&own, 1).collect::<Vec<_>>(), ["clutch"]);
        assert_eq!(TagIndex::new([]).by_use(), []);
    }
}
