//! One-taps: a headshot kill whose killing shot was the first bullet the player fired
//! after at least [`QUIET`] without firing, with a gun (`Cs2Weapon::is_gun`: no knife, grenade or
//! Zeus), an event of its own.
//!
//! GSI reports no shot, only the magazine (`ammo_clip`) of the weapon in hand in each payload of
//! the `player_weapons` component (`payload`, module doc, Weapons). With the config's `throttle`
//! of 0.1 s a payload carries the change of at most about 0.1 s, so:
//! - **A shot** is a drop of the magazine of the same weapon since the last payload, placed at
//!   the payload's arrival. A drop of exactly 1 is one bullet; 2 or more in one payload is a spray
//!   or a burst (no gun fires two aimed bullets within 0.1 s); this is not tested.
//! - **A candidate** is a single bullet of a gun with no shot in the [`QUIET`] before it. Every
//!   later shot cancels it: the kill may be the later bullet's. A shot in the same payload as the
//!   kill counts before it, so a candidate and the kill in one payload is a one-tap, a second
//!   bullet and the kill in one payload is not.
//! - **The kill** is a rise of `round_killhs` (the tracker's headshot) at most [`KILL_AFTER`]
//!   after the candidate: in the same payload or the next one or two.
//! - **Resets.** A rise of the magazine (a reload, a pickup), another weapon in hand (by its key
//!   and name) or none in hand drop the candidate and start the magazine count over; the time of
//!   the last shot stays, so a reload is no pause by itself: its first bullet is a one-tap only
//!   when the player had not fired in the [`QUIET`] before it. A payload without the component
//!   changes nothing (a config from before it); the tracker starts the watch over when it starts
//!   a match over.
//!
//! The numbers are our own. Precision and recall are not measured on real matches yet: the
//! recorder logs no payloads, so the evidence is the `one_tap` markers in the clips' sidecars.

use bsp_model::time::{TimeSpan, Timestamp};
use serde::{Deserialize, Serialize};

use crate::payload::{Cs2Player, Cs2Weapon};

/// How long the player must not have fired before a shot can be a one-tap: our own number.
const QUIET: TimeSpan = TimeSpan::from_millis(500);

/// How long after its shot a one-tap's headshot may arrive: our own number, two payloads at the
/// config's `throttle` of 0.1 s.
const KILL_AFTER: TimeSpan = TimeSpan::from_millis(200);

/// The magazine count of the weapon in hand and the candidate shot (module doc).
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct OneTapWatch {
    in_hand: Option<InHand>,
    /// The arrival of the last payload whose magazine dropped.
    last_shot: Option<Timestamp>,
    /// The arrival of a single bullet after the quiet whose kill may still come.
    candidate: Option<Timestamp>,
}

/// The weapon in hand as the last payload showed it.
#[derive(Debug, Serialize, Deserialize)]
struct InHand {
    key: String,
    name: String,
    clip: Option<i64>,
}

impl InHand {
    fn is(&self, key: &str, weapon: &Cs2Weapon) -> bool {
        self.key == key && self.name == weapon.name.as_deref().unwrap_or_default()
    }
}

impl OneTapWatch {
    /// Reads the player's payload `player`, received at `now`, for shots (module doc).
    pub(super) fn observe(&mut self, player: &Cs2Player, now: Timestamp) {
        if player.weapons.is_none() {
            return;
        }
        let Some((key, weapon)) = player.weapon_in_hand() else {
            self.in_hand = None;
            self.candidate = None;
            return;
        };
        let Some(in_hand) = self.in_hand.as_mut().filter(|in_hand| in_hand.is(key, weapon)) else {
            let name = weapon.name.as_deref().unwrap_or_default().to_owned();
            let clip = weapon.ammo_clip;
            self.in_hand = Some(InHand { key: key.to_owned(), name, clip });
            self.candidate = None;
            return;
        };
        let (before, after) = (in_hand.clip, weapon.ammo_clip);
        in_hand.clip = after;
        let (Some(before), Some(after)) = (before, after) else { return };
        if after > before {
            self.candidate = None;
        } else if after < before {
            let quiet = self.last_shot.is_none_or(|shot| now.since(shot) >= QUIET);
            let single = before - after == 1 && quiet && weapon.is_gun();
            self.candidate = single.then_some(now);
            self.last_shot = Some(now);
        }
    }

    /// Whether a headshot kill arriving at `now` is a one-tap (module doc, The kill); a candidate
    /// counts once.
    pub(super) fn take_kill(&mut self, now: Timestamp) -> bool {
        self.candidate.take().is_some_and(|shot| now.since(shot) <= KILL_AFTER)
    }
}
