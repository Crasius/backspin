//! What uploads and what happens after (`super`, module doc): the kit's rules' cards
//! (`bsp_addon_kit::view::rules`) on this add-on's settings, in its words.
//!
//! - **What uploads:** the age a clip reaches before it goes and the kinds.
//! - **After upload:** keep the video on this PC (the default) or remove it once the
//!   bucket holds a checked copy, with what Remove does said before it is set.
//!
//! Every change posts the whole rules ([`Ask::Rules`]) at once, as the app's settings save on a
//! change.

use bsp_addon_kit::view::rules::{self, Rules, RulesWords};
use bsp_cloud::settings::{AfterUpload, AgeUnit, CloudSettings};
use egui::Ui;

use super::page::Page;
use super::{Ask, Model, words};

/// This add-on's words on the kit's cards.
const WORDS: RulesWords = RulesWords {
    what: "What uploads",
    age: "Upload clips older than",
    after: "After upload",
    kept: "The video stays on this PC; the bucket holds a copy.",
    remove_explained: words::REMOVE_EXPLAINED,
    question: "Remove videos after a checked upload?",
    confirm: "Remove after upload",
};

/// Draws both groups (module doc).
pub(super) fn show(ui: &mut Ui, page: &mut Page, model: &Model, asks: &mut Vec<Ask>) {
    let mut cloud = model.cloud.clone();
    let mut shown = rules_of(&cloud);
    if rules::show(ui, &mut page.rules, &mut shown, &WORDS) {
        take(&mut cloud, shown);
        asks.push(Ask::Rules(Box::new(cloud.normalized())));
    }
}

/// The cards' values of `cloud`.
fn rules_of(cloud: &CloudSettings) -> Rules {
    let age = cloud.upload_after;
    Rules {
        age: age.count,
        unit: AgeUnit::ALL.iter().position(|unit| *unit == age.unit).unwrap_or(0),
        auto_clips: cloud.kinds.auto_clips,
        manual_clips: cloud.kinds.manual_clips,
        recordings: cloud.kinds.recordings,
        remove: cloud.targets.first().map(|target| target.after_upload == AfterUpload::Remove),
    }
}

/// `rules` written into `cloud`.
fn take(cloud: &mut CloudSettings, rules: Rules) {
    cloud.upload_after.count = rules.age;
    if let Some(unit) = AgeUnit::ALL.get(rules.unit) {
        cloud.upload_after.unit = *unit;
    }
    cloud.kinds.auto_clips = rules.auto_clips;
    cloud.kinds.manual_clips = rules.manual_clips;
    cloud.kinds.recordings = rules.recordings;
    if let (Some(target), Some(remove)) = (cloud.targets.first_mut(), rules.remove) {
        target.after_upload = if remove { AfterUpload::Remove } else { AfterUpload::Keep };
    }
}
