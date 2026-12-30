//! Collections and tags: the user's own order in their clips.
//!
//! - **A collection** shows the clips put into it by hand, those its rules match, and those of the
//!   collections in it ([`index::Index`]). Which ones exist is one saved value ([`Shelf`]); in which
//!   a clip was put is a fact of the clip ([`Filed`]), so it moves with the clip. Backspin keeps
//!   both where it had them before this was an add-on: in `collections.json` and the clip's file.
//! - **Deleting one** touches no clip. An id no collection has is passed over, and drops out of a
//!   clip when that is filed the next time.
//! - **A file that cannot be read** is never written over: there are no collections then, and none
//!   can be made ([`Organise::change`]).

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

use change::What;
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
    naming: State<Option<Id>>,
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
        app.on(Self::started);
        app.rail(t!("collections.title"), Self::rail).icon(Icon::STACK);
        app.shown_head(Self::head);
        let tag = app
            .clip_menu(t!("menu.tag"), Self::pick_tags)
            .key("T")
            .group(group::ORGANISE)
            .changes_clip();
        tag.for_many(|count| t!("menu.many.tag", count));
        let collect =
            app.clip_menu(t!("menu.collect"), Self::pick_collections).key("C").changes_clip();
        let collect = collect.icon(Icon::STACK).group(group::ORGANISE);
        collect.for_many(|count| t!("menu.many.collect", count)).on_selection(
            t!("select.collect"),
            t!("select.collect_tip"),
            |count| t!("select.collect_name", count),
        );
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

    /// Where `clip` is by hand afterwards; the ids no collection has any more are left out.
    fn of(self, clip: &Clip, saved: &Saved<Shelf>) -> Filed {
        let mut collections = saved.read(|shelf| shelf.tree.known(&filed(clip)));
        collections.retain(|own| Some(*own) != self.out_of);
        collections.extend(self.into.filter(|into| !collections.contains(into)));
        Filed { collections }
    }
}

/// Tells the user why something did not come about, and ends what they started.
fn refused(why: impl Into<String>) -> Error {
    let why = why.into();
    app::tell_warning(&why);
    Error::of(FaultKind::Declined, why)
}

impl Organise {
    /// Says once what became of the file.
    fn started(&self, _: Started) -> Result {
        self.shelf.read(|shelf| match (&shelf.unread, shelf.is_damaged) {
            (Some(error), _) => Err(refused(t!("shelf.not_read", error))),
            (None, true) => Err(refused(t!("shelf.damaged"))),
            (None, false) => Ok(()),
        })
    }

    fn can_change(&self) -> bool {
        self.shelf.read(|shelf| shelf.unread.is_none())
    }

    /// Changes the collections, or says why not and leaves them.
    fn change<R>(&self, change: impl FnOnce(&mut Tree) -> Result<R, Refusal>) -> Result<R> {
        if !self.can_change() {
            return Err(refused(t!("shelf.locked")));
        }
        let changed = self.shelf.try_update(|shelf| change(&mut shelf.tree));
        changed.map_err(|refusal| refused(refusal.to_string()))
    }

    /// Makes one, shows it and asks for its name.
    fn create(&self, parent: Option<Id>) -> Result {
        let id = self.change(|tree| tree.create_numbered(parent, t!("collections.new_name")))?;
        self.name_new(id, false);
        Ok(())
    }

    fn name_new(&self, id: Id, clears_filter: bool) {
        self.naming.set(Some(id));
        let shown =
            self.shelf.read(|shelf| shelf.tree.get(id).map(|own| rail::shown(&shelf.tree, own)));
        let Some(shown) = shown else { return };
        app::open(Target::Wall(Shows { clips: self.clips_in(id), clears_filter, ..shown }));
    }

    fn rename(&self, id: Id, name: String) -> Result {
        let renamed = self.change(|tree| tree.rename(id, &name));
        // The field stays open when the name is refused.
        self.naming.set(renamed.is_err().then_some(id));
        renamed
    }

    fn start_rename(&self, id: Id) {
        self.naming.set(Some(id));
    }

    async fn delete(&self, id: Id) -> Result {
        let index = self.index();
        let tree = self.shelf.read(|shelf| shelf.tree.clone());
        let own = tree.get(id).ok_or_else(|| refused(Refusal::Gone.to_string()))?;
        let inside: Vec<&str> = tree.below(id).iter().map(|own| own.name.as_str()).collect();
        let inside = match inside.as_slice() {
            [] => String::new(),
            [one] => t!("collections.remove.one_sub", name = *one) + "\n",
            [rest @ .., last] => {
                let (count, names) = (inside.len(), rest.join(", "));
                t!("collections.remove.subs", count, names, last = *last) + "\n"
            }
        };
        let clips = t!("collections.remove.clips", count = index.clips(id, true).len());
        let title = t!("collections.remove.title", name = &own.name);
        let text = format!("{inside}{clips}");
        app::confirm_danger(title, text, t!("collections.remove.yes")).await?;
        let gone = self.change(|tree| tree.delete(id))?;
        if self.alone.read(|own| own.0.iter().any(|id| gone.contains(id))) {
            self.alone.update(|own| own.0.retain(|id| !gone.contains(id)));
        }
        Ok(())
    }

    /// "Save as collection": the filter of the wall as rules, in the collection the wall shows.
    fn save_filter(&self, wall: OnWall) -> Result {
        let parent = wall.filter.shown.as_deref().and_then(|key| key.parse().ok());
        let rules = Rules::of_wall(wall.filter);
        let id = self.change(|tree| {
            let id = tree.create_numbered(parent, t!("collections.new_name"))?;
            tree.set_rules(id, rules)?;
            Ok(id)
        })?;
        self.name_new(id, true);
        Ok(())
    }

    /// Puts clips into a collection by hand, out of one, or both. One a clip was put into counts as
    /// used.
    fn file(&self, ids: &[ClipId], filing: Filing) -> Result {
        if let Some(id) = filing.into {
            self.change(|tree| tree.mark_used(id, app::now()))?;
        }
        let is_moved = |clip: &Clip| {
            let old = filed(clip);
            filing.into.is_some_and(|id| !old.contains(&id))
                || filing.out_of.is_some_and(|id| old.contains(&id))
        };
        let ids = ids.iter().filter_map(|id| clips::get(*id)).filter(is_moved);
        let ids: Vec<ClipId> = ids.map(|clip| clip.id).collect();
        if !ids.is_empty() {
            let saved = self.shelf.clone();
            change::clips(ids, What::Collections, move |ids| {
                let of = |id: &ClipId| Some((*id, filing.of(&clips::get(*id)?, &saved)));
                clips::facts_of(ids.iter().filter_map(of).collect::<Vec<_>>())
            });
        }
        Ok(())
    }

    /// Whether the wall of `id` has the clips of the collections in it.
    fn has_inside(&self, id: Id) -> bool {
        self.alone.read(|own| !own.0.contains(&id))
    }
}

/// Where the user put a clip by hand.
fn filed(clip: &Clip) -> Vec<Id> {
    clip.fact::<Filed>().map(|own| own.collections).unwrap_or_default()
}

backspin::export!(Organise);

#[cfg(test)]
mod tests;
