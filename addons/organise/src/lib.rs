//! Collections and tags: the user's own order in their clips.
//!
//! - **A collection** shows the clips put into it by hand, those its rules match, and those of the
//!   collections in it ([`index::Index`]). Which ones exist is one saved value ([`Shelf`]); in which
//!   a clip was put is a fact of the clip ([`Filed`]), so it moves with the clip. Backspin keeps
//!   both where it had them before this was an add-on: in `collections.json` and the clip's file.
//! - **Deleting one** touches no clip. An id no collection has is passed over, and drops out of a
//!   clip when that is filed the next time.
//! - **A file that cannot be read** is never written over: there are no collections then, and none
//!   can be made ([`Organise::change_collections`]).

mod change;
mod head;
mod index;
mod quick;
mod rail;
mod rule;
mod rules;
mod sentence;
mod tags;
mod tree;
mod viewer;

use backspin::contract::op::Target;
use backspin::prelude::*;

use change::ClipPart;
use index::Index;
use rules::Rules;
use tree::{Id, Refusal, Tree};

#[derive(Default)]
pub struct Organise {
    shelf: Saved<Shelf>,
    /// The collections whose wall leaves out the clips of those in them.
    alone: Saved<Alone>,
    index: Memo<Index>,
    /// The collection whose name is being typed.
    collection_being_named: State<Option<Id>>,
    details: tags::Details,
    viewer: viewer::Viewer,
}

/// What is saved: the file with the collections, or why there is none.
#[data]
#[derive(Default)]
struct Shelf {
    #[serde(default)]
    tree: Tree,
    /// Why the file could not be read.
    #[serde(default, skip_serializing)]
    unread: Option<String>,
    /// The file was no list of collections and was put aside.
    #[serde(default, skip_serializing)]
    is_damaged: bool,
}

#[data]
#[derive(Default)]
struct Alone(Vec<Id>);

/// The collections the user put a clip into by hand.
#[fact]
struct Filed {
    collections: Vec<Id>,
}

impl Addon for Organise {
    fn setup(app: &mut Setup<Self>) {
        // Collections and tags were a part of Backspin.
        app.enabled_by_default();
        app.on(Self::warn_about_unread_file);
        app.rail(t!("collections.title"), Self::rail).icon(Icon::STACK);
        app.shown_head(Self::head);
        app.clip_menu(t!("menu.tag"), Self::pick_tags)
            .key("T")
            .group(group::ORGANISE)
            .changes_clip()
            .for_many(|count| t!("menu.many.tag", count));
        app.clip_menu(t!("menu.collect"), Self::pick_collections)
            .key("C")
            .icon(Icon::STACK)
            .group(group::ORGANISE)
            .changes_clip()
            .for_many(|count| t!("menu.many.collect", count))
            .in_selection_bar(t!("select.collect"), t!("select.collect_tip"), |count| {
                t!("select.collect_name", count)
            });
        app.clip_details(t!("details.tags"), Self::tags).group(group::ORGANISE);
        app.player_details(t!("organize.tags"), Self::viewer_tags).on_close(Self::leave_viewer);
        app.player_details(t!("organize.collections"), Self::viewer_collections);
        app.wall_tool(t!("filters.save"), Self::save_filter).needs_filter();
        app.may(Permission::ChangeClips, t!("may.change_clips"));
    }
}

/// Which clips move with a change: into the one, out of the other.
#[derive(Clone, Copy)]
struct Filing {
    into: Option<Id>,
    out_of: Option<Id>,
}

impl Filing {
    fn into(id: Id) -> Self {
        Self { into: Some(id), out_of: None }
    }

    fn out_of(id: Id) -> Self {
        Self { into: None, out_of: Some(id) }
    }

    /// Whether `clip` is somewhere else by hand afterwards.
    fn moves(self, clip: &Clip) -> bool {
        let collections = collections_of(clip);
        let is_added = self.into.is_some_and(|id| !collections.contains(&id));
        let is_taken_out = self.out_of.is_some_and(|id| collections.contains(&id));
        is_added || is_taken_out
    }

    /// Where `clip` is by hand afterwards; the ids no collection has any more are left out.
    fn filed_after(self, clip: &Clip, saved_shelf: &Saved<Shelf>) -> Filed {
        let mut collections = saved_shelf.read(|shelf| shelf.tree.known_ids(&collections_of(clip)));
        collections.retain(|id| Some(*id) != self.out_of);
        collections.extend(self.into.filter(|id| !collections.contains(id)));
        Filed { collections }
    }
}

/// Tells the user why something did not come about, and ends what they started.
fn decline_with_warning(reason: impl Into<String>) -> Error {
    let reason = reason.into();
    app::tell_warning(&reason);
    Error::of(FaultKind::Declined, reason)
}

impl Organise {
    /// Says once what became of the file.
    fn warn_about_unread_file(&self, _: Started) -> Result {
        self.shelf.read(|shelf| match &shelf.unread {
            Some(error) => Err(decline_with_warning(t!("shelf.not_read", error))),
            None if shelf.is_damaged => Err(decline_with_warning(t!("shelf.damaged"))),
            None => Ok(()),
        })
    }

    fn can_change(&self) -> bool {
        self.shelf.read(|shelf| shelf.unread.is_none())
    }

    /// Changes the collections, or says why not and leaves them.
    fn change_collections<R>(
        &self,
        change: impl FnOnce(&mut Tree) -> Result<R, Refusal>,
    ) -> Result<R> {
        if !self.can_change() {
            return Err(decline_with_warning(t!("shelf.locked")));
        }
        let changed = self.shelf.try_update(|shelf| change(&mut shelf.tree));
        changed.map_err(|refusal| decline_with_warning(refusal.to_string()))
    }

    /// Makes one, shows it and asks for its name.
    fn create_collection(&self, parent: Option<Id>) -> Result {
        let id = self
            .change_collections(|tree| tree.create_numbered(parent, t!("collections.new_name")))?;
        self.show_and_ask_name(id, false);
        Ok(())
    }

    fn show_and_ask_name(&self, id: Id, clears_filter: bool) {
        self.collection_being_named.set(Some(id));
        let shows = self.shelf.read(|shelf| {
            let collection = shelf.tree.get(id)?;
            Some(rail::wall_of(&shelf.tree, collection))
        });
        let Some(shows) = shows else { return };
        app::open(Target::Wall(Shows { clips: self.clips_in(id), clears_filter, ..shows }));
    }

    fn rename_collection(&self, id: Id, name: String) -> Result {
        let renamed = self.change_collections(|tree| tree.rename(id, &name));
        // The field stays open when the name is refused.
        self.collection_being_named.set(renamed.is_err().then_some(id));
        renamed
    }

    fn start_rename(&self, id: Id) {
        self.collection_being_named.set(Some(id));
    }

    async fn delete_collection(&self, id: Id) -> Result {
        let clip_count = self.index().clip_count(id);
        let tree = self.shelf.read(|shelf| shelf.tree.clone());
        let Some(collection) = tree.get(id) else {
            return Err(decline_with_warning(Refusal::Gone.to_string()));
        };
        let inside = tree.all_inside(id);
        let names_inside: Vec<&str> = inside.iter().map(|inner| inner.name.as_str()).collect();

        let title = t!("collections.remove.title", name = &collection.name);
        let clips_stay = t!("collections.remove.clips", count = clip_count);
        let text = format!("{}{clips_stay}", line_about_inside(&names_inside));
        app::confirm_danger(title, text, t!("collections.remove.yes")).await?;

        let deleted = self.change_collections(|tree| tree.delete(id))?;
        if self.alone.read(|alone| alone.0.iter().any(|id| deleted.contains(id))) {
            self.alone.update(|alone| alone.0.retain(|id| !deleted.contains(id)));
        }
        Ok(())
    }

    /// "Save as collection": the filter of the wall as rules, in the collection the wall shows.
    fn save_filter(&self, wall: OnWall) -> Result {
        let parent = wall.filter.shown.as_deref().and_then(|key| key.parse().ok());
        let rules = Rules::of_wall(wall.filter);
        let id = self.change_collections(|tree| {
            let id = tree.create_numbered(parent, t!("collections.new_name"))?;
            tree.set_rules(id, rules)?;
            Ok(id)
        })?;
        self.show_and_ask_name(id, true);
        Ok(())
    }

    /// Puts clips into a collection by hand, out of one, or both. One a clip was put into counts as
    /// used.
    fn file_clips(&self, clip_ids: &[ClipId], filing: Filing) -> Result {
        if let Some(id) = filing.into {
            self.change_collections(|tree| tree.mark_used(id, app::now()))?;
        }
        let clips = clip_ids.iter().filter_map(|id| clips::get(*id));
        let moved: Vec<ClipId> =
            clips.filter(|clip| filing.moves(clip)).map(|clip| clip.id).collect();
        if moved.is_empty() {
            return Ok(());
        }
        let saved_shelf = self.shelf.clone();
        change::change_clips(moved, ClipPart::Collections, move |clip_ids| {
            let clips = clip_ids.iter().filter_map(|id| clips::get(*id));
            let filed = clips.map(|clip| (clip.id, filing.filed_after(&clip, &saved_shelf)));
            clips::facts_of(filed.collect::<Vec<_>>())
        });
        Ok(())
    }

    /// Whether the wall of `id` has the clips of the collections in it.
    fn has_clips_from_inside(&self, id: Id) -> bool {
        self.alone.read(|alone| !alone.0.contains(&id))
    }
}

/// Where the user put a clip by hand.
fn collections_of(clip: &Clip) -> Vec<Id> {
    clip.fact::<Filed>().map(|filed| filed.collections).unwrap_or_default()
}

/// Which collections are deleted with the one they are in; empty when there are none.
fn line_about_inside(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [name] => t!("collections.remove.one_sub", name = *name) + "\n",
        [others @ .., last] => {
            let (count, others) = (names.len(), others.join(", "));
            t!("collections.remove.subs", count, names = others, last = *last) + "\n"
        }
    }
}

backspin::export!(Organise);

#[cfg(test)]
mod tests;
