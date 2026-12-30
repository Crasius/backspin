use bsp_model::clip::overlay::KeyPos;

use super::*;
use crate::analog::{Decoder, Protocol, depth_of};
use crate::sample::{
    Buttons, DepthSample, KeyReport, KeySample, KeyState, MouseReport, MouseSample,
};
use crate::synthetic::{CAPTURE, ORIGIN, at, feed};

const ENTER: (KeyPos, u16) = (KeyPos::ENTER, KeyReport::VK_ENTER);
const W: (KeyPos, u16) = (KeyPos::W, 0x57);
const A: (KeyPos, u16) = (KeyPos::A, 0x41);
const S: (KeyPos, u16) = (KeyPos::S, 0x53);
const D: (KeyPos, u16) = (KeyPos::D, 0x44);
/// Two keys outside the capture set: H and L by position.
const H: (KeyPos, u16) = (KeyPos::new(0x23, false), 0x48);
const L: (KeyPos, u16) = (KeyPos::new(0x26, false), 0x4C);

/// A log that records with the game in front.
fn log() -> (LogWriter, LogReader) {
    let (mut writer, reader) = InputLog::start(ORIGIN, TimeSpan::from_secs(30));
    writer.set_capture(ORIGIN, CAPTURE);
    writer.set_focus(ORIGIN, true);
    (writer, reader)
}

/// The log's track from its origin to `to_ms`.
fn whole(reader: &LogReader, to_ms: u32) -> Track {
    let mut track = Track::default();
    reader.copy(ORIGIN, ORIGIN, at(to_ms), &mut track);
    track
}

fn down(writer: &mut LogWriter, t_ms: u32, (key, vkey): (KeyPos, u16)) {
    writer.key(at(t_ms), KeyReport::of(key, vkey, true));
}

fn up(writer: &mut LogWriter, t_ms: u32, (key, vkey): (KeyPos, u16)) {
    writer.key(at(t_ms), KeyReport::of(key, vkey, false));
}

/// The key samples as time, key and state; a mark of the guard has no key.
fn changes(track: &Track) -> Vec<(u32, Option<KeyPos>, KeyState)> {
    let marks = [KeyState::GuardStart, KeyState::GuardEnd];
    let key = |sample: &KeySample| (!marks.contains(&sample.state)).then_some(sample.key);
    track.keys.iter().map(|sample| (sample.t_ms, key(sample), sample.state)).collect()
}

#[test]
fn the_bins_sum_to_exactly_the_counts_the_reports_carried() {
    let (mut writer, reader) = log();
    let fed = feed(&mut writer, 0, 3000, 11);
    let track = whole(&reader, 3000);
    let summed = track
        .mouse
        .iter()
        .fold([0i64; 2], |sum, s| [sum[0] + i64::from(s.dx), sum[1] + i64::from(s.dy)]);
    assert_eq!(summed, fed);
    assert_eq!(track.mouse_state(3000).0, fed, "the position at the end is the sum");
    assert!(track.mouse.windows(2).all(|pair| pair[0].t_ms < pair[1].t_ms), "one bin per ms");
    // 3 s with a rest of 400 ms: 2600 ms of movement, each its own bin unless it moved nothing,
    // and one click inside the rest.
    assert!((2590..=2601).contains(&track.mouse.len()), "{}", track.mouse.len());
    assert_eq!(reader.stats().mouse_samples, track.mouse.len() as u64);
    assert_eq!(reader.stats().saturated_bins, 0);
    assert_eq!((track.start_ms, track.end_ms, track.keys_recorded), (0, 3000, true));
}

#[test]
fn a_span_starts_with_what_was_held_and_counts_its_time_from_the_zero_it_names() {
    let (mut writer, reader) = log();
    down(&mut writer, 1000, W);
    writer.mouse(at(1100), MouseReport { pressed: Buttons::LEFT, ..MouseReport::moved(3, 4) });
    writer.mouse(at(1500), MouseReport::moved(-1, 2));
    down(&mut writer, 1600, A);
    writer.tick(at(2000));

    let mut span = Track::default();
    reader.copy(at(1200), at(1200), at(3000), &mut span);
    assert_eq!((span.start_ms, span.end_ms), (0, 1800));
    assert_eq!((span.held.as_slice(), span.buttons), ([KeyPos::W].as_slice(), Buttons::LEFT));
    assert_eq!(span.cum, [0; 2], "the file writer carries the sum");
    let moved = MouseSample { t_ms: 300, dx: -1, dy: 2, buttons: Buttons::LEFT, wheel: 0 };
    assert_eq!(span.mouse, [moved]);
    assert_eq!(changes(&span), [(400, Some(KeyPos::A), KeyState::Down)]);

    // A fragment of a recording: its time counts from the recording's zero.
    reader.copy(at(500), at(1200), at(3000), &mut span);
    assert_eq!((span.start_ms, span.end_ms), (700, 2500));
    assert_eq!((span.mouse[0].t_ms, span.keys[0].t_ms), (1000, 1100));
}

#[test]
fn text_typed_after_enter_leaves_no_key_and_the_two_seconds_before_it_are_erased() {
    let (mut writer, reader) = log();
    down(&mut writer, 1000, W);
    up(&mut writer, 1200, W);
    down(&mut writer, 4000, S);
    // Chat opens; S stays held through it.
    down(&mut writer, 5000, ENTER);
    up(&mut writer, 5050, ENTER);
    down(&mut writer, 5200, H);
    up(&mut writer, 5260, H);
    down(&mut writer, 5300, W);
    up(&mut writer, 5350, W);
    down(&mut writer, 5400, A);
    up(&mut writer, 5450, A);
    // Sent. The typed H keeps the burst rule holding for 2 s after the last foreign key.
    down(&mut writer, 7000, ENTER);
    up(&mut writer, 7050, ENTER);
    writer.tick(at(9100));
    up(&mut writer, 9500, S);

    let track = whole(&reader, 10_000);
    assert_eq!(
        changes(&track),
        [
            (1000, Some(KeyPos::W), KeyState::Down),
            (1200, Some(KeyPos::W), KeyState::Up),
            // The S of 4000 is erased; the track releases it where the erased time starts.
            (3000, Some(KeyPos::S), KeyState::Up),
            (3000, None, KeyState::GuardStart),
            (9000, None, KeyState::GuardEnd),
            (9000, Some(KeyPos::S), KeyState::Down),
            (9500, Some(KeyPos::S), KeyState::Up),
        ]
    );
    assert!(track.keys.iter().all(|sample| sample.key != ENTER.0 && sample.key != H.0));
    assert_eq!(track.key_state(6000), (KeySet::EMPTY, true), "no key is down while it holds");
    assert_eq!(reader.stats().guard_trips, 1);
}

#[test]
fn a_burst_of_foreign_keys_blanks_the_keys_from_two_seconds_before_it() {
    let (mut writer, reader) = log();
    down(&mut writer, 1000, W);
    down(&mut writer, 2500, A);
    up(&mut writer, 2600, A);
    // One foreign key alone is a game key: it passes, and is still not stored.
    down(&mut writer, 3500, L);
    up(&mut writer, 3550, L);
    assert_eq!(whole(&reader, 3600).keys.len(), 3);
    // The second one within 1.5 s is typing.
    down(&mut writer, 4000, H);
    up(&mut writer, 4050, H);
    down(&mut writer, 4500, D);
    up(&mut writer, 4600, D);
    writer.tick(at(6100));

    let track = whole(&reader, 7000);
    assert_eq!(
        changes(&track),
        [
            (1000, Some(KeyPos::W), KeyState::Down),
            (2000, Some(KeyPos::W), KeyState::Up),
            (2000, Some(KeyPos::A), KeyState::Up),
            (2000, None, KeyState::GuardStart),
            (6000, None, KeyState::GuardEnd),
            // W was held through the typing and shows again once the guard lets go.
            (6000, Some(KeyPos::W), KeyState::Down),
        ]
    );
    assert!(track.keys.iter().all(|sample| ![L.0, H.0, D.0].contains(&sample.key)));
}

#[test]
fn a_key_outside_the_capture_set_never_reaches_the_log() {
    let (mut writer, reader) = log();
    for (t_ms, key) in [(100, L), (5000, H), (9000, ENTER)] {
        down(&mut writer, t_ms, key);
        up(&mut writer, t_ms + 40, key);
    }
    // The Enter alone trips the chat rule; an Escape closes it.
    writer.key(at(11_000), KeyReport::of(KeyPos::ESCAPE, KeyReport::VK_ESCAPE, true));
    let track = whole(&reader, 12_000);
    assert_eq!(
        changes(&track),
        [(7000, None, KeyState::GuardStart), (11_000, None, KeyState::GuardEnd)],
        "only the guard's marks"
    );
    // A report without a device and a fake Shift are no keys at all.
    let (mut writer, reader) = log();
    writer.key(at(10), KeyReport { from_device: false, ..KeyReport::of(W.0, W.1, true) });
    writer.key(at(20), KeyReport::of(KeyPos::new(0x2A, true), 0xFF, true));
    assert_eq!(reader.stats().key_samples, 0);
}

#[test]
fn losing_the_front_releases_every_held_key_and_button_and_nothing_is_kept_while_away() {
    let (mut writer, reader) = log();
    down(&mut writer, 1000, W);
    down(&mut writer, 1050, A);
    writer.mouse(at(1100), MouseReport { pressed: Buttons::LEFT, ..MouseReport::moved(0, 0) });
    writer.set_focus(at(2000), false);
    down(&mut writer, 2100, S);
    writer.mouse(at(2200), MouseReport::moved(50, 50));
    writer.set_focus(at(3000), true);
    // The releases of keys that went down before come late and change nothing.
    up(&mut writer, 3100, W);
    up(&mut writer, 3150, S);
    writer.tick(at(3500));

    let track = whole(&reader, 4000);
    assert_eq!(
        changes(&track),
        [
            (1000, Some(KeyPos::W), KeyState::Down),
            (1050, Some(KeyPos::A), KeyState::Down),
            (2000, Some(KeyPos::W), KeyState::Up),
            (2000, Some(KeyPos::A), KeyState::Up),
        ]
    );
    let buttons: Vec<_> = track.mouse.iter().map(|s| (s.t_ms, s.dx, s.buttons)).collect();
    assert_eq!(buttons, [(1100, 0, Buttons::LEFT), (2000, 0, Buttons::NONE)]);

    // The end of the session does the same.
    down(&mut writer, 3600, D);
    writer.set_capture(at(3800), Capture::OFF);
    down(&mut writer, 3900, W);
    let track = whole(&reader, 4000);
    assert_eq!(track.key_state(4000), (KeySet::EMPTY, false));
    assert_eq!(track.keys.last().map(|s| (s.t_ms, s.state)), Some((3800, KeyState::Up)));
}

#[test]
fn what_the_log_cannot_hold_is_counted() {
    let (mut writer, reader) = log();
    writer.mouse(at(5), MouseReport::from_raw(0x01, 0, 0, 30_000, 20_000));
    writer.mouse(at(10), MouseReport::moved(40_000, -40_000));
    // Two half notches make one; a report of the same millisecond joins its bin.
    writer.mouse(at(20), MouseReport { wheel: 60, ..MouseReport::moved(0, 0) });
    writer.mouse(at(30), MouseReport { wheel: 60, ..MouseReport::moved(1, 0) });
    writer.mouse(at(30), MouseReport::moved(2, 5));
    writer.tick(at(100));
    let track = whole(&reader, 100);
    let sample = |t_ms, dx, dy, wheel| MouseSample { t_ms, dx, dy, buttons: Buttons::NONE, wheel };
    assert_eq!(track.mouse, [sample(10, i16::MAX, i16::MIN, 0), sample(30, 3, 5, 1)]);
    let stats = reader.stats();
    assert_eq!((stats.absolute_skipped, stats.saturated_bins, stats.mouse_samples), (1, 1, 2));

    // A log holds its buffer and the slack, at least 45 s.
    assert_eq!(reader.span(), TimeSpan::from_secs(45));
    let (_writer, long) = InputLog::start(ORIGIN, TimeSpan::from_secs(120));
    assert_eq!(long.span(), TimeSpan::from_secs(135));
}

#[test]
fn a_full_key_ring_gives_its_oldest_sample_and_counts_one_that_was_still_young() {
    let (mut writer, reader) = log();
    // 45 s at 32 samples a second: 1440 samples. 1500 changes within 15 s overflow it.
    for step in 0..750u32 {
        down(&mut writer, step * 20, W);
        up(&mut writer, step * 20 + 10, W);
    }
    let track = whole(&reader, 20_000);
    assert!(track.keys.len() <= 1440 && track.keys.len() > 1300, "{}", track.keys.len());
    assert_eq!(track.keys.last().map(|s| (s.t_ms, s.state)), Some((14_990, KeyState::Up)));
    assert_eq!(reader.stats().keys_lost_early, 60);
    assert_eq!(reader.stats().key_samples, 1500);
}

/// A log with a depth ring that records with the game in front.
fn depth_log() -> (LogWriter, DepthWriter, LogReader) {
    let (mut writer, depth, reader) = InputLog::start_with_depth(ORIGIN, TimeSpan::from_secs(30));
    writer.set_capture(ORIGIN, CAPTURE);
    writer.set_focus(ORIGIN, true);
    (writer, depth, reader)
}

/// The depth samples as time, key and depth; a live mark has no key and says 1 or 0.
fn depths(track: &Track) -> Vec<(u32, Option<KeyPos>, u16)> {
    let key = |sample: &DepthSample| sample.live().is_none().then_some(sample.key);
    track.depth.iter().map(|sample| (sample.t_ms, key(sample), sample.depth)).collect()
}

#[test]
fn a_depth_is_stored_as_a_change_outside_the_dead_band_once_per_key_and_millisecond() {
    let (_writer, mut depth, reader) = depth_log();
    let (w, a) = (KeyPos::W, KeyPos::A);
    depth.push(at(10), &[(w, 10_000)]);
    // Noise inside the dead band, then a step of exactly the band.
    depth.push(at(11), &[(w, 10_100)]);
    depth.push(at(12), &[(w, 10_257)]);
    // A release is stored exactly, however small its last step; so is a bottom-out.
    depth.push(at(13), &[(w, 100)]);
    depth.push(at(14), &[(w, 0)]);
    depth.push(at(15), &[(w, 65_500)]);
    depth.push(at(16), &[(w, 65_535)]);
    depth.push(at(17), &[(w, 65_535)]);
    // An 8 kHz board: eight reports in one millisecond leave one sample a key, the last value.
    for step in 0..8u16 {
        depth.push(at(20), &[(a, 5000 + step * 1000), (w, 60_000 - step * 1000)]);
    }
    let track = whole(&reader, 100);
    assert_eq!(
        depths(&track),
        [
            (10, None, 1),
            (10, Some(w), 10_000),
            (12, Some(w), 10_257),
            (13, Some(w), 100),
            (14, Some(w), 0),
            (15, Some(w), 65_500),
            (16, Some(w), 65_535),
            (20, Some(a), 12_000),
            (20, Some(w), 53_000),
        ]
    );
    assert!(track.depth_recorded && !track.depth_live && track.depths.is_empty());
    let end = track.depth_state(100);
    assert_eq!((end.live, end.depth(a), end.depth(w)), (true, 12_000, 53_000));
    assert_eq!(reader.stats().depth_samples, 9);
    assert_eq!(reader.stats().depth_lost_early, 0);

    // A span that starts later starts with the depths and the live state of its start.
    let mut span = Track::default();
    reader.copy(at(15), at(15), at(100), &mut span);
    assert_eq!((span.depths.as_slice(), span.depth_live), ([].as_slice(), true), "W is at rest");
    assert_eq!(depths(&span)[0], (0, Some(w), 65_500));
    reader.copy(at(18), at(18), at(100), &mut span);
    assert_eq!(span.depths, [(w, 65_535)]);
    assert_eq!(span.depth_state(100), end);

    // A log without a depth ring says so, and its capture may still ask for depth.
    let (_writer, reader) = log();
    let plain = whole(&reader, 100);
    assert!(!plain.depth_recorded && plain.depth.is_empty());
}

#[test]
fn a_key_outside_the_capture_set_and_a_closed_gate_leave_no_depth() {
    let (mut writer, mut depth, reader) = depth_log();
    let (w, a) = (KeyPos::W, KeyPos::A);
    // H is no key of the capture set: its report makes the track live and stores nothing.
    depth.push(at(100), &[(H.0, 40_000)]);
    depth.push(at(1000), &[(w, 30_000), (a, 20_000), (H.0, 50_000)]);
    // The game loses the front: every key comes to rest, and nothing is stored while away.
    writer.set_focus(at(2000), false);
    depth.push(at(2100), &[(w, 50_000), (a, 20_000)]);
    depth.push(at(2200), &[(w, 51_000), (a, 0)]);
    depth.push(at(2300), &[(a, 25_000)]);
    // It comes back: the keys pressed then show with what the keyboard last said.
    writer.set_focus(at(3000), true);
    depth.push(at(3100), &[(w, 52_000)]);
    // The user turns the depth off: the gate closes for good.
    writer.set_capture(at(4000), Capture { depth: false, ..CAPTURE });
    depth.push(at(4100), &[(w, 10_000)]);

    let track = whole(&reader, 5000);
    assert_eq!(
        depths(&track),
        [
            (100, None, 1),
            (1000, Some(w), 30_000),
            (1000, Some(a), 20_000),
            (2000, Some(w), 0),
            (2000, Some(a), 0),
            (3000, Some(w), 51_000),
            (3000, Some(a), 25_000),
            (3100, Some(w), 52_000),
            (4000, Some(w), 0),
            (4000, Some(a), 0),
        ]
    );
    assert!(track.depth.iter().all(|sample| sample.key != H.0));
    assert_eq!(track.depth_state(2500).pressed().count(), 0, "at rest while away");

    // The keyboard's thread sees another program in front before the window's: at rest at once,
    // and only what it presses in the game shows again. The window's gate stands beside it.
    let (mut writer, mut depth, reader) = depth_log();
    depth.push(at(100), &[(w, 30_000)]);
    depth.look(at(200), false);
    depth.push(at(200), &[(w, 50_000), (a, 20_000)]);
    writer.set_focus(at(300), false);
    writer.set_focus(at(400), true);
    depth.push(at(500), &[(w, 0), (a, 21_000)]);
    depth.look(at(600), true);
    depth.push(at(601), &[(a, 40_000)]);
    let track = whole(&reader, 1000);
    let shown = [
        (100, None, 1),
        (100, Some(w), 30_000),
        (200, Some(w), 0),
        (600, Some(a), 21_000),
        (601, Some(a), 40_000),
    ];
    assert_eq!(depths(&track), shown);

    // A capture set that loses a key forgets what the keyboard said of it.
    let (mut writer, mut depth, reader) = depth_log();
    depth.push(at(100), &[(w, 30_000), (a, 20_000)]);
    let only_w = Capture { keys: KeySet::of(&[w]), ..CAPTURE };
    writer.set_capture(at(200), only_w);
    depth.push(at(300), &[(a, 40_000)]);
    writer.set_capture(at(400), CAPTURE);
    let track = whole(&reader, 1000);
    assert_eq!(
        depths(&track)[3..],
        [(200, Some(w), 30_000), (200, Some(a), 0), (400, Some(w), 30_000)],
        "A shows again with its next report"
    );
}

#[test]
fn the_time_the_typing_guard_erases_and_holds_has_no_depth() {
    let (mut writer, mut depth, reader) = depth_log();
    let (w, s) = (KeyPos::W, KeyPos::S);
    depth.push(at(1000), &[(w, 40_000)]);
    down(&mut writer, 1000, W);
    depth.push(at(4000), &[(w, 40_000), (s, 30_000)]);
    down(&mut writer, 4000, S);
    // Chat opens: the two seconds before the Enter are erased, in the depth as in the keys.
    down(&mut writer, 5000, ENTER);
    up(&mut writer, 5050, ENTER);
    depth.push(at(5100), &[(w, 45_000), (s, 30_000)]);
    down(&mut writer, 5200, H);
    up(&mut writer, 5260, H);
    depth.push(at(5300), &[(w, 45_000), (s, 60_000)]);
    down(&mut writer, 7000, ENTER);
    up(&mut writer, 7050, ENTER);
    depth.push(at(8000), &[(w, 45_000), (s, 12_000)]);
    writer.tick(at(9100));
    depth.push(at(9200), &[(w, 0), (s, 12_000)]);

    let track = whole(&reader, 10_000);
    assert_eq!(
        depths(&track),
        [
            (1000, None, 1),
            (1000, Some(w), 40_000),
            // S was pressed inside the erased time; W was held into it.
            (3000, Some(s), 0),
            (3000, Some(w), 0),
            // The guard lets go: both show with what the keyboard last said.
            (9000, Some(w), 45_000),
            (9000, Some(s), 12_000),
            (9200, Some(w), 0),
        ]
    );
    assert!(track.key_state(6000).1, "the guard holds");
    assert_eq!(track.depth_state(6000).pressed().count(), 0);
    assert!(track.depth_state(6000).live, "the keyboard still reports");
}

#[test]
fn a_keyboard_that_answers_no_press_or_is_lost_stops_being_live_and_its_keys_rest() {
    let (mut writer, mut depth, reader) = depth_log();
    let w = KeyPos::W;
    depth.push(at(100), &[(w, 20_000)]);
    // Three presses of capture-set keys and no report: a Razer board whose Synapse quit.
    down(&mut writer, 1000, W);
    up(&mut writer, 1100, W);
    down(&mut writer, 2000, A);
    // A key outside the capture set is no press of the key track.
    down(&mut writer, 2500, L);
    assert_eq!(depths(&whole(&reader, 3000)).len(), 2, "two presses are not yet silence");
    down(&mut writer, 3000, S);
    depth.push(at(3500), &[(w, 30_000)]);
    depth.lost(at(4000));
    depth.lost(at(4100));
    depth.push(at(5000), &[(w, 0)]);

    let track = whole(&reader, 6000);
    assert_eq!(
        depths(&track),
        [
            (100, None, 1),
            (100, Some(w), 20_000),
            // Not live from the first press the keyboard did not answer.
            (1000, Some(w), 0),
            (1000, None, 0),
            (3500, None, 1),
            (3500, Some(w), 30_000),
            (4000, Some(w), 0),
            (4000, None, 0),
            (5000, None, 1),
        ]
    );
    let live = |at_ms| track.depth_state(at_ms).live;
    assert!(live(500) && !live(2000) && live(3800) && !live(4500) && live(5500));
}

#[test]
fn a_keyboards_report_goes_through_its_decoder_into_the_log() {
    let (_writer, mut depth, reader) = depth_log();
    let mut decoder = Decoder::new(Protocol::WootingV2);
    let report = crate::synthetic::wooting_report;
    assert!(depth.report(at(10), &mut decoder, 0, &report(&[(0x1A, 512), (0x0B, 800)])));
    // W leaves the report; H (usage 0x0B) is outside the capture set all along.
    assert!(depth.report(at(20), &mut decoder, 0, &report(&[(0x04, 1023)])));
    assert!(depth.report(at(30), &mut decoder, 0, &report(&[])));
    let mut razer = Decoder::new(Protocol::RazerV2);
    assert!(!depth.report(at(40), &mut razer, 5, &[0x12, 200]), "no report of the depth");
    let track = whole(&reader, 100);
    assert_eq!(
        depths(&track),
        [
            (10, None, 1),
            (10, Some(KeyPos::W), depth_of(512, 1023)),
            (20, Some(KeyPos::A), 65_535),
            (20, Some(KeyPos::W), 0),
            (30, Some(KeyPos::A), 0),
        ]
    );
}

#[test]
fn a_full_depth_ring_gives_its_oldest_sample_and_counts_one_that_was_still_young() {
    let (_writer, mut depth, reader) = depth_log();
    // 45 s at 256 samples a second: 11 520 samples. 12 000 changes within 12 s overflow it.
    for step in 0..12_000u32 {
        let value = if step % 2 == 0 { 40_000 } else { 20_000 };
        depth.push(at(step), &[(KeyPos::W, value)]);
    }
    let track = whole(&reader, 20_000);
    assert_eq!(track.depth.len(), 11_520);
    assert_eq!(track.depth.last().map(|s| (s.t_ms, s.depth)), Some((11_999, 20_000)));
    // 12 000 samples and the live mark went in.
    assert_eq!(reader.stats().depth_samples, 12_001);
    assert_eq!(reader.stats().depth_lost_early, 481);
    // What the samples that gave way left behind is the state the ring starts with.
    assert!(track.depth_live, "the mark gave way and the track is still live");
    assert_eq!(track.depths, [(KeyPos::W, 20_000)]);
}
