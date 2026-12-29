//! The settings the app draws for an add-on.

use serde::{Deserialize, Serialize};

use crate::is_default;

/// The fact that holds a clip's own values of its add-on's settings, those a game can have too
/// ([`Setting::is_per_game`]): an encoded map from key to value. They win over the game's.
pub const CLIP_SETTINGS: &str = "settings";

/// One setting; the app draws it and keeps its value.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setting {
    /// The field's name.
    pub key: String,
    pub label: String,
    #[serde(skip_serializing_if = "is_default")]
    pub hint: String,
    /// The heading it stands under.
    #[serde(skip_serializing_if = "is_default")]
    pub group: String,
    pub kind: SettingKind,
    /// The shipped value: what the app shows while the user changed nothing.
    pub default: SettingValue,
    /// Whether a game can have a value of its own.
    #[serde(skip_serializing_if = "is_default")]
    pub is_per_game: bool,
    /// Kept like every other and shown on no page of the app: the add-on has a page of its own for
    /// it.
    #[serde(skip_serializing_if = "is_default")]
    pub is_hidden: bool,
    /// The key of a switch that must be on for this one to matter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs: Option<String>,
}

impl Setting {
    /// Whether what stands in it is the user's own and may be an address ([`Permission::Entered`]).
    pub(super) fn holds_an_address(&self) -> bool {
        let is_empty = matches!(&self.default, SettingValue::Text(own) if own.is_empty());
        let is_text = matches!(self.kind, SettingKind::Text { .. }) && is_empty;
        (is_text || self.is_secret()) && !self.is_per_game
    }

    pub(super) fn is_secret(&self) -> bool {
        matches!(self.kind, SettingKind::Secret { .. })
    }
}

/// What a setting holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum SettingKind {
    #[default]
    Switch,
    Number {
        min: f64,
        max: f64,
        step: f64,
        unit: String,
    },
    Text {
        placeholder: String,
    },
    /// Kept by Windows; the add-on never sees the value.
    Secret {
        placeholder: String,
    },
    /// One of these.
    Choice {
        choices: Vec<SettingChoice>,
    },
    Folder,
    Key,
}

/// One of the choices of a setting.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingChoice {
    /// What the setting holds then: the variant of an enum by its name.
    pub value: String,
    pub label: String,
    #[serde(skip_serializing_if = "is_default")]
    pub hint: String,
}

/// A setting's value as it stands in the add-on's settings: a switch as true or false, a number,
/// everything else as text (a choice by its name). It is written bare, so the add-on's own
/// struct reads it: `15`, never `15.0`, for a whole number.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingValue {
    Switch(bool),
    Number(f64),
    Text(String),
}

/// As it stands in a log: `"9"`, `4`, `true`.
impl std::fmt::Display for SettingValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Switch(is_on) => write!(f, "{is_on}"),
            Self::Number(number) => write!(f, "{number}"),
            Self::Text(text) => write!(f, "{text:?}"),
        }
    }
}

impl Default for SettingValue {
    fn default() -> Self {
        Self::Switch(false)
    }
}

/// The settings of an add-on by their keys: what the blobs of
/// [`crate::link::AddonState::settings`] and [`crate::link::ToHost::SaveSettings`] hold.
pub type SettingValues = std::collections::BTreeMap<String, SettingValue>;

impl Serialize for SettingValue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        /// Up to here a float holds every whole number.
        const WHOLE: f64 = 9_007_199_254_740_992.0;
        match self {
            Self::Switch(is_on) => serializer.serialize_bool(*is_on),
            #[expect(clippy::cast_possible_truncation, reason = "a whole number in range")]
            Self::Number(number) if number.fract() == 0.0 && number.abs() <= WHOLE => {
                serializer.serialize_i64(*number as i64)
            }
            Self::Number(number) => serializer.serialize_f64(*number),
            Self::Text(text) => serializer.serialize_str(text),
        }
    }
}

impl<'de> Deserialize<'de> for SettingValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Read;
        impl serde::de::Visitor<'_> for Read {
            type Value = SettingValue;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("true, false, a number or a text")
            }
            fn visit_bool<E>(self, is_on: bool) -> Result<SettingValue, E> {
                Ok(SettingValue::Switch(is_on))
            }
            #[expect(clippy::cast_precision_loss, reason = "no setting is that large")]
            fn visit_i64<E>(self, number: i64) -> Result<SettingValue, E> {
                Ok(SettingValue::Number(number as f64))
            }
            #[expect(clippy::cast_precision_loss, reason = "no setting is that large")]
            fn visit_u64<E>(self, number: u64) -> Result<SettingValue, E> {
                Ok(SettingValue::Number(number as f64))
            }
            fn visit_f64<E>(self, number: f64) -> Result<SettingValue, E> {
                Ok(SettingValue::Number(number))
            }
            fn visit_str<E>(self, text: &str) -> Result<SettingValue, E> {
                Ok(SettingValue::Text(text.to_owned()))
            }
        }
        deserializer.deserialize_any(Read)
    }
}
