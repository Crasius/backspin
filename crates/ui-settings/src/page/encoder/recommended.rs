//! The recording settings this PC is best served with, for the setup of a first start: worked out
//! from what the codec test found (`super::codec_check`), the graphics card and the main monitor.
//!
//! - **Codec**: the best one that recorded and played back in the test; untested, the best the
//!   encoder offers.
//! - **Frame rate**: the highest offered one the monitor shows, up to [`MOST`] and to the picture
//!   rate one hardware encoder keeps up with ([`PIXEL_RATE`]); [`LEAST`] on a card with little
//!   memory of its own ([`SMALL_CARD`]), where the game needs all of it.
//! - **Quality**: the app's default.
//!
//! A first start takes them on its own once the test is over and the recorder named the card
//! ([`first_start`]), each only where the user has not chosen yet. Later the
//! setup only offers them.

use bsp_i18n::t;
use bsp_model::clip::VideoCodec;
use bsp_model::control::{EncodeSupport, GpuInfo};
use bsp_model::settings::{RateControl, RecordingSettings};
use bsp_model::units::{ByteSize, FrameSize};

use super::codec_check::{self, CodecTest};
use crate::logic::fields::{self, Field};
use crate::logic::lists;
use crate::page::SettingsPage;
use crate::save::When;

/// The highest rate recommended: the app's default. Ours: above it the files grow and few clips
/// show it.
const MOST: u32 = 144;
/// The least rate recommended.
const LEAST: u32 = 60;
/// Pixels a second one hardware encoder keeps up with beside a game: 2160p at 120 frames, rounded
/// up. Ours, from the vendors' own tables for the presets a recorder uses.
const PIXEL_RATE: u64 = 1_000_000_000;
/// Below this much memory of its own a graphics card is small. Ours.
const SMALL_CARD: ByteSize = ByteSize::from_gib(4);

/// What this PC is best served with (module doc).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Recommended {
    pub codec: VideoCodec,
    pub frame_rate: u32,
    pub rate_control: RateControl,
}

impl Recommended {
    fn is_in(self, recording: &RecordingSettings) -> bool {
        recording.codec == self.codec
            && recording.frame_rate == self.frame_rate
            && recording.rate_control == self.rate_control
    }
}

/// The frame rate for a monitor of `screen` at `refresh_hz` and a card with `memory` of its own.
fn frame_rate(screen: FrameSize, refresh_hz: Option<u32>, memory: Option<ByteSize>) -> u32 {
    if memory.is_some_and(|memory| memory < SMALL_CARD) {
        return LEAST;
    }
    // Windows says 59 or 143 for 59.94 and 143.9 Hz.
    let shown = refresh_hz.map_or(MOST, |hz| hz + 1).min(MOST);
    let pixels = u64::from(screen.width) * u64::from(screen.height);
    let fits = |rate: u32| rate <= shown && pixels * u64::from(rate) <= PIXEL_RATE;
    lists::FRAME_RATES.into_iter().filter(|rate| fits(*rate)).max().unwrap_or(LEAST).max(LEAST)
}

/// The recommended values (module doc).
pub(crate) fn of(page: &SettingsPage) -> Recommended {
    let defaults = RecordingSettings::default();
    let worked = |codec: &VideoCodec| {
        let works = CodecTest::Found(bsp_ipc::CodecVerdict::Works);
        codec_check::result(page, *codec) == works
    };
    let offered = || super::encoder(page)?.resolve(defaults.codec);
    let codec = EncodeSupport::PREFERENCE.into_iter().find(worked).or_else(offered);
    Recommended {
        codec: codec.unwrap_or(defaults.codec),
        frame_rate: frame_rate(
            page.screen(),
            page.codec_check.refresh_hz,
            card(page).map(|card| card.dedicated_memory),
        ),
        rate_control: defaults.rate_control,
    }
}

/// The graphics card that records.
fn card(page: &SettingsPage) -> Option<&GpuInfo> {
    fields::gpu_of(page.settings(), page.gpus()?)
}

/// What a row whose value `is_it` says: that it is the recommended one, or which one is.
pub(crate) fn hint(is_it: bool, value: &str) -> String {
    if is_it { t!("setup.recommended").to_owned() } else { t!("setup.recommends", value) }
}

/// Takes the recommended values ; with `only_untouched`, where the user has not chosen.
fn take(page: &mut SettingsPage, only_untouched: bool, now: f64) {
    let wanted = of(page);
    let defaults = RecordingSettings::default();
    let recording = &mut page.draft.recording;
    let mut changed = Vec::new();
    if recording.codec != wanted.codec && (!only_untouched || recording.codec == defaults.codec) {
        recording.codec = wanted.codec;
        changed.push(Field::Codec);
    }
    if recording.frame_rate != wanted.frame_rate
        && (!only_untouched || recording.frame_rate == defaults.frame_rate)
    {
        recording.frame_rate = wanted.frame_rate;
        changed.push(Field::FrameRate);
    }
    if recording.rate_control != wanted.rate_control && !only_untouched {
        recording.rate_control = wanted.rate_control;
        changed.push(Field::RateControl);
    }
    for field in changed {
        page.commit(field, When::Now, now);
    }
}

/// Takes the values a first start waits for, once what they follow from is known (module doc).
pub(super) fn poll(page: &mut SettingsPage, now: f64) {
    if page.codec_check.takes_advice && !codec_check::is_running(page) && page.gpus().is_some() {
        page.codec_check.takes_advice = false;
        take(page, true, now);
    }
}

/// Tests the codecs and then takes the recommended values the user has not chosen himself: a
/// first start (module doc).
pub fn first_start(page: &mut SettingsPage) {
    page.codec_check.takes_advice = true;
    codec_check::start(page);
}

/// Draws a page of the setup at `ui`'s cursor and runs [`SettingsPage::poll`], as [`SettingsPage::show`]
/// does for a settings page.
pub fn show(
    page: &mut SettingsPage,
    ui: &mut egui::Ui,
    which: crate::SetupPage,
    link: &dyn crate::RecorderLink,
) -> Option<crate::Action> {
    page.take_screen(ui.ctx());
    page.poll(ui.ctx(), link);
    let now = ui.input(|input| input.time);
    crate::ui::setup(ui, page, which, now);
    page.action.take()
}

/// Whether the recording settings are the recommended ones.
pub fn is_taken(page: &SettingsPage) -> bool {
    of(page).is_in(&page.settings().recording)
}

/// Takes every recommended value.
pub fn take_all(page: &mut SettingsPage, now: f64) {
    take(page, false, now);
}

/// "AMD Radeon RX 7800 XT, 2560 x 1440 at 240 Hz": what the recommendation is for.
pub fn machine_words(page: &SettingsPage) -> String {
    let FrameSize { width, height } = page.screen();
    let screen = match page.codec_check.refresh_hz {
        Some(hz) => t!("setup.screen", width, height, hz),
        None => t!("setup.screen_only", width, height),
    };
    match card(page) {
        Some(card) => format!("{}, {screen}", card.name),
        None => screen,
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn rate(width: u32, height: u32, hz: u32, gib: u64) -> u32 {
        frame_rate(FrameSize::new(width, height), Some(hz), Some(ByteSize::from_gib(gib)))
    }

    #[test]
    fn the_frame_rate_follows_the_monitor_the_picture_and_the_card() {
        assert_eq!(rate(1920, 1080, 60, 8), 60);
        assert_eq!(rate(1920, 1080, 59, 8), 60, "59.94 Hz");
        assert_eq!(rate(1920, 1080, 75, 8), 60);
        assert_eq!(rate(1920, 1080, 143, 6), 144, "143.9 Hz");
        assert_eq!(rate(2560, 1440, 240, 16), 144, "no more than the default");
        assert_eq!(rate(3840, 2160, 144, 16), 120, "what an encoder keeps up with");
        assert_eq!(rate(7680, 4320, 60, 24), 60, "never below 60");
        assert_eq!(rate(1920, 1080, 30, 8), 60);
        assert_eq!(rate(1920, 1080, 144, 2), 60, "a small card");
        let unknown = frame_rate(FrameSize::new(1920, 1080), None, None);
        assert_eq!(unknown, 144, "nothing known: the default");
    }
}
