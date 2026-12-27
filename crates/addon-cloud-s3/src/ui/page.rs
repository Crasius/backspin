//! The settings page (`super`, module doc): [`Page`] holds what the user is typing, and draws
//! the model's state each pass; [`page`] runs it as a view's draw.
//!
//! The page lays itself out in the app's settings page frame (`ui_widgets::layout::page`) under
//! the head the app draws with the page's title (the manifest's): 24 above and 20
//! beside, each group's title over one card, 20 between groups, and the page's whole width in two columns once each gets [`COLUMN_MIN`]: Status and
//! Where clips go at the left, the rules and the network at the right; under that one column
//! under the other.

use std::sync::Arc;

use bsp_addon_kit::view::Draw;
use bsp_addon_kit::view::network::{self, Shown};
use bsp_addon_kit::view::rules::RulesForm;
use bsp_addon_kit::view::speed::Row;
use bsp_cloud::settings::CloudSettings;
use bsp_i18n::t;
use egui::{Ui, vec2};
use ui_widgets::controls::chips::Tone;
use ui_widgets::controls::toggles::switch;
use ui_widgets::layout::page as frame;
use ui_widgets::layout::panel::{card, group_title, message};

use super::target::Form;
use super::{Ask, Model, PLACE, rules, words};
use crate::front::Facts;
use crate::mailbox::{Mail, Post};

/// Between groups (`gap: 20px`).
pub(super) const GROUP_GAP: f32 = frame::LINE_GAP;
/// The narrowest of the page's two columns (our own number: a row's label beside a text field
/// that shows a region's hint whole, about 340 px).
const COLUMN_MIN: f32 = 520.0;

/// The page's own state between passes: the form being typed, the rules' cards (the Remove
/// question) and the speed test's row.
#[derive(Default)]
pub(crate) struct Page {
    pub(super) form: Form,
    pub(super) rules: RulesForm,
    pub(super) speed: Row,
}

impl Page {
    /// Draws the page for `model` into `ui`; what the user asked for this pass.
    pub(crate) fn show(&mut self, ui: &mut Ui, model: &Model) -> Vec<Ask> {
        self.form.follow(model);
        let mut asks = Vec::new();
        let configured = model.target().is_some();
        frame::area("cloud-s3 page").show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let right = |ui: &mut Ui, (page, asks): &mut (&mut Self, &mut Vec<Ask>)| {
                rules::show(ui, page, model, asks);
                ui.add_space(GROUP_GAP);
                network_groups(ui, &mut page.speed, model, asks);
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
pub(crate) fn page(facts: Arc<Facts>, post: Post) -> Draw {
    let mut page = Page::default();
    Box::new(move |ui, _anchor| {
        let model = facts.page().clone();
        for ask in page.show(ui, &model) {
            post.send(Mail::View(ask));
        }
    })
}

/// Network and Upload hours: the kit's cards on this add-on's settings.
fn network_groups(ui: &mut Ui, row: &mut Row, model: &Model, asks: &mut Vec<Ask>) {
    let mut cloud = model.cloud.clone();
    let shown = Shown { speed: &model.speed, words: &PLACE, paused: model.paused };
    let did = network::show(ui, row, &mut cloud.network, shown);
    if did.test {
        asks.push(Ask::Measure);
    }
    if did.changed {
        asks.push(Ask::Rules(Box::new(CloudSettings::normalized(cloud))));
    }
}

/// Status: what the uploads do, the switch that pauses them, the last problem.
fn status_group(ui: &mut Ui, model: &Model, asks: &mut Vec<Ask>) {
    group_title(ui, t!("status.title"));
    let (line, tone) = words::status(model);
    card(ui, None, |ui, rows| {
        let mut on = !model.paused;
        rows.setting(ui, (t!("status.upload"), None), |ui| {
            if switch(ui, &mut on, t!("status.upload")).changed() {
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
