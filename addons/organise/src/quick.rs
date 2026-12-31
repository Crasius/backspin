//! "Add to collection…", key C: a small list that narrows while the user types, for one clip or a
//! selection.
//!
//! - **A tick is the user's own**: a row is on when every clip was put there by hand, mixed
//!   ("1 of 3") when some were. A clip that is there by a rule alone is not ticked, since a click
//!   could not take it out, and the row's tooltip says so.
//! - **A click** puts in the clips that are not there by hand, or takes all out when all are.
//! - **The ones used last** come first; those that were ever used stand under "Recent".

use backspin::prelude::*;

use crate::tree::{Collection, Id, Tree};
use crate::{Filing, Organise, collections_of};

/// The most rows it lists at once.
const MOST_ROWS: u32 = 8;

/// The list for these clips.
#[component]
struct PickCollections {
    clip_ids: Vec<ClipId>,
}

/// A clip and the collections it was put into by hand.
struct FiledClip {
    clip: Clip,
    collections: Vec<Id>,
}

impl Organise {
    pub(crate) fn pick_collections(&self, clips: Vec<Clip>) {
        if self.can_change() {
            let clip_ids = clips.iter().map(|clip| clip.id).collect();
            sheet::popup("", PickCollections::new(clip_ids));
        }
    }
}

impl PickCollections {
    /// The clips that are still there, and where each was put by hand.
    fn filed_clips(&self) -> Vec<FiledClip> {
        let clips = self.clip_ids.iter().filter_map(|id| clips::get(*id));
        clips.map(|clip| FiledClip { collections: collections_of(&clip), clip }).collect()
    }

    fn switch_collection(&self, row: Picked) -> Result {
        let id = row.key.parse()?;
        let has_all = self.filed_clips().iter().all(|filed| filed.collections.contains(&id));
        let filing = if has_all { Filing::out_of(id) } else { Filing::into(id) };
        inject::<Organise>().file_clips(&self.clip_ids, filing)
    }

    fn create_collection(&self, typed: String) -> Result {
        let organise = inject::<Organise>();
        let wanted = organise.shelf.read(|shelf| shelf.tree.wanted_collection(&typed));
        let Some((parent, name)) = wanted else { return Ok(()) };
        let id = organise.change_collections(|tree| tree.create_numbered(parent, &name))?;
        organise.file_clips(&self.clip_ids, Filing::into(id))
    }
}

impl Component for PickCollections {
    fn view(&self) -> View {
        let clips = self.filed_clips();
        let now = app::now();
        let rows: Vec<PickRow> = inject::<Organise>().shelf.read(|shelf| {
            let collections = shelf.tree.by_last_use().into_iter();
            collections
                .map(|collection| collection_row(&shelf.tree, collection, &clips, now))
                .collect()
        });
        picker(t!("collections.quick.hint", count = clips.len()), rows)
            .at_most(MOST_ROWS)
            .on_pick(Self::switch_collection)
            .on_create(|name| t!("collections.quick.create", name), Self::create_collection)
            .create_hint(t!("collections.quick.create_tip"))
            .into_view()
    }
}

impl Sheet for PickCollections {}

fn collection_row(tree: &Tree, collection: &Collection, clips: &[FiledClip], now: Time) -> PickRow {
    let id = collection.id;
    let count = clips.len();
    let held = clips.iter().filter(|filed| filed.collections.contains(&id)).count();
    let is_on = match held {
        0 => Some(false),
        _ if held == count => Some(true),
        _ => None,
    };
    let is_by_rule = collection.rules.as_ref().is_some_and(|rules| {
        let mut others = clips.iter().filter(|filed| !filed.collections.contains(&id));
        others.any(|filed| rules.fits(&filed.clip, now))
    });

    let path = tree.path(id);
    let parent_path = path.strip_suffix(&*collection.name).unwrap_or_default();
    let mut row = pick_row(id, &collection.name, is_on).path(parent_path);
    if is_on.is_none() {
        row = row.detail(t!("collections.quick.held", held, count));
    }
    if is_by_rule {
        row = row.hint(t!("collections.quick.by_rule"));
    }
    if collection.used.is_some() {
        row = row.group(t!("collections.quick.recent"));
    }
    row
}
