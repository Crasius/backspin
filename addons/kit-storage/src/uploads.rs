//! The Uploads card ([`card`]): what the clips on their way do, the same for every place. From top
//! to bottom, each part only while it has something to say:
//!
//! - the switch that pauses the uploads;
//! - one line with their state, the time left included, which stands nowhere else;
//! - the figures in even columns: on their way, in the queue, at the place. One that is not known
//!   yet is a dash;
//! - while clips go up, how far all of it is, in one bar; a single clip's progress is on its card in
//!   the library;
//! - the files beside videos that are left to send;
//! - what an upload waits out now, and what failed, with "Try again".

use backspin::prelude::*;
use backspin::storage::{self, Details, Doing, Failed, StorageState, Upload};

use crate::Place;
use crate::rates::mbit;

/// The room over the second bar, as the app's cards have it.
const PART: f32 = 12.0;

/// The card under its title (module doc). `stopped` is the add-on's own word for why the uploads
/// stopped, when the card beside it says more.
pub fn card<T: Place>(place: &T, own: &StorageState, stopped: Option<&str>) -> View {
    let words = T::words();
    let kind = kind(words.is_copy);
    let (line, tone) = match own.doing {
        // The app has a reason of its own only once it knows a place.
        Doing::NotReady if own.because.is_empty() => (words.no_place.to_owned(), Tone::Warning),
        _ => line(own, kind, stopped),
    };
    let known = own.stored.is_some() || own.doing != Doing::NotReady;
    let going = u32::try_from(own.going.len()).unwrap_or(u32::MAX);
    let switch = switch(!own.is_paused).on_change(switched::<T>);
    let mut rows = vec![setting(words.switch, switch).one_line(), message(line).tone(tone)];
    rows.extend(known.then(|| {
        figures([
            figure(going, t!("uploads.figure_going", kind)),
            figure(own.waiting, t!("uploads.figure_queued")),
            figure(own.stored, words.stored),
        ])
    }));
    rows.extend(own.run.as_ref().map(|run| meter(run.part, far(run))));
    if let Some(own) = &own.details {
        rows.extend([divider().height(PART), details(own)]);
    }
    if !own.trouble.is_empty() {
        rows.push(message(t!("uploads.trouble", why = &own.trouble)));
    }
    if let Some(failed) = &own.failed {
        let is_heard = place.page().form.read(|form| form.tried) != Some(own.tries);
        let words = failed_words(failed, words.is_copy);
        rows.extend([divider(), message(words).tone(Tone::Bad).fix(again::<T>(is_heard))]);
    }
    section(words.uploads, backspin::view::card(rows))
}

/// How the messages of the kit tell a copy from an upload.
const fn kind(is_copy: bool) -> &'static str {
    if is_copy { "copy" } else { "upload" }
}

fn switched<T: Place>(_: &T, is_on: bool) {
    storage::pause(!is_on);
}

fn again<T: Place>(is_heard: bool) -> View {
    let button = button(t!("uploads.try_again"))
        .named(t!("uploads.try_again_name"))
        .on_click(try_again::<T>);
    if is_heard { button } else { button.disabled("") }
}

fn try_again<T: Place>(place: &T) {
    let tries = storage::state().tries;
    place.page().form.update(|form| form.tried = Some(tries));
    storage::try_again();
}

/// The state in one line and its tone.
fn line(own: &StorageState, kind: &str, stopped: Option<&str>) -> (String, Tone) {
    let why = || own.because.clone();
    match own.doing {
        Doing::Looking | Doing::Newer => (t!("uploads.looking").to_owned(), Tone::Neutral),
        Doing::UpToDate => (t!("uploads.up_to_date").to_owned(), Tone::Good),
        Doing::Partly => (t!("uploads.partly").to_owned(), Tone::Warning),
        Doing::Uploading => {
            let minutes = own.run.and_then(|run| run.left).map(|left| left.millis() / 60_000);
            let going = match minutes {
                None => t!("uploads.going", kind),
                Some(0) => t!("uploads.going_soon", kind),
                Some(minutes @ 1..60) => t!("uploads.going_minutes", kind, minutes),
                Some(minutes) => t!("uploads.going_hours", kind, hours = minutes / 60),
            };
            let is_whole = own.because.is_empty();
            let line = if is_whole { going } else { t!("uploads.rest", going, why = why()) };
            (line, Tone::Accent)
        }
        Doing::Details => (t!("uploads.sends_details").to_owned(), Tone::Accent),
        Doing::Testing => (t!("speed.measuring").to_owned(), Tone::Accent),
        Doing::Starting => (t!("uploads.starting").to_owned(), Tone::Accent),
        Doing::NotReady | Doing::Waiting => (why(), Tone::Warning),
        Doing::Held => (t!("uploads.held", kind, why = why()), Tone::Warning),
        Doing::Paused => (t!("uploads.paused", kind), Tone::Neutral),
        Doing::Stopped => match stopped {
            Some(why) => (why.to_owned(), Tone::Warning),
            None => (why(), Tone::Bad),
        },
    }
}

/// "3.2 of 12 GB, 740 Mbit/s".
fn far(run: &Upload) -> String {
    let (sent, total, unit) = sizes(run.sent, run.total);
    match run.rate {
        Some(rate) => t!("uploads.far_at", sent, total, unit, rate = mbit(rate)),
        None => t!("uploads.far", sent, total, unit),
    }
}

/// Two sizes in the unit of the second one, which has two digits or more in it or one behind the
/// comma. Both are rounded down, so the first is never the whole before it is.
fn sizes(sent: u64, total: u64) -> (String, String, &'static str) {
    const UNITS: [(u64, &str); 3] =
        [(1_000_000_000_000, "TB"), (1_000_000_000, "GB"), (1_000_000, "MB")];
    let (unit, name) = UNITS.into_iter().find(|(unit, _)| total >= *unit).unwrap_or((1_000, "KB"));
    let say = |bytes: u64| {
        let tenths = u32::try_from(bytes / (unit / 10)).unwrap_or(u32::MAX);
        if tenths < 100 && !tenths.is_multiple_of(10) {
            backspin::words::decimal(f64::from(tenths) / 10.0, 1)
        } else {
            backspin::words::integer(i64::from(tenths / 10))
        }
    };
    (say(sent), say(total), name)
}

fn details(own: &Details) -> View {
    let Details { done, total, part } = *own;
    meter(part, t!("uploads.details")).detail(t!("uploads.details_far", done, total))
}

fn failed_words(failed: &Failed, is_copy: bool) -> String {
    let Failed { clips, details, because } = failed;
    match clips {
        0 => t!("uploads.failed_details", count = *details, why = because),
        _ if is_copy => t!("uploads.failed_copy", count = *clips, why = because),
        _ => t!("uploads.failed", count = *clips, why = because),
    }
}
