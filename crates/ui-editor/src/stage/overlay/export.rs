//! "Save with overlay" on the stage (`crate::overlay_export`): its action in the head of the
//! Viewer's Overlay section, the rows of a running export below the parts, and the one export the
//! stage runs at a time. It makes a library clip, as Trim's saves do, so it is worded a save and
//! "Export" means only the presets' copies for sharing (`super::super::presets`).
//!
//! ```text
//! Overlay  Save with overlay  Reset  [switch]
//! ...
//! [ ======----  42%  Cancel ]                  (only while the clip is exported)
//! Re-encodes the video into a new clip.        (then, for a short time, how it ended)
//! ```
//!
//! - **"Save with overlay"** is always there (UL-08) and adds no row: the section at rest is as high as
//!   without it, so the side panel still shows the Details. It is greyed while there is nothing
//!   to export or the export cannot start, and its tooltip says why: the layer is off or no part of it is on,
//!   and the clip has no film either (`bsp_model::clip::Films`), the track is still read, a clip is being exported, the clip is being cut or deleted.
//! - **It says that it re-encodes** before it runs (rule `ui`, Player and editor): its tooltip,
//!   and the line under the bar while it runs.
//! - **What is exported** is the overlay the clip shows by itself (its own, else its game's,
//!   else the default), also while the inspector aims at the game's or at the one for all games.
//! - **While it runs** the section grows by a bar with the percent and Cancel and the line under
//!   them. The export belongs to the stage, not to the open clip: it runs on while the user opens
//!   other clips, whose "Save with overlay" then says that another clip is being saved.
//! - **When it ends** one line says so for [`FRESH`] seconds, or until the user leaves the clip or
//!   exports again; then the section is as high as at rest. The new clip joins the library
//!   ([`EditorAction::Saved`]). A failure toasts its reason (UW-03) with the clip's folder as the
//!   way out (UW-01); a success toasts only when the user has left the clip, whose line they no
//!   longer see; a cancel only shows in the line.
//! - **Leaving the app** ends the export: the worker hears the app go and removes what it
//!   wrote, so nothing waits for it (it is not part of [`Editor::is_busy`]).

use std::borrow::Cow;
use std::sync::Arc;

use bsp_i18n::{Value, t};
use bsp_model::ids::ClipId;
use bsp_model::settings::OverlaySettings;
use bsp_model::time::TimeSpan;
use bsp_store::library::ClipEntry;
use egui::{Context, Rect, Sense, Ui, pos2, vec2};
use ui_base::platform::open_folder_action;
use ui_overlay::layers::Layers;
use ui_overlay::rules::Whose;
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::toasts::{Toasts, WaysOut};
use ui_widgets::controls::buttons::{self, Button};
use ui_widgets::controls::slider;

use super::section::{self, GAP};
use crate::input::State;
use crate::logic::export::{Made, OverlayExportPlan};
use crate::overlay_export::{ExportFailure, ExportWatch};
use crate::stage::act::Intent;
use crate::stage::parts::SIDE_PAD;
use crate::stage::session::{Cut, Delete, Session};
use crate::stage::{Editor, EditorAction, Stage, jobs};

/// The progress bar and Cancel share one row.
const ROW: f32 = tokens::HEAD_CONTROL;
/// The line under the bar, and the line of a fresh result.
const NOTE: f32 = 22.0;
/// How long the line of an ended export stays, in seconds. Ours: long enough to read it.
const FRESH: f64 = 8.0;

/// The stage's export and how the last one ended (module doc).
#[derive(Default)]
pub(in crate::stage) struct Exports {
    running: Option<Running>,
    /// How the last export ended and until when its clip's line says so (input time).
    told: Option<(ClipId, Told, f64)>,
}

struct Running {
    source: ClipEntry,
    watch: Arc<ExportWatch>,
}

/// How an export ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::stage) enum Told {
    Done,
    Cancelled,
    Failed,
}

impl Told {
    fn line(self) -> &'static str {
        match self {
            Self::Done => t!("overlay.save.done"),
            Self::Cancelled => t!("overlay.save.cancelled"),
            Self::Failed => t!("overlay.save.failed"),
        }
    }
}

/// Why "Save with overlay" cannot run now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Blocker {
    Busy,
    OtherBusy,
    Changing,
    IsOff,
    NoPart,
    Loading,
    Unreadable,
}

impl Blocker {
    /// The reason as the button's tooltip, which names the parts there are.
    fn tooltip(self, layers: &Layers) -> Cow<'static, str> {
        let words = match self {
            Self::Busy => t!("overlay.save.busy"),
            Self::OtherBusy => t!("overlay.save.other_busy"),
            Self::Changing => t!("overlay.save.changing"),
            Self::IsOff => t!("overlay.save.is_off"),
            Self::NoPart => {
                return t!("overlay.save.no_part", parts = parts_of(layers)).into();
            }
            Self::Loading => t!("overlay.save.loading"),
            Self::Unreadable => t!("overlay.save.unreadable"),
        };
        words.into()
    }
}

/// The parts by name, "Mouse or Keys".
fn parts_of(layers: &Layers) -> String {
    let mut names = layers.iter().map(|layer| layer.title().to_owned());
    let first = names.next().unwrap_or_default();
    names.fold(first, |before, next| t!("overlay.save.or", before, next))
}

/// What the section shows of the export this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::stage) struct Row {
    /// Why "Save with overlay" is greyed.
    blocker: Option<Blocker>,
    below: Below,
}

/// The rows below the parts.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Below {
    Nothing,
    /// The open clip is being exported: how far, and whether the user cancelled.
    Running {
        fraction: Option<f32>,
        is_cancelling: bool,
    },
    /// The open clip's export ended a moment ago: how, and the seconds its line still stands.
    Told(Told, f64),
}

impl Row {
    /// What the rows below the parts add to the section's height.
    pub(super) const fn height(self) -> f32 {
        match self.below {
            Below::Nothing => 0.0,
            Below::Running { .. } => ROW + NOTE,
            Below::Told(..) => NOTE,
        }
    }

    /// The line under the bar, or the result's.
    fn note(self) -> &'static str {
        match self.below {
            Below::Told(told, _) => told.line(),
            Below::Running { is_cancelling: true, .. } => t!("overlay.save.cancelling"),
            Below::Running { .. } | Below::Nothing => t!("overlay.save.reencodes"),
        }
    }
}

impl Exports {
    /// Whether an export runs, of any clip.
    pub(in crate::stage) const fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// How far the running export is, 0 to 1.
    pub(in crate::stage) fn fraction(&self) -> Option<f32> {
        self.running.as_ref().and_then(|running| running.watch.fraction())
    }

    /// Whether the clip `id` is being exported: its file is read until the export ends.
    pub(in crate::stage) fn is_exporting(&self, id: ClipId) -> bool {
        self.running.as_ref().is_some_and(|running| running.source.id == id)
    }

    /// The user left the clip `id`: its line starts over the next time.
    pub(in crate::stage) fn left(&mut self, id: ClipId) {
        self.told.take_if(|(told, ..)| *told == id);
    }

    /// What the section of `session` shows at the input time `now` (module doc); `None` without a
    /// layer to stand over the clip.
    pub(in crate::stage) fn row(
        &self,
        session: &Session,
        (defaults, layers): (&OverlaySettings, &Layers),
        now: f64,
    ) -> Option<Row> {
        let sidecar = &session.entry.sidecar;
        let whole = [TimeSpan::ZERO, sidecar.duration];
        let overlay = session.overlay.as_ref()?;
        let shown = super::home(overlay.own.as_ref(), Whose::Clip, &sidecar.game, defaults);
        let has_film = shown.films.shown(whole, |addon| layers.hides(addon)).next().is_some();
        if !has_film && layers.is_empty() {
            return None;
        }
        let id = session.entry.id;
        if let Some(running) = self.running.as_ref().filter(|running| running.source.id == id) {
            let (fraction, is_cancelling) =
                (running.watch.fraction(), running.watch.is_cancelled());
            let blocker = Some(Blocker::Busy);
            return Some(Row { blocker, below: Below::Running { fraction, is_cancelling } });
        }
        let is_drawn = layers.iter().any(|layer| layer.is_on(shown));
        let blocker = if self.running.is_some() {
            Some(Blocker::OtherBusy)
        } else if session.delete == Delete::Writing || session.cut == Cut::Writing {
            Some(Blocker::Changing)
        } else if !is_drawn {
            let none = if shown.on { Blocker::NoPart } else { Blocker::IsOff };
            (!has_film).then_some(none)
        } else {
            match overlay.layer.state {
                State::Loading => Some(Blocker::Loading),
                State::Unreadable(_) if !has_film => Some(Blocker::Unreadable),
                State::Unreadable(_) | State::Missing(_) | State::Ready(_) => None,
            }
        };
        let told = self.told.filter(|(told, _, until)| *told == id && now < *until);
        let below = told.map_or(Below::Nothing, |(_, told, until)| Below::Told(told, until - now));
        Some(Row { blocker, below })
    }
}

/// The user pressed "Save with overlay": the open clip is written again with the overlay it shows
/// by itself (module doc). `ctx` wakes the page for the export's steps and its end.
pub(in crate::stage) fn start(editor: &mut Editor, ctx: &Context) {
    let Some(session) = editor.session.as_ref() else { return };
    let now = ctx.input(|input| input.time);
    let row = editor.exports.row(session, (&editor.overlay_defaults, &editor.layers), now);
    let is_free = row.is_some_and(|row| row.blocker.is_none());
    let Some(overlay) = session.overlay.as_ref().filter(|_| is_free) else { return };
    let sidecar = &session.entry.sidecar;
    let shown =
        super::home(overlay.own.as_ref(), Whose::Clip, &sidecar.game, &editor.overlay_defaults);
    let clock = editor.env.clock.as_ref();
    let created = clock.wall_now();
    let local = created.with_offset_minutes(editor.env.utc_offset_minutes);
    let made = Made { id: ClipId::new(clock), created, local };
    let video = session.entry.video_path.as_path();
    let plan = OverlayExportPlan::new((sidecar, video), shown.clone(), made);
    let wake = ctx.clone();
    let watch = Arc::new(ExportWatch::new(move || wake.request_repaint()));
    let running = Running { source: session.entry.clone(), watch: Arc::clone(&watch) };
    let source = (session.entry.id, video);
    jobs::export(source, plan, (&editor.env.files, &watch), (ctx.clone(), &editor.done));
    editor.exports.running = Some(running);
    editor.exports.told = None;
}

/// The user pressed Cancel: the export of the open clip ends and leaves no file.
pub(in crate::stage) fn cancel(editor: &Editor) {
    let open = editor.session.as_ref().map(|session| session.entry.id);
    if let Some(running) = editor.exports.running.as_ref().filter(|r| Some(r.source.id) == open) {
        running.watch.cancel();
    }
}

/// The export of the clip `source` ended (module doc, When it ends).
pub(in crate::stage) fn ended(
    editor: &mut Editor,
    source: ClipId,
    result: Result<Box<ClipEntry>, ExportFailure>,
    (toasts, now): (&mut Toasts, f64),
) {
    let Some(running) = editor.exports.running.take_if(|running| running.source.id == source)
    else {
        return;
    };
    let is_open = editor.session.as_ref().is_some_and(|session| session.entry.id == source);
    let folder = open_folder_action(
        running.source.video_path.parent().map(std::path::Path::to_path_buf).unwrap_or_default(),
    );
    let told = match result {
        Ok(entry) => {
            if !is_open {
                toasts.saved(now, t!("overlay.save.saved"), Some(folder), entry.id);
            }
            editor.actions.push(EditorAction::Saved(*entry));
            Told::Done
        }
        Err(ExportFailure::Cancelled) => Told::Cancelled,
        Err(failure) => {
            let reason = failure.sentence(&parts_of(&editor.layers));
            let text = t!("overlay.save.failed_why", reason = reason.as_ref());
            toasts.error(now, text, WaysOut::new(folder));
            Told::Failed
        }
    };
    editor.exports.told = Some((source, told, now + FRESH));
}

/// What the head's action says: fewer words in a narrow panel.
fn head_words(ui: &Ui) -> &'static str {
    let is_narrow = ui.available_width() < tokens::viewer::PANEL;
    if is_narrow { t!("overlay.save.short") } else { t!("overlay.save.name") }
}

/// The width [`head`] takes; none where the clip has no such export.
pub(super) fn head_width(ui: &Ui, stage: &Stage<'_>) -> f32 {
    stage.overlay_export.map_or(0.0, |_| buttons::inline_action_width(ui, head_words(ui)))
}

/// "Save with overlay" at the right end of the head's `room` (module doc).
pub(super) fn head(ui: &mut Ui, stage: &mut Stage<'_>, room: Rect) {
    let Some(row) = stage.overlay_export else { return };
    let is_free = row.blocker.is_none();
    let (name, words) = (t!("overlay.save.name"), head_words(ui));
    let (_, shown) = section::action(ui, room, (words, name), is_free);
    // A greyed action tells its reason on hover too, as a disabled widget's own tip.
    let tip = row
        .blocker
        .map_or_else(|| t!("overlay.save.tip").into(), |blocker| blocker.tooltip(stage.layers));
    if shown.on_hover_text(&*tip).on_disabled_hover_text(&*tip).clicked() && is_free {
        stage.intents.push(Intent::ExportOverlay);
    }
}

/// The rows below the parts: the progress and the line under it while the clip is exported, the
/// result's line while it is fresh, nothing at rest (module doc).
pub(super) fn show(ui: &mut Ui, stage: &mut Stage<'_>) {
    let Some(row) = stage.overlay_export else { return };
    if row.below == Below::Nothing {
        return;
    }
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), row.height()), Sense::hover());
    let inner = rect.shrink2(vec2(SIDE_PAD, 0.0));
    let mut at = inner.min;
    if let Below::Running { fraction, is_cancelling } = row.below {
        let top = Rect::from_min_max(inner.min, pos2(inner.right(), inner.top() + ROW));
        ui_widgets::within(ui, top, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                progress(ui, stage, fraction, is_cancelling);
            });
        });
        at = top.left_bottom();
    } else if let Below::Told(_, left) = row.below {
        // The line leaves by itself: the page is drawn again when it is due.
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
    }
    let palette = theme::palette(ui.ctx());
    let ink = palette.text_secondary;
    let galley = text::line(ui, row.note(), TypeRole::Small.font(), ink, inner.width());
    let label = Rect::from_min_size(at, galley.size());
    let told = ui.interact(label, egui::Id::unique("overlay export note"), Sense::hover());
    told.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, row.note()));
    ui.painter().galley(at, galley, ink);
}

/// The bar, the percent in a room that never changes its width, and Cancel.
fn progress(ui: &mut Ui, stage: &mut Stage<'_>, fraction: Option<f32>, is_cancelling: bool) {
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Small.font();
    let ink = palette.text_primary;
    let widest =
        text::line(ui, &t!("overlay.save.percent", part = 100), font.clone(), ink, f32::INFINITY)
            .size();
    let cancel = Button::subtle(t!("cancel"));
    let bar = (ui.available_width() - widest.x - cancel.width(ui) - 2.0 * GAP).max(0.0);
    slider::progress_bar(ui, fraction, bar, t!("overlay.save.name"));
    let (slot, _) = ui.allocate_exact_size(widest, Sense::hover());
    if let Some(fraction) = fraction {
        let part = Value::decimal(f64::from((fraction * 100.0).floor()), 0);
        let percent = t!("overlay.save.percent", part);
        let galley = text::line(ui, &percent, font, ink, f32::INFINITY);
        let at = pos2(slot.right() - galley.size().x, slot.top());
        ui.painter().galley(at, galley, ink);
    }
    let shown = ui.add_enabled_ui(!is_cancelling, |ui| cancel.show(ui)).inner;
    if shown.on_hover_text(t!("overlay.save.cancel_tip")).clicked() {
        stage.intents.push(Intent::CancelExport);
    }
}
