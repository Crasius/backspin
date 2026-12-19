//! The stage's Export list: what is taken, its head line and the sound an export asks for; what
//! each preset makes of it and which entries rest and why are `bsp_model::settings::columns`, the
//! library's clip menu's rule too.
//!
//! - **What is taken.** The Viewer exports the whole clip with the sound as it plays: a muted
//!   track is left out, a volume is applied ([`viewer_gains`]). Trim exports the kept part with
//!   the tracks whose keep switch is on ([`trim_gains`]). The head line names both: "Whole clip,
//!   0:48" or "Kept part, 0:28.70", and the tracks ("Game, Microphone", "Game only", "No
//!   sound").
//! - **Each entry** follows Trim's handles, so it says what the cut is worth while they move.
//! - **The gains** are in percent of a track's level, one per track in file order, 0 for a track
//!   left out (`bsp_ipc::SoundAsk::Mix`); the app turns them into the preset's sound.

use bsp_model::clip::{AudioTrackKind, Sidecar};
use bsp_model::settings::{ClipFacts, clip_facts};
use bsp_model::time::TimeSpan;

use crate::logic::timecode;

/// The line under the list: a re-encoding export says so before it runs (rule `ui`).
pub const NOTE: &str = "Re-encodes a copy into the Exports folder.";

/// What an export from the stage takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The Viewer's whole clip, this long.
    Whole(TimeSpan),
    /// Trim's kept part, this long.
    Kept(TimeSpan),
}

impl Part {
    pub const fn length(self) -> TimeSpan {
        match self {
            Self::Whole(length) | Self::Kept(length) => length,
        }
    }
}

/// What `bsp_model::settings::plan` needs of `part` of the clip of `sidecar` with the tracks
/// `gains` keeps.
pub fn facts(sidecar: &Sidecar, part: Part, gains: &[u16]) -> ClipFacts {
    let kept = (0..sidecar.audio.len()).filter(|at| is_kept(gains, *at)).count();
    clip_facts(sidecar, part.length(), kept)
}

/// The head line, left and right: what is taken and its tracks (module doc).
pub fn head(part: Part, kinds: &[AudioTrackKind], gains: &[u16]) -> [String; 2] {
    let taken = match part {
        Part::Whole(length) => format!("Whole clip, {}", timecode::clock(length)),
        Part::Kept(length) => format!("Kept part, {}", timecode::hundredths(length)),
    };
    let kept: Vec<&str> = kinds
        .iter()
        .enumerate()
        .filter(|(at, _)| is_kept(gains, *at))
        .map(|(_, kind)| kind.label())
        .collect();
    let sound = match kept.as_slice() {
        [] => "No sound".to_owned(),
        [one] if kinds.len() > 1 => format!("{one} only"),
        all => all.join(", "),
    };
    [taken, sound]
}

/// Whether the track at `at` is in the export: a gain past the list's end keeps it.
fn is_kept(gains: &[u16], at: usize) -> bool {
    gains.get(at).is_none_or(|gain| *gain > 0)
}

/// The Viewer's gains: each track's `(volume, muted)` as the player plays it, through the
/// mixer's loudness curve (`ui_player::gain`), in percent.
pub fn viewer_gains(levels: impl IntoIterator<Item = (f32, bool)>) -> Vec<u16> {
    levels
        .into_iter()
        .map(|(volume, muted)| {
            let percent = (ui_player::gain(volume, muted) * 100.0).round().clamp(0.0, 100.0);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "rounded and held to 0 to 100"
            )]
            let percent = percent as u16;
            percent
        })
        .collect()
}

/// Trim's gains: a kept track as it is, the others left out.
pub fn trim_gains(keep: &[bool]) -> Vec<u16> {
    keep.iter().map(|kept| if *kept { 100 } else { 0 }).collect()
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::AudioTrackKind::{Game, Microphone};
    use bsp_model::time::TimeSpan;

    use super::*;

    #[test]
    fn the_head_names_the_part_and_the_tracks_it_keeps() {
        let kinds = [Game, Microphone];
        let whole = head(Part::Whole(TimeSpan::from_secs(48)), &kinds, &[100, 0]);
        assert_eq!(whole, ["Whole clip, 0:48".to_owned(), "Game only".to_owned()]);
        let kept = head(Part::Kept(TimeSpan::from_millis(28_700)), &kinds, &[100, 100]);
        assert_eq!(kept, ["Kept part, 0:28.70".to_owned(), "Game, Microphone".to_owned()]);
        assert_eq!(head(Part::Kept(TimeSpan::ZERO), &kinds, &[0, 0])[1], "No sound");
        assert_eq!(head(Part::Whole(TimeSpan::ZERO), &[Game], &[])[1], "Game", "one of one");
    }

    #[test]
    fn the_gains_follow_the_viewers_mix_and_trims_switches() {
        assert_eq!(viewer_gains([(1.0, false), (1.0, true), (0.5, false)]), [100, 0, 13]);
        assert_eq!(trim_gains(&[true, false]), [100, 0]);
        let sidecar_tracks =
            |gains: &[u16]| usize::from(is_kept(gains, 0)) + usize::from(is_kept(gains, 1));
        assert_eq!(sidecar_tracks(&[100, 0]), 1);
        assert_eq!(sidecar_tracks(&[]), 2, "no list keeps every track");
    }
}
