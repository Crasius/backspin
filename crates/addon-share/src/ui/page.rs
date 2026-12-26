//! The settings page (`super`, module doc): [`Page`] holds what the user is typing and draws
//! the model's state each pass; [`page`] runs it as a view's draw.
//!
//! The layout is the S3 page's (`addon_cloud_s3`'s `ui::page`): the app's settings page frame,
//! each group's title over one card, 20 between groups, two columns once each gets
//! [`COLUMN_MIN`]: Status and Where clips go at the left, the rules at the right.

use std::sync::{Arc, Mutex, PoisonError};

use bsp_addon_kit::copies::mailbox::Post;
use bsp_addon_kit::view::Draw;
use bsp_addon_kit::view::rules::{self, Rules, RulesForm, RulesWords};
use bsp_i18n::{t, text};
use egui::{Ui, vec2};
use ui_widgets::controls::chips::Tone;
use ui_widgets::controls::toggles::switch;
use ui_widgets::layout::page as frame;
use ui_widgets::layout::panel::{card, group_title, message};

use super::place::Form;
use super::{Ask, Model, words};
use crate::desk::Mail;
use crate::settings::ShareSettings;

/// Between groups (`gap: 20px`).
const GROUP_GAP: f32 = frame::LINE_GAP;
/// The narrowest of the page's two columns (the S3 page's number).
const COLUMN_MIN: f32 = 520.0;

/// The rules' cards in this add-on's words.
const WORDS: RulesWords = RulesWords {
    what: text!("rules.what"),
    age: text!("rules.age"),
    after: text!("rules.after"),
    kept: text!("rules.kept"),
    remove_explained: text!("rules.remove_explained"),
    question: text!("rules.question"),
    confirm: text!("rules.confirm"),
};

/// The page's own state between passes.
#[derive(Default)]
pub(crate) struct Page {
    pub(super) form: Form,
    pub(super) rules: RulesForm,
}

impl Page {
    /// Draws the page for `model` into `ui`; what the user asked for this pass.
    pub(crate) fn show(&mut self, ui: &mut Ui, model: &Model) -> Vec<Ask> {
        self.form.follow(model);
        let mut asks = Vec::new();
        let configured = model.place().is_some();
        frame::area("share page").show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let right = |ui: &mut Ui, (page, asks): &mut (&mut Self, &mut Vec<Ask>)| {
                rules_group(ui, &mut page.rules, model, asks);
            };
            frame::columns(
                ui,
                &mut (self, &mut asks),
                COLUMN_MIN,
                |ui, (page, asks)| {
                    status_group(ui, model, asks);
                    ui.add_space(GROUP_GAP);
                    page.form.show(ui, model, asks);
                },
                configured.then_some(right),
            );
        });
        asks
    }
}

/// The page as a view's draw (module doc).
pub(crate) fn page(shown: Arc<Mutex<Model>>, post: Post<Mail>) -> Draw {
    let mut page = Page::default();
    Box::new(move |ui, _anchor| {
        let model = shown.lock().unwrap_or_else(PoisonError::into_inner).clone();
        for ask in page.show(ui, &model) {
            post.own(Mail::View(ask));
        }
    })
}

/// Status: what the moves do, the switch that pauses them, the last problem.
fn status_group(ui: &mut Ui, model: &Model, asks: &mut Vec<Ask>) {
    group_title(ui, t!("status.title"));
    let (line, tone) = words::status(model);
    card(ui, None, |ui, rows| {
        let mut on = !model.paused;
        rows.setting(ui, (t!("status.move"), None), |ui| {
            if switch(ui, &mut on, t!("status.move")).changed() {
                asks.push(Ask::Pause(!on));
            }
        });
        message(ui, &line, tone, None);
        if let Some(problem) = &model.status.last_problem
            && tone != Tone::Error
        {
            let last = t!("status.last_problem", problem = &problem.message);
            message(ui, &last, Tone::Neutral, None);
        }
    });
}

/// What moves and After the copy: the kit's cards on this add-on's settings.
fn rules_group(ui: &mut Ui, form: &mut RulesForm, model: &Model, asks: &mut Vec<Ask>) {
    let settings = &model.settings;
    let mut rules = rules_of(settings);
    if rules::show(ui, form, &mut rules, &WORDS) {
        asks.push(Ask::Rules(Box::new(take(settings, &rules))));
    }
}

/// The rules the cards show.
fn rules_of(settings: &ShareSettings) -> Rules {
    let after = settings.place.as_ref().map(|place| place.after_upload);
    Rules::of(settings.upload_after, settings.kinds, after)
}

/// `settings` with the cards' rules.
fn take(settings: &ShareSettings, rules: &Rules) -> ShareSettings {
    let mut taken = settings.clone();
    (taken.upload_after, taken.kinds) = (rules.upload_after(), rules.kinds());
    if let (Some(place), Some(after)) = (taken.place.as_mut(), rules.after_upload()) {
        place.after_upload = after;
    }
    taken.normalized()
}
