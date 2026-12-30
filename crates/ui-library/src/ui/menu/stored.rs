//! What the storages offer for the clips of a menu (`super`).
//!
//! "Upload now" of each stands in the group Uploads, by the storage's own short name, beside whatever
//! other add-ons have there. A storage that is on is in that group for every clip, whether it takes
//! this one or not, so the menu looks the same for all of them. Its other entries follow the group.
//!
//! One that has not answered for all of the clips has its row in Uploads, resting; what it offers
//! comes into that row.

use backspin_contract::group::{Group, Known, Step};
use bsp_model::ids::ClipId;
use ui_view::menu::{Line, Rests, Waits};

use crate::ui::added::menu::Part;
use crate::ui::card::{self, Copies, Offer, Storage};
use crate::ui::tile::Ask;

/// The storages' uploads for the menu of `clip`, and their other entries; `joined` as in
/// [`in_menu`].
pub(super) fn of(
    copies: &dyn Copies,
    clip: ClipId,
    joined: &[ClipId],
) -> (Vec<Part>, Vec<Line<Ask>>) {
    let mut offers = in_menu(copies, clip, joined);
    let upload = |storage: Storage| {
        let at = offers.iter().position(|offer| is_upload(offer) && offer.addon == storage.id);
        let line = match at.map(|at| offers.remove(at)) {
            Some(offer) => Some(upload(&storage, offer)),
            None if has_answered(copies, &storage.id, (clip, joined)) => None,
            None => Some(Line {
                label: storage.name.clone(),
                rests: Rests::Silent,
                waits: Some(Waits::Storage(storage.id.clone())),
                ..Line::default()
            }),
        };
        let uploads = Step { key: Known::Uploads.key().to_owned(), ..Step::default() };
        let group = Some(Group(vec![uploads]));
        Part { addon: storage.addon, name: storage.name, group, line }
    };
    let uploads = copies.storages().into_iter().map(upload).collect();
    (uploads, offers.into_iter().map(line).collect())
}

/// What the storage `id` offers now that it has answered, as lines for its row in Uploads: none
/// before, and none of what is `shown` already.
pub(super) fn answered(
    copies: &dyn Copies,
    id: &str,
    (clip, joined): (ClipId, &[ClipId]),
    shown: &[Line<Ask>],
) -> Option<Vec<Line<Ask>>> {
    if !has_answered(copies, id, (clip, joined)) {
        return None;
    }
    let is_shown = |offer: &Offer| {
        shown.iter().any(|line| matches!(&line.pick, Some(Ask::Addon(own)) if is_same(own, offer)))
    };
    let mut offers = in_menu(copies, clip, joined);
    offers.retain(|offer| offer.addon == id && !is_shown(offer));
    let storage = copies.storages().into_iter().find(|own| own.id == id);
    Some(match (&mut offers[..], storage) {
        ([only], Some(storage)) if is_upload(only) => vec![upload(&storage, std::mem::take(only))],
        _ => offers.into_iter().map(line).collect(),
    })
}

/// Whether the storage `id` said for every clip of the menu what it offers.
fn has_answered(copies: &dyn Copies, id: &str, (clip, joined): (ClipId, &[ClipId])) -> bool {
    std::iter::once(&clip).chain(joined).all(|clip| copies.answered(id, *clip))
}

fn is_upload(offer: &Offer) -> bool {
    offer.action == card::UPLOAD_NOW
}

/// The upload of `storage` in the group: its name there, and the storage's own words alone.
fn upload(storage: &Storage, offer: Offer) -> Line<Ask> {
    let line = line(offer);
    Line { alone: line.label, label: storage.name.clone(), ..line }
}

fn line(offer: Offer) -> Line<Ask> {
    let rests = offer.disabled.clone().map_or(Rests::No, Rests::Because);
    Line { rests, ..Line::new(offer.label.clone(), Ask::Addon(offer)) }
}

/// The add-ons' entries the menu of `clip` shows: its own, all but the delete of a copy, then
/// the entries for the selection that the selected clips `joined` offer (`super`, The add-ons'
/// entries on a selected clip).
pub(in crate::ui) fn in_menu(copies: &dyn Copies, clip: ClipId, joined: &[ClipId]) -> Vec<Offer> {
    let mut offers = copies.offers(clip);
    offers.retain(|offer| offer.action != card::DELETE_REMOTE);
    for &other in joined.iter().filter(|other| **other != clip) {
        for offer in copies.offers(other).into_iter().filter(|offer| offer.for_selection) {
            match offers.iter_mut().find(|held| is_same(held, &offer)) {
                Some(held) if held.for_selection && held.disabled.is_some() => {
                    if offer.disabled.is_none() {
                        *held = offer;
                    }
                }
                Some(_) => {}
                None => offers.push(offer),
            }
        }
    }
    offers
}

/// Whether two entries are one add-on's same action.
fn is_same(one: &Offer, other: &Offer) -> bool {
    one.addon == other.addon && one.action == other.action
}

/// Whether picking `offer` on the selection acts on `clip`: the clip offers the
/// entry itself, enabled, or its add-on's offer for it has not come yet, and it decides.
pub(in crate::ui) fn takes(copies: &dyn Copies, clip: ClipId, offer: &Offer) -> bool {
    if !copies.answered(&offer.addon, clip) {
        return true;
    }
    copies.offers(clip).iter().any(|own| is_same(own, offer) && own.disabled.is_none())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use bsp_model::ids::ClipId;
    use bsp_store::library::ClipEntry;

    use super::{in_menu, takes};
    use crate::ui::card::{Copies, DELETE_REMOTE, Live, Offer, Storage};

    /// What one add-on answered for each clip; a clip without an entry was not answered for.
    struct Answered(HashMap<ClipId, Vec<Offer>>);

    impl Copies for Answered {
        fn live(&self, _clip: ClipId) -> Option<Live> {
            None
        }

        fn unreachable(&self, _entry: &ClipEntry) -> Option<String> {
            None
        }

        fn offers(&self, clip: ClipId) -> Vec<Offer> {
            self.0.get(&clip).cloned().unwrap_or_default()
        }

        fn answered(&self, _addon: &str, clip: ClipId) -> bool {
            self.0.contains_key(&clip)
        }

        fn storages(&self) -> Vec<Storage> {
            Vec::new()
        }
    }

    fn offer(action: &str, label: &str, for_selection: bool) -> Offer {
        Offer {
            addon: "cloud-s3".to_owned(),
            action: action.to_owned(),
            label: label.to_owned(),
            for_selection,
            ..Offer::default()
        }
    }

    fn id(n: u128) -> ClipId {
        ClipId::from_u128(n)
    }

    /// Clip 1 is here without a copy, 2 here with one, 3 and 4 only on their copy (4's will
    /// stay), 5 offers a disabled upload, and nobody answered for 6.
    fn answered() -> Answered {
        let upload = || offer("upload_now", "Upload to B2", true);
        let delete = || offer(DELETE_REMOTE, "Delete in the cloud storage", false);
        let remove = offer("remove_from_pc", "Remove from this PC", false);
        let resting = Offer { disabled: Some("Not now.".to_owned()), ..upload() };
        Answered(HashMap::from([
            (id(1), vec![upload()]),
            (id(2), vec![remove, delete()]),
            (id(3), vec![offer("bring_back", "Move back to this PC", true), delete()]),
            (id(4), vec![offer("bring_back", "Bring back to this PC", true), delete()]),
            (id(5), vec![resting]),
        ]))
    }

    fn labels(offers: &[Offer]) -> Vec<&str> {
        offers.iter().map(|offer| offer.label.as_str()).collect()
    }

    /// With a multi-selection both the upload and Bring back are there when the selection holds a
    /// clip for either, whichever clip the menu opened on.
    #[test]
    fn a_selected_clips_menu_joins_the_selections_entries_once_each() {
        let copies = answered();
        let all = [id(1), id(2), id(3), id(4), id(5), id(6)];
        for clip in [1, 3] {
            let offers = in_menu(&copies, id(clip), &all);
            let mut found = labels(&offers);
            found.sort_unstable();
            assert_eq!(found, ["Move back to this PC", "Upload to B2"], "from clip {clip}");
        }
        let on_two = in_menu(&copies, id(2), &all);
        let shown = ["Remove from this PC", "Upload to B2", "Move back to this PC"];
        assert_eq!(labels(&on_two), shown, "its own first; no delete, no entry of one clip twice");
        let on_four = in_menu(&copies, id(4), &all);
        assert_eq!(labels(&on_four), ["Bring back to this PC", "Upload to B2"], "its own words");
        // An enabled entry replaces a disabled one of the same add-on and action.
        let on_five = in_menu(&copies, id(5), &all);
        assert_eq!(on_five[0].disabled, None, "{on_five:?}");
        let alone = in_menu(&copies, id(5), &[]);
        assert_eq!(alone[0].disabled.as_deref(), Some("Not now."), "outside a selection: its own");
        assert_eq!(labels(&in_menu(&copies, id(2), &[])), ["Remove from this PC"]);
    }

    /// A picked entry acts on the clips that offer it, enabled, and on those nobody answered
    /// for, whose add-on decides; never on a clip whose answer lacks it.
    #[test]
    fn a_picked_entry_takes_the_clips_that_offer_it_and_the_unanswered_ones() {
        let copies = answered();
        let upload = offer("upload_now", "Upload to B2", true);
        let back = offer("bring_back", "Move back to this PC", true);
        let taken = |offer: &Offer| -> Vec<u128> {
            (1..=6).filter(|n| takes(&copies, id(*n), offer)).collect()
        };
        assert_eq!(taken(&upload), [1, 6], "not the clips that are up, away or resting");
        assert_eq!(taken(&back), [3, 4, 6]);
    }
}
