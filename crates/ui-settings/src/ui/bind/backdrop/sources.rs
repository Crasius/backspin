//! The Background stage's body (`super`, Where it stands): the sources as one choice at the left
//! and, while a clip's frame is the source, its strip at the right ([`super::strip`]).
//!
//! - **The sources** (`crate::logic::backdrop::Source`) are a radio list: the scope's default
//!   first, marked "default" ("Newest clip" on a game's page, "Sample scene" for all games), then
//!   "Sample scene" on a game's page, then "A frame of a clip". A click applies at once; the
//!   default leaves no entry, so it comes back. "A frame of a clip" opens the clip list while no
//!   clip's frame is the source.
//! - **The frame** is written when the pointer comes up from the strip, or at once by an arrow
//!   key: a scrub shows its frame on the picture while it lasts and is one undo step.

use bsp_i18n::{Text, text};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;
use egui::accesskit::Role;
use egui::{Id, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self};
use ui_widgets::layout::row::state_fill;

use super::{ClipList, Loader, strip};
use crate::logic::backdrop::{self, Choice, Source};

/// The sources' column, a row's height and the gap between rows (ours).
const COLUMN: f32 = 240.0;
const ROW: f32 = 34.0;
const ROW_GAP: f32 = 4.0;
/// The radio's ring and its dot.
const RING: f32 = 7.0;
const DOT: f32 = 3.5;
/// The default's tag.
const DEFAULT: Text = text!("backdrop.default");

/// What the body borrows of the page for a frame.
pub(crate) struct Room<'a> {
    pub loader: &'a mut Loader,
    pub list: &'a mut Option<ClipList>,
    pub scrub: &'a mut Option<(ClipId, TimeSpan)>,
    pub is_strip_new: &'a mut bool,
    /// The game whose overlay the page edits.
    pub game: Option<&'a GameId>,
}

/// The body in `body` (module doc); `is_held` while a pointer button is down.
pub(crate) fn show(ui: &mut Ui, room: Room<'_>, body: Rect, is_held: bool) {
    let Room { loader, list, scrub, is_strip_new, game } = room;
    let chosen = loader.chosen.get(game);
    let shown = backdrop::source(&loader.clips, game, chosen);
    let frame = chosen.and_then(|chosen| Some((chosen.clip?, chosen.at)));
    let mut top = body.top();
    for source in Source::offered(game) {
        let rect =
            egui::Rect::from_min_size(pos2(body.left(), top), vec2(COLUMN.min(body.width()), ROW));
        top += ROW + ROW_GAP;
        let response = source_row(ui, rect, (*source, game), *source == shown);
        if !response.clicked() {
            continue;
        }
        match source {
            Source::Default => loader.chosen.set(game, Choice::Default),
            Source::Scene => loader.chosen.set(game, Choice::Scene),
            Source::Frame if shown == Source::Frame => {}
            Source::Frame => {
                *list = Some(ClipList { filter: game.cloned(), anchor: rect });
            }
        }
    }
    let Some((id, kept)) = frame.filter(|_| shown == Source::Frame) else {
        *scrub = None;
        return;
    };
    let Some(clip) = loader.clip(id).cloned() else { return };
    let right =
        Rect::from_min_max(pos2(body.left() + COLUMN + tokens::SPACE_XL, body.top()), body.max);
    let mut at = scrub.filter(|(of, _)| *of == id).map_or(kept, |(_, at)| at);
    let is_new = std::mem::take(is_strip_new);
    if let Some(button) = strip::show(ui, loader, (&clip, &mut at), right, is_new) {
        *list = Some(ClipList { filter: game.cloned(), anchor: button });
    }
    // The frame is kept when the pointer comes up (module doc).
    if is_held {
        *scrub = (at != kept).then_some((id, at));
    } else {
        *scrub = None;
        if at != kept {
            loader.chosen.set(game, Choice::Frame { clip: id, at });
        }
    }
}

/// One source's row at `rect`: its radio, its name and "default" for the scope's default.
fn source_row(
    ui: &Ui,
    rect: Rect,
    (source, game): (Source, Option<&GameId>),
    is_on: bool,
) -> egui::Response {
    let palette = theme::palette(ui.ctx());
    let name = source.name(game).get();
    let response = ui.interact(
        rect,
        Id::unique(("ui-settings backdrop source", source as u8)),
        Sense::click(),
    );
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, is_on, name));
    let fill = state_fill(ui, &response, palette.field);
    let edge = Stroke::new(1.0, if is_on { palette.inverse } else { palette.line_strong });
    ui.painter().rect(rect, tokens::RADIUS_CONTROL, fill, edge, StrokeKind::Inside);
    let centre = pos2(rect.left() + tokens::SPACE_M + RING, rect.center().y);
    let ink = if is_on { palette.text_primary } else { palette.text_secondary };
    ui.painter().circle_stroke(centre, RING, Stroke::new(1.5, ink));
    if is_on {
        ui.painter().circle_filled(centre, DOT, palette.text_primary);
    }
    let left = centre.x + RING + tokens::SPACE_S;
    let tag = (source == Source::Default).then(|| {
        text::line(ui, DEFAULT.get(), TypeRole::Small.font(), palette.text_secondary, f32::INFINITY)
    });
    let tag_width = tag.as_ref().map_or(0.0, |tag| tag.size().x + tokens::SPACE_M);
    let room = (rect.right() - tokens::SPACE_M - tag_width - left).max(0.0);
    let words = text::line(ui, name, TypeRole::Label.font(), palette.text_primary, room);
    ui.painter().galley(
        pos2(left, rect.center().y - words.size().y / 2.0),
        words,
        palette.text_primary,
    );
    if let Some(tag) = tag {
        let at = pos2(
            rect.right() - tokens::SPACE_M - tag.size().x,
            rect.center().y - tag.size().y / 2.0,
        );
        ui.painter().galley(at, tag, palette.text_secondary);
    }
    ui_widgets::focus::ring_inside(ui, &response, rect, tokens::RADIUS_CONTROL);
    response
}
