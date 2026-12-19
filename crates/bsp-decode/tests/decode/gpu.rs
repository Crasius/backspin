//! The real adapter's decoder (ignored: `gpu`; run alone, `--ignored --test-threads=1`, without
//! game mode): every frame of each fixture codec matches `FFmpeg`'s hash bit for bit, also after a
//! seek's flush; a still of each codec; and (ignored: `measure`) the time of a 1440p still per
//! codec, cold and with the decoder's context alive.

use std::path::PathBuf;
use std::time::Duration;

use bsp_decode::test_support::{Fixture, frame_md5s, hardware};
use bsp_decode::{Decoded, Decoder, process};
use bsp_model::time::{Clock, QpcClock, TimeSpan};
use bsp_testkit::Watchdog;

use crate::support::{Clip, FIXTURES, md5_of};

/// Frames a test holds at once.
const FRAMES: usize = 8;
const DEADLINE: Duration = Duration::from_secs(120);

/// The frame's planes as `FFmpeg` hashes them.
fn md5(decoded: Decoded) -> (i64, String) {
    match decoded {
        Decoded::Video { pts, frame } => (pts, md5_of(&frame.download(pts).unwrap())),
        Decoded::Host(_) => panic!("NVDEC hands frames out in video memory"),
    }
}

/// Sends `samples` from `from` on and collects every frame's hash by its pts.
fn decode_from(decoder: &mut Decoder, clip: &Clip, from: usize, hashes: &mut [String]) {
    decoder.prime().unwrap();
    for index in from..clip.samples.len() {
        decoder.send(&mut clip.sample(index), i64::try_from(index).unwrap()).unwrap();
        while let Some(decoded) = decoder.receive().unwrap() {
            let (pts, hash) = md5(decoded);
            hashes[usize::try_from(pts).unwrap()] = hash;
        }
    }
    while let Some(decoded) = decoder.drain().unwrap() {
        let (pts, hash) = md5(decoded);
        hashes[usize::try_from(pts).unwrap()] = hash;
    }
}

#[test]
#[ignore = "gpu: needs a GPU with its vendor's decoder; run alone without game mode"]
fn every_frame_of_each_codec_matches_ffmpegs_hash_also_after_a_seek() {
    let _watchdog = Watchdog::new("decode-gpu-hashes", DEADLINE);
    let _hardware = hardware();
    let gpu = process().unwrap();
    println!("decoding on {} ({:?})", gpu.name(), gpu.backend());
    for fixture in FIXTURES {
        let clip = Clip::of(fixture);
        let expected = frame_md5s(fixture);
        assert_eq!(expected.len(), clip.samples.len(), "{fixture:?}");
        let mut decoder = Decoder::open(&gpu, &clip.config, FRAMES).unwrap();
        let mut hashes = vec![String::new(); clip.samples.len()];
        decode_from(&mut decoder, &clip, 0, &mut hashes);
        assert_eq!(hashes, expected, "{fixture:?}: every frame as FFmpeg decodes it");
        // A seek: flush, then the second GOP from its keyframe.
        let keyframe = clip.keyframes.iter().skip(1).position(|key| *key).unwrap() + 1;
        decoder.flush().unwrap();
        let mut again = vec![String::new(); clip.samples.len()];
        decode_from(&mut decoder, &clip, keyframe, &mut again);
        assert_eq!(again[keyframe..], expected[keyframe..], "{fixture:?} after the flush");
        println!("{fixture:?}: {} frames bit for bit", expected.len());
    }
}

#[test]
#[ignore = "gpu: needs a GPU with its vendor's decoder; run alone without game mode"]
fn a_still_of_each_codec_decodes_on_the_gpu() {
    let _watchdog = Watchdog::new("decode-gpu-stills", DEADLINE);
    let _hardware = hardware();
    for fixture in FIXTURES {
        let clip = Clip::of(fixture);
        let at = TimeSpan::from_millis(900);
        let image = bsp_decode::stills::thumbnail(&clip.path, at, at, 160).unwrap();
        assert_eq!((image.width, image.height), (160, 90), "{fixture:?}");
        assert!(image.pixels.chunks(4).any(|pixel| pixel[..3] != [0, 0, 0]), "{fixture:?}");
    }
}

/// The 1440p clips of the still measurement in `tmp/still-1440p/` (never committed; how to
/// make them: `tests/fixtures/README.md`).
fn clip_1440p(name: &str) -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR")?).join("../../tmp/still-1440p");
    let path = root.join(format!("{name}.mp4"));
    path.is_file().then_some(path)
}

#[test]
#[ignore = "measure: a 1440p still per codec, cold and warm"]
fn a_1440p_still_per_codec_cold_and_with_the_context_alive() {
    let _watchdog = Watchdog::new("decode-gpu-measure", Duration::from_mins(5));
    let _hardware = hardware();
    let time = |path: &PathBuf| {
        let started = QpcClock.now();
        let at = TimeSpan::from_secs(2);
        bsp_decode::stills::thumbnail(path, at, at, 480).unwrap();
        QpcClock.now().since(started).as_hns() / 10_000
    };
    for name in ["av1", "hevc", "h264", "hevc444"] {
        let Some(path) = clip_1440p(name) else {
            println!("{name}: no tmp/still-1440p/{name}.mp4; not measured");
            continue;
        };
        // The context would go 5 s after its last user (bsp-decode's `context`, LINGER); it goes
        // now, so the first still starts cold.
        bsp_decode::test_support::release_kept_context();
        let cold = time(&path);
        let warm: Vec<i64> = (0..5).map(|_| time(&path)).collect();
        println!("{name} 1440p still: cold {cold} ms, with the context alive {warm:?} ms");
    }
}

/// Keeps the fixture enum's every case in the lists above.
#[test]
fn every_fixture_has_its_hash_list() {
    for fixture in FIXTURES {
        assert!(!frame_md5s(fixture).is_empty(), "{fixture:?}");
    }
    assert_eq!(frame_md5s(Fixture::Av1).len(), 90);
}
