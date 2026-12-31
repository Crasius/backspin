//! The cards of a place beyond the user's line. Each row holds one kind of control, so the controls
//! of a card stand in one column. [`NetworkCard`]:
//!
//! - **Limit upload speed:** a switch, off unless the user turns it on; while on, "Upload at most"
//!   with the rate typed or stepped in a unit the user picks. A test never sets it: the limit is the
//!   user's alone.
//! - **Your upload speed:** the line's upload speed, typed in the same control; until the user types
//!   it, the speed test's (the rate to the place over the uploads' connections, so at most what the
//!   place takes). Uploads go only while [`Line::FREE`] percent of it is free.
//! - **Speed test:** [`crate::speed`].
//! - **Upload on metered connections:** a switch.
//!
//! [`HoursCard`]: any time, or windows of days and hours; each window has its days, its start and its
//! end hour and a remove button ([`WindowRow`]).

use std::ops::RangeInclusive;

use backspin::prelude::*;
use backspin::storage::{self, Days, Hours, Line, Speed};

use crate::{Chosen, Words, speed};

/// The limit a switched-on limit starts at (our own number; the user types the line's own).
const LIMIT_START: u64 = 50_000_000;
/// The window the hours start with: the night.
const NIGHT: Hours = Hours { days: Days::EVERY, from: 22 * 60, to: 7 * 60 };
/// The days a window can have, in the order of the list.
const DAY_CHOICES: [Days; 3] = [Days::EVERY, Days::WEEKDAYS, Days::WEEKENDS];

/// How much of the user's line the uploads take (module doc).
#[component]
pub struct NetworkCard {
    chosen: Binding<Chosen>,
    words: Words,
}

impl Component for NetworkCard {
    fn view(&self) -> View {
        let storage_state = storage::state();
        let line = self.chosen.read(|chosen| chosen.line.clone());
        let metered_switch = switch(line.metered).on_change(Self::allow_metered);
        let rows = (
            limit_rows(&line),
            line_speed_row(&line, &storage_state.speed, &self.words),
            speed::rows(&storage_state.speed, &self.words),
            setting(t!("network.metered"), metered_switch).one_line(),
        );
        let paused_note = storage_state.is_paused.then(|| message(t!("network.paused")));
        section(t!("network.title"), (card(rows), paused_note))
    }
}

impl NetworkCard {
    fn switch_limit(&self, is_on: bool) {
        self.chosen.update(|chosen| chosen.line.most = is_on.then_some(LIMIT_START));
    }

    fn set_limit(&self, rate: f64) {
        self.chosen.update(|chosen| chosen.line.most = Some(whole_bits(rate)));
    }

    fn set_line_speed(&self, rate: f64) {
        self.chosen.update(|chosen| chosen.line.speed = Some(whole_bits(rate)));
    }

    fn allow_metered(&self, is_on: bool) {
        self.chosen.update(|chosen| chosen.line.metered = is_on);
    }
}

/// The limit's switch and, while it is on, its rate.
fn limit_rows(line: &Line) -> Vec<View> {
    let limit_switch = switch(line.most.is_some()).on_change(NetworkCard::switch_limit);
    let mut rows = vec![setting(t!("network.limit"), limit_switch).one_line()];
    if let Some(limit) = line.most {
        let limit_field = rate_field(limit)
            .named(t!("network.limit_name"))
            .signs(t!("network.slower"), t!("network.faster"))
            .on_change(NetworkCard::set_limit);
        rows.push(setting(t!("network.at_most"), limit_field).one_line());
    }
    rows
}

/// The speed the user typed, else the one the test found.
fn line_speed_row(line: &Line, test: &Speed, words: &Words) -> View {
    let hint =
        if line.speed.is_some() { &words.typed_speed_hint } else { &words.tested_speed_hint };
    let tested_speed = test.found.map(|found| found.upload);
    let speed = line.speed.or(tested_speed).unwrap_or(Line::UNKNOWN);
    let speed_field = rate_field(speed)
        .named(t!("network.line"))
        .signs(t!("network.lower"), t!("network.higher"))
        .on_change(NetworkCard::set_line_speed);
    setting(t!("network.speed"), speed_field).hint(hint).one_line()
}

/// A field for a rate of the line, in bits a second.
#[expect(clippy::cast_precision_loss, reason = "rates of a line, far below 2^52")]
fn rate_field(bits_per_second: u64) -> View<f64> {
    let (slowest, fastest) = Line::SPEED;
    let range: RangeInclusive<f64> = slowest as f64..=fastest as f64;
    rate(&(bits_per_second as f64), range)
}

/// What a [`rate_field`] says, as a line keeps it.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "within the field's range"
)]
const fn whole_bits(rate: f64) -> u64 {
    rate as u64
}

/// At which hours clips go (module doc).
#[component]
pub struct HoursCard {
    chosen: Binding<Chosen>,
}

impl Component for HoursCard {
    fn view(&self) -> View {
        let windows = self.chosen.read(|chosen| chosen.line.hours.clone());
        section(t!("hours.title"), card(hours_rows(&windows)))
    }
}

impl HoursCard {
    fn add_window(&self) {
        self.chosen.update(|chosen| chosen.line.hours.push(NIGHT));
    }

    fn change_window(&self, index: usize, changed: Hours) {
        self.chosen.update(|chosen| {
            if let Some(window) = chosen.line.hours.get_mut(index) {
                *window = changed;
            }
        });
    }

    fn remove_window(&self, index: usize) {
        self.chosen.update(|chosen| {
            if index < chosen.line.hours.len() {
                chosen.line.hours.remove(index);
            }
        });
    }
}

/// A row for each window, and one to add another.
fn hours_rows(windows: &[Hours]) -> Vec<View> {
    if windows.is_empty() {
        let set_button = button(t!("hours.set")).on_click(HoursCard::add_window);
        return vec![setting(t!("hours.any"), set_button).hint(t!("hours.any_note")).one_line()];
    }
    let row_of = |(index, window): (usize, &Hours)| {
        WindowRow::new(index, *window)
            .on_change(HoursCard::change_window.with(index))
            .on_remove(HoursCard::remove_window.with(index))
    };
    let mut rows = each(windows.iter().enumerate(), |(index, _)| *index, row_of);
    if windows.len() < Line::HOURS {
        let add_button =
            button(t!("hours.add")).quiet().icon(Icon::PLUS).on_click(HoursCard::add_window);
        rows.push(setting("", add_button).one_line());
    }
    rows
}

/// One window of days and hours in which clips go.
#[component]
struct WindowRow {
    index: usize,
    window: Hours,
    on_change: Output<Hours>,
    on_remove: Output,
}

impl Component for WindowRow {
    fn view(&self) -> View {
        let label = if self.index == 0 { t!("hours.between") } else { "" };
        let day_names = [t!("hours.every_day"), t!("hours.weekdays"), t!("hours.weekends")];
        let chosen_days = DAY_CHOICES.iter().position(|days| *days == self.window.days);
        let controls = row((
            select(day_names, chosen_days.unwrap_or(0))
                .named(t!("hours.name", number = self.index + 1))
                .on_change(Self::pick_days),
            hour(self.window.from)
                .signs(t!("hours.earlier_start"), t!("hours.later_start"))
                .on_change(Self::set_start),
            hour(self.window.to)
                .signs(t!("hours.earlier_end"), t!("hours.later_end"))
                .on_change(Self::set_end),
            button("").icon(Icon::X).named(t!("hours.remove")).on_click(&self.on_remove),
        ));
        setting(label, controls).one_line()
    }
}

impl WindowRow {
    fn pick_days(&self, choice: usize) {
        if let Some(days) = DAY_CHOICES.get(choice) {
            self.on_change.send(Hours { days: *days, ..self.window });
        }
    }

    fn set_start(&self, minute: f64) {
        self.on_change.send(Hours { from: whole_minute(minute), ..self.window });
    }

    fn set_end(&self, minute: f64) {
        self.on_change.send(Hours { to: whole_minute(minute), ..self.window });
    }
}

/// What an [`hour`] says, as a window keeps it.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "of a day")]
const fn whole_minute(minute: f64) -> u16 {
    minute as u16
}
