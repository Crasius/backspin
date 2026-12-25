//! A game's own picture on its page: two quiet icon chips in the banner's top right corner, on the
//! pill's dimmed fill, with the credit sign in their row. They act on the picture, so they sit on
//! it, out of the middle line, where the name, the state and the pill "Auto clips in this game"
//! keep their room; words on the middle line beside the pill looked like a second, mismatched
//! control of the auto clips.
//!
//! - **Choose picture** (the picture sign) opens the shell's picture picker
//!   (`Setup::pick_picture`) for a JPEG or PNG; the chosen file becomes the game's own picture
//!   (`super::super::art`, `Art::set_own`), which the tile and the banner show at once in place of
//!   Steam's, the built-in art or the program's icon. With an own picture its name and tooltip are
//!   Change picture.
//! - **Remove picture**, the X before it, only while the game has an own picture: the tile and the
//!   banner fall back to Steam's picture, the built-in art, the program's icon or the name.
//! - A picker that did not open and a picture that was not taken go to the activity log with
//!   their reason; the banner keeps what it showed.
//! - **The art's credit** ([`credit`]): while the banner shows the art the game's crate ships
//!   (`bsp_games::BuiltinArt`), a quiet info sign before the chips, in their row, shows whose
//!   pictures they are as its tooltip, on hover and on keyboard focus; a screen reader reads it as
//!   the sign's description. No sign over the user's own picture, Steam's, an icon or none, so it
//!   never meets the X, which only an own picture brings. It sat alone in the bottom right corner
//!   before; one row for everything about the picture reads tidier.

use std::sync::mpsc::{Receiver, TryRecvError};

use bsp_games::builtin_art;
use bsp_model::game::GameId;
use egui::accesskit::Role;
use egui::{Context, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, vec2};
use ui_base::platform::PickedPicture;
use ui_theme::theme::tokens;
use ui_theme::theme::{self, icons};
use ui_widgets::layout::row;
use ui_widgets::{focus, glyph};

use crate::GamePicture;
use crate::activity::Level;
use crate::logic::games::Listed;
use crate::page::SettingsPage;

pub(crate) const CHOOSE: &str = "Choose picture";
pub(crate) const CHANGE: &str = "Change picture";
pub(crate) const REMOVE: &str = "Remove picture";
/// The credit sign's name, before its game's.
pub(crate) const CREDIT: &str = "Art credit";
/// A corner chip's side and the credit sign's target around its 16 px sign (our own number: the
/// banner's 28 px buttons would crowd the pill below them).
const CHIP: f32 = 24.0;

/// Where the picture picker's answer arrives while it stands open, for the game it was opened on.
#[derive(Default)]
pub(crate) struct Choosing {
    picking: Option<(GameId, Receiver<PickedPicture>)>,
}

/// The chips in the top right corner of `content`, the banner's padded inside (module doc): their
/// right edge is the pill's, so the two controls on the right share one edge; the rect they take.
pub(crate) fn controls(ui: &mut Ui, page: &mut SettingsPage, game: &Listed, content: Rect) -> Rect {
    let has_own = page.art.has_own(&game.id);
    let words = if has_own { CHANGE } else { CHOOSE };
    let corner = content.right_top() + vec2(0.0, tokens::SPACE_S);
    let choose = Rect::from_min_max(corner - vec2(CHIP, 0.0), corner + vec2(0.0, CHIP));
    let is_busy = page.view.picture.picking.is_some();
    let name = format!("{words} of {}", game.name);
    // It opens a dialog, as Add a game's "Choose a program file…" does.
    let tip = format!("{words}\u{2026} A JPEG or PNG for this game's tile and banner");
    let response = ui.add_enabled_ui(!is_busy, |ui| chip(ui, icons::IMAGE, &name, choose)).inner;
    if response.on_hover_text(tip).clicked() {
        page.view.picture.picking = Some((game.id.clone(), (page.pick_picture)(ui.ctx())));
    }
    if !has_own {
        return choose;
    }
    let remove = choose.translate(vec2(-(CHIP + tokens::SPACE_S), 0.0));
    let name = format!("{REMOVE} of {}", game.name);
    if chip(ui, icons::X, &name, remove).on_hover_text(REMOVE).clicked() {
        page.art.remove_own(ui.ctx(), &game.id);
    }
    remove.union(choose)
}

/// One corner chip (module doc): `icon` on the pill's dimmed fill, quiet until the pointer or
/// the keyboard is on it.
fn chip(ui: &mut Ui, icon: icons::Icon, name: &str, rect: Rect) -> Response {
    let palette = theme::palette(ui.ctx());
    let id = ui.make_persistent_id(("ui-settings banner chip", name));
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));
    let resting = palette.frame.gamma_multiply(0.7);
    let fill = row::state_fill(ui, &response, resting);
    let edge = Stroke::new(1.0, palette.line_strong);
    ui.painter().rect(rect, tokens::RADIUS_SMALL, fill, edge, StrokeKind::Inside);
    let by_keyboard = response.has_focus() && focus::is_visible(ui.ctx());
    let is_lit = (by_keyboard || response.hovered()) && ui.is_enabled();
    let ink = if is_lit { palette.text_primary } else { palette.text_secondary };
    glyph::paint(ui, icon, rect.center(), tokens::ICON, ink);
    focus::ring_inside(ui, &response, rect, tokens::RADIUS_SMALL);
    response
}

/// The art's credit (module doc) before `chips`, in their row, when the banner shows `from`; the
/// rect the row takes with it.
pub(crate) fn credit(ui: &Ui, game: &Listed, from: Option<GamePicture>, chips: Rect) -> Rect {
    let credit = match from {
        Some(GamePicture::BuiltIn) => builtin_art(&game.id).map(|art| art.credit.get()),
        _ => None,
    };
    let Some(credit) = credit else {
        return chips;
    };
    let palette = theme::palette(ui.ctx());
    let left_top = chips.left_top() - vec2(tokens::SPACE_S + CHIP, 0.0);
    let rect = Rect::from_min_size(left_top, Vec2::splat(CHIP));
    let id = ui.make_persistent_id(("ui-settings banner credit", game.id.as_str()));
    let response = ui.interact(rect, id, Sense::focusable_noninteractive());
    let name = format!("{CREDIT} of {}", game.name);
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, &name));
    let by_keyboard = response.has_focus() && focus::is_visible(ui.ctx());
    let is_lit = by_keyboard || response.hovered();
    let ink = if is_lit { palette.text_primary } else { palette.text_secondary };
    glyph::paint(ui, icons::INFO, rect.center(), tokens::ICON, ink);
    focus::ring_round(ui, &response, rect);
    // A hover shows the tooltip after egui's delay; keyboard focus has no pointer to wait for.
    if by_keyboard && !response.hovered() {
        response.show_tooltip_text(credit);
    }
    // Also the sign's description for a screen reader.
    let _shown = response.on_hover_text(credit);
    rect.union(chips)
}

/// Takes the picture picker's answer once it is there (module doc), and logs the pictures that
/// were not taken.
pub(crate) fn take_picked(page: &mut SettingsPage, ctx: &Context) {
    for failure in page.art.take_failures(ctx) {
        page.activity.push(Level::Error, format!("Game picture: {failure}"));
    }
    let Some((game, picking)) = &page.view.picture.picking else {
        return;
    };
    let answer = match picking.try_recv() {
        Ok(answer) => answer,
        Err(TryRecvError::Empty) => return,
        Err(TryRecvError::Disconnected) => {
            PickedPicture::Failed("the picker stopped without an answer".to_owned())
        }
    };
    let game = game.clone();
    page.view.picture.picking = None;
    match answer {
        PickedPicture::Chosen(file) => page.art.set_own(ctx, &game, file),
        PickedPicture::Cancelled => {}
        PickedPicture::Failed(why) => {
            page.activity.push(Level::Error, format!("The picture picker did not open: {why}."));
        }
    }
}
