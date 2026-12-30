//! A video of pictures a program draws, with its own sound ([`run`]): how `tools/sample-clips`
//! makes a demo library with the encoder and the file writer of every export. The recorder is
//! built without it (feature `drawn-video`).

use std::path::Path;

use bsp_audio::{AAC_FRAME, CHANNELS};
use bsp_gpu::{ColourRange, Composer, Composition, Layer};
use bsp_media::VideoSpec;
use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::media_job::MediaMade;
use bsp_model::settings::RateControl;
use bsp_model::time::{Clock as _, QpcClock};
use bsp_model::units::{Bitrate, FrameRate, FrameSize};

use super::{NewFile, Reel, facts_of, sound::Writer};
use crate::export::pass::beside::Packets;
use crate::export::pass::card::Card;
use crate::export::pass::encode::{Stage, Stream};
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
    let mut sounds = Vec::with_capacity(video.sounds.len());
    for (kind, samples) in video.sounds {
        let mut writer = Writer::new(*kind)?;
        for block in samples.chunks(AAC_FRAME as usize * CHANNELS) {
            writer.push(block)?;
        }
        sounds.push(writer.finish()?);
    }
    let whole = |pixels: &Vec<u8>| pixels.len() == width as usize * height as usize * 4;
    let (spec, reader) = control.on_the_card(&mut None::<()>, |files, turn, _| {
        let card = Card::take(None, turn)?;
        let stage = Stage::open(stream, card.device())?;
        let spec =
            VideoSpec::from_encoder(video.codec, &stage.sequence_header()?, video.frame_rate)?;
        let new = (video.destination.to_path_buf(), video.codec, video.frames);
        let own = Composition::whole(video.size, video.size, ColourRange::Limited);
        let mut composer = Composer::new(card.device(), own)?;
        let mut reel = Reel {
            stage,
            packets: Packets::into_spool(new, files, turn)?,
            fade: 0,
            done: 0,
            total: video.frames,
            watch: (clock, turn),
            last_told: clock.now(),
            told: &mut |_| {},
        };
        for frame in 0..video.frames {
            let pixels = draw(frame).filter(whole).ok_or(ExportError::Picture("a drawn frame"))?;
            let layer = Layer { origin: [0; 2], size: [width, height], pixels: &pixels };
            composer.set_layer(card.device(), 0, Some(layer))?;
            reel.show(&mut composer, None)?;
        }
        Ok((spec, reel.finish()?))
    })?;
    let file = NewFile { spec: &spec, reader, sounds: &sounds, control: &control };
    let summary = file.write(video.destination, clock)?;
    Ok(facts_of(&spec, &summary, sounds.iter().map(|sound| &sound.spec)))
}
