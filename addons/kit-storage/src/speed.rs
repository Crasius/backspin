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
    let is_clicked = place.page().form.read(|form| form.tested) == Some(speed.asks);
    let test = speed.test.clone().or_else(|| is_clicked.then_some(SpeedTest::Starting));
    let label = match &test {
        Some(_) => t!("speed.testing"),
        None if speed.failed.is_empty() => t!("speed.test"),
        None => t!("speed.again"),
    };
    let button =
        button(label).room_for([t!("speed.test"), t!("speed.testing")]).on_click(measure::<T>);
    let button = if test.is_some() { button.disabled("") } else { button };
    let tested = if test.is_some() { "" } else { t!("speed.tested") };
    let row = setting(t!("speed.title"), row((flash(tested, speed.done), button)))
        .hint(measured(speed.found, words))
        .one_line();
    let below = match &test {
        Some(test) => {
            let is_held = matches!(
                test,
                SpeedTest::Held(_) | SpeedTest::AfterClips(_) | SpeedTest::AfterCleanup
            );
            let tone = if is_held { Tone::Warning } else { Tone::Accent };
            Some(message(running(test, words)).tone(tone))
        }
        None if speed.failed.is_empty() => None,
        None => Some(message(t!("speed.failed", why = &speed.failed)).tone(Tone::Bad)),
    };
    [Some(row), below].into_iter().flatten().collect()
}

fn measure<T: Place>(place: &T) {
    let asks = storage::state().speed.asks;
    place.page().form.update(|form| form.tested = Some(asks));
    storage::measure();
}

/// What the test found, in one line: the upload rate to the place, over as many connections as the
/// uploads use, and when, in local time.
fn measured(found: Option<Found>, words: &Words) -> String {
    let Some(found) = found else { return t!("speed.never").to_owned() };
    let (rate, time, day) = (mbit(found.upload), found.at.clock(), found.at.day());
    let to = words.to;
    if day == app::now().day() {
        return t!("speed.measured_today", rate, to, time);
    }
    let (_, number, day) = day.date();
    t!("speed.measured", rate, to, day, month = month(number), time)
}

/// The short name of the month `number`, from 1.
fn month(number: u8) -> &'static str {
    match number {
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

/// The line under a test that runs or waits.
fn running(test: &SpeedTest, words: &Words) -> String {
    match test {
        SpeedTest::Held(why) => t!("speed.waits", why = within(why)),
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
fn within(why: &str) -> String {
    let mut chars = why.chars();
    let first = chars.next().filter(|_| language() != "de");
    first.map_or_else(|| why.to_owned(), |first| first.to_lowercase().chain(chars).collect())
}
