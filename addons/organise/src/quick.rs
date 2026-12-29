//! "Add to collection…", key C: a small list that narrows while the user types, for one clip or a
//! selection. A tick is what the user did by hand; a clip that is there by a rule says so.

use backspin::prelude::*;

use crate::tree::{Id, Wanted};
use crate::{Organise, filed, share_row};

struct PickCollections {
    clips: Vec<ClipId>,
}

impl Organise {
    pub(crate) fn pick_collections(&self, clips: Vec<Clip>) {
        let clips: Vec<ClipId> = clips.iter().map(|clip| clip.id).collect();
        sheet::popup(t!("pick.title", count = clips.len()), PickCollections { clips });
    }
}

impl Sheet for PickCollections {
    fn view(&self) -> View {
        let clips: Vec<Clip> = self.clips.iter().filter_map(|id| clips::get(*id)).collect();
        let hand: Vec<Vec<Id>> = clips.iter().map(filed).collect();
        let now = app::now();
        let rows = inject::<Organise>().shelf.read(|shelf| {
            let tree = &shelf.tree;
            let row = |own: &crate::Collection| {
                let held = hand.iter().filter(|filed| filed.contains(&own.id)).count();
                let row = share_row(&own.id.to_string(), &tree.path(own.id), held, clips.len());
                let rules = own.rules.as_ref();
                let by_rule = rules.is_some_and(|own| clips.iter().any(|clip| own.fits(clip, now)));
                let row = if by_rule && held == 0 { row.detail(t!("pick.by_rule")) } else { row };
                row.group(if own.used.is_some() { t!("pick.recent") } else { t!("pick.others") })
            };
            tree.by_use().into_iter().map(row).collect::<Vec<_>>()
        });
        let picker = picker(t!("pick.find"), rows);
        picker
            .on_pick(Self::switch)
            .on_create(|name| format!("{} “{name}”", t!("pick.create")), Self::create)
            .into_view()
    }
}

impl PickCollections {
    fn switch(&self, row: Picked) -> Result {
        let id = row.key.parse()?;
        let (into, out_of) = if row.is_on { (Some(id), None) } else { (None, Some(id)) };
        inject::<Organise>().file(&self.clips, into, out_of)
    }

    /// `Aces` and `For video / Raw`; one of that name that is already there is used.
    fn create(&self, typed: String) -> Result {
        let organise = inject::<Organise>();
        let id = organise.change(|tree| match tree.wanted(&typed) {
            Wanted::Have(id) => Ok(id),
            Wanted::New { parent, name } => tree.create(parent, &name),
        })?;
        organise.file(&self.clips, Some(id), None)?;
        sheet::close();
        Ok(())
    }
}
