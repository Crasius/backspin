//! What the storages offer for the clips of a menu (`super`).
//!
//! "Upload now" of each stands in the group Uploads, by the storage's own short name, beside whatever
//! other add-ons have there. A storage that is on is in that group for every clip, whether it takes
//! this one or not, so the menu looks the same for all of them. Its other entries follow the group.
//!
//! One that has not answered for all of the clips has its row in Uploads, resting, for its upload.
//! What else it may offer is about a copy it has of a clip: then a second row waits for that, after
//! the group. What comes and has no row is there when the menu opens next. So every entry a user can
//! pick says which clips it is for ([`Whose::about`]), and a pick goes to those of them whose offer
//! still has it ([`takes`]).

use std::collections::HashMap;

use backspin_contract::group::{Group, Known, Step};
use bsp_i18n::t;
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use ui_view::menu::{Line, Rests, Waits, Whose};

use crate::ui::added::menu::{Part, about};
use crate::ui::card::{self, Copies, Offer, Storage};
use crate::ui::tile::Ask;

/// The storages' uploads for the menu of `clip`, and their other entries; `joined` as in
/// [`in_menu`], and `has_copy` says what [`has_copy`] does of a clip.
pub(super) fn of(
    copies: &dyn Copies,
    (clip, joined): (ClipId, &[ClipId]),
    has_copy: impl Fn(ClipId, &str) -> bool,
) -> (Vec<Part>, Vec<(String, Line<Ask>)>) {
    let own = [clip];
    let clips = if joined.is_empty() { &own } else { joined };
    let mut offers = in_menu(copies, clip, joined);
    let is_open = |storage: &Storage| !has_answered(copies, &storage.id, clips);
    let is_kept = |storage: &Storage| clips.iter().any(|&clip| has_copy(clip, &storage.id));
    let storages = copies.storages();
    let open = storages.iter().filter(|own| is_open(own) && is_kept(own));
    let waits = |storage: &Storage| {
        let line = Line {
            label: t!("menu.copy_on", name = storage.name.as_str()),
            rests: Rests::Silent,
            waits: Some(Waits::Stored(storage.id.clone())),
            ..Line::default()
        };
        (storage.addon.clone(), line)
    };
    let waiting: Vec<_> = open.map(waits).collect();
    // The app's own job is known without an answer.
    offers.retain(|offer| offer.job.is_some() || has_answered(copies, &offer.addon, clips));
    let upload = |storage: Storage| {
        let at = offers.iter().position(|offer| is_upload(offer) && offer.addon == storage.id);
        let line = match at.map(|at| offers.remove(at)) {
            Some(offer) => Some(upload(&storage, line(copies, offer, (clip, clips)))),
            None => is_open(&storage).then(|| Line {
                label: storage.name.clone(),
                rests: Rests::Silent,
                waits: Some(Waits::Upload(storage.id.clone())),
                ..Line::default()
            }),
        };
        let uploads = Step { key: Known::Uploads.key().to_owned(), ..Step::default() };
        let group = Some(Group(vec![uploads]));
        Part { addon: storage.addon, name: storage.name, group, line }
    };
    let addons: HashMap<_, _> =
        storages.iter().map(|own| (own.id.clone(), own.addon.clone())).collect();
    let whose = |id: &String| addons.get(id).unwrap_or(id).clone();
    let uploads = storages.into_iter().map(upload).collect();
    let others = offers.into_iter();
    let others = others.map(|own| (whose(&own.addon), line(copies, own, (clip, clips))));
    (uploads, others.chain(waiting).collect())
}

/// Whether `entry` has a copy on `storage` that can be the clip: what the storage offers for it
/// besides an upload is about that.
pub(super) fn has_copy(entry: &ClipEntry, storage: &str) -> bool {
    let mut copies = entry.sidecar.copies.iter().filter(|copy| copy.stands_for_video);
    copies.any(|copy| copy.addon.as_str() == storage)
}

/// What a storage offers for the row that `waits` for it, with its add-on, now that it has answered:
/// none before, and none of what is `shown` already.
pub(super) fn answered(
    copies: &dyn Copies,
    waits: &Waits,
    (clip, joined): (ClipId, &[ClipId]),
    shown: &[Line<Ask>],
) -> Option<(String, Vec<Line<Ask>>)> {
    let (id, is_for_upload) = match waits {
        Waits::Upload(id) => (id, true),
        Waits::Stored(id) => (id, false),
        Waits::View(_) => return None,
    };
    let own = [clip];
    let clips = if joined.is_empty() { &own } else { joined };
    if !has_answered(copies, id, clips) {
        return None;
    }
    let is_shown = |offer: &Offer| {
        shown.iter().any(|line| matches!(&line.pick, Some(Ask::Stored(own)) if is_it(offer, own)))
    };
    let mut offers = in_menu(copies, clip, joined);
    offers.retain(|offer| {
        offer.addon == *id && is_upload(offer) == is_for_upload && !is_shown(offer)
    });
    let storage = copies.storages().into_iter().find(|own| own.id == *id);
    let lines = offers.into_iter().map(|offer| {
        let line = line(copies, offer, (clip, clips));
        match storage.as_ref().filter(|_| is_for_upload) {
            Some(storage) => upload(storage, line),
            None => line,
        }
    });
    let lines = lines.collect();
    Some((storage.map_or_else(|| id.clone(), |own| own.addon), lines))
}

/// Whether the storage `id` said for every clip of the menu what it offers.
fn has_answered(copies: &dyn Copies, id: &str, clips: &[ClipId]) -> bool {
    clips.iter().all(|&clip| copies.answered(id, clip))
}

fn is_upload(offer: &Offer) -> bool {
    offer.action == card::UPLOAD_NOW
}

/// The upload of `storage` in the group: its name there, and the storage's own words alone.
fn upload(storage: &Storage, line: Line<Ask>) -> Line<Ask> {
    Line { alone: line.label, label: storage.name.clone(), ..line }
}

/// The line of `offer` in the menu of `clip`, which is about `clips`: it is for that clip, or for
/// each of them that offers it, and for no clip that does not.
fn line(copies: &dyn Copies, offer: Offer, (clip, clips): (ClipId, &[ClipId])) -> Line<Ask> {
    let Offer { addon, action, label, disabled, for_selection, job } = offer;
    let mut whose = Whose { addon, contribution: action, job, ..Whose::default() };
    let mut for_these = if for_selection { clips.to_vec() } else { vec![clip] };
    for_these.retain(|&own| takes(copies, own, &whose));
    whose.about = about(&for_these);
    let rests = disabled.map_or(Rests::No, Rests::Because);
    Line { rests, ..Line::new(label, Ask::Stored(whose)) }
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

/// Whether `offer` is what `whose` names, about the same job.
fn is_it(offer: &Offer, whose: &Whose) -> bool {
    (&offer.addon, &offer.action, offer.job) == (&whose.addon, &whose.contribution, whose.job)
}

/// Whether a pick of `whose` goes to `clip`: the clip offers exactly that now, enabled.
pub(in crate::ui) fn takes(copies: &dyn Copies, clip: ClipId, whose: &Whose) -> bool {
    copies.offers(clip).iter().any(|own| is_it(own, whose) && own.disabled.is_none())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use bsp_model::ids::ClipId;
    use bsp_store::library::ClipEntry;

    use super::{in_menu, line, takes};
    use crate::ui::added::menu::clips_in;
    use crate::ui::card::{Copies, DELETE_REMOTE, Live, Offer, Storage};
    use crate::ui::tile::Ask;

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

    /// An entry is for the clips that offer it, enabled, as the menu shows it: never for one whose
    /// answer lacks it or is not there. What was picked goes to those of them that still have it.
    #[test]
    fn an_entry_is_for_the_clips_that_offered_it_and_a_pick_for_those_that_still_do() {
        let mut copies = answered();
        let all: Vec<ClipId> = (1..=6).map(id).collect();
        let whose = |offer: Offer, clip: u128| match line(&copies, offer, (id(clip), &all)).pick {
            Some(Ask::Stored(whose)) => whose,
            other => panic!("{other:?}"),
        };
        let upload = whose(offer("upload_now", "Upload to B2", true), 2);
        let back = whose(offer("bring_back", "Move back to this PC", true), 3);
        assert_eq!(clips_in(&upload.about), [id(1)], "not those that are up, away or resting");
        assert_eq!(clips_in(&back.about), [id(3), id(4)]);
        let one = whose(offer("remove_from_pc", "Remove from this PC", false), 2);
        assert_eq!(clips_in(&one.about), [id(2)]);

        copies.0.insert(id(3), Vec::new());
        assert!(!takes(&copies, id(3), &back) && takes(&copies, id(4), &back));
    }
}
