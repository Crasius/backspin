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

#[expect(clippy::cast_precision_loss, reason = "rates of a line, far below 2^52")]
const fn range() -> RangeInclusive<f64> {
    let (low, high) = Line::SPEED;
    low as f64..=high as f64
}

/// Both cards (module doc) for a place that does `own`.
pub fn cards<T: Place>(place: &T, own: &StorageState) -> Vec<View> {
    let line = place.page().chosen.read(|chosen| chosen.line.clone());
    let words = T::words();
    let network = section(
        t!("network.title"),
        (
            card((
                limit::<T>(&line),
                known_speed::<T>(&line, own, &words),
                speed::rows(place, &own.speed, &words),
                setting(t!("network.metered"), switch(line.metered).on_change(metered::<T>))
                    .one_line(),
            )),
            own.is_paused.then(|| message(t!("network.paused"))),
        ),
    );
    vec![network, section(t!("hours.title"), card(hours::<T>(&line.hours)))]
}

fn change<T: Place>(place: &T, change: impl FnOnce(&mut Line)) {
    place.page().change(|chosen| change(&mut chosen.line));
}

#[expect(clippy::cast_precision_loss, reason = "a line's rate, far below 2^52")]
fn rate_of<T: Place>(bits: u64, set: fn(&mut Line, u64)) -> View<f64> {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "within `range`")]
    let changed = move |place: &T, bits: f64| change(place, |line| set(line, bits as u64));
    rate(&(bits as f64), range()).on_change(changed)
}

/// The limit's switch and, while it is on, its rate.
fn limit<T: Place>(line: &Line) -> Vec<View> {
    let is_on = switch(line.most.is_some()).on_change(limited::<T>);
    let mut rows = vec![setting(t!("network.limit"), is_on).one_line()];
    rows.extend(line.most.map(|most| {
        let rate = rate_of::<T>(most, |line, bits| line.most = Some(bits))
            .named(t!("network.limit_name"))
            .signs(t!("network.slower"), t!("network.faster"));
        setting(t!("network.at_most"), rate).one_line()
    }));
    rows
}

fn limited<T: Place>(place: &T, is_on: bool) {
    change(place, |line| line.most = is_on.then_some(LIMIT_START));
}

fn known_speed<T: Place>(line: &Line, own: &StorageState, words: &Words) -> View {
    let hint = if line.speed.is_some() { &words.typed } else { &words.tested };
    let found = own.speed.found.map(|found| found.upload);
    let rate = rate_of::<T>(line.speed.or(found).unwrap_or(Line::UNKNOWN), |line, bits| {
        line.speed = Some(bits);
    })
    .named(t!("network.line"))
    .signs(t!("network.lower"), t!("network.higher"));
    setting(t!("network.speed"), rate).hint(hint).one_line()
}

fn metered<T: Place>(place: &T, is_on: bool) {
    change(place, |line| line.metered = is_on);
}

/// A row for each window, and one to add another.
fn hours<T: Place>(own: &[Hours]) -> Vec<View> {
    if own.is_empty() {
        let set = button(t!("hours.set")).on_click(add::<T>);
        return vec![setting(t!("hours.any"), set).hint(t!("hours.any_note")).one_line()];
    }
    let mut rows: Vec<View> =
        own.iter().enumerate().map(|(at, window)| window_row::<T>(at, *window)).collect();
    if own.len() < Line::HOURS {
        let more = button(t!("hours.add")).quiet().icon(Icon::PLUS).on_click(add::<T>);
        rows.push(setting("", more).one_line());
    }
    rows
}

fn window_row<T: Place>(at: usize, window: Hours) -> View {
    let sets = [Days::EVERY, Days::WEEKDAYS, Days::WEEKENDS];
    let names = [t!("hours.every_day"), t!("hours.weekdays"), t!("hours.weekends")];
    let label = if at == 0 { t!("hours.between") } else { "" };
    let days = move |place: &T, set: usize| {
        change(place, |line| {
            if let (Some(own), Some(days)) = (line.hours.get_mut(at), sets.get(set)) {
                own.days = *days;
            }
        });
    };
    let row = row((
        select(names, sets.iter().position(|set| *set == window.days).unwrap_or(0))
            .named(t!("hours.name", number = at + 1))
            .on_change(days),
        end_of::<T>(at, window.from, |own, minute| own.from = minute)
            .signs(t!("hours.earlier_start"), t!("hours.later_start")),
        end_of::<T>(at, window.to, |own, minute| own.to = minute)
            .signs(t!("hours.earlier_end"), t!("hours.later_end")),
        button("").icon(Icon::X).named(t!("hours.remove")).on_click(remove::<T>.with(at)),
    ));
    setting(label, row).one_line()
}

/// An end of the window `at`.
fn end_of<T: Place>(at: usize, minute: u16, set: fn(&mut Hours, u16)) -> View<f64> {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "of a day")]
    let changed = move |place: &T, minute: f64| {
        change(place, |line| {
            if let Some(own) = line.hours.get_mut(at) {
                set(own, minute as u16);
            }
        });
    };
    hour(minute).on_change(changed)
}

fn add<T: Place>(place: &T) {
    change(place, |line| line.hours.push(NIGHT));
}

fn remove<T: Place>(place: &T, at: usize) {
    change(place, |line| {
        if at < line.hours.len() {
            line.hours.remove(at);
        }
    });
}
