//! A game's match report on its page (`crate::logic::integrations::report`): the card "Match data"
//! at the top of the right column, before the match modes, since the report is where that game's
//! auto clips come from.
//!
//! - **One row**: "Match data from {provider}" with its switch
//!   (`IntegrationSettings::report_on`), a list row like a match mode's.
//! - **Under it, in the card**: what the switch does and what holding a whole match costs, as
//!   two wrapped paragraphs in the hints' ink. A row's hint is one line that an ellipsis cuts,
//!   and these two say what leaves the computer and how much disk the game takes, so they are
//!   never cut.
//!
//! A game without a report has no card and its page keeps its height.

use bsp_i18n::{Text, text};
use egui::accesskit::Role;
use egui::{Sense, Ui, WidgetInfo, pos2, vec2};
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};

use crate::logic::fields::Field;
use crate::logic::integrations::report::{self, ReportWords};
use crate::page::SettingsPage;
use crate::save::When;
use crate::texts::GameText;
use crate::ui::card::{self, Words};
use crate::ui::{bind, controls, wrap};

const TITLE: Text = text!("report.title");

/// The card of the match report of `text`'s game (module doc).
pub(super) fn show(
    ui: &mut Ui,
    page: &mut SettingsPage,
    text: &GameText,
    words: &ReportWords,
    now: f64,
) {
    card::group(ui, TITLE.get(), None, |ui, card| {
        let game = &text.game.id;
        let by_default = report::def(game).is_some_and(|def| def.on_by_default);
        let mut on = page.draft.integrations.report_on(game, by_default);
        let row = Words { role: TypeRole::Field, ..Words::new(&words.row, None) };
        let changed = card.row(ui, row, tokens::LIST_ROW, |ui, label| {
            controls::switch(ui, &mut on, (&words.row, label))
        });
        if changed {
            page.draft.integrations.set_report(game, on, by_default);
            page.commit(Field::GameReport, When::Now, now);
        }
        bind::message(ui, page, card, Field::GameReport, now);
        paragraph(ui, &words.hint);
        ui.add_space(tokens::SPACE_S);
        paragraph(ui, &words.disk);
        ui.add_space(tokens::SPACE_M);
    });
}

/// `words` in the hints' ink, wrapped to the card's width inside its rows' inset.
fn paragraph(ui: &mut Ui, words: &str) {
    let ink = theme::palette(ui.ctx()).text_secondary;
    let inset = tokens::SPACE_L;
    let room = (ui.available_width() - 2.0 * inset).max(1.0);
    let body = wrap::wrapped(ui, words, TypeRole::Small.font(), ink, room);
    let size = vec2(ui.available_width(), body.size().y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(pos2(rect.left() + inset, rect.top()), body, ink);
}
