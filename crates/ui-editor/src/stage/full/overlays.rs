//! What stands over the picture besides the chrome:
//!
//! - **The rest line** while the chrome is hidden (`.hair`).
//! - **The feedback pill and the play flash** (`.osd`, `.flash`): a pill stands 1.1 s and fades in
//!   240 ms, a newer one replaces it; the flash shows 450 ms. Under reduced motion neither fades.
//! - **The end card** (`.endv`): the picture dimmed to about 36 %, and between 96 from the top and
//!   200 from the foot, 56 apart, Replay and the next clip's card with its countdown ("Next in 4"
//!   and a bar filling over the five seconds), Play next and Stay here. Without a next clip only
//!   Replay.
//! - **The keys sheet** (`.ovl`, `.sheet`): black at 62 % over everything and the 1000 wide sheet
//!   with its three columns of keys from `logic::sheet`.

use std::sync::Arc;

use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{
    Area, Color32, Galley, Id, Order, Pos2, Rect, Sense, Stroke, StrokeKind, TextureId, Ui,
    WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::icons::{self, Icon};
use ui_theme::theme::motion;
use ui_theme::theme::tokens::{TypeRole, full as sizes};
use ui_widgets::controls::filmstrip::{Plate, Tick};
use ui_widgets::markers::Mark;
use ui_widgets::picture::button::{self, Height, IconButton, Kind};
use ui_widgets::picture::pill::{self, Lead};
use ui_widgets::picture::{PALETTE, black, card, white};

use super::super::Stage;
use super::super::act::Intent;
use super::super::marks::Playhead;
use super::super::viewer::added::listed;
use crate::firsts::FirstKey;
use crate::logic::feedback::{self, Glyph};
use crate::logic::keys::Command;
use crate::logic::sheet::{self, Press};
use crate::logic::words::Step;

/// How dark the end card leaves the picture (`.pic-dim`: brightness 36 %).
const END_DIM: f32 = 0.64;
/// The Replay disc's words gap, the next card's inside and frame corners, its countdown pill and
/// its bar (`.rep`, `.nx`, `.nx-cd`, `.nx-bar`).
const REPLAY_GAP: f32 = 12.0;
const NEXT_PAD: f32 = 8.0;
const NEXT_FRAME_RADIUS: u8 = 10;
const COUNT_PILL: (f32, f32, f32) = (28.0, 10.0, 10.0);
const COUNT_BAR: f32 = 3.0;
const NEXT_WORDS: (f32, f32, f32) = (14.0, 6.0, 14.0);
/// The sheet's inside, its head and the room under it, a group title's row and the room under it,
/// and a key row with the room between its words and its caps (`.sheet`, `.sheet-h`, `.kg-t`,
/// `.krow`).
const SHEET_PAD: (f32, f32, f32) = (20.0, 32.0, 32.0);
const SHEET_HEAD: (f32, f32) = (40.0, 16.0);
const GROUP_HEAD: (f32, f32) = (32.0, 4.0);
const KEY_ROW: f32 = 40.0;
const KEY_ROW_GAP: f32 = 12.0;

/// Dims the picture under the end card.
pub(super) fn dim(ui: &Ui, picture: Rect) {
    ui.painter().rect_filled(picture, 0, black(END_DIM));
}

/// The rest line at `alpha` along the foot of `picture`: the position and the moments' dots.
pub(super) fn rest_line(ui: &mut Ui, stage: &Stage<'_>, picture: Rect, alpha: f32) {
    let session = &*stage.session;
    let head = Playhead::of(stage.player, session);
    ui_widgets::within(ui, picture, |ui| {
        ui.multiply_opacity(alpha);
        let dots = session.groups.iter().filter_map(|group| {
            let first = session.moments.get(group.moments.start)?;
            Some((session.fraction(group.at), first.sign.color(&PALETTE)))
        });
        let follow = |painter: &egui::Painter, rect, shapes| head.paint(painter, rect, shapes);
        pill::rest_line(ui, picture, &follow, dots);
    });
}

/// The feedback pill with its foot's centre at `foot`, and the play flash in the middle of the
/// picture, each while it stands (module doc).
pub(super) fn feedback(ui: &Ui, stage: &mut Stage<'_>, foot: Pos2) {
    let ctx = ui.ctx().clone();
    let now = stage.tick.now;
    let moves = motion::is_on(&ctx);
    if let Some((_, said, since)) = &stage.full.said {
        let age = now - since;
        let stands = f64::from(sizes::PILL_STANDS);
        let lasts = stands + if moves { f64::from(sizes::PILL_FADE) } else { 0.0 };
        if age >= lasts {
            stage.full.said = None;
        } else {
            let alpha = if age < stands {
                1.0
            } else {
                1.0 - ui_theme::narrow((age - stands) / f64::from(sizes::PILL_FADE))
            };
            wake(&ctx, age, stands, moves);
            paint_pill(ui, stage, said, foot, alpha);
        }
    }
    if let Some((icon, since)) = stage.full.flash {
        let age = now - since;
        let shows = f64::from(sizes::FLASH_SHOWS);
        if age >= shows {
            stage.full.flash = None;
        } else {
            let alpha =
                if moves { 1.0 - motion::ease_in(ui_theme::narrow(age / shows)) } else { 1.0 };
            wake(&ctx, age, if moves { 0.0 } else { shows }, moves);
            pill::flash(ui, ui.max_rect().center(), icon, alpha);
        }
    }
}

/// Asks for the frame a piece of feedback `age` old next changes in: at `still` while it stands
/// still, every frame after that while it fades.
fn wake(ctx: &egui::Context, age: f64, still: f64, moves: bool) {
    if age < still {
        ctx.request_repaint_after_secs(ui_theme::narrow(still - age));
    } else if moves {
        ctx.request_repaint();
    }
}

/// The pill of `said`.
fn paint_pill(ui: &Ui, stage: &Stage<'_>, said: &feedback::Pill, foot: Pos2, alpha: f32) {
    let aside = said.aside.as_deref();
    match said.lead {
        feedback::Lead::Glyph(glyph) => {
            let (icon, ink) = glyph_icon(glyph);
            pill::pill(ui, foot, (Lead::Icon(icon, ink), &said.words, aside), alpha);
        }
        feedback::Lead::Volume(share) => {
            pill::pill(ui, foot, (Lead::Volume(share), &said.words, aside), alpha);
        }
        feedback::Lead::Plate(index) => {
            let session = &*stage.session;
            let Some(group) = session.groups.get(index) else { return };
            // At most a plate's parts: no allocation per frame (UR-02).
            let mut ticks = [Tick::of(0.0, Mark::Plain); 5];
            let mut len = 0;
            for moment in session.moments[group.moments.clone()].iter().take(ticks.len()) {
                ticks[len] = Tick { sign: moment.sign, ..Tick::of(0.0, Mark::Plain) };
                len += 1;
            }
            let plate = Plate::of(Pos2::ZERO, &ticks[..len]);
            pill::pill(ui, foot, (Lead::Plate(&plate), &said.words, aside), alpha);
        }
    }
}

/// The icon and its colour for a pill's glyph.
fn glyph_icon(glyph: Glyph) -> (Icon, Color32) {
    let plain = PALETTE.text_primary;
    match glyph {
        Glyph::Back => (icons::REWIND, plain),
        Glyph::Forward => (icons::FAST_FORWARD, plain),
        Glyph::FrameBack => (icons::CARET_LINE_LEFT, plain),
        Glyph::FrameOn => (icons::CARET_LINE_RIGHT, plain),
        Glyph::Speed => (icons::GAUGE, plain),
        Glyph::Muted => (icons::SPEAKER_X, plain),
        Glyph::Sound => (icons::SPEAKER_HIGH, plain),
        Glyph::Favourite => (icons::STAR_FILL, PALETTE.markers.kill),
        Glyph::Unfavourite => (icons::STAR, plain),
    }
}

/// The end card over `picture` (module doc).
pub(super) fn end_card(ui: &mut Ui, stage: &mut Stage<'_>, room: Rect) {
    let next = stage.session.neighbours[Step::Next.slot()].as_ref();
    let frame = next.and_then(|next| {
        let first =
            stage.firsts.drawn(&FirstKey::of(&next.entry), (stage.tick.pass, stage.tick.now));
        first.map(|held| (held.texture.id(), held.size))
    });
    let card = next.map(|_| next_card_size(ui));
    let replay_words = replay_words(ui);
    let replay_height = sizes::REPLAY + REPLAY_GAP + replay_words.size().y;
    let width = sizes::REPLAY + card.map_or(0.0, |size| sizes::END_GAP + size.x);
    let left = room.center().x - width / 2.0;
    let disc = Rect::from_min_size(
        pos2(left, room.center().y - replay_height / 2.0),
        vec2(sizes::REPLAY, sizes::REPLAY),
    );
    let replay = ui.interact(disc, Id::unique("full screen replay"), Sense::click());
    replay.widget_info(|| WidgetInfo::labeled(Role::Button, true, t!("full.replay")));
    let hover = ui_widgets::layout::row::hover_amount(ui, &replay);
    let ring = Stroke::new(1.0, white(0.18));
    ui.painter().circle(disc.center(), sizes::REPLAY / 2.0 - 0.5, white(0.10 + 0.06 * hover), ring);
    icons::paint(
        ui.painter(),
        icons::REPLAY,
        disc.center(),
        sizes::REPLAY_ICON,
        PALETTE.text_primary,
    );
    ui_widgets::focus::ring_round(ui, &replay, disc);
    let words_at = pos2(disc.center().x - replay_words.size().x / 2.0, disc.bottom() + REPLAY_GAP);
    ui.painter().galley(words_at, replay_words, PALETTE.text_control);
    if replay.clicked() {
        stage.intents.push(Intent::Command(Command::TogglePlay));
    }
    let Some(size) = card else { return };
    let rect = Rect::from_min_size(
        pos2(disc.right() + sizes::END_GAP, room.center().y - size.y / 2.0),
        size,
    );
    next_card(ui, stage, rect, frame);
}

fn replay_words(ui: &Ui) -> Arc<Galley> {
    let font = TypeRole::Lead.font_at(14.0);
    text::line(ui, t!("full.replay"), font, PALETTE.text_control, f32::INFINITY)
}

/// How high the end card is.
pub(super) fn end_height(ui: &Ui, stage: &Stage<'_>) -> f32 {
    let has_next = stage.session.neighbours[Step::Next.slot()].is_some();
    let replay = sizes::REPLAY + REPLAY_GAP + replay_words(ui).size().y;
    if has_next { replay.max(next_card_size(ui).y) } else { replay }
}

/// The next clip's card's size: the frame, the words and the buttons inside its padding.
fn next_card_size(ui: &Ui) -> egui::Vec2 {
    let title = TypeRole::Lead.font_at(17.0);
    let meta = TypeRole::Body.font_at(14.0);
    let lines =
        text::rows_height(ui.ctx(), &title, 1) + 2.0 + text::rows_height(ui.ctx(), &meta, 1);
    let words = NEXT_WORDS.0 + lines + NEXT_WORDS.2 + sizes::TEXT_BUTTON + NEXT_WORDS.1;
    vec2(sizes::NEXT_CARD, 2.0 * NEXT_PAD + sizes::NEXT_FRAME.y + words)
}

/// The next clip's card in `rect`: its `first` frame with the countdown, its title and meta, Play
/// next and Stay here.
fn next_card(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect, first: Option<(TextureId, [u32; 2])>) {
    let now = stage.tick.now;
    let ring = Stroke::new(1.0, white(0.10));
    ui.painter().rect(
        rect,
        sizes::NEXT_RADIUS,
        PALETTE.panel.gamma_multiply(0.88),
        ring,
        StrokeKind::Inside,
    );
    let frame = Rect::from_min_size(rect.min + vec2(NEXT_PAD, NEXT_PAD), sizes::NEXT_FRAME);
    super::title::paint_frame(ui, frame, NEXT_FRAME_RADIUS, first);
    if let Some(countdown) = stage.full.end.and_then(|end| end.countdown) {
        let words = text::line(
            ui,
            countdown.words(now),
            TypeRole::Lead.font_at(13.0),
            PALETTE.text_primary,
            f32::INFINITY,
        );
        let (height, pad, inset) = COUNT_PILL;
        let pill = Rect::from_min_size(
            frame.min + vec2(inset, inset),
            vec2(words.size().x + 2.0 * pad, height),
        );
        ui.painter().rect_filled(pill, height / 2.0, black(0.72));
        ui.painter().galley(pill.center() - words.size() / 2.0, words, PALETTE.text_primary);
        let bar = Rect::from_min_max(pos2(frame.left(), frame.bottom() - COUNT_BAR), frame.max);
        ui.painter().rect_filled(bar, 0, white(0.2));
        let filled =
            Rect::from_min_size(bar.min, vec2(bar.width() * countdown.fraction(now), COUNT_BAR));
        ui.painter().rect_filled(filled, 0, Color32::WHITE);
    }
    let room = frame.width() - 2.0 * NEXT_PAD;
    let left = frame.left() + NEXT_PAD;
    let slot = Step::Next.slot();
    let title = stage.session.neighbours[slot].as_ref().map_or("", |next| next.title.as_str());
    let title = text::line(ui, title, TypeRole::Lead.font_at(17.0), PALETTE.text_primary, room);
    let meta = text::line(
        ui,
        &stage.session.neighbour_meta[slot],
        TypeRole::Body.font_at(14.0),
        PALETTE.text_secondary,
        room,
    );
    let mut top = frame.bottom() + NEXT_WORDS.0;
    let title_height = title.size().y;
    ui.painter().galley(pos2(left, top), title, PALETTE.text_primary);
    top += title_height + 2.0;
    let meta_height = meta.size().y;
    ui.painter().galley(pos2(left, top), meta, PALETTE.text_secondary);
    top += meta_height + NEXT_WORDS.2;
    let actions = Rect::from_min_size(pos2(left, top), vec2(room, sizes::TEXT_BUTTON));
    let half = (room - 8.0) / 2.0;
    ui_widgets::within(ui, actions, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let play = button::text_button(
                ui,
                t!("full.play_next"),
                (Kind::Primary, Height::Normal),
                (Some(half), None),
            );
            if play.clicked() {
                stage.intents.push(Intent::PlayNext);
            }
            let stay = button::text_button(
                ui,
                t!("full.stay"),
                (Kind::Secondary, Height::Normal),
                (Some(half), None),
            );
            if stay.clicked() {
                stage.full.stop();
            }
        });
    });
}

/// The keys sheet over everything (module doc).
pub(super) fn sheet(ui: &Ui, stage: &mut Stage<'_>) {
    let ctx = ui.ctx().clone();
    let screen = ctx.content_rect();
    let column = (sizes::SHEET_WIDTH - 2.0 * SHEET_PAD.1 - 2.0 * sizes::SHEET_COLUMN_GAP) / 3.0;
    let own = listed(ui, stage);
    let added = |group: usize| if group == sheet::ADDED_TO { own.as_slice() } else { &[] };
    let groups = sheet::SHEET.iter().enumerate();
    let rows = groups.map(|(at, group)| group.rows.len() + added(at).len()).max().unwrap_or(0);
    let rows = f32::from(u8::try_from(rows).unwrap_or(u8::MAX));
    let height = SHEET_PAD.0
        + SHEET_HEAD.0
        + SHEET_HEAD.1
        + GROUP_HEAD.0
        + GROUP_HEAD.1
        + rows * KEY_ROW
        + SHEET_PAD.2;
    let rect = Rect::from_center_size(screen.center(), vec2(sizes::SHEET_WIDTH, height));
    let closed = Area::new(Id::unique("full screen keys"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(&ctx, |ui| {
            // The dim takes every press under the sheet.
            let _dim = ui.allocate_rect(screen, Sense::click());
            ui.painter().rect_filled(screen, 0, black(0.62));
            card::paint(ui.painter(), rect, card::SHEET);
            let head = Rect::from_min_size(
                rect.min + vec2(SHEET_PAD.1, SHEET_PAD.0),
                vec2(rect.width() - 2.0 * SHEET_PAD.1, SHEET_HEAD.0),
            );
            let title = text::line(
                ui,
                t!("full.keys"),
                sizes::SHEET_TITLE.font(),
                PALETTE.text_primary,
                head.width(),
            );
            let title_rect = Rect::from_min_size(head.min, vec2(title.size().x, head.height()));
            let heading =
                ui.interact(title_rect, Id::unique("full screen keys title"), Sense::hover());
            heading.widget_info(|| WidgetInfo::labeled(Role::Heading, true, t!("full.keys")));
            ui.painter().galley(
                pos2(head.left(), head.center().y - title.size().y / 2.0),
                title,
                PALETTE.text_primary,
            );
            let close = Rect::from_min_size(
                pos2(head.right() - sizes::BUTTON, head.top()),
                vec2(sizes::BUTTON, sizes::BUTTON),
            );
            let is_closed = ui_widgets::within(ui, close, |ui| {
                IconButton::new(icons::X, t!("full.close"))
                    .tooltip(t!("full.close_key"))
                    .show(ui)
                    .clicked()
            });
            let top = head.bottom() + SHEET_HEAD.1;
            for (index, group) in sheet::SHEET.iter().enumerate() {
                let offset = f32::from(u8::try_from(index).unwrap_or(0))
                    * (column + sizes::SHEET_COLUMN_GAP);
                let left = head.left() + offset;
                key_group(
                    ui,
                    group,
                    added(index),
                    Rect::from_min_size(pos2(left, top), vec2(column, GROUP_HEAD.0)),
                );
            }
            is_closed
        });
    if closed.inner {
        stage.full.sheet = false;
    }
}

/// One column of the sheet: its title over its line, then its rows, with the keys of add-ons `added`
/// (what each does, and the key) before the last.
fn key_group(ui: &Ui, group: &sheet::Group, added: &[(String, String)], head: Rect) {
    let title = text::line(
        ui,
        group.title.get(),
        TypeRole::Group.font(),
        PALETTE.text_secondary,
        head.width(),
    );
    ui.painter().galley(
        pos2(head.left(), head.center().y - title.size().y / 2.0),
        title,
        PALETTE.text_secondary,
    );
    ui.painter().hline(head.x_range(), head.bottom() - 0.5, Stroke::new(1.0, PALETTE.line));
    let mut place = Rect::from_min_size(
        pos2(head.left(), head.bottom() + GROUP_HEAD.1),
        vec2(head.width(), KEY_ROW),
    );
    let mut next = || {
        let below = place.translate(vec2(0.0, KEY_ROW));
        std::mem::replace(&mut place, below)
    };
    for (index, row) in group.rows.iter().enumerate() {
        if index + 1 == group.rows.len() {
            for (does, key) in added {
                let cap = |right| card::key_cap(ui, key, right).left();
                key_row(ui, next(), (does, does), cap);
            }
        }
        let caps = |right| presses(ui, row.presses, right);
        key_row(ui, next(), (row.label.source(), row.label.get()), caps);
    }
}

/// A row of the sheet in `rect`: what a key does in `words`, and its `caps`, which end at the point
/// they are given and say where they begin.
fn key_row(ui: &Ui, rect: Rect, (id, words): (&str, &str), caps: impl FnOnce(Pos2) -> f32) {
    let read = ui.interact(rect, Id::unique(("full screen key row", id)), Sense::hover());
    read.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    let caps_left = caps(pos2(rect.right(), rect.center().y));
    let room = (caps_left - KEY_ROW_GAP - rect.left()).max(0.0);
    let font = TypeRole::Body.font_at(14.0);
    let label = text::line(ui, words, font, PALETTE.text_strong, room);
    let at = pos2(rect.left(), rect.center().y - label.size().y / 2.0);
    ui.painter().galley(at, label, PALETTE.text_strong);
}

/// The caps of `presses` ending at `right_center`: "Shift +" once when they all take Shift. Their
/// left edge, for the row's words.
fn presses(ui: &Ui, presses: &[Press], right_center: Pos2) -> f32 {
    let mut right = right_center.x;
    let mut left = right;
    for press in presses.iter().rev() {
        left = card::key_cap(ui, press.cap(), pos2(right, right_center.y)).left();
        right = left - card::CAP_GAP;
    }
    if !presses.is_empty() && presses.iter().all(|press| press.has_shift()) {
        let plus =
            text::line(ui, "+", TypeRole::Body.font_at(12.0), PALETTE.text_faint, f32::INFINITY);
        let plus_left = right - plus.size().x;
        ui.painter().galley(
            pos2(plus_left, right_center.y - plus.size().y / 2.0),
            plus,
            PALETTE.text_faint,
        );
        left = card::key_cap(ui, t!("keys.shift"), pos2(plus_left - card::CAP_GAP, right_center.y))
            .left();
    }
    left
}
