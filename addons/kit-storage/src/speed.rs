//! The speed test's row in the Network card ([`rows`]). The test's life reads on the row itself:
//!
//! - **Started at once.** The click turns the button into a disabled "Testing…" before the app has
//!   taken it: the click holds until the count of asks passes it.
//! - **While it runs** a line under the row says what it does and how long: "Testing upload speed…
//!   84 Mbit/s, 6 s left". An asked test that waits says what holds it ("Waiting: a game is
//!   running.").
//! - **Done.** The row's hint shows the new result with its time, and a short "Tested" with a check
//!   stands beside the button for a moment.
//! - **Failed.** The error in words under the row, in the error tone, and the button says "Try
//!   again"; it stays until the user asks again or a later test ends well.

use backspin::prelude::*;
use backspin::storage::{self, Found, Speed, SpeedTest};
use backspin::words::language;

use crate::rates::mbit;
use crate::{Place, Words};

/// The row and the line under it (module doc).
pub(crate) fn rows<T: Place>(place: &T, speed: &Speed, words: &Words) -> Vec<View> {
    let asks_when_clicked = place.page().form.read(|form| form.asks_when_clicked);
    let is_just_clicked = asks_when_clicked == Some(speed.asks);
    let clicked_test = is_just_clicked.then_some(SpeedTest::Starting);
    let test = speed.test.clone().or(clicked_test);
    let mut rows = vec![test_row::<T>(speed, test.is_some(), words)];
    rows.extend(line_below(speed, test.as_ref(), words));
    rows
}

fn test_row<T: Place>(speed: &Speed, is_testing: bool, words: &Words) -> View {
    let label = if is_testing {
        t!("speed.testing")
    } else if speed.failed.is_empty() {
        t!("speed.test")
    } else {
        t!("speed.again")
    };
    let mut test_button =
        button(label).room_for([t!("speed.test"), t!("speed.testing")]).on_click(start_test::<T>);
    if is_testing {
        test_button = test_button.disabled("");
    }
    let tested = if is_testing { "" } else { t!("speed.tested") };
    let controls = row((flash(tested, speed.done), test_button));
    setting(t!("speed.title"), controls).hint(last_result(speed.found, words)).one_line()
}

/// What the test does now, else why the last one failed.
fn line_below(speed: &Speed, test: Option<&SpeedTest>, words: &Words) -> Option<View> {
    if let Some(test) = test {
        let tone = if is_waiting(test) { Tone::Warning } else { Tone::Accent };
        return Some(message(test_progress(test, words)).tone(tone));
    }
    if speed.failed.is_empty() {
        return None;
    }
    Some(message(t!("speed.failed", why = &speed.failed)).tone(Tone::Bad))
}

fn start_test<T: Place>(place: &T) {
    let asks = storage::state().speed.asks;
    place.page().form.update(|form| form.asks_when_clicked = Some(asks));
    storage::measure();
}

/// What the test found, in one line: the upload rate to the place, over as many connections as the
/// uploads use, and when, in local time.
fn last_result(found: Option<Found>, words: &Words) -> String {
    let Some(found) = found else { return t!("speed.never").to_owned() };
    let rate = mbit(found.upload);
    let time = found.at.clock();
    let tested_on = found.at.day();
    if tested_on == app::now().day() {
        return t!("speed.measured_today", rate, to = words.to, time);
    }
    let (_, month, day) = tested_on.date();
    t!("speed.measured", rate, to = words.to, day, month = month_name(month), time)
}

/// The short name of a month, from 1.
fn month_name(month: u8) -> &'static str {
    match month {
        1 => t!("month.jan"),
        2 => t!("month.feb"),
        3 => t!("month.mar"),
        4 => t!("month.apr"),
        5 => t!("month.may"),
        6 => t!("month.jun"),
        7 => t!("month.jul"),
        8 => t!("month.aug"),
        9 => t!("month.sep"),
        10 => t!("month.oct"),
        11 => t!("month.nov"),
        _ => t!("month.dec"),
    }
}

/// Whether an asked test waits for something else to end.
const fn is_waiting(test: &SpeedTest) -> bool {
    matches!(test, SpeedTest::Held(_) | SpeedTest::AfterClips(_) | SpeedTest::AfterCleanup)
}

/// The line under a test that runs or waits.
fn test_progress(test: &SpeedTest, words: &Words) -> String {
    match test {
        SpeedTest::Held(why) => t!("speed.waits", why = inside_a_sentence(why)),
        SpeedTest::AfterClips(1) => t!("speed.after_clip").to_owned(),
        SpeedTest::AfterClips(_) => t!("speed.after_clips").to_owned(),
        SpeedTest::AfterCleanup => t!("speed.after_sweep", at = words.at),
        SpeedTest::Starting | SpeedTest::Newer => t!("speed.starting").to_owned(),
        SpeedTest::Uploading { left, rate: Some(rate) } => {
            t!("speed.uploading_at", rate = mbit(*rate), left = *left)
        }
        SpeedTest::Uploading { left, rate: None } => t!("speed.uploading", left = *left),
    }
}

/// A sentence of its own within another one. A German one may begin with a noun and stays.
fn inside_a_sentence(sentence: &str) -> String {
    if language() == "de" {
        return sentence.to_owned();
    }
    let mut letters = sentence.chars();
    let Some(first_letter) = letters.next() else { return String::new() };
    first_letter.to_lowercase().chain(letters).collect()
}
