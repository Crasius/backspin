//! The overlay page's cards: where they stand, the picture and the inspector ([`super`], The page).

use egui::{Rect, ScrollArea, Stroke, StrokeKind, TextureHandle, Ui, UiBuilder, Vec2, pos2, vec2};
use ui_overlay::adding::{Adding, Wants};
use ui_overlay::canvas::{Frame, Ground, Stage};
use ui_overlay::film::{self, Lies};
use ui_overlay::panel::{self, film::Asked};
use ui_overlay::{Ctx, Part, Target, list, tray};
use ui_theme::theme;
use ui_theme::theme::tokens;

use super::PICTURE;
use crate::ui::bind::regions::fitted;

/// The inspector card's width and padding and the gap between the cards.
const INSPECTOR: f32 = tokens::POPOVER_WIDTH;
const CARD_PAD: f32 = panel::PAD;
const BETWEEN: f32 = tokens::SPACE_L;
/// The tray's share of the body's height, held between its least and its most (ours).
const TRAY_SHARE: f32 = 0.26;

/// Where the page's three cards stand (module doc).
#[derive(Clone, Copy, Debug)]
pub(super) struct Cards {
    pub picture: Rect,
    pub tray: Rect,
    pub inspector: Rect,
}

/// The cards in `body`: the inspector at the right as high as the body, the tray under the
/// picture at its share of the height within its least and its most, or as its head alone in Layout, and the
/// picture above it.
pub(super) fn layout(body: Rect, stage: Stage) -> Cards {
    let inspector = Rect::from_min_max(pos2(body.right() - INSPECTOR, body.top()), body.max);
    let left = Rect::from_min_max(body.min, pos2(inspector.left() - BETWEEN, body.bottom()));
    let tray_height = match stage {
        Stage::Layout => tray::BAR,
        Stage::Pieces(_) | Stage::Background => {
            (left.height() * TRAY_SHARE).clamp(tokens::TRAY_MIN, tokens::TRAY_MAX)
        }
    };
    let tray = Rect::from_min_max(pos2(left.left(), left.bottom() - tray_height), left.max);
    let picture = Rect::from_min_max(left.min, pos2(left.right(), tray.top() - BETWEEN));
    Cards { picture, tray, inspector }
}

/// The picture card with the canvas in it.
pub(super) fn picture<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    card: Rect,
    still: Option<&TextureHandle>,
) {
    let palette = theme::palette(ui.ctx());
    ui.painter().rect(
        card,
        tokens::RADIUS_MEDIUM,
        ui_widgets::picture::PALETTE.deep,
        Stroke::new(1.0, palette.line),
        StrokeKind::Inside,
    );
    let room = card.shrink(1.0);
    let aspect = still.map_or(vec2(16.0, 9.0), TextureHandle::resolution_vec2);
    let fit = fitted(aspect, room);
    let ground = still.map_or(Ground::Scene, Ground::Still);
    ui_overlay::canvas::show(ui, ctx, Frame { room, fit }, (ground, PICTURE.get()));
}

/// The inspector card: the list and the selected part's rows; the picture the user wants.
pub(super) fn inspector<T: Target, W>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    adding: &Adding<W>,
    card: Rect,
) -> Option<Wants> {
    let palette = theme::palette(ui.ctx());
    ui.painter().rect(
        card,
        tokens::RADIUS_MEDIUM,
        palette.panel,
        Stroke::new(1.0, palette.line),
        StrokeKind::Inside,
    );
    let inside = ctx.edit.inside();
    let room = card.shrink2(vec2(0.0, tokens::SPACE_S));
    ui_widgets::within(ui, room, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        // Stepping in or out starts the rows at their top.
        let visits = ctx.edit.canvas.visits();
        let rows = ScrollArea::vertical().id_salt(("ui-settings overlay rows", visits));
        rows.auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.set_width(ui.available_width());
                let wants = match inside {
                    None => list::show(ui, ctx, adding, CARD_PAD),
                    Some(_) => None,
                };
                let Some(part) = inside.or_else(|| shown(ctx)) else { return wants };
                let body = ui.available_rect_before_wrap().shrink2(vec2(CARD_PAD, 0.0));
                let mut own = ui.new_child(UiBuilder::new().max_rect(body));
                own.spacing_mut().item_spacing = Vec2::ZERO;
                own.set_width(body.width());
                if inside.is_none() {
                    panel::hairline(&mut own);
                }
                let asked = panel::options(&mut own, ctx, adding, part, (false, true));
                ui.advance_cursor_after_rect(own.min_rect());
                match asked {
                    None => wants,
                    Some((id, Asked::Change)) => Some(Wants::Instead(id)),
                    Some((id, Asked::Remove)) => {
                        ctx.target.change(|overlay| overlay.films.remove(id));
                        wants
                    }
                }
            })
            .inner
    })
}

/// The part whose rows show: the one selected, else the topmost of the list.
fn shown<T: Target>(ctx: &mut Ctx<'_, T>) -> Option<Part> {
    let all = film::stack(ctx.layers, &ctx.target.overlay().films);
    let part = |lies: &Lies| match lies {
        Lies::Layer(part) => *part,
        Lies::Film(id) => Part::of_film(*id),
    };
    let is_there = ctx.edit.selected.filter(|own| all.iter().any(|lies| part(lies) == *own));
    let shown = is_there.or_else(|| all.last().map(part));
    ctx.edit.selected = shown;
    shown
}
