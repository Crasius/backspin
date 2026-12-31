//! What an add-on says of a sheet beside its view.

use serde::{Deserialize, Serialize};

use super::MenuEntry;
use crate::is_default;

/// What a [`Kind::Sheet`](super::Kind::Sheet) says beside its children.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SheetParts {
    /// What keys do while it is open and nobody types ([`MenuEntry::key`]). A stage names them below
    /// its cards.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<MenuEntry>,
    /// Of a dialog.
    #[serde(skip_serializing_if = "is_default")]
    pub width: SheetWidth,
    /// What the user would lose if it closed now, for the question the app asks then; empty for
    /// nothing.
    #[serde(skip_serializing_if = "is_default")]
    pub unsaved: String,
}

/// How wide a dialog is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SheetWidth {
    /// 320 points: one question, one field.
    Small,
    /// 400 points.
    #[default]
    Normal,
    /// 560 points: a list to pick from, a picture.
    Wide,
}
