//! AV1 OBU and sequence header tests on hand-built bitstreams. The fixture stream from SVT-AV1
//! is read in the integration tests (`tests/media/`) and decoded on the GPU in bsp-decode's.

use super::VideoConfig;
use super::av1::{
    Av1Config, Chroma, ColorDescription, OBU_SEQUENCE_HEADER, is_sync_sample, obus,
    strip_temporal_delimiters,
};

/// MSB-first bit writer for hand-built headers.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    bit: usize,
}

impl Bits {
    fn put(&mut self, n: u32, value: u32) -> &mut Self {
        for i in (0..n).rev() {
            if self.bit.is_multiple_of(8) {
                self.bytes.push(0);
            }
            let bit = (value >> i) & 1;
            *self.bytes.last_mut().unwrap() |= u8::try_from(bit).unwrap() << (7 - self.bit % 8);
            self.bit += 1;
        }
        self
    }
}

/// A 2560x1440 main-profile sequence header, level 4.0, BT.709 limited range.
fn sequence_header_payload(high_bitdepth: bool) -> Vec<u8> {
    sequence_header_of(high_bitdepth, 1)
}

/// [`sequence_header_payload`] with the transfer characteristic `transfer`.
fn sequence_header_of(high_bitdepth: bool, transfer: u32) -> Vec<u8> {
    let mut b = Bits::default();
    b.put(3, 0).put(1, 0).put(1, 0); // profile, still_picture, reduced_still_picture_header
    b.put(1, 0).put(1, 0); // timing_info_present, initial_display_delay_present
    b.put(5, 0).put(12, 0).put(5, 8).put(1, 0); // one operating point, idc, level 8, tier
    b.put(4, 11).put(4, 10).put(12, 2559).put(11, 1439); // frame size bits and maxima
    b.put(1, 0).put(3, 0); // frame ids, sb128, filter intra, intra edge
    b.put(4, 0).put(1, 1).put(2, 0); // compound tools, order hint, jnt comp + ref mvs
    b.put(1, 1).put(1, 1).put(3, 6); // choose screen content tools, choose integer mv, hint bits
    b.put(1, 0).put(1, 1).put(1, 1); // superres, cdef, restoration
    b.put(1, u32::from(high_bitdepth)).put(1, 0); // high_bitdepth, mono_chrome
    b.put(1, 1).put(8, 1).put(8, transfer).put(8, 1); // colour description: BT.709
    b.put(1, 0).put(2, 0).put(1, 0).put(1, 0); // limited range, csp, uv delta q, film grain
    b.put(1, 1); // trailing one bit
    b.bytes
}

fn obu(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![(kind << 3) | 0x02, u8::try_from(payload.len()).unwrap()];
    out.extend_from_slice(payload);
    out
}

const TEMPORAL_DELIMITER: [u8; 2] = [0x12, 0x00];
/// An `OBU_FRAME` whose header starts `show_existing_frame` 0, `KEY_FRAME`, `show_frame` 1.
const KEY_FRAME: [u8; 4] = [0x32, 0x02, 0x10, 0x00];
/// An `OBU_FRAME` of an `INTER_FRAME`.
const INTER_FRAME: [u8; 4] = [0x32, 0x02, 0x30, 0x00];

#[test]
fn av1c_record_carries_profile_level_chroma_and_the_sized_sequence_header() {
    let seq = obu(OBU_SEQUENCE_HEADER, &sequence_header_payload(false));
    let config = Av1Config::from_sequence_header(&seq).unwrap();
    // marker+version, profile 0 level 8, tier 0 8-bit 4:2:0 csp 0, no presentation delay.
    assert_eq!(config.record().get(..4).unwrap(), &[0x81, 0x08, 0x0C, 0x00]);
    assert_eq!(config.config_obus(), seq.as_slice());
    let info = config.info();
    assert_eq!((info.max_width, info.max_height, info.bit_depth), (2560, 1440, 8));
    assert_eq!(info.chroma, Chroma::Yuv420);
    assert_eq!(info.color, Some(ColorDescription { primaries: 1, transfer: 1, matrix: 1 }));
    assert!(!info.full_range);
    assert_eq!(Av1Config::from_record(config.record()).unwrap(), config);
}

#[test]
fn an_av1_stream_names_its_colours_only_when_the_short_form_would_be_wrong() {
    let name = |high_bitdepth, transfer| {
        let payload = sequence_header_of(high_bitdepth, transfer);
        let config = Av1Config::from_sequence_header(&obu(OBU_SEQUENCE_HEADER, &payload)).unwrap();
        super::names::name_of(&VideoConfig::Av1(config)).unwrap()
    };
    assert_eq!(name(false, 1), "av01.0.08M.08", "BT.709 limited is the short form's");
    assert_eq!(name(true, 1), "av01.0.08M.10");
    // PQ: every optional field goes along.
    assert_eq!(name(true, 16), "av01.0.08M.10.0.110.01.16.01.0");
}

#[test]
fn sequence_header_without_size_field_behind_a_delimiter_gets_one_in_av1c() {
    let payload = sequence_header_payload(true);
    let mut input = TEMPORAL_DELIMITER.to_vec();
    input.push(OBU_SEQUENCE_HEADER << 3); // no size field: the OBU runs to the end
    input.extend_from_slice(&payload);
    let config = Av1Config::from_sequence_header(&input).unwrap();
    assert_eq!(config.info().bit_depth, 10);
    assert_eq!(config.record().get(2).unwrap() & 0x40, 0x40, "high_bitdepth flag");
    assert_eq!(config.config_obus(), obu(OBU_SEQUENCE_HEADER, &payload).as_slice());
}

#[test]
fn temporal_delimiters_are_stripped_only_at_the_start() {
    let seq = obu(OBU_SEQUENCE_HEADER, &sequence_header_payload(false));
    let body: Vec<u8> = [seq.as_slice(), &KEY_FRAME].concat();
    let with_td: Vec<u8> = [&TEMPORAL_DELIMITER[..], &body].concat();
    assert_eq!(strip_temporal_delimiters(&with_td), body.as_slice());
    assert_eq!(strip_temporal_delimiters(&body), body.as_slice());
    assert_eq!(strip_temporal_delimiters(&TEMPORAL_DELIMITER), &[] as &[u8]);
}

#[test]
fn sync_sample_needs_a_sequence_header_and_a_shown_key_frame() {
    let seq = obu(OBU_SEQUENCE_HEADER, &sequence_header_payload(false));
    let key: Vec<u8> = [&TEMPORAL_DELIMITER[..], &seq, &KEY_FRAME].concat();
    let inter: Vec<u8> = [seq.as_slice(), &INTER_FRAME].concat();
    assert!(is_sync_sample(&key).unwrap());
    assert!(!is_sync_sample(&KEY_FRAME).unwrap(), "no sequence header");
    assert!(!is_sync_sample(&inter).unwrap());
}

#[test]
fn broken_obus_are_errors_never_panics() {
    let cases: [&[u8]; 5] = [
        &[0x0A, 0x05, 1, 2],                         // payload shorter than its size
        &[0x8A, 0x00],                               // forbidden bit
        &[0x0A, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01], // leb128 above 2^32 - 1
        &[0x0E],                                     // extension flag without the extension byte
        &[0x0A, 0x80],                               // leb128 cut short
    ];
    for case in cases {
        assert!(obus(case).any(|o| o.is_err()), "{case:?}");
        assert!(Av1Config::from_sequence_header(case).is_err(), "{case:?}");
        assert!(is_sync_sample(case).is_err(), "{case:?}");
    }
    // A sequence header cut inside its fields.
    let payload = sequence_header_payload(false);
    let cut = obu(OBU_SEQUENCE_HEADER, &payload[..6]);
    assert!(Av1Config::from_sequence_header(&cut).is_err());
    assert!(Av1Config::from_record(&[0x81, 0, 0]).is_err());
}
