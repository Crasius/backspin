//! How long the picture kept of a window without a device stays above what the new one draws
//! ([`Cover`]).
//!
//! The first frames of a new device lack the pictures the page still loads, so they are drawn below the
//! kept one, which goes when the page is whole. It goes at once when somebody acts on the window, who
//! has to see what comes of it, and after [`MOST`] whatever is missing. The desktop has the frame below
//! by then: it goes with the frame after.

use bsp_model::time::{TimeSpan, Timestamp};

/// How long a window that woke may show what it was: long enough for the wall's pictures from the disk,
/// and too short to take it for stuck. Our own number.
pub(crate) const MOST: TimeSpan = TimeSpan::from_millis(500);

#[derive(Debug)]
pub(crate) struct Cover<P> {
    picture: Option<P>,
    /// When it goes at the latest, from the first frame below it on.
    until: Option<Timestamp>,
    is_touched: bool,
    /// What shall be seen was shown below it.
    is_done: bool,
}

impl<P> Default for Cover<P> {
    fn default() -> Self {
        Self { picture: None, until: None, is_touched: false, is_done: false }
    }
}

impl<P> Cover<P> {
    pub(crate) fn put(&mut self, picture: P) {
        *self = Self { picture: Some(picture), ..Self::default() };
    }

    #[cfg(test)]
    pub(crate) fn is_there(&self) -> bool {
        self.picture.is_some()
    }

    /// Somebody acts on the window, or it is no longer what the picture shows.
    pub(crate) fn touch(&mut self) {
        self.is_touched = true;
    }

    /// A frame begins, and the desktop has the one before.
    pub(crate) fn lift(&mut self) {
        if self.is_done {
            *self = Self::default();
        }
    }

    /// The window showed a frame below, which `is_whole` or lacks pictures: how soon the next one has
    /// to come for the picture to go.
    pub(crate) fn shown(&mut self, now: Timestamp, is_whole: bool) -> Option<TimeSpan> {
        self.picture.as_ref()?;
        let until = *self.until.get_or_insert(now + MOST);
        self.is_done = is_whole || self.is_touched || until <= now;
        Some(if self.is_done { TimeSpan::ZERO } else { until - now })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(i64) -> TimeSpan = TimeSpan::from_millis;

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_hns(0) + MS(ms)
    }

    fn covered() -> Cover<&'static str> {
        let mut cover = Cover::default();
        cover.put("a page");
        cover
    }

    #[test]
    fn it_goes_with_the_frame_after_the_first_whole_one() {
        let mut cover = covered();
        assert_eq!(cover.shown(at(0), false), Some(MOST));
        assert_eq!(cover.shown(at(200), false), Some(MS(300)));
        cover.lift();
        assert!(cover.is_there(), "the page still loads");
        assert_eq!(cover.shown(at(250), true), Some(TimeSpan::ZERO));
        assert!(cover.is_there(), "the desktop may not have the frame yet");
        cover.lift();
        assert!(!cover.is_there());
        assert_eq!(cover.shown(at(260), true), None, "nobody has to hurry any more");
    }

    #[test]
    fn it_goes_for_whoever_acts_on_the_window_and_when_its_time_is_over() {
        let mut touched = covered();
        touched.touch();
        assert_eq!(touched.shown(at(0), false), Some(TimeSpan::ZERO));
        let mut late = covered();
        late.shown(at(0), false);
        assert_eq!(late.shown(at(500), false), Some(TimeSpan::ZERO));
        for mut cover in [touched, late] {
            cover.lift();
            assert!(!cover.is_there());
        }
    }

    #[test]
    fn a_hand_on_the_window_before_the_picture_was_there_does_not_count() {
        let mut cover = Cover::default();
        cover.touch();
        cover.put("a page");
        assert_eq!(cover.shown(at(0), false), Some(MOST));
    }
}
