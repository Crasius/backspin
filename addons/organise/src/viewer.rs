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
use crate::tags::{self, MOST, MOST_CHARS};
use crate::tree::{Collection, Id, Tree};
use crate::{Filing, Organise, filed, refused};

/// How many collections stand there while the list is closed, and how many tags are offered.
const FEW: usize = 4;
const SUGGESTED: usize = 3;
/// The height of a line of tags.
const PILLS: f32 = 32.0;

#[derive(Default)]
pub struct Viewer {
    open: State<Option<List>>,
    clip: RefCell<Rc<OfClip>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum List {
    Tags,
    Collections,
}

/// What is kept for the clip that is there.
#[derive(Default)]
struct OfClip {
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
struct Line {
    id: Id,
    path: String,
    /// Its place in the tree, which its colour follows.
    place: usize,
    by_hand: bool,
    by_rule: bool,
}

impl Viewer {
    fn of(&self, clip: ClipId) -> Rc<OfClip> {
        let mut own = self.clip.borrow_mut();
        if own.id != Some(clip) {
            *own = Rc::new(OfClip { id: Some(clip), ..OfClip::default() });
        }
        Rc::clone(&own)
    }
}

impl Organise {
    pub(crate) fn viewer_tags(&self, clip: &Clip) -> View {
        let own = self.viewer.of(clip.id);
        let is_open = self.viewer.open.get() == Some(List::Tags);
        let index = self.index();
        let end = if is_open {
            (t!("organize.done"), t!("organize.done_tags"))
        } else {
            (t!("organize.all"), t!("organize.all_tags"))
        };
        let end = button(end.0).quiet().named(end.1);
        let end = end.on_click(Self::toggle_list.with(List::Tags));
        let heading = heading_row(t!("organize.tags"), clip.tags.len(), end);
        let held = |tag: &String| {
            chip(tag).key(tag).on_remove::<_, (), _>(Self::untag_seen.with(tag.clone()))
        };
        let held: Vec<View> = clip.tags.iter().map(held).collect();
        let held = (!held.is_empty()).then(|| wrap(held).gap(Space::Small).height(PILLS));
        let view = if is_open {
            column((heading, held, self.find_tags(clip, &own, &index))).alone(true)
        } else {
            let opener = opener(t!("organize.find_tag"), "#");
            let opener = opener.on_click(Self::toggle_list.with(List::Tags));
            let room = if clip.tags.len() < MOST { SUGGESTED } else { 0 };
            let offered = index.missing(&clip.tags).take(room);
            let add =
                |tag: &String| tags::suggestion(tag).on_click(Self::tag_seen.with(tag.clone()));
            let offered: Vec<View> = offered.map(add).collect();
            let offered =
                (!offered.is_empty()).then(|| wrap(offered).gap(Space::Small).height(PILLS));
            column((heading, held, opener, offered))
        };
        view.gap(Space::Medium).tools(self.undo_button(&own, List::Collections))
    }

    pub(crate) fn viewer_collections(&self, clip: &Clip) -> View {
        let own = self.viewer.of(clip.id);
        let is_open = self.viewer.open.get() == Some(List::Collections);
        let lines = self.shelf.read(|shelf| lines(&shelf.tree, clip, &own));
        let count = lines.iter().filter(|line| line.by_hand || line.by_rule).count();
        let end = if is_open {
            (t!("organize.done"), t!("organize.done_collections"))
        } else {
            (t!("organize.all"), t!("organize.all_collections"))
        };
        let end = button(end.0).quiet().named(end.1);
        let end = end.on_click(Self::toggle_list.with(List::Collections));
        let heading = heading_row(t!("organize.collections"), count, end);
        if is_open {
            let finder = self.find_collections(&own, &lines);
            let view = column((heading, finder)).gap(Space::Medium).alone(true);
            return view.tools(self.undo_button(&own, List::Tags));
        }
        let opener = opener(t!("organize.find_collection"), "C").listed_as(t!("sheet.collection"));
        let opener = opener.on_click(Self::toggle_list.with(List::Collections));
        let few: Vec<View> = lines.iter().take(FEW).map(tick_of).collect();
        let head = column((heading, opener)).gap(Space::Medium);
        column((head, column(few).gap(Space::None))).gap(Space::Small)
    }

    /// Stands in the head of the details, once: not while the `other` list has it alone.
    fn undo_button(&self, own: &OfClip, other: List) -> Option<View> {
        let has_undo = own.undo.read(Option::is_some) && self.viewer.open.get() != Some(other);
        has_undo.then(|| {
            let undo = button("").icon(Icon::ARROW_COUNTER_CLOCKWISE).hint(t!("viewer.undo"));
            undo.shortcut("Ctrl+Z").on_click(Self::undo)
        })
    }

    fn toggle_list(&self, list: List) {
        self.now().typed.set(String::new());
        let is_open = self.viewer.open.get() == Some(list);
        self.viewer.open.set((!is_open).then_some(list));
    }

    fn close_list(&self) {
        self.now().typed.set(String::new());
        self.viewer.open.set(None);
    }

    pub(crate) fn leave_viewer(&self) {
        self.viewer.open.set(None);
        self.viewer.clip.take();
    }

    /// The clip that is there.
    fn now(&self) -> Rc<OfClip> {
        Rc::clone(&self.viewer.clip.borrow())
    }

    fn find_tags(&self, clip: &Clip, own: &OfClip, index: &Index) -> View {
        let typed = own.typed.get();
        let found = found_tags(&typed, index);
        let limit = limit(&clip.tags, &typed);
        let can_add = !typed.trim().is_empty() && !is_first_tag(&found, &typed) && limit.is_none();
        let add = can_add.then(|| {
            let add = Self::add_typed_tags.with(typed);
            button(t!("organize.add_tags")).icon(Icon::PLUS).grow().on_click(add)
        });
        let note = match limit {
            Some(limit) => small(limit).tone(Tone::Warning),
            None => small(t!("organize.commas")).muted(),
        };
        let lines = found.iter().map(|tag| {
            let is_on = clip.tags.contains(tag);
            let line = tick(*tag, is_on).key(tag).icon(Icon::TAG).hint(*tag);
            let line = line.on_change(Self::switch_tag.with((*tag).clone()));
            if is_on || clip.tags.len() < MOST { line } else { line.disabled("") }
        });
        finder(&own.typed, lines.collect::<Vec<_>>())
            .placeholder(t!("organize.find_tag"))
            .tools((add, note))
            .on_submit(Self::enter_tag)
            .on_leave(Self::close_list)
            .into_view()
    }

    fn find_collections(&self, own: &OfClip, lines: &[Line]) -> View {
        let typed = own.typed.get();
        let found = found_collections(&typed, lines);
        let can_create = !typed.trim().is_empty() && !is_first_collection(&found, &typed);
        let create = can_create.then(|| {
            let create = Self::create_typed.with(typed);
            button(t!("organize.create")).icon(Icon::PLUS).grow().on_click(create)
        });
        let note = small(t!("organize.parent")).muted();
        finder(&own.typed, found.into_iter().map(tick_of).collect::<Vec<_>>())
            .placeholder(t!("organize.find_collection"))
            .tools((create, note))
            .on_submit(Self::enter_collection)
            .on_leave(Self::close_list)
            .into_view()
    }

    /// Enter in the search over the tags: the first match, and what was typed when there is none or
    /// it is several.
    fn enter_tag(&self, typed: String) {
        let Some(clip) = self.now().id.and_then(clips::get) else { return };
        let index = self.index();
        let found = found_tags(&typed, &index);
        let is_typed = typed.trim().is_empty() || is_first_tag(&found, &typed);
        let is_many = typed.contains([',', ';']) && !is_first_tag(&found, &typed);
        if is_many || found.is_empty() {
            if !is_typed && limit(&clip.tags, &typed).is_none() {
                self.add_typed_tags(typed);
            }
        } else if let Some(tag) = found.first() {
            let is_on = clip.tags.contains(tag);
            if is_on || clip.tags.len() < MOST {
                self.switch_tag((*tag).clone(), !is_on);
            }
        }
    }

    fn enter_collection(&self, typed: String) -> Result {
        let own = self.now();
        let Some(clip) = own.id.and_then(clips::get) else { return Ok(()) };
        let lines = self.shelf.read(|shelf| lines(&shelf.tree, &clip, &own));
        match found_collections(&typed, &lines).first() {
            None if typed.trim().is_empty() => Ok(()),
            None => self.create_typed(typed),
            Some(line) if line.by_rule => Ok(()),
            Some(line) => self.switch_collection(line.id, !line.by_hand),
        }
    }

    fn add_typed_tags(&self, typed: String) {
        self.retag(|tags| tags::with(tags, typed.split([',', ';', '\n'])));
        self.now().typed.set(String::new());
    }

    fn switch_tag(&self, tag: String, is_on: bool) {
        if is_on {
            self.tag_seen(tag);
        } else {
            self.untag_seen(tag);
        }
        self.now().typed.set(String::new());
    }

    fn tag_seen(&self, tag: String) {
        self.retag(|tags| tags::with(tags, std::iter::once(&tag)));
    }

    fn untag_seen(&self, tag: String) {
        self.retag(|tags| tags.iter().filter(|own| **own != tag).cloned().collect());
    }

    /// Changes the tags of the clip that is there, so that it can be taken back.
    fn retag(&self, change: impl FnOnce(&[String]) -> Vec<String>) {
        let own = self.now();
        let Some(clip) = own.id.and_then(clips::get) else { return };
        let after = change(&clip.tags);
        if after != clip.tags {
            tags::put(vec![clip.id], after, clip.tags.clone());
            own.undo.set(Some(Undo::Tags(clip.tags)));
        }
    }

    fn switch_collection(&self, id: Id, is_on: bool) -> Result {
        let own = self.now();
        let Some(clip) = own.id else { return Ok(()) };
        let (filing, back) = if is_on {
            (Filing::into(id), Filing::out_of(id))
        } else {
            (Filing::out_of(id), Filing::into(id))
        };
        self.file(&[clip], filing)?;
        own.undo.set(Some(Undo::File(back)));
        own.typed.set(String::new());
        Ok(())
    }

    /// Makes the collection of a typed path and puts the clip into it.
    fn create_typed(&self, typed: String) -> Result {
        let own = self.now();
        let Some(clip) = own.id else { return Ok(()) };
        own.undo.set(None);
        own.typed.set(String::new());
        let wanted = self.shelf.read(|shelf| shelf.tree.wanted(&typed));
        let Some((parent, name)) = wanted else { return Err(refused(t!("collect.no_target"))) };
        if parent.is_none() && typed.contains('/') {
            return Err(refused(t!("collect.no_parent")));
        }
        let id = self.change(|tree| tree.create(parent, &name))?;
        self.file(&[clip], Filing::into(id))
    }

    fn undo(&self) -> Result {
        let own = self.now();
        let (Some(clip), Some(undo)) = (own.id, own.undo.take()) else { return Ok(()) };
        match undo {
            Undo::Tags(before) => {
                let now = clips::get(clip).map(|clip| clip.tags).unwrap_or_default();
                tags::put(vec![clip], before, now);
                Ok(())
            }
            Undo::File(filing) => self.file(&[clip], filing),
        }
    }
}

/// `Tags 2`, and at its end the button that opens or closes the list.
fn heading_row(words: &str, count: usize, end: View) -> View {
    let count = text(count.to_string()).muted();
    let end = end.height(28.0);
    let row = row((heading(words).strong(), count, spacer(), end)).align(Align::Center);
    row.gap(Space::Small).height(28.0)
}

fn tick_of(line: &Line) -> View {
    let own = tick(&line.path, line.by_hand || line.by_rule).key(line.id);
    let own = own.on_change(Organise::switch_collection.with(line.id));
    if line.by_rule {
        let own = own.icon(Icon::LIGHTNING).tone(Tone::Accent);
        let hint = t!("organize.auto_tip", collection = &line.path);
        own.by_itself(t!("organize.auto")).hint(hint).into_view()
    } else {
        let own = own.icon(Icon::FOLDER_SIMPLE).hue(u32::try_from(line.place).unwrap_or(0));
        own.hint(&line.path).into_view()
    }
}

/// Every collection as it stands for this clip (module doc).
fn lines(tree: &Tree, clip: &Clip, own: &OfClip) -> Vec<Line> {
    let (filed, now) = (filed(clip), app::now());
    let line = |collection: &Collection| {
        let id = collection.id;
        let by_hand = filed.contains(&id);
        let fits = || collection.rules.as_ref().is_some_and(|rules| rules.fits(clip, now));
        Line {
            id,
            path: tree.path(id),
            place: tree.collections.iter().position(|own| own.id == id).unwrap_or(0),
            by_hand,
            by_rule: !by_hand && fits(),
        }
    };
    let mut lines: Vec<Line> = tree.by_use().into_iter().map(line).collect();
    let mut order = own.order.borrow_mut();
    if order.is_empty() {
        lines.sort_by_key(|line| (!line.by_hand, !line.by_rule));
    } else {
        let place = |line: &Line| order.iter().position(|id| *id == line.id).map(|at| at + 1);
        lines.sort_by_cached_key(|line| place(line).unwrap_or(0));
    }
    *order = lines.iter().map(|line| line.id).collect();
    lines
}

/// The tags with what was typed in them, the one that is it first.
fn found_tags<'i>(typed: &str, index: &'i Index) -> Vec<&'i String> {
    let key = tags::spelled(typed).unwrap_or_default();
    let mut found: Vec<&String> = index.tags.iter().filter(|tag| tag.contains(&key)).collect();
    found.sort_by_key(|tag| **tag != key);
    found
}

fn is_first_tag(found: &[&String], typed: &str) -> bool {
    found.first().is_some_and(|tag| tags::spelled(typed).as_ref() == Some(*tag))
}

fn found_collections<'l>(typed: &str, lines: &'l [Line]) -> Vec<&'l Line> {
    let typed = typed.trim().to_lowercase();
    let has_it = |line: &&Line| line.path.to_lowercase().contains(&typed);
    let mut found: Vec<&Line> = lines.iter().filter(has_it).collect();
    found.sort_by_key(|line| line.path.to_lowercase() != typed);
    found
}

fn is_first_collection(found: &[&Line], typed: &str) -> bool {
    found.first().is_some_and(|line| line.path.to_lowercase() == typed.trim().to_lowercase())
}

/// Why the typed tags cannot all go on a clip with `tags`: all or none of them do.
fn limit(tags: &[String], typed: &str) -> Option<String> {
    if tags.len() >= MOST {
        return Some(t!("organize.limit", most = MOST));
    }
    let mut planned = tags.to_vec();
    for word in typed.split([',', ';', '\n']) {
        if word.trim().chars().count() > MOST_CHARS {
            return Some(t!("organize.limit_chars", most = MOST_CHARS));
        }
        if let Some(tag) = tags::spelled(word).filter(|tag| !planned.contains(tag)) {
            if planned.len() == MOST {
                return Some(t!("organize.limit_clip", most = MOST));
            }
            planned.push(tag);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_must_fit_in_full_and_counts_only_distinct_tags() {
        let tags: Vec<_> = (1..MOST).map(|id| id.to_string()).collect();
        assert!(limit(&tags, "1, Clutch, clutch").is_none());
        assert!(limit(&tags, "1, Clutch, ace").is_some());
        assert!(limit(&[], &"a".repeat(MOST_CHARS + 1)).is_some());
    }
}
