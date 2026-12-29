//! Which clips leave this PC by themselves, and what happens to the video once its copy is proven
//! ([`cards`]):
//!
//! - **What goes** (the add-on names it): the age a clip reaches before it goes (a count of days,
//!   weeks or months) and the kinds: auto clips, the user's own clips and edits, long recordings. A
//!   line under them says that the recorded input goes along with a clip.
//! - **After the copy** (the add-on names it), only once a place is set up: keep the video on this
//!   PC (the default) or remove it once the copy is proven. Picking Remove first says what it does,
//!   with the add-on's confirmation and "Keep" under it; only the confirmation sets it.

use backspin::prelude::*;
use backspin::storage::{AgeUnit, Rules};

use crate::{Place, Words};

/// The age a count may say; each unit has its own most ([`AgeUnit::most`]).
const AGE: std::ops::RangeInclusive<f64> = 1.0..=3650.0;

/// The cards (module doc), the second only when `is_set_up`.
pub fn cards<T: Place>(place: &T, is_set_up: bool) -> Vec<View> {
    let rules = place.page().chosen.read(|chosen| chosen.rules.clone());
    let words = T::words();
    let mut cards = vec![what::<T>(&rules, &words)];
    if is_set_up {
        let asks = place.page().form.read(|form| form.asks_remove);
        cards.push(after::<T>(&rules, asks, &words));
    }
    cards
}

fn change<T: Place>(place: &T, change: impl FnOnce(&mut Rules)) {
    place.page().change(|chosen| change(&mut chosen.rules));
}

fn what<T: Place>(rules: &Rules, words: &Words) -> View {
    let units = [t!("age.days"), t!("age.weeks"), t!("age.months")];
    let unit = AgeUnit::ALL.iter().position(|unit| *unit == rules.after.unit);
    let age = row((
        number(&f64::from(rules.after.count), AGE)
            .named(t!("rules.age"))
            .signs(t!("rules.younger"), t!("rules.older"))
            .on_change(aged::<T>),
        select(units, unit).named(t!("rules.unit")).on_change(measured_in::<T>),
    ));
    let kind = |label: &'static str, is_on, set: fn(&mut Rules, bool)| {
        let changed = move |place: &T, is_on: bool| change(place, |rules| set(rules, is_on));
        setting(label, switch(is_on).on_change(changed)).one_line()
    };
    section(
        words.what,
        card((
            setting(words.age, age).one_line(),
            kind(t!("rules.auto_clips"), rules.auto_clips, |own, is_on| own.auto_clips = is_on),
            kind(t!("rules.own_clips"), rules.own_clips, |own, is_on| own.own_clips = is_on),
            kind(t!("rules.recordings"), rules.recordings, |own, is_on| own.recordings = is_on),
            message(t!("rules.input_too")),
        )),
    )
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "within `AGE`")]
fn aged<T: Place>(place: &T, count: f64) {
    change(place, |rules| {
        rules.after.count = (count as u32).clamp(1, rules.after.unit.most());
    });
}

fn measured_in<T: Place>(place: &T, unit: usize) {
    change(place, |rules| {
        rules.after.unit = AgeUnit::ALL.get(unit).copied().unwrap_or_default();
        rules.after.count = rules.after.count.min(rules.after.unit.most());
    });
}

fn after<T: Place>(rules: &Rules, asks: bool, words: &Words) -> View {
    let choices = [t!("rules.keep"), t!("rules.remove")];
    let chosen = usize::from(rules.frees_space || asks);
    let video = select(choices, chosen).named(t!("rules.video")).on_change(picked::<T>);
    let explained = || message(words.remove_explained);
    let below: Vec<View> = match (rules.frees_space, asks) {
        (true, _) => vec![explained()],
        (false, true) => vec![
            explained().tone(Tone::Warning),
            setting(
                words.question,
                row((
                    button(t!("rules.keep_after_all")).on_click(keeps::<T>),
                    button(words.confirm).danger().on_click(removes::<T>),
                )),
            )
            .one_line(),
        ],
        (false, false) => vec![message(words.kept)],
    };
    section(words.after, card((setting(t!("rules.video"), video).one_line(), below)))
}

fn picked<T: Place>(place: &T, at: usize) {
    place.page().form.update(|form| form.asks_remove = at == 1);
    if at == 0 {
        change(place, |rules| rules.frees_space = false);
    }
}

fn keeps<T: Place>(place: &T) {
    place.page().form.update(|form| form.asks_remove = false);
}

fn removes<T: Place>(place: &T) {
    keeps(place);
    change(place, |rules| rules.frees_space = true);
}
