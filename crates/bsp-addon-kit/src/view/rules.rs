//! The rules' cards a storage add-on's settings page draws: which clips leave this PC
//! and what happens to the video once its copy is proven. The S3 add-on's and the network share
//! add-on's pages draw the same two groups, so they live here once:
//!
//! - **What goes** (the add-on names it): the age a clip reaches before it goes (a count of
//!   days, weeks or months) and the kinds: auto clips, the user's own clips and edits, long
//!   recordings. A line under them says that the recorded input goes along with a clip.
//! - **After the copy** (the add-on names it), only once a place is set up: keep the video on
//!   this PC (the default) or remove it once the copy is proven. Picking Remove first
//!   says what it does, with the add-on's confirmation and "Keep" under it; only the
//!   confirmation sets it.
//!
//! The cards work on plain values ([`Rules`]), made from an add-on's settings ([`Rules::of`]) and
//! read back into them; the add-on says its words ([`RulesWords`]). [`show`] says whether the user changed anything,
//! so the add-on posts the whole rules at once, as the app's settings save on a change.

use bsp_cloud::settings::{AfterUpload, AgeUnit, UploadAge, UploadKinds};
use bsp_i18n::{Text, t};
use egui::Ui;
use ui_theme::theme::tokens;
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::Tone;
use ui_widgets::controls::dropdown::{self, Look};
use ui_widgets::controls::number;
use ui_widgets::controls::toggles::switch;
use ui_widgets::layout::page as frame;
use ui_widgets::layout::panel::{card, group_title, message};

/// The age a count may say (each add-on clamps it per unit).
const AGE: (u32, u32) = (1, 3650);

/// The rules as the cards show them (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// The age's count.
    pub age: u32,
    /// The age's unit, a place in [`AgeUnit::ALL`].
    pub unit: usize,
    pub auto_clips: bool,
    pub manual_clips: bool,
    pub recordings: bool,
    /// Keep (`false`) or remove the video after a proven copy; `None` hides the group, before a
    /// place is set up.
    pub remove: Option<bool>,
}

impl Rules {
    /// The cards' values for these rules; `after` is `None` before a place is set up.
    pub fn of(age: UploadAge, kinds: UploadKinds, after: Option<AfterUpload>) -> Self {
        Self {
            age: age.count,
            unit: AgeUnit::ALL.iter().position(|unit| *unit == age.unit).unwrap_or(0),
            auto_clips: kinds.auto_clips,
            manual_clips: kinds.manual_clips,
            recordings: kinds.recordings,
            remove: after.map(|after| after == AfterUpload::Remove),
        }
    }

    pub fn upload_after(&self) -> UploadAge {
        let unit = AgeUnit::ALL.get(self.unit).copied().unwrap_or(AgeUnit::Months);
        UploadAge { count: self.age, unit }
    }

    pub const fn kinds(&self) -> UploadKinds {
        UploadKinds {
            auto_clips: self.auto_clips,
            manual_clips: self.manual_clips,
            recordings: self.recordings,
        }
    }

    pub fn after_upload(&self) -> Option<AfterUpload> {
        self.remove.map(|remove| if remove { AfterUpload::Remove } else { AfterUpload::Keep })
    }
}

/// What an add-on's cards say (module doc).
#[derive(Clone, Copy, Debug)]
pub struct RulesWords {
    /// The first group's title ("What uploads").
    pub what: Text,
    /// The age row's label ("Upload clips older than").
    pub age: Text,
    /// The second group's title ("After upload").
    pub after: Text,
    /// The line under Keep.
    pub kept: Text,
    /// What Remove does, said before and after it is set.
    pub remove_explained: Text,
    /// The question over the confirmation ("Remove videos after a checked upload?").
    pub question: Text,
    /// The confirmation's button ("Remove after upload").
    pub confirm: Text,
}

/// The cards' own state between passes: the user picked Remove and reads what it does.
#[derive(Default)]
pub struct RulesForm {
    remove_asked: bool,
}

/// Draws both groups (module doc), the second under the first after the page's group gap;
/// whether the user changed `rules`.
pub fn show(ui: &mut Ui, form: &mut RulesForm, rules: &mut Rules, words: &RulesWords) -> bool {
    let mut changed = false;
    group_title(ui, words.what.get());
    card(ui, None, |ui, rows| {
        rows.setting(ui, (words.age.get(), None), |ui| {
            let units = AgeUnit::ALL.map(AgeUnit::label);
            let mut unit = rules.unit.min(units.len() - 1);
            if dropdown::choose(ui, Look::PANEL, &units, &mut unit, t!("rules.unit")) {
                rules.unit = unit;
                changed = true;
            }
            let names = (t!("rules.age"), (t!("rules.younger"), t!("rules.older")));
            changed |= number::count(ui, &mut rules.age, AGE, names, tokens::ROW_STEPPER_WIDTH);
        });
        for (label, on) in [
            (t!("rules.auto_clips"), &mut rules.auto_clips),
            (t!("rules.own_clips"), &mut rules.manual_clips),
            (t!("rules.recordings"), &mut rules.recordings),
        ] {
            rows.setting(ui, (label, None), |ui| changed |= switch(ui, on, label).changed());
        }
        message(ui, t!("rules.input_too"), Tone::Neutral, None);
    });
    if let Some(remove) = &mut rules.remove {
        ui.add_space(frame::LINE_GAP);
        changed |= after(ui, form, remove, words);
    }
    changed
}

/// The second group (module doc); whether the user changed it.
fn after(ui: &mut Ui, form: &mut RulesForm, remove: &mut bool, words: &RulesWords) -> bool {
    let mut changed = false;
    group_title(ui, words.after.get());
    card(ui, None, |ui, rows| {
        let labels = [t!("rules.keep"), t!("rules.remove")];
        let mut at = usize::from(*remove || form.remove_asked);
        let video = t!("rules.video");
        rows.setting(ui, (video, None), |ui| {
            if dropdown::choose(ui, Look::PANEL, &labels, &mut at, video) {
                if at == 1 {
                    form.remove_asked = true;
                } else {
                    form.remove_asked = false;
                    changed = *remove;
                    *remove = false;
                }
            }
        });
        match (*remove, form.remove_asked) {
            (true, _) => {
                message(ui, words.remove_explained.get(), Tone::Neutral, None);
            }
            (false, true) => {
                message(ui, words.remove_explained.get(), Tone::Warning, None);
                rows.setting(ui, (words.question.get(), None), |ui| {
                    if Button::danger(words.confirm.get()).show(ui).clicked() {
                        *remove = true;
                        form.remove_asked = false;
                        changed = true;
                    }
                    if Button::secondary(t!("rules.keep_after_all")).show(ui).clicked() {
                        form.remove_asked = false;
                    }
                });
            }
            (false, false) => {
                message(ui, words.kept.get(), Tone::Neutral, None);
            }
        }
    });
    changed
}
