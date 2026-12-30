//! The Export list on the stage: Export at the foot of the details card, between Cancel and "Trim
//! this clip" in Trim's control row, and in the full-screen title row, each opening the same list
//! below it (`ui_widgets::controls::menu`): the head line with what is taken, one entry per preset
//! with what it becomes and its digit, "Edit presets…" and the note that it re-encodes a copy. Its
//! head comes from `logic::export::presets`, each entry's columns from
//! `bsp_model::settings::columns`.
//!
//! - **Keys.** X opens the list below its button with the first entry focused (in full screen it
//!   brings the chrome back first, since the list stands under the title row); a digit picks a
//!   preset, the arrows and Enter move and choose, Escape closes it. While it stands open the
//!   stage's own keys rest, so Left, Enter or Space never reach the page behind it. A typed "x"
//!   in the Name field or a tag is text (UI-01: the key map gives nothing while a text field has
//!   the keyboard).
//! - **What a pick asks.** With a selection, both views export the kept part and tracks.
//!   Otherwise the Viewer exports the full clip with the listening mix. The list is built
//!   only while open.
//! - **What add-ons have for an export** (`group::EXPORT`) stands under the presets, as it does in the
//!   menu of the clip in the library ([`ui_view::menu::clips`]), and is about the clip there too:
//!   the kept part and the levels here are the app's. Those that decide per clip are asked as the
//!   pointer comes to the button. Their keys are the library's, so none stands here.
//! - **When it cannot run** ([`blocker`]) the button rests with its reason: the clip is only on a
//!   copy, being deleted or cut, not readable or still opening.

use std::borrow::Cow;

use backspin_contract::clip::ClipId;
use backspin_contract::group::Known;
use backspin_contract::op::Track;
use backspin_contract::place::Place;
use bsp_i18n::{Text, t, text};
use bsp_model::clip::AudioTrackKind;
use bsp_model::settings::{Columns, ExportPreset, Taken, columns};
use egui::{Response, Ui};
use ui_player::PlayerState;
use ui_view::Places;
use ui_view::menu::clips::{self, Clips, Stood, Target};
use ui_view::menu::{self as lines, Choice, Line, Rests};
use ui_widgets::controls::menu;

use super::act::Intent;
use super::session::{Cut, Delete};
use super::{Editor, EditorAction, Mode, Stage};
use crate::logic::export::presets::{self, NOTE, Part};

/// The button's tooltip with its key.
pub(super) const TIP: Text = text!("export.tip");

/// The list's state across frames.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct List {
    /// X asked for it: it opens below its button the next time the button is drawn.
    pub asked: bool,
    /// It stood open after the last frame: the stage's keys rest (module doc).
    pub is_open: bool,
}

/// What a line of the list stands for.
#[derive(Clone)]
enum Way {
    /// The preset at this place.
    Preset(usize),
    EditPresets,
    /// What an add-on has there.
    Added(Choice),
}

/// Why the list cannot run now; `None` when it can (module doc).
pub(super) fn blocker(editor: &Editor) -> Option<&'static str> {
    let session = editor.session.as_ref()?;
    if editor.remote.is_some() {
        return Some(t!("blocked.not_here"));
    }
    if session.delete == Delete::Writing {
        return Some(t!("blocked.deleting"));
    }
    if session.cut == Cut::Writing {
        return Some(t!("blocked.trimming"));
    }
    match editor.player.state() {
        PlayerState::Failed(_) => Some(t!("blocked.no_export")),
        PlayerState::Empty | PlayerState::Loading => Some(t!("blocked.opening")),
        PlayerState::Ready | PlayerState::Playing | PlayerState::Ended => None,
    }
}

/// What the page takes: the part, its gains per track and Trim's points (`None`: the whole clip).
fn taken(
    mode: Mode,
    session: &super::session::Session,
    player: &ui_player::Player,
) -> (Part, Vec<u16>, Option<bsp_model::clip::Trim>) {
    match mode {
        Mode::Viewer if !session.inline_trim() => {
            let levels = player.tracks().iter().map(|track| (track.volume, track.muted));
            (Part::Whole(session.duration()), presets::viewer_gains(levels), None)
        }
        Mode::Trim | Mode::Viewer => {
            let grid = session.grid;
            let part = Part::Kept(session.range.kept(&grid));
            (part, presets::trim_gains(&session.keep), session.range.to_saved(&grid))
        }
    }
}

/// The list of `owner`, the button that opens it (module doc); `clicked` is that button's click.
/// Picks become intents.
pub(super) fn list(ui: &Ui, stage: &mut Stage<'_>, owner: &Response, clicked: bool) {
    let places = stage.painter.as_ref().map(|painter| painter.places);
    if let Some(places) = places.filter(|_| owner.hovered()) {
        clips::ask(&target(places, stage));
    }
    let asked = std::mem::take(&mut stage.list.asked);
    if !(clicked || asked || menu::is_open(ui, owner)) {
        stage.list.is_open = false;
        return;
    }
    let (part, gains, _) = taken(stage.mode, stage.session, stage.player);
    let sidecar = &stage.session.entry.sidecar;
    let facts = presets::facts(sidecar, part, &gains);
    let taken = Taken::One(facts);
    let kinds: Vec<_> = sidecar.audio.iter().map(|track| track.kind).collect();
    let [left, right] = presets::head(part, &kinds, &gains);
    if clicked {
        menu::toggle_below(ui, owner);
    } else if asked {
        menu::open_below(ui, owner);
        ui_widgets::focus::use_keyboard(ui.ctx());
    }
    let blocks = [
        presets_of(stage.presets, &taken),
        places.map(|places| added(ui, owner, &target(places, stage))).unwrap_or_default(),
        vec![Line::new(t!("export.edit_presets"), Way::EditPresets)],
    ];
    let pick =
        lines::show_with(ui, owner, &blocks, |menu| menu.head(&left, &right).note(NOTE.get()));
    stage.list.is_open = menu::is_open(ui, owner);
    match pick {
        Some(Way::Preset(at)) => stage.intents.push(Intent::Export(at)),
        Some(Way::EditPresets) => stage.intents.push(Intent::EditPresets),
        Some(Way::Added(choice)) => {
            let at = (owner.rect, Some(owner.id));
            if let Some(places) = places {
                clips::choose(places, &clip(stage), &choice, at);
            }
        }
        None => {}
    }
}

/// The presets with what the page takes becomes, each with its digit.
fn presets_of(presets: &[ExportPreset], taken: &Taken) -> Vec<Line<Way>> {
    let line = |((at, preset), digit): ((usize, &ExportPreset), u8)| {
        let Columns { picture, size, why, .. } = columns(preset, taken);
        let rests = why.map_or(Rests::No, Rests::Because);
        let line = Line::new(preset.label(), Way::Preset(at));
        Line { columns: [picture, size], digit: Some(digit), rests, ..line }
    };
    presets.iter().enumerate().zip(1_u8..).map(line).collect()
}

/// What add-ons have for an export of the clip in the list of `owner`, as it stood when that opened.
fn added(ui: &Ui, owner: &Response, target: &Target<'_>) -> Vec<Line<Way>> {
    let make = || {
        let mut stood = Stood::<Choice>::of(Some(target), Vec::new(), Vec::new());
        stood.has_word(Known::Export);
        stood
    };
    let Some(mut held) = lines::held(ui, owner, make) else { return Vec::new() };
    Stood::renew(&mut held, (ui, Some(target.places)), |_| None);
    let own = (*held.what).clone().take(Known::Export);
    own.into_iter().map(|line| without_keys(line).map(&Way::Added)).collect()
}

/// `line` and those beside it without their keys, which only the library takes (module doc).
fn without_keys(line: Line<Choice>) -> Line<Choice> {
    let beside = line.beside.into_iter().map(without_keys).collect();
    Line { key: String::new(), beside, ..line }
}

/// The menu of the open clip.
fn target<'a>(places: &'a Places, stage: &'a Stage<'_>) -> Target<'a> {
    let game = Some(stage.session.entry.sidecar.game.as_str());
    Target { places, place: Place::ClipMenu, clips: Cow::Owned(clip(stage)), at: None, game }
}

/// The open clip, and what the stage knows of it.
fn clip(stage: &Stage<'_>) -> Clips {
    let entry = &stage.session.entry;
    let track = |kind| match kind {
        AudioTrackKind::Game => Track::Game,
        AudioTrackKind::System => Track::Others,
        AudioTrackKind::Microphone => Track::Microphone,
    };
    Clips {
        ids: vec![ClipId(entry.id.as_u128())],
        is_here: !stage.on_copy,
        tracks: entry.sidecar.audio.iter().map(|own| track(own.kind)).collect(),
        is_saving: stage.is_saving,
    }
}

/// The user picked the preset at `at`: the export of what the page takes (module doc).
pub(super) fn ask(editor: &mut Editor, at: usize) {
    let Some(session) = editor.session.as_ref() else { return };
    let Some(preset) = editor.presets.get(at) else { return };
    let (_, gains, range) = taken(editor.mode, session, &editor.player);
    let clip = session.entry.id;
    editor.actions.push(EditorAction::Export { clip, range, preset: preset.id.clone(), gains });
}

/// X (module doc): the list opens below its button the next time it is drawn; nothing while it
/// cannot run.
pub(super) fn open(editor: &mut Editor) {
    if blocker(editor).is_some() {
        return;
    }
    editor.list.asked = true;
    if editor.fullscreen.is_on {
        editor.full.bring_back();
    }
}
