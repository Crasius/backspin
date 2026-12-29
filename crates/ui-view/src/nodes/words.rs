//! What a view says and shows without a control: texts, icons, pictures and chips.

use std::sync::Arc;

use backspin_contract::view::{Icon, Picture, Tone};
use bsp_view::look::initials;
use bsp_view::{Color, Measured, Said, Size, Words};
use egui::accesskit::Role;
use egui::epaint::RectShape;
use egui::{Align, Color32, Galley, Pos2, Rect, Response, Ui, Vec2, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{Palette, motion};
use ui_widgets::controls::chips;
use ui_widgets::markers::{self, Mark};

use crate::look;
use crate::painter::Hand;
use crate::parts::Shown;
use crate::stage::{eid, rect, role};

fn galley(
    ui: &Ui,
    palette: &Palette,
    words: &Words<'_>,
    (width, align): (f32, Align),
) -> (Arc<Galley>, Color32) {
    let (font, ink) = (look::font(words), look::color(words.color, palette));
    let galley = if words.is_one_line {
        text::line(ui, words.text, font, ink, width)
    } else {
        text::wrapped(ui, words.text, (font, ink), (width, usize::MAX, align))
    };
    (galley, ink)
}

pub(crate) fn measure(ui: &Ui, palette: &Palette, words: &Words<'_>, width: f32) -> Measured {
    let (galley, _) = galley(ui, palette, words, (width, Align::LEFT));
    let size = Size::new(galley.size().x, galley.size().y);
    Measured { size, baseline: text::baseline(&galley), lines: galley.rows.len() }
}

/// Paints `words` where the core puts them in `room`, and tells a screen reader, unless somebody
/// else did.
pub(crate) fn paint(
    ui: &Ui,
    palette: &Palette,
    words: &Words<'_>,
    (room, is_centred, said): (bsp_view::Rect, bool, Said),
) {
    let align = if is_centred { Align::Center } else { Align::LEFT };
    let (galley, ink) = galley(ui, palette, words, (room.width(), align));
    let response = match said {
        Said::As(own) => Some(name(ui, rect(room), role(own), words.text)),
        Said::By(id) => ui.ctx().read_response(eid(id)).filter(|_| galley.elided),
        Said::Not => None,
    };
    if galley.elided
        && let Some(response) = response
    {
        response.on_hover_text(words.text);
    }
    if ui.is_rect_visible(rect(room)) {
        let size = Size::new(galley.size().x, galley.size().y);
        let own = bsp_view::look::words_at(room, size, is_centred);
        // egui lays a centred text of several lines out around its own middle.
        let is_around = is_centred && !words.is_one_line;
        let left = if is_around { room.center().x } else { own.x };
        ui.painter().galley(pos2(left, own.y), galley, ink);
    }
}

/// Paints one of the app's icons, or the sign of a clip's moment.
pub(crate) fn icon(
    ui: &Ui,
    palette: &Palette,
    (icon, may_be_sign): (&Icon, bool),
    (at, side): (Pos2, f32),
    color: Color,
) {
    let ink = look::color(color, palette);
    if let Some(mark) = Mark::of_icon(&icon.0).filter(|_| may_be_sign) {
        let is_toned = matches!(color, Color::Tone(_));
        let ink = if is_toned { ink } else { markers::color(mark, palette) };
        markers::paint(ui.painter(), at, side, mark, ink);
    } else {
        ui_widgets::glyph::paint(ui, look::icon(icon), at, side, ink);
    }
}

/// Names `rect` for screen readers.
pub(crate) fn name(ui: &Ui, rect: Rect, role: Role, words: &str) -> Response {
    let response = ui.interact(rect, ui.scope_id().with("name"), egui::Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(role, ui.is_enabled(), words));
    response
}

pub(crate) fn chip<'a>(text: &'a str, icon: Option<&Icon>, tone: Tone) -> chips::Word<'a> {
    chips::Word { text, icon: icon.map(look::icon), tone: look::chip_tone(tone) }
}

/// A picture of the add-on or the app, cut to its rect.
pub(crate) fn picture(
    hand: &mut Hand<'_, '_>,
    ui: &Ui,
    picture: &Picture,
    (rect, radius): (Rect, u8),
    name: &str,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let shown = match picture {
        Picture::Letters(_) => Shown::Missing,
        _ => hand.painter.pictures.picture(ui.ctx(), &hand.added.addon, picture, rect.size()),
    };
    paint_picture(ui, (rect, radius), shown, name, &hand.palette);
}

/// Paints a picture cut to its rect. While it is on its way its place is a quiet surface, into which
/// it fades; where there is none, the first letters of its name stand.
fn paint_picture(ui: &Ui, (rect, radius): (Rect, u8), shown: Shown, name: &str, palette: &Palette) {
    let id = ui.scope_id().with("picture shown");
    let is_ready = matches!(shown, Shown::Ready(..));
    let strength = motion::fade(ui.ctx(), id, is_ready, motion::FAST);
    if strength < 1.0 || !is_ready {
        ui.painter().rect_filled(rect, radius, palette.raise);
    }
    match shown {
        Shown::Ready(texture, size) => {
            let tint = Color32::WHITE.gamma_multiply(strength);
            let shape =
                RectShape::filled(rect, radius, tint).with_texture(texture, cut(size, rect));
            ui.painter().add(shape);
        }
        Shown::Loading => {}
        Shown::Missing => {
            let letters = initials(name);
            let role =
                if rect.height() < tokens::ROW_CONTROL { TypeRole::Key } else { TypeRole::Chip };
            let ink = palette.text_secondary;
            let galley = text::line(ui, &letters, role.font(), ink, rect.width());
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink);
        }
    }
}

/// The part of a picture `size` large that fills `rect` without stretching it.
fn cut(size: Vec2, rect: Rect) -> Rect {
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if size.x <= 0.0 || size.y <= 0.0 {
        return whole;
    }
    let (own, wanted) = (size.x / size.y, rect.width() / rect.height());
    let part = if own > wanted { vec2(wanted / own, 1.0) } else { vec2(1.0, own / wanted) };
    Rect::from_center_size(whole.center(), part)
}
