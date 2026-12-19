use bsp_model::clip::overlay::{KeyPos, KeySet};

use super::*;
use crate::synthetic::wooting_report;

/// HID usages of the keyboard page.
const USAGE_A: u8 = 0x04;
const USAGE_W: u8 = 0x1A;

/// What a decoder hands out for one report, and whether the report carried depth.
fn decoded(decoder: &mut Decoder, report_id: u8, data: &[u8]) -> (bool, Vec<(KeyPos, u16)>) {
    let mut keys = Vec::new();
    let carried = decoder.decode(report_id, data, |key, depth| keys.push((key, depth)));
    (carried, keys)
}

#[test]
fn a_source_value_survives_the_depth_both_ways() {
    for full_scale in [255, 1023, 200, 400] {
        for value in 0..=full_scale {
            let depth = depth_of(value, full_scale);
            assert_eq!(value_of(depth, full_scale), value, "{value} of {full_scale}");
        }
        assert_eq!((depth_of(0, full_scale), depth_of(full_scale, full_scale)), (0, FULL));
        assert_eq!(depth_of(full_scale + 9, full_scale), FULL, "a value past the scale is full");
    }
    assert_eq!(depth_of(128, 255), 32_896);
    assert_eq!(depth_of(5, 0), 0, "no scale, no depth");
}

#[test]
fn the_dead_band_drops_noise_and_keeps_a_release_and_a_bottom_out_exact() {
    assert_eq!(DEAD_BAND, 257);
    assert!(!stores(1000, 1256) && stores(1000, 1257) && stores(1257, 1000));
    assert!(!stores(1000, 1000) && !stores(0, 0) && !stores(FULL, FULL));
    // A release and a bottom-out are stored however small the step.
    assert!(stores(100, 0) && stores(FULL - 35, FULL));
    assert!(!stores(0, 100) && !stores(FULL, FULL - 100), "noise at either end");
}

#[test]
fn a_track_is_live_from_the_first_report_until_three_presses_go_unanswered() {
    let mut rule = LiveRule::default();
    assert!(!rule.is_live());
    assert_eq!(rule.on_press(10), None, "no keyboard has reported yet");
    assert!(rule.on_report() && rule.is_live());
    assert!(!rule.on_report(), "already live");
    assert_eq!((rule.on_press(100), rule.on_press(200)), (None, None));
    // A report between the presses: the keyboard answers.
    assert!(!rule.on_report());
    assert_eq!((rule.on_press(300), rule.on_press(400)), (None, None));
    assert_eq!(rule.on_press(500), Some(300), "silent from the first press it did not answer");
    assert!(!rule.is_live());
    assert!(rule.on_report(), "live again with the next report");
    assert!(rule.on_lost() && !rule.is_live() && !rule.on_lost());
}

#[test]
fn a_wooting_report_lists_the_pressed_keys_and_a_key_that_leaves_it_goes_to_rest() {
    let mut decoder = Decoder::new(Protocol::WootingV2);
    let report = wooting_report(&[(USAGE_W, 512), (USAGE_A, 1023)]);
    let (carried, keys) = decoded(&mut decoder, 0, &report);
    assert!(carried);
    assert_eq!(keys, [(KeyPos::W, depth_of(512, 1023)), (KeyPos::A, FULL)]);
    // W left the report.
    let (_, keys) = decoded(&mut decoder, 0, &wooting_report(&[(USAGE_A, 300)]));
    assert_eq!(keys, [(KeyPos::A, depth_of(300, 1023)), (KeyPos::W, 0)]);
    // The last key came to rest: a report that names no key still says so.
    let (carried, keys) = decoded(&mut decoder, 0, &wooting_report(&[]));
    assert!(carried);
    assert_eq!(keys, [(KeyPos::A, 0)]);
    assert_eq!(decoded(&mut decoder, 0, &wooting_report(&[])), (true, Vec::new()));

    // A media key (namespace 1) has no position; the keys after it are read.
    let mut report = vec![0, 0xE9, 1 << 2 | 3 << 6, 0xFF];
    report.extend(wooting_report(&[(USAGE_W, 1)]));
    let (_, keys) = decoded(&mut decoder, 0, &report);
    assert_eq!(keys, [(KeyPos::W, depth_of(1, 1023))]);
    // Half a key at the end of the bytes is no key; nothing panics.
    let (_, keys) = decoded(&mut decoder, 0, &report[4..7]);
    assert_eq!(keys, [(KeyPos::W, 0)]);

    // Interface 1: the usage as two bytes, then eight bits of depth.
    let mut decoder = Decoder::new(Protocol::WootingV1);
    let report = [0, USAGE_W, 128, 0, USAGE_A, 255, 0, 0, 0, 0, USAGE_W, 9];
    let (carried, keys) = decoded(&mut decoder, 0, &report);
    assert!(carried);
    assert_eq!(keys, [(KeyPos::W, 32_896), (KeyPos::A, FULL)], "nothing after the end mark");
    let (_, keys) = decoded(&mut decoder, 0, &[0; 6]);
    assert_eq!(keys, [(KeyPos::W, 0), (KeyPos::A, 0)]);
}

#[test]
fn a_razer_report_is_read_by_its_id_and_the_boards_own_key_codes() {
    // The board's codes: 0x12 is W, 0x1F is A, 0x2C the left Shift, 0x3D Space.
    let mut decoder = Decoder::new(Protocol::RazerV2);
    assert_eq!(decoded(&mut decoder, 5, &[0x12, 128]), (false, Vec::new()), "another report");
    let (carried, keys) = decoded(&mut decoder, 7, &[0x12, 128, 0x1F, 255, 0, 0, 0x2C, 9]);
    assert!(carried);
    assert_eq!(keys, [(KeyPos::W, 32_896), (KeyPos::A, FULL)]);
    let (_, keys) = decoded(&mut decoder, 7, &[0x1F, 10, 0x0E, 200]);
    assert_eq!(keys, [(KeyPos::A, depth_of(10, 255)), (KeyPos::W, 0)], "0x0E is no key");

    // The Huntsman V3 boards: report 11, three bytes a key.
    let mut decoder = Decoder::new(Protocol::RazerV3);
    assert!(!decoded(&mut decoder, 7, &[0x12, 128, 0]).0);
    let (carried, keys) = decoded(&mut decoder, 11, &[0x2C, 51, 0xAA, 0x3D, 255, 0, 0, 0, 0]);
    assert!(carried);
    assert_eq!(keys, [(KeyPos::LEFT_SHIFT, depth_of(51, 255)), (KeyPos::SPACE, FULL)]);
    let mut rested = Vec::new();
    decoder.rest(|key, depth| rested.push((key, depth)));
    assert_eq!(rested, [(KeyPos::LEFT_SHIFT, 0), (KeyPos::SPACE, 0)], "the keyboard is gone");
    decoder.rest(|key, depth| rested.push((key, depth)));
    assert_eq!(rested.len(), 2, "nothing is left pressed");
}

#[test]
fn a_nuphy_report_names_one_key() {
    let mut decoder = Decoder::new(Protocol::Nuphy);
    let report = |code: u16, value: u8| {
        let [high, low] = code.to_be_bytes();
        [0xA0, 0, high, low, 0, 0, 0, value]
    };
    assert_eq!(
        decoded(&mut decoder, 0, &report(0x001A, 100)),
        (true, vec![(KeyPos::W, depth_of(100, 200))])
    );
    // A modifier is one bit of the code's high byte.
    assert_eq!(
        decoded(&mut decoder, 0, &report(0x0200, 200)),
        (true, vec![(KeyPos::LEFT_SHIFT, FULL)])
    );
    assert_eq!(decoded(&mut decoder, 0, &report(0x001A, 0)), (true, vec![(KeyPos::W, 0)]));
    // Another kind of report, a code that is no key, and a report cut short carry no depth.
    let mut other = report(0x001A, 100);
    other[0] = 0xA1;
    assert!(!decoded(&mut decoder, 0, &other).0);
    assert!(!decoded(&mut decoder, 0, &report(0x0300, 100)).0);
    assert!(!decoded(&mut decoder, 0, &report(0x001A, 100)[..7]).0);
    assert!(!decoded(&mut decoder, 0, &[]).0);
    let mut rested = Vec::new();
    decoder.rest(|key, depth| rested.push((key, depth)));
    assert_eq!(rested, [(KeyPos::LEFT_SHIFT, 0)], "W was released, Shift was not");

    // The Field75 HE V2: the key's travel over the board's longest, in hundredths of a mm.
    let mut decoder = Decoder::new(Protocol::NuphyTravel);
    let travel = [0xA0, 0, 0, 0x1A, 0, 0, 0x00, 0xC8, 0, 0, 0, 0, 0, 0, 0x01, 0x90];
    assert_eq!(decoded(&mut decoder, 0, &travel), (true, vec![(KeyPos::W, depth_of(200, 400))]));
    assert!(!decoded(&mut decoder, 0, &travel[..15]).0);
}

#[test]
fn a_collection_is_read_named_or_unknown_by_its_ids() {
    let id = |vendor, product, usage_page, usage| HidId { vendor, product, usage_page, usage };
    let read = |protocol| Some(Support::Read(protocol));
    assert_eq!(support(id(0x31E3, 0x1310, 0xFF53, 1)), read(Protocol::WootingV2));
    assert_eq!(support(id(0x31E3, 0x1310, 0xFF54, 1)), read(Protocol::WootingV1));
    assert_eq!(support(id(0x03EB, 0xFF02, 0xFF54, 1)), read(Protocol::WootingV1));
    assert_eq!(support(id(0x31E3, 0x1310, 0x0001, 6)), None, "its plain keyboard collection");
    assert_eq!(support(id(0x03EB, 0x1234, 0xFF54, 1)), None, "another Atmel device");
    assert_eq!(support(id(0x1532, 0x0266, 0x0001, 0)), read(Protocol::RazerV2));
    assert_eq!(support(id(0x1532, 0x02A6, 0x0001, 0)), read(Protocol::RazerV3));
    assert_eq!(support(id(0x1532, 0x0084, 0x0001, 2)), None, "a Razer mouse");
    assert_eq!(support(id(0x19F5, 0x1028, 1, 0)), read(Protocol::Nuphy));
    assert_eq!(support(id(0x19F5, 0x6132, 1, 0)), read(Protocol::NuphyTravel));
    // The boards that answer only when asked are named and never read.
    assert_eq!(support(id(0x352D, 0x2383, 0xFF00, 0)), Some(Support::AskedOnly));
    assert_eq!(support(id(0x3434, 0x0B10, 0xFF60, 0x61)), Some(Support::AskedOnly));
    assert_eq!(support(id(0x373B, 0x1055, 0xFF60, 0x61)), Some(Support::AskedOnly));
    assert_eq!(support(id(0x3434, 0x0B10, 0x0001, 6)), None);
    assert_eq!(support(id(0x046D, 0xC33F, 0x0001, 6)), None, "a keyboard without analog keys");

    assert_eq!(Protocol::RazerV2.report_id(), Some(7));
    assert_eq!(Protocol::RazerV3.report_id(), Some(11));
    assert_eq!(Protocol::WootingV2.report_id(), None);
    assert!(Protocol::RazerV3.needs_synapse() && !Protocol::WootingV2.needs_synapse());
    assert!(Protocol::WootingV2.rank() < Protocol::WootingV1.rank());
}

#[test]
fn a_hid_usage_names_the_key_position_raw_input_reports() {
    let at = |usage: u16| position(usage);
    assert_eq!((at(0x1A), at(0x04)), (Some(KeyPos::W), Some(KeyPos::A)));
    assert_eq!((at(0x1E), at(0x23)), (Some(KeyPos::DIGIT_1), Some(KeyPos::DIGIT_6)));
    assert_eq!((at(0x2B), at(0x39)), (Some(KeyPos::TAB), Some(KeyPos::CAPS_LOCK)));
    assert_eq!((at(0x2C), at(0x28)), (Some(KeyPos::SPACE), Some(KeyPos::ENTER)));
    assert_eq!((at(0xE0), at(0xE1)), (Some(KeyPos::LEFT_CTRL), Some(KeyPos::LEFT_SHIFT)));
    assert_eq!((at(0xE2), at(0xE5)), (Some(KeyPos::LEFT_ALT), Some(KeyPos::RIGHT_SHIFT)));
    // The right Ctrl and the arrow up have the prefix; Pause and what is no key have nothing.
    assert_eq!(at(0xE4), Some(KeyPos::new(0x1D, true)));
    assert_eq!(at(0x52), Some(KeyPos::new(0x48, true)));
    assert_eq!(
        (at(0x48), at(0x00), at(0x03), at(0xE8), at(0x0100)),
        (None, None, None, None, None)
    );
    // Every key of the default capture set has a usage.
    let mut reached = KeySet::EMPTY;
    for key in (0..=0xE7).filter_map(position) {
        reached.insert(key);
    }
    assert!(KeySet::LEFT_HAND.iter().all(|key| reached.contains(key)));
    assert!(reached.len() > 90, "{} keys", reached.len());
}
