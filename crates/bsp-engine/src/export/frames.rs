//! One encode pass of an export: every frame of the part from the decoder into the spool.
//!
//! - **The decoder** is the GPU's own (`bsp_decode`), on the adapter the export encodes
//!   on: NVDEC, AMF or oneVPL by the adapter's vendor, never a decoder on the CPU. It is opened
//!   once per export before anything is read ([`open_decoder`]), so a clip the graphics card
//!   does not decode fails at once with the decoder's sentence, and each pass after the first
//!   starts it again from its keyframe (a flush and the stream's header).
//! - **Two threads.** The decoder has a thread of its own (`bsp-export-decode`): it reads the
//!   clip through a file handle of its own, decodes, reads each frame the pass shows back from
//!   video memory and copies it into a picture from a small pool, making 4:2:0 of a 4:4:4
//!   frame (`super::blend`, Fill). The calling thread burns the overlay in, scales and
//!   encodes, so a frame costs the slower of the two halves, not their sum. The pool is the
//!   queue between them ([`PICTURES`]): the decoder waits for a picture when the other half is
//!   behind, so the memory is a few frames whatever the clip's length. Either side ending
//!   early ends the other: its channel closes.
//! - **The cut.** Every frame from the keyframe before the part is decoded, since frames
//!   predict each other; a frame the target's pick does not show (`super::pick`) is dropped
//!   on the decoder's thread before it is read back.
//! - **Order on the calling thread.** Paint on the clip's own picture, then scale, then
//!   encode: the overlay stands where the editor shows it at any size, and the encoder gets
//!   the small picture.
//! - **Pause and cancel.** The calling thread looks at the export's control before every
//!   frame (`super::control`); while it waits there the decoder fills the pool and comes to
//!   rest, and the encoder session stays open.

use std::path::Path;
use std::sync::mpsc::{self, Receiver, SyncSender};

use bsp_decode::{Decoded, Decoder, Gpu};
use bsp_gpu::AdapterChoice;
use bsp_model::clip::Trim;
use bsp_model::settings::GpuChoice;
use bsp_model::time::{Clock, TimeSpan, Timestamp};

use super::blend::Nv12;
use super::control::Control;
use super::encode::Stage;
use super::layers::Layers;
use super::paint::Painter;
use super::pick::Pick;
use super::scale::Scaler;
use super::source::{Clip, Input};
use super::spool::{Spool, SpoolReader};
use super::{Event, ExportError, Progress, Step, TOLD_EVERY, Timings};

/// The decoded frames the decoder may hold in video memory at once: those a send hands out
/// before the decoder's thread reads them back. Ours: a stream without reordering hands out one
/// a send, and a frame is read back or dropped before the next send.
const IN_FLIGHT: usize = 4;
/// The pictures between the decoder and the blend. Ours: enough that neither half waits for the
/// other's single slow frame, 22 MB at 2560 by 1440.
const PICTURES: usize = 4;

/// The overlay of one export: the clip's input track and the parts painted from it.
pub(crate) struct Overlay {
    pub input: Input,
    pub painter: Painter,
}

/// The smaller picture of one export: its scaler and the picture it fills.
pub(crate) struct Scaled {
    pub scaler: Scaler,
    pub picture: Nv12,
}

/// The decoder of `clip`'s video on the adapter `adapter` names, the one the export encodes on
/// (`None`: the high-performance one), or why that graphics card does not decode it (module
/// doc, The decoder).
pub(crate) fn open_decoder(
    adapter: Option<&GpuChoice>,
    clip: &Clip,
) -> Result<Decoder, ExportError> {
    let choice = AdapterChoice::of_setting(adapter);
    decoder_on(&Gpu::of(choice)?, clip)
}

/// [`open_decoder`] on `gpu`.
pub(crate) fn decoder_on(gpu: &Gpu, clip: &Clip) -> Result<Decoder, ExportError> {
    Decoder::open(gpu, &clip.spec.config, IN_FLIGHT).map_err(|error| {
        tracing::warn!(%error, "export: the graphics card does not decode the clip");
        ExportError::Decode(error)
    })
}

/// What every pass of one export works with.
pub(crate) struct Pass<'a> {
    /// The clip's file and the part of it the job names: the decoder's thread opens it again.
    pub source: &'a Path,
    pub range: Option<Trim>,
    pub clip: &'a Clip,
    pub pick: &'a Pick,
    pub overlay: Option<&'a mut Overlay>,
    pub layers: Option<&'a mut Layers>,
    pub scaled: Option<&'a mut Scaled>,
    pub clock: &'a dyn Clock,
    pub control: &'a Control,
    pub timings: &'a mut Timings,
    /// The pass's number, from 1.
    pub number: u8,
}

/// The frames of one pass on their way from the decoder to the spool.
struct Frames<'a, 'b> {
    pass: Pass<'a>,
    stage: &'b mut Stage,
    spool: &'b mut Spool,
    done: u64,
    last_told: Timestamp,
}

impl Pass<'_> {
    /// Decodes the clip with `decoder` on a thread of its own and encodes every frame the pick
    /// shows with `stage` into `spool` (module doc); the spool comes back ready to be read.
    pub(crate) fn run(
        self,
        decoder: &mut Decoder,
        mut stage: Stage,
        mut spool: Spool,
        told: &mut dyn FnMut(Event),
    ) -> Result<SpoolReader, ExportError> {
        let (clock, control, clip, pick) = (self.clock, self.control, self.clip, self.pick);
        let part = Part { source: self.source, range: self.range, again: self.number > 1 };
        let last_told = clock.now();
        let mut frames =
            Frames { pass: self, stage: &mut stage, spool: &mut spool, done: 0, last_told };
        let spent =
            each_frame((part, clip), pick, decoder, (clock, control), |presented, picture| {
                frames.take(presented, picture, told)
            })?;
        let Frames { pass, done, .. } = frames;
        pass.timings.decode = pass.timings.decode + spent;
        let wanted = pick.frames() as u64;
        if done != wanted {
            return Err(ExportError::Frames { decoded: done, wanted });
        }
        let before = clock.now();
        stage.finish(&mut spool)?;
        pass.timings.encode = pass.timings.encode + clock.now().since(before);
        let progress =
            Progress { step: Step::Encoding, pass: pass.number, frames_done: done, frames: done };
        told(Event::Progress(progress));
        spool.finish().map_err(ExportError::Write)
    }
}

impl Frames<'_, '_> {
    /// Burns the overlay and the layers into frame `presented` of the part in `picture`, scales it and encodes
    /// it, once per frame of the new file that shows it.
    fn take(
        &mut self,
        presented: usize,
        picture: &mut Nv12,
        told: &mut dyn FnMut(Event),
    ) -> Result<(), ExportError> {
        let Pass { clip, pick, clock, .. } = self.pass;
        let before = clock.now();
        if let Some(overlay) = &mut self.pass.overlay {
            let at_ms = overlay.input.track_ms(clip.presented_at(clip.first + presented));
            let track = overlay.input.track_at(at_ms)?;
            overlay.painter.paint(track, at_ms, picture);
        }
        if let Some(layers) = &mut self.pass.layers {
            layers.paint(clip.presented_at(clip.first + presented), picture)?;
        }
        let painted = clock.now();
        let picture: &Nv12 = match &mut self.pass.scaled {
            Some(scaled) => {
                scaled.scaler.scale(picture, &mut scaled.picture)?;
                &scaled.picture
            }
            None => picture,
        };
        let scaled = clock.now();
        for _ in 0..pick.shows(presented) {
            self.stage.encode(picture, self.spool, clock)?;
            self.done += 1;
        }
        let encoded = clock.now();
        let timings = &mut *self.pass.timings;
        timings.paint = timings.paint + painted.since(before);
        timings.scale = timings.scale + scaled.since(painted);
        timings.encode = timings.encode + encoded.since(scaled);
        if encoded.since(self.last_told) >= TOLD_EVERY {
            self.last_told = encoded;
            told(Event::Progress(Progress {
                step: Step::Encoding,
                pass: self.pass.number,
                frames_done: self.done,
                frames: pick.frames() as u64,
            }));
        }
        Ok(())
    }
}

/// Decodes `part` of `clip` on a thread of its own ([`decode`]) and hands each frame `pick` shows
/// to `take` on this one, in order (module doc, Two threads); the time the decoder's thread worked
/// comes back.
pub(crate) fn each_frame(
    (part, clip): (Part<'_>, &Clip),
    pick: &Pick,
    decoder: &mut Decoder,
    (clock, control): (&dyn Clock, &Control),
    mut take: impl FnMut(usize, &mut Nv12) -> Result<(), ExportError>,
) -> Result<TimeSpan, ExportError> {
    let size = clip.size();
    let full_range = clip.spec.config.info().full_range;
    let blank = Nv12::new(size.width as usize, size.height as usize, full_range);
    let (filled, pictures) = mpsc::sync_channel::<(usize, Nv12)>(PICTURES);
    let (back, free) = mpsc::channel::<Nv12>();
    for _ in 0..PICTURES {
        // The receiver is alive: it is moved into the decoder's thread below.
        let _receiver_alive = back.send(blank.clone());
    }
    let (spent, taken) = std::thread::scope(|scope| {
        let decode = move || decode(part, pick, decoder, (clock, control), (&free, &filled));
        let worker = std::thread::Builder::new()
            .name("bsp-export-decode".to_owned())
            .spawn_scoped(scope, decode)
            .map_err(|error| ExportError::Thread(error.to_string()));
        let mut taken = Ok(());
        for (presented, mut picture) in pictures {
            taken = control.checkpoint().and_then(|()| take(presented, &mut picture));
            if taken.is_err() {
                break;
            }
            // A decoder that has sent its last frame takes no picture back; the frames it
            // sent before are still on their way here.
            let _decoder_done = back.send(picture);
        }
        // The decoder ends at a closed channel when this side stopped early.
        drop(back);
        let spent = worker.and_then(|worker| {
            let ended_early = || ExportError::Thread("it ended without its result".to_owned());
            worker.join().unwrap_or_else(|_| Err(ended_early()))
        });
        (spent, taken)
    });
    // This side's failure is the cause when both ended; the decoder's then only says that
    // its channel closed.
    taken?;
    spent
}

/// The part of a clip the decoder's thread reads: the clip's file, the part `range` names, and
/// whether a pass before this one used the decoder.
#[derive(Clone, Copy)]
pub(crate) struct Part<'a> {
    pub source: &'a Path,
    pub range: Option<Trim>,
    pub again: bool,
}

/// The decoder's thread: decodes `part` of its clip with `decoder`, from the keyframe before its
/// first frame, and sends each frame `pick` shows on, with its number in the part, read back
/// into a free picture. The time it spent reading, decoding and reading back comes back; the
/// waits for the other thread are not in it.
pub(crate) fn decode(
    part: Part<'_>,
    pick: &Pick,
    decoder: &mut Decoder,
    (clock, control): (&dyn Clock, &Control),
    (free, filled): (&Receiver<Nv12>, &SyncSender<(usize, Nv12)>),
) -> Result<TimeSpan, ExportError> {
    // A file handle of this thread's own.
    let clip = Clip::open(part.source, part.range)?;
    if part.again {
        decoder.flush()?;
    }
    decoder.prime()?;
    let mut spent = TimeSpan::ZERO;
    let mut since = clock.now();
    // Hands one frame on; `false` when the other thread is gone.
    let pass = |decoded: Decoded, spent: &mut TimeSpan, since: &mut Timestamp| {
        *spent = *spent + clock.now().since(*since);
        let sample = usize::try_from(decoded.pts()).ok();
        let presented = sample.and_then(|sample| sample.checked_sub(clip.first));
        let mut is_wanted = true;
        if let Some(presented) = presented.filter(|presented| pick.shows(*presented) > 0) {
            let Ok(mut picture) = free.recv() else { return Ok(false) };
            let before = clock.now();
            picture.fill(&decoded.into_host()?)?;
            *spent = *spent + clock.now().since(before);
            is_wanted = filled.send((presented, picture)).is_ok();
        }
        *since = clock.now();
        Ok::<bool, ExportError>(is_wanted)
    };
    let mut sample = Vec::new();
    for index in clip.key..=clip.last {
        if control.is_cancelled() {
            return Err(ExportError::Cancelled);
        }
        clip.file.read_sample(clip.video, index, &mut sample)?;
        decoder.send(&mut sample, i64::try_from(index).unwrap_or(i64::MAX))?;
        while let Some(decoded) = decoder.receive()? {
            if !pass(decoded, &mut spent, &mut since)? {
                return Ok(spent);
            }
        }
    }
    while let Some(decoded) = decoder.drain()? {
        if control.is_cancelled() {
            return Err(ExportError::Cancelled);
        }
        if !pass(decoded, &mut spent, &mut since)? {
            return Ok(spent);
        }
    }
    Ok(spent)
}
