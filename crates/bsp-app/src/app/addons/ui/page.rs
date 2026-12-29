//! An add-on's page in the settings (`nav`, Add-ons): the page host opens the add-on's view when
//! the user arrives, draws it in the section's place every frame, and closes it when the user
//! leaves.
//!
//! - **The head** ([`head`]): the app's page head with the add-on's title over the view.
//! - **Storage**: an add-on with the `target` capability gets the card of its clips and of a move
//!   of them between the head and its view (`super::move_card`).
//! - **Opening** waits for the add-on's link to be ready; until then, and while the view
//!   opens, the place says so in the app's words (`super::super::view::page`). The link wakes the
//!   app at each change of its state (`super::super::link`), so the page asks for no frame.
//! - **Trouble.** A view that stopped answering, failed, or whose add-on ended shows its
//!   sentence and "Start again": the view closes, the add-on's link dials anew, and the page
//!   opens the view again once the add-on answers.
//! - **The keyboard.** The view's place is a stop in the app's focus order: Tab from the
//!   sidebar reaches it and hands the view the keyboard (`super::super::view`, Focus).

use bsp_i18n::t;
use egui::{Rect, Ui, pos2, vec2};
use ui_theme::theme::tokens;
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::panel;

use super::super::Addons;
use super::super::link::LinkState;
use super::super::view::page::PageState;
use super::move_card::{self, Card};
use super::settings_pages;

/// The page whose view is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub at: usize,
    pub open: u32,
}

/// The page head of the Add-ons page (`at` is `None`) or of the add-on page at `at`, with its title
/// from `pages` (`super::settings_pages`' places and titles), drawn by the app as ui-settings draws
/// its own pages' at the top of `content`; the rect under it, where the page goes.
pub fn head(ui: &mut Ui, content: Rect, at: Option<usize>, pages: &[(usize, String)]) -> Rect {
    let title = at
        .and_then(|at| pages.iter().find(|(place, _)| *place == at))
        .map_or(super::list::TITLE.get(), |(_, title)| title.as_str());
    let band = Rect::from_min_size(content.min, vec2(content.width(), tokens::HEADER_HEIGHT));
    panel::page_head_in(ui, band, |ui| panel::head_title(ui, title));
    Rect::from_min_max(pos2(content.left(), band.bottom()), content.max)
}

/// Draws the page of the add-on at `at` into `rect` (module doc); `held` is the view open now,
/// `card` that of a storage add-on. What the user asked of the card.
pub fn show(
    ui: &mut Ui,
    rect: Rect,
    addons: &mut Addons,
    (held, card): (&mut Option<Held>, Option<&Card>),
    at: usize,
) -> Option<move_card::Asked> {
    if held.is_some_and(|held| held.at != at) {
        leave(ui.ctx(), addons, held);
    }
    let (rect, asked) = match card {
        Some(card) => move_card::show(ui, rect, card),
        None => (rect, None),
    };
    let Some((_, view, _)) = settings_pages(addons).into_iter().find(|(place, ..)| *place == at)
    else {
        words(ui, rect, t!("addons.page_off"));
        return asked;
    };
    let id = addons.listed().get(at)?.id()?.to_owned();
    own_view(ui, rect, addons, held, (at, &id, &view));
    asked
}

/// The add-on's own `view` in `rect`, opened when it is not yet.
fn own_view(
    ui: &mut Ui,
    rect: Rect,
    addons: &mut Addons,
    held: &mut Option<Held>,
    (at, id, view): (usize, &str, &str),
) {
    let ready = addons.link(id).is_some_and(|link| link.state() == LinkState::Ready);
    if held.is_none() {
        if !ready {
            words(ui, rect, t!("addons.page_starting"));
            return;
        }
        match addons.open_view(id, view, None) {
            Ok(open) => *held = Some(Held { at, open }),
            Err(sentence) => {
                words(ui, rect, &sentence.said());
                return;
            }
        }
    }
    let Some(open) = held.map(|held| held.open) else { return };
    addons.page(ui, open, rect);
    if let Some(PageState::Trouble(_)) =
        addons.view(open).map(super::super::view::page::OpenView::state)
    {
        let size = vec2(160.0, tokens::ROW_CONTROL);
        let below = Rect::from_center_size(pos2(rect.center().x, rect.center().y + 40.0), size);
        let again =
            ui_widgets::within(ui, below, |ui| Button::secondary(t!("start_again")).show(ui));
        if again.clicked() {
            leave(ui.ctx(), addons, held);
            addons.restart(id);
        }
    }
}

/// The user left the page: its view closes (module doc).
pub fn leave(ctx: &egui::Context, addons: &mut Addons, held: &mut Option<Held>) {
    if let Some(Held { open, .. }) = held.take() {
        addons.close_view(ctx, open);
    }
}

/// Words in the middle of the page's place.
fn words(ui: &Ui, rect: Rect, words: &str) {
    let palette = ui_theme::theme::palette(ui.ctx());
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        words,
        ui_theme::theme::tokens::TypeRole::Body.font(),
        palette.text_secondary,
    );
}
