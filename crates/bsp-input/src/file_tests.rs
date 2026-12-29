use std::io::Cursor;

use bsp_model::clip::overlay::{KeyPos, KeySet};
use bsp_model::time::TimeSpan;

use super::*;
use crate::reach;
use crate::sample::{Buttons, DepthSample, KeySample, KeyState, MouseSample};
use crate::synthetic;
use crate::track::{DepthState, Track};

const HEADER: Header =
    Header { lead_ms: LEAD_MS, keys_recorded: true, auto_counts: None, depth_recorded: false };
/// The header of a file with a depth track.
const DEPTH_HEADER: Header = Header { depth_recorded: true, ..HEADER };

/// The span of `bytes` a drawing of the last moments before `at_ms` reads.
fn around(bytes: &[u8], at_ms: u32) -> Track {
    let mut src = Cursor::new(bytes);
    let index = ChunkIndex::scan(&mut src).unwrap();
    let mut span = Track::default();
    index.load(&mut src, at_ms.saturating_sub(LEAD_MS), at_ms + 1, &mut span).unwrap();
    span
}

/// What a drawing at `at_ms` sees of `span`: where the mouse is and what is held, and each movement,
/// key and depth of the last moments with its age.
type Seen = (([i64; 2], Buttons), (KeySet, bool), DepthState, Vec<(u32, String)>);

fn seen(span: &Track, at_ms: u32) -> Seen {
    let from = at_ms.saturating_sub(LEAD_MS);
    let last = |t_ms: u32| (from..=at_ms).contains(&t_ms).then(|| at_ms - t_ms);
    let mut past: Vec<(u32, String)> = Vec::new();
    past.extend(span.mouse.iter().filter_map(|own| {
        Some((last(own.t_ms)?, format!("{:?}", (own.dx, own.dy, own.buttons, own.wheel))))
    }));
    past.extend(span.keys.iter().filter_map(|own| {
        Some((last(own.t_ms)?, format!("{:?}", (own.key, own.vkey, own.state))))
    }));
    past.extend(
        span.depth
            .iter()
            .filter_map(|own| Some((last(own.t_ms)?, format!("{:?}", (own.key, own.depth))))),
    );
    (span.mouse_state(at_ms + 1), span.key_state(at_ms + 1), span.depth_state(at_ms + 1), past)
}

#[test]
fn a_track_reads_back_as_it_was_written() {
    let track = synthetic::track(8, 7);
    let bytes = write(Vec::new(), HEADER, &track).unwrap();
    let (header, read) = read(&mut Cursor::new(&bytes)).unwrap();
    assert_eq!(header, HEADER);
    assert_eq!(read.mouse, track.mouse);
    assert_eq!(read.keys, track.keys);
    assert!(read.mouse.len() > 6000 && read.keys.len() > 40, "the track is not empty");
    assert_eq!((read.start_ms, read.cum, read.buttons), (0, [0; 2], Buttons::NONE));
    assert_eq!(
        (read.held.as_slice(), read.guarded, read.keys_recorded),
        ([].as_slice(), false, true)
    );
    // At most 8 bytes for each mouse sample and 24 for each chunk of a second.
    assert!(bytes.len() < 8 * 8200, "{} bytes for 8 s", bytes.len());

    // A long recording appends a span per fragment; the file reads the same.
    let (mut first, mut second) = (track.clone(), track.clone());
    first.crop(0, 3500);
    second.crop(3500, 8000);
    let mut writer = TrackWriter::new(Vec::new(), HEADER).unwrap();
    writer.append(&first).unwrap();
    writer.append(&second).unwrap();
    let appended = writer.finish().unwrap();
    let (_, read) = super::read(&mut Cursor::new(&appended)).unwrap();
    assert_eq!((&read.mouse, &read.keys), (&track.mouse, &track.keys));
    assert_eq!(read.mouse_state(8000), track.mouse_state(8000));
}

#[test]
fn the_state_a_track_starts_with_is_kept_without_a_sample() {
    let held = Track {
        start_ms: 0,
        end_ms: 2000,
        cum: [1_000_000_000_000, -7],
        buttons: Buttons::RIGHT,
        held: vec![KeyPos::W, KeyPos::new(0x1D, true)],
        guarded: true,
        keys_recorded: true,
        ..Track::default()
    };
    let header = Header { auto_counts: Some(4321), ..HEADER };
    let bytes = write(Vec::new(), header, &held).unwrap();
    let (read_header, read) = read(&mut Cursor::new(&bytes)).unwrap();
    assert_eq!(read_header, header);
    assert_eq!((read.cum, read.buttons, read.guarded), (held.cum, held.buttons, true));
    assert_eq!(read.held, held.held);
    assert!(around(&bytes, 1500).key_state(1500).1, "also at a seek past it");

    // A track without any input is its header.
    let empty = write(Vec::new(), HEADER, &Track::default()).unwrap();
    assert_eq!(empty.len(), 16);
    let index = ChunkIndex::scan(&mut Cursor::new(&empty)).unwrap();
    assert!(index.is_empty() && index.end_ms() == 0);
}

#[test]
fn a_file_cut_off_inside_a_chunk_reads_up_to_its_last_whole_chunk() {
    let bytes = synthetic::file(6, 3);
    let (_, whole) = read(&mut Cursor::new(&bytes)).unwrap();
    for cut in [1, 5, 30, bytes.len() / 2, bytes.len() - 40] {
        let short = &bytes[..bytes.len() - cut];
        let (header, track) = read(&mut Cursor::new(short)).unwrap();
        assert_eq!(header, HEADER);
        assert!(whole.mouse.starts_with(&track.mouse), "cut by {cut}: a prefix of the mouse");
        assert!(whole.keys.starts_with(&track.keys), "cut by {cut}: a prefix of the keys");
        let lost = whole.mouse.len() + whole.keys.len() - track.mouse.len() - track.keys.len();
        assert!(lost > 0 && lost <= 1000 + cut / 6, "cut by {cut}: {lost} samples lost");
    }
    // Cut inside the first chunk's header: a track without a sample.
    let (_, track) = read(&mut Cursor::new(&bytes[..30])).unwrap();
    assert_eq!((track.mouse.len(), track.keys.len()), (0, 0));
}

#[test]
fn what_is_no_track_or_a_newer_one_is_an_error_and_never_a_panic() {
    let bytes = synthetic::file(2, 3);
    assert!(matches!(read(&mut Cursor::new(&bytes[..10])), Err(ReadError::NotATrack)));
    assert!(matches!(read(&mut Cursor::new(b"ftypisom, an mp4 file")), Err(ReadError::NotATrack)));
    let mut newer = bytes.clone();
    newer[4] = 3;
    assert!(matches!(read(&mut Cursor::new(&newer)), Err(ReadError::Newer { version: 3 })));
    // Damaged bytes after the header: whatever they say, the reader returns.
    let mut state = 0x1234_5678_u32;
    let mut damaged = bytes;
    for byte in damaged.iter_mut().skip(16) {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        if state >> 28 == 0 {
            *byte = state.to_le_bytes()[1];
        }
    }
    assert!(read(&mut Cursor::new(&damaged)).is_ok(), "whole chunks are read as they are");
}

#[test]
fn a_cut_file_shows_at_every_frame_what_its_source_showed() {
    let source = synthetic::file(20, 5);
    // The video cut keeps 6 s to 12 s of the source's video.
    let (in_at, out_at) = (TimeSpan::from_secs(6), TimeSpan::from_secs(12));
    let cut_bytes = cut(&mut Cursor::new(&source), Vec::new(), in_at, out_at).unwrap();

    let mut src = Cursor::new(&source);
    let index = ChunkIndex::scan(&mut src).unwrap();
    let auto = Overview::scan(&index, &mut src, (0, 0), 0).unwrap().auto_counts;
    let header = ChunkIndex::scan(&mut Cursor::new(&cut_bytes)).unwrap().header();
    assert_eq!(header, Header { auto_counts: Some(auto), ..HEADER });
    assert!(cut_bytes.len() < source.len() * 6 / 10, "only the lead and the kept part");

    // Times in the cut's video: its first frame, the next, the middle, its last.
    for video_ms in [0, 16, 1000, 2504, 3333, 5990] {
        let (source_ms, cut_ms) = (LEAD_MS + 6000 + video_ms, LEAD_MS + video_ms);
        let (source_span, cut_span) = (around(&source, source_ms), around(&cut_bytes, cut_ms));
        let from_cut = seen(&cut_span, cut_ms);
        assert_eq!(from_cut, seen(&source_span, source_ms), "at {video_ms} ms");
        assert!(from_cut.3.len() > 1000, "the lead is there at {video_ms} ms");
    }
    // The cut ends with its video: nothing after the out point.
    let (_, track) = read(&mut Cursor::new(&cut_bytes)).unwrap();
    assert!(track.end_ms <= LEAD_MS + 6001, "{}", track.end_ms);

    // A cut from the very start keeps what lead there is.
    let early = cut(&mut Cursor::new(&source), Vec::new(), TimeSpan::ZERO, in_at).unwrap();
    assert_eq!(ChunkIndex::scan(&mut Cursor::new(&early)).unwrap().header().lead_ms, LEAD_MS);
    let short = Header { lead_ms: 2000, ..HEADER };
    let short = write(Vec::new(), short, &synthetic::track(8, 5)).unwrap();
    let early = cut(&mut Cursor::new(&short), Vec::new(), TimeSpan::from_secs(1), in_at).unwrap();
    assert_eq!(ChunkIndex::scan(&mut Cursor::new(&early)).unwrap().header().lead_ms, 3000);
}

#[test]
fn one_pass_over_a_track_finds_the_lanes_data_the_names_and_the_sensitivity() {
    let track = synthetic::track(8, 7);
    let bytes = write(Vec::new(), HEADER, &track).unwrap();
    let mut src = Cursor::new(&bytes);
    let index = ChunkIndex::scan(&mut src).unwrap();
    let overview = Overview::scan(&index, &mut src, (0, 8000), 8).unwrap();
    assert!(overview.has_mouse && overview.has_keys && !overview.has_depth);
    assert_eq!(overview.auto_counts, reach::auto_counts(&track.mouse));
    // The left button goes down every 900 ms from 100 ms on.
    assert_eq!(overview.clicks, [100, 1000, 1900, 2800, 3700, 4600, 5500, 6400, 7300]);
    // W 7 times, A 7, S 3, D 5 and Space 4.
    assert_eq!(overview.key_downs.len(), 26);
    assert!(overview.key_downs.is_sorted());
    assert_eq!(overview.speed.len(), 8);
    assert!(overview.speed.iter().all(|counts| *counts > 5000), "{:?}", overview.speed);
    assert_eq!(overview.names.vkey(KeyPos::W), Some(0x57));
    assert_eq!(overview.guards, []);

    // A part of the track: only what lies in it.
    let part = Overview::scan(&index, &mut src, (1000, 2000), 4).unwrap();
    assert_eq!((part.clicks.as_slice(), part.speed.len()), ([1000, 1900].as_slice(), 4));
    assert_eq!(part.speed[3], 0, "the mouse rests from 1.6 s to 2 s");
    assert_eq!(part.auto_counts, overview.auto_counts, "the sensitivity is the whole clip's");
}

#[test]
fn the_overview_names_the_spans_the_typing_guard_held() {
    let mark = KeySample::mark;
    let key = |t_ms, state| KeySample { t_ms, key: KeyPos::W, vkey: 0x5A, state };
    let moved = MouseSample { t_ms: 150_000, dx: 1, dy: 1, buttons: Buttons::NONE, wheel: 0 };
    let track = Track {
        end_ms: 200_000,
        keys_recorded: true,
        mouse: vec![moved],
        keys: vec![
            key(500, KeyState::Down),
            mark(1000, KeyState::GuardStart),
            mark(3000, KeyState::GuardEnd),
            // One that holds across the pass's steps of a minute, to the track's end.
            mark(50_000, KeyState::GuardStart),
        ],
        ..Track::default()
    };
    let bytes = write(Vec::new(), HEADER, &track).unwrap();
    let mut src = Cursor::new(&bytes);
    let index = ChunkIndex::scan(&mut src).unwrap();
    let overview = Overview::scan(&index, &mut src, (0, 200_000), 10).unwrap();
    assert_eq!(overview.guards, [(1000, 3000), (50_000, 151_000)]);
    assert_eq!(overview.names.vkey(KeyPos::W), Some(0x5A), "the recorded layout's name");
    assert!(around(&bytes, 120_000).key_state(120_001).1);
    assert!(!around(&bytes, 4000).key_state(4001).1);
}

#[test]
fn a_track_with_press_depth_reads_back_as_it_was_written() {
    let track = synthetic::track_with_depth(8, 7);
    assert!(track.depth_recorded && track.depth.len() > 1000, "{}", track.depth.len());
    let bytes = write(Vec::new(), synthetic::header(&track), &track).unwrap();
    assert_eq!(bytes[4..6], [2, 0], "format 2");
    let (header, read) = read(&mut Cursor::new(&bytes)).unwrap();
    assert_eq!(header, DEPTH_HEADER);
    assert_eq!(read.depth, track.depth);
    assert_eq!(
        (read.depth_recorded, read.depth_live, read.depths.as_slice()),
        (true, false, [].as_slice())
    );
    assert_eq!((&read.mouse, &read.keys), (&track.mouse, &track.keys));
    // Shift is held at 40 % from 240 ms on and never changes again: one sample tells it for
    // the whole track, and a seek past it still knows it.
    let shift = |track: &Track, at_ms| track.depth_state(at_ms).depth(KeyPos::LEFT_SHIFT);
    assert_eq!(shift(&read, 8000), crate::analog::depth_of(400, 1000));
    let late = around(&bytes, 7000);
    assert!(late.depth_live && late.depth_recorded);
    assert_eq!(late.depth_state(7001), track.depth_state(7001));
    // Eight bytes for each depth sample and a small header for each chunk of a second.
    let plain = write(Vec::new(), HEADER, &Track { depth: Vec::new(), ..track.clone() }).unwrap();
    assert!(bytes.len() - plain.len() < 8 * track.depth.len() + 8 * 64, "{}", bytes.len());

    // A long recording appends a span per fragment; the depth reads the same.
    let (mut first, mut second) = (track.clone(), track.clone());
    first.crop(0, 3500);
    second.crop(3500, 8000);
    let mut writer = TrackWriter::new(Vec::new(), DEPTH_HEADER).unwrap();
    writer.append(&first).unwrap();
    writer.append(&second).unwrap();
    let appended = writer.finish().unwrap();
    let (_, read) = super::read(&mut Cursor::new(&appended)).unwrap();
    assert_eq!(read.depth, track.depth);

    // A span that starts with keys pressed and live depth keeps that without a sample.
    let held = Track {
        end_ms: 2000,
        depth_recorded: true,
        depth_live: true,
        depths: vec![(KeyPos::W, 30_000), (KeyPos::new(0x1D, true), 65_535)],
        ..Track::default()
    };
    let bytes = write(Vec::new(), DEPTH_HEADER, &held).unwrap();
    let (_, read) = super::read(&mut Cursor::new(&bytes)).unwrap();
    assert_eq!((read.depths, read.depth_live), (held.depths, true));
}

#[test]
fn a_file_of_the_first_format_still_reads_and_has_no_depth() {
    let bytes = synthetic::file(4, 3);
    let (_, now) = read(&mut Cursor::new(&bytes)).unwrap();
    // The first format: the same header and chunks, and a flag bit that meant nothing yet.
    let mut old = bytes;
    old[4] = 1;
    old[6] |= 4;
    let (header, track) = read(&mut Cursor::new(&old)).unwrap();
    assert_eq!(header, HEADER);
    assert!(!track.depth_recorded && track.depth.is_empty() && !track.depth_live);
    assert_eq!((&track.mouse, &track.keys), (&now.mouse, &now.keys));
    assert!(track.mouse.len() > 3000 && track.keys.len() > 20);
}

#[test]
fn a_cut_file_shows_the_depths_its_source_showed() {
    let source = synthetic::file_with_depth(20, 5);
    let (in_at, out_at) = (TimeSpan::from_secs(6), TimeSpan::from_secs(12));
    let cut_bytes = cut(&mut Cursor::new(&source), Vec::new(), in_at, out_at).unwrap();
    let header = ChunkIndex::scan(&mut Cursor::new(&cut_bytes)).unwrap().header();
    assert!(header.depth_recorded && header.keys_recorded);

    let mut part_way = 0;
    // Times in the cut's video: its first frame, the next, the middle, its last.
    for video_ms in [0, 16, 1000, 2504, 3333, 5990] {
        let (source_ms, cut_ms) = (LEAD_MS + 6000 + video_ms, LEAD_MS + video_ms);
        let (source_span, cut_span) = (around(&source, source_ms), around(&cut_bytes, cut_ms));
        assert_eq!(seen(&cut_span, cut_ms), seen(&source_span, source_ms), "at {video_ms} ms");
        // Shift went down long before the cut: the cut's start state carries it.
        let depths = cut_span.depth_state(cut_ms + 1);
        assert_eq!(depths.depth(KeyPos::LEFT_SHIFT), crate::analog::depth_of(400, 1000));
        assert!(depths.live);
        part_way += depths.pressed().filter(|(_, depth)| *depth < 60_000).count();
    }
    assert!(part_way >= 6, "{part_way}");
    // The whole cut: the lead's depth and the kept part's, nothing after the out point.
    let (_, track) = read(&mut Cursor::new(&cut_bytes)).unwrap();
    assert!(track.depth_live && track.depth.len() > 500, "{}", track.depth.len());
    assert!(track.depth.iter().all(|sample| sample.t_ms <= LEAD_MS + 6000));

    let mut src = Cursor::new(&cut_bytes);
    let index = ChunkIndex::scan(&mut src).unwrap();
    assert!(Overview::scan(&index, &mut src, (0, 0), 0).unwrap().has_depth);
}

/// A clip has press depth only if a keyboard reported one: every session's file has the depth
/// track, so the flag alone says nothing.
#[test]
fn a_clip_has_press_depth_only_with_a_live_depth_sample() {
    let has_depth = |bytes: &[u8]| {
        let mut src = Cursor::new(bytes);
        let index = ChunkIndex::scan(&mut src).unwrap();
        Overview::scan(&index, &mut src, (0, 0), 0).unwrap().has_depth
    };
    // Recorded with the depth track, but no keyboard with analog keys ever sent a report.
    let silent = Track { depth_recorded: true, ..synthetic::track(4, 3) };
    assert!(silent.depth.is_empty() && !silent.depth_live);
    assert!(!has_depth(&write(Vec::new(), DEPTH_HEADER, &silent).unwrap()), "recorded but silent");
    // A keyboard that was found and then lost before a key moved: marks, no key's depth.
    let marks = Track {
        depth: vec![DepthSample::mark(100, true), DepthSample::mark(900, false)],
        ..silent.clone()
    };
    assert!(!has_depth(&write(Vec::new(), DEPTH_HEADER, &marks).unwrap()), "live, no key moved");
    // The first format has no depth track at all.
    let mut old = synthetic::file(4, 3);
    old[4] = 1;
    assert!(!has_depth(&old), "a version 1 file");
    // One key's depth after a live mark is press depth.
    let one = Track {
        depth: vec![
            DepthSample::mark(100, true),
            DepthSample { t_ms: 200, key: KeyPos::W, depth: 20_000 },
        ],
        ..silent
    };
    assert!(has_depth(&write(Vec::new(), DEPTH_HEADER, &one).unwrap()), "one live sample");
    assert!(has_depth(&synthetic::file_with_depth(4, 3)));
}
