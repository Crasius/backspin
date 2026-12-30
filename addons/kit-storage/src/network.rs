//! The Network and Upload hours cards of a place beyond the user's line ([`cards`]). Each row holds
//! one kind of control, so the card's controls stand in one column:
//!
//! - **Limit upload speed:** a switch, off unless the user turns it on; while on, "Upload at most"
//!   with the rate typed or stepped in a unit the user picks. A test never sets it: the limit is the
//!   user's alone.
//! - **Your upload speed:** the line's upload speed, typed in the same control; until the user types
//!   it, the speed test's (the rate to the place over the uploads' connections, so at most what the
//!   place takes). Uploads go only while [`Line::FREE`] percent of it is free.
//! - **Speed test:** [`crate::speed`].
//! - **Upload on metered connections:** a switch.
//! - **Upload hours:** any time, or windows of days and hours; each window has its days, its start
//!   and its end hour and a remove button.

use std::ops::RangeInclusive;

use backspin::prelude::*;
use backspin::storage::{Days, Hours, Line, StorageState};

use crate::{Place, Words, speed};

/// The limit a switched-on limit starts at (our own number; the user types the line's own).
const LIMIT_START: u64 = 50_000_000;
/// The window the hours start with: the night.
const NIGHT: Hours = Hours { days: Days::EVERY, from: 22 * 60, to: 7 * 60 };
/// The days a window can have, in the order of the list.
const DAY_CHOICES: [Days; 3] = [Days::EVERY, Days::WEEKDAYS, Days::WEEKENDS];

/// Both cards (module doc) for a place that does what `storage_state` says.
pub fn cards<T: Place>(place: &T, storage_state: &StorageState) -> Vec<View> {
    let line = place.page().chosen.read(|chosen| chosen.line.clone());
    let words = T::words();
    let metered_switch = switch(line.metered).on_change(allow_metered::<T>);
    let network_card = card((
        limit_rows::<T>(&line),
        line_speed_row::<T>(&line, storage_state, &words),
        speed::rows(place, &storage_state.speed, &words),
        setting(t!("network.metered"), metered_switch).one_line(),
    ));
    let paused_note = storage_state.is_paused.then(|| message(t!("network.paused")));
    vec![
        section(t!("network.title"), (network_card, paused_note)),
        section(t!("hours.title"), card(hours_rows::<T>(&line.hours))),
    ]
}

/// The limit's switch and, while it is on, its rate.
fn limit_rows<T: Place>(line: &Line) -> Vec<View> {
    let limit_switch = switch(line.most.is_some()).on_change(switch_limit::<T>);
    let mut rows = vec![setting(t!("network.limit"), limit_switch).one_line()];
    if let Some(limit) = line.most {
        let limit_field = rate_field::<T>(limit, |line, rate| line.most = Some(rate))
            .named(t!("network.limit_name"))
            .signs(t!("network.slower"), t!("network.faster"));
        rows.push(setting(t!("network.at_most"), limit_field).one_line());
    }
    rows
}

/// The speed the user typed, else the one the test found.
fn line_speed_row<T: Place>(line: &Line, storage_state: &StorageState, words: &Words) -> View {
    let hint = if line.speed.is_some() { &words.typed } else { &words.tested };
    let tested_speed = storage_state.speed.found.map(|found| found.upload);
    let speed = line.speed.or(tested_speed).unwrap_or(Line::UNKNOWN);
    let speed_field = rate_field::<T>(speed, |line, rate| line.speed = Some(rate))
        .named(t!("network.line"))
        .signs(t!("network.lower"), t!("network.higher"));
    setting(t!("network.speed"), speed_field).hint(hint).one_line()
}

/// A field for a rate of the line, in bits a second. `set` puts the new one where it belongs.
#[expect(clippy::cast_precision_loss, reason = "a line's rate, far below 2^52")]
fn rate_field<T: Place>(rate_now: u64, set: fn(&mut Line, u64)) -> View<f64> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "within `rate_range`"
    )]
    let keep_rate = move |place: &T, rate: f64| change_line(place, |line| set(line, rate as u64));
    rate(&(rate_now as f64), rate_range()).on_change(keep_rate)
}

#[expect(clippy::cast_precision_loss, reason = "rates of a line, far below 2^52")]
const fn rate_range() -> RangeInclusive<f64> {
    let (slowest, fastest) = Line::SPEED;
    slowest as f64..=fastest as f64
}

/// A row for each window, and one to add another.
fn hours_rows<T: Place>(windows: &[Hours]) -> Vec<View> {
    if windows.is_empty() {
        let set_button = button(t!("hours.set")).on_click(add_window::<T>);
        return vec![setting(t!("hours.any"), set_button).hint(t!("hours.any_note")).one_line()];
    }
    let numbered = windows.iter().enumerate();
    let mut rows: Vec<View> =
        numbered.map(|(index, window)| window_row::<T>(index, *window)).collect();
    if windows.len() < Line::HOURS {
        let add_button = button(t!("hours.add")).quiet().icon(Icon::PLUS).on_click(add_window::<T>);
        rows.push(setting("", add_button).one_line());
    }
    rows
}

fn window_row<T: Place>(index: usize, window: Hours) -> View {
    let label = if index == 0 { t!("hours.between") } else { "" };
    let day_names = [t!("hours.every_day"), t!("hours.weekdays"), t!("hours.weekends")];
    let chosen_days = DAY_CHOICES.iter().position(|days| *days == window.days).unwrap_or(0);
    let pick_days = move |place: &T, choice: usize| {
        if let Some(days) = DAY_CHOICES.get(choice) {
            change_window(place, index, |window| window.days = *days);
        }
    };
    let controls = row((
        select(day_names, chosen_days)
            .named(t!("hours.name", number = index + 1))
            .on_change(pick_days),
        hour_field::<T>(index, window.from, |window, minute| window.from = minute)
            .signs(t!("hours.earlier_start"), t!("hours.later_start")),
        hour_field::<T>(index, window.to, |window, minute| window.to = minute)
            .signs(t!("hours.earlier_end"), t!("hours.later_end")),
        button("").icon(Icon::X).named(t!("hours.remove")).on_click(remove_window::<T>.with(index)),
    ));
    setting(label, controls).one_line()
}

/// The start or the end of a window, in minutes from midnight. `set` puts the new one there.
fn hour_field<T: Place>(index: usize, minute_now: u16, set: fn(&mut Hours, u16)) -> View<f64> {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "of a day")]
    let keep_minute = move |place: &T, minute: f64| {
        change_window(place, index, |window| set(window, minute as u16));
    };
    hour(minute_now).on_change(keep_minute)
}

fn switch_limit<T: Place>(place: &T, is_on: bool) {
    change_line(place, |line| line.most = is_on.then_some(LIMIT_START));
}

fn allow_metered<T: Place>(place: &T, is_on: bool) {
    change_line(place, |line| line.metered = is_on);
}

fn add_window<T: Place>(place: &T) {
    change_line(place, |line| line.hours.push(NIGHT));
}

fn remove_window<T: Place>(place: &T, index: usize) {
    change_line(place, |line| {
        if index < line.hours.len() {
            line.hours.remove(index);
        }
    });
}

fn change_window<T: Place>(place: &T, index: usize, change: impl FnOnce(&mut Hours)) {
    change_line(place, |line| {
        if let Some(window) = line.hours.get_mut(index) {
            change(window);
        }
    });
}

fn change_line<T: Place>(place: &T, change: impl FnOnce(&mut Line)) {
    place.page().change_chosen(|chosen| change(&mut chosen.line));
}
