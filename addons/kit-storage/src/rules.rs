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
use backspin::storage::{Age, AgeUnit, Rules};

use crate::{Place, Words};

/// The age a count may say; each unit has its own most ([`AgeUnit::most`]).
const AGE: std::ops::RangeInclusive<f64> = 1.0..=3650.0;

/// The places of "Keep on this PC" and "Remove from this PC" in their list.
const KEEP: usize = 0;
const REMOVE: usize = 1;

/// The cards (module doc), the second only when `is_set_up`.
pub fn cards<T: Place>(place: &T, is_set_up: bool) -> Vec<View> {
    let rules = place.page().chosen.read(|chosen| chosen.rules.clone());
    let words = T::words();
    let mut cards = vec![what_goes::<T>(&rules, &words)];
    if is_set_up {
        let is_asking = place.page().form.read(|form| form.is_asking_to_remove);
        cards.push(after_the_copy::<T>(&rules, is_asking, &words));
    }
    cards
}

fn what_goes<T: Place>(rules: &Rules, words: &Words) -> View {
    let kinds = (
        kind_row::<T>(t!("rules.auto_clips"), rules.auto_clips, |rules, is_on| {
            rules.auto_clips = is_on;
        }),
        kind_row::<T>(t!("rules.own_clips"), rules.own_clips, |rules, is_on| {
            rules.own_clips = is_on;
        }),
        kind_row::<T>(t!("rules.recordings"), rules.recordings, |rules, is_on| {
            rules.recordings = is_on;
        }),
    );
    let age_row = setting(words.age, age_controls::<T>(rules.after)).one_line();
    section(words.what, card((age_row, kinds, message(t!("rules.input_too")))))
}

fn age_controls<T: Place>(age: Age) -> View {
    let units = [t!("age.days"), t!("age.weeks"), t!("age.months")];
    let chosen_unit = AgeUnit::ALL.iter().position(|unit| *unit == age.unit);
    row((
        number(&f64::from(age.count), AGE)
            .named(t!("rules.age"))
            .signs(t!("rules.younger"), t!("rules.older"))
            .on_change(set_age_count::<T>),
        select(units, chosen_unit).named(t!("rules.unit")).on_change(pick_age_unit::<T>),
    ))
}

/// The switch of one kind of clips. `set` puts the user's answer into the rules.
fn kind_row<T: Place>(label: &'static str, is_on: bool, set: fn(&mut Rules, bool)) -> View {
    let keep_answer = move |place: &T, is_on: bool| change_rules(place, |rules| set(rules, is_on));
    setting(label, switch(is_on).on_change(keep_answer)).one_line()
}

fn after_the_copy<T: Place>(rules: &Rules, is_asking: bool, words: &Words) -> View {
    let choices = [t!("rules.keep"), t!("rules.remove")];
    let chosen = if rules.frees_space || is_asking { REMOVE } else { KEEP };
    let video_list =
        select(choices, chosen).named(t!("rules.video")).on_change(pick_keep_or_remove::<T>);
    let explanation = if rules.frees_space {
        vec![message(words.remove_explained)]
    } else if is_asking {
        remove_question::<T>(words)
    } else {
        vec![message(words.kept)]
    };
    let video_row = setting(t!("rules.video"), video_list).one_line();
    section(words.after, card((video_row, explanation)))
}

fn remove_question<T: Place>(words: &Words) -> Vec<View> {
    let answers = row((
        button(t!("rules.keep_after_all")).on_click(close_question::<T>),
        button(words.confirm).danger().on_click(confirm_remove::<T>),
    ));
    vec![
        message(words.remove_explained).tone(Tone::Warning),
        setting(words.question, answers).one_line(),
    ]
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "within `AGE`")]
fn set_age_count<T: Place>(place: &T, count: f64) {
    change_rules(place, |rules| {
        rules.after.count = (count as u32).clamp(1, rules.after.unit.most());
    });
}

fn pick_age_unit<T: Place>(place: &T, choice: usize) {
    change_rules(place, |rules| {
        rules.after.unit = AgeUnit::ALL.get(choice).copied().unwrap_or_default();
        rules.after.count = rules.after.count.min(rules.after.unit.most());
    });
}

fn pick_keep_or_remove<T: Place>(place: &T, choice: usize) {
    place.page().form.update(|form| form.is_asking_to_remove = choice == REMOVE);
    if choice == KEEP {
        change_rules(place, |rules| rules.frees_space = false);
    }
}

fn close_question<T: Place>(place: &T) {
    place.page().form.update(|form| form.is_asking_to_remove = false);
}

fn confirm_remove<T: Place>(place: &T) {
    close_question(place);
    change_rules(place, |rules| rules.frees_space = true);
}

fn change_rules<T: Place>(place: &T, change: impl FnOnce(&mut Rules)) {
    place.page().change_chosen(|chosen| change(&mut chosen.rules));
}
