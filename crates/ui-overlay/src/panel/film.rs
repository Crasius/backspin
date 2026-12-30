//! The inspector's rows of a film (`crate::film`): how large it is, its corners, from when to when it shows and
//! whether it lies over the next one of the stack or under it.
//!
//! - **Its time** begins and ends where the clip stands: the user goes there and presses, so no time is
//!   typed. "Whole clip" takes both away. In a look for a game or for all games no clip stands there, so both
//!   are sliders over the first minute, and the end's last stop is the clip's own end.
//! - **The size** stops where the picture has no more room for it, and never pushes it beside the picture.
//! - **Its file** is the caller's: another one, and taking it away ([`Asked`]). Why another one did not come
//!   stands under the buttons.

use bsp_i18n::t;
use bsp_model::clip::overlay::PLACE_UNIT;
use bsp_model::clip::overlay::films::{Film, FilmId};
use bsp_model::time::TimeSpan;
use egui::{Rect, Sense, Ui, pos2, vec2};
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::buttons::{self, Button};
use ui_widgets::time_text::tenths;

use super::{
    GAP, ROW, float, hairline, percent, range, row, section_foot, section_head, slide, whole,
};
use crate::adding::Adding;
use crate::film::{self, Lies};
use crate::{Ctx, Target, rules};

/// The least of the picture's height a film takes, and the most, in percent.
const SIZES: (u32, u32) = (5, 100);

/// The stops of a look's sliders: a minute in half seconds (ours).
const LOOKS_STEPS: u32 = 120;
const STEPS_A_SECOND: f64 = 2.0;
/// The end of one in a look that shows until the clip ends: later than any clip does.
const NO_END: TimeSpan = TimeSpan::from_secs(86_400);

/// What the user wants done with a film's file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Change,
    Remove,
}

/// The rows of the film `id` (module doc); `adding` is the picture on its way.
pub fn show<T: Target, W>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    adding: &Adding<W>,
    id: FilmId,
) -> Option<Asked> {
    let film = ctx.target.overlay().films.get(id)?.clone();
    let mut now = film.clone();
    looks(ui, ctx, &mut now);
    time(ui, ctx, &mut now);
    if now != film {
        ctx.target.change(|overlay| {
            if let Some(own) = overlay.films.get_mut(id) {
                *own = now;
            }
        });
    }
    let asked = acts(ui, ctx, id, !adding.is_busy());
    if let Some(why) = adding.failure(Some(id)) {
        super::refused(ui, &why.said(), 0.0, 0.0);
    }
    section_foot(ui);
    asked
}

fn looks<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, film: &mut Film) {
    let extent = rules::film_extent(film);
    let before = u32::from(film.place.percent_of(PLACE_UNIT));
    let mut size = float(before);
    let (name, words) = (t!("film.size"), percent(before));
    row(ui, name, |ui| slide(ui, ctx.sliders, (name, &words), &mut size, (range(SIZES), 1.0)));
    let picture = ctx.edit.canvas.fit.filter(|_| whole(size) != before);
    if let Some(picture) = picture {
        let to = u16::try_from(whole(size)).unwrap_or(100);
        film.place = rules::scaled(film.place, extent, to, picture);
    }
    let mut round = f32::from(film.round);
    let (name, words) = (t!("film.corners"), percent(u32::from(film.round)));
    row(ui, name, |ui| slide(ui, ctx.sliders, (name, &words), &mut round, (0.0..=100.0, 1.0)));
    film.round = u8::try_from(whole(round)).unwrap_or(100);
    ui.add_space(GAP);
}

fn time<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, film: &mut Film) {
    let Some((at, length)) = ctx.films.at else {
        time_of_a_look(ui, ctx, film);
        return;
    };
    let whole = [TimeSpan::ZERO, length];
    let is_whole = time_head(ui, film);
    // One from a look may end after this clip.
    let [from, to] = film.shown.unwrap_or(whole).map(|at| at.min(length));
    let halves = halves(ui, TypeRole::Small.size() + GAP + ROW);
    let from_here = end(ui, halves[0], (t!("film.from"), from), (t!("film.from_here"), at < to));
    let to_here = end(ui, halves[1], (t!("film.to"), to), (t!("film.to_here"), at > from));
    if from_here {
        film.shown = Some([at, to]);
    }
    if to_here {
        film.shown = Some([from, at]);
    }
    if is_whole || film.shown == Some(whole) {
        film.shown = None;
    }
    section_foot(ui);
}

/// The head of the section; whether the user wants it to show on the whole clip.
fn time_head(ui: &mut Ui, film: &Film) -> bool {
    let mut is_whole = false;
    section_head(ui, t!("film.time"), false, |ui| {
        let words = t!("film.whole");
        let right = ui.max_rect().right_center();
        is_whole =
            buttons::inline_action(ui, right, (words, words), film.shown.is_some()).clicked();
    });
    is_whole
}

/// The time in a look, which no clip stands under (module doc).
fn time_of_a_look<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, film: &mut Film) {
    let is_whole = time_head(ui, film);
    let [from, to] = film.shown.unwrap_or([TimeSpan::ZERO, NO_END]);
    let mut stop = |name: &str, at: TimeSpan| {
        let last = float(LOOKS_STEPS);
        let has_end = at < step_at(LOOKS_STEPS);
        let words = if has_end { tenths(at) } else { t!("film.end").to_owned() };
        let stands = ui_theme::narrow(at.as_secs_f64() * STEPS_A_SECOND).min(last);
        let mut to = stands;
        let is_moved =
            row(ui, name, |ui| slide(ui, ctx.sliders, (name, &words), &mut to, (0.0..=last, 1.0)));
        (is_moved && (to - stands).abs() >= 0.5).then(|| whole(to))
    };
    let (began, ended) = (stop(t!("film.from"), from), stop(t!("film.to"), to));
    section_foot(ui);
    if let Some(at) = began {
        let from = step_at(at.min(LOOKS_STEPS - 1));
        film.shown = Some([from, to.max(from + step_at(1))]);
    }
    if let Some(at) = ended {
        let to = if at >= LOOKS_STEPS { NO_END } else { step_at(at.max(1)) };
        film.shown = Some([from.min(to - step_at(1)), to]);
    }
    if is_whole || film.shown == Some([TimeSpan::ZERO, NO_END]) {
        film.shown = None;
    }
}

/// The time at the stop `step` of a look's sliders.
fn step_at(step: u32) -> TimeSpan {
    TimeSpan::from_millis(i64::from(step) * 500)
}

/// One end of the time: what it is, where it stands and the button that brings it here.
fn end(
    ui: &mut Ui,
    rect: Rect,
    (name, at): (&str, TimeSpan),
    (words, is_free): (&str, bool),
) -> bool {
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Small.font();
    let says = format!("{name}  {}", tenths(at));
    let line = text::line(ui, &says, font, palette.text_secondary, rect.width());
    ui.painter().galley(rect.min, line, palette.text_secondary);
    let button = Rect::from_min_max(pos2(rect.left(), rect.bottom() - ROW), rect.max);
    pressed(ui, button, Button::secondary(words), is_free)
}

/// What the user does with the whole of it: over the next one or under it, another file, away.
fn acts<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    id: FilmId,
    may_change: bool,
) -> Option<Asked> {
    hairline(ui);
    ui.add_space(tokens::SPACE_M);
    let stack = film::stack(ctx.layers, &ctx.target.overlay().films);
    let own = stack.iter().position(|own| *own == Lies::Film(id)).unwrap_or(0);
    let row = halves(ui, ROW);
    let back = pressed(ui, row[0], Button::secondary(t!("film.back")), own > 0);
    let forward = Button::secondary(t!("film.forward"));
    let forward = pressed(ui, row[1], forward, own + 1 < stack.len());
    if back || forward {
        let names = ctx.layers.names();
        ctx.target.change(|overlay| overlay.films.step(id, &names, forward));
    }
    let row = halves(ui, ROW);
    let change = pressed(ui, row[0], Button::secondary(t!("film.change")), may_change);
    let remove = pressed(ui, row[1], Button::secondary(t!("film.remove")), true);
    match (change, remove) {
        (true, _) => Some(Asked::Change),
        (_, true) => Some(Asked::Remove),
        _ => None,
    }
}

/// Two places beside each other over the whole width, `height` high.
fn halves(ui: &mut Ui, height: f32) -> [Rect; 2] {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let half = (rect.width() - GAP) / 2.0;
    [0.0, half + GAP]
        .map(|left| Rect::from_min_size(rect.min + vec2(left, 0.0), vec2(half, height)))
}

fn pressed(ui: &mut Ui, rect: Rect, button: Button<'_>, is_free: bool) -> bool {
    let height = tokens::ROW_CONTROL;
    let at = Rect::from_center_size(rect.center(), vec2(rect.width(), height));
    ui_widgets::within(ui, at, |ui| {
        ui.add_enabled_ui(is_free, |ui| button.min_width(rect.width()).show(ui)).inner
    })
    .clicked()
}
