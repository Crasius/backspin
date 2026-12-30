//! The tags and the collections of the clip in the player, beside it: what it has, a few to add
//! with one click, and a list of all with a search over it that stands alone while it is open.
//!
//! - **A list stays open** after each change, and when another clip comes; its search starts empty
//!   again. Enter takes the first match, or makes what was typed when nothing matches.
//! - **The last change can be taken back** ([`Undo`]) for as long as its clip is there.
//! - **Closing the player ends both**: it opens with the details of the clip, whichever that is.
//! - **The collections keep their places** while the user ticks them: those the clip was in stood
//!   first when it came. A new one goes to the top.

use std::cell::RefCell;
use std::rc::Rc;

use backspin::prelude::*;

use crate::index::Index;
use crate::tags::{self, MOST_CHARS, MOST_TAGS};
use crate::tree::{Collection, Id, Tree};
use crate::{Filing, Organise, collections_of, decline_with_warning};

/// How many collections stand there while the list is closed, and how many tags are offered.
const SHOWN_WHEN_CLOSED: usize = 4;
const SUGGESTED: usize = 3;
const TAG_LINE_HEIGHT: f32 = 32.0;
const HEADING_HEIGHT: f32 = 28.0;
/// What stands between several typed tags.
const SEPARATORS: [char; 3] = [',', ';', '\n'];

#[derive(Default)]
pub struct Viewer {
    open_list: State<Option<List>>,
    clip: RefCell<Rc<ViewedClip>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum List {
    Tags,
    Collections,
}

/// What is kept for the clip that is there.
#[derive(Default)]
struct ViewedClip {
    id: Option<ClipId>,
    typed: State<String>,
    /// The collections in the order they stand.
    order: RefCell<Vec<Id>>,
    undo: State<Option<Undo>>,
}

/// How the last change is taken back.
#[derive(Clone)]
enum Undo {
    /// These were its tags.
    Tags(Vec<String>),
    File(Filing),
}

/// A line of the list of collections.
struct CollectionLine {
    id: Id,
    path: String,
    /// Its place in the tree, which its colour follows.
    place: usize,
    is_by_hand: bool,
    is_by_rule: bool,
}

impl CollectionLine {
    fn has_clip(&self) -> bool {
        self.is_by_hand || self.is_by_rule
    }
}

impl Viewer {
    /// What is kept for `clip`, empty when another one was there before.
    fn show(&self, clip: ClipId) -> Rc<ViewedClip> {
        let mut viewed = self.clip.borrow_mut();
        if viewed.id != Some(clip) {
            *viewed = Rc::new(ViewedClip { id: Some(clip), ..ViewedClip::default() });
        }
        Rc::clone(&viewed)
    }

    /// The clip that is there.
    fn viewed(&self) -> Rc<ViewedClip> {
        Rc::clone(&self.clip.borrow())
    }
}

impl Organise {
    pub(crate) fn viewer_tags(&self, clip: &Clip) -> View {
        let viewed = self.viewer.show(clip.id);
        let index = self.index();
        let is_open = self.viewer.open_list.get() == Some(List::Tags);

        let heading =
            heading_row(t!("organize.tags"), clip.tags.len(), list_button(List::Tags, is_open));
        let removable = |tag: &String| {
            chip(tag).key(tag).on_remove::<_, (), _>(Self::remove_viewed_tag.with(tag.clone()))
        };
        let tags = tag_line(clip.tags.iter().map(removable).collect());
        let view = if is_open {
            column((heading, tags, self.tag_finder(clip, &viewed, &index))).alone(true)
        } else {
            let opener =
                opener(t!("organize.find_tag"), "#").on_click(Self::toggle_list.with(List::Tags));
            let room = if clip.tags.len() < MOST_TAGS { SUGGESTED } else { 0 };
            let suggest = |tag: &String| {
                tags::suggestion(tag).on_click(Self::add_viewed_tag.with(tag.clone()))
            };
            let suggestions =
                tag_line(index.tags_besides(&clip.tags).take(room).map(suggest).collect());
            column((heading, tags, opener, suggestions))
        };
        view.gap(Space::Medium).tools(self.undo_button(&viewed, List::Collections))
    }

    pub(crate) fn viewer_collections(&self, clip: &Clip) -> View {
        let viewed = self.viewer.show(clip.id);
        let is_open = self.viewer.open_list.get() == Some(List::Collections);
        let lines = self.shelf.read(|shelf| collection_lines(&shelf.tree, clip, &viewed));

        let count = lines.iter().filter(|line| line.has_clip()).count();
        let end = list_button(List::Collections, is_open);
        let heading = heading_row(t!("organize.collections"), count, end);
        if is_open {
            return column((heading, self.collection_finder(&viewed, &lines)))
                .gap(Space::Medium)
                .alone(true)
                .tools(self.undo_button(&viewed, List::Tags));
        }
        let opener = opener(t!("organize.find_collection"), "C")
            .listed_as(t!("sheet.collection"))
            .on_click(Self::toggle_list.with(List::Collections));
        let ticks: Vec<View> = lines.iter().take(SHOWN_WHEN_CLOSED).map(collection_tick).collect();
        let head = column((heading, opener)).gap(Space::Medium);
        column((head, column(ticks).gap(Space::None))).gap(Space::Small)
    }

    /// Stands in the head of the details, once: not while the `other` list has it alone.
    fn undo_button(&self, viewed: &ViewedClip, other: List) -> Option<View> {
        let has_undo = viewed.undo.read(Option::is_some);
        if !has_undo || self.viewer.open_list.get() == Some(other) {
            return None;
        }
        let button = button("")
            .icon(Icon::ARROW_COUNTER_CLOCKWISE)
            .hint(t!("viewer.undo"))
            .shortcut("Ctrl+Z")
            .on_click(Self::undo);
        Some(button)
    }

    fn toggle_list(&self, list: List) {
        self.clear_search();
        let is_open = self.viewer.open_list.get() == Some(list);
        self.viewer.open_list.set((!is_open).then_some(list));
    }

    fn close_list(&self) {
        self.clear_search();
        self.viewer.open_list.set(None);
    }

    fn clear_search(&self) {
        self.viewer.viewed().typed.set(String::new());
    }

    pub(crate) fn leave_viewer(&self) {
        self.viewer.open_list.set(None);
        self.viewer.clip.take();
    }

    fn tag_finder(&self, clip: &Clip, viewed: &ViewedClip, index: &Index) -> View {
        let typed = viewed.typed.get();
        let found = matching_tags(&typed, index);
        let reason_against = reason_not_to_add(&clip.tags, &typed);

        let lines: Vec<_> = found
            .iter()
            .map(|tag| {
                let is_on = clip.tags.contains(tag);
                let line = tick(*tag, is_on)
                    .key(tag)
                    .icon(Icon::TAG)
                    .hint(*tag)
                    .on_change(Self::switch_tag.with((*tag).clone()));
                let can_switch = is_on || clip.tags.len() < MOST_TAGS;
                if can_switch { line } else { line.disabled("") }
            })
            .collect();
        let is_new = !typed.trim().is_empty() && !is_first_tag(&found, &typed);
        let add_button = (is_new && reason_against.is_none()).then(|| {
            button(t!("organize.add_tags"))
                .icon(Icon::PLUS)
                .grow()
                .on_click(Self::add_typed_tags.with(typed))
        });
        let note = match reason_against {
            Some(reason) => small(reason).tone(Tone::Warning),
            None => small(t!("organize.commas")).muted(),
        };
        finder(&viewed.typed, lines)
            .placeholder(t!("organize.find_tag"))
            .tools((add_button, note))
            .on_submit(Self::enter_tag)
            .on_leave(Self::close_list)
            .into_view()
    }

    fn collection_finder(&self, viewed: &ViewedClip, lines: &[CollectionLine]) -> View {
        let typed = viewed.typed.get();
        let found = matching_collections(&typed, lines);
        let ticks: Vec<View> = found.iter().copied().map(collection_tick).collect();
        let is_new = !typed.trim().is_empty() && !is_first_collection(&found, &typed);
        let create_button = is_new.then(|| {
            button(t!("organize.create"))
                .icon(Icon::PLUS)
                .grow()
                .on_click(Self::create_typed_collection.with(typed))
        });
        let note = small(t!("organize.parent")).muted();
        finder(&viewed.typed, ticks)
            .placeholder(t!("organize.find_collection"))
            .tools((create_button, note))
            .on_submit(Self::enter_collection)
            .on_leave(Self::close_list)
            .into_view()
    }

    /// Enter in the search over the tags: the first match, and what was typed when there is none or
    /// it is several.
    fn enter_tag(&self, typed: String) {
        let Some(clip) = self.viewer.viewed().id.and_then(clips::get) else { return };
        let index = self.index();
        let found = matching_tags(&typed, &index);
        let is_known = is_first_tag(&found, &typed);
        let is_several = typed.contains([',', ';']) && !is_known;
        match found.first() {
            Some(tag) if !is_several => {
                let is_on = clip.tags.contains(tag);
                if is_on || clip.tags.len() < MOST_TAGS {
                    self.switch_tag((*tag).clone(), !is_on);
                }
            }
            _ => {
                let is_new = !typed.trim().is_empty() && !is_known;
                if is_new && reason_not_to_add(&clip.tags, &typed).is_none() {
                    self.add_typed_tags(typed);
                }
            }
        }
    }

    fn enter_collection(&self, typed: String) -> Result {
        let viewed = self.viewer.viewed();
        let Some(clip) = viewed.id.and_then(clips::get) else { return Ok(()) };
        let lines = self.shelf.read(|shelf| collection_lines(&shelf.tree, &clip, &viewed));
        match matching_collections(&typed, &lines).first() {
            None if typed.trim().is_empty() => Ok(()),
            None => self.create_typed_collection(typed),
            Some(line) if line.is_by_rule => Ok(()),
            Some(line) => self.switch_collection(line.id, !line.is_by_hand),
        }
    }

    fn add_typed_tags(&self, typed: String) {
        self.change_viewed_tags(|tags| tags::with_added(tags, typed.split(SEPARATORS)));
        self.clear_search();
    }

    fn switch_tag(&self, tag: String, is_on: bool) {
        if is_on {
            self.add_viewed_tag(tag);
        } else {
            self.remove_viewed_tag(tag);
        }
        self.clear_search();
    }

    fn add_viewed_tag(&self, tag: String) {
        self.change_viewed_tags(|tags| tags::with_added(tags, std::iter::once(&tag)));
    }

    fn remove_viewed_tag(&self, tag: String) {
        self.change_viewed_tags(|tags| tags.iter().filter(|held| **held != tag).cloned().collect());
    }

    /// Changes the tags of the clip that is there, so that it can be taken back.
    fn change_viewed_tags(&self, change: impl FnOnce(&[String]) -> Vec<String>) {
        let viewed = self.viewer.viewed();
        let Some(clip) = viewed.id.and_then(clips::get) else { return };
        let new_tags = change(&clip.tags);
        if new_tags != clip.tags {
            tags::change_tags(vec![clip.id], new_tags, clip.tags.clone());
            viewed.undo.set(Some(Undo::Tags(clip.tags)));
        }
    }

    fn switch_collection(&self, id: Id, is_on: bool) -> Result {
        let viewed = self.viewer.viewed();
        let Some(clip_id) = viewed.id else { return Ok(()) };
        let (into, out_of) = (Filing::into(id), Filing::out_of(id));
        let (filing, way_back) = if is_on { (into, out_of) } else { (out_of, into) };
        self.file_clips(&[clip_id], filing)?;
        viewed.undo.set(Some(Undo::File(way_back)));
        viewed.typed.set(String::new());
        Ok(())
    }

    /// Makes the collection of a typed path and puts the clip into it.
    fn create_typed_collection(&self, typed: String) -> Result {
        let viewed = self.viewer.viewed();
        let Some(clip_id) = viewed.id else { return Ok(()) };
        viewed.undo.set(None);
        viewed.typed.set(String::new());
        let wanted = self.shelf.read(|shelf| shelf.tree.wanted_collection(&typed));
        let Some((parent, name)) = wanted else {
            return Err(decline_with_warning(t!("collect.no_target")));
        };
        if parent.is_none() && typed.contains('/') {
            return Err(decline_with_warning(t!("collect.no_parent")));
        }
        let id = self.change_collections(|tree| tree.create(parent, &name))?;
        self.file_clips(&[clip_id], Filing::into(id))
    }

    fn undo(&self) -> Result {
        let viewed = self.viewer.viewed();
        let Some(clip_id) = viewed.id else { return Ok(()) };
        match viewed.undo.take() {
            None => Ok(()),
            Some(Undo::Tags(old_tags)) => {
                let tags = clips::get(clip_id).map(|clip| clip.tags).unwrap_or_default();
                tags::change_tags(vec![clip_id], old_tags, tags);
                Ok(())
            }
            Some(Undo::File(filing)) => self.file_clips(&[clip_id], filing),
        }
    }
}

/// "All" opens the list, "Done" closes it.
fn list_button(list: List, is_open: bool) -> View {
    let words = if is_open { t!("organize.done") } else { t!("organize.all") };
    let name = match (list, is_open) {
        (List::Tags, true) => t!("organize.done_tags"),
        (List::Tags, false) => t!("organize.all_tags"),
        (List::Collections, true) => t!("organize.done_collections"),
        (List::Collections, false) => t!("organize.all_collections"),
    };
    button(words).quiet().named(name).on_click(Organise::toggle_list.with(list))
}

/// `Tags 2`, and at its end the button that opens or closes the list.
fn heading_row(words: &str, count: usize, end: View) -> View {
    let count = text(count.to_string()).muted();
    row((heading(words).strong(), count, spacer(), end.height(HEADING_HEIGHT)))
        .align(Align::Center)
        .gap(Space::Small)
        .height(HEADING_HEIGHT)
}

/// Without a tag there is no line.
fn tag_line(tags: Vec<View>) -> Option<View> {
    (!tags.is_empty()).then(|| wrap(tags).gap(Space::Small).height(TAG_LINE_HEIGHT))
}

fn collection_tick(line: &CollectionLine) -> View {
    let tick = tick(&line.path, line.has_clip())
        .key(line.id)
        .on_change(Organise::switch_collection.with(line.id));
    if line.is_by_rule {
        tick.icon(Icon::LIGHTNING)
            .tone(Tone::Accent)
            .by_itself(t!("organize.auto"))
            .hint(t!("organize.auto_tip", collection = &line.path))
            .into_view()
    } else {
        tick.icon(Icon::FOLDER_SIMPLE)
            .hue(u32::try_from(line.place).unwrap_or(0))
            .hint(&line.path)
            .into_view()
    }
}

/// Every collection as it stands for this clip (module doc).
fn collection_lines(tree: &Tree, clip: &Clip, viewed: &ViewedClip) -> Vec<CollectionLine> {
    let by_hand = collections_of(clip);
    let now = app::now();
    let line_of = |collection: &Collection| {
        let id = collection.id;
        let is_by_hand = by_hand.contains(&id);
        let fits = || collection.rules.as_ref().is_some_and(|rules| rules.fits(clip, now));
        CollectionLine {
            id,
            path: tree.path(id),
            place: tree.position(id).unwrap_or(0),
            is_by_hand,
            is_by_rule: !is_by_hand && fits(),
        }
    };
    let mut lines: Vec<CollectionLine> = tree.by_last_use().into_iter().map(line_of).collect();
    let mut order = viewed.order.borrow_mut();
    if order.is_empty() {
        lines.sort_by_key(|line| (!line.is_by_hand, !line.is_by_rule));
    } else {
        // A new one has no place yet: `None` comes before every place.
        lines.sort_by_cached_key(|line| order.iter().position(|id| *id == line.id));
    }
    *order = lines.iter().map(|line| line.id).collect();
    lines
}

/// The tags with what was typed in them, the one that is it first.
fn matching_tags<'index>(typed: &str, index: &'index Index) -> Vec<&'index String> {
    let wanted = tags::normalized(typed).unwrap_or_default();
    let mut found: Vec<&String> = index.tags.iter().filter(|tag| tag.contains(&wanted)).collect();
    found.sort_by_key(|tag| **tag != wanted);
    found
}

/// Whether the first match is what was typed, not only something with it inside.
fn is_first_tag(found: &[&String], typed: &str) -> bool {
    found.first().is_some_and(|tag| tags::normalized(typed).as_ref() == Some(*tag))
}

fn matching_collections<'lines>(
    typed: &str,
    lines: &'lines [CollectionLine],
) -> Vec<&'lines CollectionLine> {
    let wanted = typed.trim().to_lowercase();
    let mut found: Vec<&CollectionLine> =
        lines.iter().filter(|line| line.path.to_lowercase().contains(&wanted)).collect();
    found.sort_by_key(|line| line.path.to_lowercase() != wanted);
    found
}

fn is_first_collection(found: &[&CollectionLine], typed: &str) -> bool {
    found.first().is_some_and(|line| line.path.to_lowercase() == typed.trim().to_lowercase())
}

/// Why the typed tags cannot all go on a clip with `tags`: all or none of them do.
fn reason_not_to_add(tags: &[String], typed: &str) -> Option<String> {
    if tags.len() >= MOST_TAGS {
        return Some(t!("organize.limit", most = MOST_TAGS));
    }
    let mut planned = tags.to_vec();
    for word in typed.split(SEPARATORS) {
        if word.trim().chars().count() > MOST_CHARS {
            return Some(t!("organize.limit_chars", most = MOST_CHARS));
        }
        let Some(tag) = tags::normalized(word) else { continue };
        if planned.contains(&tag) {
            continue;
        }
        if planned.len() == MOST_TAGS {
            return Some(t!("organize.limit_clip", most = MOST_TAGS));
        }
        planned.push(tag);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_must_fit_in_full_and_counts_only_distinct_tags() {
        let tags: Vec<_> = (1..MOST_TAGS).map(|number| number.to_string()).collect();
        assert!(reason_not_to_add(&tags, "1, Clutch, clutch").is_none());
        assert!(reason_not_to_add(&tags, "1, Clutch, ace").is_some());
        assert!(reason_not_to_add(&[], &"a".repeat(MOST_CHARS + 1)).is_some());
    }
}
