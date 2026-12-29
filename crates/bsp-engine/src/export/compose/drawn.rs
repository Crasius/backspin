//! A video of pictures a program draws, with its own sound ([`run`]): how `tools/sample-clips`
//! makes a demo library with the encoder and the file writer of every export. The recorder is
//! built without it (feature `drawn-video`).

use std::path::Path;

use bsp_audio::{AAC_FRAME, CHANNELS};
use bsp_media::VideoSpec;
use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::media_job::MediaMade;
use bsp_model::settings::RateControl;
use bsp_model::time::{Clock as _, QpcClock};
use bsp_model::units::{Bitrate, FrameRate, FrameSize};

use super::{NewFile, Reel, facts_of, sound::Writer};
use crate::export::encode::{Stage, Stream};
use crate::export::picture::blend::Nv12;
use crate::export::spool::Spool;
use crate::export::{Control, ExportError};

/// The video to make.
pub struct Drawn<'a> {
    /// The new file, under a free name; its folder is made.
    pub destination: &'a Path,
    pub codec: VideoCodec,
    /// Both sides even.
    pub size: FrameSize,
    pub frame_rate: FrameRate,
    pub bitrate: Bitrate,
    pub frames: usize,
    /// Each track's samples: 48 kHz, interleaved stereo.
    pub sounds: &'a [(AudioTrackKind, Vec<f32>)],
}

/// Makes `video`. `draw` gives each frame in order as red, green, blue and alpha of its pixels, or
/// nothing when there is none, which fails the video.
pub fn run(
    video: &Drawn<'_>,
    draw: &mut dyn FnMut(usize) -> Option<Vec<u8>>,
) -> Result<MediaMade, ExportError> {
    let (clock, control) = (&QpcClock, Control::new());
    let FrameSize { width, height } = video.size;
    if let Some(folder) = video.destination.parent() {
        std::fs::create_dir_all(folder).map_err(ExportError::Destination)?;
    }
    let stream = Stream {
        codec: video.codec,
        width,
        height,
        frame_rate: video.frame_rate,
        rate: RateControl::Bitrate(video.bitrate),
    };
    let mut stage = Stage::open(stream, None)?;
    let mut sounds = Vec::with_capacity(video.sounds.len());
    for (kind, samples) in video.sounds {
        let mut writer = Writer::new(*kind)?;
        for block in samples.chunks(AAC_FRAME as usize * CHANNELS) {
            writer.push(block)?;
        }
        sounds.push(writer.finish()?);
    }
    let spec = VideoSpec::from_encoder(video.codec, &stage.sequence_header()?, video.frame_rate)?;
    let spool = Spool::create(video.destination, video.codec, video.frames);
    let mut reel = Reel {
        spool: spool.map_err(ExportError::Write)?,
        stage: &mut stage,
        faded: None,
        fade: 0,
        done: 0,
        total: video.frames,
        clock,
        last_told: clock.now(),
        told: &mut |_| {},
    };
    let mut picture = Nv12::new(width as usize, height as usize, false);
    for frame in 0..video.frames {
        let is_whole = |pixels: &Vec<u8>| pixels.len() == width as usize * height as usize * 4;
        let pixels = draw(frame).filter(is_whole).ok_or(ExportError::Picture("a drawn frame"))?;
        picture.blend(&pixels, [width, height], [0, 0]);
        reel.show(&picture)?;
    }
    let mut spool = reel.spool;
    stage.finish(&mut spool)?;
    let reader = spool.finish().map_err(ExportError::Write)?;
    let file = NewFile { spec: &spec, reader, sounds: &sounds, control: &control };
    let summary = file.write(video.destination, clock)?;
    Ok(facts_of(&spec, &summary, sounds.iter().map(|sound| &sound.spec)))
}
