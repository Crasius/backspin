//! The Uploads card ([`UploadsCard`]): what the clips on their way do, the same for every place. From top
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

use crate::Words;
use crate::rates::mbit;

/// The room over the second bar, as the app's cards have it.
const ROOM_OVER_BAR: f32 = 12.0;

/// The card under its title (module doc).
#[component]
pub struct UploadsCard {
    words: Words,
    /// The add-on's word for why the uploads stopped, when the card beside this one says more.
    stopped: Option<String>,
    /// The app's count of tries when the user clicked "Try again". While it stands there the app has
    /// not taken the click.
    tries_when_clicked: State<Option<u32>>,
}

impl Component for UploadsCard {
    fn view(&self) -> View {
        let words = &self.words;
        let storage_state = storage::state();
        let is_ready = storage_state.doing != Doing::NotReady;
        let (status, tone) = self.status(&storage_state);

        let uploads_switch =
            switch(!storage_state.is_paused).on_change(|is_on: bool| storage::pause(!is_on));
        let mut rows = vec![
            setting(words.uploads_switch, uploads_switch).one_line(),
            message(status).tone(tone),
        ];
        if is_ready || storage_state.stored.is_some() {
            rows.push(clip_figures(&storage_state, words));
        }
        if let Some(upload) = &storage_state.run {
            rows.push(meter(upload.part, upload_progress(upload)));
        }
        if let Some(details) = &storage_state.details {
            rows.extend([divider().height(ROOM_OVER_BAR), details_meter(details)]);
        }
        if !storage_state.trouble.is_empty() {
            rows.push(message(t!("uploads.trouble", why = &storage_state.trouble)));
        }
        if let Some(failed) = &storage_state.failed {
            let failure = message(failure_words(failed, words.is_copy)).tone(Tone::Bad);
            rows.extend([divider(), failure.fix(self.try_again_button(storage_state.tries))]);
        }
        section(words.uploads_title, card(rows))
    }
}

impl UploadsCard {
    fn status(&self, storage_state: &StorageState) -> (String, Tone) {
        // The app has a reason of its own only once it knows a place.
        if storage_state.doing == Doing::NotReady && storage_state.because.is_empty() {
            return (self.words.no_place_yet.to_owned(), Tone::Warning);
        }
        status_line(storage_state, kind(self.words.is_copy), self.stopped.as_deref())
    }

    fn try_again_button(&self, tries: u32) -> View {
        let try_again_button = button(t!("uploads.try_again"))
            .named(t!("uploads.try_again_name"))
            .on_click(Self::try_again);
        let is_just_clicked = self.tries_when_clicked.get() == Some(tries);
        if is_just_clicked { try_again_button.disabled("") } else { try_again_button }
    }

    fn try_again(&self) {
        self.tries_when_clicked.set(Some(storage::state().tries));
        storage::try_again();
    }
}

/// The clips on their way, in the queue and at the place.
fn clip_figures(storage_state: &StorageState, words: &Words) -> View {
    let going = u32::try_from(storage_state.going.len()).unwrap_or(u32::MAX);
    figures([
        figure(going, t!("uploads.figure_going", kind = kind(words.is_copy))),
        figure(storage_state.waiting, t!("uploads.figure_queued")),
        figure(storage_state.stored, words.stored_clips),
    ])
}

fn details_meter(details: &Details) -> View {
    let progress = t!("uploads.details_far", done = details.done, total = details.total);
    meter(details.part, t!("uploads.details")).detail(progress)
}

/// How the messages of the kit tell a copy from an upload.
const fn kind(is_copy: bool) -> &'static str {
    if is_copy { "copy" } else { "upload" }
}

/// The state in one line and its tone.
fn status_line(storage_state: &StorageState, kind: &str, stopped: Option<&str>) -> (String, Tone) {
    let because = storage_state.because.clone();
    match storage_state.doing {
        Doing::Looking | Doing::Newer => (t!("uploads.looking").to_owned(), Tone::Neutral),
        Doing::UpToDate => (t!("uploads.up_to_date").to_owned(), Tone::Good),
        Doing::Partly => (t!("uploads.partly").to_owned(), Tone::Warning),
        Doing::Uploading => (uploading_line(storage_state, kind), Tone::Accent),
        Doing::Details => (t!("uploads.sends_details").to_owned(), Tone::Accent),
        Doing::Testing => (t!("speed.measuring").to_owned(), Tone::Accent),
        Doing::Starting => (t!("uploads.starting").to_owned(), Tone::Accent),
        Doing::NotReady | Doing::Waiting => (because, Tone::Warning),
        Doing::Held => (t!("uploads.held", kind, why = because), Tone::Warning),
        Doing::Paused => (t!("uploads.paused", kind), Tone::Neutral),
        Doing::Stopped => match stopped {
            Some(stopped) => (stopped.to_owned(), Tone::Warning),
            None => (because, Tone::Bad),
        },
    }
}

/// How long the uploads still take, and why the rest waits, if some do.
fn uploading_line(storage_state: &StorageState, kind: &str) -> String {
    let time_left = storage_state.run.and_then(|upload| upload.left);
    let minutes_left = time_left.map(|left| left.millis() / 60_000);
    let going = match minutes_left {
        None => t!("uploads.going", kind),
        Some(0) => t!("uploads.going_soon", kind),
        Some(minutes @ 1..60) => t!("uploads.going_minutes", kind, minutes),
        Some(minutes) => t!("uploads.going_hours", kind, hours = minutes / 60),
    };
    if storage_state.because.is_empty() {
        return going;
    }
    t!("uploads.rest", going, why = &storage_state.because)
}

/// "3.2 of 12 GB, 740 Mbit/s".
fn upload_progress(upload: &Upload) -> String {
    let (unit_bytes, unit) = size_unit(upload.total);
    let sent = size_in(unit_bytes, upload.sent);
    let total = size_in(unit_bytes, upload.total);
    match upload.rate {
        Some(rate) => t!("uploads.far_at", sent, total, unit, rate = mbit(rate)),
        None => t!("uploads.far", sent, total, unit),
    }
}

/// The largest unit that fits into `bytes`: its own bytes and its name.
fn size_unit(bytes: u64) -> (u64, &'static str) {
    const UNITS: [(u64, &str); 3] =
        [(1_000_000_000_000, "TB"), (1_000_000_000, "GB"), (1_000_000, "MB")];
    let fitting = UNITS.into_iter().find(|(unit_bytes, _)| bytes >= *unit_bytes);
    fitting.unwrap_or((1_000, "KB"))
}

/// `bytes` in a unit, with one decimal under 10. Rounded down, so what is sent never reads as the
/// whole before it is.
fn size_in(unit_bytes: u64, bytes: u64) -> String {
    let tenths = u32::try_from(bytes / (unit_bytes / 10)).unwrap_or(u32::MAX);
    let is_whole = tenths.is_multiple_of(10);
    if tenths < 100 && !is_whole {
        backspin::words::decimal(f64::from(tenths) / 10.0, 1)
    } else {
        backspin::words::integer(i64::from(tenths / 10))
    }
}

fn failure_words(failed: &Failed, is_copy: bool) -> String {
    let why = &failed.because;
    if failed.clips == 0 {
        t!("uploads.failed_details", count = failed.details, why)
    } else if is_copy {
        t!("uploads.failed_copy", count = failed.clips, why)
    } else {
        t!("uploads.failed", count = failed.clips, why)
    }
}
