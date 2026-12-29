//! Which layers of add-ons stand over a clip's picture: what the user switched, never what a layer
//! shows or how it looks, which is the add-on's.
//!
//! - **One switch, and one per layer.** [`Layers::on`] is the switch for all of them, off until the
//!   user turns it on; a layer the user leaves out is named in [`Layers::off`]. A layer that comes
//!   with a new add-on therefore shows wherever the switch is on.
//! - **Whose value.** A clip has its own (`Sidecar::layers`), else its game's, else the one for all
//!   games ([`crate::settings::LayerSettings`]).
//! - **Older files.** The switches of the input overlay the app drew itself ([`InputOverlay`]) are
//!   read as those of the two add-ons that draw it now, until the user says otherwise ([`Own`]).
//!   Nothing rewrites the old value.

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize};

use super::InputOverlay;
use super::overlay::Lenient;

/// The two layers that were the app's own input overlay.
const MOUSE: &str = "mouse-overlay/pad";
const KEYS: &str = "keyboard-overlay/keys";

/// The switches of the layers over a clip, or over the clips of a game (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Layers {
    pub on: bool,
    /// The layers left out, by `<add-on>/<contribution>`.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub off: BTreeSet<String>,
}

/// What a clip's file says about its own switches.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Own {
    /// Nothing: a file from before the switches, or a clip nobody chose for.
    #[default]
    Unsaid,
    /// `null`: the user took them away, also those an older version had.
    Follows,
    These(Layers),
}

impl Own {
    pub(crate) const fn is_unsaid(&self) -> bool {
        matches!(self, Self::Unsaid)
    }
}

/// Switches a newer version wrote in a shape of its own say nothing here; the clip still opens.
pub(crate) fn read<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Own, D::Error> {
    Ok(match Option::<Lenient<Layers>>::deserialize(deserializer)? {
        None => Own::Follows,
        Some(own) => own.known().map_or(Own::Unsaid, Own::These),
    })
}

/// Whose switches: the clip's own, its game's or those for all games.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Whose {
    #[default]
    Clip,
    Game,
    All,
}

impl Layers {
    /// Whether the layer `contribution` of `addon` stands over the clip.
    pub fn shows(&self, addon: &str, contribution: &str) -> bool {
        self.on && self.has(addon, contribution)
    }

    /// Whether that layer is one of those the switch for all of them shows.
    pub fn has(&self, addon: &str, contribution: &str) -> bool {
        !self.off.contains(&name(addon, contribution))
    }

    /// `old`, the overlay the app drew itself, switched as the layers that draw it now are: what the
    /// video of a link still has in its picture.
    #[must_use]
    pub fn switch(&self, mut old: InputOverlay) -> InputOverlay {
        old.on = self.on;
        old.mouse.on = !self.off.contains(MOUSE);
        old.keys.on = !self.off.contains(KEYS);
        old
    }

    /// Takes that layer in or leaves it out.
    pub fn put(&mut self, (addon, contribution): (&str, &str), is_in: bool) {
        let name = name(addon, contribution);
        if is_in {
            self.off.remove(&name);
        } else {
            self.off.insert(name);
        }
    }
}

fn name(addon: &str, contribution: &str) -> String {
    format!("{addon}/{contribution}")
}

impl From<&InputOverlay> for Layers {
    fn from(old: &InputOverlay) -> Self {
        let parts = [(MOUSE, old.mouse.on), (KEYS, old.keys.on)];
        let off = parts.into_iter().filter(|(_, is_on)| !is_on).map(|(name, _)| name.to_owned());
        Self { on: old.on, off: off.collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::Sidecar;

    #[test]
    fn a_clip_whose_switches_were_taken_away_follows_also_with_an_old_overlay() {
        let dir = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
        let path = std::path::Path::new(&dir).join("tests/fixtures/sidecar_v4_depth.json");
        let mut clip: Sidecar =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert!(clip.own_layers().unwrap().on, "the old overlay's switch");
        let again = |clip: &Sidecar| -> Sidecar {
            serde_json::from_str(&serde_json::to_string(clip).unwrap()).unwrap()
        };
        clip.layers = Own::Follows;
        assert_eq!((again(&clip).own_layers(), again(&clip) == clip), (None, true));
        clip.layers = Own::These(Layers::default());
        assert_eq!(again(&clip).own_layers(), Some(Layers::default()));
        assert!(again(&clip).overlay.is_some(), "the old one stays in the file");
    }
}
