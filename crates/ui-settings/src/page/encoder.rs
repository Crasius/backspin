//! What the page knows of the GPU's encoder, for the Codec and HDR rows, the 4:4:4 row, and the
//! Graphics card and Sharper regions rows: the codecs to offer, why HDR is off, whether 4:4:4 is
//! offered and why it is off, the native SDK that records or why none does, and why the regions
//! have no board. The rules are `logic::fields`'; this reads the page's state for them.

use bsp_model::clip::VideoCodec;
use bsp_model::control::{EncodeSupport, FullChroma};

use super::SettingsPage;
use crate::logic::fields;

/// The codecs the Codec row offers (`fields::codec_choices`).
pub(crate) fn codecs(page: &SettingsPage) -> Vec<VideoCodec> {
    fields::codec_choices(encoder(page))
}

/// Why the HDR row is off for the recording settings the rows show, if it is
/// (`fields::hdr_block`).
pub(crate) fn hdr_block(page: &SettingsPage) -> Option<String> {
    fields::hdr_block(page.recording().codec, encoder(page))
}

/// The 4:4:4 the page offers (`fields::full_chroma_offer`): the 4:4:4 row shows while it
/// offers any.
pub(crate) fn full_chroma_offer(page: &SettingsPage) -> FullChroma {
    fields::full_chroma_offer(page.settings(), page.gpus())
}

/// Why the 4:4:4 switch is off for the recording settings the rows show, if it is
/// (`fields::full_chroma_block`).
pub(crate) fn full_chroma_block(page: &SettingsPage) -> Option<String> {
    fields::full_chroma_block(page.recording().codec, encoder(page), full_chroma_offer(page))
}

/// What the GPU's encoder offers, once a recorder named the GPUs.
pub(crate) fn encoder(page: &SettingsPage) -> Option<EncodeSupport> {
    page.gpus().and_then(|gpus| fields::encoder_of(page.settings(), gpus))
}

/// The Graphics card row's hint: the native SDK that records, or why none does
/// (`fields::backend_words`); nothing while no recorder named the GPUs.
pub(crate) fn backend_words(page: &SettingsPage) -> String {
    page.gpus().map_or_else(String::new, |gpus| fields::backend_words(page.settings(), gpus))
}

/// Why the Sharper regions row has no board, if it has none (`fields::regions_block`).
pub(crate) fn regions_block(page: &SettingsPage) -> Option<String> {
    fields::regions_block(encoder(page))
}
