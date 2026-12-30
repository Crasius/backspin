//! One frame of the stage: what its parts borrow from the editor ([`Stage`]), and the drawing of all
//! of them.

use bsp_model::clip::overlay::KeySet;
use bsp_model::settings::{ExportPreset, OverlaySettings};
use egui::{Id, Ui};
use ui_overlay::layers::Layers;
use ui_player::Player;
use ui_view::Painter;
use ui_widgets::controls::filmstrip::Look;

use super::act::Intent;
use super::kept::TrimSwitches;
use super::layout::{Lanes, Places};
use super::session::Session;
use super::{
    Editor, Mode, Tick, adds, dialog, files, full, head, lanes, overlay, parts, presets, remote,
    strip, trim, video, viewer,
};
use crate::Buffered;
use crate::firsts::FirstFrames;
use crate::strips::Strips;

/// What the parts of one frame borrow from the editor.
pub(super) struct Stage<'a> {
    pub(super) session: &'a mut Session,
    pub(super) player: &'a mut Player,
    pub(super) strips: &'a mut Strips,
    pub(super) firsts: &'a mut FirstFrames,
    pub(super) intents: &'a mut Vec<Intent>,
    /// The sliders drawn this frame.
    pub(super) sliders: &'a mut Vec<Id>,
    pub(super) tick: Tick,
    pub(super) mode: Mode,
    /// The strips' cell height this frame.
    pub(super) strip_height: u16,
    pub(super) is_saving: bool,
    /// Why Trim's saves cannot run now.
    pub(super) export_blocker: Option<&'static str>,
    /// The rows of "Save with overlay"; `None` for a clip without input data.
    pub(super) overlay_export: Option<overlay::export::Row>,
    /// The export presets in menu order (`presets`).
    pub(super) presets: &'a [ExportPreset],
    pub(super) list: &'a mut presets::List,
    /// Why the Export list cannot run now (`presets::blocker`).
    pub(super) list_blocker: Option<&'static str>,
    pub(super) switches: TrimSwitches,
    pub(super) is_fullscreen: bool,
    /// The full-screen player's state.
    pub(super) full: &'a mut full::Full,
    pub(super) overlay_defaults: &'a mut OverlaySettings,
    /// The keys the open clip's game records (`Editor::set_recorded_keys`).
    pub(super) recorded_keys: Option<KeySet>,
    /// What of a clip only on a copy plays without a fetch (`remote`, What is buffered).
    pub(super) buffered: Option<Buffered>,
    /// The clip plays from a copy: its stream says what is wrong with it (`remote`).
    pub(super) on_copy: bool,
    /// The add-ons' lanes and panels of this clip.
    pub(super) here: &'a adds::Here,
    /// The panel beside the player the user chose ([`adds::Adds::panel`]).
    pub(super) panel: &'a mut Option<adds::Name>,
    /// What the stage remembers of the add-ons' parts of the details.
    pub(super) details: &'a mut viewer::Parts,
    /// The layers of add-ons, the overlay's parts.
    pub(super) layers: &'a Layers,
    /// Draws what add-ons show; `None` where the app has no add-ons.
    pub(super) painter: Option<Painter<'a>>,
}

impl Stage<'_> {
    /// The same with `painter`, for what a view of an add-on holds.
    pub(super) fn lent<'s>(&'s mut self, painter: &'s mut Painter<'_>) -> Stage<'s> {
        Stage {
            session: &mut *self.session,
            player: &mut *self.player,
            strips: &mut *self.strips,
            firsts: &mut *self.firsts,
            intents: &mut *self.intents,
            sliders: &mut *self.sliders,
            tick: self.tick,
            mode: self.mode,
            strip_height: self.strip_height,
            is_saving: self.is_saving,
            export_blocker: self.export_blocker,
            overlay_export: self.overlay_export,
            presets: self.presets,
            list: &mut *self.list,
            list_blocker: self.list_blocker,
            switches: self.switches,
            is_fullscreen: self.is_fullscreen,
            full: &mut *self.full,
            overlay_defaults: &mut *self.overlay_defaults,
            recorded_keys: self.recorded_keys,
            buffered: self.buffered.clone(),
            on_copy: self.on_copy,
            here: self.here.in_details(painter),
            panel: &mut *self.panel,
            details: &mut *self.details,
            layers: self.layers,
            painter: Some(painter.borrowed()),
        }
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "what a frame borrows is a topic of its own")]
impl Editor {
    /// Does `then` with what the parts of the page need; nothing without a clip.
    pub(super) fn on_stage<R>(
        &mut self,
        tick: Tick,
        (here, mut painter): (&adds::Here, Option<Painter<'_>>),
        then: impl FnOnce(&mut Stage<'_>) -> R,
    ) -> Option<R> {
        let export_blocker = files::export_blocker(self);
        let list_blocker = presets::blocker(self);
        let is_saving = self.saving.is_some();
        let session = self.session.as_mut()?;
        let overlay_export =
            self.exports.row(session, (&self.overlay_defaults, &self.layers), tick.now);
        let mut stage = Stage {
            player: &mut self.player,
            strips: &mut self.strips,
            firsts: &mut self.firsts,
            intents: &mut self.intents,
            sliders: &mut self.sliders,
            tick,
            mode: self.mode,
            session,
            strip_height: self.strip_height,
            is_saving,
            export_blocker,
            overlay_export,
            presets: &self.presets,
            list: &mut self.list,
            list_blocker,
            switches: self.switches,
            is_fullscreen: self.fullscreen.is_on,
            full: &mut self.full,
            overlay_defaults: &mut self.overlay_defaults,
            recorded_keys: self.recorded_keys,
            buffered: self.remote.as_ref().and_then(remote::Remote::buffered),
            on_copy: self.remote.is_some(),
            here,
            panel: &mut self.adds.panel,
            details: &mut self.adds.details,
            layers: &self.layers,
            // Lent anew: the page's borrow is shorter than the app's.
            painter: painter.as_mut().map(Painter::borrowed),
        };
        Some(then(&mut stage))
    }
}

/// Draws the page's parts in reading order (the keyboard's order too); they record what the user did
/// as intents. `places` are those of its parts afterwards.
pub(super) fn draw(
    ui: &mut Ui,
    stage: &mut Stage<'_>,
    (places, lanes): (&mut Places, Lanes),
    laid: &viewer::Laid,
) {
    if stage.is_fullscreen {
        full::show(ui, stage, places);
    } else if stage.mode == Mode::Viewer {
        *places = viewer::show(ui, stage, laid, lanes);
    } else {
        parts::panels(ui, places);
        head::trim(ui, stage, places.head);
        video::show(ui, stage, places.picture.shrink(1.0), video::Frame::Panel);
        parts::round_picture(ui, places.picture);
        trim::aside(ui, stage, places.aside);
        strip::show(ui, stage, places.strip, Look::Panel);
        overlay::lane::show(ui, stage, places.lane);
        lanes::show(ui, stage, places.added);
        trim::controls(ui, stage, places.controls);
    }
    dialog::show(ui, stage);
}
