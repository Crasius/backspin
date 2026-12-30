//! The three streams on bsp-media's fixtures and the clips of other encoders
//! (`tests/fixtures/README.md`), without a card: which picture goes into which slot, and that a sample
//! that is damaged, cut or missing ends in an error until the next keyframe. That the parameters are
//! right shows on a card alone (`tests/decode`, frame hashes).

use std::path::Path;

use bsp_media::codec::av1::{OBU_FRAME, obus};
use bsp_media::codec::nal::sample_units;
use bsp_media::test_support::{TempDir, write_clip, write_full_chroma_clip, write_nal_clip};
use bsp_media::{Mp4File, VideoConfig};
use bsp_model::clip::VideoCodec;

use super::{Parameters, Picture, Slice, Step, Stream};
use crate::platform::d3d11::dxva::bytes;

/// A clip's stream, its samples and which of them are keyframes.
struct Clip {
    config: VideoConfig,
    stream: Stream,
    samples: Vec<Vec<u8>>,
    /// Each keyframe's sample alone, for a stream that starts there; `None` for other frames.
    starts: Vec<Option<Vec<u8>>>,
}

fn open(path: &Path) -> Clip {
    let file = Mp4File::open(path).unwrap();
    let track = file.video_track().unwrap();
    let config = file.track(track).unwrap().spec.as_video().unwrap().config.clone();
    let infos = file.samples(track);
    let sample = |index| {
        let mut sample = Vec::new();
        file.read_sample(track, index, &mut sample).unwrap();
        sample
    };
    let start = |index: usize| {
        let mut start = Vec::new();
        file.read_start(track, index, &mut start).unwrap();
        infos[index].keyframe.then_some(start)
    };
    let samples = (0..infos.len()).map(sample).collect();
    let starts = (0..infos.len()).map(start).collect();
    Clip { stream: Stream::of(&config).unwrap(), config, samples, starts }
}

fn clips() -> Vec<(&'static str, Clip)> {
    let dir = TempDir::new("stream-fixtures");
    let path = |name: &str| dir.join(name);
    write_clip(&path("av1"), &[], None);
    write_nal_clip(&path("hevc"), VideoCodec::Hevc);
    write_nal_clip(&path("h264"), VideoCodec::H264);
    write_full_chroma_clip(&path("hevc444"));
    ["av1", "hevc", "h264", "hevc444"].map(|name| (name, open(&path(name)))).into()
}

/// A clip of another encoder.
fn foreign(name: &'static str) -> (&'static str, Clip) {
    let tested = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let folder = Path::new(&tested).join("tests/fixtures/foreign");
    (name, open(&folder.join(name).with_extension("mp4")))
}

/// What the card is told, to be compared.
#[derive(Debug, PartialEq)]
enum Told {
    /// The parameters without the number of their report, the slices and the slot.
    Decode(Vec<u8>, Vec<Slice>, u8),
    Show(u8),
}

fn told(steps: &[Step]) -> Vec<Told> {
    let parameters = |parameters: &Parameters| match parameters {
        Parameters::Av1(p) => bytes(&[*p]).to_vec(),
        Parameters::Hevc(p) => {
            let mut p = *p;
            p.status_report_feedback_number = 0;
            bytes(&[p]).to_vec()
        }
        Parameters::HevcRange(p) => {
            let mut p = *p;
            p.params.status_report_feedback_number = 0;
            bytes(&[p]).to_vec()
        }
        Parameters::H264(p) => {
            let mut p = *p;
            p.status_report_feedback_number = 0;
            bytes(&[p]).to_vec()
        }
    };
    let one = |step: &Step| match step {
        Step::Decode(picture) => {
            Told::Decode(parameters(&picture.parameters), picture.slices.clone(), picture.slot)
        }
        Step::Show(slot) => Told::Show(*slot),
    };
    steps.iter().map(one).collect()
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
            let steps =
                clip.stream.read(sample).unwrap_or_else(|e| panic!("{name} {index}: {e:?}"));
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
        let key = clip.starts.iter().rposition(Option::is_some).unwrap();
        for sample in &clip.samples[key..] {
            clip.stream.read(sample).unwrap();
        }
    }
}

/// The place of a picture in the order shown, as the card is told it.
fn order_of(picture: &Picture) -> i32 {
    match &picture.parameters {
        Parameters::Hevc(p) => p.curr_pic_order_cnt,
        Parameters::H264(p) => {
            let [top, _] = p.curr_field_order_cnt;
            top
        }
        Parameters::Av1(_) | Parameters::HevcRange(_) => panic!("no such clip"),
    }
}

/// Clips whose frames are stored in another order than shown: each sample shows the next frame, and none
/// is decoded into a slot whose picture still waits.
#[test]
fn pictures_go_out_in_the_order_shown_and_wait_in_a_slot_of_their_own() {
    // How many frames each count of the order has: an open group goes on with the one before.
    let clips =
        [("h264-b", 12), ("h264-open", 24), ("h264-gaps", 7), ("hevc-b", 12), ("hevc-open", 24)];
    for (name, count) in clips {
        let (_, mut clip) = foreign(name);
        let (mut waiting, mut shown, mut most) = (Vec::<(u8, i32)>::new(), Vec::new(), 0);
        for (index, sample) in clip.samples.iter().enumerate() {
            for step in clip.stream.read(sample).unwrap() {
                match step {
                    Step::Decode(picture) => {
                        let is_free = waiting.iter().all(|(slot, _)| *slot != picture.slot);
                        assert!(is_free && picture.slot < clip.stream.slots(), "{name} {index}");
                        waiting.push((picture.slot, order_of(&picture)));
                    }
                    Step::Show(slot) => {
                        let at = waiting.iter().position(|(own, _)| *own == slot).unwrap();
                        shown.push(waiting.swap_remove(at).1);
                    }
                }
            }
            assert_eq!(shown.len(), index + 1, "{name}: one a sample");
            most = most.max(waiting.len());
        }
        assert!(waiting.is_empty() && (most > 0 || name == "h264-gaps"), "{name}: {most}");
        let groups = shown.chunk_by(|before, after| before < after);
        assert!(groups.into_iter().all(|group| group.len() == count), "{name}: {shown:?}");
    }
}

/// A group whose keyframe others lead: from the keyframe on it decodes without them, and one that comes
/// all the same is an error, since the frames it needs are not there.
#[test]
fn a_keyframe_that_others_lead_starts_a_stream_without_them() {
    for name in ["h264-open", "hevc-open"] {
        let (_, mut clip) = foreign(name);
        let key = clip.starts.iter().rposition(Option::is_some).unwrap();
        assert!(clip.samples[key].is_empty(), "{name}: it came along with the first that leads it");
        let start = clip.starts[key].clone().unwrap();
        clip.stream.read(&start).unwrap();
        for sample in &clip.samples[key + 1..] {
            clip.stream.read(sample).unwrap();
        }
        clip.stream.flush();
        clip.stream.read(&start).unwrap();
        let leads = clip.samples[..key].iter().rposition(|sample| !sample.is_empty()).unwrap();
        assert!(clip.stream.read(&clip.samples[leads]).is_err(), "{name}");
        clip.stream.flush();
        assert!(clip.stream.read(&clip.samples[key - 2]).is_err(), "{name}: both at once");
    }
}

/// The clips lie on the user's disk: a damaged byte anywhere in a header may fail the sample, never
/// the process, which aborts on a panic.
#[test]
fn damaged_and_cut_samples_are_errors_never_panics() {
    for (name, mut clip) in clips().into_iter().chain(["h264-b", "hevc-b"].map(foreign)) {
        for (index, sample) in clip.samples.iter().enumerate().take(4) {
            if sample.is_empty() {
                continue;
            }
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
            // The first of two samples is a whole one, which only the reader of the file can miss.
            let is_one = !name.ends_with("-b");
            for cut in (0..sample.len().min(200)).filter(|_| is_one) {
                clip.stream.flush();
                for before in &clip.samples[..index] {
                    clip.stream.read(before).unwrap();
                }
                assert!(clip.stream.read(&sample[..cut]).is_err(), "{name} {index}: {cut} bytes");
            }
        }
    }
}

/// Nothing of `clip` reads from sample `from` to its next keyframe, and from there on the card is told
/// what a new stream tells it.
fn waits_for_the_next_keyframe(name: &str, clip: &mut Clip, from: usize) {
    let key = from + clip.starts[from..].iter().position(Option::is_some).unwrap();
    for index in from..key {
        let read = clip.stream.read(&clip.samples[index]);
        assert!(read.is_err(), "{name} {index}: refers to what is not there");
    }
    let mut fresh = Stream::of(&clip.config).unwrap();
    let start = clip.starts[key].iter().chain(&clip.samples[key + 1..]);
    for (index, sample) in (key..).zip(start) {
        let both = [&mut clip.stream, &mut fresh].map(|stream| told(&stream.read(sample).unwrap()));
        assert_eq!(both[0], both[1], "{name} {index}");
    }
}

/// A picture that refers to one that was not decoded comes out of the card wrong, and nothing says so.
#[test]
fn after_a_cut_sample_nothing_is_decoded_before_the_next_keyframe() {
    let names = ["av1-hidden", "av1-ids", "av1-tiles", "h264-slices", "hevc-slices"];
    let names = names.into_iter().chain(["h264-b", "h264-open", "hevc-b", "hevc-open"]);
    for (name, mut clip) in clips().into_iter().chain(names.map(foreign)) {
        for lost in 0..4 {
            clip.stream = Stream::of(&clip.config).unwrap();
            for sample in &clip.samples[..lost] {
                clip.stream.read(sample).unwrap();
            }
            let whole = &clip.samples[lost];
            if whole.is_empty() {
                continue;
            }
            let cut = clip.stream.read(&whole[..whole.len() - 1]);
            assert!(cut.is_err(), "{name} {lost}: without its last byte");
            waits_for_the_next_keyframe(name, &mut clip, lost + 1);
        }
    }
}

/// The numbers and order hints in AV1's headers say which frame a slot has to hold: one whose sample
/// never came is missed at the first frame that refers to its slot.
#[test]
fn a_frame_that_never_came_is_missed_where_the_headers_tell() {
    for (name, lost) in [("av1-ids", 1), ("av1-ids", 5), ("av1-hidden", 1)] {
        let (_, mut clip) = foreign(name);
        for sample in &clip.samples[..lost] {
            clip.stream.read(sample).unwrap();
        }
        waits_for_the_next_keyframe(name, &mut clip, lost + 1);
    }
}

#[test]
fn a_sample_with_no_picture_or_two_is_an_error() {
    for (name, mut clip) in clips().into_iter().chain([foreign("av1-hidden")]) {
        assert!(clip.stream.read(&[]).is_err(), "{name}: none");
        clip.stream.flush();
        let two = [&clip.samples[0][..], &clip.samples[1][..]].concat();
        assert!(clip.stream.read(&two).is_err(), "{name}: two");
    }
}

/// A frame header alone, whose tiles do not come.
#[test]
fn a_frame_without_its_tiles_is_an_error() {
    let (_, mut clip) = foreign("av1-tiles");
    let mut sample = clip.samples[0].clone();
    let at = obus(&sample).map(Result::unwrap).find(|obu| obu.kind == OBU_FRAME);
    let at = at.unwrap().header.as_ptr().addr() - sample.as_ptr().addr();
    // OBU_FRAME (6) becomes OBU_FRAME_HEADER (3).
    sample[at] = sample[at] & !0x78 | 3 << 3;
    assert!(clip.stream.read(&sample).is_err());
}

/// The slices of a picture belong together: the card would decode another one's into it.
#[test]
fn a_slice_of_another_picture_or_place_is_an_error() {
    for name in ["h264-slices", "hevc-slices"] {
        let (_, mut clip) = foreign(name);
        let units = |sample: &[u8]| -> Vec<Vec<u8>> {
            // Each with its length; the slices of these clips are their samples' last units.
            let with_length =
                |nal: &[u8]| [&u32::try_from(nal.len()).unwrap().to_be_bytes()[..], nal].concat();
            sample_units(sample).map(|nal| with_length(nal.unwrap())).collect()
        };
        let [own, next] = [1, 2].map(|index| units(&clip.samples[index]));
        let last = own.len() - 1;
        let other = [&own[..last], &next[last..]].concat();
        let twice = [&own[..], &own[last..]].concat();
        let mut swapped = own.clone();
        swapped.swap(last - 1, last);
        let mut takes = |units: &[Vec<u8>]| {
            clip.stream.flush();
            clip.stream.read(&clip.samples[0]).unwrap();
            clip.stream.read(&units.concat()).is_ok()
        };
        let found = [&own, &other, &twice, &swapped].map(|units| takes(units));
        assert_eq!(found, [true, false, false, false], "{name}");
    }
}
