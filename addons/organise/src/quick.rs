//! "Add to collection…", key C: a small list that narrows while the user types, for one clip or a
//! selection.
//!
//! - **A tick is the user's own**: a row is on when every clip was put there by hand, mixed
//!   ("1 of 3") when some were. A clip that is there by a rule alone is not ticked, since a click
//!   could not take it out, and the row's tooltip says so.
//! - **A click** puts in the clips that are not there by hand, or takes all out when all are.
//! - **The ones used last** come first; those that were ever used stand under "Recent".

use backspin::prelude::*;

use crate::rules::Rules;
use crate::tree::{Collection, Id};
use crate::{Filing, Organise, filed};

/// The most rows it lists at once.
const MOST: u32 = 8;

struct PickCollections {
    clips: Vec<ClipId>,
}

impl Organise {
    pub(crate) fn pick_collections(&self, clips: Vec<Clip>) {
        if self.can_change() {
            let clips = clips.iter().map(|clip| clip.id).collect();
            sheet::popup("", PickCollections { clips });
        }
    }
}

impl PickCollections {
    /// The clips that are still there, and where each was put by hand.
    fn filed(&self) -> Vec<(Clip, Vec<Id>)> {
        let clips = self.clips.iter().filter_map(|id| clips::get(*id));
        clips.map(|clip| (filed(&clip), clip)).map(|(filed, clip)| (clip, filed)).collect()
    }

    fn switch(&self, row: Picked) -> Result {
        let id = row.key.parse()?;
        let is_all_in = self.filed().iter().all(|(_, filed)| filed.contains(&id));
        let filing = if is_all_in { Filing::out_of(id) } else { Filing::into(id) };
        inject::<Organise>().file(&self.clips, filing)
    }

    fn create(&self, typed: String) -> Result {
        let organise = inject::<Organise>();
        let wanted = organise.shelf.read(|shelf| shelf.tree.wanted(&typed));
        if let Some((parent, name)) = wanted {
            let id = organise.change(|tree| tree.create_numbered(parent, &name))?;
            organise.file(&self.clips, Filing::into(id))?;
        }
        Ok(())
    }
}

impl Component for PickCollections {
    fn view(&self) -> View {
        let clips = self.filed();
        let (count, now) = (clips.len(), app::now());
        let rows = inject::<Organise>().shelf.read(|shelf| {
            let row = |own: &Collection| {
                let held = clips.iter().filter(|(_, filed)| filed.contains(&own.id)).count();
                let is_on = if held == 0 { Some(false) } else { (held == count).then_some(true) };
                let path = shelf.tree.path(own.id);
                let around = path.strip_suffix(&*own.name).unwrap_or_default();
                let row = pick_row(own.id, &own.name, is_on).path(around);
                let row = match is_on {
                    None => row.detail(t!("collections.quick.held", held, count)),
                    Some(_) => row,
                };
                let is_there = |rules: &Rules| {
                    let fits = |(clip, filed): &(Clip, Vec<Id>)| {
                        !filed.contains(&own.id) && rules.fits(clip, now)
                    };
                    clips.iter().any(fits)
                };
                let is_by_rule = own.rules.as_ref().is_some_and(is_there);
                let row = if is_by_rule { row.hint(t!("collections.quick.by_rule")) } else { row };
                if own.used.is_some() { row.group(t!("collections.quick.recent")) } else { row }
            };
            shelf.tree.by_use().into_iter().map(row).collect::<Vec<_>>()
        });
        picker(t!("collections.quick.hint", count), rows)
            .at_most(MOST)
            .on_pick(Self::switch)
            .on_create(|name| t!("collections.quick.create", name), Self::create)
            .create_hint(t!("collections.quick.create_tip"))
            .into_view()
    }
}

impl Sheet for PickCollections {}
