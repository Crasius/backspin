//! What a view says and shows without a control: texts, icons, pictures and chips.
//!
//! Words that are set as the app sets its own go the app's way ([`text::line`], [`text::wrapped`]).
//! What an add-on sets itself, a size, a weight, pieces that look their own way, is one egui layout
//! of several sections ([`text::pieces`]).

use std::sync::Arc;

use backspin_contract::view::{Align as Stands, Icon, Letters as Set, Picture, Tone, WordLine};
use bsp_view::look::{PIECE_GAP, PIECE_ICON, PIECE_PAD, initials};
use bsp_view::{Color, Measured, Piece, Said, Size, Words};
use egui::accesskit::Role;
use egui::epaint::RectShape;
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::text_selection::LabelSelectionState;
use egui::{
    Align, Color32, FontId, Galley, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2, WidgetInfo,
    pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{Palette, motion};
use ui_widgets::controls::chips;
use ui_widgets::elide;
use ui_widgets::markers::{self, Mark};

use crate::look;
use crate::painter::Hand;
use crate::parts::Shown;
use crate::stage::{area, eid, rect, role};

/// Stands for a piece without words, so that it has a place in its line.
const NOTHING: &str = "\u{200b}";
/// The width of a line under words or through them.
const LINE: f32 = 1.0;

/// Words laid out, and what they take beyond their letters.
struct Laid {
    galley: Arc<Galley>,
    ink: Color32,
    /// After the last letter: its ground, and the room it keeps for longer words.
    after: f32,
    kept: f32,
}

impl Laid {
    fn size(&self) -> Vec2 {
        self.galley.size() + vec2(self.after, 0.0)
    }
}

/// Where the lines of `words` stand.
fn align(words: &Words<'_>, is_centred: bool) -> Align {
    match words.set.stands {
        Some(Stands::Center) => Align::Center,
        Some(Stands::End) => Align::RIGHT,
        Some(Stands::Start) => Align::LEFT,
        _ if is_centred => Align::Center,
        _ => Align::LEFT,
    }
}

fn laid(ui: &Ui, palette: &Palette, words: &Words<'_>, (width, align): (f32, Align)) -> Laid {
    let ink = look::color(words.color, palette);
    let is_the_apps = words.pieces.is_empty()
        && Set { most_lines: None, stands: None, can_be_marked: None, ..words.set }
            == Set::default();
    let rows = words.set.most_lines.map_or(usize::MAX, |own| usize::from(own.max(1)));
    if is_the_apps {
        let font = look::font(words);
        let galley = if words.is_one_line {
            text::line(ui, words.text, font, ink, width)
        } else {
            text::wrapped(ui, words.text, (font, ink), (width, rows, align))
        };
        return Laid { galley, ink, after: 0.0, kept: 0.0 };
    }
    let mut job = LayoutJob { break_on_newline: !words.is_one_line, ..LayoutJob::default() };
    let (mut after, mut kept) = (0.0, 0.0);
    let whole = Piece {
        text: words.text.into(),
        icon: None,
        color: words.color,
        fill: None,
        set: Set::default(),
        line: None,
        widest: String::new(),
    };
    let pieces = if words.pieces.is_empty() { std::slice::from_ref(&whole) } else { words.pieces };
    for piece in pieces {
        let font = font(ui, words, piece);
        let (before, rest, own) = beside(ui, piece, &font);
        let format = format(piece, font, look::color(piece.color, palette), &words.set);
        job.append(text_of(piece), after + before, format);
        (after, kept) = (rest + own, own);
    }
    job.wrap = if words.is_one_line {
        TextWrapping::truncate_at_width((width - after).max(0.0))
    } else {
        TextWrapping { max_width: (width - after).max(0.0), max_rows: rows, ..Default::default() }
    };
    if words.is_one_line && !width.is_finite() {
        job.wrap = TextWrapping::no_max_width();
    }
    job.halign = if words.is_one_line { Align::LEFT } else { align };
    Laid { galley: text::pieces(ui, job), ink, after, kept }
}

fn font(ui: &Ui, words: &Words<'_>, piece: &Piece<'_>) -> FontId {
    let mut set = words.set;
    set.lay(piece.set);
    look::font_as(ui.ctx(), words, &set)
}

fn text_of<'p>(piece: &'p Piece<'_>) -> &'p str {
    if piece.text.is_empty() { NOTHING } else { &piece.text }
}

/// The room before a piece, after it, and what it keeps there for longer words.
fn beside(ui: &Ui, piece: &Piece<'_>, font: &FontId) -> (f32, f32, f32) {
    let pad = if piece.fill.is_some() { PIECE_PAD } else { 0.0 };
    let icon = piece.icon.map_or(0.0, |_| font.size * PIECE_ICON + PIECE_GAP);
    let rest = if piece.widest.is_empty() {
        0.0
    } else {
        let wide = |own: &str| elide::width(ui, own, font.clone());
        (wide(&piece.widest) - wide(&piece.text)).max(0.0)
    };
    (pad + icon, pad, rest)
}

fn format(piece: &Piece<'_>, font: FontId, ink: Color32, set: &Set) -> TextFormat {
    let mut own = *set;
    own.lay(piece.set);
    let line =
        |asked| if piece.line == Some(asked) { Stroke::new(LINE, ink) } else { Stroke::NONE };
    TextFormat {
        extra_letter_spacing: own.spacing.unwrap_or_default() * font.size,
        italics: own.is_slanted.unwrap_or_default(),
        underline: line(WordLine::Under),
        strikethrough: line(WordLine::Through),
        ..text::top_aligned(font, ink)
    }
}

pub(crate) fn measure(ui: &Ui, palette: &Palette, words: &Words<'_>, width: f32) -> Measured {
    let laid = laid(ui, palette, words, (width, Align::LEFT));
    let size = Size::new(laid.size().x, laid.size().y);
    Measured { size, baseline: text::baseline(&laid.galley), lines: laid.galley.rows.len() }
}

/// Where the first row of laid out words begins in `room`, or the line they are laid out around.
fn placed(words: &Words<'_>, laid: &Laid, room: bsp_view::Rect, align: Align) -> Pos2 {
    // In the middle and at the end stands what is read, not the room it keeps.
    let size = Size::new(laid.size().x - laid.kept, laid.size().y);
    let own = bsp_view::look::words_at(room, size, align == Align::Center);
    // egui lays several lines out around their own middle, or their own end.
    let is_around = !words.is_one_line;
    let left = match align {
        Align::Center if is_around => room.center().x,
        Align::RIGHT if is_around => room.max.x,
        Align::RIGHT => room.max.x - size.x,
        _ => own.x,
    };
    pos2(left, own.y)
}

/// Where each piece of `words` stands in `room`, once for every line it is on.
pub(crate) fn pieces(
    ui: &Ui,
    palette: &Palette,
    words: &Words<'_>,
    (room, is_centred): (bsp_view::Rect, bool),
) -> Vec<(usize, bsp_view::Rect)> {
    let align = align(words, is_centred);
    let laid = laid(ui, palette, words, (room.width(), align));
    let from = placed(words, &laid, room, align);
    places(words, &laid.galley).map(|(at, own)| (at, area(own.translate(from.to_vec2())))).collect()
}

/// The pieces in a galley, where they stand in it.
fn places<'g>(words: &Words<'g>, galley: &'g Galley) -> impl Iterator<Item = (usize, Rect)> + 'g {
    let mut ends = Vec::with_capacity(words.pieces.len());
    let mut count = 0;
    for piece in words.pieces {
        count += text_of(piece).chars().count();
        ends.push(count);
    }
    let mut at = 0;
    galley.rows.iter().flat_map(move |placed| {
        let mut own: Vec<(usize, Rect)> = Vec::new();
        for glyph in &placed.row.glyphs {
            let piece = ends.partition_point(|end| *end <= at);
            at += 1;
            let left = placed.pos.x + glyph.pos.x;
            let top = placed.pos.y;
            let place = Rect::from_min_max(
                pos2(left, top),
                pos2(left + glyph.advance_width, top + placed.row.size.y),
            );
            match own.last_mut() {
                Some((before, room)) if *before == piece => *room = room.union(place),
                // The ellipsis of a line that was cut belongs to none.
                _ if piece < ends.len() => own.push((piece, place)),
                _ => {}
            }
        }
        at += usize::from(placed.ends_with_newline);
        own
    })
}

/// Paints `words` where the core puts them in `room`, and tells a screen reader, unless somebody
/// else did.
pub(crate) fn paint(
    ui: &Ui,
    palette: &Palette,
    words: &Words<'_>,
    (room, is_centred, said): (bsp_view::Rect, bool, Said),
) {
    let align = align(words, is_centred);
    let laid = laid(ui, palette, words, (room.width(), align));
    let says = || -> String {
        if words.pieces.is_empty() {
            return words.text.to_owned();
        }
        words.pieces.iter().map(|own| own.text.as_ref()).collect()
    };
    let can_be_marked = words.set.can_be_marked == Some(true);
    let response = match said {
        Said::As(own) => Some(name(ui, rect(room), role(own), &says())),
        Said::By(id) => ui.ctx().read_response(eid(id)).filter(|_| laid.galley.elided),
        Said::Not => None,
    };
    if laid.galley.elided
        && let Some(response) = response
    {
        response.on_hover_text(says());
    }
    if !ui.is_rect_visible(rect(room)) {
        return;
    }
    let at = placed(words, &laid, room, align);
    let has_more = words.pieces.iter().any(|own| own.fill.is_some() || own.icon.is_some());
    if has_more {
        beside_letters(ui, palette, words, &laid.galley, at);
    }
    if can_be_marked {
        let place = laid.galley.rect.translate(at.to_vec2());
        let response = ui.interact(place, ui.scope_id().with("marked"), Sense::click_and_drag());
        let (galley, ink) = (laid.galley, laid.ink);
        LabelSelectionState::label_text_selection(ui, &response, at, galley, ink, Stroke::NONE);
    } else {
        ui.painter().galley(at, laid.galley, laid.ink);
    }
}

/// The grounds of the pieces and the icons before them.
fn beside_letters(ui: &Ui, palette: &Palette, words: &Words<'_>, galley: &Galley, from: Pos2) {
    let mut before = None;
    for (at, place) in places(words, galley) {
        let Some(piece) = words.pieces.get(at) else { continue };
        let place = place.translate(from.to_vec2());
        // An icon stands before the first line of its piece.
        let icon = piece.icon.filter(|_| before != Some(at));
        before = Some(at);
        let side = font(ui, words, piece).size * PIECE_ICON;
        let room = if icon.is_some() { side + PIECE_GAP } else { 0.0 };
        if let Some(fill) = piece.fill {
            let mut ground = place.expand2(vec2(PIECE_PAD, 0.0));
            ground.min.x -= room;
            ui.painter().rect_filled(ground, tokens::RADIUS_TILE, look::rgba(fill));
        }
        if let Some(icon) = icon {
            let at = pos2(place.min.x - PIECE_GAP - side / 2.0, place.center().y);
            let ink = look::color(piece.color, palette);
            ui_widgets::glyph::paint(ui, look::icon(icon), at, side, ink);
        }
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
        let is_toned = matches!(color, Color::Tone(_) | Color::Own(_));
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
    (rect, corners): (Rect, egui::CornerRadius),
    name: &str,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let shown = match picture {
        Picture::Letters(_) => Shown::Missing,
        _ => hand.painter.pictures.picture(ui.ctx(), &hand.added.addon, picture, rect.size()),
    };
    paint_picture(ui, (rect, corners), shown, name, &hand.palette);
}

/// Paints a picture cut to its rect. While it is on its way its place is a quiet surface, into which
/// it fades; where there is none, the first letters of its name stand.
fn paint_picture(
    ui: &Ui,
    (rect, corners): (Rect, egui::CornerRadius),
    shown: Shown,
    name: &str,
    palette: &Palette,
) {
    let id = ui.scope_id().with("picture shown");
    let is_ready = matches!(shown, Shown::Ready(..));
    let strength = motion::fade(ui.ctx(), id, is_ready, motion::FAST);
    if strength < 1.0 || !is_ready {
        ui.painter().rect_filled(rect, corners, palette.raise);
    }
    match shown {
        Shown::Ready(texture, size) => {
            let tint = Color32::WHITE.gamma_multiply(strength);
            let shape =
                RectShape::filled(rect, corners, tint).with_texture(texture, cut(size, rect));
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
