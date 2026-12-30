//! A tile's menu: Play, Select, Edit details, Rename, Add tag, Add to collection (C); Favourite,
//! Trim, Show in folder, Copy file, Export, Re-encode; Delete, each with its key where it has one
//! (the tags and the collections are add-ons').
//! Select (Space) adds the clip to the multi-selection, so a selection can start without Ctrl or
//! the keyboard; on a selected clip it reads Deselect and drops that clip. It opens at the pointer
//! on a secondary click, or below the tile's More plate from the plate (whose second click closes
//! it) or from Shift+F10 and the Menu key, and the tile it belongs to carries the white ring while
//! it is open (ui-widgets' menu draws its look). Every item does what the tile's key does, and a
//! key rests where its item rests ([`allows`]).
//!
//! A clip whose video is not on this PC has no Show in folder, no Copy file and no Export; one
//! that needs its add-on cannot play; the writes rest while one of the clip's runs.
//!
//! **What add-ons put into the menu** (`super::added::menu`) stands where the app would have it, by
//! the group it names (`backspin_contract::group`): what gives the clip to somebody right under Play
//! with a separator after it, what sorts it after Rename (Add tag, Add to collection), what makes
//! something new of it after Export and Re-encode, where a copy can go after that, where an export
//! can go under the presets of Export, and the rest above Delete between two separators.
//!
//! **What the storages offer for the clip** ([`stored`]): the upload of each stands in Uploads, with
//! what other add-ons have there, and nothing else of theirs does; Stop, Bring back and Remove
//! after it, disabled with their reason where the add-on says so. The delete of a copy is the
//! delete dialog's choice, not an entry.
//!
//! **It stands as it opened** ([`ui_view::menu`]): what add-ons and storages have in it stays where
//! it is until it closes, and a pick is for what the user read. Only the app's own entries follow
//! the clip while it is open: they rest and wake in their place.
//!
//! **No icons.** The app's own entries say what they do in a word, and an icon on the add-ons' alone
//! would set them apart as add-ons; only a check mark says something the word does not.
//!
//! **The menu of a selected clip** (an action started on one clip of a multi-selection is done for
//! every selected clip where it can be, else its entry is greyed). Opened on a clip of a selection
//! of two or more ([`Many`]), every entry that can act on many acts on the whole selection, in the
//! wall's order, through the same handler as for one clip, and names the count: "Favourite 3 clips"
//! stars them all unless every one is starred, then "Unfavourite 3 clips" takes them all out (the
//! selection bar's star); "Add tag to 3 clips" opens the tag add for the selection
//! (`super::select::tagging`); "Add 3 clips to collection…" the quick add; "Copy 3 files" puts them
//! all on the clipboard; Show in folder opens their folder with all of them selected; "Export 3
//! clips" exports each; "Delete 3 clips" asks once for all. The entries of one clip (Play, Edit
//! details, Rename, Trim) rest with "One clip at a time."; the file entries rest while a selected
//! clip's video is not here, Show in folder while the clips lie in different folders, and the
//! writes while a selected clip's write runs, each with its reason. A clip outside the selection,
//! or a selection of one, has the menu of one clip.
//!
//! **The add-ons' entries on a selected clip** (with a multi-selection both "Bring back to this PC"
//! and the upload shall be there as soon as the selection holds a clip for either). An entry for
//! the selection (`Offer::for_selection`: an add-on's upload, its Bring back) that another selected
//! clip offers joins the clicked clip's own entries ([`stored::in_menu`]), once per add-on and action,
//! under the words of the first clip that offers it, an enabled one before a disabled one. So "Move
//! back to this PC" may stand for a selection of which some copies will stay; each of those clips
//! says so when its turn ends. Picked, such an entry acts on every selected clip that offers it
//! ([`stored::takes`]), so it rests until the add-on has said for each of them what it offers. The
//! add-ons are asked about every selected clip, in one ask per add-on however
//! large the selection (`bsp_ipc::storage::message::action`, One ask per menu), so the menu shows each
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
//! **Export** opens one entry per preset beside it, with what the clip becomes and its digit, then
//! "Edit presets…" (`bsp_model::settings::columns` decides the columns and which entries rest). X
//! on the tile opens the menu with it open ([`open_export_below`]); 1 to 9 then pick a preset.

pub(in crate::ui) mod stored;

use backspin_contract::group::Known;
use backspin_contract::place::Place;
use bsp_i18n::{Text, t, text};
use bsp_model::clip::VideoCodec;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::{Columns, ExportPreset, RecordingSettings, Taken, Template, columns};
use egui::{Response, Ui};
use ui_view::Places;
use ui_view::menu::{self as lines, Line, Rests, Waits};
use ui_widgets::controls::menu;

use super::added::menu::{Stood, Target};
use super::card::Copies;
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

impl Facts<'_> {
    /// What stands in the menu as it opens, of add-ons and storages.
    fn stood(&self) -> Stood {
        let own = std::slice::from_ref(&self.clip);
        let clips = if self.many.is_some() { self.joined } else { own };
        let target = self.added.map(|Added { places, model }| {
            Target::of((places, Place::ClipMenu), model, clips, Some(self.clip))
        });
        let has_copy = |clip, storage: &str| {
            let entry = self.added.and_then(|own| own.model.entry(clip));
            entry.is_some_and(|entry| stored::has_copy(entry, storage))
        };
        let clips = (self.clip, self.joined);
        let stored = self.copies.map(|copies| stored::of(copies, clips, has_copy));
        let (uploads, others) = stored.unwrap_or_default();
        let mut stood = Stood::of(target.as_ref(), uploads, others);
        stood.has_word(Known::Export);
        stood
    }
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

/// Resting for the reason `why`.
fn because(why: Text) -> Rests {
    Rests::Because(why.get().to_owned())
}

/// Whether the entry that asks `ask` rests on the menu `facts` describe (module doc): on one
/// clip the file entries without its video and the writes while one runs; on a selection the
/// entries of one clip, the file entries while a selected clip's video is not here, Show in
/// folder across folders, and the writes while a selected clip's write runs.
fn rest(ask: &Ask, facts: &Facts<'_>) -> Rests {
    let writes = matches!(
        ask,
        Ask::Favourite(_) | Ask::Rename | Ask::Delete | Ask::Details | Ask::Recode(_)
    );
    let file = matches!(ask, Ask::Reveal | Ask::CopyFile | Ask::Export(_) | Ask::Split);
    let Some(many) = facts.many else {
        return match ask {
            _ if file && !facts.is_here => because(NOT_HERE),
            Ask::Open if facts.is_blocked => Rests::Silent,
            _ if writes && facts.is_pending => Rests::Silent,
            _ => Rests::No,
        };
    };
    match ask {
        Ask::Open | Ask::Details | Ask::Rename | Ask::Trim | Ask::Split => because(ONE_AT_A_TIME),
        _ if file && !many.is_all_here => because(NOT_ALL_HERE),
        Ask::Reveal if !many.is_one_folder => because(APART),
        _ if writes && many.is_any_pending => because(SAVING),
        _ => Rests::No,
    }
}

/// Whether the menu's entry for `ask` acts: a tile's key does what its entry does and rests
/// where its entry rests (module doc).
pub(super) fn allows(facts: &Facts<'_>, ask: &Ask) -> bool {
    rest(ask, facts) == Rests::No
}

/// The menu's lines in order, a separator between two blocks (module doc), with what add-ons and
/// storages have in it since it opened.
fn blocks(facts: &Facts<'_>, mut stood: Stood) -> [Vec<Line<Ask>>; 6] {
    let row = |label: &str, ask: Ask| Line { rests: rest(&ask, facts), ..Line::new(label, ask) };
    let keyed = |label: &str, key: &str, ask: Ask| row(label, ask).key(key);
    let words = Words::of(facts);
    let is_starred = facts.many.map_or(facts.is_favourite, |many| many.is_all_starred);
    let select = if facts.is_selected { t!("menu.deselect") } else { t!("menu.select") };

    let mut first = vec![keyed(t!("menu.play"), "Enter", Ask::Open)];
    let mut sorts = vec![
        keyed(select, "Space", Ask::Toggle),
        keyed(t!("menu.details"), "I", Ask::Details),
        keyed(t!("menu.rename"), "F2", Ask::Rename),
    ];
    sorts.extend(stood.take(Known::Organise));
    first.extend(stood.take(Known::Share));
    if first.len() == 1 {
        first.append(&mut sorts);
    }

    let mut acts = vec![
        keyed(&words.star, "F", Ask::Favourite(!is_starred)),
        row(t!("menu.trim"), Ask::Trim),
        row(t!("menu.reveal"), Ask::Reveal),
        keyed(&words.copy, "Ctrl+C", Ask::CopyFile),
        export_line(&words, facts, stood.take(Known::Export)),
    ];
    acts.extend(facts.export.recordings.map(|own| recode_line(&words, facts, own)));
    if facts.is_recording {
        acts.push(row(t!("menu.split"), Ask::Split));
    }
    acts.extend(stood.take(Known::Make));

    let mut stored = stood.take(Known::Uploads);
    stored.append(&mut stood.own);
    let mut about = stood.take(Known::About);
    about.extend(stood.rest());
    let delete = Line { is_danger: true, ..keyed(&words.delete, "Del", Ask::Delete) };
    [first, sorts, acts, stored, about, vec![delete]]
}

/// Export with its presets beside it, each with its number, the add-ons' ways for one, `added`, and
/// the way to edit the presets.
fn export_line(words: &Words, facts: &Facts<'_>, added: Vec<Line<Ask>>) -> Line<Ask> {
    let line = Line::opens(&words.export, Vec::new()).key("X");
    let rests = rest(&Ask::Export(0), facts);
    if rests != Rests::No {
        return Line { rests, ..line };
    }
    let Export { presets, taken, .. } = facts.export;
    let presets = presets.iter().zip(1_u8..).enumerate().map(|(index, (preset, digit))| {
        let Columns { picture, size, why, .. } = columns(preset, &taken);
        let rests = why.map_or(Rests::No, Rests::Because);
        let line = Line::new(preset.label(), Ask::Export(index));
        Line { columns: [picture, size], digit: Some(digit), rests, ..line }
    });
    let mut beside: Vec<_> = presets.chain([Line::default()]).collect();
    if !added.is_empty() {
        beside.extend(added);
        beside.push(Line::default());
    }
    beside.push(Line::new(t!("menu.edit_presets"), Ask::EditPresets));
    Line { beside, ..line }
}

/// The menu of the tile `owner` while it is open; what the user chose (module doc).
pub(super) fn show(ui: &Ui, owner: &Response, facts: &Facts<'_>) -> Option<Ask> {
    let mut held = lines::held(ui, owner, || facts.stood())?;
    let places = facts.added.map(|added| added.places);
    let shown = std::sync::Arc::clone(&held.what);
    let clips = (facts.clip, facts.joined);
    let stored = |waits: &Waits| stored::answered(facts.copies?, waits, clips, &shown.own);
    Stood::renew(&mut held, (ui, places), stored);
    lines::show(ui, owner, &blocks(facts, (*held.what).clone()))
}

/// Re-encode with its templates beside it, from what [`templates`] says of each (module doc).
fn recode_line(words: &Words, facts: &Facts<'_>, recordings: Recordings<'_>) -> Line<Ask> {
    let line = Line::opens(&words.recode, Vec::new());
    let rests = rest(&Ask::Recode(0), facts);
    if rests != Rests::No {
        return Line { rests, ..line };
    }
    let templates = templates(facts, recordings).into_iter().zip(Template::ALL).enumerate();
    let templates = templates.map(|(index, ((detail, why), template))| {
        let line = Line::new(template.name(), Ask::Recode(index));
        let rests = why.map_or(Rests::No, because);
        Line { columns: [detail, String::new()], rests, ..line }
    });
    Line { beside: templates.collect(), ..line }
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

/// Opens the menu of `owner` below `from`, the More plate's rect, with Export's presets open and
/// the first focused: X.
pub(super) fn open_export_below(ui: &Ui, owner: &Response, from: egui::Rect, facts: &Facts<'_>) {
    menu::open_sub_below(ui, &anchored(owner, from), &Words::of(facts).export);
}

/// Whether the menu of `owner` is open.
pub(super) fn is_open(ui: &Ui, owner: &Response) -> bool {
    menu::is_open(ui, owner)
}

#[cfg(test)]
mod tests {
    use backspin_contract::group::{Group, Known, Step};
    use bsp_model::ids::ClipId;
    use bsp_model::settings::Taken;
    use ui_view::menu::{Line, Rests};

    use super::{Ask, Export, Facts, Many, Stood, allows, blocks};
    use crate::ui::added::menu::Part;

    /// The menu of a clip here, without a write running, outside any selection.
    fn one() -> Facts<'static> {
        Facts {
            clip: ClipId::from_u128(1),
            is_favourite: false,
            is_pending: false,
            is_here: true,
            is_blocked: false,
            is_recording: false,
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
        let said = |line: &Line<Ask>| {
            let text = format!("{} {}", line.label, line.key);
            let text = text.trim_end();
            match &line.rests {
                Rests::No => text.to_owned(),
                Rests::Silent => format!("{text} (resting: )"),
                Rests::Because(why) => format!("{text} (resting: {why})"),
            }
        };
        let blocks = blocks(facts, stood(facts)).into_iter().filter(|block| !block.is_empty());
        let blocks: Vec<Vec<String>> =
            blocks.map(|block| block.iter().map(said).collect()).collect();
        blocks.join(&"-".to_owned())
    }

    /// What the add-on for tags and collections has in the menu.
    fn stood(facts: &Facts<'_>) -> Stood {
        let organise = Step { key: Known::Organise.key().to_owned(), ..Step::default() };
        let part = |words: &str, of_many: String, key: &str| Part {
            addon: "organise".to_owned(),
            name: "Organise".to_owned(),
            group: Some(Group(vec![organise.clone()])),
            line: Some(Line {
                label: if facts.many.is_some() { of_many } else { words.to_owned() },
                ..Line::default()
            })
            .map(|line| line.key(key)),
        };
        let count = facts.many.map_or(1, |many| many.count);
        let parts = vec![
            part("Add tag", format!("Add tag to {count} clips"), "T"),
            part(
                "Add to collection\u{2026}",
                format!("Add {count} clips to collection\u{2026}"),
                "C",
            ),
        ];
        Stood::of(None, parts, Vec::new())
    }

    /// What the line at `at` asks on the menu `facts` describe, separators left out.
    fn asks(facts: &Facts<'_>, at: usize) -> Option<Ask> {
        blocks(facts, stood(facts)).into_iter().flatten().nth(at)?.pick
    }

    /// What Favourite asks on the menu `facts` describe.
    fn star(facts: &Facts<'_>) -> Option<Ask> {
        asks(facts, 6)
    }

    /// A running write does not rest the Select entry, on one clip or on a selection.
    #[test]
    fn a_running_write_does_not_rest_the_select_entry() {
        let saving = Facts { many: Some(Many { is_any_pending: true, ..THREE }), ..three() };
        assert_eq!(shown(&saving)[1], "Deselect Space", "a selection's write does not rest it");
        assert_eq!(asks(&saving, 1), Some(Ask::Toggle));
        assert!(allows(&Facts { is_pending: true, ..one() }, &Ask::Toggle));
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
                "Add tag to 3 clips T".to_owned(),
                "Add 3 clips to collection\u{2026} C".to_owned(),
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
        assert!(shown(&starred)[7].starts_with("Unfavourite 3 clips"));
        assert_eq!(star(&Facts { is_favourite: true, ..three() }), Some(Ask::Favourite(true)));
    }

    #[test]
    fn split_into_clips_rests_as_export_does_without_the_video_and_on_a_selection() {
        let recording = Facts { is_recording: true, ..one() };
        assert!(allows(&recording, &Ask::Split));
        assert!(!allows(&Facts { is_here: false, ..recording }, &Ask::Split), "no video here");
        assert!(!allows(&Facts { is_recording: true, ..three() }, &Ask::Split), "one at a time");
    }

    #[test]
    fn a_selection_rests_its_files_away_from_here_and_its_writes_while_one_saves() {
        let away = shown(&Facts { many: Some(Many { is_all_here: false, ..THREE }), ..three() });
        let not_here = "(resting: A selected clip's video is not on this PC.)";
        for at in [9, 10, 11] {
            assert!(away[at].ends_with(not_here), "{}", away[at]);
        }
        assert_eq!(away[13], "Delete 3 clips Del", "a delete takes clips only on a copy too");
        let apart = shown(&Facts { many: Some(Many { is_one_folder: false, ..THREE }), ..three() });
        assert!(apart[9].ends_with("(resting: The selected clips are in different folders.)"));
        assert_eq!(apart[10], "Copy 3 files Ctrl+C");
        let saving = Facts { many: Some(Many { is_any_pending: true, ..THREE }), ..three() };
        let rows = shown(&saving);
        let why = "(resting: A change to a selected clip is still being saved.)";
        for at in [7, 13] {
            assert!(rows[at].ends_with(why), "{}", rows[at]);
        }
        assert_eq!(rows[10], "Copy 3 files Ctrl+C", "a copy writes nothing");
        // The keys rest where the entries rest.
        assert!(!allows(&saving, &Ask::Favourite(true)) && !allows(&saving, &Ask::Delete));
        assert!(!allows(&three(), &Ask::Rename) && !allows(&three(), &Ask::Details));
        assert!(allows(&three(), &Ask::CopyFile));
    }

    /// A clip outside a selection keeps the menu of one clip: a write rests without a reason,
    /// the file entries say the video is elsewhere.
    #[test]
    fn the_menu_of_one_clip_stays_as_it_was() {
        let pending = shown(&Facts { is_pending: true, ..one() });
        assert_eq!(pending[3], "Rename F2 (resting: )", "greyed, no reason");
        assert_eq!(pending[10], "Copy file Ctrl+C");
        let away = Facts { is_here: false, ..one() };
        assert_eq!(shown(&away)[11], "Export X (resting: The video is not on this PC.)");
        assert!(!allows(&away, &Ask::CopyFile), "nor Ctrl+C");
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
}
