//! Trim of a clip that is only on its copy. Trim works on the stream as on a file: the handles, the
//! steppers and the preview need no video on this PC. Its two saves do, and the user does not bring
//! the clip back first: the stage hands the save to the app ([`EditorAction::TrimCopy`] with the
//! plan the save would have run here), and the app gets the video through the clip's add-on, makes
//! the save on this PC, sends the result up as the clip's copy and takes the video off this PC
//! again.
//!
//! - **One line** ([`CopyJob`]). While the app works, the foot of the picture says where it is, in
//!   the app's words: "Getting the clip… 62 %", "Trimming…", "Uploading… 41 % · 22.5 MB/s", then
//!   "Trimmed", which fades. A hairline along its top is how far the step is. It stands on both
//!   pages and comes back when the user leaves and opens the clip again: the job is the app's, not
//!   the page's.
//! - **Stop** while a step can stop ([`EditorAction::StopCopyTrim`]); the word is not Trim's
//!   own Cancel, which drops the points and stands on the same page. The copy in the cloud is
//!   as it was until the new one is checked; what stopping leaves on this PC is the app's to
//!   say.
//! - **A failure** stays on the line in the app's words with "Try again"
//!   ([`EditorAction::CopyTrimAgain`]) and "Dismiss" (the stop's action).
//! - **Meanwhile** Trim's saves rest for the clip ([`BUSY`]): one job a clip.

use egui::{Align, Color32, Layout, Rect, RichText, Ui, pos2, vec2};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self};
use ui_widgets::controls::buttons::Button;

use super::{Editor, EditorAction};
use crate::logic::export::{CutPlan, ExportPlan};

/// Why Trim's saves rest while the app's job on the clip runs.
pub(super) const BUSY: &str = "This clip is being trimmed. Wait for it or stop it.";
/// The line's height, its plate and its hairline (our own). The plate is nearly opaque: its
/// words must read over a white picture too.
const LINE: f32 = 56.0;
const PLATE_ALPHA: u8 = 235;
const HAIR: f32 = 2.0;
const TRACK_ALPHA: u8 = 40;

/// The save Trim hands to the app for a clip on a copy (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopySave {
    /// "Trim this clip": the clip's video cut down to the kept part.
    Cut(Box<CutPlan>),
    /// "Save as new clip": the kept part as a new clip.
    New(Box<ExportPlan>),
}

/// Where the app's job on the open clip stands (module doc, One line).
#[derive(Clone, Debug, PartialEq)]
pub struct CopyJob {
    /// The line, whole: the step and its numbers, or why it failed.
    pub words: String,
    /// How far the step is, 0 to 1, when it says.
    pub fraction: Option<f32>,
    pub state: JobState,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JobState {
    /// A step runs; `stops` while Stop can end it.
    Running {
        stops: bool,
    },
    Failed,
    /// It ended well; the line fades (`opacity` from 1 to 0).
    Done {
        opacity: f32,
    },
}

/// Whether the app's job on the open clip runs or stands failed.
pub(super) fn is_busy(editor: &Editor) -> bool {
    editor.copy_job.as_ref().is_some_and(|job| !matches!(job.state, JobState::Done { .. }))
}

/// Draws the job's line over the foot of `picture` (module doc); its buttons act at once.
pub(super) fn show(editor: &mut Editor, ui: &mut Ui, picture: Rect) {
    let (Some(job), Some(session)) = (editor.copy_job.as_ref(), editor.session.as_ref()) else {
        return;
    };
    let clip = session.entry.id;
    let line = Rect::from_min_max(pos2(picture.left(), picture.bottom() - LINE), picture.max);
    let line = line.intersect(picture).shrink2(vec2(1.0, 0.0));
    let failed = job.state == JobState::Failed;
    let opacity = match job.state {
        JobState::Done { opacity } => opacity.clamp(0.0, 1.0),
        JobState::Running { .. } | JobState::Failed => 1.0,
    };
    // Over the player's own chrome, as the copy's plate is (`super::remote`).
    let area = egui::Area::new(ui.scope_id().with("copy job"))
        .order(egui::Order::Foreground)
        .fixed_pos(line.min)
        .constrain(false);
    let asked = area.show(ui.ctx(), |ui| {
        ui.set_opacity(opacity);
        ui.painter().rect_filled(line, 0, Color32::from_black_alpha(PLATE_ALPHA));
        if let Some(part) = job.fraction.filter(|_| !failed) {
            let hair = |part: f32| Rect::from_min_size(line.min, vec2(line.width() * part, HAIR));
            ui.painter().rect_filled(hair(1.0), 0, Color32::from_white_alpha(TRACK_ALPHA));
            ui.painter().rect_filled(hair(part.clamp(0.0, 1.0)), 0, theme::DARK.accent);
        }
        // The plate is dark in both themes.
        let ink = if failed { theme::DARK.warning } else { theme::DARK.text_primary };
        ui_widgets::within(ui, line.shrink2(vec2(tokens::SPACE_L, tokens::SPACE_S)), |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(RichText::new(&job.words).font(TypeRole::Body.font()).color(ink));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| match job.state {
                    JobState::Running { stops: true } => Button::secondary("Stop")
                        .tooltip("Stop here. The copy in the cloud stays as it is")
                        .show(ui)
                        .clicked()
                        .then_some(EditorAction::StopCopyTrim(clip)),
                    JobState::Failed => {
                        // Secondary, as on the copy's plate (`super::remote`): the light
                        // theme's primary button is as dark as the plate.
                        let again = Button::secondary("Try again").show(ui).clicked();
                        let dismiss = Button::secondary("Dismiss").show(ui).clicked();
                        if again {
                            Some(EditorAction::CopyTrimAgain(clip))
                        } else {
                            dismiss.then_some(EditorAction::StopCopyTrim(clip))
                        }
                    }
                    JobState::Running { stops: false } | JobState::Done { .. } => None,
                })
                .inner
            })
            .inner
        })
    });
    editor.actions.extend(asked.inner);
}
