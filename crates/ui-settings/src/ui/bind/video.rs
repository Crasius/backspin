//! The controls of Recording's Video rows: the codec, the quality and its rate, the frame rate,
//! the resolution and 4:4:4, with what the GPU's encoder and the player's decoder leave to
//! choose (`crate::page::encoder`). The Quality row's entries are `logic::lists::quality`'s.

use bsp_i18n::t;
use bsp_model::settings::RateControl;
use egui::{Id, Ui};
use ui_theme::theme::tokens;
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::toggles;

use super::{FRAME_RATES, rate, switch};
use crate::logic::lists::quality::{QUALITIES, Quality};
use crate::logic::lists::{self, Choices};
use crate::page::{SettingsPage, codec_check, encoder};
use crate::save::When;
use crate::ui::controls;
use crate::ui::table::RowId;

/// Recording's Video rows: the control of `id`, as `super::control` says.
pub(super) fn video(
    ui: &mut Ui,
    page: &mut SettingsPage,
    id: RowId,
    (name, label): (&str, Id),
) -> Option<When> {
    let now = Some(When::Now);
    if id == RowId::QualityBy {
        let recording = page.recording();
        let current = Quality::of(recording);
        match recording.rate_control {
            // An own bitrate or level is what "Custom bitrate" and "Constant quality" go back to.
            RateControl::Bitrate(rate) => page.view.bitrate = rate,
            RateControl::Quality(level) => page.view.quality = level,
            RateControl::Preset(_) => {}
        }
        let choices = Choices::of(&QUALITIES, &current, |quality| quality.words().to_owned());
        let picked = controls::dropdown(ui, &choices, (name, label), tokens::PANEL_DROPDOWN_WIDTH)?;
        let rate = QUALITIES.get(picked)?.rate(page.view.bitrate, page.view.quality);
        page.recording_mut().rate_control = rate;
        return now;
    }
    // Only what the GPU encodes; a stored codec it lacks stays the row's words until another is
    // picked, and the message under the row says what is recorded instead.
    let codecs = encoder::codecs(page);
    // 4:4:4 only with a codec this GPU records and plays in it: the switch is off for another one,
    // and its hint names the codecs that have it.
    let is_chroma_blocked = id == RowId::FullChroma && encoder::full_chroma_block(page).is_some();
    let (offer, support) = (encoder::full_chroma_offer(page), encoder::encoder(page));
    let recording = page.recording_mut();
    match id {
        RowId::Codec => {
            let choices = Choices::of(&codecs, &recording.codec, |codec| codec.label().to_owned());
            let picked =
                controls::dropdown(ui, &choices, (name, label), tokens::PANEL_DROPDOWN_WIDTH)?;
            recording.codec = *codecs.get(picked)?;
            // A codec without 4:4:4 here turns it off with the pick, where the user sees it.
            let used = support.and_then(|s| s.resolve(recording.codec)).unwrap_or(recording.codec);
            recording.full_chroma &= offer.has(used);
            now
        }
        RowId::FullChroma if is_chroma_blocked => {
            toggles::switch_disabled(ui, false, name).labelled_by(label);
            None
        }
        RowId::FrameRate => {
            let at = lists::FRAME_RATES.iter().position(|rate| *rate == recording.frame_rate);
            let picked = controls::segments(ui, &FRAME_RATES, at.unwrap_or(usize::MAX))?;
            recording.frame_rate = *lists::FRAME_RATES.get(picked)?;
            now
        }
        RowId::Resolution => {
            let choices = Choices::of(&lists::RESOLUTIONS, &recording.resolution, |resolution| {
                lists::resolution_words(*resolution)
            });
            let picked =
                controls::dropdown(ui, &choices, (name, label), tokens::PANEL_DROPDOWN_WIDTH)?;
            recording.resolution = *lists::RESOLUTIONS.get(picked)?;
            now
        }
        RowId::Bitrate => rate(ui, page, (name, label)),
        RowId::FullChroma => switch(ui, &mut recording.full_chroma, (name, label)),
        _ => None,
    }
}

/// The Codec test row's button, busy while the test runs.
pub(super) fn codec_check(ui: &mut Ui, page: &mut SettingsPage, name: &str) -> Option<When> {
    let mut button = Button::secondary(t!("codec_check.test")).named(name);
    if codec_check::is_running(page) {
        button = button.busy(true);
    }
    if button.show(ui).clicked() {
        codec_check::start(page);
    }
    None
}
