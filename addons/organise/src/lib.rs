//! Collections and tags: the user's own order in their clips.
//!
//! - **A collection** shows the clips put into it by hand, those its rules match, and those of the
//!   collections in it ([`shown::Shown`]). Which ones exist is one saved value ([`Shelf`]); in which a
//!   clip was put is a fact of the clip ([`Filed`]), so it moves with the clip.
//! - **Deleting one** touches no clip. An id no collection has is passed over, and drops out of a
//!   clip when that is filed the next time.
//! - **What the user had before** this was an add-on: the collections are taken over at the first
//!   start ([`take_over`]). Where a clip was filed is read from the clip's own earlier fact for as
//!   long as it has none of ours, so no clip is written for it and one that comes back from a
//!   storage years later is still in its place.

mod head;
mod quick;
mod rail;
mod rules;
mod shown;
mod tags;
mod tree;

use backspin::interface::FaultKind;
use backspin::prelude::*;
use kit_tags::Tags;

use rules::Rules;
use tree::{Collection, Id, Refusal, Tree};

#[derive(Default)]
struct Organise {
    shelf: Saved<Shelf>,
    /// The collection whose name is being typed.
    naming: State<Option<Id>>,
    typed_tag: State<String>,
}

/// What is saved.
#[data]
#[derive(Default)]
struct Shelf {
    tree: Tree,
    /// Whether the collections of an earlier Backspin are in it. Until then an id we do not know
    /// may still be one of theirs.
    has_earlier: bool,
}

/// The collections the user put a clip into by hand.
#[fact]
struct Filed {
    collections: Vec<Id>,
}

/// The same as Backspin wrote it into its clips itself.
#[fact("collections")]
struct Earlier(Vec<Id>);

const EARLIER_FOLDER: &str = "backspin:earlier";
const EARLIER_FILE: &str = "collections.json";

impl Addon for Organise {
    fn setup(app: &mut Setup<Self>) {
        // Collections and tags were a part of Backspin.
        app.on_at_first();
        app.rail("Collections", Self::rail).icon(Icon::STACK);
        app.shown_head(Self::head);
        let new = app.command("New collection", Self::create.with(None));
        new.id("new-collection").key("Ctrl+N").icon(Icon::PLUS);
        app.clip_menu("Add to collection…", Self::pick_collections).key("C").icon(Icon::STACK);
        app.clip_menu("Tags…", Self::pick_tags).key("T").icon(Icon::TAG);
        app.clip_details("Tags", Self::tags);
        app.wall_tool("Save as collection", Self::save_filter).icon(Icon::FUNNEL_SIMPLE);
        app.provide::<Tags>();
        app.may(Permission::ChangeClips, "to put your tags on clips");
        app.may(
            Permission::Files(EARLIER_FOLDER.to_owned()),
            "to take over the collections you already have",
        );
    }

    fn started(&self) {
        if !self.shelf.read(|shelf| shelf.has_earlier) {
            spawn(take_over());
        }
    }
}

/// Takes over the collections the user had before. When their file cannot be read it is tried
/// again at the next start, and nothing of it is lost until then.
async fn take_over() -> Result {
    let earlier = match files::read_json::<Tree>(EARLIER_FOLDER, EARLIER_FILE).await {
        Err(error) if error.kind() == Some(FaultKind::Missing) => Tree::default(),
        other => other.context("Your earlier collections could not be read")?,
    };
    inject::<Organise>().shelf.update(|shelf| {
        shelf.tree.join(earlier.collections);
        shelf.has_earlier = true;
    });
    Ok(())
}

impl Organise {
    /// Changes the collections, or says why not and leaves them.
    fn change<R>(&self, change: impl FnOnce(&mut Tree) -> Result<R, Refusal>) -> Result<R> {
        let mut shelf = self.shelf.get();
        let result = change(&mut shelf.tree)?;
        self.shelf.set(shelf);
        Ok(result)
    }

    /// Makes one, shows it and asks for its name.
    fn create(&self, parent: Option<Id>) -> Result {
        self.create_with(parent, None)
    }

    fn create_with(&self, parent: Option<Id>, rules: Option<Rules>) -> Result {
        let id = self.change(|tree| {
            let id = tree.create_numbered(parent, "New collection")?;
            tree.set_rules(id, rules.unwrap_or_default())?;
            Ok(id)
        })?;
        self.naming.set(Some(id));
        self.show(id);
        Ok(())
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
        let shown = self.shown();
        let tree = self.shelf.read(|shelf| shelf.tree.clone());
        let own = tree.get(id).ok_or(Refusal::Gone)?;
        let inside: Vec<String> = tree.below(id).iter().map(|own| own.name.clone()).collect();
        let inside = match inside.len() {
            0 => String::new(),
            1 => format!("The collection in it, {}, goes with it. ", inside.concat()),
            count => {
                let names = rules::list("and", inside.into_iter());
                format!("The {count} collections in it, {names}, go with it. ")
            }
        };
        let clips = match shown.clips(id).len() {
            0 => "No clip is in it.".to_owned(),
            1 => "The clip stays in your library.".to_owned(),
            count => format!("The {count} clips stay in your library."),
        };
        let title = format!("Delete “{}”?", own.name);
        app::confirm_danger(title, inside + &clips, "Delete collection").await?;
        self.change(|tree| tree.delete(id))
    }

    /// "Save as collection": the filter of the wall as rules.
    fn save_filter(&self, wall: OnWall) -> Result {
        let rules = Rules::of_wall(wall.filter);
        if rules == Rules::default() {
            bail!("Filter your clips first, then keep the filter as a collection");
        }
        self.create_with(None, Some(rules))
    }

    /// Puts clips into a collection by hand, out of one, or both.
    fn file(&self, ids: &[ClipId], into: Option<Id>, out_of: Option<Id>) -> Result {
        if let Some(id) = into {
            self.change(|tree| tree.mark_used(id, app::now()))?;
        }
        let filed = self.shelf.read(|shelf| {
            let clips = ids.iter().filter_map(|id| clips::get(*id));
            let filed = clips.filter_map(|clip| {
                let old = filed(&clip);
                let mut new = old.clone();
                new.retain(|own| Some(*own) != out_of);
                if let Some(into) = into.filter(|into| !new.contains(into)) {
                    new.push(into);
                }
                if new == old {
                    return None;
                }
                new.retain(|own| !shelf.has_earlier || shelf.tree.get(*own).is_some());
                Some((clip.id, Filed { collections: new }))
            });
            filed.collect::<Vec<_>>()
        });
        clips::set_facts(filed);
        Ok(())
    }
}

/// Where the user put a clip by hand (module doc, What the user had before).
fn filed(clip: &Clip) -> Vec<Id> {
    match clip.fact::<Filed>() {
        Some(own) => own.collections,
        None => clip.fact_from::<Earlier>("backspin").map(|own| own.0).unwrap_or_default(),
    }
}

/// `1 clip`, `3 clips`
fn count_of(clips: usize) -> String {
    if clips == 1 { "1 clip".to_owned() } else { format!("{clips} clips") }
}

/// A row to pick from that holds for `held` of `all` clips.
fn share_row(key: &str, label: &str, held: usize, all: usize) -> PickRow {
    let is_mixed = held > 0 && held < all;
    let row = pick_row(key, label, (!is_mixed).then_some(held > 0));
    if is_mixed { row.detail(format!("{held} of {all}")) } else { row }
}

backspin::export!(Organise);

#[cfg(test)]
mod tests;
