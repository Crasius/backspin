//! Words with more than one look in the same lines, each piece a [`Run`].

use serde::{Deserialize, Serialize};

use super::{Amount, Effect, Icon, Letters};
use crate::drawing::Color;
use crate::is_default;

/// A piece of a [`super::Kind::Text`] with a look of its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Run {
    /// `{}` in it stands for what [`Run::says`] comes to.
    pub text: String,
    /// Before the words, as high as they are.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ink: Option<Color>,
    /// Behind the words: a marked place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<Color>,
    #[serde(skip_serializing_if = "is_default")]
    pub letters: Letters,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<WordLine>,
    #[serde(skip_serializing_if = "is_default")]
    pub hint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub says: Option<Says>,
    /// It is a link, and this is what the add-on hears of a click on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<u32>,
    /// What a click on it does in the app before that; with either of them it is a link.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub does: Vec<Effect>,
}

impl Run {
    pub const fn is_link(&self) -> bool {
        self.action.is_some() || !self.does.is_empty()
    }
}

/// A line at words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WordLine {
    Under,
    Through,
}

/// A number in words that follows a value in the app. Its room is that of the widest it can be, so
/// nothing around it moves while it runs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Says {
    pub number: Amount,
    pub form: Form,
}

/// How a number is said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Form {
    /// With so many digits behind the point.
    Number(u8),
    /// Seconds as `1:05`, with so many digits behind them.
    Time(u8),
    /// The one of these at this place, the first at 0.
    OneOf(Vec<String>),
}

impl Default for Form {
    fn default() -> Self {
        Self::Number(0)
    }
}

impl Form {
    /// What it makes of `now`, in the user's language: `number` writes one with so many digits, and `point`
    /// stands between a time and its parts.
    pub fn of(&self, now: f32, point: char, number: impl Fn(f64, u8) -> String) -> String {
        match self {
            Self::Number(digits) => number(now.into(), *digits),
            Self::Time(digits) => time(now.into(), *digits, point),
            Self::OneOf(all) => {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a place"
                )]
                let at = now.round().max(0.0) as usize;
                all.get(at.min(all.len().saturating_sub(1))).cloned().unwrap_or_default()
            }
        }
    }
}

/// Seconds as `1:05`, with hours `1:02:05`, and with two digits after a `point` `1:05.40`.
pub fn time(seconds: f64, digits: u8, point: char) -> String {
    let parts = 10_u64.pow(u32::from(digits.min(3)));
    #[expect(clippy::cast_precision_loss, reason = "at most a thousand")]
    let exact = seconds.max(0.0) * parts as f64;
    // A second is over when it is; its parts are the nearest, as the picture's own time is no round one.
    let exact = if parts == 1 { exact } else { exact.round() };
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "whole parts")]
    let exact = exact as u64;
    let (all, rest) = (exact / parts, exact % parts);
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    let digits = usize::from(digits.min(3));
    let rest = if parts > 1 { format!("{point}{rest:0digits$}") } else { String::new() };
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}{rest}")
    } else {
        format!("{minutes}:{seconds:02}{rest}")
    }
}

#[cfg(test)]
mod tests {
    use super::time;

    #[test]
    fn a_time_has_hours_only_when_there_are_some() {
        let whole = [0.0, 65.9, 3725.0, -4.0].map(|seconds| time(seconds, 0, '.'));
        assert_eq!(whole, ["0:00", "1:05", "1:02:05", "0:00"]);
    }

    #[test]
    fn the_parts_of_a_second_are_the_nearest_ones() {
        // What a look follows has the precision of an `f32`: 24.15 is a little less there.
        let near = [24.15_f32, 59.999, 3600.5].map(|seconds| time(seconds.into(), 2, '.'));
        assert_eq!(near, ["0:24.15", "1:00.00", "1:00:00.50"]);
        assert_eq!(time(12.0, 2, ','), "0:12,00");
    }
}
