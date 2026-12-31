//! What the page knows of the GPU's encoder, for the Codec row, the 4:4:4 row, and the
//! Graphics card and Sharper regions rows: the codecs to offer, whether 4:4:4 is
//! offered and why it is off, the native SDK that records or why none does, and why the regions
//! have no board; and what the recorder's codec test found, with the user's own ask for one
//! ([`test_codecs`]). The rules are `logic::fields`'; this reads the page's state for them.

pub mod recommended;
pub(crate) mod screen;

use bsp_i18n::t;
use bsp_ipc::Command;
use bsp_model::clip::VideoCodec;
use bsp_model::control::codec_test::CodecVerdict;
use bsp_model::control::{EncodeSupport, FullChroma};

use super::SettingsPage;
use crate::logic::fields;

/// The codecs the Codec row offers (`fields::codec_choices`).
pub(crate) fn codecs(page: &SettingsPage) -> Vec<VideoCodec> {
    fields::codec_choices(encoder(page))
}

/// The 4:4:4 the page offers (`fields::full_chroma_offer`): the 4:4:4 row shows while it
/// offers any.
pub(crate) fn full_chroma_offer(page: &SettingsPage) -> FullChroma {
    fields::full_chroma_offer(encoder(page))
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

/// Asks the recorder to test every codec on the card the page shows, which the settings file does
/// not hold yet while a running game holds the change back.
pub(crate) fn test_codecs(ctx: &egui::Context, page: &mut SettingsPage) {
    let gpu = page.settings().general.gpu.clone();
    page.send_later(ctx, Command::TestCodecs { gpu });
}

/// Where the recorder's test of one codec stands, for the welcome of a first start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodecTest {
    NotTested,
    Running,
    Found(CodecVerdict),
}

/// Where the test of `codec` stands on the card the page shows. A codec whose turn in the running
/// test is still to come counts as running, unless an earlier test knows it.
pub fn codec_test(page: &SettingsPage, codec: VideoCodec) -> CodecTest {
    let Some(tests) = encoder(page).map(|encoder| encoder.tests) else {
        return CodecTest::NotTested;
    };
    match tests.of(codec) {
        _ if tests.running == Some(codec) => CodecTest::Running,
        Some(verdict) => CodecTest::Found(verdict),
        None if tests.running.is_some() => CodecTest::Running,
        None => CodecTest::NotTested,
    }
}

/// What the Codec row says in its hint's place when the codec test found the shown settings' codec
/// broken: what is recorded instead, or that nothing works. A line in the row and no message
/// under it, so nothing on the page moves when a test ends.
pub(crate) fn broken_codec(page: &SettingsPage) -> Option<String> {
    let encoder = encoder(page)?;
    let wanted = page.recording().codec;
    if encoder.is_all_broken() {
        return Some(t!("codec_test.none_works").to_owned());
    }
    let used = encoder.resolve(wanted).filter(|_| encoder.tests.is_broken(wanted))?;
    Some(t!("codec_test.broken_now", wanted = wanted.label(), used = used.label()))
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
