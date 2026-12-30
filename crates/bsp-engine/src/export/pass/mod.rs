//! One encode pass of an export: every frame of the part from the decoder to the spool.
//!
//! - **All on the card.** The clip is decoded by Windows' decoder interface
//!   (`bsp_decode::Decoder::on`), a compute pass lays what add-ons drew (`layers`) and the user's films
//!   (`films`) over the picture, scales it and writes it into the encoder's input
//!   (`bsp_gpu::Composer`), and the encoder reads it there. The three share one device ([`Pipeline`]),
//!   and no picture leaves the card.
//! - **One thread** gives the card its work. Nothing in it waits for a picture to be done: the card
//!   keeps the order of what it is given, and the encoder's queue holds the thread back when it is a
//!   few frames ahead (`encode`). Whatever reads or writes a file has a thread beside it (`beside`): the
//!   clip's samples, the layers, which are also painted there (`layers`), and the new packets.
//! - **The cut.** Every frame from the keyframe before the part is decoded, since frames predict each
//!   other; one that the target's pick does not show (`super::pick`) never leaves the decoder.
//! - **Opened before anything is read** ([`Pipeline::open`]), so a card that does not decode the clip
//!   or has no encoder for the target says so at once, with the decoder's own sentence. A pass after
//!   the first starts the decoder again from its keyframe (a flush and the stream's header).
//! - **Order.** The layers stand on the picture at its own size, so they are where the editor shows
//!   them at any size.
//! - **Pause, cancel and a lost card** end the pass ([`Turn`]); `super::control` says what follows. All
//!   that a pass does counts as work on the card, its set-up included: whatever fails while the card is
//!   gone is the card's loss ([`Card::cause`]).

pub(super) mod beside;
pub(super) mod card;
pub(super) mod encode;
mod films;
pub(super) mod layers;

use std::path::Path;
use std::thread::Scope;

use bsp_decode::{DecodeError, Decoded, Decoder, Room};
use bsp_gpu::{Composer, Composition, PictureLease};
use bsp_media::{TrackSpec, VideoSpec};
use bsp_model::settings::GpuChoice;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::Bitrate;

use super::control::Turn;
use super::fit::Target;
use super::pick::Pick;
use super::source::Clip;
use super::source::films::Film;
use super::spool::SpoolReader;
use super::{Event, ExportError, Progress, Step, TOLD_EVERY, Timings};
use beside::{Packets, Samples};
use card::{Card, IdleCard};
use encode::Stage;
use films::Films;
use layers::{Ahead, Painted};

/// Decoded pictures held at once beside those the stream refers to: the one that is made into a new
/// one, and the next.
const HELD: usize = 2;

/// What a pass works with on the card, one device under all of it. It is closed in this order.
pub(crate) struct Pipeline {
    decoder: Decoder,
    /// Whether a pass used the decoder: the next one starts it again.
    is_used: bool,
    composer: Composer,
    /// What the films over the clip have on the card, in their order.
    over: Vec<films::OnCard>,
    /// The first pass's encoder, opened with the rest.
    stage: Option<Stage>,
    pub(super) card: Card,
}

/// What is on the card between two passes of an export, and before the first.
pub(crate) enum Held {
    Pass(Box<Pipeline>),
    Idle(IdleCard),
}

/// What the passes of one export have in common.
#[derive(Clone, Copy)]
pub(crate) struct Passes<'a> {
    pub clip: &'a Clip,
    pub target: &'a Target,
    /// The file of the layers to lay over the clip.
    pub layers: Option<&'a Path>,
    /// The films that lie between them.
    pub films: &'a [Film],
    pub destination: &'a Path,
    pub adapter: Option<&'a GpuChoice>,
    pub clock: &'a dyn Clock,
}

/// What a pass made: the new video's track, its packets, and what its layers took.
pub(crate) struct Made {
    pub spec: TrackSpec,
    pub reader: SpoolReader,
    pub painted: Painted,
}

/// `decoder`, or why the graphics card does not decode the clip.
pub(crate) fn opened(decoder: Result<Decoder, DecodeError>) -> Result<Decoder, ExportError> {
    decoder.map_err(|error| {
        tracing::warn!(%error, "export: the graphics card does not decode the clip");
        ExportError::Decode(error)
    })
}

/// The room its decoder has for `clip`.
pub(crate) fn room_of(clip: &Clip) -> Room {
    Room { held: HELD, is_reordered: clip.track.is_reordered() }
}

/// The decoder of `clip` on `card`.
pub(crate) fn decoder_on(card: &Card, clip: &Clip) -> Result<Decoder, ExportError> {
    opened(Decoder::on(card.device(), &clip.spec.config, room_of(clip)))
}

impl Pipeline {
    /// Takes the card, with the device of `idle` if that is one of it, and opens the encoder of a pass at
    /// `bitrate`, the decoder and the pass between them (module doc).
    pub(crate) fn open(
        Passes { clip, target, films, adapter, .. }: &Passes<'_>,
        bitrate: Bitrate,
        (turn, idle): (&Turn<'_>, IdleCard),
    ) -> Result<Self, ExportError> {
        let card = Card::again(*adapter, turn, idle)?;
        let opened = || {
            let stage = Stage::open(target.stream(bitrate), card.device())?;
            let decoder = decoder_on(&card, clip)?;
            let over = films::OnCard::all(films, &card)?;
            let whole = Composition::whole(clip.size(), target.plan.size, clip.colour());
            Ok((stage, decoder, over, Composer::new(card.device(), whole)?))
        };
        let (stage, decoder, over, composer) = opened().map_err(|error| card.cause(error))?;
        Ok(Self { decoder, is_used: false, composer, over, stage: Some(stage), card })
    }

    /// Closes everything but the device.
    pub(crate) fn idle(self) -> IdleCard {
        let Self { decoder, composer, over, stage, card, .. } = self;
        drop((decoder, composer, over, stage));
        card.idle()
    }

    /// Encodes every frame the target's pick shows: pass `number`, from 1, at `bitrate` (module doc). Its
    /// files are read and written on threads of `files`.
    pub(crate) fn pass<'scope>(
        &mut self,
        passes: Passes<'scope>,
        (number, bitrate): (u8, Bitrate),
        (files, turn): (&'scope Scope<'scope, '_>, &Turn<'_>),
        (timings, told): (&mut Timings, &mut dyn FnMut(Event)),
    ) -> Result<Made, ExportError> {
        let mut all = || {
            let stage = match self.stage.take() {
                Some(stage) => stage,
                None => Stage::open(passes.target.stream(bitrate), self.card.device())?,
            };
            let run = Run { passes, number, turn, timings: &mut *timings, told: &mut *told };
            run.all(self, stage, files)
        };
        let made = all();
        made.map_err(|error| self.card.cause(error))
    }
}

/// The new file's video track as the encoder of `stage` writes it. Without a frame-rate cut it
/// counts in the clip's ticks, so every frame keeps its time to the tick.
fn track_of(stage: &Stage, passes: &Passes<'_>) -> Result<TrackSpec, ExportError> {
    let Passes { clip, target, .. } = passes;
    let header = stage.sequence_header()?;
    let spec = VideoSpec::from_encoder(target.codec, &header, target.plan.frame_rate)?;
    let timescale = if target.paced { spec.timescale } else { clip.track.timescale() };
    Ok(TrackSpec::Video(VideoSpec { timescale, ..spec }))
}

/// One pass while it runs.
struct Run<'scope, 'a> {
    passes: Passes<'scope>,
    number: u8,
    turn: &'a Turn<'a>,
    timings: &'a mut Timings,
    told: &'a mut dyn FnMut(Event),
}

impl<'scope> Run<'scope, '_> {
    fn all(
        self,
        pipeline: &mut Pipeline,
        mut stage: Stage,
        files: &'scope Scope<'scope, '_>,
    ) -> Result<Made, ExportError> {
        let Self { passes, number, turn, timings, told } = self;
        let spec = track_of(&stage, &passes)?;
        let Passes { clip, target, clock, .. } = passes;
        let Pipeline { decoder, is_used, composer, over, card, .. } = pipeline;
        let pick = &target.pick;
        let new = (passes.destination.to_path_buf(), target.codec, pick.frames());
        let packets = Packets::into_spool(new, files, turn)?;
        let ahead = passes.layers.map(|layers| {
            let shown = (0..clip.frames()).filter(|frame| pick.shows(*frame) > 0);
            let times = shown.map(|frame| clip.presented_at(clip.first + frame)).collect();
            Ahead::start((layers.to_path_buf(), times, clip.size()), clock, files, turn)
        });
        let mut ahead = ahead.transpose()?;
        let started = clock.now();
        let mut done = Done { frames: 0, last_told: started, encoding: TimeSpan::ZERO };
        let wanted = pick.frames() as u64;
        let progress = |frames_done| {
            let step = Step::Encoding;
            Event::Progress(Progress { step, pass: number, frames_done, frames: wanted })
        };
        let again = std::mem::replace(is_used, true);
        let mut over = Films::start((passes.films, over), again, (files, turn))?;
        decode((clip, again), pick, decoder, (files, turn), &mut |presented, decoded| {
            let picture = on_card(decoded)?;
            if let Some(ahead) = &mut ahead {
                ahead.show(card.device(), composer)?;
            }
            let mut now = clock.now();
            for _ in 0..pick.shows(presented) {
                // A film goes by the new video's time, also where the clip's frame shows again.
                over.show(done.shown(), (card.device(), turn), composer)?;
                let before = clock.now();
                stage.encode(
                    |device, target| composer.compose(device, Some(&picture), None, target),
                    &packets,
                    (clock, turn),
                )?;
                done.frames += 1;
                now = clock.now();
                done.encoding = done.encoding + now.since(before);
            }
            if now.since(done.last_told) >= TOLD_EVERY {
                done.last_told = now;
                told(progress(done.frames));
            }
            Ok(())
        })?;
        if done.frames != wanted {
            return Err(ExportError::Frames { decoded: done.frames, wanted });
        }
        let decoded = clock.now();
        stage.finish(&packets, (clock, turn))?;
        timings.decode = timings.decode + decoded.since(started) - done.encoding;
        timings.encode = timings.encode + done.encoding + clock.now().since(decoded);
        let painted = ahead.map(Ahead::finish).transpose()?.unwrap_or_default();
        told(progress(done.frames));
        Ok(Made { spec, reader: packets.finish()?, painted })
    }
}

/// How far a pass is.
struct Done {
    frames: u64,
    last_told: Timestamp,
    /// The time spent on the new pictures and in the encoder.
    encoding: TimeSpan,
}

impl Done {
    /// The number of the next frame of the new video.
    fn shown(&self) -> usize {
        usize::try_from(self.frames).unwrap_or(usize::MAX)
    }
}

/// The picture of a decoded frame, which lies on the card: the export opens no other decoder.
pub(crate) fn on_card(decoded: Decoded) -> Result<PictureLease, ExportError> {
    match decoded {
        Decoded::Texture { picture, .. } => Ok(picture),
        Decoded::Host(_) => Err(ExportError::Picture("a frame on the graphics card")),
    }
}

/// Decodes `clip`'s part from the keyframe before its first frame and hands each frame `pick`
/// shows to `take`, in order, with its number in the part; `again` when `decoder` was used before.
pub(crate) fn decode<'scope>(
    (clip, again): (&'scope Clip, bool),
    pick: &Pick,
    decoder: &mut Decoder,
    (files, turn): (&'scope Scope<'scope, '_>, &Turn<'_>),
    take: &mut dyn FnMut(usize, Decoded) -> Result<(), ExportError>,
) -> Result<(), ExportError> {
    if again {
        decoder.flush();
    }
    decoder.prime()?;
    let samples = Samples::of(clip, files, turn)?;
    for index in clip.key..=clip.last {
        let data = samples.next()?;
        // After the wait: nothing more goes to the card once the try is over.
        turn.check()?;
        // Its number in the part, when `pick` shows it.
        let presented = index.checked_sub(clip.first).filter(|number| pick.shows(*number) > 0);
        let frame = decoder.send(&data, presented.is_some())?;
        samples.give_back(data);
        if let Some((presented, frame)) = presented.zip(frame) {
            take(presented, frame)?;
        }
    }
    Ok(())
}
