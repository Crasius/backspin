//! The recording settings this PC is best served with, for the setup of a first start: worked out
//! from what the codec test found (`super::codec_check`), the graphics card and the main monitor.
//!
//! They keep clips small: a player shares them more than he studies them.
//!
//! - **Codec**: HEVC where it recorded and played back in the test, for small files that play in
//!   most places; else the first of [`ORDER`] that did. Untested, the same by what the encoder
//!   offers.
//! - **Frame rate**: [`FRAME_RATE`].
//! - **Bitrate**: by the picture's height, at most [`MOST`] ([`bitrate`]).
//!
//! A first start takes them on its own once the test is over and the recorder named the card
//! ([`first_start`]), each only where the user has not chosen yet. Later the
//! setup only offers them.

use bsp_i18n::t;
use bsp_model::clip::VideoCodec;
use bsp_model::control::GpuInfo;
use bsp_model::settings::{RateControl, RecordingSettings};
use bsp_model::units::{Bitrate, FrameSize};

use super::codec_check::{self, CodecTest};
use crate::logic::fields::{self, Field};
use crate::page::SettingsPage;
use crate::save::When;

/// The codecs, the one to recommend first.
const ORDER: [VideoCodec; 3] = [VideoCodec::Hevc, VideoCodec::Av1, VideoCodec::H264];
/// The frame rate recommended: what a shared clip is played at.
const FRAME_RATE: u32 = 60;
/// The highest bitrate recommended, about 11 GB an hour. Ours, as the others of [`bitrate`].
const MOST: Bitrate = Bitrate::from_mbps(25);

/// What this PC is best served with (module doc).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Recommended {
    pub codec: VideoCodec,
    pub frame_rate: u32,
    pub rate_control: RateControl,
    /// The rate `rate_control` holds.
    pub bitrate: Bitrate,
}

impl Recommended {
    fn is_in(self, recording: &RecordingSettings) -> bool {
        recording.codec == self.codec
            && recording.frame_rate == self.frame_rate
            && recording.rate_control == self.rate_control
    }
}

/// The bitrate for a picture of `screen` in `codec`.
fn bitrate(screen: FrameSize, codec: VideoCodec) -> Bitrate {
    match (screen.height, codec) {
        (..=1080, VideoCodec::H264) => Bitrate::from_mbps(20),
        (..=1080, _) => Bitrate::from_mbps(15),
        _ => MOST,
    }
}

/// The recommended values (module doc).
pub(crate) fn of(page: &SettingsPage) -> Recommended {
    let worked = |codec: &VideoCodec| {
        let works = CodecTest::Found(bsp_ipc::CodecVerdict::Works);
        codec_check::result(page, *codec) == works
    };
    let offered = || {
        let encoder = super::encoder(page)?;
        ORDER.into_iter().find(|codec| encoder.encodes(*codec))
    };
    let codec = ORDER.into_iter().find(worked).or_else(offered);
    let codec = codec.unwrap_or(RecordingSettings::default().codec);
    let bitrate = bitrate(page.screen(), codec);
    let rate_control = RateControl::Bitrate(bitrate);
    Recommended { codec, frame_rate: FRAME_RATE, rate_control, bitrate }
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
    if recording.rate_control != wanted.rate_control
        && (!only_untouched || recording.rate_control == defaults.rate_control)
    {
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
        // Nobody has a clip to lose yet, and the setup has no Apply.
        if page.live.is_held() {
            page.apply_held(now);
        }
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

    #[test]
    fn the_bitrate_follows_the_picture_and_stays_small() {
        let mbps = |width, height, codec| bitrate(FrameSize::new(width, height), codec).to_string();
        assert_eq!(mbps(1920, 1080, VideoCodec::Hevc), "15\u{a0}Mbps");
        assert_eq!(
            mbps(1920, 1080, VideoCodec::H264),
            "20\u{a0}Mbps",
            "it needs more for the same"
        );
        assert_eq!(mbps(2560, 1440, VideoCodec::Hevc), "25\u{a0}Mbps");
        assert_eq!(mbps(3840, 2160, VideoCodec::H264), "25\u{a0}Mbps", "never more");
    }
}
