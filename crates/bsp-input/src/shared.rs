//! A clip's track as add-ons get it (`backspin_contract::input`): in the clip's own time, in the
//! contract's rows, a stretch at a time.
//!
//! [`Recorded`] holds the open companion file, its chunk headers and what is said of the whole
//! clip; a stretch reads only its own chunks. The file stays open for as long as it is held, so
//! whoever holds it lets go of it when the clip changes.

use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use backspin_contract::clip::Span;
use backspin_contract::input::{self as shared, About, Input, Key, Moved, Press, Pressed, Start};
use bsp_model::clip::overlay::KeyPos;

use crate::file::{ChunkIndex, Overview, ReadError};
use crate::keys::{KeyNames, every_key, label};
use crate::sample::{DepthSample, KeySample, KeyState, MouseSample};
use crate::track::Track;

/// The recorded input of one clip (module doc).
#[derive(Debug)]
pub struct Recorded<R> {
    index: ChunkIndex,
    source: R,
    about: About,
    /// The track's time at the clip's first picture.
    lead: i64,
}

impl Recorded<BufReader<File>> {
    /// Opens the companion file of a clip and reads it through once.
    pub fn open(companion: &Path) -> Result<Self, ReadError> {
        Self::new(BufReader::new(File::open(companion)?))
    }
}

impl<R: Read + Seek> Recorded<R> {
    pub fn new(mut source: R) -> Result<Self, ReadError> {
        let index = ChunkIndex::scan(&mut source)?;
        let overview = Overview::scan(&index, &mut source, (0, 0), 0)?;
        let about = about(&overview);
        let lead = i64::from(index.header().lead_ms);
        Ok(Self { index, source, about, lead })
    }

    pub const fn about(&self) -> &About {
        &self.about
    }

    /// The input from `from` to before `to`, times of the clip: at most [`shared::MOST`], and
    /// nothing from before the recording.
    pub fn between(&mut self, from: Span, to: Span) -> Result<Input, ReadError> {
        let start = self.track_ms(from);
        let most = start.saturating_add(u32::try_from(shared::MOST.0).unwrap_or(u32::MAX));
        let end = self.track_ms(to).clamp(start, most);
        let mut track = Track::default();
        self.index.load(&mut self.source, start, end, &mut track)?;
        let at = |t_ms: u32| i32::try_from(i64::from(t_ms) - self.lead).unwrap_or(i32::MAX);
        Ok(Input {
            from: Span(i64::from(start) - self.lead),
            to: Span(i64::from(end) - self.lead),
            start: start_of(&track),
            mouse: track.mouse.iter().map(|own| moved(own, at(own.t_ms))).collect(),
            keys: track.keys.iter().map(|own| pressed(*own, at(own.t_ms))).collect(),
            // A clip whose press depth was not recorded has none, whatever its file holds.
            depth: (track.depth.iter().filter(|_| track.depth_recorded))
                .map(|own| depth(*own, at(own.t_ms)))
                .collect(),
        })
    }

    /// A time of the clip in the track's.
    fn track_ms(&self, at: Span) -> u32 {
        let ms = at.0.saturating_add(self.lead).max(0);
        u32::try_from(ms).unwrap_or(u32::MAX)
    }
}

fn key(key: KeyPos) -> Key {
    Key(key.bits())
}

/// What is said of the whole track that `overview` read.
pub fn about(overview: &Overview) -> About {
    About {
        has_mouse: overview.has_mouse,
        has_keys: overview.has_keys,
        has_depth: overview.has_depth,
        reach: overview.auto_counts,
        names: names(&overview.names),
    }
}

/// What stands on every key of the board.
fn names(recorded: &KeyNames) -> Vec<(Key, String)> {
    every_key().map(|own| (key(own), label(own, recorded))).collect()
}

fn start_of(track: &Track) -> Start {
    Start {
        mouse: track.cum,
        buttons: shared::Buttons(track.buttons.bits()),
        down: track.held.iter().copied().map(key).collect(),
        is_hidden: track.guarded,
        is_deep: track.depth_recorded && track.depth_live,
        depth: track.depths.iter().map(|(own, depth)| (key(*own), *depth)).collect(),
    }
}

fn moved(own: &MouseSample, at: i32) -> Moved {
    let buttons = shared::Buttons(own.buttons.bits());
    Moved { at, x: own.dx, y: own.dy, buttons, wheel: own.wheel }
}

fn pressed(own: KeySample, at: i32) -> Pressed {
    let press = match own.state {
        KeyState::Down => Press::Down,
        KeyState::Up => Press::Up,
        KeyState::GuardStart => Press::Hidden,
        KeyState::GuardEnd => Press::Shown,
    };
    Pressed { at, key: key(own.key), press }
}

/// A mark of whether the depth is live has key 0 on both sides.
fn depth(own: DepthSample, at: i32) -> shared::Depth {
    shared::Depth { at, key: key(own.key), depth: own.depth }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::synthetic;

    #[test]
    fn a_stretch_is_in_the_clips_time_and_says_what_held_before_it() {
        let mut own = Recorded::new(Cursor::new(synthetic::file(13, 7))).unwrap();
        let about = own.about().clone();
        assert!(about.has_mouse && about.has_keys && about.reach > 50);
        assert_eq!((about.name(Key(0x11)), about.name(Key(0x39))), (Some("W"), Some("")));

        let whole = own.between(Span(-60_000), Span(60_000)).unwrap();
        assert_eq!(whole.from, Span(-shared::LEAD.0), "nothing before the recording");
        let part = own.between(Span(2_000), Span(3_000)).unwrap();
        assert_eq!((part.from, part.to), (Span(2_000), Span(3_000)));
        let is_before = |own: &&Moved| own.at < 2_000;
        let moved: i64 = whole.mouse.iter().filter(is_before).map(|own| i64::from(own.x)).sum();
        assert_eq!(part.start.mouse[0], whole.start.mouse[0] + moved);
        assert!(part.mouse.iter().all(|own| (2_000..3_000).contains(&own.at)));
        let rows: Vec<Moved> =
            whole.mouse.iter().copied().skip_while(|own| own.at < 2_000).collect();
        assert_eq!(part.mouse.0, rows[..part.mouse.len()]);
        // W is pressed for the first 700 ms of every 1,300 of the track, which begins 5 s earlier.
        assert!(part.start.down.contains(&Key(0x11)), "7,000 is 500 into a press");
    }

    #[test]
    fn a_stretch_has_an_end_whatever_is_asked_for() {
        let mut own = Recorded::new(Cursor::new(synthetic::file(80, 7))).unwrap();
        let long = own.between(Span(0), Span(i64::MAX)).unwrap();
        assert_eq!((long.from, long.to), (Span(0), shared::MOST));
        let none = own.between(Span(5_000), Span(1_000)).unwrap();
        assert_eq!((none.from, none.to, none.mouse.len()), (Span(5_000), Span(5_000), 0));
    }
}
