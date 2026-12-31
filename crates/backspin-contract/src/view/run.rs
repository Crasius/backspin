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
