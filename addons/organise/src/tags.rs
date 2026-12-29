//! Tags: the user's own short words on a clip.
//!
//! A tag has one spelling ([`spelled`]), so `Ace Attempt` and `ace-attempt` are the same. A clip
//! holds each once and at most [`MOST`].

use std::collections::BTreeMap;

use backspin::prelude::*;
use kit_tags::ProvideTags;

use crate::{Organise, count_of};

/// The longest tag, and the most of them on one clip: they stand as chips in a small panel.
const MOST_CHARS: usize = 32;
pub const MOST: usize = 16;
/// How many tags a clip is offered to add with one click.
const SUGGESTED: usize = 5;

/// `raw` in the one spelling of a tag: small letters, words joined by a hyphen. `None` when
/// nothing is left of it.
pub fn spelled(raw: &str) -> Option<String> {
    let words = raw.split(|c: char| c.is_whitespace() || c == '-');
    let words = words.map(|word| word.chars().filter(|c| !c.is_control()).collect::<String>());
    let words: Vec<String> = words.filter(|word| !word.is_empty()).collect();
    let tag: String = words.join("-").to_lowercase().chars().take(MOST_CHARS).collect();
    let tag = tag.trim_end_matches('-');
    (!tag.is_empty()).then(|| tag.to_owned())
}

/// Every tag of the clips, the most used first, then by name.
pub fn in_use(clips: &[Clip]) -> Vec<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for tag in clips.iter().flat_map(|clip| &clip.tags) {
        *counts.entry(tag).or_default() += 1;
    }
    let mut tags: Vec<_> = counts.into_iter().collect();
    tags.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    tags.into_iter().map(|(tag, _)| tag.to_owned()).collect()
}

/// Puts a tag on clips. Those that hold the most a clip can stay as they are, and the user reads
/// so.
pub fn add(ids: &[ClipId], raw: &str) -> Result {
    let Some(tag) = spelled(raw) else { bail!("A tag needs a letter or a digit") };
    let all = ids.iter().filter_map(|id| clips::get(*id));
    let without: Vec<Clip> = all.filter(|clip| !clip.tags.contains(&tag)).collect();
    let (full, free): (Vec<_>, Vec<_>) = without.iter().partition(|clip| clip.tags.len() >= MOST);
    if !free.is_empty() {
        clips::tag(free.iter().map(|clip| clip.id), &[&tag]);
    }
    if !full.is_empty() {
        let has = if full.len() == 1 { "has" } else { "have" };
        bail!("{} {has} {MOST} tags already, the most there can be", count_of(full.len()));
    }
    Ok(())
}

pub fn remove(ids: &[ClipId], raw: &str) {
    if let Some(tag) = spelled(raw) {
        clips::untag(ids.iter().copied(), &[&tag]);
    }
}

impl Organise {
    /// The tags in a clip's details: what it has, a field for more, and what it might get.
    pub(crate) fn tags(&self, clip: &Clip) -> View {
        let id = clip.id;
        let known = in_use(&clips::find().all());
        let missing: Vec<&String> = known.iter().filter(|tag| !clip.tags.contains(tag)).collect();
        let own = clip.tags.iter().map(|tag| {
            let untag = Self::untag.with((id, tag.clone()));
            chip(tag).icon(Icon::X).hint(format!("Remove {tag}")).on_click(untag)
        });
        let offered = missing.iter().take(SUGGESTED).map(|tag| {
            let add = Self::tag.with((id, (*tag).clone()));
            chip(*tag).icon(Icon::PLUS).muted().hint(format!("Add {tag}")).on_click(add)
        });
        let more =
            field(&self.typed_tag).placeholder("Add a tag").suggests(missing.iter().copied());
        column((
            wrap(own.collect::<Vec<_>>()),
            more.on_submit(Self::tag_typed.with(id)),
            wrap(offered.collect::<Vec<_>>()),
        ))
    }

    fn tag(&self, (clip, tag): (ClipId, String)) -> Result {
        add(&[clip], &tag)
    }

    fn untag(&self, (clip, tag): (ClipId, String)) {
        remove(&[clip], &tag);
    }

    fn tag_typed(&self, clip: ClipId, typed: String) -> Result {
        add(&[clip], &typed)?;
        self.typed_tag.take();
        Ok(())
    }

    /// Clips dropped on a tag of the rail.
    pub(crate) fn tag_dropped(&self, tag: String, clips: Vec<ClipId>) -> Result {
        add(&clips, &tag)
    }

    pub(crate) fn pick_tags(&self, clips: Vec<Clip>) {
        let clips: Vec<ClipId> = clips.iter().map(|clip| clip.id).collect();
        sheet::popup(format!("Tags of {}", count_of(clips.len())), PickTags { clips });
    }
}

/// The small list of tags for one clip or a selection.
struct PickTags {
    clips: Vec<ClipId>,
}

impl Sheet for PickTags {
    fn view(&self) -> View {
        let all = clips::find().all();
        let own: Vec<&Clip> = all.iter().filter(|clip| self.clips.contains(&clip.id)).collect();
        let rows = in_use(&all).into_iter().map(|tag| {
            let held = own.iter().filter(|clip| clip.tags.contains(&tag)).count();
            crate::share_row(&tag, &tag, held, own.len())
        });
        let picker = picker("Find or add a tag", rows);
        picker.on_pick(Self::switch).on_create("Add", Self::create).into_view()
    }
}

impl PickTags {
    fn switch(&self, row: Picked) -> Result {
        if row.is_on {
            return add(&self.clips, &row.key);
        }
        remove(&self.clips, &row.key);
        Ok(())
    }

    fn create(&self, name: String) -> Result {
        add(&self.clips, &name)?;
        sheet::close();
        Ok(())
    }
}

impl ProvideTags for Organise {
    async fn add(&self, clips: Vec<ClipId>, tags: Vec<String>) -> Result {
        tags.iter().try_for_each(|tag| add(&clips, tag))
    }

    async fn remove(&self, clips: Vec<ClipId>, tags: Vec<String>) -> Result {
        for tag in &tags {
            remove(&clips, tag);
        }
        Ok(())
    }

    async fn in_use(&self) -> Result<Vec<String>> {
        Ok(in_use(&clips::find().all()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_has_one_spelling_whatever_was_typed() {
        let cases = [
            ("clutch", Some("clutch")),
            ("  Ace Attempt  ", Some("ace-attempt")),
            ("FOR - video", Some("for-video")),
            ("--a--b--", Some("a-b")),
            ("tab\tand\nline", Some("tab-and-line")),
            ("bell\u{7}", Some("bell")),
            ("Übung", Some("übung")),
            (" - ", None),
            ("", None),
        ];
        for (raw, tag) in cases {
            assert_eq!(spelled(raw).as_deref(), tag, "{raw:?}");
        }
        let cut = spelled(&format!("{} tail", "y".repeat(MOST_CHARS - 1))).unwrap();
        assert_eq!(cut, "y".repeat(MOST_CHARS - 1), "a cut leaves no hyphen at the end");
    }
}
