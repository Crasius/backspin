//! How a profile turns the banner rule's readings into events: one banner followed from its
//! first view to its last (`crate::fusion`), or the words that stand side by side counted
//! (`crate::tally`). A profile names exactly one; which one is data, never the game's name
//! (rule `detect`, DT-03).

use super::format::{FusionSpec, TallySpec};
use super::{ProfileError, invalid};

/// The state machine a profile's detector runs behind its banner rule.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fuse {
    Banner(FusionSpec),
    Tally(TallySpec),
}

impl Fuse {
    /// The profile's `fusion` or its `tally`, checked; both are refused, and neither is for a
    /// profile without events to make.
    pub(super) fn of(
        fusion: Option<FusionSpec>,
        tally: Option<TallySpec>,
    ) -> Result<Option<Self>, ProfileError> {
        match (fusion, tally) {
            (Some(fusion), None) => {
                let counts_ok = fusion.fire_ticks >= 1
                    && fusion.rearm_ticks >= 1
                    && fusion.life_ticks >= fusion.fire_ticks
                    && fusion.new_name_gap_ticks <= fusion.rearm_ticks;
                if !counts_ok || fusion.confidence_cap > 100 {
                    return Err(invalid(format!("fusion thresholds out of range: {fusion:?}")));
                }
                Ok(Some(Self::Banner(fusion)))
            }
            (None, Some(tally)) => {
                let counts_ok = tally.fire_ticks >= 1
                    && tally.life_ticks >= tally.fire_ticks
                    && tally.gap_ticks < tally.life_ticks;
                if !counts_ok || tally.confidence_cap > 100 {
                    return Err(invalid(format!("tally thresholds out of range: {tally:?}")));
                }
                Ok(Some(Self::Tally(tally)))
            }
            (None, None) => Ok(None),
            _ => Err(invalid("a profile has either `fusion` or `tally`".to_owned())),
        }
    }

    /// The ticks that fire an event; two events are at least this many ticks apart.
    pub const fn fire_ticks(&self) -> u16 {
        match self {
            Self::Banner(fusion) => fusion.fire_ticks,
            Self::Tally(tally) => tally.fire_ticks,
        }
    }

    /// The highest confidence the rule alone reaches, in percent.
    pub const fn confidence_cap(&self) -> u8 {
        match self {
            Self::Banner(fusion) => fusion.confidence_cap,
            Self::Tally(tally) => tally.confidence_cap,
        }
    }
}

#[cfg(test)]
mod tests;
