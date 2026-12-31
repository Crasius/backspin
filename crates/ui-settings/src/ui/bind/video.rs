//! The controls of Recording's Video rows: the codec, the quality and its rate, the frame rate,
//! the resolution and 4:4:4, with what the GPU's encoder and the player's decoder leave to
//! choose (`crate::page::encoder`). The Quality row's entries are `logic::lists::quality`'s.

use bsp_i18n::t;
use bsp_model::clip::VideoCodec;
use bsp_model::settings::{RateControl, RatePreset};
use egui::{Id, Ui};
use ui_theme::theme::{icons, tokens};
use ui_widgets::controls::menu::{self, Entry, State};
use ui_widgets::controls::{dropdown, toggles};

use super::{FRAME_RATES, rate, switch};
use crate::logic::lists::quality::{QUALITIES, Quality};
use crate::logic::lists::{self, Choices};
use crate::page::{SettingsPage, encoder};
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
            RateControl::Bitrate(rate) => page.view.bitrate = Some(rate),
            RateControl::Quality(level) => page.view.quality = Some(level),
            RateControl::Preset(_) => {}
        }
        let choices = Choices::of(&QUALITIES, &current, |quality| quality.words().to_owned());
        let picked = controls::dropdown(ui, &choices, (name, label), tokens::PANEL_DROPDOWN_WIDTH)?;
        // Before there was one they start at about Balanced's size.
        let recording = page.recording();
        let (codec, size) = (recording.codec, recording.output_size(page.screen()));
        let balanced = || RatePreset::Balanced.bitrate(codec, size, recording.frame_rate);
        let bitrate = page.view.bitrate.unwrap_or_else(balanced);
        let level = page.view.quality.unwrap_or_else(|| RateControl::usual_level(codec));
        let rate = QUALITIES.get(picked)?.rate(bitrate, level);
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
    if id == RowId::Codec {
        let codec = codec_list(ui, page, &codecs, (name, label))?;
        let recording = page.recording_mut();
        recording.codec = codec;
        // A codec without 4:4:4 here turns it off with the pick, where the user sees it.
        let used = support.and_then(|support| support.resolve(codec)).unwrap_or(codec);
        recording.full_chroma &= offer.has(used);
        return now;
    }
    let recording = page.recording_mut();
    match id {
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

/// The Codec row's list: each codec with what the codec test found on this card, and under them the
/// test itself, for after a driver update. The list stays open while the test runs, and the spinner
/// moves from codec to codec, so the results come in where the user looks and nothing on the page
/// moves. Without a recorder there is nobody to test. The codec the user picked.
fn codec_list(
    ui: &mut Ui,
    page: &mut SettingsPage,
    codecs: &[VideoCodec],
    (name, label): (&str, Id),
) -> Option<VideoCodec> {
    let current = page.recording().codec;
    let width = tokens::PANEL_DROPDOWN_WIDTH;
    let owner = dropdown::panel_dropdown(ui, current.label(), name, width).labelled_by(label);
    if owner.clicked() {
        menu::toggle_below(ui, &owner);
    }
    if !menu::is_open(ui, &owner) {
        return None;
    }
    let encoder = encoder::encoder(page);
    let tests = encoder.map_or_default(|encoder| encoder.tests);
    let mut entries: Vec<Entry<'_>> = codecs
        .iter()
        .map(|codec| {
            let entry = Entry::check(codec.label(), *codec == current);
            let state = if tests.running == Some(*codec) {
                Some(State::Busy(t!("codec_test.running")))
            } else {
                tests.of(*codec).map(|verdict| {
                    if verdict.is_broken() {
                        State::Warning(t!("codec_test.broken"))
                    } else {
                        State::Word(t!("codec_test.works"))
                    }
                })
            };
            match state {
                Some(state) => entry.state(state),
                None => entry,
            }
        })
        .collect();
    entries.push(Entry::Separator);
    let test = Entry::item(t!("codec_test.start")).with_icon(icons::ARROW_CLOCKWISE).stays_open();
    entries.push(test.enabled(encoder.is_some() && tests.running.is_none()));
    let picked = menu::context_menu(ui, &owner, entries)?;
    if picked > codecs.len() {
        encoder::test_codecs(ui.ctx(), page);
    }
    codecs.get(picked).copied().filter(|codec| *codec != current)
}
