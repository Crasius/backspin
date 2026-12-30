//! Reads a test's stream back on the GPU that encoded it: `bsp_decode`'s [`Decoder`] on
//! the test's adapter, as the engine's end-to-end read-back does, every frame copied down to
//! system memory. No decoder on the CPU, not even in a test: a stream the adapter's decoder
//! refuses fails the test, and nothing stands in for it.

use bsp_decode::{Decoder, EVERY, Gpu, Output};
use bsp_gpu::AdapterChoice;
use bsp_media::codec::sample_of;
use bsp_media::{Frame, Plane, VideoConfig};
use bsp_model::clip::VideoCodec;

/// Frames NVDEC's pool holds at once: each frame is copied down before the next sample goes in.
const POOL: usize = 4;

/// Decodes `packets`, one session's packets in decode order under its `header`, on the adapter
/// `luid` and hands every frame to `each` with its index in the stream. Every frame has the size
/// the header names, and every packet gives one frame.
pub fn frames<'a>(
    luid: u64,
    codec: VideoCodec,
    header: &[u8],
    packets: impl ExactSizeIterator<Item = &'a [u8]>,
    mut each: impl FnMut(usize, &Frame),
) {
    let config = VideoConfig::from_encoder(codec, header).expect("the session's header");
    let info = config.info();
    let size = (
        usize::try_from(info.width).expect("width"),
        usize::try_from(info.height).expect("height"),
    );
    let gpu = Gpu::of(AdapterChoice::Luid(luid)).expect("the encoding adapter has a decoder");
    let mut decoder =
        Decoder::open(&gpu, &config, POOL).expect("the GPU's decoder takes the stream");
    decoder.prime().expect("prime the decoder");
    let expected = packets.len();
    let mut count = 0_usize;
    let mut take = |output: Output| {
        let frame = output.into_host().expect("the frame in system memory").expect("wanted");
        assert_eq!((frame.width(), frame.height()), size, "{codec:?}: the frame's size");
        each(usize::try_from(frame.pts()).expect("an index"), &frame);
        count += 1;
    };
    let (mut scratch, mut sample) = (Vec::new(), Vec::new());
    for (index, packet) in packets.enumerate() {
        sample.clear();
        sample.extend_from_slice(sample_of(codec, packet, &mut scratch));
        let pts = i64::try_from(index).expect("an index");
        decoder.send(&mut sample, pts, EVERY).expect("the decoder takes the sample");
        while let Some(output) = decoder.receive(EVERY).expect("receive") {
            take(output);
        }
    }
    while let Some(output) = decoder.drain(EVERY).expect("drain") {
        take(output);
    }
    assert_eq!(count, expected, "{codec:?}: the GPU decoded every packet");
}

/// The luma planes of `wanted` (ascending frame indices) of the stream, as a player shows them.
pub fn luma<'a>(
    luid: u64,
    codec: VideoCodec,
    header: &[u8],
    packets: impl ExactSizeIterator<Item = &'a [u8]>,
    wanted: &[usize],
) -> Vec<Vec<u8>> {
    let mut planes = Vec::with_capacity(wanted.len());
    frames(luid, codec, header, packets, |index, frame| {
        if wanted.contains(&index) {
            planes.push(frame.plane(Plane::Y).expect("a luma plane").data.to_vec());
        }
    });
    assert_eq!(planes.len(), wanted.len(), "{codec:?}: the frames {wanted:?}");
    planes
}
