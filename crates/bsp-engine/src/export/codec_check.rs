//! Whether a codec works on this graphics card, tried instead of asked: a driver can claim a codec
//! and then fail to encode it. A few frames of a test picture go through the encoder and the
//! decoder the exports use, and must come back as they were.
//!
//! The picture is four flat quarters whose brightness moves from frame to frame, so a black, a
//! green or a stuck recording is told apart from a good one (`is_same`). What the card is asked
//! for is ordinary (1080p at 60 fps, 8-bit 4:2:0): a codec that fails this records no game.

use std::path::Path;

use bsp_decode::{DecodeError, Decoder, EVERY, Gpu, Output};
use bsp_gpu::AdapterChoice;
use bsp_media::VideoConfig;
use bsp_model::clip::VideoCodec;
use bsp_model::settings::{GpuChoice, RateControl};
use bsp_model::time::Clock;
use bsp_model::units::{Bitrate, FrameRate};

use super::ExportError;
use super::encode::{Stage, Stream};
use super::picture::blend::Nv12;
use super::spool::{Spool, SpoolReader};

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;
/// A quarter of a second: past every encoder's and decoder's queue.
const FRAMES: usize = 15;
/// How many frames the decoder holds at once (as `super::frames`).
const IN_FLIGHT: usize = 4;
/// How far a flat quarter's brightness may come back off, in code values of 255. Ours: at this
/// bitrate an encoder leaves flat areas within one or two; the frames differ by [`STEP`].
const TOLERANCE: u8 = 5;
/// How far a quarter's brightness moves from one frame to the next.
const STEP: usize = 11;

/// What failed.
#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    /// The encoder did not take the frames; [`ExportError::NoCodec`] when the card has no such
    /// codec, which is no fault.
    #[error("recording: {0}")]
    Recording(ExportError),
    #[error("playing back: {0}")]
    Playback(ExportError),
    /// The decoder gave another picture than the one recorded, or too few of them.
    #[error("frame {0} came back as another picture")]
    Picture(usize),
}

/// Records the test picture in `codec` on `adapter` and plays it back (module doc). The frames
/// wait in a temp file in `folder`, gone when this returns.
pub fn run(
    codec: VideoCodec,
    adapter: Option<&GpuChoice>,
    folder: &Path,
    clock: &dyn Clock,
) -> Result<(), CheckError> {
    let (config, recorded) =
        record(codec, adapter, folder, clock).map_err(CheckError::Recording)?;
    play(&config, recorded, adapter)
}

fn record(
    codec: VideoCodec,
    adapter: Option<&GpuChoice>,
    folder: &Path,
    clock: &dyn Clock,
) -> Result<(VideoConfig, SpoolReader), ExportError> {
    let stream = Stream {
        codec,
        width: WIDTH,
        height: HEIGHT,
        frame_rate: FrameRate::fps(60),
        rate: RateControl::Bitrate(Bitrate::from_mbps(20)),
    };
    let mut stage = Stage::open(stream, adapter)?;
    let config = VideoConfig::from_encoder(codec, &stage.sequence_header()?)?;
    let file = folder.join(format!("codec-check-{}", std::process::id()));
    let mut spool = Spool::create(&file, codec, FRAMES).map_err(ExportError::Write)?;
    let mut picture = Nv12::new(WIDTH as usize, HEIGHT as usize, false);
    for frame in 0..FRAMES {
        paint(&mut picture, frame);
        stage.encode(&picture, &mut spool, clock)?;
    }
    stage.finish(&mut spool)?;
    Ok((config, spool.finish().map_err(ExportError::Write)?))
}

fn play(
    config: &VideoConfig,
    mut recorded: SpoolReader,
    adapter: Option<&GpuChoice>,
) -> Result<(), CheckError> {
    let failed = |error: DecodeError| CheckError::Playback(error.into());
    let gpu = Gpu::of(AdapterChoice::of_setting(adapter)).map_err(failed)?;
    let mut decoder = Decoder::open(&gpu, config, IN_FLIGHT).map_err(failed)?;
    decoder.prime().map_err(failed)?;
    let mut picture = Nv12::new(WIDTH as usize, HEIGHT as usize, false);
    let mut next = 0;
    let mut check = |output: Output| {
        let Some(frame) = output.into_host().map_err(failed)? else { return Ok(()) };
        picture.fill(&frame).map_err(CheckError::Playback)?;
        let is_good = usize::try_from(frame.pts()) == Ok(next) && is_same(&picture, next);
        if !is_good {
            return Err(CheckError::Picture(next));
        }
        next += 1;
        Ok(())
    };
    for index in 0..recorded.samples().len() {
        let sample = recorded.read(index).map_err(ExportError::Write);
        let mut sample = sample.map_err(CheckError::Playback)?.to_vec();
        decoder
            .send(&mut sample, i64::try_from(index).unwrap_or(i64::MAX), EVERY)
            .map_err(failed)?;
        while let Some(output) = decoder.receive(EVERY).map_err(failed)? {
            check(output)?;
        }
    }
    while let Some(output) = decoder.drain(EVERY).map_err(failed)? {
        check(output)?;
    }
    if next == FRAMES { Ok(()) } else { Err(CheckError::Picture(next)) }
}

/// The brightness of `quarter` (top left, top right, bottom left, bottom right) in `frame`,
/// inside the limited range.
fn brightness(frame: usize, quarter: usize) -> u8 {
    u8::try_from(30 + (quarter * 45 + frame * STEP) % 190).unwrap_or(u8::MAX)
}

/// Paints test picture `frame` (module doc).
fn paint(picture: &mut Nv12, frame: usize) {
    let (width, height) = (picture.width(), picture.height());
    let (luma, _) = picture.planes_mut();
    for (y, row) in luma.chunks_exact_mut(width).enumerate() {
        let below = usize::from(y >= height / 2) * 2;
        let (left, right) = row.split_at_mut(width / 2);
        left.fill(brightness(frame, below));
        right.fill(brightness(frame, below + 1));
    }
}

/// Whether `picture` is test picture `frame`, read in the middle of each quarter.
fn is_same(picture: &Nv12, frame: usize) -> bool {
    let (width, height) = (picture.width(), picture.height());
    (0..4).all(|quarter| {
        let x = width / 4 + quarter % 2 * (width / 2);
        let y = height / 4 + quarter / 2 * (height / 2);
        let value = picture.luma().get(y * width + x);
        value.is_some_and(|value| value.abs_diff(brightness(frame, quarter)) <= TOLERANCE)
    })
}

#[cfg(test)]
mod tests {
    use bsp_media::test_support::TempDir;
    use bsp_model::time::{ManualClock, Timestamp, WallTime};

    use super::*;

    #[test]
    fn a_black_a_stuck_and_a_bright_picture_are_not_the_recorded_one() {
        let mut picture = Nv12::new(64, 32, false);
        for frame in 0..FRAMES {
            assert!(!is_same(&picture, frame), "what stood there before, at {frame}");
            paint(&mut picture, frame);
            assert!(is_same(&picture, frame), "itself, at {frame}");
        }
        picture.planes_mut().0.fill(235);
        assert!((0..FRAMES).all(|frame| !is_same(&picture, frame)), "white");
    }

    #[test]
    #[ignore = "gpu: a D3D11 device on the high-performance adapter, its hardware encoder and \
                decoder"]
    fn every_codec_the_card_offers_records_and_plays_back() {
        let dir = TempDir::new("codec-check");
        let clock = ManualClock::new(Timestamp::default(), WallTime::default());
        let mut worked = 0;
        for codec in [VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264] {
            match run(codec, None, dir.path(), &clock) {
                Ok(()) => worked += 1,
                Err(CheckError::Recording(ExportError::NoCodec(_))) => {}
                Err(error) => panic!("{}: {error}", codec.label()),
            }
        }
        assert!(worked > 0, "this card records something");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "nothing stays behind");
    }
}
