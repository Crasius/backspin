//! The controls of Recording's Video rows: the codec, the quality and its rate, the frame rate,
//! the resolution and 4:4:4, with what the GPU's encoder and the player's decoder leave to
//! choose (`crate::page::encoder`). The Quality row's entries are `logic::lists::quality`'s.

use bsp_i18n::t;
use bsp_model::clip::VideoCodec;
use bsp_model::settings::RateControl;
use egui::{Id, Ui};
use ui_theme::theme::{icons, tokens};
use ui_widgets::controls::menu::{self, Entry, State};
use ui_widgets::controls::{dropdown, toggles};

use super::{FRAME_RATES, rate, switch};
use crate::logic::lists::quality::{QUALITIES, Quality};
use crate::logic::lists::{self, Choices};
use crate::page::encoder::recommended;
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
    if id == RowId::Codec {
        let codec = codec_list(ui, page, &codecs, (name, label))?;
        let recording = page.recording_mut();
        recording.codec = codec;
        // A codec without 4:4:4 here turns it off with the pick, where the user sees it.
        let used = support.and_then(|support| support.resolve(codec)).unwrap_or(codec);
        recording.full_chroma &= offer.has(used);
        return now;
    }
    if id == RowId::Resolution {
        let current = page.recording().resolution;
        let words = |resolution: &_| lists::resolution_words(*resolution);
        let mut choices = Choices::of(&lists::RESOLUTIONS, &current, words);
        for ((_, mark), resolution) in choices.entries.iter_mut().zip(lists::RESOLUTIONS) {
            *mark = recommended::mark(page, resolution);
        }
        let picked = controls::dropdown(ui, &choices, (name, label), tokens::PANEL_DROPDOWN_WIDTH)?;
        page.recording_mut().resolution = *lists::RESOLUTIONS.get(picked)?;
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
            let best = lists::FRAME_RATES.iter().position(|of| *of == recommended::FRAME_RATE);
            let marked = best.map(|at| (at, t!("mark.recommended")));
            let selected = at.unwrap_or(usize::MAX);
            let picked = controls::segments_marked(ui, &FRAME_RATES, selected, marked)?;
            recording.frame_rate = *lists::FRAME_RATES.get(picked)?;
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
/// moves. The recommended codec says so, but not while a test may still change which it is. Without a
/// recorder there is nobody to test and nothing to recommend. The codec the user picked.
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
    let tests = encoder.map(|encoder| encoder.tests).unwrap_or_default();
    let wanted = recommended::codec(page).filter(|_| tests.running.is_none());
    let mut entries: Vec<Entry<'_>> = codecs
        .iter()
        .map(|codec| {
            let entry = Entry::check(codec.label(), *codec == current);
            let state = if tests.running == Some(*codec) {
                Some(State::Busy(t!("codec_test.running")))
            } else {
                // Never a broken one, so the word says that it works too.
                match tests.of(*codec) {
                    _ if wanted == Some(*codec) => Some(State::Word(t!("mark.recommended"))),
                    Some(verdict) if verdict.is_broken() => {
                        Some(State::Warning(t!("codec_test.broken")))
                    }
                    Some(_) => Some(State::Word(t!("codec_test.works"))),
                    None => None,
                }
            };
            state.map_or(entry, |state| entry.state(state))
        })
        .collect();
    entries.push(Entry::Separator);
    let test = Entry::item(t!("codec_test.start")).with_icon(icons::ARROW_CLOCKWISE).stays_open();
    entries.push(test.enabled(encoder.is_some() && tests.running.is_none()));
    let picked = menu::context_menu(ui, &owner, &entries)?;
    if picked > codecs.len() {
        encoder::test_codecs(ui.ctx(), page);
    }
    codecs.get(picked).copied().filter(|codec| *codec != current)
}
