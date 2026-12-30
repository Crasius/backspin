//! Views drawn as pictures an add-on keeps (`bsp_draw`).

use backspin_contract::limits;
use backspin_contract::op::FaultKind;
use backspin_contract::view::{Node, Picture};
use bsp_draw::{Image, Pictures};
use bsp_model::media_job::{MediaJob, StillJob};
use bsp_store::library::picture::{self, PICTURE_WIDTH};
use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;

use crate::made::{self, time};
use crate::worker::cancelled;
use crate::{Result, Studio, Work, failed, fault};

/// Of 100 (ours): small words on a dark ground show no ring, and a cover of 2560 by 1440 takes
/// some hundred kilobytes.
const QUALITY: u8 = 92;

/// The bytes of a picture file, or nothing when there is no such picture. A frame of a clip is made
/// by the worker, no wider than `width`.
pub(crate) fn bytes(
    studio: &Studio,
    (picture, width): (&Picture, u32),
    work: Work<'_>,
) -> Result<Option<Vec<u8>>> {
    if let Some(known) = studio.library.picture(work.addon, picture) {
        return Ok(Some(known));
    }
    // A clip whose picture nobody made yet gets the frame its picture would show.
    let (clip, at) = match picture {
        Picture::Clip(clip) => (studio.library.clip(*clip)?, None),
        Picture::ClipAt { clip, at } => (studio.library.clip(*clip)?, Some(time(*at))),
        _ => return Ok(None),
    };
    let at = at.unwrap_or_else(|| picture::moment(&clip.sidecar).at);
    let file = studio.scratch(work.addon, "bmp")?;
    let job = MediaJob::Still(StillJob {
        video: clip.video_path.clone(),
        at,
        destination: file.0.clone(),
        width,
    });
    made::media(studio, (&job, None), &[clip], Work { told: &|_| {}, ..work })?;
    std::fs::read(&file.0).map(Some).map_err(|error| failed("The clip's frame", &error))
}

/// The pictures of the view `work` draws.
struct Seen<'a> {
    studio: &'a Studio,
    work: Work<'a>,
    /// The width of the picture that is drawn: no picture in it needs more.
    width: u32,
}

impl Pictures for Seen<'_> {
    fn picture(&self, picture: &Picture) -> Option<Image> {
        if matches!(picture, Picture::Letters(_)) {
            return None;
        }
        let width = self.width.max(PICTURE_WIDTH);
        let read = bytes(self.studio, (picture, width), self.work).map_err(|error| error.text);
        let own = read.and_then(|bytes| {
            let own = bytes.map(|bytes| picture::decode(&bytes, width));
            own.transpose().map_err(|error| error.to_string())
        });
        match own {
            Ok(own) => {
                own.map(|own| Image { width: own.width, height: own.height, pixels: own.pixels })
            }
            Err(error) => {
                tracing::warn!("studio: a picture of {} is left out: {error}", self.work.addon);
                None
            }
        }
    }
}

pub(crate) fn draw(
    studio: &Studio,
    name: &str,
    (view, size): (&Node, [u32; 2]),
    work: Work<'_>,
) -> Result {
    if limits::view(view).is_err() {
        return Err(fault(FaultKind::Failed, "The view is too large for a picture"));
    }
    let seen = Seen { studio, work, width: size[0] };
    let drawn = bsp_draw::draw(view, size, &seen)
        .ok_or_else(|| fault(FaultKind::Failed, "A picture has 16 to 4096 pixels on each side"))?;
    if work.cancel.is_cancelled() {
        return Err(cancelled());
    }
    let Image { width, height, pixels } = drawn;
    // Nothing of it is clear.
    let colours: Vec<u8> = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|[red, green, blue, _]| [*red, *green, *blue])
        .collect();
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, QUALITY)
        .encode(&colours, width, height, ExtendedColorType::Rgb8)
        .map_err(|error| failed("The picture", &error))?;
    studio.library.keep_picture(work.addon, name, jpeg)
}
