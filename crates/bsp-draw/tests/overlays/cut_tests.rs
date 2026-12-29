//! What a saved part of a clip shows, and an export's jumps through its track.

use std::io::Cursor;

use backspin_contract::clip::Span;
use backspin_contract::input::Input;
use bsp_input::shared::Recorded;
use bsp_input::{file, synthetic};
use bsp_model::time::TimeSpan;
use keyboard_overlay::board::{Cap, cap_of};
use keyboard_overlay::keys::{self, CapState};
use mouse_overlay::look::{MousePreset, counts_per_pad};
use mouse_overlay::trail::{HISTORY_MS, Trail, build};

use crate::boards::board;

/// The input a layer needs to draw `at_ms` of the clip `track` belongs to.
fn around(track: &mut Recorded<Cursor<Vec<u8>>>, at_ms: i64) -> Input {
    track.between(Span(at_ms - HISTORY_MS), Span(at_ms + 1)).unwrap()
}

/// The keyboard's keys, as a shooter shows them.
fn caps() -> Vec<Option<Cap>> {
    let (layout, _) = board("shooter", &[], 0.0);
    layout.caps.iter().map(|cap| cap_of(&cap.id)).collect()
}

fn states(input: &Input, caps: &[Option<Cap>], at_ms: i64) -> Vec<CapState> {
    keys::state(input, caps, 100, at_ms)
}

/// The mouse's path at `at_ms` in every look the pad brings.
fn trails(input: &Input, reach: u32, at_ms: i64) -> Vec<Trail> {
    let of = |preset: MousePreset| {
        let (look, mut trail) = (preset.look(), Trail::default());
        build(&mut trail, input, &look, counts_per_pad(&look, reach), at_ms);
        trail
    };
    MousePreset::ALL.into_iter().map(of).collect()
}

#[test]
fn a_cut_file_draws_the_frames_its_source_drew() {
    let source = synthetic::file(20, 5);
    // The video cut keeps 6 s to 12 s of the source's video.
    let (in_at, out_at) = (TimeSpan::from_secs(6), TimeSpan::from_secs(12));
    let cut = file::cut(&mut Cursor::new(&source), Vec::new(), in_at, out_at).unwrap();
    let mut source = Recorded::new(Cursor::new(source)).unwrap();
    let mut cut = Recorded::new(Cursor::new(cut)).unwrap();
    let reach = source.about().reach;
    assert_eq!(cut.about().reach, reach, "the pad's sensitivity is the whole clip's");

    let caps = caps();
    // Times in the cut's video: its first frame, the next, the middle, its last.
    for video_ms in [0, 16, 1000, 2504, 3333, 5990] {
        let source_ms = 6000 + video_ms;
        let (from_source, from_cut) = (around(&mut source, source_ms), around(&mut cut, video_ms));
        let drawn = trails(&from_cut, reach, video_ms);
        assert_eq!(drawn, trails(&from_source, reach, source_ms), "at {video_ms} ms");
        assert!(drawn.iter().all(|trail| trail.points.len() > 2), "a line at {video_ms} ms");
        assert_eq!(
            states(&from_cut, &caps, video_ms),
            states(&from_source, &caps, source_ms),
            "the caps at {video_ms} ms"
        );
    }
}

/// What a layer draws from a stretch of the track is what it draws from all of it, forwards and
/// back again.
#[test]
fn the_input_span_reaches_back_as_far_as_the_models_read() {
    let mut track = Recorded::new(Cursor::new(synthetic::file(70, 7))).unwrap();
    assert!(track.about().has_mouse && track.about().has_keys);
    let (caps, reach) = (caps(), track.about().reach);
    for at_ms in [0, 15_000, 29_990, 30_010, 59_000, 1_000] {
        let span = around(&mut track, at_ms);
        // As much of it as is ever handed out at once, the frame in its middle.
        let whole = track.between(Span(at_ms - 30_000), Span(at_ms + 30_000)).unwrap();
        assert_eq!(
            trails(&span, reach, at_ms),
            trails(&whole, reach, at_ms),
            "the mouse at {at_ms}"
        );
        assert_eq!(
            states(&span, &caps, at_ms),
            states(&whole, &caps, at_ms),
            "the keys at {at_ms}"
        );
    }
}
