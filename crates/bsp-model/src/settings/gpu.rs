//! The graphics card the user chose, in a form that outlives a restart of Windows.
//!
//! An adapter's LUID is unique only until Windows restarts: the same card may get another one, and
//! its old one may go to another card. So the choice is the card's name, and the LUID only tells
//! two cards of one name apart. Files up to 0.7.1 hold the bare LUID (`general.gpu_luid`): it
//! loads as a choice without a name, which only that LUID answers.

use serde::{Deserialize, Serialize};

/// A chosen graphics card (module doc).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Stored")]
pub struct GpuChoice {
    /// The adapter's name as DXGI gives it; `None` in a choice an older build stored.
    pub name: Option<String>,
    /// The adapter's LUID when it was chosen, as one number (high part shifted left by 32).
    pub luid: u64,
}

impl GpuChoice {
    /// Where the chosen card is among `gpus`, each a LUID and a name; `None` when it is not there.
    pub fn position<'a>(&self, gpus: impl IntoIterator<Item = (u64, &'a str)>) -> Option<usize> {
        let mut first = None;
        for (at, (luid, name)) in gpus.into_iter().enumerate() {
            let is_named = self.name.as_deref() == Some(name);
            if luid == self.luid && (is_named || self.name.is_none()) {
                return Some(at);
            }
            if is_named {
                first = first.or(Some(at));
            }
        }
        first
    }
}

/// A choice by LUID alone, as older builds stored it.
impl From<u64> for GpuChoice {
    fn from(luid: u64) -> Self {
        Self { name: None, luid }
    }
}

/// The shapes a file may hold.
#[derive(Deserialize)]
#[serde(untagged)]
enum Stored {
    Luid(u64),
    Named { name: Option<String>, luid: u64 },
}

impl From<Stored> for GpuChoice {
    fn from(stored: Stored) -> Self {
        match stored {
            Stored::Luid(luid) => luid.into(),
            Stored::Named { name, luid } => Self { name, luid },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    fn named(name: &str, luid: u64) -> GpuChoice {
        GpuChoice { name: Some(name.to_owned()), luid }
    }

    /// Regression: the choice was the LUID alone, so it was lost once Windows restarted.
    #[test]
    fn a_chosen_card_is_found_again_under_the_luid_a_restart_gave_it() {
        let after_restart = [(20, "iGPU"), (21, "RTX")];
        assert_eq!(named("RTX", 11).position(after_restart), Some(1));
        assert_eq!(named("RTX", 20).position(after_restart), Some(1), "its LUID went to another");
        assert_eq!(named("RX", 21).position(after_restart), None, "the card is gone");
        let twins = [(1, "RTX"), (2, "RTX")];
        assert_eq!(named("RTX", 2).position(twins), Some(1), "the LUID tells twins apart");
        assert_eq!(named("RTX", 9).position(twins), Some(0));
        assert_eq!(GpuChoice::from(21).position(after_restart), Some(1), "an older build's");
        assert_eq!(GpuChoice::from(11).position(after_restart), None);
    }

    #[test]
    fn a_choice_round_trips_and_the_bare_luid_of_an_older_file_loads() {
        let old: Settings = serde_json::from_str(r#"{"general":{"gpu_luid":7}}"#).unwrap();
        assert_eq!(old.general.gpu, Some(GpuChoice::from(7)));
        let none: Settings = serde_json::from_str(r#"{"general":{"gpu_luid":null}}"#).unwrap();
        assert_eq!(none.general.gpu, None);
        let mut settings = Settings::default();
        for choice in [named("RTX", 7), GpuChoice::from(7)] {
            settings.general.gpu = Some(choice);
            let json = serde_json::to_string(&settings).unwrap();
            assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), settings);
        }
    }
}
