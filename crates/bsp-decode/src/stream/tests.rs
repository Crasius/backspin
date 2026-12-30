//! The three streams on bsp-media's fixtures, without a card: which picture goes into which slot,
//! and that damaged samples end in errors. That the parameters are right shows on a card alone
//! (`tests/decode`, frame hashes).

use bsp_media::Mp4File;
use bsp_media::test_support::{TempDir, write_clip, write_full_chroma_clip, write_nal_clip};
use bsp_model::clip::VideoCodec;

use super::{Step, Stream};

/// A fixture's stream, its samples and which of them are keyframes.
struct Clip {
    stream: Stream,
    samples: Vec<Vec<u8>>,
    keyframes: Vec<bool>,
}

fn clips() -> Vec<(&'static str, Clip)> {
    let dir = TempDir::new("stream-fixtures");
    let path = |name: &str| dir.join(name);
    write_clip(&path("av1"), &[], None);
    write_nal_clip(&path("hevc"), VideoCodec::Hevc);
    write_nal_clip(&path("h264"), VideoCodec::H264);
    write_full_chroma_clip(&path("hevc444"));
    let read = |name| {
        let file = Mp4File::open(&path(name)).unwrap();
        let track = file.video_track().unwrap();
        let config = &file.track(track).unwrap().spec.as_video().unwrap().config;
        let infos = file.samples(track);
        let sample = |index| {
            let mut sample = Vec::new();
            file.read_sample(track, index, &mut sample).unwrap();
            sample
        };
        let samples = (0..infos.len()).map(sample).collect();
        let keyframes = infos.iter().map(|info| info.keyframe).collect();
        (name, Clip { stream: Stream::new(config).unwrap(), samples, keyframes })
    };
    ["av1", "hevc", "h264", "hevc444"].into_iter().map(read).collect()
}

/// The slot a sample is decoded into and the one it shows.
fn slots(steps: &[Step]) -> (Vec<u8>, Option<u8>) {
    let (mut decoded, mut shown) = (Vec::new(), None);
    for step in steps {
        match step {
            Step::Decode(picture) => decoded.push(picture.slot),
            Step::Show(slot) => shown = Some(*slot),
        }
    }
    (decoded, shown)
}

#[test]
fn every_sample_is_one_picture_whose_slices_lie_in_it_in_order() {
    for (name, mut clip) in clips() {
        for (index, sample) in clip.samples.iter().enumerate() {
            let steps = clip.stream.read(sample).unwrap_or_else(|e| panic!("{name} {index}: {e:?}"));
            let (decoded, shown) = slots(&steps);
            assert_eq!(decoded.last().copied(), shown, "{name} {index}");
            assert!(decoded.iter().all(|slot| *slot < clip.stream.slots()), "{name} {index}");
            let [Step::Decode(picture), Step::Show(_)] = &steps[..] else {
                panic!("{name} {index}: one picture and its show");
            };
            let ends = picture.slices.iter().flat_map(|slice| [slice.bytes.start, slice.bytes.end]);
            let ends: Vec<usize> = ends.collect();
            assert!(!ends.is_empty() && ends.is_sorted(), "{name} {index}: {ends:?}");
            assert_eq!(ends.last(), Some(&sample.len()), "{name} {index}: up to its end");
        }
    }
}

#[test]
fn a_flush_starts_again_at_a_keyframe_and_nowhere_else() {
    for (name, mut clip) in clips() {
        for sample in &clip.samples[..8] {
            clip.stream.read(sample).unwrap();
        }
        clip.stream.flush();
        assert!(clip.stream.read(&clip.samples[8]).is_err(), "{name}: without its references");
        clip.stream.flush();
        let key = clip.keyframes.iter().rposition(|keyframe| *keyframe).unwrap();
        for sample in &clip.samples[key..] {
            clip.stream.read(sample).unwrap();
        }
    }
}

/// The clips lie on the user's disk: a damaged byte anywhere in a header may fail the sample, never
/// the process, which aborts on a panic.
#[test]
fn damaged_and_cut_samples_are_errors_never_panics() {
    for (_, mut clip) in clips() {
        for (index, sample) in clip.samples.iter().enumerate().take(4) {
            // Every bit of the headers, then bytes all over the sample.
            let bits = (0..sample.len().min(96) * 8).map(|bit| (bit / 8, 1_u8 << (bit % 8)));
            let spread = (0..400).map(|n| (n * 7919 % sample.len(), 0xff));
            for (at, mask) in bits.chain(spread) {
                let mut damaged = sample.clone();
                damaged[at] ^= mask;
                clip.stream.flush();
                for before in &clip.samples[..index] {
                    clip.stream.read(before).unwrap();
                }
                drop(clip.stream.read(&damaged));
                // What the damage left behind does not break the next one either.
                drop(clip.stream.read(&clip.samples[index + 1]));
            }
            for cut in 0..sample.len().min(200) {
                drop(clip.stream.read(&sample[..cut]));
            }
        }
    }
}
