//! The rules' cards a storage add-on's settings page draws: which clips leave this PC
//! and what happens to the video once its copy is proven. The S3 add-on's and the network share
//! add-on's pages draw the same two groups, so they live here once:
//!
//! - **What goes** (the add-on names it): the age a clip reaches before it goes (a count of
//!   days, weeks or months) and the kinds: auto clips, the user's own clips and edits, long
//!   recordings.
//! - **After the copy** (the add-on names it), only once a place is set up: keep the video on
//!   this PC (the default) or remove it once the copy is proven. Picking Remove first
//!   says what it does, with the add-on's confirmation and "Keep" under it; only the
//!   confirmation sets it.
//!
//! The cards work on plain values ([`Rules`]), made from an add-on's settings ([`Rules::of`]) and
//! read back into them; the add-on says its words ([`RulesWords`]). [`show`] says whether the user changed anything,
//! so the add-on posts the whole rules at once, as the app's settings save on a change.

use bsp_cloud::settings::{AfterUpload, AgeUnit, UploadAge, UploadKinds};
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

/// The age's units, by their place in [`Rules::unit`].
pub const UNITS: [&str; 3] = ["Days", "Weeks", "Months"];

/// The rules as the cards show them (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// The age's count.
    pub age: u32,
    /// The age's unit, a place in [`UNITS`].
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
    pub what: &'static str,
    /// The age row's label ("Upload clips older than").
    pub age: &'static str,
    /// The second group's title ("After upload").
    pub after: &'static str,
    /// The line under Keep.
    pub kept: &'static str,
    /// What Remove does, said before and after it is set.
    pub remove_explained: &'static str,
    /// The question over the confirmation ("Remove videos after a checked upload?").
    pub question: &'static str,
    /// The confirmation's button ("Remove after upload").
    pub confirm: &'static str,
}

/// The choice of the second group in words.
pub const KEEP: &str = "Keep on this PC";
/// The choice of the second group in words.
pub const REMOVE: &str = "Remove from this PC";

/// The cards' own state between passes: the user picked Remove and reads what it does.
#[derive(Default)]
pub struct RulesForm {
    remove_asked: bool,
}

/// Draws both groups (module doc), the second under the first after the page's group gap;
/// whether the user changed `rules`.
pub fn show(ui: &mut Ui, form: &mut RulesForm, rules: &mut Rules, words: &RulesWords) -> bool {
    let mut changed = false;
    group_title(ui, words.what);
    card(ui, None, |ui, rows| {
        rows.setting(ui, (words.age, None), |ui| {
            let mut unit = rules.unit.min(UNITS.len() - 1);
            if dropdown::choose(ui, Look::PANEL, &UNITS, &mut unit, "Age unit") {
                rules.unit = unit;
                changed = true;
            }
            let names = ("Age", ("Younger", "Older"));
            changed |= number::count(ui, &mut rules.age, AGE, names, tokens::ROW_STEPPER_WIDTH);
        });
        for (label, on) in [
            ("Auto clips", &mut rules.auto_clips),
            ("Your clips and edits", &mut rules.manual_clips),
            ("Long recordings", &mut rules.recordings),
        ] {
            rows.setting(ui, (label, None), |ui| changed |= switch(ui, on, label).changed());
        }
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
    group_title(ui, words.after);
    card(ui, None, |ui, rows| {
        let labels = [KEEP, REMOVE];
        let mut at = usize::from(*remove || form.remove_asked);
        rows.setting(ui, ("The video on this PC", None), |ui| {
            if dropdown::choose(ui, Look::PANEL, &labels, &mut at, "The video on this PC") {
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
                message(ui, words.remove_explained, Tone::Neutral, None);
            }
            (false, true) => {
                message(ui, words.remove_explained, Tone::Warning, None);
                rows.setting(ui, (words.question, None), |ui| {
                    if Button::danger(words.confirm).show(ui).clicked() {
                        *remove = true;
                        form.remove_asked = false;
                        changed = true;
                    }
                    if Button::secondary("Keep").show(ui).clicked() {
                        form.remove_asked = false;
                    }
                });
            }
            (false, false) => {
                message(ui, words.kept, Tone::Neutral, None);
            }
        }
    });
    changed
}
