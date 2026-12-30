//! What the encoder and the control thread tell the health tick and the GPU list of the session's
//! encoder: its failure, the codec and 4:4:4 it was started with and why, and a rate control or
//! regions it did not take (`super`, module doc).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use bsp_model::clip::VideoCodec;
use bsp_model::control::EncoderBackend;
use bsp_model::stats::FullChromaBlock;

use crate::devices::Asked;

/// The encoder's state for health and the GPU list.
#[derive(Debug, Default)]
pub(crate) struct EncoderHealth {
    failure: Mutex<Option<String>>,
    /// NVENC refused a new rate control in its session (`super`, module doc, A new rate control).
    rate_refused: AtomicBool,
    /// The codec of a running encoder that cannot take the regions the settings mark (`super`,
    /// module doc, Sharper regions).
    regions_off: Mutex<Option<VideoCodec>>,
    codecs: Mutex<Codecs>,
}

/// What the session's GPU encodes and what that made of the settings' codec (`super`, module doc,
/// Codec).
#[derive(Clone, Copy, Debug, Default)]
struct Codecs {
    asked: Asked,
    fallback: Option<Fallback>,
    /// Why the session records 4:2:0 although the settings ask for 4:4:4 (`super`, module doc,
    /// 4:4:4).
    chroma_block: Option<FullChromaBlock>,
}

/// The session records another codec than the settings ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fallback {
    pub(crate) wanted: VideoCodec,
    pub(crate) used: VideoCodec,
    /// The GPU offers `wanted`, but the codec test found it broken; else the GPU lacks it.
    pub(crate) is_broken: bool,
}

impl EncoderHealth {
    pub(crate) fn failure(&self) -> Option<String> {
        self.failure.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The control thread, before the video thread starts: the codec the session records for
    /// the settings' `wanted`, given what its GPU answered (`super`, module doc, Codec).
    pub(crate) fn choose(&self, wanted: VideoCodec, asked: Asked) -> VideoCodec {
        let support = asked.encode;
        let used = support.resolve(wanted).unwrap_or(wanted);
        let is_broken = support.encodes(wanted);
        let fallback = (used != wanted).then_some(Fallback { wanted, used, is_broken });
        if fallback.is_some() {
            tracing::warn!(
                "this GPU {} {}; the session records {}",
                if is_broken { "failed the test of" } else { "does not encode" },
                wanted.label(),
                used.label()
            );
        }
        *self.codecs.lock().unwrap_or_else(PoisonError::into_inner) =
            Codecs { asked, fallback, chroma_block: None };
        used
    }

    /// The control thread, after [`Self::choose`] gave `codec`: whether the session records
    /// 4:4:4 for the settings' wish `wanted`, on a device that `converts` to it (`super`, module
    /// doc, 4:4:4).
    pub(crate) fn choose_chroma(&self, wanted: bool, codec: VideoCodec, converts: bool) -> bool {
        let mut codecs = self.codecs.lock().unwrap_or_else(PoisonError::into_inner);
        let block = if !wanted {
            None
        } else if !codecs.asked.encode.full_chroma.has(codec) {
            Some(FullChromaBlock::Codec(codec))
        } else {
            (!converts).then_some(FullChromaBlock::Conversion)
        };
        if let Some(block) = block {
            tracing::warn!("the settings ask for 4:4:4; the session records 4:2:0: {block:?}");
        }
        codecs.chroma_block = block;
        wanted && block.is_none()
    }

    /// Why the session records 4:2:0 although the settings ask for 4:4:4.
    pub(crate) fn chroma_block(&self) -> Option<FullChromaBlock> {
        self.codecs.lock().unwrap_or_else(PoisonError::into_inner).chroma_block
    }

    /// What the session's GPU encodes, as asked when its codec was decided, and which it is.
    pub(crate) fn asked(&self) -> Asked {
        self.codecs.lock().unwrap_or_else(PoisonError::into_inner).asked
    }

    /// The backend the session's encoder opens, as the start's query named it.
    pub(crate) fn backend(&self) -> EncoderBackend {
        self.asked().encode.backend
    }

    /// The fallback the session records in, if it does.
    pub(crate) fn fallback(&self) -> Option<Fallback> {
        self.codecs.lock().unwrap_or_else(PoisonError::into_inner).fallback
    }

    /// The encoder, at an open and at a change of the regions: the codec of an encoder
    /// that ignores regions the settings mark, `None` when it takes them or none is marked.
    pub(crate) fn set_regions_off(&self, codec: Option<VideoCodec>) {
        *self.regions_off.lock().unwrap_or_else(PoisonError::into_inner) = codec;
    }

    /// The codec of a session that encodes evenly although the settings mark regions.
    pub(crate) fn regions_off(&self) -> Option<VideoCodec> {
        *self.regions_off.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The encoder did not take the new rate control in its session.
    pub(crate) fn refuse_rate(&self) {
        self.rate_refused.store(true, Ordering::Relaxed);
    }

    /// The control thread: whether a rate control was refused since it last asked.
    pub(crate) fn take_rate_refused(&self) -> bool {
        self.rate_refused.swap(false, Ordering::Relaxed)
    }

    /// Raises (`Some`) or clears the issue; the control thread raises it during a rebuild.
    pub(crate) fn set(&self, failure: Option<String>) {
        *self.failure.lock().unwrap_or_else(PoisonError::into_inner) = failure;
    }
}
