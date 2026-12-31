//! Values that live in the app: a flag, a number, a clock, the pointer. The user changes them, looks
//! follow them, and both go on while the add-on is busy.
//!
//! - [`Live`] is one of them, under a name in its view.
//! - [`Amount`] is a number of a look: as it says, or following one of them ([`Follows`]).
//! - [`Ease`] is how long a change takes, [`Motion`] how a node comes.
//!
//! Nothing runs at rest: a frame is drawn for them only while one of them moves.

use serde::{Deserialize, Serialize};

use super::{Around, Paint, Played};
use crate::is_default;

/// A value that lives in the app under its name in the view, for as long as the view is open.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Live {
    pub key: String,
    /// Another one than before takes the place of what the user made of it; the same one again
    /// changes nothing.
    pub value: LiveValue,
    /// It runs to a new value instead of jumping there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ease: Option<Ease>,
    /// Hears when the user changed it: [`super::Value::Bool`], [`super::Value::Number`] or
    /// [`super::Value::Point`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<u32>,
}

/// What a [`Live`] is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LiveValue {
    /// Off is 0, on is 1.
    Flag(bool),
    Number(f64),
    /// Two numbers, across and down: what a [`super::Behaviour::Point`] moves.
    Place([f64; 2]),
    /// From 0 to 1 in `ms` milliseconds, for as long as it runs.
    Clock {
        ms: u32,
        is_running: bool,
        #[serde(default, skip_serializing_if = "is_default")]
        repeats: bool,
        /// Where it begins, and where it stands when it does not run.
        #[serde(default, skip_serializing_if = "is_default")]
        at: f32,
    },
    /// Where the pointer is over the node or the area with this name ([`super::Look::group`]), in
    /// shares of it: from 0 at its left to 1 at its right, and from its top down. It stays where it
    /// left.
    Pointer {
        over: String,
        /// The places it lands on across, the nearest one: the points of a chart. With them the
        /// arrows walk it too, while the node has the keyboard.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        stops: Vec<f32>,
    },
    /// A clip's player: its second. The add-on hears of it what [`Played`] says.
    Player(Box<Played>),
}

impl Default for LiveValue {
    fn default() -> Self {
        Self::Flag(false)
    }
}

/// A number of a look.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Amount {
    /// What it is, and what stands for it where nothing can move: in a picture of the view.
    pub at: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follows: Option<Box<Follows>>,
}

impl Amount {
    /// How many steps of all that an amount goes through nobody tells apart (our own number): a pixel
    /// of a line across the page.
    const STEPS: f32 = 1000.0;

    /// What it is now for a node that stands there: what it follows, or what it says itself where
    /// nobody knows that value.
    pub fn now(&self, own: &dyn Around) -> f32 {
        let along = self.follows.iter().flat_map(|own| own.along.iter().map(|[_, own]| *own));
        let (least, most) =
            along.fold((f32::MAX, f32::MIN), |(a, b), own| (a.min(own), b.max(own)));
        let step = (most - least) / Self::STEPS;
        self.now_as(own, |now| [now - step, now + step])
    }

    /// The same for one that looks the same between two amounts around the one it is: `looks` says
    /// which. So nothing is drawn anew before it changes ([`Around::looks_the_same`]).
    pub fn now_as(&self, own: &dyn Around, looks: impl Fn(f32) -> [f32; 2]) -> f32 {
        let follows = self.follows.as_deref();
        let now = follows.and_then(|follows| {
            let [across, down] = own.live(&follows.key)?;
            let value = if follows.is_down { down } else { across };
            let now = follows.of(value)?;
            own.looks_the_same(&follows.key, follows.between(value, looks(now)));
            Some(now)
        });
        now.unwrap_or(self.at)
    }
}

impl From<f32> for Amount {
    fn from(at: f32) -> Self {
        Self { at, follows: None }
    }
}

/// A value in the app, and what each place of it comes to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Follows {
    /// The [`Live::key`]. Empty for what the user turns with the node itself or the nearest one
    /// around it ([`super::Behaviour::Range`], [`super::Behaviour::Point`]).
    #[serde(skip_serializing_if = "is_default")]
    pub key: String,
    /// The second number of what has two, a pointer and a point: how far down.
    #[serde(skip_serializing_if = "is_default")]
    pub is_down: bool,
    /// `[value, amount]`, the values rising: between two of them a straight line, beyond the first
    /// and the last what they say.
    pub along: Vec<[f32; 2]>,
    /// How it runs from each point to the next, where that is no straight line.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<Curve>,
}

impl Follows {
    /// What `value` comes to; `None` without a point.
    pub fn of(&self, value: f32) -> Option<f32> {
        let next = self.along.partition_point(|[own, _]| *own <= value);
        let before = next.checked_sub(1).and_then(|at| Some((self.along.get(at)?, at)));
        match (before, self.along.get(next)) {
            (Some(([from, low], at)), Some([to, high])) => {
                let part = (value - from) / (to - from);
                let part = self.curves.get(at).map_or(part, |own| own.at(part));
                Some(low + (high - low) * part)
            }
            (Some(([_, own], _)), None) | (None, Some([_, own])) => Some(*own),
            (None, None) => None,
        }
    }

    /// Between which values around `value` it comes to no more and no less than `amounts`, as far as the
    /// line goes on that `value` lies on.
    fn between(&self, value: f32, amounts: [f32; 2]) -> [f32; 2] {
        let next = self.along.partition_point(|[own, _]| *own <= value);
        let before = next.checked_sub(1).and_then(|at| Some((self.along.get(at)?, at)));
        match (before, self.along.get(next)) {
            (Some(([from, low], _)), Some([to, high])) if low.to_bits() == high.to_bits() => {
                [*from, *to]
            }
            (Some((_, at)), Some(_)) if self.curves.get(at).is_some() => [value, value],
            (Some(([from, low], _)), Some([to, high])) => {
                let [a, b] = amounts.map(|own| from + (own - low) * (to - from) / (high - low));
                [a.min(b).max(*from), a.max(b).min(*to)]
            }
            (Some(([from, _], _)), None) => [*from, f32::INFINITY],
            (None, Some([to, _])) => [f32::NEG_INFINITY, *to],
            (None, None) => [f32::NEG_INFINITY, f32::INFINITY],
        }
    }
}

/// How long a change takes and how it runs. The user's wish for less motion makes all of it nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ease {
    /// At most [`Ease::LONGEST`].
    pub ms: u16,
    #[serde(skip_serializing_if = "is_default")]
    pub curve: Curve,
}

impl Ease {
    pub const LONGEST: u16 = 10_000;

    /// A little beyond its end, and back.
    pub const fn spring(ms: u16) -> Self {
        Self { ms, curve: Curve::Spring }
    }

    /// As fast at each moment: what goes on and on.
    pub const fn even(ms: u16) -> Self {
        Self { ms, curve: Curve::Even }
    }
}

impl From<u16> for Ease {
    /// In milliseconds, quick at first: what answers the user.
    fn from(ms: u16) -> Self {
        Self { ms, curve: Curve::Out }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Curve {
    /// Quick, then slower: what answers the user.
    #[default]
    Out,
    In,
    InOut,
    Even,
    /// A little beyond its end, and back.
    Spring,
}

impl Curve {
    /// How far the change is at a share of its time, both from 0 to 1.
    pub fn at(self, time: f32) -> f32 {
        let time = time.clamp(0.0, 1.0);
        let left = 1.0 - time;
        match self {
            Self::Out => 1.0 - left * left * left,
            Self::In => time * time * time,
            Self::InOut if time < 0.5 => 4.0 * time * time * time,
            Self::InOut => 1.0 - 4.0 * left * left * left,
            Self::Even => time,
            // The usual "back" curve: a tenth beyond its end.
            Self::Spring => {
                const PULL: f32 = 1.701_58;
                1.0 - left * left * ((PULL + 1.0) * left - PULL)
            }
        }
    }
}

/// How a node comes when it was not there before.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Motion {
    /// How it looks when it begins.
    pub from: Paint,
    pub ease: Ease,
    /// It waits this long, so that several come one after the other.
    #[serde(skip_serializing_if = "is_default")]
    pub after_ms: u16,
}

#[cfg(test)]
mod tests {
    use super::{Curve, Follows};

    #[test]
    fn a_look_follows_along_its_points_and_stays_at_the_ends() {
        let along = vec![[0.0, -135.0], [50.0, 0.0], [100.0, 135.0]];
        let own = Follows { along, ..Follows::default() };
        let cases = [
            (-9.0, -135.0),
            (0.0, -135.0),
            (25.0, -67.5),
            (50.0, 0.0),
            (75.0, 67.5),
            (200.0, 135.0),
        ];
        for (value, expected) in cases {
            assert_eq!(own.of(value), Some(expected), "{value}");
        }
        // Two points at one place are a jump, and there the later one counts.
        let jump = Follows { along: vec![[0.0, 1.0], [5.0, 1.0], [5.0, 9.0]], ..own };
        assert_eq!([4.0, 5.0, 6.0].map(|value| jump.of(value)), [1.0, 9.0, 9.0].map(Some));
        assert_eq!(Follows::default().of(1.0), None);
        let along = vec![[0.0, 0.0], [1.0, 8.0], [2.0, 8.0]];
        let bent = Follows { along, curves: vec![Curve::In], ..Follows::default() };
        assert_eq!([0.5, 1.5].map(|value| bent.of(value)), [1.0, 8.0].map(Some));
    }

    #[test]
    fn an_amount_says_between_which_values_it_looks_the_same() {
        // It stands until 10, then goes from 0 to 100 up to 20 and back to 0 up to 40.
        let along = vec![[0.0, 0.0], [10.0, 0.0], [20.0, 100.0], [40.0, 0.0]];
        let own = Follows { along, ..Follows::default() };
        let between = |value, amounts| own.between(value, amounts);
        assert_eq!(between(4.0, [0.0, 1.0]), [0.0, 10.0]);
        assert_eq!(between(15.0, [40.0, 60.0]), [14.0, 16.0]);
        assert_eq!(between(30.0, [40.0, 60.0]), [28.0, 32.0], "the other way");
        assert_eq!(between(19.0, [50.0, 150.0]), [15.0, 20.0], "no further than its line");
        assert_eq!(between(50.0, [0.0, 1.0]), [40.0, f32::INFINITY]);
        assert_eq!(between(-1.0, [0.0, 1.0]), [f32::NEG_INFINITY, 0.0]);
        let bent = Follows { curves: vec![Curve::In; 3], ..own.clone() };
        assert_eq!(bent.between(15.0, [40.0, 60.0]), [15.0; 2], "it changes all the time");
    }

    #[test]
    fn each_curve_begins_at_its_start_and_ends_at_its_end() {
        for curve in [Curve::Out, Curve::In, Curve::InOut, Curve::Even, Curve::Spring] {
            assert!(curve.at(0.0).abs() < 1e-6, "{curve:?}");
            assert!((curve.at(1.0) - 1.0).abs() < 1e-6, "{curve:?}");
        }
        assert!(Curve::Spring.at(0.6) > 1.05, "it goes beyond");
    }
}
