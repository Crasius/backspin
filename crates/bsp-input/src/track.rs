//! A span of an input track in memory, with the state at its start.
//!
//! [`Track`] is the one shape every side speaks: the log copies a clip's input into one
//! ([`crate::LogReader::copy`]), the file writer appends them ([`crate::file::TrackWriter`]),
//! the file reader loads the part around the playhead into one
//! ([`crate::file::ChunkIndex::load`]), and the trail and key models read it.
//!
//! A span knows what was true at its start, so nothing before it is needed: the summed counts
//! (the cursor's position), the mouse buttons and the keys held, whether the typing guard
//! held, and how far each key was pressed and whether that depth was live ([`DepthState`]).
//! Times are milliseconds of track time: time 0 lies the file's lead before the video's first
//! frame ([`crate::file::LEAD_MS`]).

use bsp_model::clip::overlay::{KeyPos, KeySet};

use crate::sample::{Buttons, DepthSample, KeySample, KeyState, MouseSample};

/// How far every key is pressed at one moment, and whether that depth is live (the depth of a
/// key at a time is its last sample at or before it, with no smoothing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DepthState {
    /// The depth of each key by its table index; 0 is at rest.
    depths: [u16; 256],
    /// Whether the keyboard reported depth then. Where it did not, the caps are drawn from the
    /// key track alone.
    pub live: bool,
}

impl Default for DepthState {
    fn default() -> Self {
        Self { depths: [0; 256], live: false }
    }
}

impl DepthState {
    /// The state after `sample`.
    pub fn apply(&mut self, sample: DepthSample) {
        if let Some(live) = sample.live() {
            self.live = live;
        } else if let Some(depth) = self.depths.get_mut(usize::from(sample.key.index())) {
            *depth = sample.depth;
        }
    }

    /// How far `key` is pressed.
    pub fn depth(&self, key: KeyPos) -> u16 {
        self.depths.get(usize::from(key.index())).copied().unwrap_or(0)
    }

    /// The keys that are not at rest, with their depths, by their table index.
    pub fn pressed(&self) -> impl Iterator<Item = (KeyPos, u16)> + '_ {
        let keys = (0..=u8::MAX).zip(&self.depths);
        keys.filter(|(_, depth)| **depth != 0)
            .map(|(index, depth)| (KeyPos::from_index(index), *depth))
    }

    /// Makes this the state at the start of `span`.
    pub fn write(&self, span: &mut Track) {
        span.depths.clear();
        span.depths.extend(self.pressed());
        span.depth_live = self.live;
    }

    /// The state at the start of `span`.
    pub fn at_start(span: &Track) -> Self {
        let mut state = Self { live: span.depth_live, ..Self::default() };
        for &(key, depth) in &span.depths {
            if let Some(slot) = state.depths.get_mut(usize::from(key.index())) {
                *slot = depth;
            }
        }
        state
    }
}

/// A span of an input track (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four facts of a span that do not depend on each other, each one a flag of the file"
)]
pub struct Track {
    /// The span's first millisecond.
    pub start_ms: u32,
    /// The millisecond after the span's last.
    pub end_ms: u32,
    /// The summed counts before the span, x and y.
    pub cum: [i64; 2],
    /// The mouse buttons held at the span's start.
    pub buttons: Buttons,
    /// The keys down at the span's start.
    pub held: Vec<KeyPos>,
    /// The typing guard holds at the span's start.
    pub guarded: bool,
    /// Whether keys were recorded at all; a track without them shows no keyboard.
    pub keys_recorded: bool,
    /// The mouse samples of the span, by time.
    pub mouse: Vec<MouseSample>,
    /// The key samples of the span, by time.
    pub keys: Vec<KeySample>,
    /// Whether the press depth was recorded at all (a keyboard with analog keys, depth on).
    /// Without it, and wherever it is not live, a cap shows full or empty.
    pub depth_recorded: bool,
    /// The depth is live at the span's start.
    pub depth_live: bool,
    /// The keys that are not at rest at the span's start, with their depths.
    pub depths: Vec<(KeyPos, u16)>,
    /// The depth samples of the span, by time, the live marks among them.
    pub depth: Vec<DepthSample>,
}

impl Track {
    /// Empties the span and keeps its buffers.
    pub fn clear(&mut self) {
        let (mut held, mut mouse, mut keys, mut depths, mut depth) = (
            std::mem::take(&mut self.held),
            std::mem::take(&mut self.mouse),
            std::mem::take(&mut self.keys),
            std::mem::take(&mut self.depths),
            std::mem::take(&mut self.depth),
        );
        held.clear();
        mouse.clear();
        keys.clear();
        depths.clear();
        depth.clear();
        *self = Self { held, mouse, keys, depths, depth, ..Self::default() };
    }

    /// The mouse samples before `at_ms` come first: the index of the first one at or after it.
    pub fn mouse_index(&self, at_ms: u32) -> usize {
        self.mouse.partition_point(|sample| sample.t_ms < at_ms)
    }

    /// The summed counts and the buttons held just before `at_ms`.
    pub fn mouse_state(&self, at_ms: u32) -> ([i64; 2], Buttons) {
        let before = self.mouse.get(..self.mouse_index(at_ms)).unwrap_or(&[]);
        let cum = before.iter().fold(self.cum, step);
        (cum, before.last().map_or(self.buttons, |sample| sample.buttons))
    }

    /// The keys down and whether the typing guard holds just before `at_ms`.
    pub fn key_state(&self, at_ms: u32) -> (KeySet, bool) {
        let mut state = (KeySet::of(&self.held), self.guarded);
        for sample in self.keys.iter().take_while(|sample| sample.t_ms < at_ms) {
            apply_key(&mut state, *sample);
        }
        state
    }

    /// How far every key is pressed, and whether the depth is live, just before `at_ms`.
    pub fn depth_state(&self, at_ms: u32) -> DepthState {
        let mut state = DepthState::at_start(self);
        for sample in self.depth.iter().take_while(|sample| sample.t_ms < at_ms) {
            state.apply(*sample);
        }
        state
    }

    /// Moves the span's start to `from_ms`, folding the samples before it into the start state,
    /// and its end to `to_ms`, dropping the samples from there on.
    pub fn crop(&mut self, from_ms: u32, to_ms: u32) {
        if from_ms > self.start_ms {
            let (cum, buttons) = self.mouse_state(from_ms);
            let (held, guarded) = self.key_state(from_ms);
            let depth = self.depth_state(from_ms);
            (self.cum, self.buttons, self.guarded) = (cum, buttons, guarded);
            self.held.clear();
            self.held.extend(held.iter());
            depth.write(self);
            self.mouse.retain(|sample| sample.t_ms >= from_ms);
            self.keys.retain(|sample| sample.t_ms >= from_ms);
            self.depth.retain(|sample| sample.t_ms >= from_ms);
            self.start_ms = from_ms;
        }
        if to_ms < self.end_ms {
            self.mouse.retain(|sample| sample.t_ms < to_ms);
            self.keys.retain(|sample| sample.t_ms < to_ms);
            self.depth.retain(|sample| sample.t_ms < to_ms);
            self.end_ms = to_ms.max(self.start_ms);
        }
    }

    /// Moves every time of the span `by_ms` earlier; times before that saturate at 0.
    pub fn shift_earlier(&mut self, by_ms: u32) {
        self.start_ms = self.start_ms.saturating_sub(by_ms);
        self.end_ms = self.end_ms.saturating_sub(by_ms);
        for sample in &mut self.mouse {
            sample.t_ms = sample.t_ms.saturating_sub(by_ms);
        }
        for sample in &mut self.keys {
            sample.t_ms = sample.t_ms.saturating_sub(by_ms);
        }
        for sample in &mut self.depth {
            sample.t_ms = sample.t_ms.saturating_sub(by_ms);
        }
    }
}

/// `sum` after `sample`'s movement.
pub(crate) fn step(sum: [i64; 2], sample: &MouseSample) -> [i64; 2] {
    let [x, y] = sum;
    [x + i64::from(sample.dx), y + i64::from(sample.dy)]
}

/// The keys down and the guard after `sample`.
pub(crate) fn apply_key(state: &mut (KeySet, bool), sample: KeySample) {
    match sample.state {
        KeyState::Down => state.0.insert(sample.key),
        KeyState::Up => state.0.remove(sample.key),
        KeyState::GuardStart => state.1 = true,
        KeyState::GuardEnd => state.1 = false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track() -> Track {
        let key = |t_ms, key, state| KeySample { t_ms, key, vkey: 0, state };
        Track {
            start_ms: 0,
            end_ms: 100,
            cum: [10, -10],
            buttons: Buttons::NONE,
            held: vec![KeyPos::W],
            guarded: false,
            keys_recorded: true,
            mouse: vec![
                MouseSample { t_ms: 10, dx: 5, dy: 1, buttons: Buttons::LEFT, wheel: 0 },
                MouseSample { t_ms: 50, dx: -2, dy: 1, buttons: Buttons::NONE, wheel: 1 },
            ],
            keys: vec![
                key(20, KeyPos::A, KeyState::Down),
                key(30, KeyPos::W, KeyState::Up),
                KeySample::mark(40, KeyState::GuardStart),
            ],
            depth_recorded: true,
            depth_live: false,
            depths: vec![(KeyPos::W, 40_000)],
            depth: vec![
                DepthSample::mark(5, true),
                DepthSample { t_ms: 20, key: KeyPos::A, depth: 9_000 },
                DepthSample { t_ms: 30, key: KeyPos::W, depth: 0 },
                DepthSample { t_ms: 50, key: KeyPos::A, depth: 65_535 },
            ],
        }
    }

    #[test]
    fn a_crop_folds_what_it_cuts_into_the_start_state() {
        let mut cropped = track();
        cropped.crop(45, 60);
        assert_eq!((cropped.start_ms, cropped.end_ms), (45, 60));
        assert_eq!((cropped.cum, cropped.buttons), ([15, -9], Buttons::LEFT));
        assert_eq!((cropped.held.as_slice(), cropped.guarded), ([KeyPos::A].as_slice(), true));
        assert_eq!((cropped.mouse.len(), cropped.keys.len()), (1, 0));
        assert_eq!(
            (cropped.depths.as_slice(), cropped.depth_live),
            ([(KeyPos::A, 9_000)].as_slice(), true)
        );
        assert_eq!(cropped.depth.len(), 1, "A bottoms out inside the span");
        assert_eq!(cropped.depth_state(60), track().depth_state(60));
        assert_eq!(cropped.depth_state(60).depth(KeyPos::A), 65_535);
        // The state at any later time is the same from the whole span and from the cropped one.
        assert_eq!(cropped.mouse_state(60), track().mouse_state(60));
        assert_eq!(cropped.key_state(60), track().key_state(60));
        cropped.shift_earlier(45);
        assert_eq!((cropped.start_ms, cropped.end_ms, cropped.mouse[0].t_ms), (0, 15, 5));
    }
}
