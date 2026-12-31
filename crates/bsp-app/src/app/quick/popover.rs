//! The quick settings' popover (module doc of `super`), in the menu's look (the control fill, the 1
//! px edge, 10 px corners): [`WIDTH`] wide, anchored under the state button with their right edges
//! aligned and kept inside the window, sized from this frame's tiles and rows (UL-03).
//!
//! - **What it holds is an area** ([`QUICK`]): an add-on may stand around it or show quick settings of
//!   its own instead ([`Inside`]). The card, its place and how it closes stay the app's.
//! - **Parts**: the head stands at the top and the foot (the storage rows, the Apply bar while a
//!   change waits, and All settings) at the bottom; the body between them (the tiles and the rows)
//!   scrolls inside the popover when the window is too low for all of it, so nothing ever leaves
//!   the window.
//! - **The head** is two equal cards side by side, Replay buffer and Recording: each [`CARD`] high
//!   on the field fill with the strong line as its edge, its name at the top left, its control at
//!   the top right and its state in one line under the name, the pair [`TILE_GAP`] apart inside
//!   [`ROW_PAD`]. The Replay buffer card holds the switch (which records the switched-off game
//!   again while only that one runs, [`NOT_RECORDED`]); the Recording card is one button with a
//!   round knob, the record dot in a secondary ring while ready, a stop square in an error-red ring
//!   while a recording runs, when the card also wears the danger edge, a faint red tint and the red
//!   dot before the time.
//! - **Rows** are [`tokens::INSPECTOR_ROW`] high and stand [`EDGE`] inside the card, as the menu's
//!   items do: the label [`ROW_PAD`] in at the left, the control at the right end, laid out first
//!   so the label keeps its room (UL-05). No hint and no badge: a value of the picked game's own
//!   wears the accent dot before its label, named on hover. Under the rate a row of plain words
//!   says what an hour of play takes.
//! - **Tiles**: three to a line, [`TILE_GAP`] apart, the Steam header at 460:215 over a
//!   [`TILE_NAME`] strip with the state dot and the name; the picked game wears the gallery's
//!   2 px ring. A switched-off game's dot is an empty ring and its name says
//!   [`RECOGNIZED_OFF`] to screen readers and on hover.
//! - **Closing** (`ui_theme::pointer::closes_popup`, UI-15): a press anywhere but on the
//!   popover, on the state button or on a list one of its rows opened; a press on the window's
//!   frame; the window losing the focus; Escape, which gives the focus back to the state
//!   button.
//!
//! [`WIDTH`], [`TILE_NAME`], the three tiles to a line and the cards' numbers are our own; the
//! others are tokens.

use std::rc::Rc;

use backspin_contract::link::About;
use backspin_contract::place::Content;
use bsp_i18n::{Text, t, text};
use egui::accesskit::Role;
use egui::{
    Align, Area, Color32, Context, Id, Key, Layout, Modifiers, Order, Rect, Response, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use ui_base::platform::title_bar;
use ui_settings::SettingsPage;
use ui_settings::quick::{self, Knob};
use ui_theme::pointer;
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, icons, motion, style};
use ui_view::areas::{self, Held, SeenIn, Spot, Surface};
use ui_view::{Added, Painter};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::dropdown::{self, Look};
use ui_widgets::controls::toggles;
use ui_widgets::{focus, glyph};

use ui_widgets::time_text;

use super::{Asked, Facts, Recording, Switch};

mod space;
mod tiles;

/// What the popover holds, for add-ons (module doc).
pub const QUICK: &str = "backspin/quick";
/// The popover's width (our own number: a label column and the widest control the rows share,
/// the bitrate's slider with its value, with the rows' padding).
pub const WIDTH: f32 = 420.0;
/// From the card's outer edge to its rows (the menu's 1 px edge and 4 px), a row's height and
/// the room inside a row's ends.
const EDGE: f32 = 1.0 + tokens::MENU_PAD;
const ROW: f32 = tokens::INSPECTOR_ROW;
const ROW_PAD: f32 = tokens::GAP_10;
/// Between a row's label and its control, between the head's icon and its label, and between
/// a strip's parts.
const LABEL_GAP: f32 = tokens::GAP_10;
const ICON_GAP: f32 = tokens::GAP_10;
const PART_GAP: f32 = tokens::SPACE_S;
/// The tiles: three to a line, their gap, the art's shape (`aspect-ratio: 460/215`) and the
/// strip under it.
const PER_LINE: usize = 3;
const TILE_GAP: f32 = tokens::SPACE_S;
const ART_RATIO: f32 = 215.0 / 460.0;
const TILE_NAME: f32 = 24.0;
/// The picked tile's ring, drawn outside it: the body keeps it inside its clip.
const RING: f32 = 2.0;
/// A line between parts, with the menu's 4 px around it.
const RULE: f32 = 1.0 + 2.0 * tokens::MENU_PAD;
/// Under the state button, and the window edge the popover keeps (the menu's numbers).
const OWNER_GAP: f32 = 4.0;
const WINDOW_MARGIN: f32 = tokens::SPACE_S;
/// The rows: Applies to, the knobs, an hour of play's size and the microphone.
const ROWS: usize = Knob::ALL.len() + 3;
/// The head's cards (module doc, Parts): a card's height, the room above and below the pair, its
/// corners and the room inside its edge (across, down).
const CARD: f32 = 64.0;
const CARD_MARGIN: f32 = tokens::GAP_6;
const CARD_CORNER: u8 = tokens::RADIUS_CONTROL;
const CARD_PAD: Vec2 = vec2(tokens::SPACE_M, tokens::GAP_10);
/// The head: the pair of cards with its room.
const HEAD: f32 = CARD + 2.0 * CARD_MARGIN;
/// The Recording card's knob: its width, its ring, the record dot and the stop square with its
/// corners.
const KNOB: f32 = 22.0;
const KNOB_RING: f32 = 2.0;
const KNOB_DOT: f32 = 10.0;
const KNOB_STOP: f32 = 9.0;
const KNOB_STOP_CORNER: u8 = 2;
/// The red dot before a running recording's time, and how much red tints the running card's
/// fill (our own numbers).
const LIVE_DOT: f32 = 8.0;
const LIVE_TINT: f32 = 0.12;
/// The Replay buffer card's name and its sub lines: while on without a known length, while off,
/// while it cannot switch.
pub const REPLAY_BUFFER: Text = text!("quick.buffer");
const BUFFER_ON: Text = text!("quick.on");
const BUFFER_OFF: Text = text!("quick.off");
const NO_GAME_HINT: Text = text!("quick.no_game_buffer");
/// The Replay buffer card's sub line while only a switched-off game runs.
pub const NOT_RECORDED: Text = text!("quick.not_recorded");
/// What a switched-off game's tile says of it.
pub const RECOGNIZED_OFF: Text = text!("quick.recognized_off");

/// The switch's name while it records a switched-off game again: "Record larp".
pub fn record_game(name: &str) -> String {
    t!("quick.record_game", name)
}
/// The Recording card's name, its node's names (ready, running) and its sub lines: ready, running
/// without a known time, while it cannot start one.
const RECORDING: Text = text!("quick.recording");
pub const START_RECORDING: Text = text!("quick.start");
pub const STOP_RECORDING: Text = text!("quick.stop");
const CLICK_TO_START: Text = text!("quick.click_start");
const CLICK_TO_STOP: Text = text!("quick.click_stop");
const NO_GAME_RECORDING_HINT: Text = text!("quick.no_game_recording");
/// The Add tile's words: the gallery's dialog title.
pub const ADD_GAME: Text = text!("quick.add_game");
pub const MICROPHONE: Text = text!("quick.microphone");
pub const APPLIES_TO: Text = text!("quick.applies_to");
pub const ALL_GAMES: Text = text!("quick.all_games");
pub const ALL_SETTINGS: Text = text!("quick.all_settings");
/// The bar's buttons: the pages' words.
pub const APPLY: Text = text!("quick.apply");
pub const UNDO: Text = text!("quick.undo");

/// A row of the body: its number from the top, which names its nodes in every language, and its
/// place.
type Row = (usize, Rect);

fn id() -> Id {
    Id::unique("bsp-app quick settings")
}

/// Lets the reveal start again at the next opening.
pub fn hide(ctx: &Context) {
    motion::hide(ctx, id().with("reveal"));
}

/// "Only Counter-Strike 2".
pub fn only(name: &str) -> String {
    t!("quick.only", name)
}

/// The Replay buffer card's sub line while on: "Keeps the last 2 minutes".
pub fn keeps(length: &str) -> String {
    t!("quick.keeps", length)
}

/// The own-value dot's name: "Set for Counter-Strike 2".
pub fn own(name: &str) -> String {
    t!("quick.own", name)
}

/// The app's own part of what the popover holds in one frame.
pub struct Inside<'f> {
    pub facts: &'f Facts,
    /// The rows edit it.
    pub settings: &'f mut SettingsPage,
    /// What the add-ons' rows are about: the picked game.
    pub about: &'f About,
    /// The first switch takes the focus.
    pub by_keyboard: bool,
    /// What the user asked of it.
    pub asked: Option<Asked>,
}

impl Inside<'_> {
    /// The add-ons whose rows stand in it: none while an add-on has them among the others of its own.
    fn rows(&self, painter: &Painter<'_>) -> &[Rc<Added>] {
        if painter.has_moved(QUICK) { &[] } else { &self.facts.own }
    }
}

impl Surface for Inside<'_> {
    fn high(&mut self, _: &Ui, painter: &mut Painter<'_>, _: &str, width: f32) -> f32 {
        let body = body_height(self.facts, self.rows(painter).len(), width);
        HEAD + body + foot_height(self.facts)
    }

    fn draw(&mut self, ui: &mut Ui, painter: &mut Painter<'_>, _: &str, inner: Rect) {
        let facts = self.facts;
        let head = Rect::from_min_size(inner.min, vec2(inner.width(), HEAD));
        let mut asked = cards(ui, head, facts, self.by_keyboard);
        let foot =
            Rect::from_min_max(pos2(inner.left(), inner.bottom() - foot_height(facts)), inner.max);
        let body =
            Rect::from_min_max(pos2(inner.left(), head.bottom()), pos2(inner.right(), foot.top()));
        let mut room =
            ui.new_child(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
        room.set_clip_rect(body);
        ScrollArea::vertical()
            .id_salt(id().with("body"))
            .max_height(body.height())
            .auto_shrink([false, false])
            .show(&mut room, |ui| {
                let high = body_height(facts, self.rows(painter).len(), body.width());
                let (rect, _) = ui.allocate_exact_size(vec2(body.width(), high), Sense::hover());
                if let Some(picked) = body_ui(ui, rect, self, painter) {
                    asked = Some(picked);
                }
            });
        let palette = theme::palette(ui.ctx());
        if let Some(picked) = foot_ui(ui, foot, facts, &palette) {
            asked = Some(picked);
        }
        self.asked = asked;
    }

    fn held(&self, _: &str) -> Vec<Held> {
        let held = |added: &Rc<Added>| {
            let (added, about) = (Rc::clone(added), self.about.clone());
            Held { added, about, seen_in: SeenIn::Itself }
        };
        self.facts.own.iter().map(held).collect()
    }
}

/// Draws the popover under `owner` (module doc) with what it holds `inside`; `ui` is the page's.
/// Whether the user closed it.
pub fn show(ui: &Ui, owner: &Response, inside: &mut Inside<'_>, painter: &mut Painter<'_>) -> bool {
    let ctx = ui.ctx();
    let palette = theme::palette(ctx);
    let game = inside.facts.game.as_ref().map(|(game, _)| game.as_str());
    let spot = Spot { area: QUICK, about: &About::None, game };
    let high = areas::high(ui, painter, inside, spot, WIDTH - 2.0 * EDGE);
    let frame = place(owner.rect, vec2(WIDTH, high + 2.0 * EDGE), ctx.content_rect());
    Area::new(id()).order(Order::Foreground).fixed_pos(frame.min).show(ctx, |ui| {
        ui.multiply_opacity(motion::progress(ctx, id().with("reveal"), true, motion::REVEAL));
        let (frame, _) = ui.allocate_exact_size(frame.size(), Sense::hover());
        ui.painter().add(style::popup_shape(&palette, frame));
        title_bar::hole(ctx, frame);
        let inner = frame.shrink(EDGE);
        areas::keys(ui, painter, inside, spot, inner.width());
        areas::show(ui, painter, inside, spot, inner);
    });
    // A press on a list a row opened, the popups over this one, is the list's.
    let on_list = ctx.input(|input| input.pointer.press_origin()).is_some_and(|at| {
        ctx.layer_id_at(at)
            .is_some_and(|layer| layer.order == Order::Foreground && layer.id != id())
    });
    let closed_outside = pointer::closes_popup(ctx, frame, Some(owner.rect)) && !on_list;
    // An open list takes its Escape first, as it draws inside this frame.
    let escaped = ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    if escaped {
        owner.request_focus();
    }
    // A navigation closes it in `super::run`, after it read the scope.
    closed_outside || escaped
}

/// The tiles' width, and one tile's height.
fn tile_size(inner_width: f32) -> Vec2 {
    let room = inner_width - 2.0 * ROW_PAD;
    #[expect(clippy::cast_precision_loss, reason = "three tiles")]
    let width = (room - TILE_GAP * (PER_LINE as f32 - 1.0)) / PER_LINE as f32;
    vec2(width, width * ART_RATIO + TILE_NAME)
}

/// The lines of tiles: the games and the Add tile.
fn tile_lines(facts: &Facts) -> usize {
    (facts.tiles.len() + 1).div_ceil(PER_LINE)
}

fn tiles_height(facts: &Facts, width: f32) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "a handful of lines")]
    let lines = tile_lines(facts) as f32;
    lines * tile_size(width).y + (lines - 1.0) * TILE_GAP
}

/// The body: the tiles, the line under them and the rows, with so many `added` ones.
fn body_height(facts: &Facts, added: usize, width: f32) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "a dozen rows")]
    let rows = (ROWS + added) as f32 * ROW;
    RING + tiles_height(facts, width) + tokens::MENU_PAD + RULE + rows
}

/// The foot: the storage rows, its line, the Apply bar while a change waits, and All settings.
fn foot_height(facts: &Facts) -> f32 {
    space::height(&facts.spaces) + RULE + if facts.held.is_some() { 2.0 * ROW } else { ROW }
}

/// Under `owner` with their right edges aligned, above it when there is no room below; always
/// inside `window` less its margin, no taller than it: the body scrolls then.
fn place(owner: Rect, size: Vec2, window: Rect) -> Rect {
    let room = window.shrink(WINDOW_MARGIN);
    let size = vec2(size.x, size.y.min(room.height()));
    let below = owner.bottom() + OWNER_GAP;
    let y = if below + size.y <= room.bottom() { below } else { owner.top() - OWNER_GAP - size.y };
    let x = (owner.right() - size.x).min(room.right() - size.x).max(room.left());
    let y = y.min(room.bottom() - size.y).max(room.top());
    Rect::from_min_size(pos2(x, y), size)
}

/// The head (module doc, Parts): the two cards side by side, [`TILE_GAP`] apart inside [`ROW_PAD`]
/// and [`CARD_MARGIN`]; what the user asked of them.
fn cards(ui: &mut Ui, head: Rect, facts: &Facts, by_keyboard: bool) -> Option<Asked> {
    let room = head.shrink2(vec2(ROW_PAD, CARD_MARGIN));
    let width = (room.width() - TILE_GAP) / 2.0;
    let buffer = Rect::from_min_size(room.min, vec2(width, CARD));
    let record = buffer.translate(vec2(width + TILE_GAP, 0.0));
    let toggled = buffer_card(ui, buffer, facts, by_keyboard);
    record_card(ui, record, facts).map(Asked::Record).or(toggled)
}

/// A card's own `Ui` in `rect`: disabled while it cannot switch (`can`) or while the other
/// card's toggle waits, dimmed while its own (`own`) waits (module doc of `super`, Recording).
fn card_ui(ui: &mut Ui, rect: Rect, salt: &str, (can, own): (bool, Switch), facts: &Facts) -> Ui {
    let mut card = ui.new_child(UiBuilder::new().id_salt(id().with(salt)).max_rect(rect));
    match facts.pending {
        _ if !can => card.disable(),
        Some(waits) if waits == own => card.multiply_opacity(tokens::DISABLED_ALPHA),
        Some(_) => card.disable(),
        None => {}
    }
    card
}

/// Paints a card's ground, its name at the top left and its sub line at the bottom left,
/// `indent` in from the name; the middle of the top line, where the card's control stands, and
/// the sub line's rect.
fn card_face(
    ui: &Ui,
    rect: Rect,
    (fill, edge): (Color32, Color32),
    name: &str,
    (sub, ink, indent): (&str, Color32, f32),
) -> (f32, Rect) {
    let palette = theme::palette(ui.ctx());
    ui.painter().rect_filled(rect, CARD_CORNER, fill);
    ui.painter().rect_stroke(rect, CARD_CORNER, Stroke::new(1.0, edge), StrokeKind::Inside);
    let inner = rect.shrink2(CARD_PAD);
    let middle = inner.top() + tokens::SWITCH.y / 2.0;
    let room = inner.width() - tokens::SWITCH.x - LABEL_GAP;
    let title = palette.text_primary;
    let words = text::line(ui, name, TypeRole::Heading.font(), title, room);
    ui.painter().galley(pos2(inner.left(), middle - words.size().y / 2.0), words, title);
    let words = text::line(ui, sub, TypeRole::Small.font(), ink, inner.width() - indent);
    let at = pos2(inner.left() + indent, inner.bottom() - words.size().y);
    let line = Rect::from_min_size(at, words.size());
    ui.painter().galley(at, words, ink);
    (middle, line)
}

/// The Replay buffer card (module doc of `super`): its name, its switch, and what it keeps; what
/// the user switched: the replay buffer, or the switched-off game's recording.
fn buffer_card(ui: &mut Ui, rect: Rect, facts: &Facts, by_keyboard: bool) -> Option<Asked> {
    let palette = theme::palette(ui.ctx());
    let off = facts.off.as_ref().filter(|_| facts.buffer.is_none());
    let (can, own) = match off {
        Some(_) => (true, Switch::Game),
        None => (facts.buffer.is_some(), Switch::Buffer),
    };
    let card = &mut card_ui(ui, rect, "buffer", (can, own), facts);
    let sub = match (facts.buffer, &facts.keeps) {
        (None, _) if off.is_some() => NOT_RECORDED.get().to_owned(),
        (None, _) => NO_GAME_HINT.get().to_owned(),
        (Some(false), _) => BUFFER_OFF.get().to_owned(),
        (Some(true), Some(length)) => keeps(length),
        (Some(true), None) => BUFFER_ON.get().to_owned(),
    };
    let ground = (palette.field, palette.line_strong);
    let face = (sub.as_str(), palette.text_secondary, 0.0);
    let (middle, line) = card_face(card, rect, ground, REPLAY_BUFFER.get(), face);
    let node = card.interact(line, id().with("buffer sub"), Sense::hover());
    node.widget_info(|| WidgetInfo::labeled(Role::Label, true, &sub));
    let right = rect.right() - CARD_PAD.x - tokens::SWITCH.x / 2.0;
    let switch = Rect::from_center_size(pos2(right, middle), tokens::SWITCH);
    let waits = facts.pending == Some(Switch::Game);
    let mut shown = facts.buffer.unwrap_or(waits);
    let name = off
        .map_or_else(|| REPLAY_BUFFER.get().to_owned(), |game| record_game(&facts.name_of(game)));
    let response = ui_widgets::within(card, switch, |ui| toggles::switch(ui, &mut shown, &name));
    if by_keyboard && can {
        response.request_focus();
    }
    if !(can && response.changed()) {
        return None;
    }
    match off {
        Some(game) => shown.then(|| Asked::RecordGame(game.clone())),
        None => Some(Asked::Toggle(shown)),
    }
}

/// The Recording card (module doc of `super`): one button, its name, the knob and the state under
/// them; red-edged while a recording runs. The state the user asked for.
fn record_card(ui: &mut Ui, rect: Rect, facts: &Facts) -> Option<bool> {
    let palette = theme::palette(ui.ctx());
    let can = facts.recording.is_some();
    let card = &card_ui(ui, rect, "record", (can, Switch::Recording), facts);
    let is_on = facts.recording.is_some_and(|recording| recording.is_on);
    let sub = match facts.recording {
        None => NO_GAME_RECORDING_HINT.get().to_owned(),
        Some(Recording { is_on: false, .. }) => CLICK_TO_START.get().to_owned(),
        Some(Recording { elapsed: Some(elapsed), .. }) => {
            t!("quick.running", time = time_text::clock(elapsed))
        }
        Some(Recording { elapsed: None, .. }) => CLICK_TO_STOP.get().to_owned(),
    };
    let response = card.interact(rect, id().with("record"), Sense::click());
    let name = if is_on { STOP_RECORDING.get() } else { START_RECORDING.get() };
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Button, response.enabled(), name);
        info.current_text_value = Some(sub.clone());
        info.selected = Some(is_on);
        info
    });
    let (resting, edge, ink, indent) = if is_on {
        let tint = palette.field.blend(palette.danger.gamma_multiply(LIVE_TINT));
        (tint, palette.danger, palette.text_primary, LIVE_DOT + tokens::GAP_6)
    } else {
        (palette.field, palette.line_strong, palette.text_secondary, 0.0)
    };
    let fill = ui_widgets::layout::row::state_fill(card, &response, resting);
    let (middle, line) = card_face(card, rect, (fill, edge), RECORDING.get(), (&sub, ink, indent));
    let painter = card.painter();
    if is_on {
        let dot = pos2(line.left() - indent + LIVE_DOT / 2.0, line.center().y);
        painter.circle_filled(dot, LIVE_DOT / 2.0, palette.danger);
    }
    let knob = pos2(rect.right() - CARD_PAD.x - KNOB / 2.0, middle);
    let ring = if is_on { palette.error } else { palette.text_secondary };
    painter.circle_stroke(knob, (KNOB - KNOB_RING) / 2.0, Stroke::new(KNOB_RING, ring));
    if is_on {
        let stop = Rect::from_center_size(knob, Vec2::splat(KNOB_STOP));
        painter.rect_filled(stop, KNOB_STOP_CORNER, palette.error);
    } else {
        painter.circle_filled(knob, KNOB_DOT / 2.0, palette.danger);
    }
    focus::ring_control(card, &response, rect);
    response.clicked().then_some(!is_on)
}

/// The body in `rect` (module doc): the tiles, a line, then the rows; what the user asked.
fn body_ui(
    ui: &mut Ui,
    rect: Rect,
    inside: &mut Inside<'_>,
    painter: &mut Painter<'_>,
) -> Option<Asked> {
    let palette = theme::palette(ui.ctx());
    let (facts, now) = (inside.facts, ui.input(|input| input.time));
    let tiles = Rect::from_min_size(
        pos2(rect.left() + ROW_PAD, rect.top() + RING),
        vec2(rect.width() - 2.0 * ROW_PAD, tiles_height(facts, rect.width())),
    );
    let mut asked = tiles::tiles_ui(ui, tiles, facts, &palette);
    let mut top = tiles.bottom() + tokens::MENU_PAD;
    let line = Stroke::new(1.0, palette.line);
    ui.painter().hline(rect.x_range(), top + RULE / 2.0, line);
    top += RULE;
    let mut count = 0;
    let mut next = || {
        let row = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), ROW));
        top += ROW;
        count += 1;
        (count, row)
    };
    if let Some(only) = scope_row(ui, next(), facts, &palette) {
        asked = Some(Asked::Only(only));
    }
    let scope = facts.scope();
    let game = facts.game.as_ref().map(|(_, name)| name.as_str());
    for knob in Knob::ALL {
        let row = next();
        let settings = &mut *inside.settings;
        let label = quick::label(settings, knob, scope);
        let is_own = quick::is_own(settings, knob, scope);
        let (label_end, label_id) = lead(ui, row, label, game.filter(|_| is_own), &palette);
        let mut child = control_room(ui, row, label_end);
        quick::knob(&mut child, settings, knob, (scope, label_id), now);
        if knob == Knob::Rate {
            per_hour_row(ui, next(), &quick::per_hour(settings, scope), &palette);
        }
    }
    let is_own = quick::is_microphone_own(inside.settings, scope);
    if let Some(pick) = microphone_row(ui, next(), (facts, game.filter(|_| is_own)), &palette) {
        asked = Some(Asked::Microphone(pick));
    }
    for added in inside.rows(painter) {
        let row = next();
        let title = &added.contribution.title;
        let label = if title.is_empty() { &added.addon_name } else { title };
        let (label_end, _) = lead(ui, row, label, None, &palette);
        let mut room = control_room(ui, row, label_end);
        added_control(&mut room, painter, (added, inside.about), label);
    }
    asked
}

/// What an add-on has in its row called `label`, no wider than it is: a view fills the room it gets.
fn added_control(ui: &mut Ui, painter: &mut Painter<'_>, own: (&Added, &About), label: &str) {
    let Some(content) = painter.places.show(own.0, own.1.clone()) else { return };
    let Content::View(node) = &*content else { return };
    let width = painter.width(ui, own.0, own.1, node).min(ui.available_width());
    let (size, layout) = (vec2(width, ROW), Layout::left_to_right(Align::Center));
    ui.allocate_ui_with_layout(size, layout, |ui| painter.control(ui, own, node, label));
}

/// The room of a row's control: right of its label, laid out from the right end.
fn control_room(ui: &mut Ui, (at, row): Row, label_end: f32) -> Ui {
    let room = Rect::from_min_max(
        pos2(label_end + LABEL_GAP, row.top()),
        pos2(row.right() - ROW_PAD, row.bottom()),
    );
    ui.new_child(
        UiBuilder::new()
            .id_salt(("bsp-app quick row", at))
            .max_rect(room)
            .layout(Layout::right_to_left(Align::Center)),
    )
}

/// Paints a row's label at its left, with the own-value dot before it when `owner` names the
/// game whose value it is (module doc); where the label ends, and its node for the control's
/// name.
fn lead(
    ui: &Ui,
    (row, rect): Row,
    label: &str,
    owner: Option<&str>,
    palette: &Palette,
) -> (f32, Id) {
    let middle = rect.center().y;
    let ink = palette.text_control;
    let words = text::line(ui, label, TypeRole::Body.font(), ink, f32::INFINITY);
    let at = pos2(rect.left() + ROW_PAD, middle - words.size().y / 2.0);
    let label_id = id().with(("label", row));
    let node = ui.interact(Rect::from_min_size(at, words.size()), label_id, Sense::hover());
    node.widget_info(|| WidgetInfo::labeled(Role::Label, true, label));
    let right = at.x + words.size().x;
    ui.painter().galley(at, words, ink);
    if let Some(game) = owner {
        let center = pos2(rect.left() + ROW_PAD / 2.0, middle);
        ui.painter().circle_filled(center, tokens::STATUS_DOT / 2.0, palette.accent);
        let dot = Rect::from_center_size(center, Vec2::splat(ROW_PAD));
        let words = own(game);
        let mark = ui.interact(dot, id().with(("own", row)), Sense::hover());
        mark.widget_info(|| WidgetInfo::labeled(Role::Label, true, &words));
        mark.on_hover_text(words);
    }
    (right, label_id)
}

/// "Applies to": All games, or Only the picked game, in a dropdown; the plain words while no game
/// runs. The user's choice: true for Only.
fn scope_row(ui: &mut Ui, row: Row, facts: &Facts, palette: &Palette) -> Option<bool> {
    let (label_end, _) = lead(ui, row, APPLIES_TO.get(), None, palette);
    let mut child = control_room(ui, row, label_end);
    let Some((_, name)) = &facts.game else {
        let ink = palette.text_secondary;
        let words = text::line(&child, ALL_GAMES.get(), TypeRole::Body.font(), ink, f32::INFINITY);
        let (at, node) = child.allocate_exact_size(words.size(), Sense::hover());
        node.widget_info(|| WidgetInfo::labeled(Role::Label, true, ALL_GAMES.get()));
        child.painter().galley(at.min, words, ink);
        return None;
    };
    let choices = [ALL_GAMES.to_string(), only(name)];
    let labels: Vec<&str> = choices.iter().map(String::as_str).collect();
    let mut selected = usize::from(facts.only);
    let width = tokens::PANEL_DROPDOWN_WIDTH.min(child.available_width());
    let picked =
        dropdown::choose(&mut child, Look::Panel(width), &labels, &mut selected, APPLIES_TO.get());
    picked.then_some(selected == 1)
}

/// What an hour of play takes with the rows above ("About 27 GB"), as plain words at the right
/// end.
fn per_hour_row(ui: &mut Ui, row: Row, words: &str, palette: &Palette) {
    let (label_end, label_id) = lead(ui, row, quick::PER_HOUR.get(), None, palette);
    let child = control_room(ui, row, label_end);
    let ink = palette.text_secondary;
    let galley = text::line(&child, words, TypeRole::Body.font(), ink, child.available_width());
    let at =
        pos2(child.max_rect().right() - galley.size().x, row.1.center().y - galley.size().y / 2.0);
    let node = child.interact(
        Rect::from_min_size(at, galley.size()),
        label_id.with("value"),
        Sense::hover(),
    );
    node.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    child.painter().galley(at, galley, ink);
}

/// The microphone's row: its label and the dropdown at its right end; the entry picked.
fn microphone_row(
    ui: &mut Ui,
    row: Row,
    (facts, own): (&Facts, Option<&str>),
    palette: &Palette,
) -> Option<usize> {
    let list = &facts.microphones;
    let (label_end, _) = lead(ui, row, MICROPHONE.get(), own, palette);
    let labels: Vec<&str> = list.labels.iter().map(String::as_str).collect();
    let mut selected = list.selected;
    let mut child = control_room(ui, row, label_end);
    let width = tokens::PANEL_DROPDOWN_WIDTH.min(child.available_width());
    let picked =
        dropdown::choose(&mut child, Look::Panel(width), &labels, &mut selected, MICROPHONE.get());
    picked.then_some(selected)
}

/// The foot in `rect` (module doc): the storage rows, its line, the Apply bar while a change
/// waits, All settings.
fn foot_ui(ui: &mut Ui, rect: Rect, facts: &Facts, palette: &Palette) -> Option<Asked> {
    let mut asked = space::show(ui, rect, &facts.spaces, palette).map(Asked::Storage);
    let rect = rect.with_min_y(rect.top() + space::height(&facts.spaces));
    ui.painter().hline(rect.x_range(), rect.top() + RULE / 2.0, Stroke::new(1.0, palette.line));
    let mut top = rect.top() + RULE;
    if let Some(words) = &facts.held {
        let bar = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), ROW));
        asked = held_bar(ui, bar, words, palette).or(asked);
        top += ROW;
    }
    let row = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), ROW));
    if all_settings_row(ui, row, palette).clicked() {
        asked = Some(Asked::AllSettings);
    }
    asked
}

/// The Apply bar (module doc of `super`): the warning sign, what Apply does, cut to its room
/// and whole on hover, then Undo and Apply at the right end, laid out first.
fn held_bar(ui: &mut Ui, rect: Rect, words: &str, palette: &Palette) -> Option<Asked> {
    let mut buttons = ui.new_child(
        UiBuilder::new()
            .id_salt("bsp-app quick held")
            .max_rect(rect.shrink2(vec2(ROW_PAD, 0.0)))
            .layout(Layout::right_to_left(Align::Center)),
    );
    buttons.spacing_mut().item_spacing.x = tokens::SPACE_S;
    let apply = Button::primary(APPLY.get()).show(&mut buttons).clicked();
    let undo = Button::secondary(UNDO.get()).show(&mut buttons).clicked();
    let middle = rect.center().y;
    let icon = pos2(rect.left() + ROW_PAD + tokens::ICON / 2.0, middle);
    glyph::paint(ui, icons::WARNING, icon, tokens::ICON, palette.warning);
    let left = rect.left() + ROW_PAD + tokens::ICON + ICON_GAP;
    let room = (buttons.min_rect().left() - LABEL_GAP - left).max(0.0);
    let ink = palette.text_primary;
    let galley = text::line(ui, words, TypeRole::Body.font(), ink, room);
    let is_cut = galley.elided;
    let at = pos2(left, middle - galley.size().y / 2.0);
    let node =
        ui.interact(Rect::from_min_size(at, galley.size()), id().with("held"), Sense::hover());
    node.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(at, galley, ink);
    if is_cut {
        node.on_hover_text(words);
    }
    if apply { Some(Asked::Apply) } else { undo.then_some(Asked::Undo) }
}

/// The fill of a row under the pointer, pressed or focused.
fn row_fill(response: &Response, palette: &Palette) -> Color32 {
    match (response.is_pointer_button_down_on(), response.hovered() || response.has_focus()) {
        (true, _) => palette.raise.blend(palette.pressed),
        (false, true) => palette.raise,
        (false, false) => Color32::TRANSPARENT,
    }
}

/// All settings: the one link left, its label at the left and the caret at the right.
fn all_settings_row(ui: &Ui, rect: Rect, palette: &Palette) -> Response {
    let response = ui.interact(rect, id().with("all settings"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, ALL_SETTINGS.get()));
    ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, row_fill(&response, palette));
    let middle = rect.center().y;
    let ink = palette.text_control;
    let words = text::line(ui, ALL_SETTINGS.get(), TypeRole::Body.font(), ink, f32::INFINITY);
    ui.painter().galley(pos2(rect.left() + ROW_PAD, middle - words.size().y / 2.0), words, ink);
    let caret = pos2(rect.right() - ROW_PAD - tokens::ICON / 2.0, middle);
    glyph::paint(ui, icons::CARET_RIGHT, caret, tokens::ICON, palette.text_secondary);
    focus::ring_inside(ui, &response, rect, tokens::RADIUS_SMALL);
    response
}
