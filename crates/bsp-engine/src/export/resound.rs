//! A copy of a clip with other sound in one of its tracks ([`run`]): what an add-on that cleans a
//! microphone writes. The picture and every other track are copied as bytes, nothing moves in
//! time, and the clip itself stays as it is.
//!
//! The new sound comes as a file of samples from the first presented frame on, so its first sample
//! is the new track's first, as a mix's is (`super::mix`, Time). It is encoded in stereo, both
//! channels alike, which every player and every other part of Backspin reads like a recorded track.
//! No graphics card is asked.

#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::{BufReader, Read};

use bsp_audio::{AAC_FRAME, CHANNELS, SAMPLE_RATE};
use bsp_model::media_job::{MediaMade, ResoundJob};
use bsp_model::time::Clock;

use super::compose::{Told, WHOLE, facts_of, sound::Writer};
use super::fit::Target;
use super::mix::Mixed;
use super::source::Clip;
use super::write::{NewFile, Tracks};
use super::{Control, Event, ExportError, Progress, Sound, Step, Video};

/// Where the writing's share of the job begins (ours).
const FILE_FROM: u32 = 400;

/// Makes the file of `job` on the calling thread (module doc).
pub fn run(
    job: &ResoundJob,
    (clock, control): (&dyn Clock, &Control),
    told: Told<'_>,
) -> Result<MediaMade, ExportError> {
    let clip = Clip::find(&job.source, None)?;
    let plans = clip.audio(&[]);
    let is_wanted = |plan: &super::source::AudioPlan| {
        plan.spec.as_audio().is_some_and(|audio| audio.kind == job.track)
    };
    let at = plans.iter().position(is_wanted).ok_or(ExportError::Sound("the track to change"))?;
    let target = Target::resolve(&Video::Keep, &Sound::Copy { keep: Vec::new() }, &clip)?;
    if let Some(folder) = job.destination.parent() {
        std::fs::create_dir_all(folder).map_err(ExportError::Destination)?;
    }
    let new = encoded(job, &clip, control, told)?;
    let frames = clip.frames() as u64;
    let tracks = Tracks::Replaced { plans, at, new };
    let progress = Progress { step: Step::Writing, pass: 0, frames_done: 0, frames };
    let file = NewFile { clip: &clip, target: &target, tracks: &tracks, progress };
    let mut heard = |event: Event| {
        if let Event::Progress(Progress { frames_done, .. }) = event {
            let part = u64::from(WHOLE - FILE_FROM) * frames_done.min(frames) / frames.max(1);
            told(FILE_FROM + u32::try_from(part).unwrap_or(0));
        }
    };
    let written = file.write_kept(&job.destination, (clock, control), &mut heard);
    let summary = written
        .map_err(|error| if control.is_cancelled() { ExportError::Cancelled } else { error })?;
    told(WHOLE);
    Ok(facts_of(&clip.spec, &summary, tracks.specs()))
}

/// The new track: the samples of the job's file for as long as the clip lasts.
fn encoded(
    job: &ResoundJob,
    clip: &Clip,
    control: &Control,
    told: Told<'_>,
) -> Result<Mixed, ExportError> {
    let unread = ExportError::Write;
    let mut sound = BufReader::new(File::open(&job.sound).map_err(unread)?);
    let total = bsp_media::MediaTime::from_span(clip.length(), SAMPLE_RATE).value;
    let total = usize::try_from(total).unwrap_or(0);
    let mut writer = Writer::new(job.track)?;
    let mut bytes = Vec::with_capacity(AAC_FRAME as usize * 4);
    let mut block = vec![0.0f32; AAC_FRAME as usize * CHANNELS];
    while writer.written < total {
        control.checkpoint()?;
        let count = (total - writer.written).min(AAC_FRAME as usize);
        bytes.clear();
        let taken = sound.by_ref().take(count as u64 * 4);
        { taken }.read_to_end(&mut bytes).map_err(unread)?;
        let block = block.get_mut(..count * CHANNELS).unwrap_or(&mut []);
        block.fill(0.0);
        let samples = bytes.as_chunks::<4>().0.iter().map(|sample| f32::from_le_bytes(*sample));
        for (frame, sample) in block.as_chunks_mut::<CHANNELS>().0.iter_mut().zip(samples) {
            // Another program's sum may hold anything; the encoder takes numbers.
            frame.fill(if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 });
        }
        writer.push(block)?;
        let part = u64::from(FILE_FROM) * writer.written as u64 / total.max(1) as u64;
        told(u32::try_from(part).unwrap_or(FILE_FROM));
    }
    writer.finish()
}
