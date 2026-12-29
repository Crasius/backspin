//! What the clips use on the storage add-ons' targets, for the card at the top of each one's page
//! (`super::move_card`). The figures are what Backspin put there, by the sizes the clips' copies
//! recorded (`bsp_store::library::view::storage_by_target`); nothing asks the add-on or the target.
//!
//! - **What an add-on holds** ([`Held`]): the clips it has a checked copy of, which are those a move
//!   takes (`super::super::moving`), and how many of them live only there.
//! - **One line per target** ([`Stored`]), the largest first: its label, the copies there and their
//!   size and, where some of them have no video on this PC, how many live only there and the room
//!   that saves on this disk. A part that is zero is left out.
//! - **The words are built when the library changes** ([`Figures::follow`], from the app's
//!   `after_library`), never per frame (RS-PERF-01, UR-02): when its number of clips changes and
//!   each time its work (a scan, a read of a clip) settles, since a copy made or a video gone
//!   changes no count. [`Figures::revision`] tells who counts the clips anew.

use bsp_i18n::{Text, t, text};
use bsp_model::addon::AddonId;
use bsp_store::library::view::{KindUsage, TargetUsage, storage_by_target};
use ui_library::Library;

use super::places::size;

/// What the page says when the add-on holds no copy.
pub const NONE_YET: Text = text!("stored.none");

/// The clips an add-on has a checked copy of (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    addon: AddonId,
    /// "1,461 clips, 312 GB".
    pub clips: String,
    /// "18 only there, saving 6.1 GB on this PC".
    pub alone: Option<String>,
}

/// One target's line (module doc), its words built once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub addon: AddonId,
    /// The target's label.
    pub label: String,
    /// "42 clips, 12.4 GB; 18 only there, saving 6.1 GB on this PC".
    pub figures: String,
    /// The whole line.
    pub said: String,
}

/// Every target's line, and what they were built from (module doc).
#[derive(Default)]
pub struct Figures {
    lines: Vec<Stored>,
    held: Vec<Held>,
    /// How often they were built.
    revision: u64,
    /// The library's number of clips the lines were built from.
    count: Option<usize>,
    /// Whether the library had work running last pass.
    busy: bool,
}

impl Figures {
    /// Builds the lines again when `library` changed (module doc).
    pub fn follow(&mut self, library: &Library) {
        let busy = library.is_busy();
        let settled = std::mem::replace(&mut self.busy, busy) && !busy;
        let count = library.entries().len();
        if library.is_loading() || (self.count == Some(count) && !settled) {
            return;
        }
        self.count = Some(count);
        let usage = storage_by_target(library.entries(), |entry| library.is_here(entry.id));
        self.lines = lines(usage);
        self.held = held(library);
        self.revision += 1;
    }

    /// In another language the figures are written again with the next [`Self::follow`].
    pub fn say_again(&mut self) {
        self.count = None;
    }

    pub fn lines(&self) -> &[Stored] {
        &self.lines
    }

    /// What the add-on `addon` holds; `None` without a clip a move takes.
    pub fn held(&self, addon: &str) -> Option<&Held> {
        self.held.iter().find(|held| held.addon.as_str() == addon)
    }

    /// The add-on that holds the most.
    pub fn fullest(&self) -> Option<&AddonId> {
        self.held.first().map(|held| &held.addon)
    }

    /// Another number each time the library's clips were counted again.
    pub fn revision(&self) -> u64 {
        self.revision
    }
}

/// What every add-on holds, the one with the most bytes first.
fn held(library: &Library) -> Vec<Held> {
    let mut all: Vec<(AddonId, KindUsage, KindUsage)> = Vec::new();
    for entry in library.entries() {
        let is_here = library.is_here(entry.id);
        let copies = &entry.sidecar.copies;
        for (at, copy) in copies.iter().enumerate().filter(|(_, copy)| copy.stands_for_video) {
            // One clip, also with copies in two targets of the add-on.
            if copies[..at].iter().any(|one| one.addon == copy.addon && one.stands_for_video) {
                continue;
            }
            let place = all.iter().position(|(addon, ..)| *addon == copy.addon);
            let place = place.unwrap_or_else(|| {
                all.push((copy.addon.clone(), KindUsage::default(), KindUsage::default()));
                all.len() - 1
            });
            let (_, clips, alone) = &mut all[place];
            for usage in [Some(clips), (!is_here).then_some(alone)].into_iter().flatten() {
                usage.count = usage.count.saturating_add(1);
                usage.bytes = usage.bytes.saturating_add(entry.size);
            }
        }
    }
    all.sort_by(|(a, x, _), (b, y, _)| y.bytes.cmp(&x.bytes).then(a.as_str().cmp(b.as_str())));
    all.into_iter()
        .map(|(addon, clips, alone)| Held {
            addon,
            clips: t!("stored.clips", count = clips.count, size = size(clips.bytes.as_bytes())),
            alone: (alone.count > 0).then(|| {
                let saved = size(alone.bytes.as_bytes());
                t!("stored.alone", alone = alone.count, saved = saved)
            }),
        })
        .collect()
}

/// The lines of `usage`, in its order (largest first).
fn lines(usage: Vec<TargetUsage>) -> Vec<Stored> {
    usage
        .into_iter()
        .map(|place| {
            let figures = figures(place.stored, place.only_there);
            let said = format!("{}: {figures}", place.label);
            Stored { addon: place.addon, label: place.label, figures, said }
        })
        .collect()
}

/// "42 clips, 12.4 GB", and "; 18 only there, saving 6.1 GB on this PC" where some are.
fn figures(stored: KindUsage, only_there: KindUsage) -> String {
    let (count, size) = (stored.count, stored.bytes.to_string());
    if only_there.count == 0 {
        return t!("stored.clips", count, size);
    }
    let (alone, saved) = (only_there.count, only_there.bytes.to_string());
    t!("stored.clips_alone", count, size, alone, saved)
}

#[cfg(test)]
mod tests {
    use bsp_model::units::ByteSize;

    use super::*;

    #[test]
    fn a_line_says_what_is_there_and_only_what_lives_only_there_when_some_does() {
        let usage = |count, bytes| KindUsage { count, bytes: ByteSize::from_bytes(bytes) };
        assert_eq!(figures(usage(1, 300_000_000), KindUsage::default()), "1 clip, 300\u{a0}MB");
        assert_eq!(
            figures(usage(42, 12_400_000_000), usage(18, 6_100_000_000)),
            "42 clips, 12.4\u{a0}GB; 18 only there, saving 6.1\u{a0}GB on this PC"
        );
    }
}
