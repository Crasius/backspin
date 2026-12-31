//! What the settings' overlay page shows the layers over in place of a clip: the made-up input of
//! `bsp_input::demo`, a few seconds that loop, so the mouse pad draws its trail and the keyboard's
//! caps go down and up while the user arranges them.
//!
//! - **The add-ons know it as a clip**, [`ClipId::SAMPLE`]: the host answers what they ask of its
//!   input as it does for a recorded one, so a layer draws it by the same code.
//! - **It loops without a seam**: the time drawn runs from the sample's first picture through one
//!   period and starts over on the same one ([`Demo::moment`]).
//! - **Cost.** What the sample holds is read once when the page opens; the caller drops it when the
//!   page closes.

use std::io::Cursor;

use backspin_contract::clip::ClipId;
use backspin_contract::input::About;
use bsp_input::demo::{self, PERIOD_MS, STILL_MS};
use bsp_input::shared::Recorded;
use bsp_model::time::TimeSpan;
use ui_view::Places;

use crate::Source;
use crate::frames::{Moment, Runs};

/// The demo track, as far as the editing reads it (module doc).
pub struct Demo {
    input: About,
}

impl Demo {
    /// Reads what the sample holds; `None` only if its writer or reader failed in memory.
    pub fn new() -> Option<Self> {
        let track = Recorded::new(Cursor::new(demo::file()?)).ok()?;
        Some(Self { input: track.about().clone() })
    }

    /// The sample at `moment`, drawn by the add-ons behind `places`.
    pub fn source<'a>(&'a self, places: &'a Places, moment: Moment) -> Source<'a> {
        Source { clip: ClipId::SAMPLE, input: &self.input, moment, places }
    }

    /// The time drawn `seconds` after the page opened, looping (module doc); a still moment while
    /// `is_still` (reduced motion).
    pub fn moment(seconds: f64, is_still: bool) -> Moment {
        let period = TimeSpan::from_millis(i64::from(PERIOD_MS));
        if is_still {
            let at = TimeSpan::from_millis(i64::from(STILL_MS));
            return Moment::looping(at, Runs::Stands, period);
        }
        #[expect(clippy::cast_possible_truncation, reason = "within one period")]
        let phase = (seconds.max(0.0) * 1_000.0 % f64::from(PERIOD_MS)) as i64;
        let at = TimeSpan::from_millis(phase.min(i64::from(PERIOD_MS) - 1));
        Moment::looping(at, Runs::Forward, period)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::sample;

    #[test]
    fn the_demo_reads_as_a_clip_with_mouse_keys_and_depth_and_loops_without_a_seam() {
        let input = Demo::new().expect("made in memory").input;
        assert!(input.has_mouse && input.has_keys && input.has_depth, "{input:?}");
        assert_eq!(input, sample());
        for seconds in [0.0, 1.0, 3.999, 4.0, 123.4] {
            let moment = Demo::moment(seconds, false);
            assert!(moment.at < TimeSpan::from_millis(i64::from(PERIOD_MS)), "at {seconds} s");
            assert_eq!(moment.runs, Runs::Forward);
        }
        assert_eq!(Demo::moment(0.0, false), Demo::moment(4.0, false), "one period loops");
        assert_eq!(Demo::moment(0.3, true), Demo::moment(2.7, true), "reduced motion stands");
        assert_eq!(Demo::moment(0.3, true).stretches().len(), 1, "and asks for one drawing");
    }
}
