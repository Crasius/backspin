//! The pictures on the card of a move (`super::move_card`): up to four clips on their way, each with
//! how far it is.
//!
//! - **Calm at any speed.** Small clips end many times a second, so the pictures do not follow each of
//!   them. A slot keeps its clip until that is over and then takes another one that is on its way, the
//!   one with the most left, which stays the longest. One slot changes at a time, [`STAYS`] apart, and
//!   only once the new picture is there; it fades in over the old one.
//! - **Nothing jumps.** A slot without a clip stays where it is, empty, and nothing changes its order.
//!   The first clips come together, as they do on a card that was not on the screen.
//! - **The pictures** are the clips' own, as the app has them, else the game's
//!   (`crate::app::host::pictures`). None is fetched from a storage.
//! - **The room** ([`fits`]): four side by side, two on a narrow page, else none. They are as wide as
//!   the card and no higher than [`TALLEST`], where a wide one shows its middle.

use std::time::Duration;

use backspin_contract::clip::ClipId;
use backspin_contract::moving::ClipUnderWay;
use backspin_contract::view::Picture;
use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Color32, CornerRadius, Id, Image, Rect, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};
use ui_library::Library;
use ui_library::logic::words::title;
use ui_theme::theme::{self, motion, tokens};
use ui_view::{Pictures as _, Shown};
use ui_widgets::controls::filmstrip::cover_uv;

use crate::app::host::library_id;
use crate::app::host::pictures::Shelf;

/// How many clips the card shows at most.
const MOST: usize = 4;
const GAP: f32 = tokens::SPACE_S;
/// A picture narrower than this says nothing (our own).
const LEAST: f32 = 144.0;
/// The height of the pictures of a wide card (our own), so the storage's page keeps its room.
const TALLEST: f32 = 160.0;
const SHAPE: f32 = 16.0 / 9.0;
/// How long every slot stays as it is after one changed, in seconds (our own).
const STAYS: f64 = 0.5;
/// The strip under a picture that says how far the clip is, and its ground (our own).
const STRIP: f32 = 4.0;
const STRIP_GROUND: u8 = 140;

/// A clip as a slot shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Clip {
    id: ClipId,
    /// The part of it that went, 0 to 1.
    part: f32,
}

#[derive(Debug, Default)]
struct Slot {
    clip: Option<Clip>,
    /// Since when its clip is not on its way any more.
    over: Option<f64>,
    /// The clip it takes once the picture is there.
    next: Option<Clip>,
    /// What it showed before, while that goes.
    before: Option<Clip>,
    /// How often it changed.
    turns: u32,
}

impl Slot {
    fn turn(&mut self, clip: Option<Clip>) {
        self.before = std::mem::replace(&mut self.clip, clip);
        (self.next, self.over) = (None, None);
        self.turns += 1;
    }

    const fn is_empty(&self) -> bool {
        self.clip.is_none() && self.next.is_none()
    }
}

/// The slots of the card (module doc).
#[derive(Debug, Default)]
pub struct Slots {
    own: [Slot; MOST],
    /// When one changed last.
    changed: f64,
    /// The pass that drew them last, and how many.
    drawn: (u64, usize),
}

#[expect(clippy::cast_precision_loss, reason = "a strip's length, not a byte count")]
fn part_of(own: &ClipUnderWay) -> f32 {
    if own.bytes == 0 { 1.0 } else { (own.done as f32 / own.bytes as f32).clamp(0.0, 1.0) }
}

impl Slots {
    /// The clips `open` are on their way at `now`; so many slots are drawn (module doc). Whether one
    /// waits for its turn.
    fn follow(&mut self, open: &[ClipUnderWay], shown: usize, now: f64) -> bool {
        let part = |id| open.iter().find(|own| own.clip == id).map(part_of);
        for slot in &mut self.own {
            if let Some(clip) = &mut slot.clip {
                let way = part(clip.id);
                // It went; what it lacked at the last word came since.
                clip.part = way.unwrap_or(1.0);
                slot.over = if way.is_some() { None } else { slot.over.or(Some(now)) };
            }
            if let Some(next) = &mut slot.next {
                next.part = part(next.id).unwrap_or(1.0);
            }
        }
        if self.own.iter().all(Slot::is_empty) {
            for at in 0..shown {
                self.own[at].next = self.another(open);
            }
            return false;
        }
        if self.own.iter().any(|slot| slot.next.is_some()) {
            return false;
        }
        // The one whose clip was over first, and an empty one after those.
        let free = self.own.iter().enumerate().take(shown);
        let free = free.filter_map(|(at, slot)| match (&slot.clip, slot.over) {
            (Some(_), None) => None,
            (Some(_), Some(over)) => Some((at, over)),
            (None, _) => Some((at, f64::MAX)),
        });
        let Some((at, _)) = free.min_by(|a, b| a.1.total_cmp(&b.1)) else { return false };
        let next = self.another(open);
        if next.is_none() && self.own[at].clip.is_none() {
            return false;
        }
        if now < self.changed + STAYS {
            return true;
        }
        if next.is_some() {
            self.own[at].next = next;
        } else {
            self.own[at].turn(None);
            self.changed = now;
        }
        false
    }

    /// The clip with the most left that no slot has.
    fn another(&self, open: &[ClipUnderWay]) -> Option<Clip> {
        let has = |slot: &Slot, id| {
            [&slot.clip, &slot.next].into_iter().flatten().any(|own| own.id == id)
        };
        let free = open.iter().filter(|own| !self.own.iter().any(|slot| has(slot, own.clip)));
        let most = free.max_by_key(|own| own.bytes.saturating_sub(own.done))?;
        Some(Clip { id: most.clip, part: part_of(most) })
    }

    /// Empties the slots of a card that was not on the screen or had room for another number of them.
    fn begin(&mut self, pass: u64, shown: usize) {
        let (last, had) = std::mem::replace(&mut self.drawn, (pass, shown));
        if last + 1 < pass || had != shown {
            for slot in &mut self.own {
                slot.turn(None);
                slot.before = None;
            }
        }
    }
}

/// How many pictures stand side by side in `width`, and how large each is; `None` where they would be
/// too small.
pub fn fits(width: f32) -> Option<(usize, Vec2)> {
    [(MOST, 4.0), (2, 2.0)].into_iter().find_map(|(count, parts)| {
        let own = (width - (parts - 1.0) * GAP) / parts;
        (own >= LEAST).then(|| (count, vec2(own, (own / SHAPE).round().min(TALLEST))))
    })
}

/// What the pictures come from.
pub struct Sources<'a> {
    pub library: &'a Library,
    pub shelf: &'a mut Shelf,
}

impl Sources<'_> {
    /// The picture of `clip` (module doc).
    fn picture(&mut self, ui: &Ui, clip: ClipId, size: Vec2) -> Shown {
        let own = self.shelf.picture(ui.ctx(), "", &Picture::Clip(clip), size);
        let game = library_id(clip).and_then(|clip| self.library.entry(clip));
        match (own, game.map(|entry| entry.sidecar.game.as_str().to_owned())) {
            (Shown::Missing, Some(game)) => {
                self.shelf.picture(ui.ctx(), "", &Picture::Game(game), size)
            }
            (own, _) => own,
        }
    }

    /// Paints it over `rect`, as `strong` as a fade has it.
    pub fn paints(&mut self, ui: &Ui, clip: ClipId, rect: Rect, strong: f32) {
        let Shown::Ready(texture, size) = self.picture(ui, clip, rect.size()) else { return };
        let uv = cover_uv(rect.aspect_ratio(), size.x / size.y.max(1.0));
        let picture = Image::new((texture, rect.size())).uv(uv).corner_radius(tokens::RADIUS_TILE);
        picture.tint(Color32::WHITE.gamma_multiply(strong)).paint_at(ui, rect);
    }

    fn name(&self, clip: ClipId) -> String {
        let entry = library_id(clip).and_then(|clip| self.library.entry(clip));
        entry.map_or_else(|| t!("a_clip").to_owned(), |entry| title(&entry.sidecar))
    }
}

/// Draws the row for the clips `open` on their way, `count` pictures of `size` ([`fits`]).
pub fn show(
    ui: &mut Ui,
    (slots, open): (&mut Slots, &[ClipUnderWay]),
    (count, size): (usize, Vec2),
    sources: &mut Sources<'_>,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.y), Sense::hover());
    let (pass, now) = (ui.ctx().cumulative_pass_nr(), ui.input(|input| input.time));
    slots.begin(pass, count);
    if slots.follow(open, count, now) {
        let turn = (slots.changed + STAYS - now).max(0.0);
        ui.ctx().request_repaint_after(Duration::from_secs_f64(turn));
    }
    let row = ui.scope_id().with("clips on their way");
    let mut left = rect.left();
    for (at, slot) in slots.own.iter_mut().enumerate().take(count) {
        let place = Rect::from_min_size(pos2(left, rect.top()), size);
        left += size.x + GAP;
        if let Some(next) = slot.next
            && !matches!(sources.picture(ui, next.id, size), Shown::Loading)
        {
            slot.turn(Some(next));
            slots.changed = now;
        }
        draw(ui, (row.with(at), place), slot, sources);
    }
}

fn draw(ui: &Ui, (id, rect): (Id, Rect), slot: &mut Slot, sources: &mut Sources<'_>) {
    // Every change turns the fade's end round.
    let is_odd = slot.turns % 2 == 1;
    let way = motion::fade(ui.ctx(), id, is_odd, motion::MEDIUM);
    let came = if is_odd { way } else { 1.0 - way };
    if came >= 1.0 {
        slot.before = None;
    }
    ui.painter().rect_filled(rect, tokens::RADIUS_TILE, theme::palette(ui.ctx()).field);
    if let Some(before) = slot.before {
        let is_under = slot.clip.is_some();
        paint(ui, rect, (before, if is_under { 1.0 } else { 1.0 - came }), sources);
    }
    let Some(clip) = slot.clip else { return };
    paint(ui, rect, (clip, came), sources);
    let name = sources.name(clip.id);
    let response = ui.interact(rect, id, Sense::hover());
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ProgressIndicator, true, &name);
        info.value = Some(f64::from(clip.part) * 100.0);
        info
    });
    response.on_hover_text(name);
}

/// A clip's picture and how far the clip is, both as `strong` as the fade has them.
fn paint(ui: &Ui, rect: Rect, (clip, strong): (Clip, f32), sources: &mut Sources<'_>) {
    sources.paints(ui, clip.id, rect, strong);
    let corner = tokens::RADIUS_TILE;
    let strip = rect.with_min_y(rect.bottom() - STRIP);
    let ground = Color32::from_black_alpha(STRIP_GROUND).gamma_multiply(strong);
    let corners = CornerRadius { nw: 0, ne: 0, sw: corner, se: corner };
    ui.painter().rect_filled(strip, corners, ground);
    let went = strip.with_max_x(strip.left() + strip.width() * clip.part);
    let end = if clip.part >= 1.0 { corner } else { 0 };
    // On a picture the ink is the dark palette's.
    let ink = theme::DARK.accent.gamma_multiply(strong);
    ui.painter().rect_filled(went, CornerRadius { se: end, ..corners }, ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1_000_000;

    fn on_the_way(clips: impl IntoIterator<Item = (u128, u64, u64)>) -> Vec<ClipUnderWay> {
        let own = |(id, bytes, done)| ClipUnderWay {
            clip: ClipId(id),
            bytes: bytes * MB,
            done: done * MB,
        };
        clips.into_iter().map(own).collect()
    }

    /// The slots after `open` at `now`, every picture being there at once: which clip each has.
    fn after(slots: &mut Slots, open: &[ClipUnderWay], now: f64) -> [u128; MOST] {
        slots.follow(open, MOST, now);
        for slot in &mut slots.own {
            if let Some(next) = slot.next {
                slot.turn(Some(next));
                slots.changed = now;
            }
        }
        std::array::from_fn(|at| slots.own[at].clip.map_or(0, |clip| clip.id.0))
    }

    #[test]
    fn a_slot_keeps_its_clip_and_one_changes_at_a_time() {
        let mut slots = Slots::default();
        let open =
            on_the_way([(1, 5, 0), (2, 900, 0), (3, 5, 0), (4, 700, 0), (5, 6, 0), (6, 5, 4)]);
        assert_eq!(
            after(&mut slots, &open, 0.0),
            [2, 4, 5, 3],
            "those with the most left, together"
        );
        // Clips 4, 5 and 3 are over within a moment, and eight others are on their way.
        let open = on_the_way([(2, 900, 90), (7, 5, 0), (8, 6, 0), (9, 7, 0), (10, 8, 0)]);
        assert_eq!(after(&mut slots, &open, 0.2), [2, 4, 5, 3], "not yet");
        assert!((slots.own[1].clip.unwrap().part - 1.0).abs() < 1e-6, "it went whole");
        assert_eq!(after(&mut slots, &open, 0.6), [2, 10, 5, 3], "one");
        assert_eq!(after(&mut slots, &open, 0.7), [2, 10, 5, 3], "and the next one after a while");
        assert_eq!(after(&mut slots, &open, 1.2), [2, 10, 9, 3]);
        assert!((slots.own[0].clip.unwrap().part - 0.1).abs() < 1e-6);
    }

    #[test]
    fn at_the_end_the_slots_empty_where_they_are() {
        let mut slots = Slots::default();
        let open = on_the_way([(1, 9, 0), (2, 8, 0), (3, 7, 0), (4, 6, 0)]);
        assert_eq!(after(&mut slots, &open, 0.0), [1, 2, 3, 4]);
        let open = on_the_way([(3, 7, 5)]);
        assert_eq!(after(&mut slots, &open, 1.0), [0, 2, 3, 4]);
        assert_eq!(after(&mut slots, &open, 2.0), [0, 0, 3, 4]);
        assert_eq!(after(&mut slots, &open, 3.0), [0, 0, 3, 0]);
        assert!(!slots.follow(&open, MOST, 4.0), "nothing waits for its turn");
        // A clip that is tried again takes an empty one.
        let open = on_the_way([(3, 7, 6), (2, 8, 0)]);
        assert_eq!(after(&mut slots, &open, 5.0), [2, 0, 3, 0]);
    }

    #[test]
    fn four_pictures_or_two_or_none() {
        for (width, count) in [(1400.0, 4), (740.0, 4), (418.0, 2), (290.0, 0)] {
            let fits = fits(width);
            assert_eq!(fits.map_or(0, |(count, _)| count), count, "{width}");
            assert!(fits.is_none_or(|(_, size)| size.x >= LEAST && size.y <= TALLEST), "{width}");
        }
    }
}
