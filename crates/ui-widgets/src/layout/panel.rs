//! The bordered surfaces and the rows on them:
//!
//! - [`page_head`] ([`page_head_in`]): every page's 56 px head at the window's top (the library,
//!   Trim, Settings, the add-on pages, the overlay page), its controls in one row 20 in at the
//!   sides and 10 apart, each centred where the caption buttons centre, the 1 px line under it (the
//!   library's `header`). The head is the window's title bar: its row ends the gap before the
//!   caption buttons. A Settings page puts its title there ([`head_title`]).
//! - [`group_title`]: a group's 13/600 title in the secondary colour, 18 high and 4 in (`.grp h2`),
//!   its line at the block's top as the browser sets it, 8 above its card.
//! - [`card`]: the panel fill with the 1 px line and 10 px corners (`.card`), with an optional head
//!   row (`.ch`: the head fill, 12 px words in the secondary colour, the soft line under it); its
//!   rows are drawn through [`Rows`], which parts them by the soft line. Its steppers and dropdowns
//!   line up in one column ([`super::column`]).
//! - [`Rows::setting`]: a settings row (`.row`): at least 56 high, 16 in, the 14/500 label over an
//!   optional 12 px hint at the left, the controls at the right with a 12 px gap.
//! - [`message`]: a line about the rows above it under a card's rows, with its tone's icon and an
//!   optional fix.
//! - [`detail_row`]: the details panel's 32 px row, the name in the secondary colour at the left,
//!   the value at the right.
//!
//! The words of a row are one label node for screen readers (a details row's "Duration: 0:42");
//! the controls name themselves.

use egui::accesskit::Role;
use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Rect, Response, Sense, Stroke, Ui, UiBuilder,
    WidgetInfo, pos2, vec2,
};
use ui_theme::caption;
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, icons};

use super::{column, row};
use crate::controls::buttons::{Button, width_of};
use crate::controls::chips::Tone;

/// A card's corners (`border-radius: 10px`).
const CORNER: u8 = tokens::RADIUS_MEDIUM;
/// A card head's padding (`10px 16px`) and a row's (`8px 16px`).
const HEAD_PAD_Y: f32 = tokens::GAP_10;
pub const ROW_PAD_X: f32 = tokens::SPACE_L;
pub const ROW_PAD_Y: f32 = tokens::SPACE_S;
/// The gap between a row's label and its hint (`gap: 3px`) and before the controls (12).
pub const HINT_GAP: f32 = 3.0;
const CONTROL_GAP: f32 = tokens::SPACE_M;
/// A group title's height and inset, and its gap to the card (`.grp`: 8).
const GROUP_TITLE: f32 = 18.0;
pub const GROUP_INSET: f32 = tokens::SPACE_XS;
const GROUP_GAP: f32 = tokens::SPACE_S;

/// A page's head at `ui`'s cursor (module doc): `add` lays out its row of controls.
pub fn page_head<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), tokens::HEADER_HEIGHT), Sense::hover());
    page_head_in(ui, rect, add)
}

/// A page's head in `rect`, the band at the page's top [`tokens::HEADER_HEIGHT`] high: the line
/// under it, and `add` laying out the row of controls left to right, [`tokens::HEAD_PAD`] in at the
/// sides and [`tokens::HEAD_GAP`] apart, each centred on the middle above the line, which is where
/// the window's caption buttons centre. The row ends the gap before the caption buttons where the
/// window has them. Every page head is this one: the library, Trim, Settings, the add-on pages and
/// the overlay page.
pub fn page_head_in<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let palette = theme::palette(ui.ctx());
    let line = Stroke::new(1.0, palette.line);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, line);
    let inner = head_row(ui.ctx(), rect);
    let mut child =
        ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)));
    child.spacing_mut().item_spacing.x = tokens::HEAD_GAP;
    add(&mut child)
}

/// The row of a page head in its band `rect` (see [`page_head_in`]): inside the side padding, above
/// the line, ending the gap before the caption buttons. The head is `box-sizing: border-box` with
/// `border-bottom: 1px`, so its parts centre on the 55 px above the line.
pub fn head_row(ctx: &egui::Context, rect: Rect) -> Rect {
    let inner = Rect::from_min_max(
        pos2(rect.left() + tokens::HEAD_PAD, rect.top()),
        pos2(rect.right() - tokens::HEAD_PAD, rect.bottom() - 1.0),
    );
    caption::keep_clear(ctx, inner, tokens::HEAD_GAP)
}

/// A page's title in its head's row (22/700), cut with an ellipsis and the whole as its tooltip
/// where the row leaves it less room; a heading for screen readers.
pub fn head_title(ui: &mut Ui, words: &str) -> Response {
    let palette = theme::palette(ui.ctx());
    let room = ui.available_width().max(0.0);
    let galley = text::line(ui, words, TypeRole::Title.font(), palette.text_primary, room);
    let is_cut = galley.elided;
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, words));
    ui.painter().galley(rect.min, galley, palette.text_primary);
    if is_cut { response.on_hover_text(words) } else { response }
}

/// A message under a card's rows (the core pages' and the add-on pages' one way to say a line about
/// the rows above): the tone's icon and its words in the tone's ink, wrapped to the card, 16 in,
/// with the button of its fix at the right when it has one; true when the user pressed the fix.
pub fn message(ui: &mut Ui, words: &str, tone: Tone, fix: Option<&str>) -> bool {
    message_named(ui, words, tone, fix.map(|label| (label, None)))
}

/// [`message`] whose fix can have an accessible name of its own, for a card where two lines have
/// the same button ("Open" named "Open Network share").
pub fn message_named(
    ui: &mut Ui,
    words: &str,
    tone: Tone,
    fix: Option<(&str, Option<&str>)>,
) -> bool {
    let palette = theme::palette(ui.ctx());
    let (color, icon) = match tone {
        Tone::Warning => (palette.warning, icons::WARNING),
        Tone::Error => (palette.error, icons::WARNING_CIRCLE),
        Tone::Success => (palette.success, icons::CHECK_CIRCLE),
        Tone::Accent => (palette.accent, icons::INFO),
        Tone::Neutral | Tone::Marker(_) => (palette.text_secondary, icons::INFO),
    };
    let width = ui.available_width();
    let (body, fix_width) = message_body(ui, width, (words, color), fix.map(|(label, _)| label));
    let text_left = MESSAGE_TEXT;
    let line = body.size().y.max(tokens::ROW_CONTROL);
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, line + 2.0 * ROW_PAD_Y), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    let middle = rect.top() + ROW_PAD_Y + line / 2.0;
    let center = pos2(rect.left() + ROW_PAD_X + tokens::ICON / 2.0, middle);
    crate::glyph::paint(ui, icon, center, tokens::ICON, color);
    let at = pos2(rect.left() + text_left, middle - body.size().y / 2.0);
    ui.painter().galley(at, body, color);
    let Some((label, name)) = fix else { return false };
    let slot = Rect::from_min_max(
        pos2(rect.right() - ROW_PAD_X - fix_width, rect.top() + ROW_PAD_Y),
        pos2(rect.right() - ROW_PAD_X, rect.bottom() - ROW_PAD_Y),
    );
    let mut child =
        ui.new_child(UiBuilder::new().max_rect(slot).layout(Layout::right_to_left(Align::Center)));
    Button::secondary(label).named(name.unwrap_or(label)).show(&mut child).clicked()
}

/// Where a [`message`]'s words begin.
const MESSAGE_TEXT: f32 = ROW_PAD_X + tokens::ICON + tokens::SPACE_S;

/// The words of a [`message`] in `width`, and the room its fix takes.
fn message_body(
    ui: &Ui,
    width: f32,
    (words, color): (&str, Color32),
    fix: Option<&str>,
) -> (Line, f32) {
    let fix_width = fix.map_or(0.0, |label| width_of(ui, label, false) + CONTROL_GAP);
    let room = (width - MESSAGE_TEXT - ROW_PAD_X - fix_width).max(1.0);
    let room = (room, usize::MAX, Align::LEFT);
    (text::wrapped(ui, words, (TypeRole::Body.font(), color), room), fix_width)
}

/// The height of a [`message`] in `width` with the button `fix`.
pub fn message_height(ui: &Ui, width: f32, words: &str, fix: Option<&str>) -> f32 {
    let (body, _) = message_body(ui, width, (words, Color32::PLACEHOLDER), fix);
    body.size().y.max(tokens::ROW_CONTROL) + 2.0 * ROW_PAD_Y
}

/// A group's title (module doc), with the gap to its card below it.
pub fn group_title(ui: &mut Ui, title: &str) -> Response {
    let palette = theme::palette(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), GROUP_TITLE + GROUP_GAP), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, title));
    let room = rect.width() - 2.0 * GROUP_INSET;
    let galley =
        text::line(ui, title, TypeRole::Group.font(), palette.text_secondary, room.max(0.0));
    // The line box stands at the top of the 18 px block (`line-height: normal`), not centred.
    let at = pos2(rect.left() + GROUP_INSET, rect.top());
    ui.painter().galley(at, galley, palette.text_secondary);
    response
}

/// The rows of one [`card`]: each after the first gets the soft line above it.
pub struct Rows {
    is_first: bool,
}

/// A card as wide as `ui` allows, with `head` as its head row; `add` draws its rows.
pub fn card<R>(ui: &mut Ui, head: Option<&str>, add: impl FnOnce(&mut Ui, &mut Rows) -> R) -> R {
    let palette = theme::palette(ui.ctx());
    let column = column::open(ui.ctx(), ui.next_auto_id().with("card column"));
    let answer = Frame::new()
        .fill(palette.panel)
        .stroke(Stroke::new(1.0, palette.line))
        .corner_radius(CORNER)
        .inner_margin(1)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut rows = Rows { is_first: true };
            if let Some(head) = head {
                card_head(ui, head, &palette);
                rows.is_first = false;
            }
            add(ui, &mut rows)
        })
        .inner;
    column.close(ui.ctx());
    answer
}

/// The card's head (`.ch`): its padding around one line of `line-height: normal`, and the soft
/// line under it.
fn card_head(ui: &mut Ui, head: &str, palette: &Palette) {
    let font = TypeRole::Small.font();
    let height = 2.0 * HEAD_PAD_Y + text::normal_line_height(ui.ctx(), &font) + 1.0;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, head));
    let corners = CornerRadius { nw: CORNER - 1, ne: CORNER - 1, sw: 0, se: 0 };
    ui.painter().rect_filled(rect, corners, palette.panel_head);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, palette.line_soft));
    let room = rect.width() - 2.0 * ROW_PAD_X;
    let galley = text::line(ui, head, font, palette.text_secondary, room.max(0.0));
    let at = pos2(rect.left() + ROW_PAD_X, rect.top() + HEAD_PAD_Y);
    ui.painter().galley(at, galley, palette.text_secondary);
}

impl Rows {
    /// A settings row named `label` with an optional `hint` under it; `controls` lays out the
    /// controls from the right end leftwards. Words that are cut are the row's tooltip.
    pub fn setting<R>(
        &mut self,
        ui: &mut Ui,
        words: (&str, Option<&str>),
        controls: impl FnOnce(&mut Ui) -> R,
    ) -> R {
        self.setting_in(ui, (tokens::SETTINGS_ROW, 1, false), words, controls)
    }

    /// [`Self::setting`] in a row `height` high ([`setting_height`]), for words and controls of any
    /// length and size: a hint that goes on in the next line, a control higher than one line. A
    /// value of a game's own (`is_own`) wears the accent dot before its label.
    pub fn setting_of<R>(
        &mut self,
        ui: &mut Ui,
        (height, is_own): (f32, bool),
        words: (&str, Option<&str>),
        controls: impl FnOnce(&mut Ui) -> R,
    ) -> R {
        self.setting_in(ui, (height, usize::MAX, is_own), words, controls)
    }

    fn setting_in<R>(
        &mut self,
        ui: &mut Ui,
        (height, lines, is_own): (f32, usize, bool),
        (label, hint): (&str, Option<&str>),
        controls: impl FnOnce(&mut Ui) -> R,
    ) -> R {
        let palette = theme::palette(ui.ctx());
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let has_line = self.line_above(ui, rect);
        let inner = row_inner(rect, has_line);
        let mut child = ui.new_child(
            UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)),
        );
        child.spacing_mut().item_spacing.x = CONTROL_GAP;
        let answer = controls(&mut child);
        let used = child.min_rect().width();
        let room = (inner.width() - used - CONTROL_GAP).max(0.0);
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, label));
        if let Some(hint) = hint {
            ui.ctx().accesskit_node_builder(response.id, |node| node.set_description(hint));
        }
        let at = (inner.left(), inner.center().y);
        let (top, is_cut) = paint_label(ui, at, (label, hint), (room, lines), &palette);
        if is_own {
            let line = TypeRole::Label.line_height();
            let dot = pos2(inner.left() - ROW_PAD_X / 2.0, top + line / 2.0);
            ui.painter().circle_filled(dot, tokens::STATUS_DOT / 2.0, palette.accent);
        }
        if is_cut {
            response
                .on_hover_text(hint.map_or(label.to_owned(), |hint| format!("{label}\n{hint}")));
        }
        answer
    }

    /// A row `height` high that the caller fills, or with 0 the soft line alone, above what the
    /// caller draws under it. Its rect, and whether the soft line stands above it.
    pub fn part(&mut self, ui: &mut Ui, height: f32) -> (Rect, bool) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let has_line = self.line_above(ui, rect);
        (rect, has_line)
    }

    /// A row that is a button as a whole, `height` high, at the card's top or bottom (`ends`), with
    /// the plate and the focus ring of one; the caller draws inside it ([`row_inner`]) and names it.
    /// Its rect, whether the soft line stands above it, and the click.
    pub fn clickable(
        &mut self,
        ui: &mut Ui,
        height: f32,
        (is_top, is_bottom): (bool, bool),
    ) -> (Rect, bool, Response) {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let corner = |is_end: bool| if is_end { CORNER - 1 } else { 0 };
        let (top, bottom) = (corner(is_top), corner(is_bottom));
        let corners = CornerRadius { nw: top, ne: top, sw: bottom, se: bottom };
        let fill = row::state_fill(ui, &response, Color32::TRANSPARENT);
        ui.painter().rect_filled(rect, corners, fill);
        let has_line = self.line_above(ui, rect);
        crate::focus::ring_control(ui, &response, rect.shrink(tokens::SPACE_XS));
        (rect, has_line, response)
    }

    /// Draws the soft line at the top of the row `rect` unless it is the card's first; whether it
    /// did.
    fn line_above(&mut self, ui: &Ui, rect: Rect) -> bool {
        let has_line = !std::mem::replace(&mut self.is_first, false);
        if has_line {
            let line = Stroke::new(1.0, theme::palette(ui.ctx()).line_soft);
            ui.painter().hline(rect.x_range(), rect.top() + 0.5, line);
        }
        has_line
    }
}

/// The room inside a card row's `rect` for its words and controls: 16 in at the sides, 8 above and
/// below, and, under the soft line above it (`has_line`), from below that line. A `.row` is
/// `box-sizing: border-box` with `border-top: 1px`, so the line takes a pixel of the row's own
/// height and the row's middle sits half a pixel lower than in the first row; the browser rounds
/// what centres there (a 32 px control: 3.5) down the page, as egui's pixel rounding of the shapes
/// does.
pub fn row_inner(rect: Rect, has_line: bool) -> Rect {
    let line = if has_line { 1.0 } else { 0.0 };
    Rect::from_min_max(
        pos2(rect.left() + ROW_PAD_X, rect.top() + line + ROW_PAD_Y),
        pos2(rect.right() - ROW_PAD_X, rect.bottom() - ROW_PAD_Y),
    )
}

/// The height a settings row `width` wide takes for its words beside controls `controls` large: the
/// row's own, or more for a hint of several lines or a higher control.
pub fn setting_height(
    ui: &Ui,
    width: f32,
    words: (&str, Option<&str>),
    controls: egui::Vec2,
) -> f32 {
    let palette = theme::palette(ui.ctx());
    let room = (width - 2.0 * ROW_PAD_X - controls.x - CONTROL_GAP).max(1.0);
    let (title, hint) = label_lines(ui, words, (room, usize::MAX), &palette);
    let words = title.size().y + hint.map_or(0.0, |hint| HINT_GAP + hint.size().y);
    let content = words.max(controls.y) + 1.0 + 2.0 * ROW_PAD_Y;
    content.ceil().max(tokens::SETTINGS_ROW)
}

type Line = std::sync::Arc<egui::Galley>;

/// A row's label and its hint, each on at most `lines` lines.
fn label_lines(
    ui: &Ui,
    (label, hint): (&str, Option<&str>),
    (room, lines): (f32, usize),
    palette: &Palette,
) -> (Line, Option<Line>) {
    let of = |words: &str, role: TypeRole, ink: Color32| match lines {
        1 => text::line(ui, words, role.font(), ink, room),
        _ => text::wrapped(ui, words, (role.font(), ink), (room, lines, Align::LEFT)),
    };
    let title = of(label, TypeRole::Label, palette.text_primary);
    (title, hint.map(|hint| of(hint, TypeRole::Small, palette.text_secondary)))
}

/// Draws a row's words; their top, and whether one is cut.
fn paint_label(
    ui: &Ui,
    (left, middle): (f32, f32),
    words: (&str, Option<&str>),
    room: (f32, usize),
    palette: &Palette,
) -> (f32, bool) {
    let (title, hint) = label_lines(ui, words, room, palette);
    let height = title.size().y + hint.as_ref().map_or(0.0, |hint| HINT_GAP + hint.size().y);
    let top = middle - height / 2.0;
    let below = top + title.size().y + HINT_GAP;
    let title_cut = title.elided;
    ui.painter().galley(pos2(left, top), title, palette.text_primary);
    let is_cut = title_cut || hint.as_ref().is_some_and(|hint| hint.elided);
    if let Some(hint) = hint {
        ui.painter().galley(pos2(left, below), hint, palette.text_secondary);
    }
    (top, is_cut)
}

/// A details row: `name` at the left, `value` at the right, 32 high.
pub fn detail_row(ui: &mut Ui, name: &str, value: &str) -> Response {
    let palette = theme::palette(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), tokens::DETAIL_ROW), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{name}: {value}")));
    let font = TypeRole::Body.font();
    let half = (rect.width() - CONTROL_GAP) / 2.0;
    let name = text::line(ui, name, font.clone(), palette.text_secondary, half.max(0.0));
    let value = text::line(
        ui,
        value,
        font,
        palette.text_primary,
        (rect.width() - CONTROL_GAP - name.size().x).max(0.0),
    );
    let y = rect.center().y - name.size().y / 2.0;
    ui.painter().galley(pos2(rect.left(), y), name, palette.text_secondary);
    let right = rect.right() - value.size().x;
    ui.painter().galley(pos2(right, y), value, palette.text_primary);
    response
}

#[cfg(test)]
mod tests {
    use egui::vec2;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::{card, group_title, page_head};
    use crate::controls::toggles;

    #[test]
    fn a_card_stacks_its_head_and_rows_with_the_controls_at_the_right() {
        let mut harness = Harness::builder()
            .with_size(vec2(600.0, 400.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(|ui| {
                page_head(ui, |ui| ui.label("Backspin"));
                group_title(ui, "Capture");
                card(ui, Some("Replay buffer"), |ui, rows| {
                    let mut on = true;
                    rows.setting(ui, ("Keep the last", Some("Seconds kept in memory")), |ui| {
                        toggles::switch(ui, &mut on, "Replay buffer on");
                    });
                    rows.setting(ui, ("Record the cursor", None), |ui| {
                        toggles::switch(ui, &mut on, "Cursor on");
                    });
                });
            });
        harness.run();
        let first = harness.get_by_label("Keep the last").rect();
        let second = harness.get_by_label("Record the cursor").rect();
        assert_eq!(second.top(), first.bottom(), "the rows stack without a gap");
        let switch = harness.get_by_label("Replay buffer on").rect();
        let right_pad = first.right() - switch.right();
        assert!((right_pad - 16.0).abs() < 0.5, "the control ends 16 in: {right_pad}");
        assert!(harness.get_by_label("Replay buffer").rect().bottom() <= first.top());
    }
}
