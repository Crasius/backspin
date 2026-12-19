//! How fast the clip plays: the editor's J, K, L shuttle ([`Rate`]) and the user's playback speed
//! ([`Speed`]).
//!
//! - **The shuttle** (rule `ui`, Player and editor). Our budget: one, two and four times forward
//!   and backward, the steps the common editors offer.
//! - **The speed** is the user's choice in the transport, 0.25 to 2 times in the steps of the web's
//!   video players. It scales every rate of the shuttle: L at 1.5 times plays at 1.5 times, a
//!   second L at 3 times, J at 1.5 times backward. One factor for both keeps K, J and L the keys
//!   the user knows and makes the chosen speed the meaning of "normal" (the speed is what normal
//!   play is).
//! - **Sound** plays only at the shuttle's normal play and a speed from 0.5 to 2 times, kept at
//!   its pitch by the mixer's time-stretch (`audio::stretch`); slower than half speed a
//!   time-stretch smears words into an echo, so it is silent, and the transport says so.

/// How fast and in which direction the clip plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Rate {
    Back4,
    Back2,
    Back1,
    /// K: stopped.
    #[default]
    Paused,
    /// Normal play, the only rate with sound.
    Forward1,
    Forward2,
    Forward4,
}

impl Rate {
    /// Seconds of the clip per second: -4, -2, -1, 0, 1, 2 or 4.
    pub fn times(self) -> i64 {
        match self {
            Self::Back4 => -4,
            Self::Back2 => -2,
            Self::Back1 => -1,
            Self::Paused => 0,
            Self::Forward1 => 1,
            Self::Forward2 => 2,
            Self::Forward4 => 4,
        }
    }

    pub fn is_backward(self) -> bool {
        self.times() < 0
    }

    /// Whether the clip sounds at this rate and `speed`: only at normal play, at a speed with
    /// sound.
    pub fn sounds(self, speed: Speed) -> bool {
        self == Self::Forward1 && speed.has_sound()
    }

    /// What L does: from a pause or a backward rate to normal play, then two and four times as
    /// fast; four times stays.
    #[must_use]
    pub fn shuttle_forward(self) -> Self {
        match self {
            Self::Forward1 => Self::Forward2,
            Self::Forward2 | Self::Forward4 => Self::Forward4,
            Self::Back4 | Self::Back2 | Self::Back1 | Self::Paused => Self::Forward1,
        }
    }

    /// What J does: the same backwards.
    #[must_use]
    pub fn shuttle_back(self) -> Self {
        match self {
            Self::Back1 => Self::Back2,
            Self::Back2 | Self::Back4 => Self::Back4,
            Self::Forward4 | Self::Forward2 | Self::Forward1 | Self::Paused => Self::Back1,
        }
    }
}

/// The user's playback speed, in percent of real time; only the steps of [`Speed::ALL`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Speed(u16);

impl Default for Speed {
    fn default() -> Self {
        Self::NORMAL
    }
}

impl Speed {
    pub const NORMAL: Self = Self(100);
    /// The speeds the transport offers, slowest first (the web's video players' steps up to 2 times).
    pub const ALL: [Self; 7] =
        [Self(25), Self(50), Self(75), Self(100), Self(125), Self(150), Self(200)];
    /// The slowest speed that still sounds (module doc, Sound).
    const SLOWEST_SOUND: Self = Self(50);

    /// The listed speed of `percent`; `None` for any other value.
    pub fn from_percent(percent: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|speed| speed.0 == percent)
    }

    /// The listed speed nearest to `percent` (a kept value of another build).
    pub fn nearest(percent: u16) -> Self {
        let distance = |speed: &Self| speed.0.abs_diff(percent);
        Self::ALL.into_iter().min_by_key(distance).unwrap_or(Self::NORMAL)
    }

    pub fn percent(self) -> u16 {
        self.0
    }

    /// Whether the clip sounds at this speed (module doc, Sound).
    pub fn has_sound(self) -> bool {
        self >= Self::SLOWEST_SOUND
    }

    /// The next listed speed up; the fastest stays.
    #[must_use]
    pub fn faster(self) -> Self {
        Self::ALL.into_iter().find(|speed| *speed > self).unwrap_or(self)
    }

    /// The next listed speed down; the slowest stays.
    #[must_use]
    pub fn slower(self) -> Self {
        Self::ALL.into_iter().rev().find(|speed| *speed < self).unwrap_or(self)
    }

    /// How the transport writes it: "0.25×" to "2×".
    pub fn label(self) -> &'static str {
        match self.0 {
            25 => "0.25\u{d7}",
            50 => "0.5\u{d7}",
            75 => "0.75\u{d7}",
            125 => "1.25\u{d7}",
            150 => "1.5\u{d7}",
            200 => "2\u{d7}",
            _ => "1\u{d7}",
        }
    }

    /// `span` of real time as clip time at `rate` and this speed: negative backwards.
    pub(crate) fn scale(
        self,
        span: bsp_model::time::TimeSpan,
        rate: Rate,
    ) -> bsp_model::time::TimeSpan {
        let hns = i128::from(span.as_hns()) * i128::from(rate.times()) * i128::from(self.0) / 100;
        bsp_model::time::TimeSpan::from_hns(i64::try_from(hns).unwrap_or(i64::MAX))
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::time::TimeSpan;

    use super::{Rate, Speed};

    #[test]
    fn the_speed_steps_through_its_list_and_stops_at_both_ends() {
        let percents: Vec<u16> = Speed::ALL.into_iter().map(Speed::percent).collect();
        assert_eq!(percents, [25, 50, 75, 100, 125, 150, 200]);
        assert_eq!(Speed::NORMAL.faster().percent(), 125);
        assert_eq!(Speed::NORMAL.slower().percent(), 75);
        assert_eq!(Speed::ALL[6].faster(), Speed::ALL[6], "2x stays");
        assert_eq!(Speed::ALL[0].slower(), Speed::ALL[0], "0.25x stays");
        assert_eq!(
            (Speed::from_percent(150), Speed::from_percent(110)),
            (Some(Speed::ALL[5]), None)
        );
        assert_eq!(Speed::nearest(110), Speed::NORMAL);
        assert_eq!(Speed::nearest(9_000), Speed::ALL[6]);
        let labels: Vec<&str> = Speed::ALL.into_iter().map(Speed::label).collect();
        assert_eq!(
            labels,
            [
                "0.25\u{d7}",
                "0.5\u{d7}",
                "0.75\u{d7}",
                "1\u{d7}",
                "1.25\u{d7}",
                "1.5\u{d7}",
                "2\u{d7}"
            ]
        );
        assert!(
            !Speed::ALL[0].has_sound() && Speed::ALL[1].has_sound() && Speed::ALL[6].has_sound()
        );
    }

    #[test]
    fn the_speed_scales_every_rate_of_the_shuttle() {
        let second = TimeSpan::from_secs(1);
        let fast = Speed::from_percent(150).unwrap();
        assert_eq!(fast.scale(second, Rate::Forward1), TimeSpan::from_millis(1_500));
        assert_eq!(fast.scale(second, Rate::Forward2), TimeSpan::from_millis(3_000));
        assert_eq!(fast.scale(second, Rate::Back1), TimeSpan::from_millis(-1_500));
        assert_eq!(Speed::ALL[0].scale(second, Rate::Forward1), TimeSpan::from_millis(250));
        assert!(Rate::Forward1.sounds(fast) && !Rate::Forward2.sounds(fast));
        assert!(!Rate::Forward1.sounds(Speed::ALL[0]), "silent below half speed");
    }

    #[test]
    fn j_and_l_speed_up_in_their_direction_and_turn_round_at_normal_speed() {
        let presses = |from: Rate, step: fn(Rate) -> Rate| {
            std::iter::successors(Some(from), move |&rate| Some(step(rate))).skip(1).take(4)
        };
        let forward: Vec<_> =
            presses(Rate::Paused, Rate::shuttle_forward).map(Rate::times).collect();
        assert_eq!(forward, [1, 2, 4, 4]);
        let back: Vec<_> = presses(Rate::Forward4, Rate::shuttle_back).map(Rate::times).collect();
        assert_eq!(back, [-1, -2, -4, -4]);
        assert_eq!(Rate::Back2.shuttle_forward(), Rate::Forward1);
        let normal = Speed::NORMAL;
        assert!(Rate::Forward1.sounds(normal) && !Rate::Forward2.sounds(normal));
        assert!(!Rate::Back1.sounds(normal));
    }
}
