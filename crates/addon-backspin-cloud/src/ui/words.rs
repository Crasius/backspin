//! The page's sentences. Plain functions of the model, so their words are tested without a
//! context.

use bsp_addon::message::status::Activity;
use bsp_i18n::{language, t};
use ui_widgets::controls::chips::Tone;

use super::{Model, Room};
use crate::share::Quality;
use crate::target::{FULL, HELD};

/// A gigabyte as plans count it.
const GB: u64 = 1_000_000_000;

/// The state of the uploads in one line and its tone.
pub(super) fn status(model: &Model, room: Room) -> (String, Tone) {
    let status = &model.status;
    let waiting = status.waiting;
    match status.activity {
        Activity::Working => {
            let (done, total) =
                model.flights.iter().fold((0_u64, 0_u64), |(done, total), flight| {
                    (done.saturating_add(flight.done), total.saturating_add(flight.total))
                });
            let percent = done.saturating_mul(100) / total.max(1);
            let clips = model.flights.len().max(1);
            (t!("status.working", clips, percent, waiting), Tone::Accent)
        }
        Activity::Paused => (t!("status.paused", waiting), Tone::Neutral),
        // The space's own line says why.
        Activity::Stopped if room != Room::Fits => (t!("status.no_space", waiting), Tone::Warning),
        Activity::Stopped => {
            let why = status
                .last_problem
                .as_ref()
                .map_or(t!("status.stopped"), |problem| problem.message.as_str());
            (why.to_owned(), Tone::Error)
        }
        Activity::Waiting | Activity::Off => match &status.waits_for {
            Some(why) => (t!("status.waits", why, waiting), Tone::Warning),
            None => (t!("status.up_to_date").to_owned(), Tone::Success),
        },
    }
}

/// The used space ("120 GB of 250 GB used").
pub(super) fn used((used, limit): (u64, u64)) -> String {
    t!("space.used", used = size(used), limit = size(limit))
}

/// Whether nine tenths of the space are used.
pub(super) fn is_almost_full((used, limit): (u64, u64)) -> bool {
    u128::from(used) * 10 >= u128::from(limit) * 9
}

/// What is wrong with the space or the plan, its tone and the button that helps; the first that
/// holds.
pub(super) fn trouble(
    room: Room,
    space: (u64, u64),
    payment_failed: bool,
) -> Option<(String, Tone, Option<&'static str>)> {
    let more = Some(t!("space.more"));
    match room {
        Room::Full => Some((FULL.get().to_owned(), Tone::Error, more)),
        Room::Held => Some((HELD.get().to_owned(), Tone::Warning, None)),
        Room::Fits if payment_failed => {
            let what = t!("payment.failed").to_owned();
            Some((what, Tone::Warning, Some(t!("payment.check"))))
        }
        Room::Fits if is_almost_full(space) => {
            Some((t!("space.almost_full", used = used(space)), Tone::Warning, more))
        }
        Room::Fits => None,
    }
}

/// What an ended plan means for the clips.
pub(super) fn ended(until: Option<&str>, is_due: bool) -> String {
    match until {
        Some(_) if is_due => t!("ended.deleting").to_owned(),
        Some(until) => t!("ended.until", until),
        None => t!("ended.none_left").to_owned(),
    }
}

/// What signing out means for `only` clips that are in the cloud alone.
pub(super) fn leaving(only: usize) -> String {
    t!("account.leaving", only)
}

/// A size as plans count it ("7.4 GB", "120 GB", "1 TB"). It is rounded down, so a storage that
/// still has room never reads as used up.
fn size(bytes: u64) -> String {
    let tenths = bytes / (GB / 10);
    let mark = language().decimal;
    match tenths {
        0 => "0 GB".to_owned(),
        1..100 if !tenths.is_multiple_of(10) => format!("{}{mark}{} GB", tenths / 10, tenths % 10),
        1..10_000 => format!("{} GB", tenths / 10),
        _ if tenths % 10_000 < 1_000 => format!("{} TB", tenths / 10_000),
        _ => format!("{}{mark}{} TB", tenths / 10_000, tenths % 10_000 / 1_000),
    }
}

/// What a link of `quality` plays.
pub(super) fn plays(quality: Quality) -> &'static str {
    match quality {
        Quality::Original => t!("plays.original"),
        Quality::High => t!("plays.high"),
        Quality::Balanced => t!("plays.balanced"),
        Quality::Small => t!("plays.small"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_plans_name_them() {
        assert_eq!(used((120 * GB, 250 * GB)), "120 GB of 250 GB used");
        assert_eq!(used((0, 1000 * GB)), "0 GB of 1 TB used");
        assert_eq!(size(7_450_000_000), "7.4 GB");
        assert_eq!(size(1_500 * GB), "1.5 TB");
        assert_eq!(size(249_999_999_999), "249 GB", "never full before it is");
        assert!(is_almost_full((225 * GB, 250 * GB)) && !is_almost_full((224 * GB, 250 * GB)));
    }
}
