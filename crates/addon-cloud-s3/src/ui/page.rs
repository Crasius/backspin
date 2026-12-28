//! The settings page (`super`, module doc): [`Page`] holds what the user is typing, and draws
//! the model's state each pass; [`page`] runs it as a view's draw.
//!
//! The page lays itself out in the app's settings page frame (`ui_widgets::layout::page`) under
//! the head the app draws with the page's title (the manifest's): 24 above and 20
//! beside, each group's title over one card, 20 between groups, and the page's whole width in two columns once each gets [`COLUMN_MIN`]: Uploads and
//! Where clips go at the left, the rules and the network at the right; under that one column
//! under the other.

use std::sync::Arc;

use bsp_addon_kit::view::Draw;
use bsp_addon_kit::view::network::{self, Shown};
use bsp_addon_kit::view::rules::RulesForm;
use bsp_addon_kit::view::speed::Row;
use bsp_addon_kit::view::uploads::{self, UploadsWords};
use bsp_cloud::settings::CloudSettings;
use bsp_i18n::text;
use egui::{Ui, vec2};
use ui_widgets::layout::page as frame;

use super::target::Form;
use super::{Ask, Model, PLACE, rules};
use crate::front::Facts;
use crate::mailbox::{Mail, Post};

/// Between groups (`gap: 20px`).
pub(super) const GROUP_GAP: f32 = frame::LINE_GAP;
/// The narrowest of the page's two columns (our own number: a row's label beside a text field
/// that shows a region's hint whole, about 340 px).
const COLUMN_MIN: f32 = 520.0;

/// The Uploads card in this add-on's words.
const UPLOADS: UploadsWords = UploadsWords {
    title: text!("uploads.title"),
    switch: text!("uploads.switch"),
    stored: text!("uploads.stored"),
    is_copy: false,
};

/// The page's own state between passes: the form being typed, the rules' cards (the Remove
/// question), the speed test's row and the clicks on the Uploads card.
#[derive(Default)]
pub(crate) struct Page {
    pub(super) form: Form,
    pub(super) rules: RulesForm,
    pub(super) speed: Row,
    uploads: uploads::Form,
    /// The page was drawn before.
    is_known: bool,
}

impl Page {
    /// Draws the page for `model` into `ui`; what the user asked for this pass.
    pub(crate) fn show(&mut self, ui: &mut Ui, model: &Model) -> Vec<Ask> {
        self.form.follow(model);
        let mut asks = Vec::new();
        if !std::mem::replace(&mut self.is_known, true) {
            asks.push(Ask::Opened);
        }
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
                    uploads_group(ui, &mut page.uploads, model, asks);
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

/// Uploads: the kit's card.
fn uploads_group(ui: &mut Ui, form: &mut uploads::Form, model: &Model, asks: &mut Vec<Ask>) {
    let shown =
        uploads::Shown { overview: &model.overview, is_paused: model.paused, stopped: None };
    let did = uploads::show(ui, form, &UPLOADS, shown);
    asks.extend(did.pause.map(Ask::Pause));
    asks.extend(did.try_again.then_some(Ask::TryAgain));
}
