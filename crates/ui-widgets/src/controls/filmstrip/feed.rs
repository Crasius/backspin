//! The kill feed under a preview's words, as a game shows it: one row a kill with who did it, the
//! moment's marker and whom it hit with their name, and small at the right who helped.

use bsp_i18n::t;
use egui::{Align2, Rect, TextureHandle, Ui, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::Palette;
use ui_theme::theme::tokens::{self, TypeRole};

use crate::markers::{self, Mark};

/// A row's height, a face's side, a helper's side and the marker's size (our own numbers).
const ROW: f32 = 32.0;
const FACE: f32 = 28.0;
const HELPER: f32 = 18.0;
const MARK: f32 = 12.0;
/// The most helpers a row shows: a team without the one who killed.
const HELPERS: usize = 4;

/// Someone in a kill.
#[derive(Clone, Default)]
pub struct Fighter {
    /// Without one the name's first letter stands in its place.
    pub picture: Option<TextureHandle>,
    pub name: String,
}

/// One kill.
#[derive(Clone, Default)]
pub struct Kill {
    /// `None` when no player did it.
    pub killer: Option<Fighter>,
    pub victim: Fighter,
    pub assists: Vec<Fighter>,
}

/// The kills of the moment a preview names, and its marker.
#[derive(Clone, Copy)]
pub struct Feed<'a> {
    pub mark: Mark,
    pub kills: &'a [&'a Kill],
}

impl Feed<'_> {
    pub const NONE: Self = Self { mark: Mark::Diamond, kills: &[] };

    /// How much taller the preview is with it.
    pub(super) fn height(&self) -> f32 {
        if self.kills.is_empty() {
            return 0.0;
        }
        tokens::SPACE_XS + ROW * f32::from(u8::try_from(self.kills.len()).unwrap_or(u8::MAX))
    }

    /// What a screen reader says of it: "Twitch killed Ashe, Twitch killed Jinx".
    pub(super) fn said(&self) -> String {
        let line = |kill: &&Kill| match &kill.killer {
            Some(killer) => {
                t!("feed.killed", killer = &killer.name, victim = &kill.victim.name)
            }
            None => t!("feed.died", victim = &kill.victim.name),
        };
        self.kills.iter().map(line).collect::<Vec<_>>().join(", ")
    }

    /// Paints the rows at the foot of `rect`.
    pub(super) fn paint(&self, ui: &Ui, rect: Rect, palette: &Palette) {
        let mut top = rect.top() + self.height().min(tokens::SPACE_XS);
        for kill in self.kills {
            let row = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), ROW));
            self.row(ui, row, kill, palette);
            top += ROW;
        }
    }

    fn row(&self, ui: &Ui, row: Rect, kill: &Kill, palette: &Palette) {
        let gap = tokens::SPACE_S;
        let square = |left: f32, side: f32| {
            Rect::from_min_size(pos2(left, row.center().y - side / 2.0), vec2(side, side))
        };
        let mut left = row.left();
        if let Some(killer) = &kill.killer {
            face(ui, square(left, FACE), killer, palette);
            left += FACE + gap;
        }
        let ink = markers::color(self.mark, palette);
        markers::paint(ui.painter(), pos2(left + MARK / 2.0, row.center().y), MARK, self.mark, ink);
        left += MARK + gap;
        face(ui, square(left, FACE), &kill.victim, palette);
        left += FACE + gap;
        let mut right = row.right();
        for helper in kill.assists.iter().take(HELPERS) {
            right -= HELPER;
            face(ui, square(right, HELPER), helper, palette);
            right -= tokens::SPACE_XS / 2.0;
        }
        let room = (right - gap - left).max(0.0);
        let font = TypeRole::Small.font();
        let name = text::line(ui, &kill.victim.name, font, palette.text_primary, room);
        let at = pos2(left, row.center().y - name.size().y / 2.0);
        ui.painter().galley(at, name, palette.text_primary);
    }
}

fn face(ui: &Ui, rect: Rect, fighter: &Fighter, palette: &Palette) {
    if let Some(picture) = &fighter.picture {
        egui::Image::new(picture).corner_radius(tokens::RADIUS_TILE).paint_at(ui, rect);
        return;
    }
    ui.painter().rect_filled(rect, tokens::RADIUS_TILE, palette.field);
    let letter = fighter.name.chars().next().unwrap_or('?');
    let (font, ink) = (TypeRole::Small.font(), palette.text_secondary);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, letter, font, ink);
}
