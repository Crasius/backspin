//! What a clip has to be so that the picture that comes out is the video's ([`check`]).
//!
//! A graphics card decodes what it is handed and says nothing when the result is not what the video
//! means: at another size, with half its colours, without a tool it does not know. The recorder writes
//! no such clip, other programs do. So a clip is asked about before anything opens for it, and a no is
//! a sentence for the user ([`Refusal`]), never a wrong picture:
//!
//! - **The container** says the order: no two frames are shown at once.
//! - **The parameter sets** say the chroma, the depths and the tools (`crate::stream`, which says no to
//!   all that the card's parameters cannot carry).
//! - **The first keyframe's headers** say the rest: the size it is shown at. A later frame can still ask
//!   for more; its [`crate::Decoder::send`] fails with the same refusal.
//! - **A vendor's own decoder** ([`crate::Decoder::open`]) gets less ([`check_plain`]): the pictures one
//!   after the other as they are stored, whole from their first sample on, and without grain.
//!
//! The answer does not name a card: whether this one takes the codec, the depth and the size shows
//! when the decoder opens.

use bsp_media::Mp4File;
use bsp_model::clip::VideoCodec;

use crate::error::{DecodeError, Refusal};
use crate::shape::Shape;
use crate::stream::{Step, Stream, StreamError};

/// The first keyframe of a track as [`check`] read it, for whoever decodes from there on: a clip that
/// is read from far away sends it once.
pub struct FirstSample {
    pub index: usize,
    pub bytes: Vec<u8>,
}

/// Whether video track `index` of `file` can be shown as it is meant, or why not (module doc). A
/// first keyframe that does not read is left to whoever reads it next (`None`): that is damage, and
/// no question of the kind.
pub fn check(file: &Mp4File, index: usize) -> Result<Option<FirstSample>, DecodeError> {
    ask(file, index, false)
}

/// The same for a vendor's own decoder (module doc).
pub fn check_plain(file: &Mp4File, index: usize) -> Result<Option<FirstSample>, DecodeError> {
    ask(file, index, true)
}

fn ask(file: &Mp4File, index: usize, plain: bool) -> Result<Option<FirstSample>, DecodeError> {
    let Some((track, spec)) = file.track(index).and_then(|t| Some((t, t.spec.as_video()?))) else {
        return Ok(None);
    };
    let shape = Shape::of(&spec.config);
    let answer = |error| match error {
        StreamError::Refused(why) => {
            tracing::info!(?why, ?shape, "decode: refused");
            Err(shape.refused(why))
        }
        StreamError::Broken(error) => {
            tracing::debug!(%error, "decode: the clip's headers do not read");
            Ok(None)
        }
    };
    // AV1 has its order within the samples (`crate::stream`), and none among them.
    let is_plain = plain || shape.codec == VideoCodec::Av1;
    let is_rising = track.samples.is_sorted_by(|before, after| before.pts < after.pts);
    if !is_rising || (is_plain && track.is_reordered()) {
        return answer(Refusal::Order.into());
    }
    let mut stream = match Stream::of(&spec.config) {
        Ok(stream) if plain && stream.origin() != (0, 0) => return answer(Refusal::Crop.into()),
        Ok(stream) => stream,
        Err(error) => return answer(error),
    };
    let Some(first) = track.samples.iter().position(|sample| sample.keyframe) else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    let read = file.read_start(index, first, &mut bytes).map_err(StreamError::Broken);
    match read.and_then(|()| stream.read(&bytes)) {
        Ok(steps) if plain && steps.iter().any(Step::has_grain) => answer(Refusal::Grain.into()),
        Ok(_) => Ok(Some(FirstSample { index: first, bytes })),
        Err(error) => answer(error),
    }
}

#[cfg(test)]
#[path = "contract_tests.rs"]
mod tests;
