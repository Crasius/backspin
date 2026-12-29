//! A copy of a clip that plays anywhere: H.264 with one stereo track, by the app's own export.
//!
//! - **Its height** is the largest step of the app's exports that is not above the one asked for
//!   (1440, 1080, 720 or 480 lines, [`picture`]), and never more than the clip's.
//! - **With a size** the bit rate follows from the clip's length, and picture and frame rate go
//!   down where the bit rate would not carry them (`bsp_model::settings::export`, plan). A clip too
//!   long for the size fails.
//! - **Without one** the copy gets [`RATE`] at the full height, less for a smaller picture.

use std::sync::PoisonError;

use backspin_contract::clip::ClipId;
use backspin_contract::op::Media;
use bsp_ipc::protocol::export::VideoAsk;
use bsp_ipc::{EXPORT_ARG, ExportJob, ExportNotice, ExportStep, SoundAsk};
use bsp_model::clip::VideoCodec;
use bsp_model::settings::{Limit, Picture, RateCap};
use bsp_model::units::{Bitrate, ByteSize};

use crate::worker;
use crate::{Result, Studio, Work, failed};

/// The video's bit rate without a size (ours): good 1080p60 of a fast game, a third of what the
/// recorder writes.
const RATE: Bitrate = Bitrate::from_mbps(16);
const SOUND: Bitrate = Bitrate::from_kbps(160);
/// Where the picture's and the file's shares of the work begin (ours).
const PICTURE_FROM: f32 = 0.05;
const FILE_FROM: f32 = 0.95;

const fn picture(height: u32) -> Picture {
    match height {
        1440.. => Picture::P1440,
        1080.. => Picture::P1080,
        720.. => Picture::P720,
        _ => Picture::P480,
    }
}

fn ask(max_height: u32, max_bytes: Option<u64>) -> VideoAsk {
    let codec = VideoCodec::H264;
    match max_bytes {
        None => VideoAsk::Preset {
            codec,
            limit: Limit::Bitrate(RATE),
            picture: picture(max_height),
            frame_rate: RateCap::Fps60,
        },
        Some(bytes) => VideoAsk::Preset {
            codec,
            limit: Limit::Size(ByteSize::from_bytes(bytes)),
            // "As it fits" starts at 1080 lines.
            picture: if max_height >= 1080 { Picture::AsItFits } else { picture(max_height) },
            frame_rate: RateCap::AsItFits,
        },
    }
}

/// How far the export is, 0 to 1.
fn part(step: ExportStep, done: u64, all: u64) -> f32 {
    let (from, to) = match step {
        ExportStep::Reading => (0.0, PICTURE_FROM),
        ExportStep::Encoding => (PICTURE_FROM, FILE_FROM),
        ExportStep::Writing => (FILE_FROM, 1.0),
    };
    #[expect(clippy::cast_precision_loss, reason = "a part of a bar")]
    let share = done.min(all) as f32 / all.max(1) as f32;
    from + (to - from) * share
}

pub(crate) fn portable(
    studio: &Studio,
    clip: ClipId,
    (max_height, max_bytes): (u32, Option<u64>),
    work: Work<'_>,
) -> Result<Media> {
    let (own, clip) = (clip, studio.library.clip(clip)?);
    let made = studio.scratch(work.addon, "mp4")?;
    let job = ExportJob {
        source: clip.video_path,
        destination: made.0.clone(),
        range: None,
        video: ask(max_height, max_bytes),
        sound: SoundAsk::Mix { bitrate: SOUND, gains: Vec::new() },
        overlay: None,
        layers: None,
    };
    let text = job.to_json().map_err(|error| failed("The job", &error))?;
    let file = studio.scratch(work.addon, "json")?;
    let mut furthest = 0.0;
    // Asked last: the host makes one after another, so those before it have made their files.
    studio.has_room(work.addon, max_bytes.unwrap_or_default())?;
    worker::run(&*studio.program, (EXPORT_ARG, &text, &file), work.cancel, &mut |line| {
        match ExportNotice::from_line(line)? {
            ExportNotice::Progress { step, frames_done, frames, .. } => {
                let own = part(step, frames_done, frames);
                // A second pass for the size starts again; a bar does not.
                if own > furthest {
                    furthest = own;
                    (work.told)(own);
                }
                None
            }
            ExportNotice::Done { .. } => Some(Ok(())),
            ExportNotice::Failed { reason, detail } => Some(Err((reason, detail))),
            ExportNotice::Started { .. } => None,
        }
    })?;
    let name = made.0.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut copies = studio.copies.lock().unwrap_or_else(PoisonError::into_inner);
    copies.insert((work.addon.to_owned(), name.clone()), (made, own));
    drop(copies);
    Ok(Media::Temp(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_never_higher_than_asked_and_a_size_leaves_the_picture_to_the_plan() {
        let asked = |height, bytes| match ask(height, bytes) {
            VideoAsk::Preset { codec: VideoCodec::H264, limit, picture, frame_rate } => {
                (limit, picture, frame_rate)
            }
            other => panic!("{other:?}"),
        };
        let free = Limit::Bitrate(RATE);
        let size = |bytes| Limit::Size(ByteSize::from_bytes(bytes));
        assert_eq!(asked(2160, None), (free, Picture::P1440, RateCap::Fps60));
        assert_eq!(asked(1079, None), (free, Picture::P720, RateCap::Fps60));
        assert_eq!(asked(100, None), (free, Picture::P480, RateCap::Fps60));
        assert_eq!(asked(1080, Some(9)), (size(9), Picture::AsItFits, RateCap::AsItFits));
        assert_eq!(asked(720, Some(9)), (size(9), Picture::P720, RateCap::AsItFits));
    }
}
