//! A tile's menu: Play, Select, Edit details, Rename; Favourite,
//! Trim, Show in folder, Copy file, Export, Re-encode; Delete, each with its key where it has one.
//! Select (Space) adds the clip to the multi-selection, so a selection can start without Ctrl or
//! the keyboard; on a selected clip it reads Deselect and drops that clip. It opens at the pointer
//! on a secondary click, or below the tile's More plate from the plate (whose second click closes
//! it) or from Shift+F10 and the Menu key, and the tile it belongs to carries the white ring while
//! it is open (ui-widgets' menu draws its look). Every item does what the tile's key does, and a
//! key rests where its item rests ([`allows`]).
//!
//! A clip whose video is not on this PC has no Show in folder, no Copy file and no Export; one
//! that needs its add-on cannot play; the writes rest while one of the clip's runs. The add-ons'
//! entries for the clip (`super::card`) stand after Export under their own separator, disabled
//! with their reason where the add-on says so; the delete of a copy is the delete dialog's
//! choice, not an entry.
//!
//! **Sharing** stands right under Play with a separator after it, not among the entries about
//! where the clip is stored: "Share link", or "Copy link" and "Stop sharing" for a clip that has a
//! link, or the entry that stops one being made (`Offer::is_sharing`). The app has these entries
//! when the menu opens, so nothing below them moves (`Copies::offers`).
//!
//! **An entry with variants** ("Share link" with the qualities) runs on its own click, as the
//! variant with the check mark; the others stand beside it (`Offer::variants`).
//!
//! **The menu of a selected clip** (an action started on one clip of a multi-selection is done for
//! every selected clip where it can be, else its entry is greyed). Opened on a clip of a selection
//! of two or more ([`Many`]), every entry that can act on many acts on the whole selection, in the
//! wall's order, through the same handler as for one clip, and names the count: "Favourite 3 clips"
//! stars them all unless every one is starred, then "Unfavourite 3 clips" takes them all out (the
//! selection bar's star); "Copy 3 files" puts them all on the clipboard; Show in folder opens their folder with all of them selected; "Export 3
//! clips" exports each; "Delete 3 clips" asks once for all. The entries of one clip (Play, Edit
//! details, Rename, Trim) rest with "One clip at a time."; the file entries rest while a selected
//! clip's video is not here, Show in folder while the clips lie in different folders, and the
//! writes while a selected clip's write runs, each with its reason. A clip outside the selection,
//! or a selection of one, has the menu of one clip.
//!
//! **The add-ons' entries on a selected clip** (with a multi-selection both "Bring back to this PC"
//! and the upload shall be there as soon as the selection holds a clip for either). An entry for
//! the selection (`Offer::for_selection`: an add-on's upload, its Bring back) that another selected
//! clip offers joins the clicked clip's own entries ([`in_menu`]), once per add-on and action,
//! under the words of the first clip that offers it, an enabled one before a disabled one. So "Move
//! back to this PC" may stand for a selection of which some copies will stay; each of those clips
//! says so when its turn ends. Picked, such an entry acts on every selected clip that offers it
//! ([`takes`]). The add-ons are asked about every selected clip, in one ask per add-on however
//! large the selection (`bsp_addon::message::action`, One ask per menu), so the menu shows each
//! entry some selected clip offers.
//!
//! **Split into clips** stands after Export on a long recording's menu only: the app cuts the clips
//! its game's auto clip rules make of it beside it, and the recording stays. It rests as Export
//! does: without the video here and on a selection.
//!
//! **Re-encode** stands right after Export: the clip, or each selected clip, encoded again smaller
//! in its own place, from one of four templates beside it. The top one is the clip's game's
//! recording settings as they are now; a template a single clip is already at or below rests. It is
//! a write, so it rests while one runs, and it stands also for a clip only on a copy, which the app
//! fetches, re-encodes and sends up again. The app asks once before it starts (`bsp-app`,
//! `recodes`).
//!
//! **Remove input data** closes the entries about the clip's files, on a clip with recorded input
//! and on one clip alone: the mouse and the keys recorded with it go for good, the video stays. The
//! page asks the disk when the menu opens ([`super::Input`]), so the entry is there a frame later.
//!
//! **What other add-ons put here** (`super::added::menu`) stands last before Delete, under a
//! separator of its own.
//!
//! **Export** opens one entry per preset beside it, with what the clip becomes and its digit, then
//! "Edit presets…" (`bsp_model::settings::columns` decides the columns and which entries rest). X
//! on the tile opens the menu with it open ([`open_export_below`]); 1 to 9 then pick a preset.

use backspin_contract::place::Place;
use bsp_i18n::{Text, t, text};
use bsp_model::clip::VideoCodec;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::{Columns, ExportPreset, RecordingSettings, Taken, Template, columns};
use egui::{Response, Ui};
use ui_view::Places;
use ui_widgets::controls::menu::{self, Entry, Menu, Pick};

use super::added::menu as added;
use super::card::{self, Copies, Offer, Variant};
use super::tile::Ask;
use crate::logic::Model;

/// What the menu of one clip depends on.
#[expect(clippy::struct_excessive_bools, reason = "one flag per state the menu reads")]
pub(super) struct Facts<'a> {
    pub clip: ClipId,
    pub is_favourite: bool,
    /// A write of the clip runs: the writes rest.
    pub is_pending: bool,
    /// The clip's video is on this PC.
    pub is_here: bool,
    /// The clip needs its add-on to open.
    pub is_blocked: bool,
    /// The clip is a long recording: Split into clips stands after Export (module doc).
    pub is_recording: bool,
    /// There is input recorded with the clip (module doc, Remove input data).
    pub has_input: bool,
    /// The clip is in the multi-selection: Select reads Deselect.
    pub is_selected: bool,
    /// The selection of two clips or more the clip is in, which the menu acts on (module doc);
    /// none for a clip outside it.
    pub many: Option<Many>,
    pub copies: Option<&'a dyn Copies>,
    /// The selected clips whose entries for the selection join this menu (module doc); none
    /// for a clip outside the selection.
    pub joined: &'a [ClipId],
    pub export: Export<'a>,
    /// The places add-ons fill; none without them.
    pub added: Option<Added<'a>>,
}

/// Who fills the menu, and the library its clips are of (`super::added::menu::Target`).
#[derive(Clone, Copy)]
pub(super) struct Added<'a> {
    pub places: &'a Places,
    pub model: &'a Model,
}

/// What add-ons put into the menu `facts` describe, while it is open.
fn lines(facts: &Facts<'_>) -> Vec<added::Line> {
    let Some(Added { places, model }) = facts.added else { return Vec::new() };
    let own = std::slice::from_ref(&facts.clip);
    let clips = if facts.many.is_some() { facts.joined } else { own };
    added::lines(&added::Target { places, place: Place::ClipMenu, model, clips }, true)
}

/// What the menu of a selected clip knows of the selection, two clips or more (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "one flag per state of the selection")]
pub(in crate::ui) struct Many {
    pub count: usize,
    /// Every selected clip is a favourite: Favourite turns into Unfavourite.
    pub is_all_starred: bool,
    /// A write of a selected clip runs: the writes rest.
    pub is_any_pending: bool,
    /// Every selected clip's video is on this PC.
    pub is_all_here: bool,
    /// Every selected clip's video lies in one folder, where Show in folder selects them all.
    pub is_one_folder: bool,
}

/// What Export and Re-encode offer on a clip's menu (module doc).
#[derive(Clone, Copy)]
pub(super) struct Export<'a> {
    pub presets: &'a [ExportPreset],
    /// The clip, or [`Taken::Many`] for the selection it is in.
    pub taken: Taken,
    /// The recording settings a game runs on now (`Settings::recording_for`): what Re-encode's
    /// templates make. Without it Re-encode is left out.
    pub recordings: Option<Recordings<'a>>,
    /// The clip's game and codec; `None` for the selection, whose clips each take their own.
    pub game: Option<(&'a GameId, VideoCodec)>,
}

/// The recording settings of a game, as the app knows them now.
pub type Recordings<'a> = &'a dyn Fn(&GameId) -> RecordingSettings;

/// Where Export stands among the app's own entries, which [`lead`] pushes down.
const EXPORT_AT: usize = 9;
/// Where the entries about sharing start: after Play (module doc, Sharing).
const SHARING_AT: usize = 1;
/// Why a template rests on one clip that is already at or below it.
const SMALL_ALREADY: Text = text!("menu.why.small_already");

/// Why the file entries rest for a clip only on a copy.
const NOT_HERE: Text = text!("menu.why.not_here");
/// Why an entry of one clip rests on a selection (module doc).
const ONE_AT_A_TIME: Text = text!("menu.why.one_at_a_time");
/// Why the file entries rest on a selection that holds a clip only on a copy.
const NOT_ALL_HERE: Text = text!("menu.why.not_all_here");
/// Why Show in folder rests on a selection spread over folders.
const APART: Text = text!("menu.why.apart");
/// Why the writes rest on a selection while one of its clips is being written.
const SAVING: Text = text!("menu.why.saving");

/// The words of the entries that name what they act on: the clip, or the selection's count
/// ("Favourite 3 clips", "Delete 3 clips").
struct Words {
    star: String,
    copy: String,
    export: String,
    recode: String,
    delete: String,
}

impl Words {
    fn of(facts: &Facts<'_>) -> Self {
        let Some(many) = facts.many else {
            let star = if facts.is_favourite { t!("menu.unstar") } else { t!("menu.star") };
            return Self {
                star: star.to_owned(),
                copy: t!("menu.copy").to_owned(),
                export: t!("menu.export").to_owned(),
                recode: t!("menu.recode").to_owned(),
                delete: t!("menu.delete").to_owned(),
            };
        };
        let count = many.count;
        Self {
            star: if many.is_all_starred {
                t!("menu.many.unstar", count)
            } else {
                t!("menu.many.star", count)
            },
            copy: t!("menu.many.copy", count),
            export: t!("menu.many.export", count),
            recode: t!("menu.many.recode", count),
            delete: t!("menu.many.delete", count),
        }
    }
}

/// Whether an entry rests, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rest {
    No,
    /// Greyed without a reason: a clip whose write runs, a Play that needs the add-on (as the
    /// menu of one clip always did).
    Silent,
    Because(Text),
}

impl Rest {
    /// `entry`, resting so.
    fn on(self, entry: Entry<'_>) -> Entry<'_> {
        match self {
            Self::No => entry,
            Self::Silent => entry.enabled(false),
            Self::Because(why) => entry.disabled_because(why.get()),
        }
    }
}

/// Whether the entry that asks `ask` rests on the menu `facts` describe (module doc): on one
/// clip the file entries without its video and the writes while one runs; on a selection the
/// entries of one clip, the file entries while a selected clip's video is not here, Show in
/// folder across folders, and the writes while a selected clip's write runs.
fn rest(ask: Option<Ask>, facts: &Facts<'_>) -> Rest {
    let writes = matches!(
        ask,
        Some(
            Ask::Favourite(_)
                | Ask::Rename
                | Ask::Delete
                | Ask::Details
                | Ask::Recode(_)
                | Ask::RemoveInput
        )
    );
    let file = matches!(ask, Some(Ask::Reveal | Ask::CopyFile | Ask::Export(_) | Ask::Split));
    let Some(many) = facts.many else {
        return match ask {
            _ if file && !facts.is_here => Rest::Because(NOT_HERE),
            Some(Ask::Open) if facts.is_blocked => Rest::Silent,
            _ if writes && facts.is_pending => Rest::Silent,
            _ => Rest::No,
        };
    };
    match ask {
        Some(Ask::Open | Ask::Details | Ask::Rename | Ask::Trim | Ask::Split) => {
            Rest::Because(ONE_AT_A_TIME)
        }
        _ if file && !many.is_all_here => Rest::Because(NOT_ALL_HERE),
        Some(Ask::Reveal) if !many.is_one_folder => Rest::Because(APART),
        _ if writes && many.is_any_pending => Rest::Because(SAVING),
        _ => Rest::No,
    }
}

/// Whether the menu's entry for `ask` acts: a tile's key does what its entry does and rests
/// where its entry rests (module doc).
pub(super) fn allows(facts: &Facts<'_>, ask: Ask) -> bool {
    rest(Some(ask), facts) == Rest::No
}

/// The menu's items in order, with their keys, each resting where [`rest`] says, and what a click
/// on each asks; Export is a stand-in here, to which [`show`] gives its presets.
fn entries<'w>(words: &'w Words, facts: &Facts<'_>) -> [(Entry<'w>, Option<Ask>); 12] {
    let is_starred = facts.many.map_or(facts.is_favourite, |many| many.is_all_starred);
    let select = if facts.is_selected { t!("menu.deselect") } else { t!("menu.select") };
    let mut items = [
        (Entry::item(t!("menu.play")).shortcut("Enter"), Some(Ask::Open)),
        (Entry::item(select).shortcut("Space"), Some(Ask::Toggle)),
        (Entry::item(t!("menu.details")).shortcut("I"), Some(Ask::Details)),
        (Entry::item(t!("menu.rename")).shortcut("F2"), Some(Ask::Rename)),
        (Entry::Separator, None),
        (Entry::item(&words.star).shortcut("F"), Some(Ask::Favourite(!is_starred))),
        (Entry::item(t!("menu.trim")), Some(Ask::Trim)),
        (Entry::item(t!("menu.reveal")), Some(Ask::Reveal)),
        (Entry::item(&words.copy).shortcut("Ctrl+C"), Some(Ask::CopyFile)),
        (Entry::item(&words.export).shortcut("X"), None),
        (Entry::Separator, None),
        (Entry::item(&words.delete).shortcut("Del").danger(), Some(Ask::Delete)),
    ];
    for (at, (entry, ask)) in items.iter_mut().enumerate() {
        let asked = if at == EXPORT_AT { Some(Ask::Export(0)) } else { *ask };
        *entry = rest(asked, facts).on(*entry);
    }
    items
}

/// Export's presets, each with its number, and the way to edit them.
fn preset_rows<'a>(facts: &Facts<'a>, choices: &'a [Columns]) -> Vec<Entry<'a>> {
    facts
        .export
        .presets
        .iter()
        .zip(choices)
        .zip(1_u8..)
        .map(|((preset, choice), digit)| {
            let entry = Entry::item(preset.label()).columns(&choice.picture, &choice.size);
            match &choice.why {
                Some(why) => entry.digit(digit).disabled_because(why),
                None => entry.digit(digit),
            }
        })
        .chain([Entry::Separator, Entry::item(t!("menu.edit_presets"))])
        .collect()
}

/// The menu of the tile `owner` while it is open; what the user chose (module doc).
pub(super) fn show(ui: &Ui, owner: &Response, facts: &Facts<'_>) -> Option<Ask> {
    let is_opening = owner.secondary_clicked() || menu::is_open(ui, owner);
    if !is_opening {
        return None;
    }
    let offers =
        facts.copies.map(|copies| in_menu(copies, facts.clip, facts.joined)).unwrap_or_default();
    let shown = facts.export.presets;
    let choices: Vec<Columns> =
        shown.iter().map(|preset| columns(preset, &facts.export.taken)).collect();
    let presets = preset_rows(facts, &choices);
    let sub = Menu::new(&presets);
    let words = Words::of(facts);
    let mut rows: Vec<(Entry<'_>, Option<Ask>)> = entries(&words, facts).into_iter().collect();
    if let Some((export, _)) = rows.get_mut(EXPORT_AT)
        && matches!(export, Entry::Item(item) if item.is_enabled)
    {
        *export = export.submenu(&sub);
    }
    if facts.is_recording {
        let split = Entry::item(t!("menu.split"));
        let split = rest(Some(Ask::Split), facts).on(split);
        rows.insert(EXPORT_AT + 1, (split, Some(Ask::Split)));
    }
    let recodes = facts.export.recordings.map(|recordings| templates(facts, recordings));
    let recode_items = recodes.as_deref().map(recode_entries).unwrap_or_default();
    let recode_sub = Menu::new(&recode_items);
    if recodes.is_some() {
        rows.insert(EXPORT_AT + 1, (recode_row(&words, facts, &recode_sub), None));
    }
    if facts.has_input && facts.many.is_none() {
        // The last of the app's own, before the separator that stands over Delete.
        let remove = rest(Some(Ask::RemoveInput), facts).on(Entry::item(t!("menu.remove_input")));
        rows.insert(rows.len() - 2, (remove, Some(Ask::RemoveInput)));
    }
    let variants: Vec<Vec<Entry<'_>>> = offers.iter().map(variant_rows).collect();
    let beside: Vec<Menu<'_>> = offers
        .iter()
        .zip(&variants)
        .map(|(offer, rows)| Menu { note: offer.note.as_deref(), ..Menu::new(rows) })
        .collect();
    let of_addons = offers.iter().zip(&beside).enumerate().map(addon_row);
    let (sharing, stored): (Vec<_>, Vec<_>) =
        of_addons.zip(&offers).partition(|(_, offer)| offer.is_sharing);
    let lines = lines(facts);
    let line_entries = added::beside(&lines);
    let line_menus = added::menus(&line_entries);
    if !lines.is_empty() {
        // Before the separator that stands over Delete.
        let at = rows.len() - 2;
        let own = added::rows(&lines, &line_menus).into_iter().enumerate();
        let own = own.map(|(index, row)| (row, Some(Ask::Added(index, None))));
        let own: Vec<_> = std::iter::once((Entry::Separator, None)).chain(own).collect();
        rows.splice(at..at, own);
    }
    if !stored.is_empty() {
        // Before the separator that stands over Delete.
        let at = rows.len() - 2;
        let added = stored.into_iter().map(|(row, _)| row);
        let added: Vec<_> = std::iter::once((Entry::Separator, None)).chain(added).collect();
        rows.splice(at..at, added);
    }
    if !sharing.is_empty() {
        let added = sharing.into_iter().map(|(row, _)| row);
        let added: Vec<_> = added.chain([(Entry::Separator, None)]).collect();
        rows.splice(SHARING_AT..SHARING_AT, added);
    }
    // Where Export and, right after it, Re-encode stand now (module doc, Re-encode).
    let export_at = EXPORT_AT + lead(&offers);
    let recode_at = export_at + 1;
    let shown: Vec<Entry<'_>> = rows.iter().map(|(entry, _)| *entry).collect();
    match menu::show(ui, owner, &Menu::new(&shown))? {
        Pick { entry, sub: Some(at) } if entry == export_at => {
            Some(if at < choices.len() { Ask::Export(at) } else { Ask::EditPresets })
        }
        Pick { entry, sub: Some(at) } if entry == recode_at && recodes.is_some() => {
            Some(Ask::Recode(at))
        }
        Pick { entry, sub } => match (rows.into_iter().nth(entry).and_then(|(_, ask)| ask), sub) {
            (Some(Ask::Addon(index, _)), sub) => Some(Ask::Addon(index, sub)),
            (Some(Ask::Added(index, _)), sub) => Some(Ask::Added(index, sub)),
            (ask, None) => ask,
            (_, Some(_)) => None,
        },
    }
}

/// The row of the add-ons' entry `offer`, at `index` of the menu's offers, with its variants in
/// the menu `beside` it.
fn addon_row<'m>(
    (index, (offer, beside)): (usize, (&'m Offer, &'m Menu<'m>)),
) -> (Entry<'m>, Option<Ask>) {
    let entry = Entry::item(&offer.label);
    let entry = match &offer.disabled {
        Some(why) => entry.disabled_because(why),
        None if beside.entries.is_empty() => entry,
        None => entry.variants(beside),
    };
    (entry, Some(Ask::Addon(index, None)))
}

/// The variants of `offer`, the default one with the check mark.
fn variant_rows(offer: &Offer) -> Vec<Entry<'_>> {
    offer
        .variants
        .iter()
        .map(|Variant { label, detail, is_default, .. }| {
            Entry::check(label, *is_default).columns("", detail)
        })
        .collect()
}

/// How many rows the entries about sharing among `offers` take with their separator: the app's own
/// entries after Play stand that much lower.
fn lead(offers: &[Offer]) -> usize {
    match offers.iter().filter(|offer| offer.is_sharing).count() {
        0 => 0,
        sharing => sharing + 1,
    }
}

/// Re-encode's entry on the menu `facts` describe, its templates in `sub` (module doc).
fn recode_row<'w>(words: &'w Words, facts: &Facts<'_>, sub: &'w Menu<'w>) -> Entry<'w> {
    let recode = Entry::item(&words.recode);
    match rest(Some(Ask::Recode(0)), facts) {
        Rest::No => recode.submenu(sub),
        rests => rests.on(recode),
    }
}

/// The entries of Re-encode's templates, from what [`templates`] says of each.
fn recode_entries(shown: &[(String, Option<Text>)]) -> Vec<Entry<'_>> {
    shown
        .iter()
        .zip(Template::ALL)
        .map(|((detail, why), template)| {
            let entry = Entry::item(template.name()).columns(detail, "");
            match why {
                Some(why) => entry.disabled_because(why.get()),
                None => entry,
            }
        })
        .collect()
}

/// Re-encode's templates in [`Template::ALL`]'s order (module doc, Re-encode): what each makes,
/// and why it rests. On one clip each names what it makes of the clip's game, and a template the
/// clip is already at or below rests; on a selection the top one says each clip keeps its game's
/// settings, the others name their values in the codec the settings of all games record in.
fn templates(facts: &Facts<'_>, recordings: Recordings<'_>) -> Vec<(String, Option<Text>)> {
    let one = match (facts.export.game, facts.export.taken) {
        (Some(game), Taken::One(clip)) => Some((game, clip)),
        _ => None,
    };
    Template::ALL
        .into_iter()
        .map(|template| {
            let Some(((game, codec), clip)) = one else {
                return match template {
                    Template::Recording => (t!("menu.own_settings").to_owned(), None),
                    _ => (template.recode(&RecordingSettings::default()).values(), None),
                };
            };
            let recode = template.recode(&recordings(game));
            let why = recode.gains_nothing(codec, &clip).then_some(SMALL_ALREADY);
            (recode.label(), why)
        })
        .collect()
}

/// The add-ons' entries the menu of `clip` shows: its own, all but the delete of a copy, then
/// the entries for the selection that the selected clips `joined` offer (module doc).
pub(super) fn in_menu(copies: &dyn Copies, clip: ClipId, joined: &[ClipId]) -> Vec<Offer> {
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

/// Whether picking `offer` on the selection acts on `clip` (module doc): the clip offers the
/// entry itself, enabled, or its add-on's offer for it has not come yet, and it decides.
pub(super) fn takes(copies: &dyn Copies, clip: ClipId, offer: &Offer) -> bool {
    if !copies.answered(&offer.addon, clip) {
        return true;
    }
    copies.offers(clip).iter().any(|own| is_same(own, offer) && own.disabled.is_none())
}

/// Opens the menu of `owner` below `from`, the More plate's rect: Shift+F10 and the Menu key.
pub(super) fn open_below(ui: &Ui, owner: &Response, from: egui::Rect) {
    menu::open_below(ui, &anchored(owner, from));
}

/// Opens the menu of `owner` below `from`, the More plate's rect, or closes it when it stands
/// open: a click on the plate.
pub(super) fn toggle_below(ui: &Ui, owner: &Response, from: egui::Rect) {
    menu::toggle_below(ui, &anchored(owner, from));
}

/// `owner` standing at `from`, so the menu places itself below `from`.
fn anchored(owner: &Response, from: egui::Rect) -> Response {
    let mut anchor = owner.clone();
    anchor.rect = from;
    anchor
}

/// Opens the menu `facts` describe of `owner` below `from`, the More plate's rect, with Export's
/// presets open and the first focused: X.
pub(super) fn open_export_below(ui: &Ui, owner: &Response, from: egui::Rect, facts: &Facts<'_>) {
    let offers =
        facts.copies.map(|copies| in_menu(copies, facts.clip, facts.joined)).unwrap_or_default();
    menu::open_sub_below(ui, &anchored(owner, from), EXPORT_AT + lead(&offers));
}

/// Whether the menu of `owner` is open.
pub(super) fn is_open(ui: &Ui, owner: &Response) -> bool {
    menu::is_open(ui, owner)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use bsp_model::ids::ClipId;
    use bsp_store::library::ClipEntry;

    use bsp_model::settings::Taken;
    use ui_widgets::controls::menu::Entry;

    use super::{Ask, Export, Facts, Many, Words, allows, entries, in_menu, takes};
    use crate::ui::card::{Copies, DELETE_REMOTE, Live, Offer};

    /// The menu of a clip here, without a write running, outside any selection.
    fn one() -> Facts<'static> {
        Facts {
            clip: id(1),
            is_favourite: false,
            is_pending: false,
            is_here: true,
            is_blocked: false,
            is_recording: false,
            has_input: false,
            is_selected: false,
            many: None,
            copies: None,
            joined: &[],
            export: Export { presets: &[], taken: Taken::Many, recordings: None, game: None },
            added: None,
        }
    }

    /// The selection of three of [`three`]: all here in one folder, none starred or saving.
    const THREE: Many = Many {
        count: 3,
        is_all_starred: false,
        is_any_pending: false,
        is_all_here: true,
        is_one_folder: true,
    };

    /// The menu of a clip in a selection of three.
    fn three() -> Facts<'static> {
        Facts { is_selected: true, many: Some(THREE), ..one() }
    }

    /// Each item as "label key", "label key (resting: why)" or "-".
    fn shown(facts: &Facts<'_>) -> Vec<String> {
        let words = Words::of(facts);
        entries(&words, facts)
            .iter()
            .map(|(entry, _)| match entry {
                Entry::Item(item) => {
                    let text = format!("{} {}", item.label, item.shortcut.unwrap_or_default());
                    let text = text.trim_end();
                    if item.is_enabled {
                        text.to_owned()
                    } else {
                        format!("{text} (resting: {})", item.why.unwrap_or_default())
                    }
                }
                Entry::Separator => "-".to_owned(),
            })
            .collect()
    }

    /// What Favourite asks on the menu `facts` describe.
    fn star(facts: &Facts<'_>) -> Option<Ask> {
        let words = Words::of(facts);
        entries(&words, facts)[5].1
    }

    /// A running write does not rest the Select entry, on one clip or on a selection.
    #[test]
    fn a_running_write_does_not_rest_the_select_entry() {
        let select = |facts: &Facts<'_>| {
            let words = Words::of(facts);
            entries(&words, facts)[1].1
        };
        let saving = Facts { many: Some(Many { is_any_pending: true, ..THREE }), ..three() };
        assert_eq!(shown(&saving)[1], "Deselect Space", "a selection's write does not rest it");
        assert_eq!(select(&saving), Some(Ask::Toggle));
        assert!(allows(&Facts { is_pending: true, ..one() }, Ask::Toggle));
    }

    /// On a selected clip each entry acts on the selection, named by its count, or rests with its
    /// reason.
    #[test]
    fn a_selected_clips_menu_acts_on_all_or_rests_with_the_reason() {
        let one_at_a_time = "(resting: One clip at a time.)";
        assert_eq!(
            shown(&three()),
            [
                format!("Play Enter {one_at_a_time}"),
                "Deselect Space".to_owned(),
                format!("Edit details I {one_at_a_time}"),
                format!("Rename F2 {one_at_a_time}"),
                "-".to_owned(),
                "Favourite 3 clips F".to_owned(),
                format!("Trim {one_at_a_time}"),
                "Show in folder".to_owned(),
                "Copy 3 files Ctrl+C".to_owned(),
                "Export 3 clips X".to_owned(),
                "-".to_owned(),
                "Delete 3 clips Del".to_owned(),
            ]
        );
        // The selection bar's rule: all starred takes them out, else all get the star, whichever
        // clip the menu opened on.
        let starred = Facts { many: Some(Many { is_all_starred: true, ..THREE }), ..three() };
        assert_eq!(star(&starred), Some(Ask::Favourite(false)));
        assert!(shown(&starred)[5].starts_with("Unfavourite 3 clips"));
        assert_eq!(star(&Facts { is_favourite: true, ..three() }), Some(Ask::Favourite(true)));
    }

    #[test]
    fn split_into_clips_rests_as_export_does_without_the_video_and_on_a_selection() {
        let recording = Facts { is_recording: true, ..one() };
        assert!(allows(&recording, Ask::Split));
        assert!(!allows(&Facts { is_here: false, ..recording }, Ask::Split), "no video here");
        assert!(!allows(&Facts { is_recording: true, ..three() }, Ask::Split), "one at a time");
    }

    #[test]
    fn a_selection_rests_its_files_away_from_here_and_its_writes_while_one_saves() {
        let away = shown(&Facts { many: Some(Many { is_all_here: false, ..THREE }), ..three() });
        let not_here = "(resting: A selected clip's video is not on this PC.)";
        for at in [7, 8, 9] {
            assert!(away[at].ends_with(not_here), "{}", away[at]);
        }
        assert_eq!(away[11], "Delete 3 clips Del", "a delete takes clips only on a copy too");
        let apart = shown(&Facts { many: Some(Many { is_one_folder: false, ..THREE }), ..three() });
        assert!(apart[7].ends_with("(resting: The selected clips are in different folders.)"));
        assert_eq!(apart[8], "Copy 3 files Ctrl+C");
        let saving = Facts { many: Some(Many { is_any_pending: true, ..THREE }), ..three() };
        let rows = shown(&saving);
        let why = "(resting: A change to a selected clip is still being saved.)";
        for at in [5, 11] {
            assert!(rows[at].ends_with(why), "{}", rows[at]);
        }
        assert_eq!(rows[8], "Copy 3 files Ctrl+C", "a copy writes nothing");
        // The keys rest where the entries rest.
        assert!(!allows(&saving, Ask::Favourite(true)) && !allows(&saving, Ask::Delete));
        assert!(!allows(&three(), Ask::Rename) && !allows(&three(), Ask::Details));
        assert!(allows(&three(), Ask::Toggle) && allows(&three(), Ask::CopyFile));
    }

    /// A clip outside a selection keeps the menu of one clip: a write rests without a reason,
    /// the file entries say the video is elsewhere.
    #[test]
    fn the_menu_of_one_clip_stays_as_it_was() {
        let pending = shown(&Facts { is_pending: true, ..one() });
        assert_eq!(pending[3], "Rename F2 (resting: )", "greyed, no reason");
        assert_eq!(pending[8], "Copy file Ctrl+C");
        let away = Facts { is_here: false, ..one() };
        assert_eq!(shown(&away)[9], "Export X (resting: The video is not on this PC.)");
        assert!(!allows(&away, Ask::CopyFile), "nor Ctrl+C");
    }

    /// Re-encode's top template is the clip's game's recording settings as they are now; a template
    /// the clip is already at or below rests; a selection names each template's values without a
    /// codec, since each clip keeps its game's.
    #[test]
    fn re_encode_names_what_each_template_makes_and_rests_where_it_gains_nothing() {
        use bsp_model::clip::VideoCodec;
        use bsp_model::game::GameId;
        use bsp_model::settings::{ClipFacts, OutputResolution, RateControl, RecordingSettings};
        use bsp_model::time::TimeSpan;
        use bsp_model::units::{Bitrate, FrameRate, FrameSize};

        let recordings = |game: &GameId| RecordingSettings {
            codec: VideoCodec::Hevc,
            frame_rate: if game.as_str() == "cs2" { 240 } else { 60 },
            resolution: OutputResolution::Height(1080),
            rate_control: RateControl::Quality(24),
            ..RecordingSettings::default()
        };
        let game = GameId::new("cs2");
        let small_clip = ClipFacts {
            size: FrameSize::new(1920, 1080),
            frame_rate: FrameRate::fps(60),
            bitrate: Bitrate::from_mbps(12),
            length: TimeSpan::from_secs(30),
            tracks: 1,
            track_bitrate: Bitrate::from_kbps(192),
        };
        let export = Export {
            presets: &[],
            taken: Taken::One(small_clip),
            recordings: Some(&recordings),
            game: Some((&game, VideoCodec::Hevc)),
        };
        let facts = Facts { export, ..one() };
        let shown = super::templates(&facts, &recordings);
        assert_eq!(shown[0], ("HEVC · 1080p240 · Quality 28".to_owned(), None), "the game's own");
        assert_eq!(shown[2].1, Some(super::SMALL_ALREADY), "Balanced's 16 Mbit/s gain nothing");
        assert_eq!(shown[3].1, None, "Small's 8 Mbit/s are below the clip's 12");
        let selection =
            Facts { export: Export { taken: Taken::Many, game: None, ..export }, ..three() };
        let shown = super::templates(&selection, &recordings);
        assert_eq!(shown[0].0, "Each clip's game's own");
        assert_eq!(shown[3].0, "1080p60 · 8\u{a0}Mbps");
        assert!(shown.iter().all(|(_, why)| why.is_none()), "a selection rests nothing");
    }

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
