//! The three streams on bsp-media's fixtures and the clips of other encoders
//! (`tests/fixtures/README.md`), without a card: which picture goes into which slot, and that a sample
//! that is damaged, cut or missing ends in an error until the next keyframe. That the parameters are
//! right shows on a card alone (`tests/decode`, frame hashes).

use std::path::Path;

use bsp_media::codec::av1::frame::FrameHeaders;
use bsp_media::codec::av1::{
    Chroma, ColorDescription, OBU_FRAME, OBU_FRAME_HEADER, OBU_REDUNDANT_FRAME_HEADER,
    OBU_SEQUENCE_HEADER, OBU_TILE_GROUP, Sequence, obus,
};
use bsp_media::codec::bits::{Bits, rbsp};
use bsp_media::codec::nal::{annex_b_units, h264, hevc, sample_units};
use bsp_media::test_support::{TempDir, write_clip, write_full_chroma_clip, write_nal_clip};
use bsp_media::{FrameData, Mp4File, PictureInfo, VideoConfig};
use bsp_model::clip::VideoCodec;

use super::{Parameters, Picture, Slice, Step, Stream, StreamError};
use crate::error::Refusal;
use crate::platform::d3d11::dxva::bytes;

/// A clip's stream and what its frames need.
struct Clip {
    config: VideoConfig,
    is_reordered: bool,
    stream: Stream,
    frames: Vec<FrameData>,
    /// Each keyframe's sample alone, for a stream that starts there; `None` for other frames.
    starts: Vec<Option<FrameData>>,
}

impl Clip {
    /// Its stream as after the open.
    fn anew(&self) -> Stream {
        Stream::of(&self.config, self.is_reordered).unwrap()
    }

    /// Where it has its last keyframe.
    fn last_start(&self) -> usize {
        self.starts.iter().rposition(Option::is_some).unwrap()
    }
}

/// `data` with its bytes changed; what is cut off is missing from its last samples.
fn changed(data: &FrameData, change: impl FnOnce(&mut Vec<u8>)) -> FrameData {
    let mut bytes = data.bytes().to_vec();
    change(&mut bytes);
    let own = |(own, frame): (std::ops::Range<usize>, usize)| {
        (frame, bytes[own.start.min(bytes.len())..own.end.min(bytes.len())].to_vec())
    };
    FrameData::with(data.frame(), &data.samples().map(own).collect::<Vec<_>>())
}

fn open(path: &Path) -> Clip {
    let file = Mp4File::open(path).unwrap();
    let track = file.video_track().unwrap();
    let own = file.track(track).unwrap();
    let config = own.spec.as_video().unwrap().config.clone();
    let frame = |index| {
        let mut data = FrameData::default();
        file.read_frame(track, index, &mut data).unwrap();
        data
    };
    let start = |index: usize| {
        let mut data = FrameData::default();
        file.read_start(track, index, &mut data).unwrap();
        own.samples[index].keyframe.then_some(data)
    };
    let frames = (0..own.samples.len()).map(frame).collect();
    let starts = (0..own.samples.len()).map(start).collect();
    let is_reordered = own.is_reordered();
    let stream = Stream::of(&config, is_reordered).unwrap();
    Clip { config, is_reordered, stream, frames, starts }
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
        for (index, data) in clip.frames.iter().enumerate() {
            let steps = clip.stream.read(data).unwrap_or_else(|e| panic!("{name} {index}: {e:?}"));
            let (decoded, shown) = slots(&steps);
            assert_eq!(decoded.last().copied(), shown, "{name} {index}");
            assert!(decoded.iter().all(|slot| *slot < clip.stream.slots()), "{name} {index}");
            let [Step::Decode(picture), Step::Show(_)] = &steps[..] else {
                panic!("{name} {index}: one picture and its show");
            };
            let ends = picture.slices.iter().flat_map(|slice| [slice.bytes.start, slice.bytes.end]);
            let ends: Vec<usize> = ends.collect();
            assert!(!ends.is_empty() && ends.is_sorted(), "{name} {index}: {ends:?}");
            assert_eq!(ends.last(), Some(&data.bytes().len()), "{name} {index}: up to its end");
        }
    }
}

#[test]
fn a_flush_starts_again_at_a_keyframe_and_nowhere_else() {
    for (name, mut clip) in clips() {
        for data in &clip.frames[..8] {
            clip.stream.read(data).unwrap();
        }
        clip.stream.flush();
        assert!(clip.stream.read(&clip.frames[8]).is_err(), "{name}: without its references");
        clip.stream.flush();
        for data in &clip.frames[clip.last_start()..] {
            clip.stream.read(data).unwrap();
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
        for (index, data) in clip.frames.iter().enumerate() {
            for step in clip.stream.read(data).unwrap() {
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
        let key = clip.last_start();
        let is_empty = |data: &FrameData| data.bytes().is_empty();
        assert!(is_empty(&clip.frames[key]), "{name}: it came along with the first that leads it");
        let start = clip.starts[key].clone().unwrap();
        clip.stream.read(&start).unwrap();
        for data in &clip.frames[key + 1..] {
            clip.stream.read(data).unwrap();
        }
        clip.stream.flush();
        clip.stream.read(&start).unwrap();
        let leads = clip.frames[..key].iter().rposition(|data| !is_empty(data)).unwrap();
        assert!(clip.stream.read(&clip.frames[leads]).is_err(), "{name}");
        clip.stream.flush();
        assert!(clip.stream.read(&clip.frames[key - 2]).is_err(), "{name}: both at once");
    }
}

/// The clips lie on the user's disk: a damaged byte anywhere in a header may fail the sample, never
/// the process, which aborts on a panic.
#[test]
fn damaged_and_cut_samples_are_errors_never_panics() {
    for (name, mut clip) in clips().into_iter().chain(["h264-b", "hevc-b"].map(foreign)) {
        for (index, data) in clip.frames.iter().enumerate().take(4) {
            let length = data.bytes().len();
            if length == 0 {
                continue;
            }
            // Every bit of the headers, then bytes all over the samples.
            let bits = (0..length.min(96) * 8).map(|bit| (bit / 8, 1_u8 << (bit % 8)));
            let spread = (0..400).map(|n| (n * 7919 % length, 0xff));
            for (at, mask) in bits.chain(spread) {
                clip.stream.flush();
                for before in &clip.frames[..index] {
                    clip.stream.read(before).unwrap();
                }
                drop(clip.stream.read(&changed(data, |bytes| bytes[at] ^= mask)));
                // What the damage left behind does not break the next one either.
                drop(clip.stream.read(&clip.frames[index + 1]));
            }
            for cut in 0..length.min(200) {
                clip.stream.flush();
                for before in &clip.frames[..index] {
                    clip.stream.read(before).unwrap();
                }
                let cut_off = changed(data, |bytes| bytes.truncate(cut));
                assert!(clip.stream.read(&cut_off).is_err(), "{name} {index}: {cut} bytes");
            }
        }
    }
}

/// Nothing of `clip` reads from sample `from` to its next keyframe, and from there on the card is told
/// what a new stream tells it.
fn waits_for_the_next_keyframe(name: &str, clip: &mut Clip, from: usize) {
    let key = from + clip.starts[from..].iter().position(Option::is_some).unwrap();
    for index in from..key {
        let read = clip.stream.read(&clip.frames[index]);
        assert!(read.is_err(), "{name} {index}: refers to what is not there");
    }
    let mut fresh = clip.anew();
    let start = clip.starts[key].iter().chain(&clip.frames[key + 1..]);
    for (index, data) in (key..).zip(start) {
        let both = [&mut clip.stream, &mut fresh].map(|stream| told(&stream.read(data).unwrap()));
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
            clip.stream = clip.anew();
            for data in &clip.frames[..lost] {
                clip.stream.read(data).unwrap();
            }
            let whole = &clip.frames[lost];
            if whole.bytes().is_empty() {
                continue;
            }
            let cut = changed(whole, |bytes| bytes.truncate(bytes.len() - 1));
            assert!(clip.stream.read(&cut).is_err(), "{name} {lost}: without its last byte");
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
        for data in &clip.frames[..lost] {
            clip.stream.read(data).unwrap();
        }
        waits_for_the_next_keyframe(name, &mut clip, lost + 1);
    }
}

#[test]
fn a_sample_with_no_picture_or_two_is_an_error() {
    for (name, mut clip) in clips().into_iter().chain([foreign("av1-hidden")]) {
        for none in [FrameData::with(0, &[]), FrameData::of(0, Vec::new())] {
            assert!(clip.stream.read(&none).is_err(), "{name}: none");
        }
        let two = [clip.frames[0].bytes(), clip.frames[1].bytes()].concat();
        assert!(clip.stream.read(&FrameData::of(0, two)).is_err(), "{name}: two");
    }
}

/// A frame header alone, whose tiles do not come or come behind another header.
#[test]
fn a_frame_header_without_its_own_tiles_is_an_error() {
    let (_, mut clip) = foreign("av1-tiles");
    let headers = |kinds: &[u8]| FrameData::of(0, with_headers(clip.frames[0].bytes(), kinds));
    let mut takes = |data: &FrameData| {
        clip.stream.flush();
        clip.stream.read(data).is_ok()
    };
    assert!(takes(&headers(&[OBU_FRAME_HEADER, OBU_TILE_GROUP])));
    assert!(!takes(&headers(&[OBU_FRAME_HEADER])));
    // A second header while the first one's tiles are missing: only the kind that says it is a copy.
    assert!(takes(&headers(&[OBU_FRAME_HEADER, OBU_REDUNDANT_FRAME_HEADER, OBU_TILE_GROUP])));
    assert!(!takes(&headers(&[OBU_FRAME_HEADER, OBU_FRAME_HEADER, OBU_TILE_GROUP])));
}

/// `sample` with its frame taken apart into OBUs of `kinds`: each header is the frame's, a tile group has
/// all its tiles.
fn with_headers(sample: &[u8], kinds: &[u8]) -> Vec<u8> {
    let find = |kind| obus(sample).map(Result::unwrap).find(|obu| obu.kind == kind).unwrap();
    let (sequence, frame) = (find(OBU_SEQUENCE_HEADER), find(OBU_FRAME));
    let mut headers = FrameHeaders::new(Sequence::read(sequence.payload).unwrap());
    let (_, bits) = headers.read(frame.payload, frame.layer()).unwrap();
    let (header, tiles) = frame.payload.split_at(bits.div_ceil(8));
    let mut whole = sequence.raw.to_vec();
    for kind in kinds {
        let payload = if *kind == OBU_TILE_GROUP { tiles } else { header };
        // The type, that a size follows, and the size in seven bits a byte.
        whole.push(kind << 3 | 2);
        let mut size = payload.len();
        while size > 0x7f {
            whole.push(u8::try_from(size & 0x7f).unwrap() | 0x80);
            size >>= 7;
        }
        whole.push(u8::try_from(size).unwrap());
        whole.extend_from_slice(payload);
    }
    whole
}

/// The slices of a picture belong together: the card would decode another one's into it.
#[test]
fn a_slice_of_another_picture_or_place_is_an_error() {
    for name in ["h264-slices", "hevc-slices"] {
        let (_, mut clip) = foreign(name);
        // The slices of these clips are their samples' last units.
        let units = |data: &FrameData| -> Vec<Vec<u8>> {
            sample_units(data.bytes()).map(|nal| with_length(nal.unwrap())).collect()
        };
        let [own, next] = [1, 2].map(|index| units(&clip.frames[index]));
        let last = own.len() - 1;
        let other = [&own[..last], &next[last..]].concat();
        let twice = [&own[..], &own[last..]].concat();
        let mut swapped = own.clone();
        swapped.swap(last - 1, last);
        let mut takes = |units: &[Vec<u8>]| {
            clip.stream.flush();
            clip.stream.read(&clip.frames[0]).unwrap();
            clip.stream.read(&FrameData::of(1, units.concat())).is_ok()
        };
        let found = [&own, &other, &twice, &swapped].map(|units| takes(units));
        assert_eq!(found, [true, false, false, false], "{name}");
    }
}

/// `nal` behind its length, as a sample holds it.
fn with_length(nal: &[u8]) -> Vec<u8> {
    [&u32::try_from(nal.len()).unwrap().to_be_bytes()[..], nal].concat()
}

/// `nal`, whose own header has `header` bytes, with the number that stands behind what `before` reads as
/// `number`.
fn renumbered(nal: &[u8], header: usize, before: impl Fn(&mut Bits<'_>), number: u32) -> Vec<u8> {
    let (own, payload) = nal.split_at(header);
    let payload = rbsp(payload);
    let mut read = Bits::new(&payload);
    before(&mut read);
    let from = read.position();
    read.ue().unwrap();
    let to = read.position();
    let bit = |at: usize| payload[at / 8] >> (7 - at % 8) & 1 == 1;
    // An `ue(v)`: as many zeros as the number and one has bits behind its first.
    let coded = number + 1;
    let length = 32 - coded.leading_zeros();
    let new =
        (0..length - 1).map(|_| false).chain((0..length).rev().map(|at| coded >> at & 1 == 1));
    let bits: Vec<bool> =
        (0..from).map(bit).chain(new).chain((to..payload.len() * 8).map(bit)).collect();
    let mut nal = own.to_vec();
    for byte in bits.chunks(8) {
        let byte = (0..8).fold(0, |all, at| all << 1 | u8::from(byte.get(at) == Some(&true)));
        // Two zeros and a byte up to three get a three between them.
        if nal.ends_with(&[0, 0]) && nal.len() > header + 1 && byte < 4 {
            nal.push(3);
        }
        nal.push(byte);
    }
    nal
}

/// Every slice of a picture names the same parameter set, also when another one says the same.
#[test]
fn a_slice_with_another_parameter_set_is_of_another_picture() {
    // The bytes of a NAL unit's header, the kind of the set, and what stands before the set's number in
    // a slice that is no keyframe's.
    let clips: [(_, _, _, fn(&mut Bits<'_>)); 2] = [
        ("h264-slices", 1, 8, |bits| {
            bits.ue().unwrap();
            bits.ue().unwrap();
        }),
        ("hevc-slices", 2, 34, |bits| {
            bits.flag().unwrap();
        }),
    ];
    for (name, header, set, before) in clips {
        let (_, mut clip) = foreign(name);
        let kind = |nal: &[u8]| if header == 1 { nal[0] & 0x1f } else { nal[0] >> 1 & 0x3f };
        let sets = clip.config.decoder_header().to_vec();
        let own = annex_b_units(&sets).find(|nal| kind(nal) == set).unwrap();
        let second = with_length(&renumbered(own, header, |_| {}, 1));
        let slices: Vec<Vec<u8>> =
            sample_units(clip.frames[1].bytes()).map(|nal| nal.unwrap().to_vec()).collect();
        let named = |slice: &Vec<u8>| with_length(&renumbered(slice, header, before, 1));
        let last = slices.len() - 1;
        let all = [second.clone(), slices.iter().map(named).collect::<Vec<_>>().concat()].concat();
        let first: Vec<u8> = slices[..last].iter().flat_map(|slice| with_length(slice)).collect();
        let one = [second, first, named(&slices[last])].concat();
        let takes = [all, one].map(|sample| {
            clip.stream = clip.anew();
            clip.stream.read(&clip.frames[0]).unwrap();
            clip.stream.read(&FrameData::of(1, sample)).is_ok()
        });
        assert_eq!(takes, [true, false], "{name}: all slices name it, and one does");
    }
}

/// Two IDR pictures may follow each other with nothing else to tell them apart than their number.
#[test]
fn a_slice_of_the_next_idr_picture_is_of_another_picture() {
    let (_, mut clip) = foreign("h264-slices");
    let sets = clip.config.decoder_header().to_vec();
    let own = annex_b_units(&sets).find(|nal| nal[0] & 0x1f == 7).unwrap();
    let frame_num = u32::from(h264::sps(own).unwrap().log2_max_frame_num);
    let before = |bits: &mut Bits<'_>| {
        for _ in 0..3 {
            bits.ue().unwrap();
        }
        bits.bits(frame_num).unwrap();
    };
    let key = &clip.frames[0];
    let units: Vec<&[u8]> = sample_units(key.bytes()).map(Result::unwrap).collect();
    let last = units.len() - 1;
    let sample = |number| {
        let first = units[..last].iter().flat_map(|nal| with_length(nal));
        first.chain(with_length(&renumbered(units[last], 1, before, number))).collect::<Vec<u8>>()
    };
    let takes = [0, 7].map(|number| {
        clip.stream.flush();
        clip.stream.read(&FrameData::of(0, sample(number))).is_ok()
    });
    assert_eq!(takes, [true, false]);
}

/// The pictures that lead an open group's keyframe were left out, so references may be missing right behind
/// it; what is missing after the first picture that shows behind it was lost.
#[test]
fn a_reference_that_was_lost_after_an_open_start_is_missed() {
    let (_, mut clip) = foreign("h264-open");
    let key = clip.last_start();
    let start = clip.starts[key].clone().unwrap();
    // The first sample for these frames is the reference that shows behind them.
    let without_the_reference = |data: &FrameData| {
        let samples = data.samples().skip(1).map(|(own, at)| (at, data.bytes()[own].to_vec()));
        let samples: Vec<_> = samples.collect();
        assert!(!samples.is_empty(), "a frame of its own is left");
        FrameData::with(data.frame(), &samples)
    };
    let ahead: Vec<usize> =
        (key + 1..clip.frames.len()).filter(|at| clip.frames[*at].samples().count() > 1).collect();
    clip.stream.read(&start).unwrap();
    assert!(clip.stream.read(&without_the_reference(&clip.frames[ahead[0]])).is_ok(), "left out");
    clip.stream.flush();
    clip.stream.read(&start).unwrap();
    for data in &clip.frames[key + 1..ahead[1]] {
        clip.stream.read(data).unwrap();
    }
    assert!(clip.stream.read(&without_the_reference(&clip.frames[ahead[1]])).is_err(), "lost");
}

/// Whoever shows the pictures reads what their codes mean once, where the clip opens.
#[test]
fn other_colours_on_the_way_are_refused_and_the_same_said_again_are_not() {
    /// What a stream's header says, its colours last.
    type Said = ((u32, u32, u8, Chroma), (Option<ColorDescription>, bool));
    type Reads = Box<dyn Fn(&[u8]) -> Option<Said>>;
    let av1 = |raw: &[u8]| -> Option<Said> {
        let obu = obus(raw).next()?.ok().filter(|obu| obu.raw.len() == raw.len())?;
        let info = Sequence::read(obu.payload).ok()?.info;
        let shape = (info.max_width, info.max_height, info.bit_depth, info.chroma);
        (obu.kind == OBU_SEQUENCE_HEADER).then_some((shape, (info.color, info.full_range)))
    };
    let of_nal = |info: PictureInfo| {
        ((info.width, info.height, info.bit_depth, info.chroma), (info.color, info.full_range))
    };
    for (name, mut clip) in clips() {
        let start = clip.starts[0].as_ref().unwrap().bytes().to_vec();
        let sets = clip.config.decoder_header().to_vec();
        let (header, reads): (Vec<u8>, Reads) = match name {
            "av1" => {
                let own = obus(&start).map(Result::unwrap).find(|o| o.kind == OBU_SEQUENCE_HEADER);
                (own.unwrap().raw.to_vec(), Box::new(av1))
            }
            "h264" => {
                let own = annex_b_units(&sets).find(|nal| nal[0] & 0x1f == 7).unwrap();
                (own.to_vec(), Box::new(move |nal| Some(of_nal(h264::sps(nal).ok()?.info))))
            }
            _ => {
                let own = annex_b_units(&sets).find(|nal| nal[0] >> 1 & 0x3f == 33).unwrap();
                (own.to_vec(), Box::new(move |nal| Some(of_nal(hevc::sps(nal).ok()?.info))))
            }
        };
        let (shape, (color, is_full)) = reads(&header).unwrap();
        let color = color.expect("the recorder names its colours");
        // One bit of the header each.
        let flipped = |wanted: Said| {
            (0..header.len() * 8)
                .map(|bit| {
                    let mut new = header.clone();
                    new[bit / 8] ^= 1 << (bit % 8);
                    new
                })
                .find(|new| reads(new) == Some(wanted))
                .expect("a header that says so")
        };
        let same = |matrix, is_full| (shape, (Some(ColorDescription { matrix, ..color }), is_full));
        let range = flipped(same(color.matrix, !is_full));
        let matrix = flipped(same(color.matrix ^ 4, is_full));
        let mut read = |header: &[u8]| {
            let header = if name == "av1" { header.to_vec() } else { with_length(header) };
            clip.stream = clip.anew();
            clip.stream.read(&FrameData::of(0, [&header[..], &start].concat())).map(|_| ())
        };
        assert!(read(&header).is_ok(), "{name}: once more what it said");
        for (other, what) in [(range, "range"), (matrix, "matrix")] {
            let refused = read(&other);
            let is_changes = matches!(refused, Err(StreamError::Refused(Refusal::Changes)));
            assert!(is_changes, "{name}, {what}: {refused:?}");
        }
    }
}
