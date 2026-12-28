//! A group (`.grp`: its 13/600 title, 8 above its card) and its card (`.card`): the panel fill
//! with the 1 px line and 10 px corners, an optional head (`.ch`: the head fill, the group's hint
//! in 12 px secondary words, the soft line under it), then its rows, each after the first under
//! the soft line.
//!
//! - **A row** ([`Card::row`], `.row`): at least 56 high on every page, 16 in; the 14/500 label
//!   over an optional 12 px hint at the left, cut with an ellipsis and the full words as the
//!   tooltip when the controls leave too little room (UT-02); the controls at the right end, 12
//!   apart. The label is one label node for screen readers that the controls name themselves by
//!   (`labelled_by`). A game's own value wears the accent dot in the row's left inset
//!   ([`Words::is_own`]), so the label stays where it is, and a note of what a change does takes
//!   the hint's place in its own ink ([`Ink`]). A row that cannot act now reads muted: its label in
//!   the hints' ink, its hint saying why ([`Words::is_muted`]). A row whose setting is explained
//!   has an info mark right after its label ([`Words::info`], `ui_widgets::controls::info`), so the
//!   controls and the hint keep their places.
//! - **The column** (`ui_widgets::layout::column`): the card's dropdowns share the widest one's
//!   width, so their left edges line up as their right edges do.
//! - **A message** ([`Card::message`]): a value the page refused, a failed save or a health issue
//!   of the control above, in its tone, with the button of its fix: the app's one message line
//!   (`ui_widgets::layout::panel::message`), which the add-on pages use too.
//!
//! The panel crate's card (`ui_widgets::layout::panel`) draws the same surface; this one adds the
//! 36 px head, the cut labels' tooltips and the messages.

use egui::accesskit::Role;
use egui::{
    Align, Color32, CornerRadius, Frame, Id, Layout, Pos2, Rect, Sense, Stroke, Ui, UiBuilder,
    Vec2, WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::{chips, info};
use ui_widgets::layout::{column, panel};

use crate::logic::fields::{FieldMessage, Tone};

const CORNER: u8 = tokens::RADIUS_MEDIUM;
const PAD_X: f32 = tokens::SPACE_L;
const HINT_GAP: f32 = 3.0;
const CONTROL_GAP: f32 = tokens::SPACE_M;
/// Between a label and its info mark, whose target has room of its own around the glyph. Ours.
const MARK_GAP: f32 = 2.0;
/// A card's head (`.ch`): 36 high with the line under it, on every page.
pub(crate) const HEAD: f32 = 36.0;

/// A card's state while its rows are drawn.
pub(crate) struct Card {
    is_first: bool,
}

/// The ink of a row's second line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ink {
    /// A hint: what the setting does.
    Hint,
    /// What a change did to the running game.
    Note,
    /// A change that waits for the user.
    Pending,
}

/// The words a row shows: its label, an optional hint, and the label's font (14/500 on the
/// settings pages, 14/400 in a game page's lists).
#[derive(Clone, Copy)]
pub(crate) struct Words<'a> {
    pub label: &'a str,
    pub hint: Option<&'a str>,
    /// What the setting does, in the words of the info mark after the label.
    pub info: Option<&'a str>,
    pub role: TypeRole,
    /// The hint's ink.
    pub ink: Ink,
    /// The row holds a game's own value: the accent dot stands before its label.
    pub is_own: bool,
    /// The row cannot act now (a target whose every source is off): its label reads in the
    /// hints' ink, and its hint says why.
    pub is_muted: bool,
    /// The height at the row's foot that a control under the words takes (a narrow targets
    /// card's streak condition): the words are centred in the room above it. 0 in a row
    /// whose controls stand beside the words.
    pub foot: f32,
}

impl<'a> Words<'a> {
    pub(crate) const fn new(label: &'a str, hint: Option<&'a str>) -> Self {
        Self {
            label,
            hint,
            info: None,
            role: TypeRole::Label,
            ink: Ink::Hint,
            is_own: false,
            is_muted: false,
            foot: 0.0,
        }
    }

    /// The same words with an info mark that says `info`.
    pub(crate) const fn about(self, info: &'a str) -> Self {
        Self { info: Some(info), ..self }
    }
}

/// A group: `title` over a card with `head`; `add` draws the rows. The rect of the title, and
/// what `add` returned.
pub(crate) fn group<R>(
    ui: &mut Ui,
    title: &str,
    head: Option<&str>,
    add: impl FnOnce(&mut Ui, &mut Card) -> R,
) -> (Rect, R) {
    let title = panel::group_title(ui, title).rect;
    let inner = card(ui, head, add);
    (title, inner)
}

/// A card alone (module doc).
pub(crate) fn card<R>(
    ui: &mut Ui,
    head: Option<&str>,
    add: impl FnOnce(&mut Ui, &mut Card) -> R,
) -> R {
    let palette = theme::palette(ui.ctx());
    Frame::new()
        .fill(palette.panel)
        .stroke(Stroke::new(1.0, palette.line))
        .corner_radius(CORNER)
        // egui counts the 1 px line in the frame's margin, so the rows start right inside it.
        .inner_margin(0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            inside(ui, head, add)
        })
        .inner
}

/// A card's head and rows in a frame of the caller's (a card's, a popover's).
pub(crate) fn inside<R>(
    ui: &mut Ui,
    head: Option<&str>,
    add: impl FnOnce(&mut Ui, &mut Card) -> R,
) -> R {
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let column = column::open(ui.ctx(), ui.next_auto_id().with("card column"));
    let mut card = Card { is_first: true };
    if let Some(head) = head {
        // The first row under a head has no line of its own (`.ch + .row`).
        card_head(ui, head);
    }
    let answer = add(ui, &mut card);
    column.close(ui.ctx());
    answer
}

fn card_head(ui: &mut Ui, head: &str) {
    let height = HEAD;
    let palette = theme::palette(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, head));
    let corners = CornerRadius { nw: CORNER - 1, ne: CORNER - 1, sw: 0, se: 0 };
    ui.painter().rect_filled(rect, corners, palette.panel_head);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, palette.line_soft));
    let room = (rect.width() - 2.0 * PAD_X).max(0.0);
    let galley = text::line(ui, head, TypeRole::Small.font(), palette.text_secondary, room);
    let is_cut = galley.elided;
    // The words sit in the middle of the head above its line.
    let middle = rect.top() + (height - 1.0) / 2.0;
    let at = pos2(rect.left() + PAD_X, middle - galley.size().y / 2.0);
    ui.painter().galley(at, galley, palette.text_secondary);
    if is_cut {
        response.on_hover_text(head);
    }
}

impl Card {
    /// A row of `words`, `height` high, with the soft line above it unless it is the first;
    /// `controls` lays out the controls from the right end leftwards and gets the label's id.
    pub(crate) fn row<R>(
        &mut self,
        ui: &mut Ui,
        words: Words<'_>,
        height: f32,
        controls: impl FnOnce(&mut Ui, Id) -> R,
    ) -> R {
        let palette = theme::palette(ui.ctx());
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let has_line = !std::mem::replace(&mut self.is_first, false);
        if has_line {
            let line = Stroke::new(1.0, palette.line_soft);
            ui.painter().hline(rect.x_range(), rect.top() + 0.5, line);
        }
        let inner = panel::row_inner(rect, has_line);
        let mut child = ui.new_child(
            UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)),
        );
        child.spacing_mut().item_spacing = vec2(CONTROL_GAP, 0.0);
        let answer = controls(&mut child, response.id);
        let used = child.min_rect().width();
        let room = (inner.width() - used - CONTROL_GAP).max(0.0);
        let label = words.label;
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, label));
        let middle = inner.center().y - words.foot / 2.0;
        let (cut, end) = paint_words(ui, (inner.left(), middle), words, (room, response.id));
        let mark = words.info.map(|says| {
            let at = Rect::from_center_size(
                pos2(end.x + MARK_GAP + info::TARGET / 2.0, end.y),
                Vec2::splat(info::TARGET),
            );
            info::mark(&mut ui.new_child(UiBuilder::new().max_rect(at)), label, says)
        });
        // The mark's own words stand under the pointer there.
        if let Some(full) = cut
            && !mark.is_some_and(|mark| mark.hovered())
        {
            response.on_hover_text(full);
        }
        answer
    }

    /// The message of the control above (module doc): the app's one message line
    /// (`ui_widgets::layout::panel::message`), the add-on pages' too; true when the user pressed
    /// its fix.
    pub(crate) fn message(&mut self, ui: &mut Ui, message: &FieldMessage) -> bool {
        let tone = match message.tone {
            Tone::Warning => chips::Tone::Warning,
            Tone::Error => chips::Tone::Error,
        };
        let fix = message.remedy.as_ref().map(|remedy| (remedy.label.as_str(), None));
        self.line(ui, &message.text, tone, fix)
    }

    /// A line of `words` about the control above in `tone`, with the button `fix` (its words and,
    /// where two lines of a card have the same button, its accessible name); true when the user
    /// pressed it.
    pub(crate) fn line(
        &mut self,
        ui: &mut Ui,
        words: &str,
        tone: chips::Tone,
        fix: Option<(&str, Option<&str>)>,
    ) -> bool {
        self.is_first = false;
        panel::message_named(ui, words, tone, fix)
    }
}

/// Paints a row's label over its hint, centred on `middle`, the hint a label node of its own
/// under the row's `id` (the label's node is the row's); the full label when it was cut, and where
/// the label's line ends.
fn paint_words(
    ui: &Ui,
    (left, middle): (f32, f32),
    words: Words<'_>,
    (room, id): (f32, Id),
) -> (Option<String>, Pos2) {
    let palette = theme::palette(ui.ctx());
    let label_ink = if words.is_muted { palette.text_secondary } else { palette.text_primary };
    let mark = if words.info.is_some() { MARK_GAP + info::TARGET } else { 0.0 };
    let title_room = (room - mark).max(0.0);
    let title = text::line(ui, words.label, words.role.font(), label_ink, title_room);
    let ink = match words.ink {
        Ink::Hint => palette.text_secondary,
        Ink::Note => palette.text_strong,
        Ink::Pending => palette.warning,
    };
    let hint = words.hint.map(|hint| text::line(ui, hint, TypeRole::Small.font(), ink, room));
    let height = title.size().y + hint.as_ref().map_or(0.0, |hint| HINT_GAP + hint.size().y);
    let top = middle - height / 2.0;
    let below = top + title.size().y + HINT_GAP;
    let cut = title.elided || hint.as_ref().is_some_and(|hint| hint.elided);
    let end = pos2(left + title.size().x, top + title.size().y / 2.0);
    if words.is_own {
        dot(ui, pos2(left - PAD_X / 2.0, top + title.size().y / 2.0), palette.accent);
    }
    ui.painter().galley(pos2(left, top), title, label_ink);
    if let (Some(galley), Some(words)) = (hint, words.hint) {
        let rect = Rect::from_min_size(pos2(left, below), galley.size());
        let response = ui.interact(rect, id.with("hint"), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
        ui.painter().galley(rect.min, galley, ink);
    }
    let full = cut.then(|| match words.hint {
        Some(hint) => format!("{}\n{hint}", words.label),
        None => words.label.to_owned(),
    });
    (full, end)
}

/// A status dot of `color` (`STATUS_DOT`, 7 across).
pub(crate) fn dot(ui: &Ui, center: egui::Pos2, color: Color32) {
    ui.painter().circle_filled(center, tokens::STATUS_DOT / 2.0, color);
}
