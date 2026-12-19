//! One pass over a whole track for what the editor needs once per clip: the automatic
//! sensitivity, the names of the keys, and the timeline lane's data (the mouse's speed over the
//! clip, the left clicks, the key presses and the typing guard's spans).
//!
//! The pass reads the file a minute at a time, so an hour-long recording never sits in memory
//! whole. The editor runs it on a background worker when it opens a clip.

use std::io::{Read, Seek};

use super::{ChunkIndex, ReadError};
use crate::keys::KeyNames;
use crate::look::AutoCounts;
use crate::sample::{Buttons, KeyState};
use crate::track::Track;

/// The track time one step of the pass holds in memory.
const STEP_MS: u32 = 60_000;

/// What one pass over a track finds (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overview {
    /// The track's automatic sensitivity in counts per pad: the header's when a cut carried one
    /// over, else computed from the whole track ([`AutoCounts`]).
    pub auto_counts: u32,
    /// The virtual key each key position was recorded with, for the caps' labels.
    pub names: KeyNames,
    /// Whether the track holds any mouse sample, and any key sample.
    pub has_mouse: bool,
    pub has_keys: bool,
    /// Whether the clip has press depth: the track holds at least one key's depth while the
    /// depth is live. A file with a depth track a keyboard never reported into (every session
    /// has the track) and a file of the first format have none: the popover's Depth row
    /// says "No press depth for this clip" and every cap shows full or empty.
    pub has_depth: bool,
    /// The span the lane shows, in track time.
    pub span_ms: (u32, u32),
    /// The mouse's movement in counts in each of the lane's equal steps of time.
    pub speed: Vec<u32>,
    /// The times the left button went down.
    pub clicks: Vec<u32>,
    /// The times a key went down.
    pub key_downs: Vec<u32>,
    /// The spans the typing guard held: the lane shows them empty and hatched.
    pub guards: Vec<(u32, u32)>,
}

impl Overview {
    /// Reads the whole track of `index` from `src`. The lane's data covers `span_ms` of track
    /// time (a clip's video is `lead_ms .. lead_ms + duration`) in `steps` equal steps; no step
    /// asks for the sensitivity and the names alone.
    pub fn scan<R: Read + Seek>(
        index: &ChunkIndex,
        src: &mut R,
        span_ms: (u32, u32),
        steps: usize,
    ) -> Result<Self, ReadError> {
        let (from_ms, to_ms) = (span_ms.0, span_ms.1.max(span_ms.0));
        let mut overview =
            Self { span_ms: (from_ms, to_ms), speed: vec![0; steps], ..Self::default() };
        let mut auto = AutoCounts::default();
        let mut guard_from = None;
        let mut span = Track::default();
        let (end_ms, mut at_ms) = (index.end_ms(), 0);
        while at_ms < end_ms {
            let step_end = at_ms.saturating_add(STEP_MS).min(end_ms);
            index.load(src, at_ms, step_end, &mut span)?;
            if span.guarded && guard_from.is_none() {
                guard_from = Some(at_ms);
            }
            overview.take_mouse(&span, &mut auto);
            overview.take_keys(&span, &mut guard_from);
            overview.has_depth |= has_live_depth(&span);
            at_ms = step_end;
        }
        if let Some(from) = guard_from {
            overview.guards.push((from, end_ms));
        }
        overview.guards.retain_mut(|(from, to)| {
            (*from, *to) = ((*from).max(from_ms), (*to).min(to_ms));
            from < to
        });
        overview.auto_counts = index.header().auto_counts.unwrap_or_else(|| auto.finish());
        Ok(overview)
    }

    fn inside(&self, t_ms: u32) -> bool {
        t_ms >= self.span_ms.0 && t_ms < self.span_ms.1
    }

    fn take_mouse(&mut self, span: &Track, auto: &mut AutoCounts) {
        let (from_ms, to_ms) = self.span_ms;
        let length = u64::from(to_ms - from_ms).max(1);
        let steps = self.speed.len() as u64;
        let mut held = span.buttons;
        self.has_mouse |= !span.mouse.is_empty();
        for sample in &span.mouse {
            auto.push(sample);
            let pressed = sample.buttons.contains(Buttons::LEFT) && !held.contains(Buttons::LEFT);
            held = sample.buttons;
            if !self.inside(sample.t_ms) {
                continue;
            }
            if pressed {
                self.clicks.push(sample.t_ms);
            }
            let step = u64::from(sample.t_ms - from_ms) * steps / length;
            if let Some(moved) = self.speed.get_mut(usize::try_from(step).unwrap_or(usize::MAX)) {
                let counts = f32::from(sample.dx).hypot(f32::from(sample.dy)).round();
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a length of at most 46341 counts, never negative"
                )]
                let counts = counts as u32;
                *moved = moved.saturating_add(counts);
            }
        }
    }

    fn take_keys(&mut self, span: &Track, guard_from: &mut Option<u32>) {
        self.has_keys |= !span.keys.is_empty();
        for sample in &span.keys {
            match sample.state {
                KeyState::Down => {
                    self.names.note(sample.key, sample.vkey);
                    if self.inside(sample.t_ms) {
                        self.key_downs.push(sample.t_ms);
                    }
                }
                KeyState::Up => self.names.note(sample.key, sample.vkey),
                KeyState::GuardStart => *guard_from = guard_from.or(Some(sample.t_ms)),
                KeyState::GuardEnd => {
                    if let Some(from) = guard_from.take() {
                        self.guards.push((from, sample.t_ms));
                    }
                }
            }
        }
    }
}

/// Whether `span` holds a key's depth while the depth is live: a key not at rest at its start,
/// or a key's sample after a live mark.
fn has_live_depth(span: &Track) -> bool {
    let mut live = span.depth_live;
    if live && !span.depths.is_empty() {
        return true;
    }
    span.depth.iter().any(|sample| match sample.live() {
        Some(now) => {
            live = now;
            false
        }
        None => live,
    })
}
