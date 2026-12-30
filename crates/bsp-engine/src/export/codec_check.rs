//! Whether a codec works on this graphics card, tried instead of asked: a driver can claim a codec
//! and then fail to encode it. A few frames of a test picture go through the encoder and the
//! decoder the exports use, and must come back as they were.
//!
//! The picture is four flat quarters whose brightness moves from frame to frame, so a black, a
//! green or a stuck recording is told apart from a good one (`is_same`). What the card is asked
//! for is ordinary (1080p at 60 fps, 8-bit 4:2:0): a codec that fails this records no game.

use std::path::Path;

use bsp_decode::{DecodeError, Decoder, EVERY, Gpu, Output};
use bsp_gpu::{AdapterChoice, ColourRange, Composer, Composition, GpuDevice, Layer};
use bsp_media::{Frame, Plane, VideoConfig};
use bsp_model::clip::VideoCodec;
use bsp_model::settings::{GpuChoice, RateControl};
use bsp_model::time::Clock;
use bsp_model::units::{Bitrate, FrameRate, FrameSize};

use super::pass::card::Card;
use super::pass::encode::{Stage, Stream};
use super::spool::{Spool, SpoolReader};
use super::{Control, ExportError};

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;
/// A quarter of a second: past every encoder's and decoder's queue.
const FRAMES: usize = 15;
/// How many frames the decoder holds at once (as `super::pass`).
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
    Control::new().on_the_card(&mut None::<()>, |turn, _| {
        let card = Card::take(adapter, turn)?;
        let mut stage = Stage::open(stream, card.device())?;
        let config = VideoConfig::from_encoder(codec, &stage.sequence_header()?)?;
        let file = folder.join(format!("codec-check-{}", std::process::id()));
        let mut spool = Spool::create(&file, codec, FRAMES).map_err(ExportError::Write)?;
        let size = FrameSize::new(WIDTH, HEIGHT);
        let whole = Composition::whole(size, size, ColourRange::Limited);
        let mut composer = Composer::new(card.device(), whole)?;
        for frame in 0..FRAMES {
            paint(card.device(), &mut composer, frame)?;
            stage.encode(
                |device, target| composer.compose(device, None, None, target),
                &mut spool,
                (clock, turn),
            )?;
        }
        stage.finish(&mut spool)?;
        Ok((config, spool.finish().map_err(ExportError::Write)?))
    })
}

fn play(
    config: &VideoConfig,
    mut recorded: SpoolReader,
    adapter: Option<&GpuChoice>,
) -> Result<(), CheckError> {
    let failed = |error: DecodeError| CheckError::Playback(error.into());
    let gpu = Gpu::of(AdapterChoice::of_setting(adapter)).map_err(failed)?;
    let mut decoder = Decoder::textures(&gpu, config, IN_FLIGHT).map_err(failed)?;
    decoder.prime().map_err(failed)?;
    let mut next = 0;
    let mut check = |output: Output| {
        let Some(frame) = output.into_host().map_err(failed)? else { return Ok(()) };
        let is_good = usize::try_from(frame.pts()) == Ok(next) && is_same(&frame, next);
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

/// Puts test picture `frame` on the pictures of `composer`: a grey plate on each quarter.
fn paint(device: &GpuDevice, composer: &mut Composer, frame: usize) -> Result<(), ExportError> {
    let size = [WIDTH / 2, HEIGHT / 2];
    for quarter in 0..4u32 {
        let origin = [quarter % 2 * size[0], quarter / 2 * size[1]];
        let grey = grey(brightness(frame, quarter as usize));
        let pixels = [grey, grey, grey, 255].repeat(size[0] as usize * size[1] as usize);
        composer.set_layer(
            device,
            quarter as usize,
            Some(Layer { origin, size, pixels: &pixels }),
        )?;
    }
    Ok(())
}

/// The grey that has this brightness, a code of the limited range.
fn grey(brightness: u8) -> u8 {
    let grey = (u16::from(brightness.saturating_sub(16)) * 255 + 109) / 219;
    u8::try_from(grey).unwrap_or(u8::MAX)
}

/// Whether `picture` is test picture `frame`, read in the middle of each quarter.
fn is_same(picture: &Frame, frame: usize) -> bool {
    let Some(luma) = picture.plane(Plane::Y) else { return false };
    (0..4).all(|quarter| {
        let x = luma.width / 4 + quarter % 2 * (luma.width / 2);
        let y = luma.height / 4 + quarter / 2 * (luma.height / 2);
        let value = luma.data.get(y * luma.stride + x);
        value.is_some_and(|value| value.abs_diff(brightness(frame, quarter)) <= TOLERANCE)
    })
}

#[cfg(test)]
mod tests {
    use bsp_media::test_support::TempDir;
    use bsp_model::time::{ManualClock, Timestamp, WallTime};

    use super::*;

    /// A picture whose quarters have the brightness `of` them, as a decoder hands it out.
    fn picture(of: impl Fn(usize) -> u8) -> Frame {
        let (width, height) = (64, 32);
        let quarter =
            |x: usize, y: usize| usize::from(x >= width / 2) + usize::from(y >= height / 2) * 2;
        let luma = (0..width * height).map(|at| of(quarter(at % width, at / width)));
        let data = luma.chain(std::iter::repeat_n(128, width * height / 2)).collect();
        Frame::yuv420(width, height, 8, 0, data).unwrap()
    }

    #[test]
    fn a_black_a_stuck_and_a_bright_picture_are_not_the_recorded_one() {
        for frame in 0..FRAMES {
            let recorded = picture(|quarter| brightness(frame, quarter));
            assert!(is_same(&recorded, frame), "itself, at {frame}");
            assert!(!is_same(&recorded, (frame + 1) % FRAMES), "the one before, after {frame}");
            for flat in [16, 235] {
                assert!(!is_same(&picture(|_| flat), frame), "{flat} all over, at {frame}");
            }
        }
        // What the card makes of a grey is within a code of the brightness asked for.
        for code in 16..=235u8 {
            let luma = 16.0 + 219.0 / 255.0 * f32::from(grey(code));
            assert!((luma - f32::from(code)).abs() < 1.0, "{code}: {luma}");
        }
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
