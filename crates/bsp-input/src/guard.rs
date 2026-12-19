//! The typing guard: it blanks the key track while the user types.
//!
//! The recorder cannot know when a game's chat or a password field of an overlay inside the game
//! has the keyboard: it never reads the game (rule `anticheat`). So it reads the typing from the
//! keys themselves, with two rules:
//!
//! - **Chat.** From an Enter until the next Enter or Escape, at most [`CHAT_IDLE_MS`] without a
//!   key: chat opens and sends with Enter in most games.
//! - **Burst.** From the second key outside the capture set within [`BURST_GAP_MS`] until
//!   [`BURST_HOLD_MS`] after the last such key: a chat opened with another key, a name typed
//!   into a field.
//!
//! While either holds, no key is stored. When the guard trips, the log also erases the key
//! samples of the last [`ERASE_MS`] and releases the keys the track shows as held
//! ([`crate::log::LogWriter`]); that is why a burst needs only its second key.
//!
//! The guard is a pure state machine over key changes and their times, so it tests without a
//! window. It sees every key the capture sees while the game is in front, also the keys outside
//! the capture set, which are then dropped.
//!
//! Its limits, stated: a chat opened with another key than Enter is caught only by the burst
//! rule, so up to [`ERASE_MS`] of set keys before the first two foreign keys can stay in a clip
//! cut inside that time; a word of capture-set keys only, typed without Enter, is stored. The
//! four numbers are ours and untuned.

use crate::sample::KeyReport;

/// The chat rule gives up after this long without any key.
pub const CHAT_IDLE_MS: u32 = 20_000;
/// Two keys outside the capture set this close together are typing.
pub const BURST_GAP_MS: u32 = 1_500;
/// The burst rule holds this long after the last key outside the capture set.
pub const BURST_HOLD_MS: u32 = 2_000;
/// What the log erases before the moment the guard trips.
pub const ERASE_MS: u32 = 2_000;

/// What the guard says to one key change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The guard does not hold: a key of the capture set is stored.
    Pass,
    /// The guard starts to hold with this key: erase, release, store nothing.
    Trip,
    /// The guard holds: store nothing.
    Hold,
    /// The guard stops holding with this key (the Enter that sends, an Escape).
    End,
}

/// The typing guard's state (module doc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Guard {
    /// The chat rule holds; the time of the last key.
    chat: Option<u32>,
    /// The last key outside the capture set.
    last_foreign: Option<u32>,
    /// The burst rule holds until then.
    burst_until: Option<u32>,
}

impl Guard {
    /// Whether the guard holds, as of the last [`Guard::expire`].
    pub const fn holds(&self) -> bool {
        self.chat.is_some() || self.burst_until.is_some()
    }

    /// Lets the rules run out at `now`. `Some(end)` when the guard held and no longer does: it
    /// stopped holding at `end`, at or before `now`.
    pub fn expire(&mut self, now: u32) -> Option<u32> {
        let held = self.holds();
        let mut end = 0;
        if let Some(last) = self.chat
            && now >= last.saturating_add(CHAT_IDLE_MS)
        {
            self.chat = None;
            end = end.max(last.saturating_add(CHAT_IDLE_MS));
        }
        if let Some(until) = self.burst_until
            && now >= until
        {
            self.burst_until = None;
            end = end.max(until);
        }
        (held && !self.holds()).then_some(end)
    }

    /// Takes one key change at `t`: a key that went down or up, never a repeat, with its virtual
    /// key and whether it is in the capture set. Call [`Guard::expire`] with `t` first.
    pub fn on_key(&mut self, t: u32, vkey: u16, down: bool, in_set: bool) -> Verdict {
        let held = self.holds();
        if let Some(last) = &mut self.chat {
            *last = t;
        }
        if down {
            match vkey {
                KeyReport::VK_ENTER => self.chat = if self.chat.is_some() { None } else { Some(t) },
                KeyReport::VK_ESCAPE => self.chat = None,
                _ => {}
            }
            if !in_set {
                let typing = self.last_foreign.is_some_and(|last| t - last.min(t) <= BURST_GAP_MS);
                if typing || self.burst_until.is_some() {
                    self.burst_until = Some(t.saturating_add(BURST_HOLD_MS));
                }
                self.last_foreign = Some(t);
            }
        }
        match (held, self.holds()) {
            (false, false) => Verdict::Pass,
            (false, true) => Verdict::Trip,
            (true, true) => Verdict::Hold,
            (true, false) => Verdict::End,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTER: u16 = KeyReport::VK_ENTER;
    const ESCAPE: u16 = KeyReport::VK_ESCAPE;
    /// A letter of the capture set and one outside it.
    const W: u16 = 0x57;
    const L: u16 = 0x4C;

    /// One key down at `t`, after the rules ran out.
    fn down(guard: &mut Guard, t: u32, vkey: u16, in_set: bool) -> Verdict {
        let _ended = guard.expire(t);
        guard.on_key(t, vkey, true, in_set)
    }

    #[test]
    fn an_enter_holds_until_the_next_enter_or_escape() {
        let mut guard = Guard::default();
        assert_eq!(down(&mut guard, 100, W, true), Verdict::Pass);
        assert_eq!(down(&mut guard, 1000, ENTER, false), Verdict::Trip);
        assert_eq!(down(&mut guard, 1200, W, true), Verdict::Hold, "typed text");
        assert_eq!(guard.on_key(1250, W, false, true), Verdict::Hold, "a release too");
        assert_eq!(down(&mut guard, 9000, ENTER, false), Verdict::End, "sent");
        assert_eq!(down(&mut guard, 9100, W, true), Verdict::Pass);

        assert_eq!(down(&mut guard, 20_000, ENTER, false), Verdict::Trip);
        assert_eq!(down(&mut guard, 21_400, ESCAPE, false), Verdict::Hold, "two foreign keys");
        assert_eq!(guard.expire(23_399), None);
        assert_eq!(
            guard.expire(23_400),
            Some(23_400),
            "the burst rule ran out; Escape closed chat"
        );
        assert_eq!(down(&mut guard, 30_000, ENTER, false), Verdict::Trip);
        assert_eq!(down(&mut guard, 32_000, ESCAPE, false), Verdict::End, "closed, no burst");
    }

    #[test]
    fn a_chat_nobody_types_in_gives_up_after_its_idle_time() {
        let mut guard = Guard::default();
        assert_eq!(down(&mut guard, 0, ENTER, false), Verdict::Trip);
        assert_eq!(down(&mut guard, 15_000, W, true), Verdict::Hold, "a key renews it");
        assert_eq!(guard.expire(34_999), None);
        assert_eq!(guard.expire(40_000), Some(35_000), "20 s after the last key");
        assert_eq!(down(&mut guard, 40_000, W, true), Verdict::Pass);
    }

    #[test]
    fn the_second_foreign_key_within_the_gap_trips_and_each_further_one_renews_the_hold() {
        let mut guard = Guard::default();
        assert_eq!(down(&mut guard, 0, L, false), Verdict::Pass, "one key alone is a game key");
        assert_eq!(down(&mut guard, 1600, L, false), Verdict::Pass, "too far apart");
        assert_eq!(down(&mut guard, 3000, L, false), Verdict::Trip);
        assert_eq!(down(&mut guard, 3500, W, true), Verdict::Hold);
        assert_eq!(down(&mut guard, 4900, L, false), Verdict::Hold, "renewed, also past the gap");
        assert_eq!(guard.expire(6899), None);
        assert_eq!(guard.expire(7000), Some(6900), "2 s after the last foreign key");
        assert_eq!(down(&mut guard, 7000, W, true), Verdict::Pass);
        assert_eq!(guard.on_key(7100, L, false, false), Verdict::Pass, "a release starts nothing");
    }
}
