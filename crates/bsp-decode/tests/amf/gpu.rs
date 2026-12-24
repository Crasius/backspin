//! The AMD adapter's AMF decoder (module doc of `main`).

use std::fmt::Write as _;
use std::time::Duration;

use bsp_decode::test_support::{Fixture, Hardware, frame_md5s, hardware};
use bsp_decode::{Backend, DecodeError, Decoded, Decoder, Gpu, Refusal, process, select};
use bsp_media::{Frame, Plane};
use bsp_testkit::Watchdog;
use md5::{Digest, Md5};

use crate::support::{Clip, FIXTURES};

const AMD: u32 = 0x1002;
/// Frames a test holds at once.
const FRAMES: usize = 8;
const DEADLINE: Duration = Duration::from_mins(2);

/// The process decodes on the AMD adapter while this lives; the open's log goes to the output.
struct Amd {
    gpu: Gpu,
    _hardware: Hardware,
}

fn amd() -> Amd {
    let _log = tracing_subscriber::fmt().with_test_writer().try_init();
    let hardware = hardware();
    let adapters = bsp_gpu::list_adapters().unwrap();
    let adapter = adapters.iter().find(|adapter| adapter.vendor == AMD).expect("an AMD adapter");
    select(Some(&adapter.luid.into()));
    let gpu = process().unwrap();
    assert_eq!(gpu.backend(), Backend::Amf, "{}", gpu.name());
    println!("decoding on {} (driver {:#x})", gpu.name(), gpu.driver());
    Amd { gpu, _hardware: hardware }
}

impl Drop for Amd {
    fn drop(&mut self) {
        select(None);
    }
}

/// The frame's planes as `FFmpeg` hashes them: Y, U, V, rows without padding.
fn md5(frame: &Frame) -> String {
    let mut hasher = Md5::new();
    for plane in [Plane::Y, Plane::U, Plane::V] {
        let plane = frame.plane(plane).unwrap();
        let row = plane.width * if frame.bit_depth() > 8 { 2 } else { 1 };
        for line in plane.data.chunks(plane.stride).take(plane.height) {
            hasher.update(&line[..row]);
        }
    }
    hasher.finalize().iter().fold(String::new(), |mut hex, byte| {
        write!(hex, "{byte:02x}").unwrap();
        hex
    })
}

fn keep(decoded: Decoded, hashes: &mut [String]) {
    let Decoded::Host(frame) = decoded else { panic!("AMF hands frames out in host memory") };
    hashes[usize::try_from(frame.pts()).unwrap()] = md5(&frame);
}

/// Primes, sends the samples from `from` on and collects every frame's hash by its pts;
/// `drain_at` drains everything once after that sample and goes on without a flush. Returns
/// the most frames the decoder held back after a send.
fn decode_from(
    decoder: &mut Decoder,
    clip: &Clip,
    from: usize,
    drain_at: Option<usize>,
    hashes: &mut [String],
) -> usize {
    decoder.prime().unwrap();
    let (mut held, mut out) = (0, 0);
    for index in from..clip.samples.len() {
        decoder.send(&mut clip.sample(index), i64::try_from(index).unwrap()).unwrap();
        while let Some(decoded) = decoder.receive().unwrap() {
            keep(decoded, hashes);
            out += 1;
        }
        held = held.max(index + 1 - from - out);
        if drain_at == Some(index) {
            while let Some(decoded) = decoder.drain().unwrap() {
                keep(decoded, hashes);
                out += 1;
            }
        }
    }
    while let Some(decoded) = decoder.drain().unwrap() {
        keep(decoded, hashes);
    }
    held
}

#[test]
#[ignore = "gpu: needs an AMD GPU; run alone without game mode"]
fn every_frame_of_each_codec_matches_ffmpegs_hash_also_after_a_seek_and_a_drain() {
    let _watchdog = Watchdog::new("amf-hashes", DEADLINE);
    let amd = amd();
    for fixture in FIXTURES {
        let clip = Clip::of(fixture);
        let opened = Decoder::open(&amd.gpu, &clip.config, FRAMES);
        if fixture == Fixture::Hevc444 {
            let error = opened.err().expect("AMF documents no 4:4:4");
            assert!(
                matches!(error, DecodeError::Refused { why: Refusal::FullChroma, .. }),
                "{error}"
            );
            println!("{fixture:?}: refused: {error} ({})", error.sentence());
            continue;
        }
        let mut decoder = opened.unwrap();
        let expected = frame_md5s(fixture);
        let mut hashes = vec![String::new(); clip.samples.len()];
        let held = decode_from(&mut decoder, &clip, 0, None, &mut hashes);
        assert_eq!(hashes, expected, "{fixture:?}: every frame as FFmpeg decodes it");
        // A seek: flush, then the second GOP from its keyframe.
        let keyframe = clip.keyframes.iter().skip(1).position(|key| *key).unwrap() + 1;
        decoder.flush().unwrap();
        let mut again = vec![String::new(); clip.samples.len()];
        decode_from(&mut decoder, &clip, keyframe, None, &mut again);
        assert_eq!(again[keyframe..], expected[keyframe..], "{fixture:?} after the flush");
        // A pause: everything drained in the middle of a GOP, then on without a flush.
        decoder.flush().unwrap();
        let mut paused = vec![String::new(); clip.samples.len()];
        decode_from(&mut decoder, &clip, 0, Some(keyframe / 2), &mut paused);
        assert_eq!(paused, expected, "{fixture:?} with a drain after sample {}", keyframe / 2);
        println!(
            "{fixture:?}: {} frames bit for bit; at most {held} held after a send",
            expected.len()
        );
    }
}

#[test]
#[ignore = "gpu: needs an AMD GPU; run alone without game mode"]
fn a_still_of_each_codec_decodes_on_amd_and_4_4_4_is_refused_with_its_sentence() {
    let _watchdog = Watchdog::new("amf-stills", DEADLINE);
    let _amd = amd();
    for fixture in FIXTURES {
        let clip = Clip::of(fixture);
        let at = bsp_model::time::TimeSpan::from_millis(900);
        let still = bsp_decode::stills::thumbnail(&clip.path, at, at, 160);
        if fixture == Fixture::Hevc444 {
            let Err(error) = still else { panic!("AMF documents no 4:4:4") };
            assert_eq!(error.to_string(), "This graphics card cannot decode HEVC in 4:4:4.");
            continue;
        }
        let image = still.unwrap();
        assert_eq!((image.width, image.height), (160, 90), "{fixture:?}");
        assert!(image.pixels.chunks(4).any(|pixel| pixel[..3] != [0, 0, 0]), "{fixture:?}");
    }
}

#[test]
#[ignore = "gpu: needs an AMD GPU; run alone without game mode"]
fn the_4_4_4_offer_asks_amfs_caps() {
    let amd = amd();
    let (name, support) = bsp_decode::full_chroma(&amd.gpu).unwrap();
    println!("{name}: 4:4:4 {support:?}");
    assert_eq!(name, amd.gpu.name());
}
