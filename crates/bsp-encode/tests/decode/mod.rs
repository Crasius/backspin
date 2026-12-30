//! Reads a test's stream back on the GPU that encoded it: `bsp_decode`'s [`Decoder`] on
//! the test's adapter, as the engine's end-to-end read-back does, every frame copied down to
//! system memory. No decoder on the CPU, not even in a test: a stream the adapter's decoder
//! refuses fails the test, and nothing stands in for it.

use bsp_decode::{Decoder, Gpu, Room};
use bsp_gpu::AdapterChoice;
use bsp_media::codec::{Units, sample_of};
use bsp_media::{Frame, FrameData, Plane, VideoConfig};
use bsp_model::clip::VideoCodec;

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
    let gpu = Gpu::of(AdapterChoice::Luid(luid)).expect("the adapter that encodes");
    // Each picture is copied down before the next one is decoded.
    let room = Room { held: 1, is_reordered: false };
    let mut decoder =
        Decoder::open(&gpu, &config, room).expect("the GPU's decoder takes the stream");
    decoder.prime().expect("prime the decoder");
    let mut units = Units::default();
    for (index, packet) in packets.enumerate() {
        let sample = FrameData::of(index, sample_of(codec, packet, &mut units).to_vec());
        let frame = decoder.send(&sample, true).expect("the decoder takes the sample");
        let frame = frame.expect("its picture").into_host().expect("it in system memory");
        assert_eq!((frame.width(), frame.height()), size, "{codec:?}: the frame's size");
        each(index, &frame);
    }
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
