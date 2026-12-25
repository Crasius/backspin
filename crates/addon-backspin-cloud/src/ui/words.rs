//! The page's sentences. Plain functions of the model, so their words are tested without a
//! context.

use bsp_addon::message::status::Activity;
use ui_widgets::controls::chips::Tone;

use super::{Model, Room};
use crate::share::Quality;
use crate::target::HELD;

/// A gigabyte as plans count it.
const GB: u64 = 1_000_000_000;

/// The state of the uploads in one line and its tone.
pub(super) fn status(model: &Model, room: Room) -> (String, Tone) {
    let status = &model.status;
    let waiting = match status.waiting {
        0 => String::new(),
        1 => " 1 clip waits.".to_owned(),
        count => format!(" {count} clips wait."),
    };
    match status.activity {
        Activity::Working => {
            let (done, total) =
                status.in_flight.as_ref().map_or((0, 0), |flight| (flight.done, flight.total));
            let percent = done.saturating_mul(100) / total.max(1);
            (format!("Uploading a clip, {percent} % done.{waiting}"), Tone::Accent)
        }
        Activity::Paused => (format!("Uploads are paused.{waiting}"), Tone::Neutral),
        // The space's own line says why.
        Activity::Stopped if room != Room::Fits => {
            (format!("Uploads wait for space.{waiting}"), Tone::Warning)
        }
        Activity::Stopped => {
            let why = status
                .last_problem
                .as_ref()
                .map_or("A problem stops the uploads.", |problem| problem.message.as_str());
            (why.to_owned(), Tone::Error)
        }
        Activity::Waiting | Activity::Off => match &status.waits_for {
            Some(why) => (format!("{why}{waiting}"), Tone::Warning),
            None => ("Up to date. Nothing waits.".to_owned(), Tone::Success),
        },
    }
}

/// The used space ("120 GB of 250 GB used").
pub(super) fn used((used, limit): (u64, u64)) -> String {
    format!("{} of {} used", size(used), size(limit))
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
    let more = Some("Get more space");
    match room {
        Room::Full => Some((crate::target::FULL.to_owned(), Tone::Error, more)),
        Room::Held => Some((HELD.to_owned(), Tone::Warning, None)),
        Room::Fits if payment_failed => {
            let what = "Your last payment failed. Check it on your account page.";
            Some((what.to_owned(), Tone::Warning, Some("Check payment")))
        }
        Room::Fits if is_almost_full(space) => {
            Some((format!("Almost full: {}.", used(space)), Tone::Warning, more))
        }
        Room::Fits => None,
    }
}

/// What an ended plan means for the clips.
pub(super) fn ended(until: Option<&str>, is_due: bool) -> String {
    match until {
        Some(_) if is_due => {
            "Your plan ended. Your clips in Backspin Cloud are being deleted.".to_owned()
        }
        Some(until) => format!(
            "Your plan ended. Your clips play until {until}, then they are deleted from Backspin \
             Cloud."
        ),
        None => "Your plan ended. No clips are left in Backspin Cloud.".to_owned(),
    }
}

/// What signing out means for `only` clips that are in the cloud alone.
pub(super) fn leaving(only: usize) -> String {
    if only == 1 {
        return "1 clip is only in Backspin Cloud. It plays again after you sign in.".to_owned();
    }
    format!("{only} clips are only in Backspin Cloud. They play again after you sign in.")
}

/// A size as plans count it ("7.4 GB", "120 GB", "1 TB"). It is rounded down, so a storage that
/// still has room never reads as used up.
fn size(bytes: u64) -> String {
    let tenths = bytes / (GB / 10);
    match tenths {
        0 => "0 GB".to_owned(),
        1..100 if !tenths.is_multiple_of(10) => format!("{}.{} GB", tenths / 10, tenths % 10),
        1..10_000 => format!("{} GB", tenths / 10),
        _ if tenths % 10_000 < 1_000 => format!("{} TB", tenths / 10_000),
        _ => format!("{}.{} TB", tenths / 10_000, tenths % 10_000 / 1_000),
    }
}

/// What a link of `quality` plays.
pub(super) const fn plays(quality: Quality) -> &'static str {
    match quality {
        Quality::Original => {
            "Links play your clip exactly as recorded. Some older devices may not play it."
        }
        Quality::High => {
            "Links play a copy at up to 1440p and 40 Mbps. It takes a little of your storage."
        }
        Quality::Balanced => {
            "Links play a 1080p60 copy at 16 Mbps, which works on every phone and PC. It takes a \
             little of your storage."
        }
        Quality::Small => {
            "Links play a 1080p60 copy at 8 Mbps, which works on every phone and PC and starts \
             fastest. It takes a little of your storage."
        }
    }
}

/// What Remove does, said before and after it is set.
pub(super) const REMOVE_EXPLAINED: &str = "After a checked upload the video is deleted from this \
     PC to free the disk, and the clip lives in Backspin Cloud alone. It stays in your library \
     with its picture, title and tags, and plays from there while your plan runs.";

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
